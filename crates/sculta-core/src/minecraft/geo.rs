//! Bedrock geometry (`.geo.json`), the model format GeckoLib also loads.
//!
//! The file mirrors X, so a right arm sits at negative X, and flips the sign of X and Y angles.

use super::model::{
    floats, from_scene, num, nums, side_uvs, turn, used_pivots, Builder, Image, Limits, Painted,
    SIDES,
};
use super::{to_sculta, Assets, Imported, MinecraftOptions, PIXELS};
use crate::math::Vec3;
use crate::mesh::Pivot;
use crate::scene::Scene;
use serde_json::{json, Map, Value};
use smallvec::SmallVec;
use std::collections::HashMap;

pub(super) fn write(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let limits = Limits {
        meshes: true,
        rotation: &|_| true,
        blocks: false,
    };
    let model = from_scene(scene, opts, &limits, warnings)?;
    let size = model.atlas.size.map(|s| s as f64);
    let mirrored = |v: [f64; 3]| [-v[0], v[1], v[2]];
    let mut turned_uv = false;
    // Half width and height range of the whole model, for the culling box.
    let (mut reach, mut low, mut high) = (0.0f64, 0.0f64, 0.0f64);

    let mut bones = Vec::new();
    for bone in &model.bones {
        let mut out = json!({ "name": bone.name, "pivot": nums(mirrored(bone.pivot.to_array())) });
        if let Some(parent) = bone.parent {
            out["parent"] = model.bones[parent].name.clone().into();
        }
        let mut cubes = Vec::new();
        for cube in &bone.cubes {
            let extent = [0, 1, 2].map(|k| cube.to[k] - cube.from[k]);
            let mut faces = Map::new();
            for ((side, normal, _), uv) in SIDES.into_iter().zip(&cube.sides) {
                let Some(uv) = uv else { continue };
                let [mut l, mut t, mut r, mut b] = uv.pixels(&model.atlas);
                // Top and bottom are stored turned half way round.
                if normal[1] != 0.0 {
                    (l, t, r, b) = (r, b, l, t);
                }
                let mut face = json!({ "uv": nums([l, t]), "uv_size": nums([r - l, b - t]) });
                if uv.rotation != 0 {
                    turned_uv = true;
                    face["uv_rotation"] = uv.rotation.into();
                }
                faces.insert(side.to_string(), face);
            }
            let mut item = json!({
                "origin": nums([-cube.to[0], cube.from[1], cube.from[2]]),
                "size": nums(extent),
                "uv": faces,
            });
            if cube.rotation != [0.0; 3] {
                let [x, y, z] = cube.rotation;
                item["pivot"] = nums(mirrored(cube.center()));
                item["rotation"] = nums([-x, -y, z]);
            }
            cubes.push(item);
            let radius = Vec3::from_array(extent).len() / 2.0;
            let [x, y, z] = cube.center();
            reach = reach.max(x.abs().max(z.abs()) + radius);
            (low, high) = (low.min(y - radius), high.max(y + radius));
        }
        if !cubes.is_empty() {
            out["cubes"] = cubes.into();
        }
        if !bone.faces.is_empty() {
            let mut positions = Pool::default();
            let mut normals = Pool::default();
            let mut uvs = Pool::default();
            let mut polys = Vec::new();
            for face in &bone.faces {
                let mut poly: Vec<Value> = face
                    .iter()
                    .map(|c| {
                        let p = c.position;
                        reach = reach.max(p.x.abs().max(p.z.abs()));
                        (low, high) = (low.min(p.y), high.max(p.y));
                        let [u, v] = c.pixel(&model.atlas);
                        json!([
                            positions.add(mirrored(p.to_array())),
                            normals.add(mirrored(c.normal.to_array())),
                            // Normalised, measured from the bottom left corner.
                            uvs.add([u / size[0], 1.0 - v / size[1]]),
                        ])
                    })
                    .collect();
                // The game reads every polygon as a quad: close triangles on their last corner.
                if let ([_, _, last], 3) = (&poly[..], poly.len()) {
                    let last = last.clone();
                    poly.push(last);
                }
                polys.push(Value::from(poly));
            }
            out["poly_mesh"] = json!({
                "normalized_uvs": true,
                "positions": positions.values,
                "normals": normals.values,
                "uvs": uvs.values,
                "polys": polys,
            });
        }
        bones.push(out);
    }
    if model.bones.iter().any(|b| !b.faces.is_empty()) {
        warnings.push(
            "free-form parts use poly_mesh, which Bedrock draws and GeckoLib ignores; pass --cubes for GeckoLib"
                .into(),
        );
    }
    if turned_uv {
        warnings.push("a rotated texture needs format 1.21.0, which GeckoLib 4 rejects".into());
    }
    let document = json!({
        "format_version": if turned_uv { "1.21.0" } else { "1.12.0" },
        "minecraft:geometry": [{
            "description": {
                "identifier": format!("geometry.{name}"),
                "texture_width": model.atlas.size[0],
                "texture_height": model.atlas.size[1],
                "visible_bounds_width": num((reach * 2.0 / PIXELS).ceil() + 1.0),
                "visible_bounds_height": num(((high - low) / PIXELS).ceil() + 1.0),
                "visible_bounds_offset": nums([0.0, (high + low) / 2.0 / PIXELS, 0.0]),
            },
            "bones": bones,
        }],
    });
    let bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    Ok((bytes, Some(model.atlas.png)))
}

/// Values stored once and referred to by index.
#[derive(Default)]
struct Pool {
    values: Vec<Value>,
    index: HashMap<Vec<i64>, usize>,
}

impl Pool {
    fn add<const N: usize>(&mut self, v: [f64; N]) -> usize {
        // A millionth is far below one texel or a visible distance.
        let key: Vec<i64> = v.iter().map(|x| (x * 1e6).round() as i64).collect();
        *self.index.entry(key).or_insert_with_key(|key| {
            let rounded: Vec<f64> = key.iter().map(|&x| x as f64 / 1e6).collect();
            self.values.push(rounded.into());
            self.values.len() - 1
        })
    }
}

/// The geometry object of a current file, or of one from before format 1.12.
fn geometry(json: &Value) -> Option<(&Value, bool)> {
    if let Some(first) = json["minecraft:geometry"].get(0) {
        return Some((first, false));
    }
    let mut fields = json.as_object()?.iter();
    fields
        .find(|(k, v)| k.starts_with("geometry.") && v.is_object())
        .map(|(_, v)| (v, true))
}

pub(super) fn is_geometry(json: &Value) -> bool {
    geometry(json).is_some()
}

/// A bone's pivot and rest angles, out of the mirrored file space.
struct Joint {
    parent: Option<usize>,
    pivot: Vec3,
    degrees: [f64; 3],
}

fn unmirror(v: [f64; 3]) -> Vec3 {
    Vec3::new(-v[0], v[1], v[2])
}

fn angles(v: &Value) -> [f64; 3] {
    let [x, y, z] = floats(v).unwrap_or([0.0; 3]);
    [-x, -y, z]
}

pub(super) fn read(json: &Value, assets: Assets) -> Result<Imported, String> {
    let mut warnings = Vec::new();
    let (geometry, old) = geometry(json).ok_or("no geometry in this file")?;
    let sizes = if old {
        [&geometry["texturewidth"], &geometry["textureheight"]]
    } else {
        let d = &geometry["description"];
        [&d["texture_width"], &d["texture_height"]]
    };
    let sizes = sizes.map(|v| v.as_f64().filter(|v| *v >= 1.0).unwrap_or(64.0));
    let image = Image::new("texture", assets("textures", ""), sizes, &mut warnings);
    let bones = geometry["bones"]
        .as_array()
        .ok_or("geometry has no bones")?;
    let name_of = |b: &Value| b["name"].as_str().unwrap_or("bone").to_string();
    let index: HashMap<String, usize> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (name_of(b), i))
        .collect();
    let joints: Vec<Joint> = bones
        .iter()
        .map(|b| Joint {
            parent: b["parent"].as_str().and_then(|p| index.get(p)).copied(),
            pivot: unmirror(floats(&b["pivot"]).unwrap_or([0.0; 3])),
            degrees: angles(&b["rotation"]),
        })
        .collect();

    let (mut parts, mut pivots) = (Vec::new(), Vec::new());
    for (i, bone) in bones.iter().enumerate() {
        // Ancestors from this bone up; a damaged file could loop.
        let mut chain = vec![i];
        while let Some(up) = joints[chain[chain.len() - 1]].parent {
            if chain.contains(&up) {
                return Err(format!("bone '{}' is its own ancestor", name_of(bone)));
            }
            chain.push(up);
        }
        let pose = |mut p: Vec3, chain: &[usize]| {
            for &j in chain {
                p = turn(p, joints[j].pivot, joints[j].degrees);
            }
            p
        };
        let mut builder = Builder::default();
        for cube in bone["cubes"].as_array().into_iter().flatten() {
            add_cube(&mut builder, bone, cube, &image, |p| pose(p, &chain))?;
        }
        if bone["poly_mesh"].is_object() {
            add_mesh(&mut builder, &bone["poly_mesh"], &image, |p| {
                pose(p, &chain)
            })?;
        }
        let pivot = to_sculta(pose(joints[i].pivot, &chain[1..])) * (1.0 / PIXELS);
        let path: Vec<String> = chain.iter().rev().map(|&j| name_of(&bones[j])).collect();
        pivots.push((path.join("/"), pivot));
        let Some(mut mesh) = builder.finish() else {
            continue;
        };
        mesh.pivot = Some(Pivot::Point(pivot.to_array()));
        let group = &path[..path.len() - 1];
        parts.push((name_of(bone), group.join("/"), mesh));
    }
    if parts.is_empty() {
        return Err("geometry has no cubes or meshes".into());
    }
    Ok(Imported {
        animations: Default::default(),
        pivots: used_pivots(&parts, pivots),
        parts,
        warnings,
        blocks: None,
    })
}

fn add_cube(
    builder: &mut Builder,
    bone: &Value,
    cube: &Value,
    image: &Image,
    pose: impl Fn(Vec3) -> Vec3,
) -> Result<(), String> {
    let origin: [f64; 3] = floats(&cube["origin"]).ok_or("cube has no valid 'origin'")?;
    let size: [f64; 3] = floats(&cube["size"]).ok_or("cube has no valid 'size'")?;
    let grow = cube["inflate"]
        .as_f64()
        .or_else(|| bone["inflate"].as_f64())
        .unwrap_or(0.0);
    let from = [
        -(origin[0] + size[0]) - grow,
        origin[1] - grow,
        origin[2] - grow,
    ];
    let to = [0, 1, 2].map(|k| from[k] + size[k] + 2.0 * grow);
    let pivot = unmirror(floats(&cube["pivot"]).unwrap_or([0.0; 3]));
    let degrees = angles(&cube["rotation"]);
    let mirror = cube["mirror"]
        .as_bool()
        .or_else(|| bone["mirror"].as_bool())
        == Some(true);
    let place = |p: Vec3| pose(turn(p, pivot, degrees));

    if let Some([u, v]) = floats::<2>(&cube["uv"]) {
        // Box UV: the six sides unfolded around one corner of the texture, in whole pixels.
        let [w, h, d] = size.map(f64::floor);
        builder.cube(from, to, place, |side| {
            let [x, y, sw, sh] = match SIDES[side].0 {
                "north" => [d, d, w, h],
                "south" => [d * 2.0 + w, d, w, h],
                // Mirroring swaps the two ends.
                "east" if !mirror => [0.0, d, d, h],
                "west" if mirror => [0.0, d, d, h],
                "east" | "west" => [d + w, d, d, h],
                "up" => [d + w, d, -w, -d],
                _ => [d + w * 2.0, 0.0, -w, d],
            };
            let mut uv = [u + x, v + y, u + x + sw, v + y + sh];
            if mirror {
                uv.swap(0, 2);
            }
            Some(Painted {
                image,
                uvs: side_uvs(uv, 0),
            })
        });
    } else {
        builder.cube(from, to, place, |side| {
            let (key, normal, _) = SIDES[side];
            let face = cube["uv"].get(key)?;
            let [u, v]: [f64; 2] = floats(&face["uv"])?;
            let [w, h] = floats(&face["uv_size"]).unwrap_or(match normal.map(|n| n != 0.0) {
                [true, _, _] => [size[2], size[1]],
                [_, true, _] => [size[0], size[2]],
                _ => [size[0], size[1]],
            });
            let uv = if normal[1] == 0.0 {
                [u, v, u + w, v + h]
            } else {
                [u + w, v + h, u, v]
            };
            Some(Painted {
                image,
                uvs: side_uvs(uv, face["uv_rotation"].as_i64().unwrap_or(0)),
            })
        });
    }
    Ok(())
}

fn add_mesh(
    builder: &mut Builder,
    mesh: &Value,
    image: &Image,
    pose: impl Fn(Vec3) -> Vec3,
) -> Result<(), String> {
    let bad = || "damaged poly_mesh".to_string();
    let list = |key: &str| mesh[key].as_array().ok_or_else(bad);
    let mut verts = Vec::new();
    for p in list("positions")? {
        verts.push(builder.vert(pose(unmirror(floats(p).ok_or_else(bad)?))));
    }
    let uvs = list("uvs")?;
    let scale = if mesh["normalized_uvs"] == true {
        image.size
    } else {
        [1.0, 1.0]
    };
    // `polys` is a list of polygons, or the name of the way consecutive corners are grouped.
    let named: Vec<Value>;
    let polys = match mesh["polys"].as_str() {
        Some(kind) => {
            let n = if kind == "tri_list" { 3 } else { 4 };
            named = (0..verts.len() / n)
                .map(|i| (i * n..(i + 1) * n).map(|c| json!([c, c, c])).collect())
                .collect();
            &named
        }
        None => list("polys")?,
    };
    for poly in polys {
        let mut ring: SmallVec<[usize; 4]> = SmallVec::new();
        let mut corners = SmallVec::new();
        for corner in poly.as_array().ok_or_else(bad)? {
            let at = |k: usize| corner[k].as_u64().map(|i| i as usize);
            let vert = at(0).and_then(|i| verts.get(i)).ok_or_else(bad)?;
            let uv = at(2)
                .and_then(|i| uvs.get(i))
                .and_then(floats::<2>)
                .ok_or_else(bad)?;
            if !ring.contains(vert) {
                ring.push(*vert);
                corners.push([uv[0] * scale[0], image.size[1] - uv[1] * scale[1]]);
            }
        }
        if ring.len() >= 3 {
            builder.face(
                &ring,
                &Painted {
                    image,
                    uvs: corners,
                },
            );
        }
    }
    Ok(())
}
