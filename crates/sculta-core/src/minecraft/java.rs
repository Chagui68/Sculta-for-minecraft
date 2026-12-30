//! Java Edition block and item models (`assets/<namespace>/models/**.json`).

use super::model::{
    floats, from_scene, num, nums, side_uvs, turn, Builder, Image, Limits, Painted, SIDES,
};
use super::texture::decode_png;
use super::{Assets, Imported, MinecraftOptions, Parts};
use crate::math::Vec3;
use crate::scene::Scene;
use serde_json::{json, Map, Value};

/// Data version of 1.21.6, the first to accept any angle up to 45 degrees.
const FREE_ANGLES: i32 = 4435;
/// Coordinates an element may use.
const RANGE: [f64; 2] = [-16.0, 32.0];

pub(super) fn write(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let rotation = |r: [f64; 3]| {
        let turned: Vec<f64> = r.iter().map(|a| a.abs()).filter(|&a| a > 1e-3).collect();
        let snapped = |a: f64| (a - 22.5).abs() < 1e-3 || (a - 45.0).abs() < 1e-3;
        match turned[..] {
            [] => true,
            [a] => snapped(a) || (opts.data_version >= FREE_ANGLES && a <= 45.0),
            _ => false,
        }
    };
    let limits = Limits {
        meshes: false,
        rotation: &rotation,
        blocks: false,
    };
    let model = from_scene(scene, opts, &limits, warnings)?;

    // Move the model from around its origin to around the middle of the block, then shrink it if
    // it does not fit in the 3 x 3 x 3 blocks an element may cover.
    let cubes = || {
        model
            .bones
            .iter()
            .flat_map(|b| b.cubes.iter().map(move |c| (b, c)))
    };
    let mut scale = 1.0f64;
    for (_, cube) in cubes() {
        for k in 0..3 {
            let middle = if k == 1 { 0.0 } else { 8.0 };
            for v in [cube.from[k], cube.to[k]] {
                let room = if v < 0.0 {
                    RANGE[0] - middle
                } else {
                    RANGE[1] - middle
                };
                if v.abs() > 1e-9 {
                    scale = scale.min(room / v);
                }
            }
        }
    }
    if scale < 1.0 {
        warnings.push(format!(
            "model scaled to {:.1}% to fit the 3 x 3 x 3 block limit of Java models",
            scale * 100.0
        ));
    }
    let place = |p: [f64; 3]| [p[0] * scale + 8.0, p[1] * scale, p[2] * scale + 8.0];

    let size = model.atlas.size.map(|s| s as f64);
    let elements: Vec<Value> = cubes()
        .map(|(bone, cube)| {
            let (from, to) = (place(cube.from), place(cube.to));
            let turned = cube.rotation.iter().position(|a| a.abs() > 1e-3);
            let mut faces = Map::new();
            for ((side, normal, _), uv) in SIDES.into_iter().zip(&cube.sides) {
                let Some(uv) = uv else { continue };
                let [l, t, r, b] = uv.pixels(&model.atlas);
                let uv_16 = [l / size[0], t / size[1], r / size[0], b / size[1]].map(|v| v * 16.0);
                let mut face = json!({ "uv": nums(uv_16), "texture": "#0" });
                if uv.rotation != 0 {
                    face["rotation"] = uv.rotation.into();
                }
                // A side flush with the block border disappears behind a full neighbour.
                let axis = normal.iter().position(|n| *n != 0.0).unwrap_or(0);
                let flush = if normal[axis] > 0.0 {
                    to[axis] - 16.0
                } else {
                    from[axis]
                };
                if turned.is_none() && flush.abs() < 1e-6 {
                    face["cullface"] = side.into();
                }
                faces.insert(side.to_string(), face);
            }
            let mut element = json!({
                "name": bone.name,
                "from": nums(from),
                "to": nums(to),
                "faces": faces,
            });
            if let Some(axis) = turned {
                element["rotation"] = json!({
                    "origin": nums(place(cube.center())),
                    "axis": (["x", "y", "z"][axis]),
                    "angle": num(cube.rotation[axis]),
                });
            }
            element
        })
        .collect();
    if elements.len() > 1000 {
        warnings.push(format!(
            "{} elements: blocks this detailed slow chunk building down",
            elements.len()
        ));
    }
    let texture = opts.texture.clone();
    let texture = texture.unwrap_or_else(|| format!("minecraft:block/{name}"));
    let document = json!({
        "parent": "minecraft:block/block",
        "textures": { "0": texture, "particle": "#0" },
        "elements": elements,
    });
    let bytes = serde_json::to_vec_pretty(&document).map_err(|e| e.to_string())?;
    Ok((bytes, Some(model.atlas.png)))
}

/// Elements of the vanilla parents most models use, whose files are not part of a mod or pack.
fn vanilla(parent: &str) -> Option<Vec<Value>> {
    const FULL: [[i32; 6]; 1] = [[0, 0, 0, 16, 16, 16]];
    let name = parent
        .trim_start_matches("minecraft:")
        .strip_prefix("block/")?;
    let boxes: &[[i32; 6]] = match name {
        "slab" => &[[0, 0, 0, 16, 8, 16]],
        "slab_top" => &[[0, 8, 0, 16, 16, 16]],
        "stairs" => &[[0, 0, 0, 16, 8, 16], [8, 8, 0, 16, 16, 16]],
        "outer_stairs" => &[[0, 0, 0, 16, 8, 16], [8, 8, 8, 16, 16, 16]],
        "inner_stairs" => &[
            [0, 0, 0, 16, 8, 16],
            [8, 8, 0, 16, 16, 16],
            [0, 8, 8, 8, 16, 16],
        ],
        "carpet" => &[[0, 0, 0, 16, 1, 16]],
        _ => &FULL,
    };
    // North, south, east, west, up, down.
    let sides = match name {
        "slab" | "slab_top" | "stairs" | "outer_stairs" | "inner_stairs" | "cube_bottom_top" => {
            ["side", "side", "side", "side", "top", "bottom"]
        }
        "carpet" => ["wool"; 6],
        "cube" => ["north", "south", "east", "west", "up", "down"],
        "cube_all" | "leaves" | "cube_mirrored_all" => ["all"; 6],
        "cube_column" | "cube_column_horizontal" => ["side", "side", "side", "side", "end", "end"],
        "cube_top" => ["side", "side", "side", "side", "top", "side"],
        "orientable" => ["front", "side", "side", "side", "top", "top"],
        "orientable_with_bottom" => ["front", "side", "side", "side", "top", "bottom"],
        _ => return None,
    };
    let faces: Map<String, Value> = SIDES
        .iter()
        .zip(sides)
        .map(|(s, var)| (s.0.to_string(), json!({ "texture": format!("#{var}") })))
        .collect();
    let element = |b: &[i32; 6]| json!({ "from": b[..3], "to": b[3..], "faces": faces });
    Some(boxes.iter().map(element).collect())
}

/// Flat items: the opaque pixels of `layer0`, `layer1`... one pixel thick, joined into boxes.
fn sprite(image_of: &mut dyn FnMut(&str) -> Image) -> Result<Vec<Value>, String> {
    let mut elements = Vec::new();
    let mut covered: Vec<[[f64; 2]; 2]> = Vec::new();
    for layer in (0..5).rev() {
        let reference = format!("#layer{layer}");
        let Some(png) = image_of(&reference).png else {
            continue;
        };
        let ([w, full], rgba) = decode_png(&png)?;
        // Animated textures stack square frames.
        let h = full.min(w);
        if w > 512 {
            return Err(format!("item texture is {w} pixels wide; the limit is 512"));
        }
        let (px, py) = (16.0 / w as f64, 16.0 / h as f64);
        let hidden = |x: usize, y: usize| {
            let p = [(x as f64 + 0.5) * px, (y as f64 + 0.5) * py];
            covered
                .iter()
                .any(|[a, b]| (0..2).all(|k| a[k] < p[k] && p[k] < b[k]))
        };
        let mut open: Vec<bool> = (0..w * h)
            .map(|i| rgba[i * 4 + 3] >= 26 && !hidden(i % w, i / w))
            .collect();
        let before = elements.len();
        let mut boxes = Vec::new();
        for i in 0..w * h {
            if !open[i] {
                continue;
            }
            let (x0, y0) = (i % w, i / w);
            let x1 = (x0..w).find(|x| !open[y0 * w + x]).unwrap_or(w);
            let whole = |y: &usize| (x0..x1).all(|x| open[y * w + x]);
            let y1 = (y0 + 1..h).find(|y| !whole(y)).unwrap_or(h);
            for y in y0..y1 {
                open[y * w + x0..y * w + x1].fill(false);
            }
            boxes.push([x0, y0, x1, y1].map(|v| v as f64));
        }
        for [x0, y0, x1, y1] in boxes {
            let [l, t, r, b] = [x0 * px, y0 * py, x1 * px, y1 * py];
            covered.push([[l, t], [r, b]]);
            // Image height of one frame, for textures with several.
            let v = h as f64 / full as f64;
            let face = |[a, b, c, d]: [f64; 4]| json!({ "texture": reference, "uv": [a, b * v, c, d * v] });
            elements.push(json!({
                "from": [l, 16.0 - b, 7.5],
                "to": [r, 16.0 - t, 8.5],
                "faces": {
                    "north": face([r, t, l, b]),
                    "south": face([l, t, r, b]),
                    "east": face([r - px, t, r, b]),
                    "west": face([l, t, l + px, b]),
                    "up": face([l, t, r, t + py]),
                    "down": face([l, b - py, r, b]),
                },
            }));
        }
        if elements.len() == before && layer == 0 && covered.is_empty() {
            return Err("item texture is fully transparent".into());
        }
    }
    Ok(elements)
}

pub(super) fn read(json: &Value, assets: Assets) -> Result<Imported, String> {
    if !json.is_object() {
        return Err("not a Minecraft model".into());
    }
    // A child's textures win over its parent's; the first elements found are the ones used.
    let mut textures: Map<String, Value> = Map::new();
    let mut elements = None;
    let mut flat = false;
    let mut current = json.clone();
    for _ in 0..16 {
        if let Some(own) = current["textures"].as_object() {
            for (k, v) in own {
                textures.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if elements.is_none() {
            elements = current["elements"].as_array().cloned();
        }
        let Some(parent) = current["parent"].as_str().map(str::to_string) else {
            break;
        };
        if elements.is_none() {
            elements = vanilla(&parent);
            let parent = parent.trim_start_matches("minecraft:");
            flat = matches!(
                parent,
                "builtin/generated" | "item/generated" | "item/handheld"
            );
            if elements.is_some() || flat {
                break;
            }
        }
        match assets("models", &parent).map(|b| serde_json::from_slice(&b)) {
            Some(Ok(next)) => current = next,
            _ if elements.is_some() => break,
            _ if parent.ends_with("builtin/entity") => {
                return Err("the game draws this item in code; there is no model to import".into())
            }
            _ => {
                return Err(format!(
                    "model has no elements and its parent '{parent}' was not found; \
                     unpack the game's assets/minecraft next to the assets of the mod"
                ))
            }
        }
    }

    let mut warnings = Vec::new();
    let mut resolve = |reference: &str| -> Image {
        let mut id = reference.to_string();
        for _ in 0..16 {
            let Some(var) = id.strip_prefix('#') else {
                break;
            };
            // Since 1.21.5 a texture may also be an object with a `sprite`.
            let value = textures.get(var);
            let Some(next) = value.and_then(|v| v.as_str().or_else(|| v["sprite"].as_str())) else {
                break;
            };
            id = next.to_string();
        }
        if id.starts_with('#') {
            // A variable nobody sets: templates have them on purpose.
            return Image {
                name: id.trim_start_matches('#').to_string(),
                png: None,
                size: [16.0; 2],
            };
        }
        Image::new(&id, assets("textures", &id), [16.0; 2], &mut warnings)
    };
    if flat {
        elements = Some(sprite(&mut resolve)?);
    }
    let elements = elements
        .filter(|e| !e.is_empty())
        .ok_or("model has no elements")?;
    let mut images: Map<String, Value> = Map::new();
    let mut loaded: Vec<Image> = Vec::new();
    for face in elements
        .iter()
        .filter_map(|e| e["faces"].as_object())
        .flat_map(|f| f.values())
    {
        let reference = face["texture"].as_str().unwrap_or("#missing");
        if !images.contains_key(reference) {
            images.insert(reference.to_string(), loaded.len().into());
            loaded.push(resolve(reference));
        }
    }

    // Elements with the same name form one part, as they do in the exporter.
    let mut parts: Vec<(String, Builder)> = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        let corner = |key: &str| {
            floats::<3>(&element[key]).ok_or_else(|| format!("element {i} has no valid '{key}'"))
        };
        let (from, to) = (corner("from")?, corner("to")?);
        let spin = &element["rotation"];
        let origin = Vec3::from_array(floats(&spin["origin"]).unwrap_or([0.0; 3]));
        let axis = match spin["axis"].as_str() {
            Some("x") => 0,
            Some("y") => 1,
            _ => 2,
        };
        let mut degrees = ["x", "y", "z"].map(|k| spin[k].as_f64().unwrap_or(0.0));
        if let Some(angle) = spin["angle"].as_f64() {
            degrees[axis] = angle;
        }
        // `rescale` stretches the turned sides back over the whole block.
        let mut stretch = [1.0; 3];
        if spin["rescale"] == true {
            stretch = [1.0 / degrees[axis].to_radians().cos(); 3];
            stretch[axis] = 1.0;
        }
        let place = |p: Vec3| {
            let d = (p - origin).to_array();
            let p = origin + Vec3::from_array([0, 1, 2].map(|k| d[k] * stretch[k]));
            turn(p, origin, degrees) - Vec3::new(8.0, 0.0, 8.0)
        };
        let name = element["name"].as_str().unwrap_or("model").to_string();
        let slot = parts
            .iter()
            .position(|(n, _)| *n == name)
            .unwrap_or_else(|| {
                parts.push((name, Builder::default()));
                parts.len() - 1
            });
        parts[slot].1.cube(from, to, place, |side| {
            let (key, normal, _) = SIDES[side];
            let face = element["faces"].get(key)?;
            let reference = face["texture"].as_str().unwrap_or("#missing");
            // Without a `uv` the texture follows the position of the element in the block.
            let uv = floats::<4>(&face["uv"]).unwrap_or_else(|| {
                let [x0, y0, z0] = from;
                let [x1, y1, z1] = to;
                match normal.map(|n| n as i32) {
                    [0, 0, -1] => [16.0 - x1, 16.0 - y1, 16.0 - x0, 16.0 - y0],
                    [0, 0, 1] => [x0, 16.0 - y1, x1, 16.0 - y0],
                    [1, 0, 0] => [16.0 - z1, 16.0 - y1, 16.0 - z0, 16.0 - y0],
                    [-1, 0, 0] => [z0, 16.0 - y1, z1, 16.0 - y0],
                    [0, 1, 0] => [x0, z0, x1, z1],
                    _ => [x0, 16.0 - z1, x1, 16.0 - z0],
                }
            });
            Some(Painted {
                image: &loaded[images[reference].as_u64()? as usize],
                uvs: side_uvs(uv, face["rotation"].as_i64().unwrap_or(0)),
            })
        });
    }
    let parts: Parts = parts
        .into_iter()
        .filter_map(|(n, b)| Some((n, String::new(), b.finish()?)))
        .collect();
    if parts.is_empty() {
        return Err("model has no visible faces".into());
    }
    warnings.dedup();
    Ok(Imported {
        parts,
        warnings,
        ..Default::default()
    })
}
