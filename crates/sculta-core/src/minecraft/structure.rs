//! Block structures: Sponge `.schem`, Litematica `.litematic` and vanilla structure `.nbt`.

use super::blocks::{block_color, is_air, is_block_state, nearest_block};
use super::nbt::{self, Nbt};
use super::{components, to_minecraft, to_sculta, MinecraftOptions, Parts};
use crate::formats::{face_rgba_u8, fill_interior, MAX_IMPORT_FACES};
use crate::math::{Aabb, Vec3};
use crate::mesh::{Material, PolyMesh};
use crate::scene::Scene;
use std::collections::HashMap;

/// Largest grid read or written, in cells (a 512 x 256 x 256 build).
const MAX_CELLS: usize = 1 << 25;

const AIR: &str = "minecraft:air";

/// A dense box of blocks. Palette entry 0 is air; cells are ordered x, then z, then y.
#[derive(Debug)]
pub(crate) struct Blocks {
    name: String,
    /// World position of the lowest corner.
    origin: [i32; 3],
    size: [usize; 3],
    palette: Vec<String>,
    cells: Vec<u32>,
}

impl Blocks {
    fn new(name: &str, origin: [i32; 3], size: [usize; 3]) -> Result<Self, String> {
        let cells = size
            .iter()
            .try_fold(1usize, |n, &s| n.checked_mul(s))
            .filter(|&n| n > 0 && n <= MAX_CELLS && size.iter().all(|&s| s <= 32767))
            .ok_or_else(|| {
                format!(
                    "structure of {} x {} x {} blocks is empty or over the {MAX_CELLS} block limit",
                    size[0], size[1], size[2]
                )
            })?;
        Ok(Self {
            name: name.to_string(),
            origin,
            size,
            palette: vec![AIR.to_string()],
            cells: vec![0; cells],
        })
    }

    const fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.size[0] * (z + self.size[2] * y)
    }

    /// Every block but air, with its position.
    #[cfg(test)]
    pub fn list(&self) -> Vec<([usize; 3], String)> {
        let [w, _, l] = self.size;
        let solid = self
            .cells
            .iter()
            .enumerate()
            .filter(|(_, &c)| self.solid(c));
        solid
            .map(|(i, &c)| {
                (
                    [i % w, i / (w * l), i / w % l],
                    self.palette[c as usize].clone(),
                )
            })
            .collect()
    }

    fn solid(&self, cell: u32) -> bool {
        self.palette.get(cell as usize).is_some_and(|s| !is_air(s))
    }
}

/// The regions of a file in one box, or `None` when that box is too large.
pub(super) fn merged(name: &str, regions: &[Blocks]) -> Option<Blocks> {
    let low = [0, 1, 2].map(|k| regions.iter().map(|r| r.origin[k]).min().unwrap_or(0));
    let mut size = [0; 3];
    for r in regions {
        for k in 0..3 {
            let start = usize::try_from(i64::from(r.origin[k]) - i64::from(low[k])).ok()?;
            size[k] = size[k].max(start + r.size[k]);
        }
    }
    let mut out = Blocks::new(name, low, size).ok()?;
    for r in regions {
        let ids: Vec<u32> = r
            .palette
            .iter()
            .map(|state| {
                let found = out.palette.iter().position(|s| s == state);
                found.unwrap_or_else(|| {
                    out.palette.push(state.clone());
                    out.palette.len() - 1
                }) as u32
            })
            .collect();
        for (i, &cell) in r.cells.iter().enumerate() {
            if cell != 0 {
                let at = [
                    i % r.size[0],
                    i / (r.size[0] * r.size[2]),
                    i / r.size[0] % r.size[2],
                ];
                let [x, y, z] = [0, 1, 2].map(|k| at[k] + (r.origin[k] - low[k]) as usize);
                let i = out.index(x, y, z);
                out.cells[i] = ids[cell as usize];
            }
        }
    }
    Some(out)
}

/// The block a part, or one material of it, asks for by name: `minecraft:oak_log[axis=y]`.
fn named_block<'a>(part: &'a str, material: Option<&'a Material>) -> Option<&'a str> {
    // A second part of the same name gets a `_2` style suffix that is not a block, so the
    // material, which keeps its name, is asked first.
    material
        .map(|m| m.name.as_str())
        .into_iter()
        .chain([part])
        .find(|n| is_block_state(n))
}

/// The block a face asks for by name, or else the one closest to its colour.
pub(super) fn block_of(
    part: &str,
    mesh: &PolyMesh,
    fi: usize,
    nearest: &mut HashMap<[u8; 4], String>,
    data_version: i32,
) -> String {
    let material = mesh.materials.get(usize::from(mesh.faces[fi].mat_id));
    if let Some(state) = named_block(part, material) {
        return state.to_string();
    }
    let rgba = face_rgba_u8(mesh, fi, [199, 204, 214, 255]);
    nearest
        .entry(rgba)
        .or_insert_with(|| nearest_block(rgba, data_version))
        .clone()
}

/// Turn a scene into blocks: one block per metre, or `opts.blocks` along the longest side.
pub(super) fn from_scene(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Blocks, String> {
    let to_blocks = |v: Vec3| to_minecraft(v) * scene.unit.meters_per_unit();
    let mut bounds = Aabb::empty();
    let mut parts = Vec::new();
    // Later parts replace earlier ones where they overlap, as a script reads: walls, then windows.
    let mut nodes: Vec<_> = scene.placed_nodes().collect();
    nodes.sort_by_key(|n| scene.part_order.iter().position(|p| p == n.name));
    for node in nodes {
        let mut mesh = node.world_mesh().into_owned();
        for v in &mut mesh.verts {
            *v = to_blocks(*v);
        }
        for f in &mesh.faces {
            for &v in &f.verts {
                bounds.include(mesh.verts[v]);
            }
        }
        parts.push((node.name, mesh));
    }
    if !bounds.is_valid() {
        return Err("cannot export an empty scene to blocks".into());
    }
    if let Some(longest) = opts.blocks {
        let size = bounds.size();
        let scale = longest as f64 / size.x.max(size.y).max(size.z).max(1e-9);
        let min = bounds.min;
        for v in parts.iter_mut().flat_map(|(_, m)| &mut m.verts) {
            *v = (*v - min) * scale;
        }
        bounds.max = (bounds.max - min) * scale;
        bounds.min = Vec3::ZERO;
    }
    let (min, max) = (bounds.min.to_array(), bounds.max.to_array());
    if min.iter().chain(&max).any(|v| v.abs() > 3e7) {
        return Err("model is outside the Minecraft world; check its unit".into());
    }
    let shift = grid_shift(parts.iter().flat_map(|(_, m)| &m.verts));
    let corner = [0, 1, 2].map(|k| (min[k] - shift[k] + 1e-4).floor() + shift[k]);
    let size = [0, 1, 2].map(|k| (max[k] - corner[k] - 1e-4).ceil().max(1.0) as usize);
    let mut blocks = Blocks::new(name, corner.map(|v| v.floor() as i32), size)?;
    let corner = Vec3::from_array(corner);

    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut nearest: HashMap<[u8; 4], String> = HashMap::new();
    for (part, mesh) in &parts {
        let values: Vec<u32> = (0..mesh.faces.len())
            .map(|fi| {
                let state = block_of(part, mesh, fi, &mut nearest, opts.data_version);
                if is_air(&state) {
                    return 0;
                }
                *ids.entry(state).or_insert_with_key(|s| {
                    blocks.palette.push(s.clone());
                    (blocks.palette.len() - 1) as u32
                })
            })
            .collect();
        // Each shell is filled on its own, so overlapping solids add up instead of cancelling.
        let all: Vec<usize> = (0..mesh.faces.len()).collect();
        for shell in components(mesh, &all, true) {
            let tris: Vec<(Vec3, Vec3, Vec3, u32)> = shell
                .iter()
                .flat_map(|&fi| mesh.triangulate_face(fi).into_iter().map(move |t| (fi, t)))
                .map(|(fi, [a, b, c])| (mesh.verts[a], mesh.verts[b], mesh.verts[c], values[fi]))
                .collect();
            let mut filled = false;
            let mut cells = std::mem::take(&mut blocks.cells);
            fill_interior(&tris, corner, 1.0, size, |x, y, z, value| {
                filled = true;
                cells[blocks.index(x, y, z)] = value;
            });
            if !filled {
                mark_surface(&tris, corner, size, |x, y, z, value| {
                    cells[blocks.index(x, y, z)] = value;
                });
            }
            blocks.cells = cells;
        }
    }
    let count = blocks.cells.iter().filter(|&&c| c != 0).count();
    if count == 0 {
        return Err("model produced no blocks".into());
    }
    if count < 8 && opts.blocks.is_none() {
        warnings.push(format!(
            "only {count} block(s): one block is one metre; use --blocks to set the size in blocks"
        ));
    }
    Ok(blocks)
}

/// Offset of the block grid, `0..1` per axis, that puts most vertices on block borders. A wall
/// nine blocks long centred on the origin starts at -4.5 and still has to fill whole blocks.
fn grid_shift<'a>(verts: impl Iterator<Item = &'a Vec3>) -> [f64; 3] {
    let mut votes: [HashMap<u32, usize>; 3] = Default::default();
    for v in verts {
        for (axis, c) in votes.iter_mut().zip(v.to_array()) {
            // Thousandths of a block; 0.9999 and 0 are the same offset.
            *axis
                .entry((c.rem_euclid(1.0) * 1e3).round() as u32 % 1000)
                .or_default() += 1;
        }
    }
    votes.map(|axis| {
        let best = axis
            .into_iter()
            .max_by_key(|&(at, n)| (n, std::cmp::Reverse(at)));
        best.map_or(0.0, |(at, _)| f64::from(at) / 1e3)
    })
}

/// Mark every cell a surface passes through, for sheets and solids thinner than a block.
pub(super) fn mark_surface<T: Copy>(
    tris: &[(Vec3, Vec3, Vec3, T)],
    corner: Vec3,
    size: [usize; 3],
    mut put: impl FnMut(usize, usize, usize, T),
) {
    for &(a, b, c, value) in tris {
        let longest = (b - a).len().max((c - b).len()).max((a - c).len());
        let n = (longest * 2.0).ceil().clamp(1.0, 4096.0) as usize;
        for i in 0..n {
            for j in 0..n - i {
                // Centres of a regular split, so a face on a cell border stays on one side.
                let (u, v) = (
                    (i as f64 + 1.0 / 3.0) / n as f64,
                    (j as f64 + 1.0 / 3.0) / n as f64,
                );
                let p = (a + (b - a) * u + (c - a) * v - corner).to_array();
                let cell = [0, 1, 2].map(|k| (p[k].max(0.0) as usize).min(size[k] - 1));
                put(cell[0], cell[1], cell[2], value);
            }
        }
    }
}

/// Exposed faces of every structure, one part each and one material per block state.
pub(super) fn to_parts(structures: &[Blocks]) -> Result<Parts, String> {
    // Outward direction and counter-clockwise corners of each side of the unit cube.
    const SIDES: [([i32; 3], [[usize; 3]; 4]); 6] = [
        ([1, 0, 0], [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]]),
        ([-1, 0, 0], [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]]),
        ([0, 1, 0], [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]]),
        ([0, -1, 0], [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]),
        ([0, 0, 1], [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]]),
        ([0, 0, -1], [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]]),
    ];
    let mut parts = Vec::new();
    let mut faces = 0;
    for s in structures {
        let mut mesh = PolyMesh::new();
        let mut welded: HashMap<[usize; 3], usize> = HashMap::new();
        let mut materials: HashMap<u32, (u16, [f32; 4])> = HashMap::new();
        for (i, &cell) in s.cells.iter().enumerate() {
            if !s.solid(cell) {
                continue;
            }
            let at = [
                i % s.size[0],
                i / (s.size[0] * s.size[2]),
                i / s.size[0] % s.size[2],
            ];
            for (dir, corners) in SIDES {
                let beside = [0, 1, 2].map(|k| at[k].wrapping_add_signed(dir[k] as isize));
                if (0..3).all(|k| beside[k] < s.size[k])
                    && s.solid(s.cells[s.index(beside[0], beside[1], beside[2])])
                {
                    continue;
                }
                faces += 1;
                if faces > MAX_IMPORT_FACES {
                    return Err(format!(
                        "structure shows more than {MAX_IMPORT_FACES} block faces; import a smaller region"
                    ));
                }
                let ring = corners.map(|c| {
                    let p = [0, 1, 2].map(|k| at[k] + c[k]);
                    *welded.entry(p).or_insert_with(|| {
                        let world = [0, 1, 2].map(|k| p[k] as f64 + f64::from(s.origin[k]));
                        mesh.add_vert(to_sculta(Vec3::from_array(world)))
                    })
                });
                let state = &s.palette[cell as usize];
                let (mat_id, color) = *materials.entry(cell).or_insert_with(|| {
                    let color = block_color(state).map(|c| f32::from(c) / 255.0);
                    let id = mesh.add_material(Material {
                        name: state.clone(),
                        color,
                        roughness: 0.9,
                        ..Default::default()
                    });
                    (id, color)
                });
                let f = mesh.add_face(ring, 0, Some("imported"));
                mesh.faces[f].mat_id = mat_id;
                mesh.faces[f].colors = vec![color; 4];
            }
        }
        if !mesh.faces.is_empty() {
            parts.push((s.name.clone(), String::new(), mesh));
        }
    }
    if parts.is_empty() {
        return Err("structure contains no blocks".into());
    }
    Ok(parts)
}

fn compound<const N: usize>(fields: [(&str, Nbt); N]) -> Nbt {
    Nbt::Compound(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn string(s: &str) -> Nbt {
    Nbt::String(s.to_string())
}

/// `minecraft:oak_log[axis=y]` as the `{Name, Properties}` compound of palettes.
fn state_to_nbt(state: &str) -> Nbt {
    let (name, props) = state.split_once('[').unwrap_or((state, ""));
    let mut fields = vec![("Name".to_string(), string(name))];
    if !props.is_empty() {
        let props = props.trim_end_matches(']').split(',');
        let props = props
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), string(v)));
        fields.push(("Properties".to_string(), Nbt::Compound(props.collect())));
    }
    Nbt::Compound(fields)
}

fn state_from_nbt(entry: &Nbt) -> Result<String, String> {
    let name = entry.get("Name").and_then(Nbt::as_str);
    let mut state = name.ok_or("block palette entry has no Name")?.to_string();
    if let Some(Nbt::Compound(props)) = entry.get("Properties") {
        let props: Vec<String> = props
            .iter()
            .filter_map(|(k, v)| Some(format!("{k}={}", v.as_str()?)))
            .collect();
        if !props.is_empty() {
            state = format!("{state}[{}]", props.join(","));
        }
    }
    Ok(state)
}

/// Sponge schematic version 2, which every WorldEdit since Minecraft 1.13 loads.
pub(super) fn write_schem(s: &Blocks, opts: &MinecraftOptions) -> Result<Vec<u8>, String> {
    let mut data = Vec::with_capacity(s.cells.len());
    for &cell in &s.cells {
        let mut v = cell;
        while v >= 0x80 {
            data.push(v as u8 | 0x80);
            v >>= 7;
        }
        data.push(v as u8);
    }
    let palette = s
        .palette
        .iter()
        .enumerate()
        .map(|(i, state)| (state.clone(), Nbt::Int(i as i32)))
        .collect();
    let [w, h, l] = s.size.map(|n| Nbt::Short(n as i16));
    let root = compound([
        ("Version", Nbt::Int(2)),
        ("DataVersion", Nbt::Int(opts.data_version)),
        ("Metadata", compound([("Name", string(&s.name))])),
        ("Width", w),
        ("Height", h),
        ("Length", l),
        ("Offset", Nbt::IntArray(s.origin.to_vec())),
        ("PaletteMax", Nbt::Int(s.palette.len() as i32)),
        ("Palette", Nbt::Compound(palette)),
        ("BlockData", Nbt::ByteArray(data)),
        ("BlockEntities", Nbt::List(Vec::new())),
    ]);
    nbt::write_gzip("Schematic", &root)
}

/// Bits per block of a litematic region: enough for the palette, and at least two.
const fn litematic_bits(palette: usize) -> usize {
    let bits = (usize::BITS - palette.saturating_sub(1).leading_zeros()) as usize;
    if bits < 2 {
        2
    } else {
        bits
    }
}

pub(super) fn write_litematic(s: &Blocks, opts: &MinecraftOptions) -> Result<Vec<u8>, String> {
    let xyz = |v: [i32; 3]| {
        compound([
            ("x", Nbt::Int(v[0])),
            ("y", Nbt::Int(v[1])),
            ("z", Nbt::Int(v[2])),
        ])
    };
    let bits = litematic_bits(s.palette.len());
    let mut longs = vec![0u64; (s.cells.len() * bits).div_ceil(64)];
    for (i, &cell) in s.cells.iter().enumerate() {
        let (word, shift) = (i * bits / 64, i * bits % 64);
        longs[word] |= u64::from(cell) << shift;
        if shift + bits > 64 {
            longs[word + 1] |= u64::from(cell) >> (64 - shift);
        }
    }
    let size = s.size.map(|n| n as i32);
    let blocks = s.cells.iter().filter(|&&c| s.solid(c)).count();
    let region = compound([
        ("Position", xyz([0; 3])),
        ("Size", xyz(size)),
        (
            "BlockStatePalette",
            Nbt::List(s.palette.iter().map(|p| state_to_nbt(p)).collect()),
        ),
        ("Entities", Nbt::List(Vec::new())),
        ("TileEntities", Nbt::List(Vec::new())),
        ("PendingBlockTicks", Nbt::List(Vec::new())),
        ("PendingFluidTicks", Nbt::List(Vec::new())),
        (
            "BlockStates",
            Nbt::LongArray(longs.into_iter().map(|v| v as i64).collect()),
        ),
    ]);
    let root = compound([
        ("Version", Nbt::Int(6)),
        ("SubVersion", Nbt::Int(1)),
        ("MinecraftDataVersion", Nbt::Int(opts.data_version)),
        (
            "Metadata",
            compound([
                ("Name", string(&s.name)),
                ("Author", string("Sculta")),
                ("Description", string("")),
                ("RegionCount", Nbt::Int(1)),
                ("TotalVolume", Nbt::Int(s.cells.len() as i32)),
                ("TotalBlocks", Nbt::Int(blocks as i32)),
                ("TimeCreated", Nbt::Long(0)),
                ("TimeModified", Nbt::Long(0)),
                ("EnclosingSize", xyz(size)),
            ]),
        ),
        ("Regions", Nbt::Compound(vec![(s.name.clone(), region)])),
    ]);
    nbt::write_gzip("", &root)
}

/// Vanilla structure template. Air is left out, so pasting it keeps what is already there.
pub(super) fn write_structure(
    s: &Blocks,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    if s.size.iter().any(|&n| n > 48) {
        warnings.push(format!(
            "{} x {} x {} blocks: a structure block loads at most 48 per side; use `/place template` instead",
            s.size[0], s.size[1], s.size[2]
        ));
    }
    let ints = |v: [usize; 3]| Nbt::List(v.map(|n| Nbt::Int(n as i32)).to_vec());
    let mut blocks = Vec::new();
    for y in 0..s.size[1] {
        for z in 0..s.size[2] {
            for x in 0..s.size[0] {
                let cell = s.cells[s.index(x, y, z)];
                if s.solid(cell) {
                    blocks.push(compound([
                        ("pos", ints([x, y, z])),
                        ("state", Nbt::Int(cell as i32 - 1)),
                    ]));
                }
            }
        }
    }
    let root = compound([
        ("DataVersion", Nbt::Int(opts.data_version)),
        ("size", ints(s.size)),
        (
            "palette",
            Nbt::List(s.palette[1..].iter().map(|p| state_to_nbt(p)).collect()),
        ),
        ("blocks", Nbt::List(blocks)),
        ("entities", Nbt::List(Vec::new())),
    ]);
    nbt::write_gzip("", &root)
}

/// Read any of the supported structure files; the layout is recognised from its fields.
pub(super) fn read(bytes: &[u8]) -> Result<Vec<Blocks>, String> {
    let (_, root) = nbt::read(bytes)?;
    if let Some(Nbt::Compound(regions)) = root.get("Regions") {
        return regions.iter().map(|(n, r)| read_region(n, r)).collect();
    }
    if root.get("blocks").is_some() && root.get("size").is_some() {
        return read_template(&root).map(|s| vec![s]);
    }
    let schem = root.get("Schematic").unwrap_or(&root);
    if schem.get("Version").is_some() {
        return read_schem(schem).map(|s| vec![s]);
    }
    if root.get("Materials").is_some() {
        return Err(
            "legacy MCEdit .schematic files use numeric block ids; load it in WorldEdit and save it as .schem"
                .into(),
        );
    }
    Err("not a .schem, .litematic or structure .nbt file".into())
}

fn field<'a>(tag: &'a Nbt, key: &str) -> Result<&'a Nbt, String> {
    tag.get(key)
        .ok_or_else(|| format!("structure has no '{key}'"))
}

fn int(tag: &Nbt, key: &str) -> Result<i32, String> {
    let v = field(tag, key)?
        .as_i64()
        .and_then(|v| i32::try_from(v).ok());
    v.ok_or_else(|| format!("structure field '{key}' is not an integer"))
}

fn read_schem(root: &Nbt) -> Result<Blocks, String> {
    // Unsigned shorts stored in a signed tag.
    let side = |key| int(root, key).map(|v| (v & 0xFFFF) as usize);
    let size = [side("Width")?, side("Height")?, side("Length")?];
    let origin = match root.get("Offset") {
        Some(Nbt::IntArray(v)) if v.len() == 3 => [v[0], v[1], v[2]],
        _ => [0; 3],
    };
    let name = root.get("Metadata").and_then(|m| m.get("Name"));
    let name = name.and_then(Nbt::as_str).filter(|n| !n.is_empty());
    let mut out = Blocks::new(name.unwrap_or("schematic"), origin, size)?;
    // Version 3 nests the block container and renames its data.
    let (holder, data) = match root.get("Blocks") {
        Some(blocks) => (blocks, "Data"),
        None => (root, "BlockData"),
    };
    let Nbt::Compound(palette) = field(holder, "Palette")? else {
        return Err("schematic palette is not a compound".into());
    };
    let mut remap = HashMap::new();
    for (state, id) in palette {
        let id = id
            .as_i64()
            .ok_or("schematic palette id is not an integer")?;
        out.palette.push(state.clone());
        remap.insert(id, (out.palette.len() - 1) as u32);
    }
    let Nbt::ByteArray(data) = field(holder, data)? else {
        return Err("schematic block data is not a byte array".into());
    };
    let mut bytes = data.iter();
    for cell in &mut out.cells {
        let mut id = 0i64;
        for shift in (0..).step_by(7) {
            let &b = bytes.next().ok_or("schematic block data is too short")?;
            if shift > 28 {
                return Err("schematic block id is too long".into());
            }
            id |= i64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        *cell = *remap
            .get(&id)
            .ok_or("schematic block id is not in the palette")?;
    }
    Ok(out)
}

fn read_palette(tag: &Nbt, out: &mut Blocks) -> Result<(), String> {
    for entry in tag.as_list().ok_or("block palette is not a list")? {
        out.palette.push(state_from_nbt(entry)?);
    }
    Ok(())
}

fn read_region(name: &str, region: &Nbt) -> Result<Blocks, String> {
    let xyz = |key: &str| -> Result<[i32; 3], String> {
        let tag = field(region, key)?;
        Ok([int(tag, "x")?, int(tag, "y")?, int(tag, "z")?])
    };
    // A negative size grows towards negative coordinates from the position.
    let (position, size) = (xyz("Position")?, xyz("Size")?);
    let origin = [0, 1, 2].map(|k| position[k].saturating_add(size[k].saturating_add(1).min(0)));
    let size = size.map(|n| n.unsigned_abs() as usize);
    let mut out = Blocks::new(name, origin, size)?;
    read_palette(field(region, "BlockStatePalette")?, &mut out)?;
    let Nbt::LongArray(longs) = field(region, "BlockStates")? else {
        return Err("litematic BlockStates is not a long array".into());
    };
    // Entry 0 of `out.palette` is ours, so ids move up by one.
    let bits = litematic_bits(out.palette.len() - 1);
    if longs.len() < (out.cells.len() * bits).div_ceil(64) {
        return Err("litematic BlockStates is too short".into());
    }
    for (i, cell) in out.cells.iter_mut().enumerate() {
        let (word, shift) = (i * bits / 64, i * bits % 64);
        let mut v = longs[word] as u64 >> shift;
        if shift + bits > 64 {
            v |= (longs[word + 1] as u64) << (64 - shift);
        }
        *cell = (v & ((1 << bits) - 1)) as u32 + 1;
    }
    if out.cells.iter().any(|&c| c as usize >= out.palette.len()) {
        return Err("litematic block id is not in the palette".into());
    }
    Ok(out)
}

fn read_template(root: &Nbt) -> Result<Blocks, String> {
    let triple = |tag: &Nbt| -> Option<[usize; 3]> {
        let v = tag.as_list().filter(|v| v.len() == 3)?;
        let at = |i: usize| v[i].as_i64().and_then(|n| usize::try_from(n).ok());
        Some([at(0)?, at(1)?, at(2)?])
    };
    let size = triple(field(root, "size")?).ok_or("structure size is not three integers")?;
    let mut out = Blocks::new("structure", [0; 3], size)?;
    // Shipwrecks and the like carry several interchangeable palettes; the first one will do.
    let palettes = root.get("palettes").and_then(Nbt::as_list);
    let palette = match palettes.and_then(<[Nbt]>::first) {
        Some(first) => first,
        None => field(root, "palette")?,
    };
    read_palette(palette, &mut out)?;
    for block in field(root, "blocks")?.as_list().unwrap_or_default() {
        let pos = triple(field(block, "pos")?).filter(|p| (0..3).all(|k| p[k] < size[k]));
        let [x, y, z] = pos.ok_or("structure block lies outside its size")?;
        let state = int(block, "state")?;
        let id = usize::try_from(state).ok().map(|s| s + 1);
        let id = id.filter(|&s| s < out.palette.len());
        let cell = out.index(x, y, z);
        out.cells[cell] = id.ok_or("structure block state is not in the palette")? as u32;
    }
    Ok(out)
}
