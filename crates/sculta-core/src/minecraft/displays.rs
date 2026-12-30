//! Entities made of block displays and their `animate()` clips: a data pack that plays them, a rig
//! for a plugin that poses the displays itself, and a page to watch them.
//!
//! Coordinates are blocks around the feet of an entity that looks south, as one does at yaw 0: `+X`
//! east, `+Y` up, and the front at `+Z`.

use super::animation::nearest;
use super::blocks::{block_color, is_air};
use super::model::{from_scene, num, nums, turn, Limits, Model};
use super::{clean_name, MinecraftOptions, PIXELS};
use crate::animation::{Animation, Keys, Motion};
use crate::codecs::write_zip_aligned_stored;
use crate::instancing::mat3_to_quat;
use crate::math::Vec3;
use crate::scene::Scene;
use serde_json::{json, Map, Value};

/// Ticks from one pose to the next. The client draws the way between them.
const STEP: usize = 2;
const TICKS: f64 = 20.0;
/// Displays of one entity; past this neither the game nor a command keeps up.
const MAX_PIECES: usize = 4096;
/// A display without thickness has no light on it.
const THINNEST: f64 = 0.005;

const AXES: [Vec3; 3] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(0.0, 0.0, 1.0),
];

const fn to_entity(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, -v.y)
}

const fn from_entity(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.z, v.y)
}

struct Bone {
    name: String,
    parent: Option<usize>,
    pivot: Vec3,
}

/// One block display.
struct Piece {
    bone: usize,
    /// Number of its block.
    block: usize,
    center: Vec3,
    /// Edges, as long as the box.
    edges: [Vec3; 3],
}

struct Clip<'a> {
    name: &'a str,
    ticks: usize,
    source: &'a Animation,
}

struct Entity<'a> {
    bones: Vec<Bone>,
    pieces: Vec<Piece>,
    /// Block state, and whether it glows.
    blocks: Vec<(String, bool)>,
    clips: Vec<Clip<'a>>,
    blocks_per_unit: f64,
}

/// Where the points of a bone go: the image of the origin and of each axis.
#[derive(Clone, Copy)]
struct Pose {
    origin: Vec3,
    axes: [Vec3; 3],
}

impl Pose {
    fn turn(&self, v: Vec3) -> Vec3 {
        self.axes[0] * v.x + self.axes[1] * v.y + self.axes[2] * v.z
    }

    fn place(&self, p: Vec3) -> Vec3 {
        self.origin + self.turn(p)
    }
}

/// The transformation of a display: a unit block scaled, turned and moved.
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    translation: [f64; 3],
    rotation: [f64; 4],
    scale: [f64; 3],
}

fn rounded<const N: usize>(v: [f64; N]) -> [f64; N] {
    // Adding zero turns -0.0 into 0.0.
    v.map(|v| (v * 1e4).round() / 1e4 + 0.0)
}

impl Shape {
    /// Of the box with this centre and these edges, and whether its corners stay square.
    fn new(center: Vec3, [x, y, z]: [Vec3; 3]) -> (Self, bool) {
        let scale = [x, y, z].map(Vec3::len);
        let [x, y, z] = [x, y, z].map(Vec3::normalized);
        let square = [x.dot(y), x.dot(z), y.dot(z)];
        let square = square.iter().all(|d| d.abs() < 1e-3);
        let y = (y - x * x.dot(y)).normalized();
        let z = x.cross(y);
        let half = (x * scale[0] + y * scale[1] + z * scale[2]) * 0.5;
        let shape = Self {
            translation: rounded((center - half).to_array()),
            rotation: rounded(mat3_to_quat(
                &[0, 1, 2].map(|row| [x, y, z].map(|column| column.to_array()[row])),
            )),
            scale: rounded(scale),
        };
        (shape, square)
    }

    /// The lowest and the highest corner of the space it takes.
    fn corners(&self) -> [Vec3; 2] {
        let [x, y, z, w] = self.rotation;
        let axis = Vec3::new(x, y, z);
        let halves = [0, 1, 2].map(|k| {
            let half = AXES[k] * (self.scale[k] / 2.0);
            half + axis.cross(axis.cross(half) + half * w) * 2.0
        });
        let sum = |v: [Vec3; 3]| v[0] + v[1] + v[2];
        let center = Vec3::from_array(self.translation) + sum(halves);
        let reach = sum(halves.map(|h| Vec3::from_array(h.to_array().map(f64::abs))));
        [center - reach, center + reach]
    }
}

/// Value of a track, held before its first key and after its last.
fn sample(keys: &Keys, time: f64, rest: [f64; 3]) -> [f64; 3] {
    let next = keys.iter().position(|(t, _)| *t >= time);
    match next {
        Some(0) => keys[0].1,
        Some(i) => {
            let ((t0, a), (t1, b)) = (keys[i - 1], keys[i]);
            let x = (time - t0) / (t1 - t0);
            [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * x)
        }
        None => keys.last().map_or(rest, |k| k.1),
    }
}

impl<'a> Entity<'a> {
    fn new(
        scene: &'a Scene,
        opts: &MinecraftOptions,
        warnings: &mut Vec<String>,
    ) -> Result<Self, String> {
        let limits = Limits {
            meshes: false,
            rotation: &|_| true,
            blocks: true,
        };
        let Model {
            bones,
            atlas,
            blocks,
        } = from_scene(scene, opts, &limits, warnings)?;
        // The model looks north.
        let place = |v: Vec3| Vec3::new(-v.x, v.y, -v.z) * (1.0 / PIXELS);
        let mut pieces = Vec::new();
        let mut mixed = Vec::new();
        for (bone, b) in bones.iter().enumerate() {
            for cube in &b.cubes {
                let sides = cube.sides.iter().flatten();
                let shown: Vec<usize> = sides.filter_map(|s| s.block(&atlas)).collect();
                let count = |b: &usize| shown.iter().filter(|o| *o == b).count();
                // The first of the most common ones.
                let Some(&block) = shown.iter().rev().max_by_key(|b| count(b)) else {
                    continue;
                };
                if count(&block) < shown.len() && !mixed.contains(&b.name) {
                    mixed.push(b.name.clone());
                }
                if is_air(&blocks[block].0) {
                    continue;
                }
                let edge = |k: usize| {
                    let size = (cube.to[k] - cube.from[k]) / PIXELS;
                    // Turned half a circle around Y with the model, X and Z point the other way.
                    let axis = if k == 1 { AXES[k] } else { -AXES[k] };
                    let turned = turn(axis, Vec3::ZERO, cube.rotation);
                    place(turned) * PIXELS * size.max(THINNEST)
                };
                pieces.push(Piece {
                    bone,
                    block,
                    center: place(Vec3::from_array(cube.center())),
                    edges: [0, 1, 2].map(edge),
                });
            }
        }
        if pieces.is_empty() {
            return Err("nothing to show: every block is air".into());
        }
        if pieces.len() > MAX_PIECES {
            return Err(format!(
                "{} block displays are too many for one entity (at most {MAX_PIECES}): build it from boxes, or lower the detail with --blocks",
                pieces.len()
            ));
        }
        if !mixed.is_empty() {
            warnings.push(format!(
                "a display shows a single block, so these boxes of several materials took the most common one: {}",
                mixed.join(", ")
            ));
        }
        let clips = scene.animations().iter().map(|(name, source)| Clip {
            name,
            ticks: ((source.length * TICKS).round() as usize).max(1),
            source,
        });
        let entity = Self {
            bones: bones
                .into_iter()
                .map(|b| Bone {
                    name: b.name,
                    parent: b.parent,
                    pivot: place(b.pivot),
                })
                .collect(),
            pieces,
            blocks,
            clips: clips.collect(),
            blocks_per_unit: scene.unit.meters_per_unit(),
        };
        Ok(entity)
    }

    fn motion(&self, clip: &Clip<'a>, bone: usize) -> Option<&'a Motion> {
        clip.source.bones.get(&self.bones[bone].name)
    }

    /// Every display at a tick of a clip, or at rest, and whether all of them are still boxes.
    fn shapes(&self, at: Option<(&Clip<'a>, usize)>) -> (Vec<Shape>, bool) {
        let mut poses: Vec<Pose> = Vec::with_capacity(self.bones.len());
        for (i, bone) in self.bones.iter().enumerate() {
            let motion = at.and_then(|(clip, tick)| Some((self.motion(clip, i)?, tick)));
            let local = |p: Vec3| {
                let Some((motion, tick)) = motion else {
                    return p;
                };
                let time = tick as f64 / TICKS;
                let scale = sample(&motion.scale, time, [1.0; 3]);
                let v = from_entity(p - bone.pivot).to_array();
                // Shrunk to nothing, a box still has to know which way it is turned.
                let v = [0, 1, 2].map(|k| v[k] * if scale[k] == 0.0 { 1e-7 } else { scale[k] });
                let turned = turn(
                    Vec3::from_array(v),
                    Vec3::ZERO,
                    sample(&motion.rotation, time, [0.0; 3]),
                );
                let moved = Vec3::from_array(sample(&motion.position, time, [0.0; 3]));
                to_entity(turned + moved * self.blocks_per_unit) + bone.pivot
            };
            let origin = local(Vec3::ZERO);
            let axes = AXES.map(|axis| local(axis) - origin);
            poses.push(match bone.parent.map(|p| poses[p]) {
                Some(parent) => Pose {
                    origin: parent.place(origin),
                    axes: axes.map(|a| parent.turn(a)),
                },
                None => Pose { origin, axes },
            });
        }
        let mut square = true;
        let shapes = self.pieces.iter().map(|piece| {
            let pose = &poses[piece.bone];
            let edges = piece.edges.map(|e| pose.turn(e));
            let (shape, whole) = Shape::new(pose.place(piece.center), edges);
            square &= whole;
            shape
        });
        (shapes.collect(), square)
    }

    /// The poses of a clip: when each one starts, how many ticks it takes, and the displays that
    /// change from the pose before. The first one sets them all.
    fn frames(&self, clip: &Clip<'a>, warnings: &mut Vec<String>) -> Vec<Frame> {
        let mut last: Vec<Option<Shape>> = vec![None; self.pieces.len()];
        let mut whole = true;
        let frames = (0..clip.ticks).step_by(STEP).map(|start| {
            let ticks = STEP.min(clip.ticks - start);
            let (shapes, square) = self.shapes(Some((clip, start + ticks)));
            whole &= square;
            let news = shapes.into_iter().zip(&mut last).map(|(shape, last)| {
                let new = (*last != Some(shape)).then_some(shape);
                *last = Some(shape);
                new
            });
            Frame {
                start,
                ticks,
                shapes: news.collect(),
            }
        });
        let frames = frames.collect();
        if !whole {
            warnings.push(format!(
                "clip '{}' stretches turned boxes out of square, which a display cannot show: scale them evenly, or along their own edges",
                clip.name
            ));
        }
        frames
    }

    /// `[min x, y, z, max x, y, z]` around the displays.
    fn bounds<'s>(shapes: impl IntoIterator<Item = &'s Shape>) -> [f64; 6] {
        let mut bounds = crate::math::Aabb::empty();
        for corner in shapes.into_iter().flat_map(Shape::corners) {
            bounds.include(corner);
        }
        let ([a, b, c], [d, e, f]) = (bounds.min.to_array(), bounds.max.to_array());
        [a, b, c, d, e, f]
    }
}

struct Frame {
    start: usize,
    ticks: usize,
    shapes: Vec<Option<Shape>>,
}

/// Names that move on their own in the rig unless a clip turns them; the legs have to come last.
const LEGS: [&str; 4] = ["LEG_R", "SHIN_R", "LEG_L", "SHIN_L"];
const LOOSE: [&str; 3] = ["CAPE", "HAIR", "SKIRT"];

/// The rig: bones, displays and keys, in the format the viewer of MultiverseCreatures reads.
pub(super) fn write_rig(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let entity = Entity::new(scene, opts, warnings)?;
    let bones = &entity.bones;
    let moved = |i: usize| entity.clips.iter().any(|c| entity.motion(c, i).is_some());

    // One bone carries all the others. It is the outermost group, or one made for it.
    let single = bones.iter().filter(|b| b.parent.is_none()).count() == 1;
    let label = |i: usize| match i {
        0 if single => "ROOT".to_string(),
        i => bones[i].name.to_uppercase(),
    };
    // A part that never moves is no bone of its own: it rides the group it is in. Neither is a
    // group below a leg.
    let is_leg = |i: usize| LEGS.contains(&&*label(i));
    let rides = |i: usize| {
        let leaf = !bones.iter().any(|b| b.parent == Some(i));
        let below = || std::iter::successors(bones[i].parent, |&p| bones[p].parent).any(is_leg);
        let known = is_leg(i) || LOOSE.contains(&&*label(i));
        !known && !moved(i) && !(single && i == 0) && (leaf || below())
    };
    let mut order: Vec<usize> = (0..bones.len()).filter(|&i| !rides(i)).collect();
    let leg = |i: usize| {
        LEGS.iter()
            .position(|l| *l == label(i))
            .map_or(0, |p| p + 1)
    };
    order.sort_by_key(|&i| leg(i));
    // Place of each bone in the file, after the one that carries them all.
    let extra = usize::from(!single);
    let place = |i: usize| order.iter().position(|&o| o == i).map(|p| p + extra);
    let parent =
        |i: usize| std::iter::successors(bones[i].parent, |&p| bones[p].parent).find_map(place);

    let legs = order.iter().filter(|&&i| leg(i) > 0).count();
    let early = |&i: &usize| parent(i).is_some_and(|p| Some(p) > place(i));
    if (legs != 0 && legs != 4) || order.iter().any(early) {
        return Err(format!(
            "the rig walks on its own with {}: it needs the four of them and nothing hung below that moves; rename them to animate the legs by hand",
            LEGS.join(", ")
        ));
    }
    let mut listed: Vec<(String, i64, Vec3)> = Vec::new();
    if !single {
        listed.push(("ROOT".into(), -1, Vec3::ZERO));
    }
    for &i in &order {
        let above = parent(i).map_or(extra as i64 - 1, |p| p as i64);
        listed.push((label(i), above, bones[i].pivot));
    }
    for (i, (bone, ..)) in listed.iter().enumerate() {
        if listed[..i].iter().any(|(other, ..)| other == bone) {
            return Err(format!(
                "two bones of the rig would be called {bone}: its names are in capitals, and ROOT is the one around everything"
            ));
        }
    }

    let mut left_out = Vec::new();
    let mut moves = Map::new();
    for clip in &entity.clips {
        let mut turns = Map::new();
        let mut travel = Vec::new();
        for &i in &order {
            let Some(motion) = entity.motion(clip, i) else {
                continue;
            };
            let at = place(i).unwrap_or(0);
            if !motion.rotation.is_empty() {
                turns.insert(at.to_string(), track(&yaw_pitch_roll(&motion.rotation)));
            }
            if at == 0 {
                let keys = motion.position.iter().map(|&(t, v)| {
                    let v = to_entity(Vec3::from_array(v)) * entity.blocks_per_unit;
                    (t, v.to_array())
                });
                travel = keys.collect();
            } else if !motion.position.is_empty() {
                left_out.push(format!("position of {} in {}", bones[i].name, clip.name));
            }
            if !motion.scale.is_empty() {
                left_out.push(format!("scale of {} in {}", bones[i].name, clip.name));
            }
        }
        let frames = entity.frames(clip, &mut Vec::new());
        let size = Entity::bounds(frames.iter().flat_map(|f| f.shapes.iter().flatten()));
        moves.insert(
            clip.name.to_string(),
            json!({
                "label": clip.name,
                "ticks": clip.ticks,
                "loop": clip.source.looped,
                "bones": turns,
                "travel": track(&travel),
                "trails": [], "slashes": [], "rings": [],
                "size": nums(size),
            }),
        );
    }
    if !left_out.is_empty() {
        warnings.push(format!(
            "the rig only turns its bones and moves the group around all of them, so these keys are not in it: {}",
            left_out.join(", ")
        ));
    }
    let plain: Vec<&str> = entity.blocks.iter().map(|b| &*b.0).collect();
    let plain = plain
        .iter()
        .filter(|b| b.contains('[') || !b.starts_with("minecraft:"));
    let plain: Vec<&str> = plain.copied().collect();
    if !plain.is_empty() {
        warnings.push(format!(
            "the rig names materials, which have no block states or mods: {}",
            plain.join(", ")
        ));
    }

    let (rest, _) = entity.shapes(None);
    let size = Entity::bounds(&rest);
    let pieces = entity.pieces.iter().zip(&rest).map(|(piece, shape)| {
        let (block, glows) = &entity.blocks[piece.block];
        let id = block.split('[').next().unwrap_or(block);
        json!({
            "k": "b",
            "m": id.rsplit(':').next().unwrap_or(id).to_uppercase(),
            "g": i32::from(*glows),
            "t": nums(shape.translation),
            "q": nums(shape.rotation),
            "s": nums(shape.scale),
        })
    });
    let owner = |p: &Piece| place(p.bone).or_else(|| parent(p.bone)).unwrap_or(0);
    let hip = listed.iter().find(|(bone, ..)| bone == LEGS[0]);
    let list = listed
        .iter()
        .map(|(bone, above, at)| json!([bone, above, num(at.x), num(at.y), num(at.z)]));
    let document = json!({
        "key": name,
        "name": name,
        "kind": "blocks",
        "group": "Bosses",
        "size": nums(size),
        "boxes": entity.pieces.len(),
        "poses": { "idle": pieces.collect::<Vec<_>>() },
        "rig": {
            "bones": list.collect::<Vec<_>>(),
            "owners": entity.pieces.iter().map(owner).collect::<Vec<_>>(),
            "carry": [], "spend": [],
            "leg": num(hip.map_or(1.0, |(.., at)| at.y)),
            "middle": num((size[1] + size[4]) / 2.0),
            "blade": { "bone": 0, "base": [0, 0, 0], "tip": [0, 0, 0], "color": [1, 1, 1] },
        },
        "moves": moves,
    });
    serde_json::to_vec(&document).map_err(|e| e.to_string())
}

/// Keys as `[tick, a, b, c, 1]`; the 1 means at an even pace.
fn track(keys: &[(f64, [f64; 3])]) -> Value {
    let keys = keys
        .iter()
        .map(|&(t, [a, b, c])| json!([num(t * TICKS), num(a), num(b), num(c), 1]));
    keys.collect()
}

/// Turns around X, then Y, then Z of the scene, as pitch, yaw and roll applied yaw first.
fn yaw_pitch_roll(keys: &Keys) -> Keys {
    // Without one of the two turns that trade places, the angles are the same ones.
    if [0, 1]
        .iter()
        .any(|&k| keys.iter().all(|(_, v)| v[k] == 0.0))
    {
        return keys.iter().map(|&(t, [x, y, z])| (t, [x, z, -y])).collect();
    }
    let ends = [keys.first(), keys.last()].map(|k| k.map_or(0.0, |k| k.0 * TICKS));
    let mut last = [0.0; 3];
    let ticks = ends[0].floor() as usize..=ends[1].ceil() as usize;
    let turns = ticks.map(|tick| {
        let time = tick as f64 / TICKS;
        let angles = sample(keys, time, [0.0; 3]);
        let [x, y, z] = AXES.map(|a| to_entity(turn(from_entity(a), Vec3::ZERO, angles)));
        let pitch = (-z.y).clamp(-1.0, 1.0).asin();
        let (yaw, roll) = if z.y.abs() > 1.0 - 1e-9 {
            ((-x.z).atan2(x.x), 0.0)
        } else {
            (z.x.atan2(z.z), x.y.atan2(y.y))
        };
        last = nearest([yaw, pitch, roll].map(f64::to_degrees), last);
        (time, [last[1], last[0], last[2]])
    });
    turns.collect()
}

/// Numbers of a list in a command. The suffix keeps the whole list of one type.
fn floats(v: &[f64]) -> String {
    let v: Vec<String> = v.iter().map(|v| format!("{v}f")).collect();
    format!("[{}]", v.join(","))
}

fn transformation(shape: &Shape) -> String {
    format!(
        "translation:{},left_rotation:{},scale:{}",
        floats(&shape.translation),
        floats(&shape.rotation),
        floats(&shape.scale)
    )
}

/// Data version of 26.3, which writes the tag of a block state with other names.
const NEW_BLOCK_STATES: i32 = 5023;

/// `minecraft:oak_log[axis=y]` as the tag of a command.
fn block_state(state: &str, data_version: i32) -> String {
    let [name, list] = if data_version < NEW_BLOCK_STATES {
        ["Name", "Properties"]
    } else {
        ["id", "properties"]
    };
    let (id, properties) = state.split_once('[').unwrap_or((state, ""));
    let properties: Vec<String> = properties
        .trim_end_matches(']')
        .split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| format!("{k}:\"{v}\""))
        .collect();
    if properties.is_empty() {
        format!("{{{name}:\"{id}\"}}")
    } else {
        format!("{{{name}:\"{id}\",{list}:{{{}}}}}", properties.join(","))
    }
}

/// Data version of the first release with each data pack format: major and minor number.
const PACK_FORMATS: [(i32, [u32; 2]); 17] = [
    (3337, [12, 0]),
    (3463, [15, 0]),
    (3578, [18, 0]),
    (3698, [26, 0]),
    (3837, [41, 0]),
    (3953, [48, 0]),
    (4080, [57, 0]),
    (4189, [61, 0]),
    (4325, [71, 0]),
    (4435, [80, 0]),
    (4438, [81, 0]),
    (4554, [88, 0]),
    (4671, [94, 1]),
    (4786, [101, 1]),
    (4903, [107, 1]),
    (5023, [121, 0]),
    (5136, [129, 0]),
];

/// The data pack: `summon`, `play/<clip>`, `stop`, `turn` and `remove`.
pub(super) fn write_datapack(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let known = |f: &&(i32, [u32; 2])| f.0 <= opts.data_version;
    let Some(&(_, [major, minor])) = PACK_FORMATS.iter().rev().find(known) else {
        return Err("block displays need --mc-version 1.19.4 or later".into());
    };
    let entity = Entity::new(scene, opts, warnings)?;
    // Dots would climb folders in a path.
    let id = |name: &str| clean_name(name).replace('.', "_");
    let ns = id(name);
    let folder = if major < 48 { "functions" } else { "function" };
    if major < 48 {
        warnings.push(
            "this data pack is for 1.19.4 to 1.20.6; pass --mc-version 1.21.11, or your release, for later ones".into(),
        );
    }

    let mut files: Vec<(String, String)> = Vec::new();
    let pack = if major < 88 {
        json!({ "pack_format": major, "description": name })
    } else {
        let format = [major, minor];
        json!({ "min_format": format, "max_format": format, "description": name })
    };
    files.push(("pack.mcmeta".into(), json!({ "pack": pack }).to_string()));
    for tag in ["load", "tick"] {
        let path = format!("data/minecraft/tags/{folder}/{tag}.json");
        let values = json!({ "values": [format!("{ns}:internal/{tag}")] });
        files.push((path, values.to_string()));
    }

    let root = format!("@e[type=minecraft:block_display,tag={ns}.root");
    let on_parts = format!("execute on passengers if entity @s[tag={ns}.part] run");
    let mut add = |path: &str, lines: &[String]| {
        let path = format!("data/{ns}/{folder}/{path}.mcfunction");
        let lines: Vec<String> = lines.iter().map(|line| format!("{line}\n")).collect();
        files.push((path, lines.concat()));
    };
    // A command for the entity that runs it, or else for the closest one. The other way round,
    // `remove` would go on to the next entity after its own.
    let public = |path: &str| {
        let run = format!("run function {ns}:internal/{path}");
        vec![
            format!(
                "execute unless entity @s[tag={ns}.root] as {root},sort=nearest,limit=1] {run}"
            ),
            format!("execute if entity @s[tag={ns}.root] {run}"),
        ]
    };

    let (rest, _) = entity.shapes(None);
    let parts = entity.pieces.iter().zip(&rest).map(|(piece, shape)| {
        let (block, glows) = &entity.blocks[piece.block];
        let light = if *glows { ",brightness:{sky:15,block:15}" } else { "" };
        format!(
            "{{id:\"minecraft:block_display\",Tags:[\"{ns}\",\"{ns}.part\"],block_state:{},transformation:{{{},right_rotation:[0f,0f,0f,1f]}}{light}}}",
            block_state(block, opts.data_version),
            transformation(shape)
        )
    });
    let parts: Vec<String> = parts.collect();
    add(
        "summon",
        &[
            format!(
                "summon minecraft:block_display ~ ~ ~ {{Tags:[\"{ns}\",\"{ns}.root\",\"{ns}.new\"],Passengers:[{}]}}",
                parts.join(",")
            ),
            format!("execute as @e[type=minecraft:block_display,tag={ns}.new,sort=nearest,limit=1] run function {ns}:internal/new"),
        ],
    );
    add(
        "internal/new",
        &[
            format!("tag @s remove {ns}.new"),
            format!("scoreboard players set @s {ns}.clip 0"),
            "tp @s ~ ~ ~ ~ 0".into(),
            format!("function {ns}:internal/turn"),
        ],
    );
    add("turn", &public("turn"));
    add(
        "internal/turn",
        &[
            format!("data modify storage {ns}:run turn set from entity @s Rotation"),
            format!("{on_parts} data modify entity @s Rotation set from storage {ns}:run turn"),
        ],
    );
    add("remove", &public("remove"));
    add(
        "internal/remove",
        &[format!("{on_parts} kill @s"), "kill @s".into()],
    );
    add(
        "internal/load",
        &[
            format!("scoreboard objectives add {ns}.clip dummy"),
            format!("scoreboard objectives add {ns}.tick dummy"),
        ],
    );
    add(
        "internal/tick",
        &[format!(
            "execute as {root}] if score @s {ns}.clip matches 1.. run function {ns}:internal/step"
        )],
    );

    // Passengers keep their order, so each display takes the first shape of the list and drops it.
    add(
        "internal/move",
        &[
            format!("data modify entity @s {{}} merge from storage {ns}:run pose[0]"),
            format!("data remove storage {ns}:run pose[0]"),
        ],
    );
    let pose = |shapes: &[Option<Shape>], ticks: usize| {
        let shapes = shapes.iter().map(|shape| match shape {
            Some(shape) => format!(
                "{{transformation:{{{}}},start_interpolation:0,interpolation_duration:{ticks}}}",
                transformation(shape)
            ),
            None => "{}".into(),
        });
        let shapes: Vec<String> = shapes.collect();
        [
            format!(
                "data modify storage {ns}:run pose set value [{}]",
                shapes.join(",")
            ),
            format!("{on_parts} function {ns}:internal/move"),
        ]
    };
    add("stop", &public("stop"));
    let still: Vec<_> = rest.into_iter().map(Some).collect();
    let mut stop = vec![format!("scoreboard players set @s {ns}.clip 0")];
    stop.extend(pose(&still, 2 * STEP));
    add("internal/stop", &stop);

    let mut step = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for clip in &entity.clips {
        let mut clip_id = id(clip.name);
        while taken.contains(&clip_id) {
            clip_id.push('_');
        }
        let number = taken.len() + 1;
        add(
            &format!("play/{clip_id}"),
            &public(&format!("play/{clip_id}")),
        );
        add(
            &format!("internal/play/{clip_id}"),
            &[
                format!("scoreboard players set @s {ns}.clip {number}"),
                format!("scoreboard players set @s {ns}.tick 0"),
            ],
        );
        step.push(format!(
            "execute if score @s {ns}.clip matches {number} run function {ns}:internal/clip/{clip_id}"
        ));
        let mut lines = Vec::new();
        for frame in entity.frames(clip, warnings) {
            let path = format!("internal/pose/{clip_id}_{}", frame.start);
            add(&path, &pose(&frame.shapes, frame.ticks));
            lines.push(format!(
                "execute if score @s {ns}.tick matches {} run function {ns}:{path}",
                frame.start
            ));
        }
        lines.push(format!("scoreboard players add @s {ns}.tick 1"));
        let end = if clip.source.looped {
            format!("scoreboard players set @s {ns}.tick 0")
        } else {
            format!("function {ns}:internal/stop")
        };
        lines.push(format!(
            "execute if score @s {ns}.tick matches {}.. run {end}",
            clip.ticks
        ));
        add(&format!("internal/clip/{clip_id}"), &lines);
        taken.push(clip_id);
    }
    add("internal/step", &step);

    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (&**p, t.as_bytes())).collect();
    Ok(write_zip_aligned_stored(&files, 1))
}

/// The page that plays the clips, which needs nothing but the file itself.
pub(super) fn write_preview(
    scene: &Scene,
    name: &str,
    opts: &MinecraftOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let entity = Entity::new(scene, opts, warnings)?;
    let flat = |s: &Shape| {
        let all = s.translation.iter().chain(&s.rotation).chain(&s.scale);
        all.map(|v| num(*v)).collect::<Value>()
    };
    let (rest, _) = entity.shapes(None);
    let mut all = rest.clone();
    let mut clips = Vec::new();
    for clip in &entity.clips {
        let frames = entity.frames(clip, warnings);
        all.extend(frames.iter().flat_map(|f| f.shapes.iter().flatten()));
        let frames = frames.iter().map(|f| {
            let shapes = f.shapes.iter().map(|s| s.as_ref().map(flat));
            json!([f.start, f.ticks, shapes.collect::<Vec<_>>()])
        });
        clips.push(json!({
            "name": clip.name,
            "ticks": clip.ticks,
            "loop": clip.source.looped,
            "frames": frames.collect::<Vec<_>>(),
        }));
    }
    let pieces = entity.pieces.iter().map(|p| {
        let (block, glows) = &entity.blocks[p.block];
        json!([block_color(block), glows])
    });
    let data = json!({
        "name": name,
        "size": nums(Entity::bounds(&all)),
        "pieces": pieces.collect::<Vec<_>>(),
        "rest": rest.iter().map(flat).collect::<Vec<_>>(),
        "clips": clips,
    });
    // Names come from the script, and must not close the page's own one.
    let data = data.to_string().replace('<', "\\u003c");
    Ok(include_str!("preview.html")
        .replace("{{data}}", &data)
        .into_bytes())
}
