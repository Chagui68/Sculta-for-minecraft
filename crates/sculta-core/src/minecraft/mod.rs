//! Minecraft formats: block/item, Bedrock/GeckoLib and Blockbench models, block structures, and
//! entities made of block displays.
//!
//! Sculta's front (`-Y`) becomes Minecraft's north (`-Z`), the side entity models look towards.
//! One metre is one block, which is 16 model pixels.

mod animation;
mod bbmodel;
mod blocks;
mod displays;
mod geo;
mod java;
mod model;
mod nbt;
mod structure;
#[cfg(test)]
mod tests;
mod texture;

use crate::animation::Animation;
use crate::convert::Format;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::scene::Scene;
use crate::units::Unit;
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path};

pub use blocks::{data_version, DEFAULT_DATA_VERSION};
pub(crate) use structure::Blocks;

/// Model pixels per metre.
const PIXELS: f64 = 16.0;

/// `(name, group path, mesh)` triples, as every importer returns them.
pub type Parts = Vec<(String, String, PolyMesh)>;

/// What a Minecraft file contains, in metres.
#[derive(Debug, Default)]
pub struct Imported {
    pub parts: Parts,
    /// Group paths and the point each one turns around.
    pub pivots: Vec<(String, Vec3)>,
    pub animations: BTreeMap<String, Animation>,
    pub warnings: Vec<String>,
    /// Every block of a structure, including the buried ones that `parts` does not show.
    pub(crate) blocks: Option<Blocks>,
}

/// Settings of the Minecraft exporters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinecraftOptions {
    /// Target data version (see [`data_version`]): picks the blocks and model features allowed.
    pub data_version: i32,
    /// Longest side in blocks for structures, or in cubes for shapes built out of cubes.
    /// `None` keeps the model's own size: one block per metre, one cube per pixel.
    pub blocks: Option<usize>,
    /// Build every shape out of cubes, for loaders without mesh support such as GeckoLib.
    pub cubes: bool,
    /// Texture id written in Java models, such as `mymod:block/lamp`.
    pub texture: Option<String>,
}

impl Default for MinecraftOptions {
    fn default() -> Self {
        Self {
            data_version: DEFAULT_DATA_VERSION,
            blocks: None,
            cubes: false,
            texture: None,
        }
    }
}

/// An exported document, with the texture that goes next to it when it does not embed one.
#[derive(Debug)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// PNG file contents.
    pub texture: Option<Vec<u8>>,
    pub warnings: Vec<String>,
}

/// Finds the file behind a resource: `(kind, id)`, such as `("textures", "mymod:block/lamp")`.
/// An empty id asks for the texture that belongs to the model itself.
pub type Assets<'a> = &'a dyn Fn(&str, &str) -> Option<Vec<u8>>;

/// Export `scene` in one of the Minecraft formats. `name` becomes the geometry or region name.
///
/// # Errors
/// Returns a message when the scene is empty, exceeds a format limit, or `format` is not a
/// Minecraft one.
pub fn export_scene(
    scene: &Scene,
    format: Format,
    name: &str,
    opts: &MinecraftOptions,
) -> Result<Exported, String> {
    let mut warnings = Vec::new();
    let name = clean_name(name);
    let (bytes, texture) = match format {
        Format::Schem | Format::Litematic | Format::Nbt => {
            let blocks = structure::from_scene(scene, &name, opts, &mut warnings)?;
            let mut out = export_blocks(&blocks, format, opts)?;
            out.warnings.splice(0..0, warnings);
            return Ok(out);
        }
        Format::JavaModel => java::write(scene, &name, opts, &mut warnings)?,
        Format::BedrockGeo => geo::write(scene, &name, opts, &mut warnings)?,
        Format::BedrockAnimation => (animation::write(scene)?, None),
        Format::BbModel => (bbmodel::write(scene, &name, opts, &mut warnings)?, None),
        Format::DisplayRig => (
            displays::write_rig(scene, &name, opts, &mut warnings)?,
            None,
        ),
        Format::Datapack => (
            displays::write_datapack(scene, &name, opts, &mut warnings)?,
            None,
        ),
        Format::DisplayPreview => (
            displays::write_preview(scene, &name, opts, &mut warnings)?,
            None,
        ),
        other => return Err(format!(".{other} is not a Minecraft format")),
    };
    Ok(Exported {
        bytes,
        texture,
        warnings,
    })
}

/// Write a block structure as it is.
pub(crate) fn export_blocks(
    blocks: &Blocks,
    format: Format,
    opts: &MinecraftOptions,
) -> Result<Exported, String> {
    let mut warnings = Vec::new();
    let bytes = match format {
        Format::Schem => structure::write_schem(blocks, opts),
        Format::Litematic => structure::write_litematic(blocks, opts),
        _ => structure::write_structure(blocks, opts, &mut warnings),
    };
    Ok(Exported {
        bytes: bytes?,
        texture: None,
        warnings,
    })
}

/// Import a Minecraft model or structure.
///
/// # Errors
/// Returns a message when the document is damaged, unsupported or empty.
pub fn import_parts(bytes: &[u8], format: Format, assets: Assets) -> Result<Imported, String> {
    match format {
        Format::Schem | Format::Litematic | Format::Nbt => {
            let regions = structure::read(bytes)?;
            Ok(Imported {
                parts: structure::to_parts(&regions)?,
                blocks: structure::merged("structure", &regions),
                ..Default::default()
            })
        }
        Format::JavaModel | Format::BedrockGeo | Format::BbModel => {
            let text = std::str::from_utf8(bytes).map_err(|_| "model is not UTF-8 text")?;
            let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("invalid model JSON: {e}"))?;
            // `.json` is shared by Java models and Bedrock geometry; the fields tell them apart.
            if json.get("outliner").is_some() {
                bbmodel::read(&json)
            } else if geo::is_geometry(&json) {
                geo::read(&json, assets)
            } else {
                java::read(&json, assets)
            }
        }
        other => Err(format!(".{other} is not a Minecraft format")),
    }
}

/// [`import_parts`] joined into one mesh.
///
/// # Errors
/// As [`import_parts`], or when `ext` is not a Minecraft extension.
pub fn import_merged(bytes: &[u8], ext: &str, assets: Assets) -> Result<PolyMesh, String> {
    let format =
        Format::minecraft(ext).ok_or_else(|| format!(".{ext} is not a Minecraft format"))?;
    let mut parts = import_parts(bytes, format, assets)?.parts.into_iter();
    let (_, _, mut merged) = parts.next().ok_or("file contains no geometry")?;
    for (_, _, part) in parts {
        merged.append_mesh(&part);
    }
    Ok(merged)
}

/// A scene that holds only `mesh`.
///
/// # Errors
/// Returns a message when the scene rejects the mesh.
pub fn single_part(mesh: &PolyMesh, unit: Unit, name: &str) -> Result<Scene, String> {
    let mut scene = Scene::new();
    scene.strict_manifold = false;
    scene.max_faces_per_part = 0;
    scene.unit = unit;
    scene
        .set_part(name, mesh.clone())
        .map_err(|e| e.to_string())?;
    Ok(scene)
}

/// Export `scene` to `path`, and its texture to a PNG of the same name in the same folder.
/// Returns the bytes written and what the format could not keep.
///
/// # Errors
/// As [`export_scene`], or when a file cannot be written.
pub fn export_to_file(
    scene: &Scene,
    format: Format,
    path: &Path,
    opts: &MinecraftOptions,
) -> Result<(usize, Vec<String>), String> {
    write_files(export_scene(scene, format, file_stem(path), opts)?, path)
}

/// Write a document and its texture.
pub(crate) fn write_files(out: Exported, path: &Path) -> Result<(usize, Vec<String>), String> {
    let stem = file_stem(path);
    let Exported {
        bytes,
        texture,
        mut warnings,
    } = out;
    let failed = |p: &Path, e: std::io::Error| format!("write {}: {e}", p.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    }
    std::fs::write(path, &bytes).map_err(|e| failed(path, e))?;
    let mut written = bytes.len();
    if let Some(png) = texture {
        let png = texture::sign(png);
        let mut target = path.with_file_name(format!("{stem}.png"));
        // The generated texture is meant to be painted over; that work must survive.
        if std::fs::read(&target).is_ok_and(|old| !texture::is_signed(&old)) {
            let kept = target.display().to_string();
            target = path.with_file_name(format!("{stem}_sculta.png"));
            warnings.push(format!(
                "kept {kept}, which Sculta did not write; the new texture is {}",
                target.display()
            ));
        }
        std::fs::write(&target, &png).map_err(|e| failed(&target, e))?;
        written += png.len();
    }
    Ok((written, warnings))
}

/// Reject outputs that would write their different textures to the same PNG.
///
/// # Errors
/// Names the two files in conflict.
pub fn check_textures<'a>(outputs: impl IntoIterator<Item = &'a Path>) -> Result<(), String> {
    let mut seen: HashMap<std::path::PathBuf, &Path> = HashMap::new();
    for path in outputs {
        let ext = Format::path_extension(path);
        if !matches!(
            Format::minecraft(&ext),
            Some(Format::JavaModel | Format::BedrockGeo)
        ) {
            continue;
        }
        let png = path.with_file_name(format!("{}.png", file_stem(path)));
        if let Some(other) = seen.insert(png.clone(), path) {
            return Err(format!(
                "{} and {} would both write {}; give them different names or folders",
                other.display(),
                path.display(),
                png.display()
            ));
        }
    }
    Ok(())
}

/// How many folders up a resource pack can start.
pub const PACK_DEPTH: usize = 12;

/// Look a resource up next to `model`, and in the resource pack or mod that contains it, at most
/// `depth` folders up counting its own.
#[must_use]
pub fn find_asset(model: &Path, kind: &str, id: &str, depth: usize) -> Option<Vec<u8>> {
    // A relative path would hide the folders above the current one.
    let model = &std::path::absolute(model).unwrap_or_else(|_| model.to_path_buf());
    let dir = model.parent()?;
    let stem = file_stem(model);
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let ext = if kind == "models" { "json" } else { "png" };
    let read = |p: &Path| std::fs::read(p).ok();
    if id.is_empty() {
        let file = format!("{stem}.{ext}");
        return read(&dir.join(&file)).or_else(|| {
            dir.ancestors().take(depth).find_map(|a| {
                let textures = a.join(kind);
                read(&textures.join("entity").join(&file)).or_else(|| read(&textures.join(&file)))
            })
        });
    }
    // The id comes from the file: it must not climb out of the pack.
    let relative = format!("{namespace}/{kind}/{path}.{ext}");
    let relative = Path::new(&relative);
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let beside = dir.join(relative.file_name()?);
    dir.ancestors()
        .take(depth)
        .map(|a| a.join(relative))
        .chain((beside != *model).then_some(beside))
        .find_map(|p| read(&p))
}

/// File name without its extension, double ones such as `.geo.json` counting as one.
#[must_use]
pub fn file_stem(path: &Path) -> &str {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let first = Format::DOUBLE_EXTENSIONS.iter();
    first
        .filter_map(|ext| ext.split_once('.'))
        .find_map(|(first, _)| stem.strip_suffix(first)?.strip_suffix('.'))
        .unwrap_or(stem)
}

/// Lowercase identifier made of the characters resource names allow.
fn clean_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() || "_-.".contains(c) => c,
            _ => '_',
        })
        .collect();
    if name.is_empty() {
        "model".into()
    } else {
        name
    }
}

const fn to_minecraft(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.z, v.y)
}

const fn to_sculta(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.z, v.y)
}

/// `faces` grouped into connected shells. With `weld`, corners at the same position count as joined.
fn components(mesh: &PolyMesh, faces: &[usize], weld: bool) -> Vec<Vec<usize>> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut at: HashMap<[u64; 3], usize> = HashMap::new();
    let mut parent: Vec<usize> = Vec::with_capacity(mesh.verts.len());
    for (i, v) in mesh.verts.iter().enumerate() {
        // Adding zero turns -0.0 into 0.0.
        let key = v.to_array().map(|c| (c + 0.0).to_bits());
        parent.push(if weld { *at.entry(key).or_insert(i) } else { i });
    }
    for &fi in faces {
        for pair in mesh.faces[fi].verts.windows(2) {
            let (a, b) = (root(&mut parent, pair[0]), root(&mut parent, pair[1]));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut shells: Vec<Vec<usize>> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for &fi in faces {
        let Some(&v) = mesh.faces[fi].verts.first() else {
            continue;
        };
        let shell = *index.entry(root(&mut parent, v)).or_insert_with(|| {
            shells.push(Vec::new());
            shells.len() - 1
        });
        shells[shell].push(fi);
    }
    shells
}
