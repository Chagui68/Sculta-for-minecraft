//! Minecraft formats: what a file holds after a trip through Sculta, and what must not be lost.

use super::model::{floats, turn};
use super::MinecraftOptions;
use crate::animation::Motion;
use crate::convert::{
    convert_bytes, convert_file, export_loaded_to_file, load_scene_from_bytes,
    load_scene_from_file, ConvertOptions, LoadedConversion, UpAxis,
};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::{Material, Pivot, PolyMesh};
use crate::minecraft;
use crate::primitives::{make_box, make_cylinder};
use crate::render::encode_rgba_png;
use crate::{Format, Scene};
use serde_json::{json, Value};
use std::path::PathBuf;

/// A folder of its own per test, emptied by the caller's run id.
fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sculta-mc-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 64 x 64 pixels, each of a different colour, so a wrong UV shows a wrong colour.
fn palette() -> Vec<u8> {
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|i: usize| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 77, 255])
        .collect();
    encode_rgba_png(64, 64, &pixels)
}

fn volume(mesh: &PolyMesh) -> f64 {
    MeshInvariants::compute(mesh).volume
}

/// Each face as its corners, position and UV in thousandths, in an order of its own.
fn faces(scene: &Scene) -> Vec<Vec<[i64; 5]>> {
    let mut out: Vec<Vec<[i64; 5]>> = Vec::new();
    for node in scene.placed_nodes() {
        let mesh = node.world_mesh();
        for f in &mesh.faces {
            let mut corners: Vec<[i64; 5]> = (0..f.verts.len())
                .map(|i| {
                    let p = mesh.verts[f.verts[i]];
                    let uv = f.uvs.get(i).copied().unwrap_or_default().map(f64::from);
                    [p.x, p.y, p.z, uv[0], uv[1]].map(|v| (v * 1e3).round() as i64)
                })
                .collect();
            corners.sort_unstable();
            out.push(corners);
        }
    }
    out.sort_unstable();
    out
}

fn assert_same_faces(a: &Scene, b: &Scene, what: &str) {
    let (a, b) = (faces(a), faces(b));
    assert_eq!(a.len(), b.len(), "{what}: number of faces");
    for (a, b) in a.iter().zip(&b) {
        let close = a
            .iter()
            .flatten()
            .zip(b.iter().flatten())
            .all(|(x, y)| (x - y).abs() <= 1);
        assert!(close, "{what}: {a:?} became {b:?}");
    }
}

/// Turned cubes, turned and flipped textures, and a flat plane.
fn reference() -> Value {
    let sides = ["north", "south", "east", "west", "up", "down"];
    let element = |name: &str, from: [f64; 3], to: [f64; 3], spin: Value, skip: &[&str]| {
        let faces: serde_json::Map<String, Value> = sides
            .iter()
            .enumerate()
            .filter(|(_, s)| !skip.contains(s))
            .map(|(i, s)| {
                let (u, v) = ((i % 3 * 5) as f64, (i / 3 * 5) as f64);
                let uv = if i == 1 {
                    [u + 4.0, v, u, v + 4.0]
                } else {
                    [u, v, u + 4.0, v + 4.0]
                };
                (
                    s.to_string(),
                    json!({ "uv": uv, "texture": "#t", "rotation": i * 90 % 360 }),
                )
            })
            .collect();
        json!({ "name": name, "from": from, "to": to, "faces": faces, "rotation": spin })
    };
    let spin =
        |axis: &str, angle: f64| json!({ "origin": [8, 8, 8], "axis": axis, "angle": angle });
    json!({
        "textures": { "t": "mymod:block/reference" },
        "elements": [
            element("base", [2.0, 0.0, 3.0], [10.0, 6.0, 9.0], Value::Null, &[]),
            element("tilt", [11.0, 1.0, 2.0], [15.0, 9.0, 5.0], spin("x", 22.5), &[]),
            element("yaw", [1.0, 0.0, 10.0], [6.0, 4.0, 13.0], spin("y", -45.0), &[]),
            element("roll", [3.0, 10.0, 3.0], [6.0, 15.0, 11.0], spin("z", 45.0), &["up"]),
            element("sheet", [6.0, 0.0, 12.0], [12.0, 7.0, 12.0], Value::Null,
                &["up", "down", "east", "west"]),
        ],
    })
}

#[test]
fn textured_models_keep_every_corner_in_every_model_format() {
    let dir = folder("roundtrip");
    let source = dir.join("reference.json");
    std::fs::write(&source, reference().to_string()).unwrap();
    std::fs::write(dir.join("reference.png"), palette()).unwrap();
    let opts = ConvertOptions::new();
    let original = load_scene_from_file(&source, None, &opts).unwrap();
    assert!(original.warnings.is_empty(), "{:?}", original.warnings);
    assert_eq!(original.scene.placed_nodes().count(), 5);

    for ext in ["json", "geo.json", "bbmodel"] {
        let copy = dir
            .join(format!("copy-{}", ext.replace('.', "-")))
            .join(format!("model.{ext}"));
        let report = convert_file(&source, &copy, &opts).unwrap();
        assert!(copy.exists(), "{report:?}");
        let back = load_scene_from_file(&copy, None, &opts).unwrap();
        assert_same_faces(&original.scene, &back.scene, ext);
        let texture = std::fs::read(copy.with_file_name("model.png"));
        assert_eq!(
            texture.is_ok(),
            ext != "bbmodel",
            "{ext}: only .bbmodel embeds its texture"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_textures_keep_the_uvs_and_are_reported() {
    let bytes = reference().to_string();
    let opts = ConvertOptions::new();
    let loaded = load_scene_from_bytes(bytes.as_bytes(), Format::JavaModel, &opts).unwrap();
    assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    assert!(loaded.warnings[0].contains("mymod:block/reference"));
    let mapped = faces(&loaded.scene)
        .iter()
        .flatten()
        .any(|c| c[3] == 625 || c[3] == 250);
    assert!(mapped, "the UVs of the file are gone");
}

#[test]
fn bones_keep_their_names_parents_and_pivots() {
    let geometry = json!({
        "format_version": "1.12.0",
        "minecraft:geometry": [{
            "description": { "identifier": "geometry.t", "texture_width": 64, "texture_height": 64 },
            "bones": [
                { "name": "root", "pivot": [0, 7, 2] },
                { "name": "leg", "parent": "root", "pivot": [-1, 7, -3] },
                { "name": "shin", "parent": "leg", "pivot": [-1, 3, -3], "cubes": [
                    { "origin": [-2, 0, -4], "size": [2, 3, 2], "uv": [4, 8] },
                    // Touches the first one along an edge.
                    { "origin": [-2, 3, -2], "size": [2, 3, 2], "uv": [0, 0] },
                ]},
            ],
        }],
    });
    let opts = ConvertOptions::new();
    let load = |v: &Value| {
        load_scene_from_bytes(v.to_string().as_bytes(), Format::BedrockGeo, &opts).unwrap()
    };
    let loaded = load(&geometry);
    let settings = MinecraftOptions::default();
    let out = minecraft::export_scene(&loaded.scene, Format::BedrockGeo, "t", &settings).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let back: Value = serde_json::from_slice(&out.bytes).unwrap();
    // GeckoLib accepts no other version.
    assert_eq!(back["format_version"], "1.12.0");
    let bones = back["minecraft:geometry"][0]["bones"].as_array().unwrap();
    let find = |name: &str| bones.iter().find(|b| b["name"] == name).expect(name);
    assert_eq!(find("root")["pivot"], json!([0, 7, 2]));
    assert_eq!(find("leg")["pivot"], json!([-1, 7, -3]));
    assert_eq!(find("leg")["parent"], "root");
    assert_eq!(find("shin")["parent"], "leg");
    assert_eq!(
        find("shin")["cubes"].as_array().map(Vec::len),
        Some(2),
        "cubes that touch"
    );
    assert!(find("shin").get("poly_mesh").is_none());
    assert_same_faces(&loaded.scene, &load(&back).scene, "geo.json");
}

#[test]
fn cubes_turned_past_45_degrees_need_no_turned_texture() {
    let geometry = json!({
        "format_version": "1.12.0",
        "minecraft:geometry": [{
            "description": { "identifier": "geometry.t", "texture_width": 64, "texture_height": 64 },
            "bones": [{ "name": "b", "pivot": [0, 4, 0], "rotation": [60, 0, 0], "cubes": [
                { "origin": [-2, 0, -4], "size": [4, 3, 6], "uv": [4, 8] },
            ]}],
        }],
    });
    let opts = ConvertOptions::new();
    let bytes = geometry.to_string();
    let loaded = load_scene_from_bytes(bytes.as_bytes(), Format::BedrockGeo, &opts).unwrap();
    let settings = MinecraftOptions::default();
    let out = minecraft::export_scene(&loaded.scene, Format::BedrockGeo, "t", &settings).unwrap();
    assert!(
        out.warnings.is_empty(),
        "GeckoLib rejects it: {:?}",
        out.warnings
    );
}

fn house() -> Scene {
    let mut scene = Scene::new();
    let mut part = |name: &str, size: [f64; 3], at: [f64; 3], color: [f32; 4]| {
        let mut mesh = make_box(size[0], size[1], size[2], 1);
        mesh.translate(Vec3::from_array(at));
        let mat_id = mesh.add_material(Material {
            color,
            ..Default::default()
        });
        mesh.faces.iter_mut().for_each(|f| f.mat_id = mat_id);
        scene.set_part(name, mesh).unwrap();
    };
    part(
        "minecraft:oak_log[axis=x]",
        [5.0, 3.0, 1.0],
        [0.0, 0.0, 0.5],
        [1.0; 4],
    );
    part(
        "wall",
        [1.0, 3.0, 2.0],
        [-2.0, 0.0, 2.0],
        [0.6, 0.04, 0.04, 1.0],
    );
    // Overlaps the wall: the part made last wins.
    part(
        "minecraft:glass",
        [1.0, 1.0, 1.0],
        [-2.0, 0.0, 2.5],
        [1.0; 4],
    );
    scene
}

/// Block names by position, counted from the lowest corner.
fn cells(bytes: &[u8]) -> Vec<([usize; 3], String)> {
    let regions = super::structure::read(bytes).unwrap();
    let blocks = super::structure::merged("t", &regions).unwrap();
    blocks.list()
}

#[test]
fn structures_hold_the_same_blocks_in_the_three_formats() {
    let opts = MinecraftOptions::default();
    let mut expected = Vec::new();
    for (x, y, z) in (0..5).flat_map(|x| (0..3).flat_map(move |y| (0..3).map(move |z| (x, y, z)))) {
        // Sculta's +X is Minecraft's west, so the wall at -2 ends up in the last column.
        let name = match (x, y, z) {
            (_, 0, _) => "minecraft:oak_log[axis=x]",
            (4, 2, 1) => "minecraft:glass",
            (4, ..) => "minecraft:red_concrete",
            _ => continue,
        };
        expected.push(([x, y, z], name.to_string()));
    }
    expected.sort();
    for format in [Format::Schem, Format::Litematic, Format::Nbt] {
        let out = minecraft::export_scene(&house(), format, "house", &opts).unwrap();
        let mut found = cells(&out.bytes);
        found.sort();
        assert_eq!(found, expected, "{format}");
        let back = minecraft::import_parts(&out.bytes, format, &|_, _| None).unwrap();
        assert_eq!(volume(&back.parts[0].2).round(), 21.0, "{format}");
    }
}

#[test]
fn buried_blocks_survive_from_one_structure_format_to_another() {
    let mut scene = Scene::new();
    let mut part = |name: &str, side: f64| {
        scene.set_part(name, make_box(side, side, side, 1)).unwrap();
    };
    part("minecraft:stone", 3.0);
    part("minecraft:diamond_block", 1.0);
    let settings = MinecraftOptions::default();
    let first = minecraft::export_scene(&scene, Format::Schem, "ore", &settings)
        .unwrap()
        .bytes;
    let opts = ConvertOptions::new();
    let (second, _) = convert_bytes(&first, Format::Schem, Format::Litematic, &opts).unwrap();
    let (third, _) = convert_bytes(&second, Format::Litematic, Format::Nbt, &opts).unwrap();
    let original = cells(&first);
    assert_eq!(
        original
            .iter()
            .filter(|(_, s)| s == "minecraft:diamond_block")
            .count(),
        1
    );
    assert_eq!(original, cells(&second));
    assert_eq!(original, cells(&third));
}

#[test]
fn round_shapes_become_cubes_where_meshes_do_not_exist() {
    let mut scene = Scene::new();
    scene
        .set_part("pole", make_cylinder(0.25, 1.0, 16, 1))
        .unwrap();
    let mut opts = MinecraftOptions::default();
    let cubes = |scene: &Scene, format, opts: &MinecraftOptions| {
        let out = minecraft::export_scene(scene, format, "pole", opts).unwrap();
        let text = String::from_utf8(out.bytes).unwrap();
        (text.contains("poly_mesh"), out.warnings)
    };
    let (mesh, warnings) = cubes(&scene, Format::BedrockGeo, &opts);
    assert!(mesh && warnings[0].contains("--cubes"), "{warnings:?}");
    opts.cubes = true;
    let (mesh, warnings) = cubes(&scene, Format::BedrockGeo, &opts);
    assert!(
        !mesh && warnings[0].contains("rebuilt from cubes"),
        "{warnings:?}"
    );
    let (_, warnings) = cubes(&scene, Format::JavaModel, &MinecraftOptions::default());
    assert!(warnings[0].contains("rebuilt from cubes"), "{warnings:?}");
}

#[test]
fn unwrapped_parts_get_a_sheet_to_paint_and_mirrored_ones_share_it() {
    let mut limb = make_cylinder(0.25, 1.0, 16, 1);
    crate::uv::unwrap_lscm(&mut limb, 60.0, 0.01).unwrap();
    let mut other = limb.clone();
    for v in &mut other.verts {
        v.x = -v.x - 1.0;
    }
    for f in &mut other.faces {
        f.verts.reverse();
        f.uvs.reverse();
    }
    let sheet = |parts: &[(&str, &PolyMesh)]| {
        let mut scene = Scene::new();
        for (name, mesh) in parts {
            scene.set_part(*name, (*mesh).clone()).unwrap();
        }
        let opts = MinecraftOptions::default();
        let out = minecraft::export_scene(&scene, Format::BedrockGeo, "limb", &opts).unwrap();
        let json: Value = serde_json::from_slice(&out.bytes).unwrap();
        let geometry = &json["minecraft:geometry"][0];
        let bones = geometry["bones"].as_array().unwrap().iter();
        let uvs = bones.map(|b| b["poly_mesh"]["uvs"].as_array().unwrap().len());
        let width = geometry["description"]["texture_width"].as_u64().unwrap();
        (width, uvs.collect::<Vec<_>>())
    };
    let (alone, uvs) = sheet(&[("a", &limb)]);
    assert!(alone >= 32 && uvs[0] >= 32, "{alone} {uvs:?}");
    assert_eq!(sheet(&[("a", &limb), ("b", &other)]).0, alone);
}

#[test]
fn flat_items_take_the_shape_of_their_texture() {
    // An L of three pixels in a 4 x 4 texture, in two animation frames.
    let mut pixels = vec![0u8; 4 * 8 * 4];
    for at in [0, 4, 5] {
        pixels[at * 4..at * 4 + 4].copy_from_slice(&[200, 100, 50, 255]);
    }
    let png = encode_rgba_png(4, 8, &pixels);
    let model = json!({ "parent": "item/handheld", "textures": { "layer0": "mymod:item/l" } });
    let assets =
        |kind: &str, id: &str| (kind == "textures" && id == "mymod:item/l").then(|| png.clone());
    let found =
        minecraft::import_parts(model.to_string().as_bytes(), Format::JavaModel, &assets).unwrap();
    let mesh = &found.parts[0].2;
    // Three pixels of 1/4 x 1/4 block, 1/16 thick.
    assert!(
        (volume(mesh) - 3.0 / 256.0).abs() < 1e-9,
        "{}",
        volume(mesh)
    );
    let bounds = mesh.aabb();
    assert!((bounds.max.z - 1.0).abs() < 1e-9 && (bounds.min.z - 0.5).abs() < 1e-9);
}

#[test]
fn a_texture_painted_by_the_user_is_never_replaced() {
    let dir = folder("painted");
    let target = dir.join("lamp.geo.json");
    let opts = MinecraftOptions::default();
    let mut scene = house();
    minecraft::export_to_file(&scene, Format::BedrockGeo, &target, &opts).unwrap();
    // Untouched since the last export: replaced without a word.
    scene.set_part("extra", make_box(1.0, 1.0, 1.0, 1)).unwrap();
    let (_, warnings) =
        minecraft::export_to_file(&scene, Format::BedrockGeo, &target, &opts).unwrap();
    assert!(!warnings.iter().any(|w| w.contains("kept")), "{warnings:?}");

    let painted = palette();
    std::fs::write(dir.join("lamp.png"), &painted).unwrap();
    let (_, warnings) =
        minecraft::export_to_file(&scene, Format::BedrockGeo, &target, &opts).unwrap();
    assert!(warnings.iter().any(|w| w.contains("kept")), "{warnings:?}");
    assert_eq!(std::fs::read(dir.join("lamp.png")).unwrap(), painted);
    assert!(dir.join("lamp_sculta.png").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn group_pivots_survive_a_conversion() {
    let mut scene = Scene::new();
    scene.set_part("arm", make_box(0.2, 0.2, 0.8, 1)).unwrap();
    scene.set_part_group("arm", "body/shoulder").unwrap();
    scene
        .set_group_pivot("body/shoulder", Pivot::Point([0.5, 0.25, 1.5]))
        .unwrap();
    let opts = ConvertOptions::new();
    let loaded = LoadedConversion::from_scene(scene, "sculta", &opts).unwrap();
    let settings = MinecraftOptions::default();
    let out = minecraft::export_scene(&loaded.scene, Format::BbModel, "a", &settings).unwrap();
    let model: Value = serde_json::from_slice(&out.bytes).unwrap();
    let text = model.to_string();
    // North is Sculta's front, so X and Y change sign on the way.
    assert!(text.contains("[-8,24,4]"), "{text}");
}

#[test]
fn damaged_files_are_errors_not_panics() {
    let opts = MinecraftOptions::default();
    let every = [
        Format::Schem,
        Format::Litematic,
        Format::Nbt,
        Format::JavaModel,
        Format::BedrockGeo,
        Format::BbModel,
    ];
    for format in every {
        let bytes = minecraft::export_scene(&small(), format, "h", &opts)
            .unwrap()
            .bytes;
        for cut in (0..bytes.len()).step_by(bytes.len() / 60 + 1) {
            let _ = minecraft::import_parts(&bytes[..cut], format, &|_, _| None);
            let mut flipped = bytes.clone();
            flipped[cut] ^= 0x55;
            let _ = minecraft::import_parts(&flipped, format, &|_, _| None);
        }
        for junk in [
            &b""[..],
            b"{}",
            b"[]",
            b"null",
            b"{\"elements\":[{}]}",
            &[0x1F, 0x8B, 8],
        ] {
            assert!(
                minecraft::import_parts(junk, format, &|_, _| None).is_err(),
                "{format}"
            );
        }
    }
}

fn small() -> Scene {
    let mesh: PolyMesh = make_box(1.0, 0.5, 1.0, 1);
    minecraft::single_part(&mesh, Default::default(), "box").unwrap()
}

#[test]
fn a_model_that_names_itself_as_parent_ends() {
    let dir = folder("loop");
    let models = dir.join("assets/mymod/models/block");
    std::fs::create_dir_all(&models).unwrap();
    let path = models.join("a.json");
    std::fs::write(&path, r#"{"parent":"mymod:block/a"}"#).unwrap();
    assert!(load_scene_from_file(&path, None, &ConvertOptions::new()).is_err());
    // A resource id cannot leave the pack.
    std::fs::write(dir.join("secret.json"), "{}").unwrap();
    for id in ["mymod:../../../../secret", "..:x", "mymod:/etc/passwd"] {
        assert!(
            minecraft::find_asset(&path, "models", id, 12).is_none(),
            "{id}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// An arm that hangs from a shoulder, and a clip that moves both.
fn waving() -> Scene {
    let mut scene = Scene::new();
    scene.set_part("arm", make_box(0.2, 0.2, 0.8, 1)).unwrap();
    scene.set_part_group("arm", "body/shoulder").unwrap();
    let motion = |rotation: &[(f64, [f64; 3])], position: &[(f64, [f64; 3])]| Motion {
        rotation: rotation.to_vec(),
        position: position.to_vec(),
        scale: Vec::new(),
    };
    let turns = [
        (0.0, [10.0, 0.0, 0.0]),
        (0.5, [0.0, 20.0, 0.0]),
        (1.0, [0.0, 0.0, 30.0]),
    ];
    scene
        .animate(
            "wave",
            "shoulder",
            motion(&turns, &[(0.0, [0.5, 0.25, 0.125])]),
        )
        .unwrap();
    scene
        .animate("wave", "arm", motion(&[(0.25, [30.0, 40.0, 50.0])], &[]))
        .unwrap();
    scene
}

fn exported(scene: &Scene, format: Format) -> Value {
    let out = minecraft::export_scene(scene, format, "a", &MinecraftOptions::default()).unwrap();
    serde_json::from_slice(&out.bytes).unwrap()
}

#[test]
fn animations_use_the_signs_of_the_bedrock_geometry() {
    let file = exported(&waving(), Format::BedrockAnimation);
    let clip = &file["animations"]["wave"];
    assert_eq!(clip["loop"], true);
    assert_eq!(clip["animation_length"], 1);
    let shoulder = &clip["bones"]["shoulder"];
    // The geometry mirrors X and flips the X and Y angles; Sculta's Y is Minecraft's Z.
    assert_eq!(shoulder["rotation"]["0.0"], json!([10, 0, 0]));
    assert_eq!(shoulder["rotation"]["0.5"], json!([0, 0, 20]));
    assert_eq!(shoulder["rotation"]["1.0"], json!([0, -30, 0]));
    // Half a metre is eight pixels.
    assert_eq!(shoulder["position"]["0.0"], json!([8, 2, 4]));
}

#[test]
fn a_turn_on_every_axis_keeps_its_orientation() {
    let file = exported(&waving(), Format::BedrockAnimation);
    let written =
        floats::<3>(&file["animations"]["wave"]["bones"]["arm"]["rotation"]["0.25"]).unwrap();
    let ours = |p: Vec3| turn(p, Vec3::ZERO, [30.0, 40.0, 50.0]);
    let theirs = |p: Vec3| turn(p, Vec3::ZERO, [-written[0], -written[1], written[2]]);
    for p in [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ] {
        // Sculta to Minecraft, turned there, and back.
        let there = Vec3::new(-p.x, p.z, p.y);
        let moved = theirs(there);
        let back = Vec3::new(-moved.x, moved.z, moved.y);
        assert!(
            (back - ours(p)).len() < 1e-5,
            "{p:?}: {back:?} instead of {:?}",
            ours(p)
        );
    }
}

#[test]
fn angles_do_not_jump_between_keys() {
    let mut scene = waving();
    let spin = (0..=12).map(|i| (f64::from(i) / 12.0, [f64::from(i) * 30.0, 5.0, 0.0]));
    let motion = Motion {
        rotation: spin.collect(),
        ..Default::default()
    };
    scene.animate("spin", "arm", motion).unwrap();
    let file = exported(&scene, Format::BedrockAnimation);
    let keys = file["animations"]["spin"]["bones"]["arm"]["rotation"]
        .as_object()
        .unwrap();
    let mut last: Option<[f64; 3]> = None;
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort_by(|a, b| a.0.parse::<f64>().unwrap().total_cmp(&b.0.parse().unwrap()));
    for (time, value) in sorted {
        let now = floats::<3>(value).unwrap();
        if let Some(last) = last {
            let step = (0..3).map(|k| (now[k] - last[k]).abs()).fold(0.0, f64::max);
            assert!(step < 45.0, "a jump of {step} degrees at {time}");
        }
        last = Some(now);
    }
}

#[test]
fn a_blockbench_project_carries_the_animations_and_gives_them_back() {
    let scene = waving();
    let project = exported(&scene, Format::BbModel);
    let clip = &project["animations"][0];
    assert_eq!(clip["name"], "wave");
    assert_eq!(clip["loop"], "loop");
    // Blockbench finds the bones by the id of their group.
    let shoulder = &project["outliner"][0]["children"][0];
    assert_eq!(shoulder["name"], "shoulder");
    assert_eq!(
        clip["animators"][shoulder["uuid"].as_str().unwrap()]["name"],
        "shoulder"
    );

    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded = load_scene_from_bytes(&bytes, Format::BbModel, &ConvertOptions::new()).unwrap();
    let (ours, back) = (
        &scene.animations()["wave"],
        &loaded.scene.animations()["wave"],
    );
    assert_eq!((back.length, back.looped), (ours.length, ours.looped));
    for bone in ["shoulder", "arm"] {
        let (ours, back) = (&ours.bones[bone], &back.bones[bone]);
        for (a, b) in [
            (&ours.rotation, &back.rotation),
            (&ours.position, &back.position),
        ] {
            assert_eq!(a.len(), b.len(), "{bone}");
            for (a, b) in a.iter().zip(b) {
                assert_eq!(a.0, b.0);
                assert!(
                    (0..3).all(|k| (a.1[k] - b.1[k]).abs() < 1e-3),
                    "{bone}: {a:?} {b:?}"
                );
            }
        }
    }
}

#[test]
fn a_key_on_a_turned_group_moves_the_same_way_once_the_turn_is_baked() {
    // A group that rests turned 90 degrees about Y and swings 30 degrees about its own X.
    let project = json!({
        "meta": { "format_version": "5.0" },
        "resolution": { "width": 16, "height": 16 },
        "elements": [{ "type": "cube", "uuid": "c", "from": [0, 0, 0], "to": [1, 2, 3], "faces": { "up": { "uv": [0, 0, 1, 1] } } }],
        "outliner": [{ "name": "wing", "uuid": "g", "origin": [0, 0, 0], "rotation": [0, 90, 0], "children": ["c"] }],
        "animations": [{ "name": "flap", "loop": "once", "length": 1, "animators": { "g": { "name": "wing", "type": "bone",
            "keyframes": [
                { "channel": "rotation", "time": 0.5, "data_points": [{ "x": "30", "y": 0, "z": "0" }] },
                { "channel": "rotation", "time": 0.7, "data_points": [{ "x": "math.sin(1)", "y": 0, "z": 0 }] }
            ] } } }],
    });
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded = load_scene_from_bytes(&bytes, Format::BbModel, &ConvertOptions::new()).unwrap();
    let clip = &loaded.scene.animations()["flap"];
    assert!(!clip.looped);
    let keys = &clip.bones["wing"].rotation;
    assert_eq!(keys.len(), 1, "an expression cannot be kept");
    assert!(
        loaded.warnings.iter().any(|w| w.contains("expression")),
        "{:?}",
        loaded.warnings
    );
    let swap = |v: Vec3| Vec3::new(-v.x, v.z, v.y);
    let p = Vec3::new(3.0, 1.0, 2.0);
    let expected = turn(p, Vec3::ZERO, [30.0, 90.0, 0.0]);
    let baked = swap(turn(p, Vec3::ZERO, [0.0, 90.0, 0.0]));
    let moved = swap(turn(baked, Vec3::ZERO, keys[0].1));
    assert!(
        (moved - expected).len() < 1e-6,
        "{moved:?} instead of {expected:?}"
    );
}

#[test]
fn an_animation_needs_a_bone_and_keys_in_order() {
    let mut scene = waving();
    let at = |keys: &[f64]| Motion {
        rotation: keys.iter().map(|&t| (t, [0.0; 3])).collect(),
        ..Default::default()
    };
    let e = scene
        .animate("wave", "leg", at(&[0.0]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("leg"), "{e}");
    for keys in [&[0.5, 0.5][..], &[1.0, 0.0], &[-1.0], &[f64::NAN], &[]] {
        assert!(scene.animate("wave", "arm", at(keys)).is_err(), "{keys:?}");
    }
    let still = Scene::new();
    let settings = MinecraftOptions::default();
    assert!(minecraft::export_scene(&still, Format::BedrockAnimation, "a", &settings).is_err());
}

#[test]
fn undo_takes_an_animation_back() {
    let mut scene = waving();
    scene.checkpoint("before");
    let motion = Motion {
        rotation: vec![(0.0, [0.0; 3])],
        ..Default::default()
    };
    scene.animate("extra", "arm", motion).unwrap();
    assert!(scene.animations().contains_key("extra"));
    scene.rollback("before").unwrap();
    assert!(!scene.animations().contains_key("extra"));
    assert!(scene.animations().contains_key("wave"));
}

#[test]
fn animations_are_exported_whole_or_said_to_be_left_out() {
    let dir = folder("animated");
    let (scene, path) = (waving(), dir.join("a.animation.json"));
    // Asking for one part still writes the clips, which belong to the scene.
    scene
        .export_minecraft(&path, Format::BedrockAnimation, Some("arm"))
        .unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("shoulder"));

    let opts = ConvertOptions {
        to_up: UpAxis::ZUp,
        ..ConvertOptions::new()
    };
    let loaded = LoadedConversion::from_scene(scene, "sculta", &opts).unwrap();
    let report = export_loaded_to_file(&loaded, &dir.join("a.bbmodel"), None, &opts).unwrap();
    assert!(
        report.warnings.iter().any(|w| w.contains("--to-up")),
        "{:?}",
        report.warnings
    );
    let error = export_loaded_to_file(&loaded, &path, None, &opts).unwrap_err();
    assert!(error.to_string().contains("--to-up"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}
