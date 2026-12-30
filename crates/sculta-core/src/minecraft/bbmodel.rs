//! Blockbench projects (`.bbmodel`), written in the generic format with the texture inside.

use super::animation::{self, Target};
use super::model::{
    floats, from_scene, num, nums, side_uvs, turn, used_pivots, Builder, Image, Limits, Painted,
    SIDES,
};
use super::{to_sculta, Imported, MinecraftOptions, PIXELS};
use crate::codecs::{base64_decode, base64_encode};
use crate::math::Vec3;
use crate::mesh::Pivot;
use crate::scene::Scene;
use serde_json::{json, Map, Value};
use smallvec::SmallVec;
use std::collections::HashMap;

const DATA_URI: &str = "data:image/png;base64,";
const MAX_TEXTURE_BYTES: usize = 64 * 1024 * 1024;

fn uuid(n: usize) -> String {
    format!("{n:08x}-5c17-4a00-8000-{n:012x}")
}

pub(super) fn write(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let limits = Limits {
        meshes: true,
        rotation: &|_| true,
        blocks: false,
    };
    let model = from_scene(scene, opts, &limits, warnings)?;
    let mut elements = Vec::new();
    // Children of each bone, elements first.
    let mut children: Vec<Vec<Value>> = vec![Vec::new(); model.bones.len()];
    for (b, bone) in model.bones.iter().enumerate() {
        for cube in &bone.cubes {
            let mut faces = Map::new();
            for ((side, _, _), uv) in SIDES.into_iter().zip(&cube.sides) {
                let face = match uv {
                    Some(uv) => json!({
                        "uv": nums(uv.pixels(&model.atlas)),
                        "rotation": uv.rotation,
                        "texture": 0,
                    }),
                    None => json!({ "uv": [0, 0, 0, 0], "texture": null }),
                };
                faces.insert(side.to_string(), face);
            }
            let id = uuid(elements.len() + 1);
            elements.push(json!({
                "name": bone.name,
                "type": "cube",
                "uuid": id,
                "box_uv": false,
                "autouv": 0,
                "from": nums(cube.from),
                "to": nums(cube.to),
                "origin": nums(cube.center()),
                "rotation": nums(cube.rotation),
                "faces": faces,
            }));
            children[b].push(id.into());
        }
        if !bone.faces.is_empty() {
            let mut vertices = Map::new();
            let mut index: HashMap<[u64; 3], String> = HashMap::new();
            let mut faces = Map::new();
            for (i, face) in bone.faces.iter().enumerate() {
                let mut ids: Vec<String> = Vec::new();
                let mut uv = Map::new();
                for corner in face {
                    let p = corner.position.to_array();
                    let id = index.entry(p.map(f64::to_bits)).or_insert_with(|| {
                        let id = format!("v{}", vertices.len());
                        let local = corner.position - bone.pivot;
                        vertices.insert(id.clone(), nums(local.to_array()));
                        id
                    });
                    uv.insert(id.clone(), nums(corner.pixel(&model.atlas)));
                    ids.push(id.clone());
                }
                faces.insert(
                    format!("f{i}"),
                    json!({ "uv": uv, "vertices": ids, "texture": 0 }),
                );
            }
            let id = uuid(elements.len() + 1);
            elements.push(json!({
                "name": bone.name,
                "type": "mesh",
                "uuid": id,
                "origin": nums(bone.pivot.to_array()),
                "rotation": [0, 0, 0],
                "vertices": vertices,
                "faces": faces,
            }));
            children[b].push(id.into());
        }
    }
    let mut outliner = Vec::new();
    // Parents always come before their children in `bones`, so going backwards every group is
    // complete by the time it moves into its parent.
    for (b, bone) in model.bones.iter().enumerate().rev() {
        let mut inside = std::mem::take(&mut children[b]);
        // Groups were added last to first, after the elements.
        let first_group = inside
            .iter()
            .position(Value::is_object)
            .unwrap_or(inside.len());
        inside[first_group..].reverse();
        let group = json!({
            "name": bone.name,
            "uuid": uuid(0x0100_0000 + b),
            "origin": nums(bone.pivot.to_array()),
            "rotation": [0, 0, 0],
            "export": true,
            "isOpen": false,
            "visibility": true,
            "children": inside,
        });
        match bone.parent {
            Some(parent) => children[parent].push(group),
            None => outliner.push(group),
        }
    }
    outliner.reverse();
    let mut animations = Vec::new();
    let mut last_key = 0x0300_0000;
    for (i, (name, clip)) in scene.animations().iter().enumerate() {
        let mut animators = Map::new();
        for (target, motion) in &clip.bones {
            let Some(b) = model.bones.iter().position(|b| b.name == *target) else {
                continue;
            };
            let mut keyframes = Vec::new();
            for (channel, keys) in animation::channels(motion, scene) {
                for (time, v) in keys {
                    let [x, y, z] = v.map(num);
                    last_key += 1;
                    keyframes.push(json!({
                        "channel": channel,
                        "data_points": [{ "x": x, "y": y, "z": z }],
                        "uuid": uuid(last_key),
                        "time": num(time),
                        "color": -1,
                        "interpolation": "linear",
                    }));
                }
            }
            animators.insert(
                uuid(0x0100_0000 + b),
                json!({ "name": target, "type": "bone", "keyframes": keyframes }),
            );
        }
        animations.push(json!({
            "uuid": uuid(0x0400_0000 + i),
            "name": name,
            "loop": if clip.looped { "loop" } else { "once" },
            "override": false,
            "length": num(clip.length),
            "snapping": 24,
            "animators": animators,
        }));
    }
    let [width, height] = model.atlas.size;
    let mut document = json!({
        "meta": { "format_version": "4.10", "model_format": "free", "box_uv": false },
        "name": name,
        "model_identifier": name,
        "resolution": { "width": width, "height": height },
        "elements": elements,
        "outliner": outliner,
        "textures": [{
            "name": format!("{name}.png"),
            "id": "0",
            "uuid": uuid(0x0200_0000),
            "width": width,
            "height": height,
            "uv_width": width,
            "uv_height": height,
            "internal": true,
            "source": format!("{DATA_URI}{}", base64_encode(&model.atlas.png)),
        }],
    });
    if !animations.is_empty() {
        document["animations"] = animations.into();
    }
    serde_json::to_vec(&document).map_err(|e| e.to_string())
}

/// One outliner group: its place in the tree and its rest pose.
struct Group {
    id: String,
    name: String,
    parent: Option<usize>,
    pivot: Vec3,
    degrees: [f64; 3],
}

pub(super) fn read(json: &Value) -> Result<Imported, String> {
    let mut warnings = Vec::new();
    let resolution = &json["resolution"];
    let resolution = ["width", "height"].map(|k| resolution[k].as_f64().unwrap_or(16.0).max(1.0));
    let blank = Image {
        name: "untextured".into(),
        png: None,
        size: resolution,
    };
    let mut images = Vec::new();
    for (i, t) in json["textures"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let data = t["source"].as_str().and_then(|s| s.strip_prefix(DATA_URI));
        let png = data
            .map(|d| base64_decode(d, MAX_TEXTURE_BYTES))
            .transpose()?;
        let side =
            |k: &str, otherwise: f64| t[k].as_f64().filter(|v| *v >= 1.0).unwrap_or(otherwise);
        let name = t["name"]
            .as_str()
            .map_or_else(|| format!("texture_{i}"), str::to_string);
        let size = [
            side("uv_width", resolution[0]),
            side("uv_height", resolution[1]),
        ];
        images.push(Image::new(&name, png, size, &mut warnings));
    }
    let image_of = |face: &Value| -> &Image {
        let i = face["texture"].as_u64().map(|i| i as usize);
        i.and_then(|i| images.get(i)).unwrap_or(&blank)
    };

    // Before format 5 groups live in the outliner; since then it only refers to them.
    let list = json["groups"].as_array();
    let details: HashMap<&str, &Value> = list
        .into_iter()
        .flatten()
        .filter_map(|g| Some((g["uuid"].as_str()?, g)))
        .collect();
    let mut groups: Vec<Group> = Vec::new();
    let mut owner: HashMap<&str, usize> = HashMap::new();
    let mut queue: Vec<(&Value, Option<usize>)> = json["outliner"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .map(|n| (n, None))
        .collect();
    while let Some((node, parent)) = queue.pop() {
        if let Some(id) = node.as_str() {
            if let Some(parent) = parent {
                owner.insert(id, parent);
            }
            continue;
        }
        let id = node["uuid"].as_str().unwrap_or_default();
        let data = details.get(id).copied().unwrap_or(node);
        groups.push(Group {
            id: id.to_string(),
            name: data["name"].as_str().unwrap_or("group").to_string(),
            parent,
            pivot: Vec3::from_array(floats(&data["origin"]).unwrap_or([0.0; 3])),
            degrees: floats(&data["rotation"]).unwrap_or([0.0; 3]),
        });
        let me = groups.len() - 1;
        let inside = node["children"].as_array().into_iter().flatten().rev();
        queue.extend(inside.map(|n| (n, Some(me))));
    }

    // Elements straight inside one group make one part; loose ones keep their own name.
    let mut parts: Vec<(Option<usize>, String, Builder)> = Vec::new();
    for element in json["elements"]
        .as_array()
        .ok_or("project has no elements")?
    {
        let kind = element["type"].as_str().unwrap_or("cube");
        if element["export"] == false || !matches!(kind, "cube" | "mesh") {
            continue;
        }
        let own = element["uuid"]
            .as_str()
            .and_then(|id| owner.get(id))
            .copied();
        let name = match own {
            Some(g) => groups[g].name.clone(),
            None => element["name"].as_str().unwrap_or(kind).to_string(),
        };
        let slot = parts
            .iter()
            .position(|p| p.0 == own && p.1 == name)
            .unwrap_or_else(|| {
                parts.push((own, name, Builder::default()));
                parts.len() - 1
            });
        let builder = &mut parts[slot].2;
        let origin = Vec3::from_array(floats(&element["origin"]).unwrap_or([0.0; 3]));
        let degrees = floats(&element["rotation"]).unwrap_or([0.0; 3]);
        let place = |p: Vec3| {
            let mut p = turn(p, origin, degrees);
            let mut up = own;
            while let Some(g) = up {
                p = turn(p, groups[g].pivot, groups[g].degrees);
                up = groups[g].parent;
            }
            p
        };
        if kind == "mesh" {
            add_mesh(builder, element, origin, place, &image_of)?;
            continue;
        }
        let corner = |key: &str| floats::<3>(&element[key]).ok_or("cube without valid corners");
        let grow = element["inflate"].as_f64().unwrap_or(0.0);
        let from = corner("from")?.map(|v| v - grow);
        let to = corner("to")?.map(|v| v + grow);
        builder.cube(from, to, place, |side| {
            let face = element["faces"].get(SIDES[side].0)?;
            // `null` hides a side; `false` or nothing leaves it without a texture.
            if face.get("texture").is_some_and(Value::is_null) {
                return None;
            }
            Some(Painted {
                image: image_of(face),
                uvs: side_uvs(
                    floats(&face["uv"]).unwrap_or([0.0; 4]),
                    face["rotation"].as_i64().unwrap_or(0),
                ),
            })
        });
    }

    let pivots = (0..groups.len()).map(|g| {
        let mut pivot = groups[g].pivot;
        let mut path = vec![groups[g].name.as_str()];
        let mut up = groups[g].parent;
        while let Some(p) = up {
            pivot = turn(pivot, groups[p].pivot, groups[p].degrees);
            path.push(&groups[p].name);
            up = groups[p].parent;
        }
        path.reverse();
        (path.join("/"), to_sculta(pivot) * (1.0 / PIXELS))
    });
    let pivots: Vec<(String, Vec3)> = pivots.collect();
    let mut out = Vec::new();
    for (own, name, builder) in parts {
        let Some(mut mesh) = builder.finish() else {
            continue;
        };
        let mut group = String::new();
        if let Some(g) = own {
            let (path, pivot) = &pivots[g];
            mesh.pivot = Some(Pivot::Point(pivot.to_array()));
            group = path[..path.len() - name.len()]
                .trim_end_matches('/')
                .to_string();
        }
        out.push((name, group, mesh));
    }
    if out.is_empty() {
        return Err("project has no cubes or meshes".into());
    }
    let target = |id: &str| {
        let mut up = groups.iter().position(|g| g.id == id);
        let name = groups[up?].name.as_str();
        let mut rest = Vec::new();
        while let Some(g) = up {
            rest.push(groups[g].degrees);
            up = groups[g].parent;
        }
        Some(Target { name, rest })
    };
    let animations = animation::read_project(json, target, &mut warnings);
    Ok(Imported {
        pivots: used_pivots(&out, pivots),
        animations,
        parts: out,
        warnings,
        blocks: None,
    })
}

fn add_mesh<'a>(
    builder: &mut Builder,
    element: &Value,
    origin: Vec3,
    place: impl Fn(Vec3) -> Vec3,
    image_of: &impl Fn(&Value) -> &'a Image,
) -> Result<(), String> {
    let bad = || "damaged mesh element".to_string();
    let mut verts: HashMap<&str, (usize, Vec3)> = HashMap::new();
    for (id, p) in element["vertices"].as_object().ok_or_else(bad)? {
        let p = Vec3::from_array(floats(p).ok_or_else(bad)?);
        verts.insert(id, (builder.vert(place(p + origin)), p));
    }
    for face in element["faces"].as_object().ok_or_else(bad)?.values() {
        let mut corners: SmallVec<[(usize, Vec3, [f64; 2]); 4]> = SmallVec::new();
        for id in face["vertices"].as_array().ok_or_else(bad)? {
            let id = id.as_str().ok_or_else(bad)?;
            let &(v, p) = verts.get(id).ok_or_else(bad)?;
            corners.push((v, p, floats(&face["uv"][id]).unwrap_or([0.0; 2])));
        }
        // Blockbench stores the corners of a quad in any order: uncross its edges.
        if let [a, b, c, d] = corners[..] {
            let apart = |p: Vec3, q: Vec3, r: Vec3, s: Vec3| {
                let edge = q - p;
                edge.cross(r - p).dot(edge.cross(s - p)) < 0.0
            };
            if apart(b.1, c.1, a.1, d.1) {
                corners = [c, a, b, d].into_iter().collect();
            } else if apart(a.1, b.1, c.1, d.1) {
                corners = [a, c, b, d].into_iter().collect();
            }
        }
        if corners.len() >= 3 {
            let ring: SmallVec<[usize; 4]> = corners.iter().map(|c| c.0).collect();
            let paint = Painted {
                image: image_of(face),
                uvs: corners.iter().map(|c| c.2).collect(),
            };
            builder.face(&ring, &paint);
        }
    }
    Ok(())
}
