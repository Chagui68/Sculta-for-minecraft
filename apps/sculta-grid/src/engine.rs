//! Isolated per-cell Sculta evaluation, aspect-matched rendering (in-process or CLI),
//! live orbiting, ghost parent/child diff compositing, and export.

use crate::taste::SceneStats;
use sculta_core::invariants::MeshInvariants;
use sculta_core::render::{Camera, render_camera_png_bytes, render_view_png_bytes};
use sculta_core::{PolyMesh, Scene};
use sculta_lang::{Dialect, eval_script};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Default hero front-3/4 azimuth in degrees (Z-up, nose faces +Y).
pub const DEFAULT_YAW_DEG: f64 = 42.0;
/// Default hero elevation in degrees.
pub const DEFAULT_PITCH_DEG: f64 = 26.0;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// How each grid cell evaluates and renders Sculta-Pipe scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecBackend {
    /// Embedded `sculta-lang` + `sculta-core` (one isolated `Scene` per cell, ~2-5 ms).
    Embedded,
    /// Subprocess `sculta eval --strict --scene --render <png>` via stdin.
    Cli,
}

impl ExecBackend {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Embedded => "In-Process",
            Self::Cli => "CLI",
        }
    }
}

/// Camera projection preset for a cell viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Iso,
    Quad,
    Front,
    Top,
}

impl ViewMode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Iso => "Iso",
            Self::Quad => "Quad",
            Self::Front => "Front",
            Self::Top => "Top",
        }
    }

    #[must_use]
    pub fn as_sculta_arg(self) -> &'static str {
        match self {
            Self::Iso => "iso",
            Self::Quad => "quad",
            Self::Front => "front",
            Self::Top => "top",
        }
    }

    /// Cycle between `Iso` and `Quad` for quick per-cell inspection.
    #[must_use]
    pub fn toggle_quad(self) -> Self {
        match self {
            Self::Quad => Self::Iso,
            _ => Self::Quad,
        }
    }
}

/// Custom orbit, zoom, and pan camera state (Z-up right-handed coordinates).
#[derive(Debug, Clone, Copy)]
pub struct OrbitAngles {
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    /// Orthographic zoom multiplier (`1.0` default; `>1.0` zooms in, `<1.0` zooms out).
    pub zoom: f64,
    /// Horizontal camera-plane pan offset in bounding-radius units.
    pub pan_x: f64,
    /// Vertical camera-plane pan offset in bounding-radius units.
    pub pan_y: f64,
}

impl Default for OrbitAngles {
    fn default() -> Self {
        Self {
            yaw_deg: DEFAULT_YAW_DEG,
            pitch_deg: DEFAULT_PITCH_DEG,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

/// Result of evaluating and rendering a single Sculta-Pipe script.
#[derive(Debug, Clone)]
pub struct EvalOutput {
    pub script: String,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub stats: SceneStats,
    pub mesh: Option<Arc<PolyMesh>>,
    pub diagnostics: String,
    pub elapsed_ms: f64,
}

/// Locate a usable `sculta` CLI binary (for [`ExecBackend::Cli`]).
#[must_use]
pub fn detect_cli_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("SCULTA_BIN") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let rel_candidates = [
        PathBuf::from("../../target/release/sculta"),
        PathBuf::from("../../target/debug/sculta"),
        PathBuf::from("target/release/sculta"),
        PathBuf::from("target/debug/sculta"),
    ];
    for c in rel_candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("sculta");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Evaluate `script` and render an aspect-matched RGBA preview using the chosen backend.
///
/// # Errors
/// Returns an error string if evaluation, rendering, or PNG decoding fails.
pub fn eval_and_render(
    script: &str,
    backend: ExecBackend,
    cli_bin: Option<&Path>,
    view: ViewMode,
    orbit: Option<OrbitAngles>,
    dims: (usize, usize),
) -> Result<EvalOutput, String> {
    match backend {
        ExecBackend::Embedded => eval_embedded(script, view, orbit, dims),
        ExecBackend::Cli => {
            let bin = cli_bin.ok_or_else(|| {
                "sculta CLI binary not found (set SCULTA_BIN or run `cargo build --release`)"
                    .to_owned()
            })?;
            eval_cli(script, bin, view, dims.0.max(dims.1))
        }
    }
}

fn eval_embedded(
    script: &str,
    view: ViewMode,
    orbit: Option<OrbitAngles>,
    dims: (usize, usize),
) -> Result<EvalOutput, String> {
    let t0 = Instant::now();
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, script)?;
    let part_names = scene.part_names();
    if part_names.is_empty() {
        return Err("script produced zero geometry parts".to_owned());
    }

    let mesh = scene
        .merged_scene_mesh()
        .map_err(|e| format!("merge scene mesh: {e}"))?;
    let merged_inv = MeshInvariants::compute(&mesh);
    let watertight = part_names
        .iter()
        .all(|n| scene.get_invariants(n).is_ok_and(|inv| inv.watertight));
    let non_manifold: usize = part_names
        .iter()
        .filter_map(|n| scene.get_invariants(n).ok())
        .map(|inv| inv.non_manifold_edges + inv.non_manifold_verts)
        .sum();
    let boundary_edges: usize = part_names
        .iter()
        .filter_map(|n| scene.get_invariants(n).ok())
        .map(|inv| inv.boundary_edges)
        .sum();
    let genus: i64 = part_names
        .iter()
        .filter_map(|n| scene.get_invariants(n).ok())
        .map(|inv| inv.genus.max(0))
        .sum();
    let volume: f64 = part_names
        .iter()
        .filter_map(|n| scene.get_invariants(n).ok())
        .map(|inv| inv.volume.max(0.0))
        .sum();

    let stats = SceneStats {
        part_count: part_names.len(),
        verts: merged_inv.verts,
        faces: merged_inv.faces,
        watertight,
        non_manifold,
        boundary_edges,
        genus,
        volume,
        surface_area: merged_inv.surface_area,
        bbox_min: merged_inv.bbox_min,
        bbox_max: merged_inv.bbox_max,
        size: merged_inv.size,
        components: merged_inv.components,
    };

    let (width, height, rgba) = render_mesh_rgba(&mesh, &stats, view, orbit, dims)?;
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    Ok(EvalOutput {
        script: script.to_owned(),
        rgba,
        width,
        height,
        stats,
        mesh: Some(Arc::new(mesh)),
        diagnostics: obs.text,
        elapsed_ms,
    })
}

fn eval_cli(
    script: &str,
    cli_bin: &Path,
    view: ViewMode,
    size: usize,
) -> Result<EvalOutput, String> {
    let t0 = Instant::now();
    let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_png = std::env::temp_dir().join(format!("sculta-grid-{pid}-{id}.png"));

    let mut child = Command::new(cli_bin)
        .args([
            "eval",
            "--strict",
            "--scene",
            "--view",
            view.as_sculta_arg(),
            "--size",
            &size.to_string(),
            "--render",
        ])
        .arg(&tmp_png)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", cli_bin.display()))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| format!("write script to sculta stdin: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait for sculta CLI: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    if !output.status.success() {
        let _ = fs::remove_file(&tmp_png);
        let msg = if stderr.trim().is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr.trim().to_owned()
        };
        return Err(if msg.is_empty() {
            format!("sculta CLI exited with {}", output.status)
        } else {
            msg
        });
    }

    let png_bytes = fs::read(&tmp_png).map_err(|e| format!("read CLI render: {e}"))?;
    let _ = fs::remove_file(&tmp_png);
    let (width, height, rgba) = decode_png_rgba(&png_bytes)?;

    let mut scene = Scene::new();
    let stats = if eval_script(&mut scene, Dialect::Pipe, script).is_ok() {
        scene
            .merged_scene_mesh()
            .ok()
            .map(|m| {
                let inv = MeshInvariants::compute(&m);
                SceneStats {
                    part_count: scene.part_names().len(),
                    verts: inv.verts,
                    faces: inv.faces,
                    watertight: inv.watertight,
                    non_manifold: inv.non_manifold_edges + inv.non_manifold_verts,
                    boundary_edges: inv.boundary_edges,
                    genus: inv.genus.max(0),
                    volume: inv.volume.max(0.0),
                    surface_area: inv.surface_area,
                    bbox_min: inv.bbox_min,
                    bbox_max: inv.bbox_max,
                    size: inv.size,
                    components: inv.components,
                }
            })
            .unwrap_or_default()
    } else {
        SceneStats {
            part_count: 1,
            watertight: true,
            ..SceneStats::default()
        }
    };

    Ok(EvalOutput {
        script: script.to_owned(),
        rgba,
        width,
        height,
        stats,
        mesh: None,
        diagnostics: stdout,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

fn build_iso_camera(
    bbox_min: [f64; 3],
    bbox_max: [f64; 3],
    angles: OrbitAngles,
    width: usize,
    height: usize,
) -> Camera {
    let w = width.clamp(64, 1024);
    let h = height.clamp(64, 1024);
    let center = [
        (bbox_min[0] + bbox_max[0]) * 0.5,
        (bbox_min[1] + bbox_max[1]) * 0.5,
        (bbox_min[2] + bbox_max[2]) * 0.5,
    ];
    let sx = (bbox_max[0] - bbox_min[0]).abs();
    let sy = (bbox_max[1] - bbox_min[1]).abs();
    let sz = (bbox_max[2] - bbox_min[2]).abs();
    let diag = (sx * sx + sy * sy + sz * sz).sqrt().max(0.5);
    let radius = diag * 0.5;
    let dist = radius * 3.6;
    let yaw = angles.yaw_deg.to_radians();
    let pitch = angles.pitch_deg.clamp(-82.0, 82.0).to_radians();
    let dir = [
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        pitch.sin(),
    ];
    // Camera right & up basis vectors for screen-space panning.
    let fwd = [-dir[0], -dir[1], -dir[2]];
    let right_raw = [fwd[1], -fwd[0], 0.0];
    let rlen = (right_raw[0] * right_raw[0] + right_raw[1] * right_raw[1])
        .sqrt()
        .max(1e-6);
    let right = [right_raw[0] / rlen, right_raw[1] / rlen, 0.0];
    let cam_up = [
        right[1] * fwd[2] - right[2] * fwd[1],
        right[2] * fwd[0] - right[0] * fwd[2],
        right[0] * fwd[1] - right[1] * fwd[0],
    ];
    let px = angles.pan_x.clamp(-1.4, 1.4) * radius;
    let py = angles.pan_y.clamp(-1.4, 1.4) * radius;
    let target = [
        center[0] + right[0] * px + cam_up[0] * py,
        center[1] + right[1] * px + cam_up[1] * py,
        center[2] + right[2] * px + cam_up[2] * py,
    ];
    let eye = [
        target[0] + dist * dir[0],
        target[1] + dist * dir[1],
        target[2] + dist * dir[2],
    ];
    // Keep wide models framed cleanly in portrait cards while filling landscape cards edge-to-edge.
    let aspect = (w as f64 / h as f64).clamp(0.45, 2.5);
    let zoom = angles.zoom.clamp(0.45, 3.2);
    let ortho_h = (radius * 2.15) / (aspect.min(1.0) * zoom);
    Camera {
        eye,
        target,
        up: [0.0, 0.0, 1.0],
        width: w,
        height: h,
        ortho_height: Some(ortho_h),
        fov_y_degrees: None,
    }
}

/// Re-render an already-evaluated mesh into tightly packed RGBA8 pixels matching `dims`.
///
/// # Errors
/// Returns an error string if rendering or PNG decoding fails.
pub fn render_mesh_rgba(
    mesh: &PolyMesh,
    stats: &SceneStats,
    view: ViewMode,
    orbit: Option<OrbitAngles>,
    dims: (usize, usize),
) -> Result<(u32, u32, Vec<u8>), String> {
    let png_bytes = match view {
        ViewMode::Iso => {
            let angles = orbit.unwrap_or_default();
            let cam = build_iso_camera(stats.bbox_min, stats.bbox_max, angles, dims.0, dims.1);
            render_camera_png_bytes(mesh, &cam)?
        }
        _ => {
            let sq = dims.0.min(dims.1).clamp(128, 768);
            render_view_png_bytes(mesh, sq, view.as_sculta_arg())?
        }
    };
    decode_png_rgba(&png_bytes)
}

/// Render `child` with a translucent ghost silhouette & wireframe overlay of `parent`
/// from the exact same world-space camera, matching NEN's compare/diff overlay.
///
/// # Errors
/// Returns an error string if rendering or PNG decoding fails.
#[expect(clippy::too_many_arguments, reason = "pure renderer entry point")]
pub fn render_compare_rgba(
    child: &PolyMesh,
    parent: &PolyMesh,
    child_stats: &SceneStats,
    parent_stats: &SceneStats,
    orbit: Option<OrbitAngles>,
    dims: (usize, usize),
    bg_srgb: [u8; 3],
    ghost_srgb: [u8; 3],
) -> Result<(u32, u32, Vec<u8>), String> {
    let bmin = [
        child_stats.bbox_min[0].min(parent_stats.bbox_min[0]),
        child_stats.bbox_min[1].min(parent_stats.bbox_min[1]),
        child_stats.bbox_min[2].min(parent_stats.bbox_min[2]),
    ];
    let bmax = [
        child_stats.bbox_max[0].max(parent_stats.bbox_max[0]),
        child_stats.bbox_max[1].max(parent_stats.bbox_max[1]),
        child_stats.bbox_max[2].max(parent_stats.bbox_max[2]),
    ];
    let cam = build_iso_camera(bmin, bmax, orbit.unwrap_or_default(), dims.0, dims.1);
    let child_png = render_camera_png_bytes(child, &cam)?;
    let parent_png = render_camera_png_bytes(parent, &cam)?;

    let (w, h, mut child_rgba) = decode_png_rgba(&child_png)?;
    let (pw, ph, parent_rgba) = decode_png_rgba(&parent_png)?;
    if pw != w || ph != h {
        return Err("compare render dimension mismatch".to_owned());
    }

    let uw = w as usize;
    let uh = h as usize;
    let mut parent_mask = vec![false; uw * uh];
    let inv_h = 1.0f32 / uh.max(1) as f32;
    for y in 0..uh {
        let t = y as f32 * inv_h;
        let br = (246.0 - 12.0 * t) as i16;
        let bg = (248.0 - 11.0 * t) as i16;
        let bb = (252.0 - 8.0 * t) as i16;
        for x in 0..uw {
            let idx = (y * uw + x) * 4;
            let is_bg = (i16::from(parent_rgba[idx]) - br).abs() <= 2
                && (i16::from(parent_rgba[idx + 1]) - bg).abs() <= 2
                && (i16::from(parent_rgba[idx + 2]) - bb).abs() <= 2;
            parent_mask[y * uw + x] = !is_bg;
        }
    }

    recolor_studio_bg(&mut child_rgba, w, h, bg_srgb);

    // Composite parent silhouette fill (10% alpha) + crisp 1px edge outline (55% alpha).
    for y in 0..uh {
        for x in 0..uw {
            let p_idx = y * uw + x;
            if !parent_mask[p_idx] {
                continue;
            }
            let is_boundary = x == 0
                || y == 0
                || x + 1 == uw
                || y + 1 == uh
                || !parent_mask[p_idx - 1]
                || !parent_mask[p_idx + 1]
                || !parent_mask[p_idx - uw]
                || !parent_mask[p_idx + uw];
            // Also pick up internal dark feature lines rendered by Sculta on the parent mesh.
            let c_off = p_idx * 4;
            let lum = (u16::from(parent_rgba[c_off])
                + u16::from(parent_rgba[c_off + 1])
                + u16::from(parent_rgba[c_off + 2]))
                / 3;
            let alpha = if is_boundary {
                0.62f32
            } else if lum < 82 {
                0.28f32
            } else {
                0.10f32
            };
            let inv_a = 1.0 - alpha;
            for ch in 0..3 {
                let dst = f32::from(child_rgba[c_off + ch]);
                let src = f32::from(ghost_srgb[ch]);
                child_rgba[c_off + ch] = (dst * inv_a + src * alpha).clamp(0.0, 255.0) as u8;
            }
        }
    }

    Ok((w, h, child_rgba))
}

fn decode_png_rgba(png: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    rune::image::png_rgba_bytes(png).ok_or_else(|| "failed to decode rendered PNG".to_owned())
}

/// Replace Sculta's deterministic studio gradient backdrop (`#f6f8fc` → `#eaedf4`)
/// with a solid sRGB color matching the active NEN theme canvas (`paper` or `ink`).
pub fn recolor_studio_bg(rgba: &mut [u8], width: u32, height: u32, target: [u8; 3]) {
    let w = width as usize;
    let h = height.max(1) as usize;
    let inv_h = 1.0f32 / h as f32;
    let row_bytes = w * 4;
    for (y, row) in rgba.chunks_exact_mut(row_bytes).enumerate().take(h) {
        let t = y as f32 * inv_h;
        let br = (246.0 - 12.0 * t) as i16;
        let bg = (248.0 - 11.0 * t) as i16;
        let bb = (252.0 - 8.0 * t) as i16;
        for px in row.as_chunks_mut::<4>().0 {
            let dr = (i16::from(px[0]) - br).abs();
            let dg = (i16::from(px[1]) - bg).abs();
            let db = (i16::from(px[2]) - bb).abs();
            if dr <= 2 && dg <= 2 && db <= 2 {
                px[0] = target[0];
                px[1] = target[1];
                px[2] = target[2];
            }
        }
    }
}

/// Export a Sculta-Pipe script and/or geometry file (`sculta`, `glb`, `stl`, `step`, `3mf`, `obj`, `svg`).
///
/// # Errors
/// Returns an error string if evaluation or file writing fails.
pub fn export_artifact(
    script: &str,
    out_dir: &Path,
    stem: &str,
    ext: &str,
) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("create export dir {}: {e}", out_dir.display()))?;
    let path = out_dir.join(format!("{stem}.{ext}"));
    if ext.eq_ignore_ascii_case("sculta") {
        fs::write(&path, script).map_err(|e| format!("write {}: {e}", path.display()))?;
        return Ok(path);
    }

    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script)?;
    if ext.eq_ignore_ascii_case("svg") {
        scene
            .export_blueprint_svg_scene(&path)
            .map_err(|e| format!("export svg: {e}"))?;
        return Ok(path);
    }
    scene
        .export_scene_path(&path)
        .map_err(|e| format!("export {ext}: {e}"))?;
    Ok(path)
}

/// Render a fast `96×96` RGBA thumbnail directly from a Sculta-Pipe script (untinted studio bg).
///
/// # Errors
/// Returns an error string if evaluation or rendering fails.
pub fn render_script_thumbnail(script: &str, size: usize) -> Result<(u32, u32, Vec<u8>), String> {
    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script)?;
    let mesh = scene
        .merged_scene_mesh()
        .map_err(|e| format!("merge thumbnail mesh: {e}"))?;
    let inv = MeshInvariants::compute(&mesh);
    let stats = SceneStats {
        bbox_min: inv.bbox_min,
        bbox_max: inv.bbox_max,
        size: inv.size,
        ..SceneStats::default()
    };
    render_mesh_rgba(&mesh, &stats, ViewMode::Iso, None, (size, size))
}

/// Export a batch of cells (`.glb` + `.sculta` per cell) plus a tiled `contact_sheet.png`.
///
/// # Errors
/// Returns an error string if directory creation, model export, or PNG encoding fails.
pub fn export_batch_with_sheet(
    items: &[(String, String)],
    tiles: &[(u32, u32, Vec<u8>)],
    cols: usize,
    bg_srgb: [u8; 3],
    border_srgb: [u8; 3],
    out_dir: &Path,
    ext: &str,
) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("create batch dir {}: {e}", out_dir.display()))?;
    for (stem, script) in items {
        let _ = export_artifact(script, out_dir, stem, "sculta")?;
        let _ = export_artifact(script, out_dir, stem, ext)?;
    }
    if !tiles.is_empty() {
        let sheet_path = out_dir.join("contact_sheet.png");
        write_contact_sheet_png(tiles, cols.max(1), bg_srgb, border_srgb, &sheet_path)?;
    }
    Ok(out_dir.to_path_buf())
}

/// Composite RGBA tiles into a clean monochrome contact sheet PNG with 1px hairlines.
///
/// # Errors
/// Returns an error string if the output file cannot be written.
pub fn write_contact_sheet_png(
    tiles: &[(u32, u32, Vec<u8>)],
    cols: usize,
    bg_srgb: [u8; 3],
    border_srgb: [u8; 3],
    path: &Path,
) -> Result<(), String> {
    let cols = cols.max(1).min(tiles.len().max(1));
    let rows = tiles.len().div_ceil(cols).max(1);
    let tile_w = tiles
        .iter()
        .map(|(w, _, _)| *w as usize)
        .max()
        .unwrap_or(256);
    let tile_h = tiles
        .iter()
        .map(|(_, h, _)| *h as usize)
        .max()
        .unwrap_or(256);
    let gap = 12usize;
    let pad = 16usize;
    let sheet_w = pad * 2 + cols * tile_w + cols.saturating_sub(1) * gap;
    let sheet_h = pad * 2 + rows * tile_h + rows.saturating_sub(1) * gap;

    let mut rgb = vec![0u8; sheet_w * sheet_h * 3];
    for px in rgb.as_chunks_mut::<3>().0 {
        px[0] = bg_srgb[0];
        px[1] = bg_srgb[1];
        px[2] = bg_srgb[2];
    }

    for (idx, (tw, th, rgba)) in tiles.iter().enumerate() {
        let r = idx / cols;
        let c = idx % cols;
        let x0 = pad + c * (tile_w + gap);
        let y0 = pad + r * (tile_h + gap);
        let tw = *tw as usize;
        let th = *th as usize;
        let ox = x0 + tile_w.saturating_sub(tw) / 2;
        let oy = y0 + tile_h.saturating_sub(th) / 2;

        // Draw 1px hairline border around the tile slot
        for x in x0..(x0 + tile_w).min(sheet_w) {
            set_rgb(&mut rgb, sheet_w, x, y0, border_srgb);
            set_rgb(
                &mut rgb,
                sheet_w,
                x,
                (y0 + tile_h).saturating_sub(1),
                border_srgb,
            );
        }
        for y in y0..(y0 + tile_h).min(sheet_h) {
            set_rgb(&mut rgb, sheet_w, x0, y, border_srgb);
            set_rgb(
                &mut rgb,
                sheet_w,
                (x0 + tile_w).saturating_sub(1),
                y,
                border_srgb,
            );
        }

        // Blit tile interior (leaving 1px border crisp)
        for ty in 1..th.saturating_sub(1) {
            let dy = oy + ty;
            if dy >= sheet_h {
                continue;
            }
            for tx in 1..tw.saturating_sub(1) {
                let dx = ox + tx;
                if dx >= sheet_w {
                    continue;
                }
                let src = (ty * tw + tx) * 4;
                if src + 2 < rgba.len() {
                    let dst = (dy * sheet_w + dx) * 3;
                    rgb[dst] = rgba[src];
                    rgb[dst + 1] = rgba[src + 1];
                    rgb[dst + 2] = rgba[src + 2];
                }
            }
        }
    }

    let png = encode_rgb_png(sheet_w as u32, sheet_h as u32, &rgb);
    fs::write(path, png).map_err(|e| format!("write {}: {e}", path.display()))
}

fn set_rgb(buf: &mut [u8], stride: usize, x: usize, y: usize, col: [u8; 3]) {
    let idx = (y * stride + x) * 3;
    if idx + 2 < buf.len() {
        buf[idx] = col[0];
        buf[idx + 1] = col[1];
        buf[idx + 2] = col[2];
    }
}

/// Minimal pure-Rust truecolor RGB PNG encoder (stored zlib blocks, zero dependencies).
fn encode_rgb_png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let row_len = w as usize * 3;
    let mut raw = Vec::with_capacity((row_len + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter type 0 (None)
        let start = y * row_len;
        let end = (start + row_len).min(rgb.len());
        raw.extend_from_slice(&rgb[start..end]);
    }

    // Zlib stream with stored (uncompressed) deflate blocks (max 65535 bytes per block).
    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let len = (raw.len() - offset).min(65535);
        let is_final = u8::from(offset + len >= raw.len());
        zlib.push(is_final);
        let l16 = len as u16;
        zlib.extend_from_slice(&l16.to_le_bytes());
        zlib.extend_from_slice(&(!l16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
    }
    let adler = adler32(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // color type 2 = RGB
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn crc32(tag: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(tag, data).to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_sheet_png_encodes_and_decodes_cleanly() {
        let tile = vec![120u8; 32 * 32 * 4];
        let path =
            std::env::temp_dir().join(format!("sculta_grid_sheet_test_{}.png", std::process::id()));
        let _ = fs::remove_file(&path);
        write_contact_sheet_png(
            &[(32, 32, tile.clone()), (32, 32, tile)],
            2,
            [244, 244, 242],
            [220, 220, 218],
            &path,
        )
        .expect("write contact sheet");
        let bytes = fs::read(&path).expect("read png");
        let (w, h, rgba) = decode_png_rgba(&bytes).expect("decode contact sheet");
        assert!(w > 64 && h > 32);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let _ = fs::remove_file(&path);
    }
}
