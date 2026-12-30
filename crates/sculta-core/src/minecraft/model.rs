//! Bones, cubes and faces shared by the three model formats.
//!
//! Coordinates are Minecraft pixels, right-handed and Y-up: `+X` east, `-Z` north (the front).
//! Rotations are degrees around X, then Y, then Z, the order Blockbench and Bedrock use.

use super::structure::block_of;
use super::texture::{Atlas, Layout, Packed, Source};
use super::{components, to_minecraft, to_sculta, MinecraftOptions, PIXELS};
use crate::export_opts::effective_pivot;
use crate::formats::{face_rgba_u8, fill_interior};
use crate::math::{Aabb, Vec3};
use crate::mesh::{Material, PolyMesh, Texture};
use crate::scene::Scene;
use smallvec::SmallVec;
use std::collections::HashMap;

/// Cells along the longest side when a shape is rebuilt from cubes without an explicit size.
const MAX_CUBE_GRID: f64 = 96.0;
/// Distance below which two pixel coordinates are the same.
const TOLERANCE: f64 = 1e-3;

type Side = (&'static str, [f64; 3], [[usize; 3]; 4]);

/// Name, outward normal and corners of each cube side. Corners pick `from` (0) or `to` (1) per
/// axis and go top-left, bottom-left, bottom-right, top-right as seen from outside.
#[rustfmt::skip]
pub(super) const SIDES: [Side; 6] = [
    ("north", [0.0, 0.0, -1.0], [[1, 1, 0], [1, 0, 0], [0, 0, 0], [0, 1, 0]]),
    ("south", [0.0, 0.0, 1.0], [[0, 1, 1], [0, 0, 1], [1, 0, 1], [1, 1, 1]]),
    ("east", [1.0, 0.0, 0.0], [[1, 1, 1], [1, 0, 1], [1, 0, 0], [1, 1, 0]]),
    ("west", [-1.0, 0.0, 0.0], [[0, 1, 0], [0, 0, 0], [0, 0, 1], [0, 1, 1]]),
    ("up", [0.0, 1.0, 0.0], [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]]),
    ("down", [0.0, -1.0, 0.0], [[0, 0, 1], [0, 0, 0], [1, 0, 0], [1, 0, 1]]),
];

/// Texture of one cube side: UV rectangle `[left, top, right, bottom]` and clockwise turn.
#[derive(Debug, Clone, Copy)]
pub(super) struct SideUv {
    source: Source,
    uv: [f64; 4],
    pub rotation: u16,
}

impl SideUv {
    /// UV rectangle in texture pixels.
    pub fn pixels(&self, atlas: &Packed) -> [f64; 4] {
        let [a, b] = [self.uv[0], self.uv[1]];
        let [c, d] = [self.uv[2], self.uv[3]];
        let (tl, br) = (
            atlas.place(self.source, [a, b]),
            atlas.place(self.source, [c, d]),
        );
        [tl[0], tl[1], br[0], br[1]]
    }

    /// Number of the block this side shows, with [`Limits::blocks`].
    pub fn block(&self, atlas: &Packed) -> Option<usize> {
        let [r, g, b, _] = atlas.color(self.source)?;
        Some(usize::from(r) << 16 | usize::from(g) << 8 | usize::from(b))
    }
}

#[derive(Debug, Clone)]
pub(super) struct Cube {
    pub from: [f64; 3],
    pub to: [f64; 3],
    /// The cube turns around its own centre.
    pub rotation: [f64; 3],
    pub sides: [Option<SideUv>; 6],
}

impl Cube {
    pub fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| (self.from[k] + self.to[k]) / 2.0)
    }
}

pub(super) struct Corner {
    pub position: Vec3,
    pub normal: Vec3,
    source: Source,
    uv: [f64; 2],
}

impl Corner {
    /// UV in texture pixels, `v` down.
    pub fn pixel(&self, atlas: &Packed) -> [f64; 2] {
        atlas.place(self.source, self.uv)
    }
}

pub(super) struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub pivot: Vec3,
    pub cubes: Vec<Cube>,
    /// Triangles and quads, counter-clockwise from outside.
    pub faces: Vec<SmallVec<[Corner; 4]>>,
}

pub(super) struct Model {
    pub bones: Vec<Bone>,
    pub atlas: Packed,
    /// With [`Limits::blocks`], every block used and whether it glows.
    pub blocks: Vec<(String, bool)>,
}

/// What the target format can store.
pub(super) struct Limits<'a> {
    /// Free-form faces next to cubes.
    pub meshes: bool,
    /// Whether a cube may have this rotation.
    pub rotation: &'a dyn Fn([f64; 3]) -> bool,
    /// Paint with whole blocks instead of a texture.
    pub blocks: bool,
}

/// Every part becomes a bone, and every group a parent bone.
pub(super) fn from_scene(
    scene: &Scene,
    opts: &MinecraftOptions,
    limits: &Limits,
    warnings: &mut Vec<String>,
) -> Result<Model, String> {
    let to_pixels = |v: Vec3| to_minecraft(v) * (PIXELS * scene.unit.meters_per_unit());
    let groups = scene.group_transforms();
    let mut bones: Vec<Bone> = Vec::new();
    let mut by_path: HashMap<String, usize> = HashMap::new();
    let mut atlas = Atlas::default();
    atlas.flat = limits.blocks;
    let (mut blocks, mut nearest) = (Vec::new(), HashMap::new());
    let mut rebuilt = Vec::new();

    let mut nodes: Vec<_> = scene.placed_nodes().collect();
    // Parents first, so that a part and a group of the same name share one bone.
    nodes.sort_by_key(|n| n.group.map_or(0, |g| g.split('/').count()));
    for node in &nodes {
        let mut parent = None;
        let mut path = String::new();
        for segment in node
            .group
            .unwrap_or_default()
            .split('/')
            .filter(|s| !s.is_empty())
        {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(segment);
            parent = Some(*by_path.entry(path.clone()).or_insert_with(|| {
                let origin = groups
                    .get(path.as_str())
                    .map_or([0.0; 3], |t| t.translation);
                let pivot = to_pixels(Vec3::from_array(origin));
                push_bone(&mut bones, segment, parent, pivot)
            }));
        }
        let own = if path.is_empty() {
            node.name.to_string()
        } else {
            format!("{path}/{}", node.name)
        };
        let pivot = effective_pivot(node.mesh, &scene.export_settings);
        let pivot = to_pixels(node.trs.apply_point(pivot));
        let bone = *by_path
            .entry(own)
            .or_insert_with(|| push_bone(&mut bones, node.name, parent, pivot));

        let mut mesh = node.world_mesh().into_owned();
        for v in &mut mesh.verts {
            *v = to_pixels(*v);
        }
        if limits.blocks {
            let block = |mesh: &PolyMesh, fi| {
                block_of(node.name, mesh, fi, &mut nearest, opts.data_version)
            };
            paint_blocks(&mut mesh, block, &mut blocks);
        }
        let bone = &mut bones[bone];
        let mut rest = Vec::new();
        let all: Vec<usize> = (0..mesh.faces.len()).collect();
        for shell in components(&mesh, &all, true) {
            match fit_cubes(&mesh, &shell, &mut atlas, limits.rotation) {
                Some(cubes) => bone.cubes.extend(cubes),
                None => rest.extend(shell),
            }
        }
        if rest.is_empty() {
            continue;
        }
        if limits.meshes && !opts.cubes {
            add_faces(&mesh, &rest, &mut atlas, &mut bone.faces);
        } else {
            let before = bone.cubes.len();
            build_from_cubes(&mesh, &rest, opts.blocks, &mut atlas, &mut bone.cubes);
            rebuilt.push(format!("{} ({})", node.name, bone.cubes.len() - before));
        }
    }
    if bones
        .iter()
        .all(|b| b.cubes.is_empty() && b.faces.is_empty())
    {
        return Err("cannot export an empty scene as a model".into());
    }
    if !rebuilt.is_empty() {
        warnings.push(format!(
            "shapes rebuilt from cubes (cube count): {}; --blocks sets their detail",
            rebuilt.join(", ")
        ));
    }
    Ok(Model {
        bones,
        atlas: atlas.finish()?,
        blocks,
    })
}

/// Replace the materials by one per block. Its colour is the number of the block, so that cubes of
/// different blocks stay apart whatever they look like.
fn paint_blocks(
    mesh: &mut PolyMesh,
    mut block: impl FnMut(&PolyMesh, usize) -> String,
    blocks: &mut Vec<(String, bool)>,
) {
    let mut ids = Vec::with_capacity(mesh.faces.len());
    for fi in 0..mesh.faces.len() {
        let material = mesh.materials.get(usize::from(mesh.faces[fi].mat_id));
        let glows = material.is_some_and(|m| m.emissive_strength > 0.0 && m.emissive != [0.0; 3]);
        let found = (block(mesh, fi), glows);
        let id = blocks.iter().position(|b| *b == found);
        ids.push(id.unwrap_or_else(|| {
            blocks.push(found);
            blocks.len() - 1
        }));
    }
    for (face, id) in mesh.faces.iter_mut().zip(ids) {
        face.mat_id = id as u16;
        face.colors.clear();
    }
    let number = |i: usize| [i >> 16, i >> 8, i, 255].map(|v| (v & 255) as f32 / 255.0);
    let materials = (0..blocks.len()).map(|i| Material {
        color: number(i),
        ..Default::default()
    });
    mesh.materials = materials.collect();
}

fn push_bone(bones: &mut Vec<Bone>, name: &str, parent: Option<usize>, pivot: Vec3) -> usize {
    // Animations find bones by name alone, so it has to be unique in the whole model.
    let mut unique = name.to_string();
    let mut n = 2;
    while bones.iter().any(|b| b.name == unique) {
        unique = format!("{name}_{n}");
        n += 1;
    }
    bones.push(Bone {
        name: unique,
        parent,
        pivot,
        cubes: Vec::new(),
        faces: Vec::new(),
    });
    bones.len() - 1
}

fn png_of(mesh: &PolyMesh, fi: usize) -> Option<&[u8]> {
    let f = &mesh.faces[fi];
    let texture = mesh
        .materials
        .get(usize::from(f.mat_id))?
        .base_color_tex
        .as_ref()?;
    let usable = f.uvs.len() == f.verts.len() && super::texture::png_size(&texture.data).is_some();
    usable.then_some(&texture.data[..])
}

fn color_of(mesh: &PolyMesh, fi: usize) -> [u8; 4] {
    face_rgba_u8(mesh, fi, [199, 204, 214, 255])
}

/// The cubes a shell is made of: one, or several that touch without sharing vertices.
fn fit_cubes(
    mesh: &PolyMesh,
    shell: &[usize],
    atlas: &mut Atlas,
    allowed: &dyn Fn([f64; 3]) -> bool,
) -> Option<Vec<Cube>> {
    let clean = atlas.mark();
    if let Some(cube) = fit_cube(mesh, shell, atlas, allowed) {
        return Some(vec![cube]);
    }
    atlas.rewind(clean);
    let pieces = components(mesh, shell, false);
    if pieces.len() > 1 {
        let cubes: Option<_> = pieces
            .iter()
            .map(|p| fit_cube(mesh, p, atlas, allowed))
            .collect();
        if cubes.is_some() {
            return cubes;
        }
        atlas.rewind(clean);
    }
    None
}

/// Recognise a shell that is a box, or a flat rectangle, at any angle.
fn fit_cube(
    mesh: &PolyMesh,
    shell: &[usize],
    atlas: &mut Atlas,
    allowed: &dyn Fn([f64; 3]) -> bool,
) -> Option<Cube> {
    let mut points: Vec<Vec3> = Vec::new();
    for &v in shell.iter().flat_map(|&fi| &mesh.faces[fi].verts) {
        let p = mesh.verts[v];
        if !points.iter().any(|q| (*q - p).len() < TOLERANCE) {
            if points.len() == 8 {
                return None;
            }
            points.push(p);
        }
    }
    let normals: Vec<Vec3> = shell.iter().map(|&fi| mesh.face_normal(fi)).collect();
    let first = *normals.iter().find(|n| n.len_sq() > 0.5)?;
    let second = match points.len() {
        8 => *normals
            .iter()
            .find(|n| n.len_sq() > 0.5 && n.dot(first).abs() < 1e-3)?,
        // A lone rectangle: one of the edges that leave its first corner.
        4 => {
            let edges = [1, 2, 3].map(|i| (points[i] - points[0]).normalized());
            *edges
                .iter()
                .find(|e| edges.iter().any(|o| e.dot(*o).abs() < 1e-4))?
        }
        _ => return None,
    };
    let axes = [first, second, first.cross(second).normalized()];
    if normals
        .iter()
        .any(|n| n.len_sq() > 0.5 && !axes.iter().any(|a| a.dot(*n).abs() > 1.0 - 1e-5))
    {
        return None;
    }

    // The first way to name the axes that needs no turned texture, or else the closest to upright.
    let clean = atlas.mark();
    let mut fallback = None;
    for columns in frames(axes) {
        atlas.rewind(clean);
        let Some(cube) = cube_along(columns, mesh, shell, &points, &normals, atlas, allowed) else {
            continue;
        };
        if cube.sides.iter().flatten().all(|s| s.rotation == 0) {
            return Some(cube);
        }
        fallback.get_or_insert(columns);
    }
    atlas.rewind(clean);
    cube_along(fallback?, mesh, shell, &points, &normals, atlas, allowed)
}

/// The box whose edges follow `columns`.
fn cube_along(
    columns: [Vec3; 3],
    mesh: &PolyMesh,
    shell: &[usize],
    points: &[Vec3],
    normals: &[Vec3],
    atlas: &mut Atlas,
    allowed: &dyn Fn([f64; 3]) -> bool,
) -> Option<Cube> {
    let project = |p: Vec3| columns.map(|c| c.dot(p));
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points.iter().map(|&p| project(p)) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // Every point must sit on a corner of its own.
    let corner_of = |p: Vec3| -> Option<[usize; 3]> {
        let p = project(p);
        let mut c = [0; 3];
        for k in 0..3 {
            c[k] = if (p[k] - lo[k]).abs() < TOLERANCE {
                0
            } else if (p[k] - hi[k]).abs() < TOLERANCE {
                1
            } else {
                return None;
            };
        }
        Some(c)
    };
    let mut seen = Vec::new();
    for &p in points {
        let c = corner_of(p)?;
        if seen.contains(&c) {
            return None;
        }
        seen.push(c);
    }

    let rotation = euler(columns).map(|a| (a * 1e4).round() / 1e4);
    if !allowed(rotation) {
        return None;
    }
    let mut center = Vec3::ZERO;
    for k in 0..3 {
        center += columns[k] * ((lo[k] + hi[k]) / 2.0);
    }
    let center = center.to_array();
    let half = [0, 1, 2].map(|k| (hi[k] - lo[k]) / 2.0);

    let mut sides = [None; 6];
    for (slot, (_, normal, corners)) in sides.iter_mut().zip(SIDES) {
        let outward = columns[0] * normal[0] + columns[1] * normal[1] + columns[2] * normal[2];
        let on_side = |n: &Vec3| n.dot(outward) > 0.5;
        let faces: Vec<usize> = shell
            .iter()
            .zip(normals)
            .filter(|(_, n)| on_side(n))
            .map(|(&fi, _)| fi)
            .collect();
        let Some(&fi) = faces.first() else { continue };
        let Some(png) = png_of(mesh, fi) else {
            let size = |k: usize| (2.0 * half[k]).round().clamp(1.0, 512.0) as usize;
            let size = match normal.iter().position(|n| *n != 0.0) {
                Some(0) => [size(2), size(1)],
                Some(1) => [size(0), size(2)],
                _ => [size(0), size(1)],
            };
            *slot = Some(SideUv {
                source: atlas.swatch(size, color_of(mesh, fi)),
                uv: [0.0, 0.0, 1.0, 1.0],
                rotation: 0,
            });
            continue;
        };
        let mut uvs = [None; 4];
        for &fi in &faces {
            let f = &mesh.faces[fi];
            for (&v, uv) in f.verts.iter().zip(&f.uvs) {
                let mut c = corner_of(mesh.verts[v])?;
                // Both layers of a flat rectangle project to the lower corner.
                for k in 0..3 {
                    if normal[k] != 0.0 {
                        c[k] = usize::from(normal[k] > 0.0);
                    }
                }
                let i = corners.iter().position(|o| *o == c)?;
                uvs[i].get_or_insert(uv.map(f64::from));
            }
        }
        let [Some(a), Some(b), Some(c), Some(d)] = uvs else {
            return None;
        };
        let (uv, rotation) = rectangle([a, b, c, d])?;
        *slot = Some(SideUv {
            source: atlas.image(png),
            uv,
            rotation,
        });
    }
    Some(Cube {
        from: [0, 1, 2].map(|k| center[k] - half[k]),
        to: [0, 1, 2].map(|k| center[k] + half[k]),
        rotation,
        sides,
    })
}

/// The UV rectangle and turn that give these corner UVs, moved into the first texture tile.
fn rectangle(uvs: [[f64; 2]; 4]) -> Option<([f64; 4], u16)> {
    let same = |a: f64, b: f64| (a - b).abs() < 1e-4;
    for turn in 0..2 {
        // Corner `i` shows texture corner `i + turn`.
        let at = |i: usize| uvs[(i + 4 - turn) % 4];
        let [a, b, c, d] = [at(0), at(1), at(2), at(3)];
        if same(a[0], b[0]) && same(c[0], d[0]) && same(a[1], d[1]) && same(b[1], c[1]) {
            let shift = [0, 1].map(|k| (a[k].min(c[k]) + 1e-4).floor());
            let uv = [
                a[0] - shift[0],
                a[1] - shift[1],
                c[0] - shift[0],
                c[1] - shift[1],
            ];
            return Some((uv, 90 * turn as u16));
        }
    }
    None
}

/// The 24 right-handed ways to name the axes of a box, the closest to unrotated first.
fn frames(axes: [Vec3; 3]) -> Vec<[Vec3; 3]> {
    let mut all = Vec::with_capacity(24);
    for (i, j) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)] {
        for (si, sj) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let (x, y) = (axes[i] * si, axes[j] * sj);
            let z = x.cross(y);
            all.push([x, y, z]);
        }
    }
    // Whole millionths keep the order of ties stable.
    all.sort_by_key(|[x, y, z]| -((x.x + y.y + z.z) * 1e6).round() as i64);
    all
}

/// Angles whose `Rz * Ry * Rx` has these columns.
pub(super) fn euler([x, y, z]: [Vec3; 3]) -> [f64; 3] {
    let sin_y = (-x.z).clamp(-1.0, 1.0);
    let angles = if sin_y.abs() > 1.0 - 1e-9 {
        [(-z.y).atan2(y.y), sin_y.asin(), 0.0]
    } else {
        [y.z.atan2(z.z), sin_y.asin(), x.y.atan2(x.x)]
    };
    angles.map(f64::to_degrees)
}

/// Turn `p` around `pivot` by degrees around X, then Y, then Z.
pub(super) fn turn(p: Vec3, pivot: Vec3, degrees: [f64; 3]) -> Vec3 {
    if degrees == [0.0; 3] {
        return p;
    }
    let [x, y, z] = degrees.map(f64::to_radians);
    (p - pivot).rotate_x(x).rotate_y(y).rotate_z(z) + pivot
}

/// Size and colour of the blank sheet for an unwrapped part of one colour, so it can be painted, and its
/// layout: a copy or a mirror image has the same one.
fn paintable(mesh: &PolyMesh, faces: &[usize]) -> Option<([usize; 2], [u8; 4], Layout)> {
    let color = color_of(mesh, *faces.first()?);
    let (mut surface, mut sheet) = (0.0, 0.0);
    for &fi in faces {
        let f = &mesh.faces[fi];
        let inside = f.uvs.iter().flatten().all(|c| (-1e-4..=1.0001).contains(c));
        if f.uvs.len() != f.verts.len() || !inside || color_of(mesh, fi) != color {
            return None;
        }
        for [a, b, c] in mesh.triangulate_face_corners(fi) {
            let [p, q, r] = [a, b, c].map(|i| mesh.verts[f.verts[i]]);
            surface += (q - p).cross(r - p).len() / 2.0;
            let [p, q, r] = [a, b, c].map(|i| f.uvs[i].map(f64::from));
            let cross = (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
            sheet += cross.abs() / 2.0;
        }
    }
    // One texel per model pixel.
    let side = (surface / sheet).sqrt().ceil();
    let corners = faces.iter().flat_map(|&fi| &mesh.faces[fi].uvs);
    let mut layout: Layout = corners.map(|uv| uv.map(f32::to_bits)).collect();
    layout.sort_unstable();
    (sheet > 1e-9 && side <= 4096.0).then(|| ([side.max(1.0) as usize; 2], color, layout))
}

fn add_faces(
    mesh: &PolyMesh,
    faces: &[usize],
    atlas: &mut Atlas,
    out: &mut Vec<SmallVec<[Corner; 4]>>,
) {
    let normals = mesh.compute_corner_normals();
    let sheet =
        paintable(mesh, faces).map(|(size, color, layout)| atlas.sheet(layout, size, color));
    for &fi in faces {
        let f = &mesh.faces[fi];
        let source = match (png_of(mesh, fi), sheet) {
            (Some(png), _) => atlas.image(png),
            (None, Some(sheet)) => sheet,
            (None, None) => atlas.shared(color_of(mesh, fi)),
        };
        let corner = |i: usize| Corner {
            position: mesh.verts[f.verts[i]],
            normal: normals[fi][i],
            source,
            uv: match source {
                Source::Swatch(_) if sheet != Some(source) => [0.5, 0.5],
                _ => f.uvs[i].map(f64::from),
            },
        };
        if f.verts.len() <= 4 {
            out.push((0..f.verts.len()).map(corner).collect());
        } else {
            for tri in mesh.triangulate_face_corners(fi) {
                out.push(tri.into_iter().map(corner).collect());
            }
        }
    }
}

/// Fill a shape with a grid of cubes and join equal neighbours into larger cubes.
fn build_from_cubes(
    mesh: &PolyMesh,
    faces: &[usize],
    detail: Option<usize>,
    atlas: &mut Atlas,
    out: &mut Vec<Cube>,
) {
    let mut bounds = Aabb::empty();
    for &v in faces.iter().flat_map(|&fi| &mesh.faces[fi].verts) {
        bounds.include(mesh.verts[v]);
    }
    let size = bounds.size();
    let longest = size.x.max(size.y).max(size.z);
    // One cube per texture pixel, on whole pixels, unless that is too fine or a size was given.
    let step = match detail {
        Some(n) => longest / (n.clamp(1, 256) as f64),
        None => (longest / MAX_CUBE_GRID).max(1.0),
    };
    let step = if step > 1e-9 { step } else { 1.0 };
    let corner = if detail.is_none() && step == 1.0 {
        Vec3::from_array(bounds.min.to_array().map(|v| (v + 1e-6).floor()))
    } else {
        bounds.min
    };
    let dims = (bounds.max - corner)
        .to_array()
        .map(|v| ((v / step - 1e-6).ceil().max(1.0)) as usize);

    let index = |[x, y, z]: [usize; 3]| x + dims[0] * (y + dims[1] * z);
    let mut cells: Vec<Option<Source>> = vec![None; dims.iter().product()];
    for shell in components(mesh, faces, true) {
        let mut tris = Vec::new();
        for fi in shell {
            let source = atlas.shared(color_of(mesh, fi));
            for tri in mesh.triangulate_face(fi) {
                let [a, b, c] = tri.map(|v| (mesh.verts[v] - corner) * (1.0 / step));
                tris.push((a, b, c, source));
            }
        }
        let mut filled = false;
        fill_interior(&tris, Vec3::ZERO, 1.0, dims, |x, y, z, source| {
            filled = true;
            cells[index([x, y, z])] = Some(source);
        });
        if !filled {
            super::structure::mark_surface(&tris, Vec3::ZERO, dims, |x, y, z, source| {
                cells[index([x, y, z])] = Some(source);
            });
        }
    }

    let solid: Vec<bool> = cells.iter().map(Option::is_some).collect();
    for start in 0..cells.len() {
        let Some(source) = cells[start] else { continue };
        let lo = [
            start % dims[0],
            start / dims[0] % dims[1],
            start / (dims[0] * dims[1]),
        ];
        let mut hi = lo.map(|v| v + 1);
        // Grow along each axis while the next slab is all of the same colour.
        for axis in 0..3 {
            while hi[axis] < dims[axis] {
                let mut slab = (lo, hi);
                slab.0[axis] = hi[axis];
                slab.1[axis] = hi[axis] + 1;
                if !cells_in(slab.0, slab.1).all(|c| cells[index(c)] == Some(source)) {
                    break;
                }
                hi[axis] += 1;
            }
        }
        for c in cells_in(lo, hi) {
            cells[index(c)] = None;
        }
        let mut sides = [None; 6];
        for (slot, (_, normal, _)) in sides.iter_mut().zip(SIDES) {
            // Sides pressed against other cubes are never seen.
            let axis = normal.iter().position(|n| *n != 0.0).unwrap_or(0);
            let mut slab = (lo, hi);
            let hidden = if normal[axis] > 0.0 {
                slab.0[axis] = hi[axis];
                slab.1[axis] = hi[axis] + 1;
                hi[axis] < dims[axis]
            } else {
                slab.0[axis] = lo[axis].wrapping_sub(1);
                slab.1[axis] = lo[axis];
                lo[axis] > 0
            };
            if !(hidden && cells_in(slab.0, slab.1).all(|c| solid[index(c)])) {
                *slot = Some(SideUv {
                    source,
                    uv: [0.25, 0.25, 0.75, 0.75],
                    rotation: 0,
                });
            }
        }
        let world = |c: [usize; 3]| {
            let c = c.map(|v| v as f64 * step);
            (Vec3::from_array(c) + corner).to_array()
        };
        out.push(Cube {
            from: world(lo),
            to: world(hi),
            rotation: [0.0; 3],
            sides,
        });
    }
}

fn cells_in(lo: [usize; 3], hi: [usize; 3]) -> impl Iterator<Item = [usize; 3]> {
    (lo[2]..hi[2])
        .flat_map(move |z| (lo[1]..hi[1]).flat_map(move |y| (lo[0]..hi[0]).map(move |x| [x, y, z])))
}

/// Builds the mesh of one imported bone.
#[derive(Default)]
pub(super) struct Builder {
    mesh: PolyMesh,
    materials: HashMap<String, u16>,
}

/// An image and the size its UVs are measured in.
#[derive(Clone)]
pub(super) struct Image {
    pub name: String,
    pub png: Option<Vec<u8>>,
    pub size: [f64; 2],
}

impl Image {
    /// The image found for `name`, or a plain one in its place so that no UV is lost.
    pub fn new(
        name: &str,
        found: Option<Vec<u8>>,
        size: [f64; 2],
        warnings: &mut Vec<String>,
    ) -> Self {
        let png = found.filter(|png| super::texture::png_size(png).is_some());
        let png = png.unwrap_or_else(|| {
            let pixels = size.map(|v| v.clamp(1.0, 1024.0) as usize);
            warnings.push(format!(
                "texture '{name}' not found; a plain {}x{} image takes its place",
                pixels[0], pixels[1]
            ));
            super::texture::plain(name, pixels)
        });
        Self {
            name: name.to_string(),
            png: Some(png),
            size,
        }
    }
}

/// Keep the pivots of the groups that hold parts.
pub(super) fn used_pivots(
    parts: &super::Parts,
    mut pivots: Vec<(String, Vec3)>,
) -> Vec<(String, Vec3)> {
    pivots.retain(|(path, _)| {
        parts.iter().any(|(_, group, _)| {
            let rest = group.strip_prefix(path.as_str());
            rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
        })
    });
    pivots
}

/// One face to import: UVs in units of the image size, `v` down.
pub(super) struct Painted<'a> {
    pub image: &'a Image,
    pub uvs: SmallVec<[[f64; 2]; 4]>,
}

/// Corner UVs of a cube side from its rectangle and clockwise turn.
pub(super) fn side_uvs([l, t, r, b]: [f64; 4], rotation: i64) -> SmallVec<[[f64; 2]; 4]> {
    let corners = [[l, t], [l, b], [r, b], [r, t]];
    let turns = rotation.div_euclid(90).rem_euclid(4) as usize;
    (0..4).map(|i| corners[(i + turns) % 4]).collect()
}

impl Builder {
    /// Add a face given by pixel positions, counter-clockwise from outside.
    pub fn face(&mut self, ring: &[usize], paint: &Painted) {
        let image = paint.image;
        let mat = *self.materials.entry(image.name.clone()).or_insert_with(|| {
            let mut material = Material {
                name: image.name.clone(),
                roughness: 0.9,
                double_sided: true,
                ..Default::default()
            };
            if let Some(png) = &image.png {
                material.color = [1.0; 4];
                material.base_color_tex = Some(Texture {
                    name: image.name.clone(),
                    mime: "image/png",
                    data: png.as_slice().into(),
                    // Nearest filtering keeps pixels sharp; both directions repeat.
                    sampler: [9728, 9728, 10497, 10497],
                });
            }
            self.mesh.add_material(material)
        });
        let f = self.mesh.add_face(ring, 0, Some("imported"));
        let face = &mut self.mesh.faces[f];
        face.mat_id = mat;
        if image.png.is_some() {
            face.uvs = paint
                .uvs
                .iter()
                .map(|uv| {
                    [
                        (uv[0] / image.size[0]) as f32,
                        (uv[1] / image.size[1]) as f32,
                    ]
                })
                .collect();
        }
    }

    /// Add a corner given in pixels.
    pub fn vert(&mut self, p: Vec3) -> usize {
        self.mesh.add_vert(to_sculta(p) * (1.0 / PIXELS))
    }

    /// Add a cube, with `place` taking its corners to their final position.
    pub fn cube<'a>(
        &mut self,
        from: [f64; 3],
        to: [f64; 3],
        place: impl Fn(Vec3) -> Vec3,
        side: impl Fn(usize) -> Option<Painted<'a>>,
    ) {
        let ends = [from, to];
        let flat = [0, 1, 2].map(|k| (to[k] - from[k]).abs() < 1e-9);
        let mut verts: HashMap<[usize; 3], usize> = HashMap::new();
        for (i, (_, normal, corners)) in SIDES.into_iter().enumerate() {
            // The rim of a flat cube has no area.
            if (0..3).any(|k| flat[k] && normal[k] == 0.0) {
                continue;
            }
            let Some(paint) = side(i) else { continue };
            let ring = corners.map(|c| {
                *verts.entry(c).or_insert_with(|| {
                    let p = [0, 1, 2].map(|k| ends[c[k]][k]);
                    self.vert(place(Vec3::from_array(p)))
                })
            });
            self.face(&ring, &paint);
        }
    }

    pub fn finish(self) -> Option<PolyMesh> {
        (!self.mesh.faces.is_empty()).then_some(self.mesh)
    }
}

/// A JSON number rounded to a ten-thousandth, without a needless `.0`.
pub(super) fn num(v: f64) -> serde_json::Value {
    let v = (v * 1e4).round() / 1e4;
    if v.fract() == 0.0 && v.abs() < 1e15 {
        (v as i64).into()
    } else {
        v.into()
    }
}

pub(super) fn nums<const N: usize>(v: [f64; N]) -> serde_json::Value {
    v.map(num).to_vec().into()
}

/// A fixed-size array of numbers from JSON.
pub(super) fn floats<const N: usize>(v: &serde_json::Value) -> Option<[f64; N]> {
    let list = v.as_array().filter(|a| a.len() >= N)?;
    let mut out = [0.0; N];
    for (o, v) in out.iter_mut().zip(list) {
        *o = v.as_f64().filter(|v| v.abs() < 1e6)?;
    }
    Some(out)
}
