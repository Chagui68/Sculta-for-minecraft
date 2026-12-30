//! Animations: `.animation.json`, which Bedrock and GeckoLib play, and the clips of a Blockbench project.
//!
//! Both write angles and distances as the Bedrock geometry does: X mirrored, X and Y angles flipped.

use super::model::{euler, num, nums, turn};
use super::{to_minecraft, PIXELS};
use crate::animation::{Animation, Keys, Motion};
use crate::math::Vec3;
use crate::scene::Scene;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const AXES: [Vec3; 3] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(0.0, 0.0, 1.0),
];

/// Angles in Sculta's axes of a turn given in Minecraft's, or the other way round: swapping the axes
/// twice gives the first ones back.
fn swapped(turned: impl Fn(Vec3) -> Vec3) -> [f64; 3] {
    euler(AXES.map(|axis| to_minecraft(turned(to_minecraft(axis)))))
}

/// The way of writing `angles` that is closest to `last`, so nothing spins between two keys.
pub(super) fn nearest(angles: [f64; 3], last: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = angles;
    let close = |a: [f64; 3]| [0, 1, 2].map(|k| a[k] + 360.0 * ((last[k] - a[k]) / 360.0).round());
    let away = |a: &[f64; 3]| (0..3).map(|k| (a[k] - last[k]).abs()).sum::<f64>();
    let (same, other) = (close(angles), close([x + 180.0, 180.0 - y, z + 180.0]));
    if away(&other) < away(&same) {
        other
    } else {
        same
    }
}

/// Rotation keys with their axes swapped.
fn swap_angles(keys: &Keys) -> Keys {
    let single = |v: &[f64; 3]| v.iter().filter(|v| **v != 0.0).count() < 2;
    // A turn around one axis stays as its author wrote it.
    let plain = keys.iter().all(|(_, v)| single(v));
    let mut last: Option<[f64; 3]> = None;
    let swap = |&(time, v): &(f64, [f64; 3])| {
        let mut out = if single(&v) {
            [-v[0], v[2], v[1]]
        } else {
            swapped(|p| turn(p, Vec3::ZERO, v))
        };
        if let Some(last) = last.filter(|_| !plain) {
            out = nearest(out, last);
        }
        last = Some(out);
        (time, out)
    };
    keys.iter().map(swap).collect()
}

/// Every channel of a bone with its keys, in the space of the file.
pub(super) fn channels(motion: &Motion, scene: &Scene) -> [(&'static str, Keys); 3] {
    let pixels = PIXELS * scene.unit.meters_per_unit();
    let moved = |&(time, v): &(f64, [f64; 3])| {
        let v = to_minecraft(Vec3::from_array(v)) * pixels;
        (time, [-v.x, v.y, v.z])
    };
    let rotation = swap_angles(&motion.rotation).into_iter();
    let scale = motion.scale.iter().map(|&(t, [x, y, z])| (t, [x, z, y]));
    [
        (
            "rotation",
            rotation.map(|(t, [x, y, z])| (t, [-x, -y, z])).collect(),
        ),
        ("position", motion.position.iter().map(moved).collect()),
        ("scale", scale.collect()),
    ]
}

pub(super) fn write(scene: &Scene) -> Result<Vec<u8>, String> {
    if scene.animations().is_empty() {
        return Err(
            "the scene has no animations: add them with animate(\"walk\", \"leg\", rot=[(time, x, y, z), ...])"
                .into(),
        );
    }
    let mut clips = Map::new();
    for (name, clip) in scene.animations() {
        // The keys of the file are sorted as text, and readers take them in that order.
        let digits = clip.length.max(1.0).log10() as usize + 1;
        let moment = |t: f64| {
            let text = format!("{:?}", (t * 1e4).round() / 1e4);
            let whole = text.find('.').unwrap_or(text.len());
            format!("{}{text}", "0".repeat(digits.saturating_sub(whole)))
        };
        let mut bones = Map::new();
        for (bone, motion) in &clip.bones {
            let mut out = Map::new();
            for (channel, keys) in channels(motion, scene) {
                if !keys.is_empty() {
                    let keys = keys.iter().map(|(t, v)| (moment(*t), nums(*v)));
                    out.insert(channel.into(), Value::Object(keys.collect()));
                }
            }
            bones.insert(bone.clone(), out.into());
        }
        let mut out = json!({ "animation_length": num(clip.length), "bones": bones });
        if clip.looped {
            out["loop"] = true.into();
        }
        clips.insert(name.clone(), out);
    }
    let document = json!({ "format_version": "1.8.0", "animations": clips });
    serde_json::to_vec(&document).map_err(|e| e.to_string())
}

/// What an animated group of a project needs to be read.
pub(super) struct Target<'a> {
    pub name: &'a str,
    /// Rest angles of the group, then of every group around it, outwards.
    pub rest: Vec<[f64; 3]>,
}

/// The clips of a Blockbench project, in metres and Sculta's axes, for a model whose rest turns are
/// already part of its shape.
pub(super) fn read_project<'a>(
    json: &Value,
    target: impl Fn(&str) -> Option<Target<'a>>,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, Animation> {
    let version = json["meta"]["format_version"].as_str().unwrap_or("0");
    let version = version.split('.').next().and_then(|v| v.parse().ok());
    // Since version 5 a project keeps its keys in the axes of the model.
    let mirror = if version.unwrap_or(0u32) < 5 {
        -1.0
    } else {
        1.0
    };
    let (mut expressions, mut curves) = (0, 0);
    let mut clips = BTreeMap::new();
    for clip in json["animations"].as_array().into_iter().flatten() {
        let mut bones = BTreeMap::new();
        for (id, animator) in clip["animators"].as_object().into_iter().flatten() {
            let Some(Target { name, rest }) = target(id) else {
                continue;
            };
            let mut raw: [Keys; 3] = Default::default();
            for key in animator["keyframes"].as_array().into_iter().flatten() {
                let channel = match key["channel"].as_str() {
                    Some("rotation") => 0,
                    Some("position") => 1,
                    Some("scale") => 2,
                    _ => continue,
                };
                // The second point of a break is where the next stretch starts.
                let point = key["data_points"].as_array().and_then(|p| p.last());
                let value = |axis: &str| {
                    let v = &point?[axis];
                    let number = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
                    (number.abs() < 1e6).then_some(number)
                };
                let time = key["time"].as_f64().filter(|t| (0.0..1e6).contains(t));
                let at = (time, value("x"), value("y"), value("z"));
                let (Some(t), Some(x), Some(y), Some(z)) = at else {
                    expressions += 1;
                    continue;
                };
                let straight = matches!(key["interpolation"].as_str(), None | Some("linear"));
                curves += usize::from(!straight);
                raw[channel].push((t, [x, y, z]));
            }
            for keys in &mut raw {
                keys.sort_by(|a, b| a.0.total_cmp(&b.0));
                keys.dedup_by(|a, b| a.0 == b.0);
            }
            let motion = unmirrored(raw, mirror, &rest);
            if motion.check().is_ok() {
                bones.insert(name.to_string(), motion);
            }
        }
        if bones.is_empty() {
            continue;
        }
        let end = bones.values().map(Motion::end).fold(0.0, f64::max);
        let length = clip["length"].as_f64().filter(|l| *l < 1e6);
        let animation = Animation {
            length: length.unwrap_or(0.0).max(end),
            looped: clip["loop"] == "loop",
            bones,
        };
        let name = clip["name"].as_str().unwrap_or("animation");
        clips.insert(name.to_string(), animation);
    }
    if expressions > 0 {
        warnings.push(format!(
            "{expressions} animation keys skipped: only plain numbers are read, not an expression"
        ));
    }
    if curves > 0 {
        warnings.push(format!(
            "{curves} curved animation keys read as straight ones"
        ));
    }
    clips
}

/// Rotation, position and scale keys of a project in Sculta's axes, with the rest turns taken out.
fn unmirrored([rotation, position, scale]: [Keys; 3], mirror: f64, rest: &[[f64; 3]]) -> Motion {
    let outwards = |v: Vec3, turns: &[[f64; 3]]| {
        let turned = |v, angles: &[f64; 3]| turn(v, Vec3::ZERO, *angles);
        turns.iter().fold(v, turned)
    };
    let rotation = rotation.into_iter();
    let mut rotation: Keys = rotation
        .map(|(t, [x, y, z])| (t, [x * mirror, y * mirror, z]))
        .collect();
    if rest.iter().all(|r| *r == [0.0; 3]) {
        rotation = swap_angles(&rotation);
    } else {
        let placed = AXES.map(|axis| outwards(axis, rest));
        let mut last = [0.0; 3];
        for (_, angles) in &mut rotation {
            let total = [0, 1, 2].map(|k| rest[0][k] + angles[k]);
            let moved = AXES.map(|axis| outwards(turn(axis, Vec3::ZERO, total), &rest[1..]));
            // Takes every axis from where it rests to where the key puts it.
            let whole =
                swapped(|v| (0..3).fold(Vec3::ZERO, |sum, k| sum + moved[k] * placed[k].dot(v)));
            last = nearest(whole, last);
            *angles = last;
        }
    }
    let position = position.into_iter().map(|(t, [x, y, z])| {
        let v = outwards(Vec3::new(x * mirror, y, z), &rest[1..]);
        (t, (to_minecraft(v) * (1.0 / PIXELS)).to_array())
    });
    let scale = scale.into_iter().map(|(t, [x, y, z])| (t, [x, z, y]));
    Motion {
        rotation,
        position: position.collect(),
        scale: scale.collect(),
    }
}
