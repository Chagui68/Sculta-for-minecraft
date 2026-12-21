//! Sculta Grid — interactive evolutionary 3D blockout studio powered by Rune and Sculta.
//!
//! Start with a single window, divide it into `1..=24` live sub-windows, generate variations
//! via instant parametric Sculta-Pipe synthesis or a local LLM (Ollama / OpenAI-compatible),
//! click your preferred shape to evolve, pin 2+ shapes for crossover breeding, reject bad
//! candidates in place, edit Sculta-Pipe live in the Inspector, and drag any viewport to orbit.

mod engine;
mod icons;
mod llm;
mod synth;
mod taste;
mod ui;

use engine::{ExecBackend, OrbitAngles, ViewMode};
use icons::IconSet;
use llm::{ApiKind, ArenaLedger, ArenaRunOutcome, GenerationMode, LlmConfig, LlmStats};
use rune::{
    App, AppSpec, Drag, Key, KeyEvent, MagnifyEvent, MenuItem, Phase, Pixels, TextEdit, Titlebar,
    Tx, Waker, WheelEvent,
};
use sculta_core::PolyMesh;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use synth::{Candidate, Genome, MutationTemp, ScriptParam};
use taste::{FeatureVec, SceneStats, ShapeStash, TasteModel};

pub const MIN_GRID: usize = 1;
pub const MAX_GRID: usize = 24;
pub const GRID_PRESETS: &[usize] = &[1, 2, 4, 6, 9, 10, 12, 16];
const MAX_UNDO: usize = 16;
const DRAG_THRESHOLD_PX: f32 = 4.0;
const ORBIT_DRAG_MAX_DIM: usize = 220;

const OPEN_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenMono-Regular.woff2");
const OPEN_MONO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/OpenMono-Medium.woff2");
const OPEN_MONO_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/OpenMono-SemiBold.woff2");

/// NEN-style monochrome studio theme (`paper` light default, `ink` dark).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTheme {
    Paper,
    Ink,
}

impl StudioTheme {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Paper => "paper",
            Self::Ink => "ink",
        }
    }

    /// sRGB background color substituted into Sculta renders so viewports match `--bg-surface`/`--bg-canvas`.
    #[must_use]
    pub fn viewport_bg_srgb(self) -> [u8; 3] {
        match self {
            Self::Paper => [0xF4, 0xF4, 0xF2],
            Self::Ink => [0x14, 0x14, 0x14],
        }
    }

    /// Ghost wireframe overlay color in sRGB (subtle high-contrast ink or paper outline).
    #[must_use]
    pub fn ghost_srgb(self) -> [u8; 3] {
        match self {
            Self::Paper => [0x16, 0x16, 0x16],
            Self::Ink => [0xF3, 0xF3, 0xF1],
        }
    }

    /// 1px border color in sRGB for exported contact sheets.
    #[must_use]
    pub fn border_srgb(self) -> [u8; 3] {
        match self {
            Self::Paper => [0xE5, 0xE5, 0xE2],
            Self::Ink => [0x24, 0x24, 0x24],
        }
    }

    #[must_use]
    pub fn toggled(self) -> Self {
        match self {
            Self::Paper => Self::Ink,
            Self::Ink => Self::Paper,
        }
    }
}

/// Origin of a cell's Sculta-Pipe script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellSource {
    Parametric,
    LocalLlm,
    LlmRepaired,
    LlmFallback,
    Edited,
}

impl CellSource {
    #[must_use]
    pub fn badge(self) -> &'static str {
        match self {
            Self::Parametric => "param",
            Self::LocalLlm => "llm",
            Self::LlmRepaired => "llm*",
            Self::LlmFallback => "fallback",
            Self::Edited => "edit",
        }
    }
}

/// Lifecycle state of a single grid sub-window.
#[derive(Debug, Clone)]
pub enum CellState {
    Loading {
        message: String,
        stream_preview: String,
        tokens: usize,
    },
    Ready {
        script: String,
        stats: Box<SceneStats>,
        features: Box<FeatureVec>,
        mesh: Option<Arc<PolyMesh>>,
        elapsed_ms: f64,
        source: CellSource,
        note: Option<String>,
        diagnostics: String,
    },
    Error {
        script: String,
        message: String,
    },
}

/// One isolated Sculta viewport inside the grid.
pub struct Cell {
    pub id: u64,
    pub label: String,
    pub genome: Option<Genome>,
    pub model_name: Option<String>,
    pub pinned: bool,
    pub state: CellState,
    pub pixels: Pixels,
    pub has_pixels: bool,
    pub orbit: Option<OrbitAngles>,
    pub drag_origin: OrbitAngles,
    pub dragging: bool,
    pub view_override: Option<ViewMode>,
}

impl Cell {
    fn loading(
        id: u64,
        label: String,
        genome: Option<Genome>,
        model_name: Option<String>,
        message: &str,
    ) -> Self {
        Self {
            id,
            label,
            genome,
            model_name,
            pinned: false,
            state: CellState::Loading {
                message: message.to_owned(),
                stream_preview: String::new(),
                tokens: 0,
            },
            pixels: Pixels::new(),
            has_pixels: false,
            orbit: None,
            drag_origin: OrbitAngles::default(),
            dragging: false,
            view_override: None,
        }
    }

    fn apply_pixels(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        self.pixels.set(width, height, rgba);
        self.has_pixels = true;
    }

    #[must_use]
    pub fn effective_view(&self, global: ViewMode) -> ViewMode {
        self.view_override.unwrap_or(global)
    }

    #[must_use]
    pub fn script(&self) -> Option<&str> {
        match &self.state {
            CellState::Ready { script, .. } | CellState::Error { script, .. } => Some(script),
            CellState::Loading { stream_preview, .. } if !stream_preview.is_empty() => {
                Some(stream_preview)
            }
            CellState::Loading { .. } => None,
        }
    }
}

/// Snapshot stored on the undo stack before evolving to the next generation.
struct GenSnapshot {
    generation: u32,
    prompt: String,
    grid_count: usize,
    parent_genomes: Vec<Genome>,
    parent_scripts: Vec<String>,
    parent_mesh: Option<(Arc<PolyMesh>, SceneStats)>,
    cells: Vec<CellSnapshot>,
}

struct CellSnapshot {
    label: String,
    genome: Option<Genome>,
    model_name: Option<String>,
    pinned: bool,
    state: CellState,
    rgba: Option<(u32, u32, Vec<u8>)>,
    view_override: Option<ViewMode>,
}

/// A recorded ancestor node in the visual evolutionary lineage strip.
pub struct LineageNode {
    pub id: u64,
    pub generation: u32,
    pub prompt: String,
    pub label: String,
    pub genome: Option<Genome>,
    pub script: String,
    pub thumb: Pixels,
    pub has_thumb: bool,
    pub thumb_rgba: Option<(u32, u32, Vec<u8>)>,
}

/// Cached 3D thumbnail pixels for a stashed shape (retains raw untinted RGBA for theme switching).
pub struct StashThumb {
    pub pixels: Pixels,
    pub raw: (u32, u32, Vec<u8>),
}

/// Right-hand collapsible 3-tab sidebar (matching NEN's `.sidebar-tabs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Closed,
    Taste,
    Inspector,
    Llm,
}

/// Asynchronous messages posted back to the Rune UI thread.
enum WorkerMsg {
    CellStatus {
        batch_id: u64,
        index: usize,
        message: String,
    },
    CellStream {
        batch_id: u64,
        index: usize,
        partial: String,
        tokens: usize,
    },
    CellDone {
        batch_id: u64,
        index: usize,
        outcome: Box<Result<CellResult, (String, String)>>,
    },
    ModelsDetected {
        models: Result<Vec<String>, String>,
    },
    ExportDone {
        result: Result<PathBuf, String>,
    },
}

struct CellResult {
    script: String,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    stats: SceneStats,
    mesh: Option<Arc<PolyMesh>>,
    elapsed_ms: f64,
    source: CellSource,
    model_name: Option<String>,
    note: Option<String>,
    diagnostics: String,
}

/// Work item executed by a background pool thread.
struct CellJob {
    batch_id: u64,
    index: usize,
    prompt: String,
    directive: String,
    fallback_script: String,
    parent_scripts: Vec<String>,
    mode: GenerationMode,
    backend: ExecBackend,
    cli_bin: Option<PathBuf>,
    llm_cfg: LlmConfig,
    taste: TasteModel,
    view: ViewMode,
    render_dims: (usize, usize),
    seed: u64,
}

/// Root UI state owned by Rune.
pub struct State {
    pub prompt_input: TextEdit,
    pub active_prompt: String,
    pub theme: StudioTheme,
    pub icons: IconSet,
    pub grid_count: usize,
    pub generation: u32,
    pub mode: GenerationMode,
    pub backend: ExecBackend,
    pub cli_bin: Option<PathBuf>,
    pub view_mode: ViewMode,
    pub sync_orbit: bool,
    pub compare_ghost: bool,
    pub turntable_spin: bool,
    spin_flag: Arc<AtomicBool>,
    last_spin_tick: Instant,
    pub steer_input: TextEdit,
    pub active_steer: String,
    pub window_dims: (f32, f32),
    pub last_rendered_dims: (usize, usize),
    pub temp: MutationTemp,
    pub llm_cfg: LlmConfig,
    pub llm_endpoint_edit: TextEdit,
    pub llm_model_edit: TextEdit,
    pub llm_stats: LlmStats,
    pub arena: ArenaLedger,
    pub arena_path: PathBuf,
    pub detected_models: Vec<String>,
    pub ollama_online: bool,
    pub cells: Vec<Cell>,
    pub cell_rgba_cache: Vec<Option<(u32, u32, Vec<u8>)>>,
    pub parent_genomes: Vec<Genome>,
    pub parent_scripts: Vec<String>,
    pub parent_mesh: Option<(Arc<PolyMesh>, SceneStats)>,
    pub lineage: Vec<LineageNode>,
    pub next_lineage_id: u64,
    pub active_profile: String,
    pub available_profiles: Vec<String>,
    pub profiles_dir: PathBuf,
    pub legacy_taste_path: PathBuf,
    pub new_profile_edit: TextEdit,
    pub taste: TasteModel,
    pub taste_path: PathBuf,
    pub stash: ShapeStash,
    pub stash_path: PathBuf,
    pub stash_thumbs: HashMap<u64, StashThumb>,
    pub drawer: DrawerTab,
    pub inspected_index: Option<usize>,
    pub inspector_code: TextEdit,
    pub inspector_params: Vec<ScriptParam>,
    pub inspector_error: Option<String>,
    pub status: String,
    pub batch_id: u64,
    pub pending_count: usize,
    pub completed_count: usize,
    pub next_cell_id: u64,
    pub seed_counter: u64,
    pub export_dir: PathBuf,
    undo_stack: Vec<GenSnapshot>,
    tx_msg: Sender<WorkerMsg>,
    rx_msg: Receiver<WorkerMsg>,
    waker: Option<Waker>,
    is_headless: bool,
}

impl State {
    fn new() -> Self {
        let (tx_msg, rx_msg) = mpsc::channel();
        let legacy_taste_path = TasteModel::default_path();
        let profiles_dir = TasteModel::profiles_dir();
        let active_profile = "default".to_owned();
        let (taste, taste_path) =
            TasteModel::load_profile(&profiles_dir, &legacy_taste_path, &active_profile);
        let available_profiles = TasteModel::list_profiles(&profiles_dir);
        let stash_path = ShapeStash::default_path();
        let stash = ShapeStash::load_or_default(&stash_path);
        let arena_path = ArenaLedger::default_path();
        let arena = ArenaLedger::load_or_default(&arena_path);
        let cli_bin = engine::detect_cli_binary();
        let llm_cfg = LlmConfig::default();
        let seed_counter = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1337, |d| d.as_nanos() as u64);
        let is_headless = std::env::args().any(|a| {
            matches!(
                a.as_str(),
                "--snap" | "--frames" | "--first-pixels" | "--tree" | "--trace" | "--strip"
            )
        });
        let default_prompt = "spaceship";
        let llm_endpoint_edit = TextEdit::new(&llm_cfg.endpoint);
        let llm_model_edit = TextEdit::new(&llm_cfg.model);
        Self {
            prompt_input: TextEdit::new(default_prompt),
            active_prompt: default_prompt.to_owned(),
            theme: StudioTheme::Paper,
            icons: IconSet::load(),
            grid_count: 1,
            generation: 1,
            mode: GenerationMode::Parametric,
            backend: ExecBackend::Embedded,
            cli_bin,
            view_mode: ViewMode::Iso,
            sync_orbit: false,
            compare_ghost: false,
            turntable_spin: false,
            spin_flag: Arc::new(AtomicBool::new(false)),
            last_spin_tick: Instant::now(),
            steer_input: TextEdit::new(""),
            active_steer: String::new(),
            window_dims: (1360.0, 860.0),
            last_rendered_dims: (0, 0),
            temp: MutationTemp::Balanced,
            llm_cfg,
            llm_endpoint_edit,
            llm_model_edit,
            llm_stats: LlmStats::default(),
            arena,
            arena_path,
            detected_models: Vec::new(),
            ollama_online: false,
            cells: Vec::new(),
            cell_rgba_cache: Vec::new(),
            parent_genomes: Vec::new(),
            parent_scripts: Vec::new(),
            parent_mesh: None,
            lineage: Vec::new(),
            next_lineage_id: 1,
            active_profile,
            available_profiles,
            profiles_dir,
            legacy_taste_path,
            new_profile_edit: TextEdit::new(""),
            taste,
            taste_path,
            stash,
            stash_path,
            stash_thumbs: HashMap::new(),
            drawer: DrawerTab::Closed,
            inspected_index: None,
            inspector_code: TextEdit::new(""),
            inspector_params: Vec::new(),
            inspector_error: None,
            status: "divide the window (1..24) or click any shape to evolve · 1-9 pick · ⌘k prompt · ⌘z undo".to_owned(),
            batch_id: 0,
            pending_count: 0,
            completed_count: 0,
            next_cell_id: 1,
            seed_counter,
            export_dir: PathBuf::from("exports"),
            undo_stack: Vec::new(),
            tx_msg,
            rx_msg,
            waker: None,
            is_headless,
        }
    }

    fn alloc_cell_id(&mut self) -> u64 {
        let id = self.next_cell_id;
        self.next_cell_id += 1;
        id
    }

    fn next_seed(&mut self) -> u64 {
        self.seed_counter = self
            .seed_counter
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            .rotate_left(17);
        self.seed_counter
    }

    /// Compute aspect-matched pixel dimensions `(w, h)` for each cell given the current grid and window.
    #[must_use]
    pub fn render_dims(&self) -> (usize, usize) {
        let sidebar_w = if self.drawer == DrawerTab::Closed {
            0.0
        } else {
            ui::SIDEBAR_W
        };
        let avail_w = (self.window_dims.0 - sidebar_w - 20.0).max(240.0);
        let lineage_h = if self.lineage.is_empty() {
            0.0
        } else {
            ui::LINEAGE_H
        };
        let avail_h = (self.window_dims.1 - ui::CHROME_TOTAL_H - lineage_h - 20.0).max(180.0);
        let count = self.grid_count.max(1);
        let (cols, rows) = ui::grid_dims(count, avail_w, avail_h);
        let cell_w = ((avail_w / cols as f32) - 10.0).max(120.0);
        // Subtract the 24px header + 24px footer per cell card.
        let cell_h = ((avail_h / rows as f32) - 56.0).max(100.0);
        let max_side = match count {
            1 => 760.0,
            2..=4 => 520.0,
            5..=9 => 420.0,
            10..=16 => 340.0,
            _ => 260.0,
        };
        let scale = (max_side / cell_w.max(cell_h)).min(1.5);
        let w = ((cell_w * scale).round() as usize).clamp(160, 800);
        let h = ((cell_h * scale).round() as usize).clamp(140, 800);
        (w, h)
    }

    fn drag_render_dims(&self) -> (usize, usize) {
        let (w, h) = self.render_dims();
        let max_dim = w.max(h).max(1);
        let scale = (ORBIT_DRAG_MAX_DIM as f64 / max_dim as f64).min(1.0);
        (
            ((w as f64 * scale).round() as usize).clamp(128, ORBIT_DRAG_MAX_DIM),
            ((h as f64 * scale).round() as usize).clamp(128, ORBIT_DRAG_MAX_DIM),
        )
    }

    /// Resolve the active ghost-compare reference mesh (`parent_mesh` or first pinned cell).
    #[must_use]
    pub fn compare_reference(&self) -> Option<(Arc<PolyMesh>, SceneStats)> {
        if let Some(p) = &self.parent_mesh {
            return Some(p.clone());
        }
        if self.pinned_count() >= 2 {
            for cell in &self.cells {
                if cell.pinned
                    && let CellState::Ready {
                        mesh: Some(m),
                        stats,
                        ..
                    } = &cell.state
                {
                    return Some((Arc::clone(m), **stats));
                }
            }
        }
        None
    }

    /// Whether ghost compare mode can currently overlay a reference silhouette.
    #[must_use]
    pub fn can_compare(&self) -> bool {
        self.parent_mesh.is_some() || self.pinned_count() >= 2
    }

    /// Toggle synchronized camera orbiting across all cells.
    pub fn toggle_sync_orbit(&mut self) {
        self.sync_orbit = !self.sync_orbit;
        self.status = if self.sync_orbit {
            "sync orbit on — dragging any cell rotates all viewports together.".to_owned()
        } else {
            "sync orbit off — each cell orbits independently.".to_owned()
        };
    }

    /// Toggle ghost parent/pinned comparison overlay across all cells.
    pub fn toggle_compare(&mut self) {
        if !self.compare_ghost && !self.can_compare() {
            self.status = "pick a shape (or pin 2 cells) first to enable ghost compare.".to_owned();
            return;
        }
        self.compare_ghost = !self.compare_ghost;
        let dims = self.render_dims();
        for i in 0..self.cells.len() {
            self.rerender_cell(i, dims);
        }
        self.status = if self.compare_ghost {
            "ghost compare on — overlaying parent silhouette in world space.".to_owned()
        } else {
            "ghost compare off.".to_owned()
        };
    }

    /// Handle real-time window resize via `El::on_layout` on the root shell, re-rendering
    /// ready cells cleanly when target aspect/resolution shifts meaningfully.
    pub fn handle_window_layout(&mut self, w: f32, h: f32) {
        if self.is_headless || w < 240.0 || h < 180.0 {
            return;
        }
        if (w - self.window_dims.0).abs() < 24.0 && (h - self.window_dims.1).abs() < 24.0 {
            return;
        }
        self.window_dims = (w, h);
        let next_dims = self.render_dims();
        let (pw, ph) = self.last_rendered_dims;
        let shifted = pw == 0
            || ph == 0
            || (next_dims.0 as f32 - pw as f32).abs() / pw as f32 > 0.12
            || (next_dims.1 as f32 - ph as f32).abs() / ph as f32 > 0.12;
        if shifted && !self.cells.is_empty() {
            self.last_rendered_dims = next_dims;
            for i in 0..self.cells.len() {
                self.rerender_cell(i, next_dims);
            }
        }
    }

    /// True if any text field currently holds keyboard focus.
    #[must_use]
    pub fn any_input_focused(&self) -> bool {
        self.prompt_input.focused
            || self.inspector_code.focused
            || self.llm_endpoint_edit.focused
            || self.llm_model_edit.focused
            || self.new_profile_edit.focused
            || self.steer_input.focused
    }

    /// Toggle smooth turntable showcase spin across all ready cells.
    pub fn toggle_spin(&mut self) {
        self.turntable_spin = !self.turntable_spin;
        self.spin_flag.store(self.turntable_spin, Ordering::Relaxed);
        if self.turntable_spin {
            self.last_spin_tick = Instant::now();
            if !self.is_headless
                && let Some(waker) = self.waker.clone()
            {
                let flag = Arc::clone(&self.spin_flag);
                thread::spawn(move || {
                    while flag.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(45));
                        if flag.load(Ordering::Relaxed) {
                            waker();
                        }
                    }
                });
            }
            self.status = "turntable spin on — showcasing all viewports.".to_owned();
        } else {
            let dims = self.render_dims();
            for i in 0..self.cells.len() {
                self.rerender_cell(i, dims);
            }
            self.status = "turntable spin off.".to_owned();
        }
    }

    fn tick_spin(&mut self) -> bool {
        if !self.turntable_spin || self.is_headless {
            return false;
        }
        if self.last_spin_tick.elapsed() < Duration::from_millis(40) {
            return false;
        }
        self.last_spin_tick = Instant::now();
        let dims = self.drag_render_dims();
        let mut any = false;
        for i in 0..self.cells.len() {
            if matches!(self.cells[i].state, CellState::Ready { .. }) && !self.cells[i].dragging {
                let mut ang = self.cells[i].orbit.unwrap_or_default();
                ang.yaw_deg = (ang.yaw_deg + 2.4) % 360.0;
                self.cells[i].view_override = Some(ViewMode::Iso);
                self.cells[i].orbit = Some(ang);
                self.rerender_cell(i, dims);
                any = true;
            }
        }
        any
    }

    /// Handle scroll wheel over a cell viewport to zoom smoothly in/out (respects `sync_orbit`).
    pub fn handle_cell_wheel(&mut self, index: usize, ev: WheelEvent, tx: &mut Tx) -> bool {
        if !matches!(
            self.cells.get(index).map(|c| &c.state),
            Some(CellState::Ready { .. })
        ) {
            return false;
        }
        let delta = ev.dy;
        if delta.abs() < 0.01 {
            return false;
        }
        let factor = (1.0 - f64::from(delta) * 0.008).clamp(0.75, 1.35);
        self.apply_zoom_factor(index, factor);
        tx.instant();
        true
    }

    /// Handle trackpad pinch-to-zoom over a cell viewport (respects `sync_orbit`).
    pub fn handle_cell_magnify(&mut self, index: usize, ev: MagnifyEvent, tx: &mut Tx) -> bool {
        if !matches!(
            self.cells.get(index).map(|c| &c.state),
            Some(CellState::Ready { .. })
        ) {
            return false;
        }
        let factor = (1.0 + f64::from(ev.delta)).clamp(0.7, 1.4);
        self.apply_zoom_factor(index, factor);
        tx.instant();
        true
    }

    fn apply_zoom_factor(&mut self, index: usize, factor: f64) {
        let dims = self.render_dims();
        if self.sync_orbit {
            for i in 0..self.cells.len() {
                if matches!(self.cells[i].state, CellState::Ready { .. }) {
                    let mut ang = self.cells[i].orbit.unwrap_or_default();
                    ang.zoom = (ang.zoom * factor).clamp(0.45, 3.2);
                    self.cells[i].view_override = Some(ViewMode::Iso);
                    self.cells[i].orbit = Some(ang);
                    self.rerender_cell(i, dims);
                }
            }
        } else if let Some(cell) = self.cells.get_mut(index) {
            let mut ang = cell.orbit.unwrap_or_default();
            ang.zoom = (ang.zoom * factor).clamp(0.45, 3.2);
            cell.view_override = Some(ViewMode::Iso);
            cell.orbit = Some(ang);
            self.rerender_cell(index, dims);
        }
    }

    /// Export all ready cells (or 2+ pinned cells) as `.glb` + `.sculta` plus a tiled `contact_sheet.png`.
    pub fn export_grid(&mut self) {
        let pinned_only = self.pinned_count() >= 2;
        let mut items: Vec<(String, String)> = Vec::new();
        let mut tiles: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        let bg = self.theme.viewport_bg_srgb();
        let border = self.theme.border_srgb();

        for (i, cell) in self.cells.iter().enumerate() {
            if pinned_only && !cell.pinned {
                continue;
            }
            if let Some(script) = cell.script()
                && matches!(cell.state, CellState::Ready { .. })
            {
                items.push((format!("cell_{:02}", i + 1), script.to_owned()));
                if let Some(Some((w, h, raw))) = self.cell_rgba_cache.get(i) {
                    let mut tinted = raw.clone();
                    engine::recolor_studio_bg(&mut tinted, *w, *h, bg);
                    tiles.push((*w, *h, tinted));
                }
            }
        }
        if items.is_empty() {
            self.status = "no ready cells to export.".to_owned();
            return;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let batch_dir = self
            .export_dir
            .join(format!("gen{}_batch_{ts}", self.generation));
        let (cols, _) = ui::grid_dims(items.len(), 1200.0, 720.0);
        let count = items.len();
        self.status = format!(
            "exporting {count} shapes + contact_sheet.png to {}…",
            batch_dir.display()
        );
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        thread::spawn(move || {
            let result = engine::export_batch_with_sheet(
                &items, &tiles, cols, bg, border, &batch_dir, "glb",
            );
            let _ = tx.send(WorkerMsg::ExportDone { result });
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Mutate the current lineage along a directional refinement (`wider`, `brutalist`, freeform text).
    pub fn mutate_with_steer(&mut self, steer: &str) {
        let trimmed = steer.trim().to_owned();
        if trimmed.is_empty() {
            self.active_steer.clear();
            return;
        }
        if !self.cells.is_empty() {
            self.push_undo();
        }
        // If no parent has been picked yet, seed from pinned cells or cell 0 so steering refines in place.
        if self.parent_scripts.is_empty() {
            let mut seeds_g = Vec::new();
            let mut seeds_s = Vec::new();
            for cell in &self.cells {
                if cell.pinned
                    && let CellState::Ready { script, .. } = &cell.state
                {
                    seeds_s.push(script.clone());
                    if let Some(g) = cell.genome {
                        seeds_g.push(g);
                    }
                }
            }
            if seeds_s.is_empty()
                && let Some(first) = self.cells.first()
                && let CellState::Ready { script, .. } = &first.state
            {
                seeds_s.push(script.clone());
                if let Some(g) = first.genome {
                    seeds_g.push(g);
                }
            }
            self.parent_genomes = seeds_g;
            self.parent_scripts = seeds_s;
        }
        self.taste.nudge_from_steer(&trimmed);
        if !self.is_headless {
            let _ = self.taste.save(&self.taste_path);
        }
        self.active_steer = trimmed.clone();
        self.steer_input = TextEdit::new("");
        self.generation += 1;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "steered gen {} → \"{trimmed}\" ({count} variations)",
            self.generation
        );
    }

    /// Live-sculpt one parametric gene (`0.0..=1.0`) on the inspected cell via Inspector sliders.
    pub fn set_inspected_gene(&mut self, gene_idx: usize, val: f64, fast: bool) {
        let Some(index) = self.inspected_index.filter(|&i| i < self.cells.len()) else {
            return;
        };
        let Some(mut genome) = self.cells[index].genome else {
            return;
        };
        if gene_idx >= genome.genes.len() {
            return;
        }
        genome.genes[gene_idx] = val.clamp(0.0, 1.0);
        let script = genome.to_sculta(&self.active_prompt);
        let label = genome.tag();
        self.apply_live_slider_script(index, Some(genome), Some(label), script, fast);
    }

    /// Live-sculpt one extracted numeric parameter on a hand-edited or LLM cell.
    pub fn set_inspected_script_param(&mut self, param_idx: usize, val: f64, fast: bool) {
        let Some(index) = self.inspected_index.filter(|&i| i < self.cells.len()) else {
            return;
        };
        let Some(param) = self.inspector_params.get(param_idx).cloned() else {
            return;
        };
        let Some(orig) = self.cells[index].script().map(str::to_owned) else {
            return;
        };
        let script = synth::replace_script_param(&orig, &param, val);
        self.apply_live_slider_script(index, None, None, script, fast);
    }

    fn apply_live_slider_script(
        &mut self,
        index: usize,
        genome: Option<Genome>,
        label: Option<String>,
        script: String,
        fast: bool,
    ) {
        let view = self.cells[index].effective_view(self.view_mode);
        let orbit = self.cells[index].orbit;
        let dims = if fast {
            self.drag_render_dims()
        } else {
            self.render_dims()
        };
        if let Ok(out) = engine::eval_and_render(
            &script,
            self.backend,
            self.cli_bin.as_deref(),
            view,
            orbit,
            dims,
        ) {
            let features = FeatureVec::extract(&out.stats, &out.script);
            let mut tinted = out.rgba.clone();
            engine::recolor_studio_bg(
                &mut tinted,
                out.width,
                out.height,
                self.theme.viewport_bg_srgb(),
            );
            let cell = &mut self.cells[index];
            if let Some(g) = genome {
                cell.genome = Some(g);
            }
            if let Some(lbl) = label {
                cell.label = lbl;
            }
            cell.apply_pixels(out.width, out.height, tinted);
            if let Some(slot) = self.cell_rgba_cache.get_mut(index) {
                *slot = Some((out.width, out.height, out.rgba));
            }
            let src = if genome.is_some() {
                CellSource::Parametric
            } else {
                CellSource::Edited
            };
            cell.state = CellState::Ready {
                script: out.script.clone(),
                stats: Box::new(out.stats),
                features: Box::new(features),
                mesh: out.mesh,
                elapsed_ms: out.elapsed_ms,
                source: src,
                note: None,
                diagnostics: out.diagnostics,
            };
            self.inspector_code = TextEdit::new(&out.script);
            self.inspector_params = synth::extract_script_params(&out.script, 8);
            self.inspector_error = None;
        }
    }

    fn record_lineage(
        &mut self,
        generation: u32,
        label: String,
        genome: Option<Genome>,
        script: String,
        raw_rgba: Option<(u32, u32, Vec<u8>)>,
    ) {
        let id = self.next_lineage_id;
        self.next_lineage_id += 1;
        let raw = raw_rgba.or_else(|| engine::render_script_thumbnail(&script, 96).ok());
        let thumb = Pixels::new();
        let mut has_thumb = false;
        if let Some((w, h, mut px)) = raw.clone() {
            engine::recolor_studio_bg(&mut px, w, h, self.theme.viewport_bg_srgb());
            thumb.set(w, h, px);
            has_thumb = true;
        }
        self.lineage.push(LineageNode {
            id,
            generation,
            prompt: self.active_prompt.clone(),
            label,
            genome,
            script,
            thumb,
            has_thumb,
            thumb_rgba: raw,
        });
        if self.lineage.len() > 16 {
            self.lineage.remove(0);
        }
    }

    /// Branch a new generation from any ancestor node in the visual Lineage strip.
    pub fn branch_from_lineage(&mut self, id: u64) {
        let Some(node) = self.lineage.iter().find(|n| n.id == id) else {
            return;
        };
        let prompt = node.prompt.clone();
        let label = node.label.clone();
        let genome = node.genome;
        let script = node.script.clone();
        let gen_origin = node.generation;

        if !self.cells.is_empty() {
            self.push_undo();
        }
        self.active_prompt = prompt.clone();
        self.prompt_input = TextEdit::new(&prompt);
        self.active_steer.clear();
        self.generation += 1;
        self.parent_genomes = genome.into_iter().collect();
        self.parent_scripts = vec![script];
        self.parent_mesh = None;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "branched from g{gen_origin} ({label}) → {count} variations for gen {}",
            self.generation
        );
    }

    /// Cross an ancestor lineage node with pinned cells (or cell 0).
    pub fn cross_with_lineage(&mut self, id: u64) {
        let Some(node) = self.lineage.iter().find(|n| n.id == id) else {
            return;
        };
        let label = node.label.clone();
        let mut scripts = vec![node.script.clone()];
        let mut genomes: Vec<Genome> = node.genome.into_iter().collect();
        for cell in &self.cells {
            if cell.pinned
                && let CellState::Ready { script, .. } = &cell.state
            {
                scripts.push(script.clone());
                if let Some(g) = cell.genome {
                    genomes.push(g);
                }
            }
        }
        if scripts.len() < 2
            && let Some(first) = self.cells.first()
            && let CellState::Ready { script, .. } = &first.state
        {
            scripts.push(script.clone());
            if let Some(g) = first.genome {
                genomes.push(g);
            }
        }
        if !self.cells.is_empty() {
            self.push_undo();
        }
        self.generation += 1;
        self.parent_genomes = if genomes.len() >= 2 {
            genomes
        } else {
            Vec::new()
        };
        self.parent_scripts = scripts;
        self.parent_mesh = None;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "crossing ancestor ({label}) with current grid → gen {}",
            self.generation
        );
    }

    /// Lazily render `96×96` 3D thumbnails for any stashed shapes that do not have one cached yet.
    pub fn ensure_stash_thumbs(&mut self) {
        let bg = self.theme.viewport_bg_srgb();
        let missing: Vec<(u64, String)> = self
            .stash
            .items
            .iter()
            .filter(|it| !self.stash_thumbs.contains_key(&it.id))
            .map(|it| (it.id, it.script.clone()))
            .collect();
        for (id, script) in missing {
            if let Ok((w, h, raw)) = engine::render_script_thumbnail(&script, 96) {
                let mut tinted = raw.clone();
                engine::recolor_studio_bg(&mut tinted, w, h, bg);
                let px = Pixels::new();
                px.set(w, h, tinted);
                self.stash_thumbs.insert(
                    id,
                    StashThumb {
                        pixels: px,
                        raw: (w, h, raw),
                    },
                );
            }
        }
    }

    /// Switch the active named taste profile (auto-saving the current profile first).
    pub fn switch_profile(&mut self, name: &str) {
        let slug = TasteModel::sanitize_profile_name(name);
        if slug == self.active_profile {
            return;
        }
        if !self.is_headless && self.taste.total_signals() > 0 {
            let _ = self.taste.save(&self.taste_path);
        }
        let (loaded, path) =
            TasteModel::load_profile(&self.profiles_dir, &self.legacy_taste_path, &slug);
        self.taste = loaded;
        self.taste_path = path;
        self.active_profile = slug.clone();
        if !self.available_profiles.iter().any(|p| p == &slug) {
            self.available_profiles.push(slug.clone());
            self.available_profiles[1..].sort();
        }
        self.status = format!(
            "switched taste profile → {slug} ({} picks, {} rejects)",
            self.taste.total_picks, self.taste.total_rejects
        );
    }

    /// Create and switch to a new named taste profile from `new_profile_edit`.
    pub fn create_profile(&mut self) {
        let raw = self.new_profile_edit.text.trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let slug = TasteModel::sanitize_profile_name(&raw);
        self.new_profile_edit = TextEdit::new("");
        self.switch_profile(&slug);
        if !self.is_headless {
            let _ = self.taste.save(&self.taste_path);
            self.available_profiles = TasteModel::list_profiles(&self.profiles_dir);
        }
        self.status = format!("created taste profile \"{slug}\".");
    }

    /// Bookmark cell `index` into the persistent shape stash.
    pub fn stash_cell(&mut self, index: usize) {
        let Some(cell) = self.cells.get(index) else {
            return;
        };
        let (script, stats, features, label) = match &cell.state {
            CellState::Ready {
                script,
                stats,
                features,
                ..
            } => (script.clone(), **stats, **features, cell.label.clone()),
            _ => return,
        };
        let id = self
            .stash
            .add(&self.active_prompt, &label, script, stats, features);
        if let Some(Some((w, h, raw))) = self.cell_rgba_cache.get(index) {
            let mut tinted = raw.clone();
            engine::recolor_studio_bg(&mut tinted, *w, *h, self.theme.viewport_bg_srgb());
            let px = Pixels::new();
            px.set(*w, *h, tinted);
            self.stash_thumbs.insert(
                id,
                StashThumb {
                    pixels: px,
                    raw: (*w, *h, raw.clone()),
                },
            );
        }
        if !self.is_headless
            && let Err(err) = self.stash.save(&self.stash_path)
        {
            self.status = format!("stashed #{id} (save warning: {err})");
            return;
        }
        self.status = format!(
            "stashed cell {:02} ({label}) — {} saved in stash",
            index + 1,
            self.stash.items.len()
        );
    }

    /// Load a stashed shape into the inspected cell (or cell 0) and open the Inspector.
    pub fn load_stashed(&mut self, id: u64) {
        let Some(item) = self.stash.get(id).cloned() else {
            return;
        };
        if self.cells.is_empty() {
            self.spawn_batch(self.grid_count);
        }
        let target = self
            .inspected_index
            .filter(|&i| i < self.cells.len())
            .unwrap_or(0);
        let view = self.cells[target].effective_view(self.view_mode);
        let dims = self.render_dims();
        match engine::eval_and_render(
            &item.script,
            self.backend,
            self.cli_bin.as_deref(),
            view,
            None,
            dims,
        ) {
            Ok(out) => {
                let features = FeatureVec::extract(&out.stats, &out.script);
                let mut tinted = out.rgba.clone();
                engine::recolor_studio_bg(
                    &mut tinted,
                    out.width,
                    out.height,
                    self.theme.viewport_bg_srgb(),
                );
                let cell = &mut self.cells[target];
                cell.label = item.label.clone();
                cell.genome = None;
                cell.orbit = None;
                cell.apply_pixels(out.width, out.height, tinted);
                if let Some(slot) = self.cell_rgba_cache.get_mut(target) {
                    *slot = Some((out.width, out.height, out.rgba));
                }
                cell.state = CellState::Ready {
                    script: out.script,
                    stats: Box::new(out.stats),
                    features: Box::new(features),
                    mesh: out.mesh,
                    elapsed_ms: out.elapsed_ms,
                    source: CellSource::Edited,
                    note: None,
                    diagnostics: out.diagnostics,
                };
                self.inspected_index = Some(target);
                self.drawer = DrawerTab::Inspector;
                self.sync_inspector_editor();
                self.status = format!(
                    "loaded stashed \"{}\" into cell {:02}.",
                    item.name,
                    target + 1
                );
            }
            Err(err) => {
                self.status = format!("load stash failed: {err}");
            }
        }
    }

    /// Evolve a fresh generation directly from a stashed shape.
    pub fn evolve_stashed(&mut self, id: u64) {
        let Some(item) = self.stash.get(id).cloned() else {
            return;
        };
        if !self.cells.is_empty() {
            self.push_undo();
        }
        self.active_prompt = item.prompt.clone();
        self.prompt_input = TextEdit::new(&item.prompt);
        self.generation += 1;
        self.parent_genomes.clear();
        self.parent_scripts = vec![item.script.clone()];
        self.parent_mesh = None;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "evolving {} variations from stashed \"{}\" (gen {})",
            count, item.name, self.generation
        );
    }

    /// Breed a crossover generation between a stashed shape and pinned cells (or cell 0).
    pub fn cross_stashed(&mut self, id: u64) {
        let Some(item) = self.stash.get(id).cloned() else {
            return;
        };
        let mut parents = vec![item.script.clone()];
        for cell in &self.cells {
            if cell.pinned
                && let CellState::Ready { script, .. } = &cell.state
            {
                parents.push(script.clone());
            }
        }
        if parents.len() < 2
            && let Some(first) = self.cells.first().and_then(Cell::script)
        {
            parents.push(first.to_owned());
        }
        if parents.len() < 2 {
            self.evolve_stashed(id);
            return;
        }
        if !self.cells.is_empty() {
            self.push_undo();
        }
        self.generation += 1;
        self.parent_genomes.clear();
        self.parent_scripts = parents;
        self.parent_mesh = None;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "crossing stashed \"{}\" with current grid → {} variations (gen {})",
            item.name, count, self.generation
        );
    }

    /// Remove a shape from the persistent stash.
    pub fn remove_stashed(&mut self, id: u64) {
        if self.stash.remove(id) {
            if !self.is_headless {
                let _ = self.stash.save(&self.stash_path);
            }
            self.status = "removed shape from stash.".to_owned();
        }
    }

    /// Toggle multi-model Arena mode (round-robins cells across 2+ local models).
    pub fn toggle_arena(&mut self) {
        self.llm_cfg.arena_enabled = !self.llm_cfg.arena_enabled;
        if self.llm_cfg.arena_enabled && self.llm_cfg.arena_models.len() < 2 {
            self.llm_cfg.arena_models = self.detected_models.iter().take(4).cloned().collect();
        }
        let pool_len = self.llm_cfg.active_arena_pool(&self.detected_models).len();
        self.status = if self.llm_cfg.arena_enabled {
            if pool_len >= 2 {
                format!(
                    "arena on — comparing {pool_len} local models head-to-head across the grid."
                )
            } else {
                "arena on — pull or select at least 2 local models to compare head-to-head."
                    .to_owned()
            }
        } else {
            "arena off — using single active local model.".to_owned()
        };
    }

    /// Toggle whether `model` participates in the multi-model Arena pool.
    pub fn toggle_arena_model(&mut self, model: String) {
        if let Some(pos) = self.llm_cfg.arena_models.iter().position(|m| m == &model) {
            self.llm_cfg.arena_models.remove(pos);
        } else {
            self.llm_cfg.arena_models.push(model);
        }
        let n = self.llm_cfg.arena_models.len();
        self.status = format!("arena pool: {n} model(s) selected.");
    }

    /// Clear all persistent Arena leaderboard stats.
    pub fn reset_arena(&mut self) {
        self.arena.reset();
        if !self.is_headless {
            let _ = self.arena.save(&self.arena_path);
        }
        self.status = "arena leaderboard reset.".to_owned();
    }

    /// Count of currently pinned cells in the grid.
    #[must_use]
    pub fn pinned_count(&self) -> usize {
        self.cells.iter().filter(|c| c.pinned).count()
    }

    /// Whether the Inspector code editor differs from the cell's last evaluated script.
    #[must_use]
    pub fn inspector_is_dirty(&self) -> bool {
        let Some(idx) = self.inspected_index else {
            return false;
        };
        let Some(orig) = self.cells.get(idx).and_then(Cell::script) else {
            return false;
        };
        self.inspector_code.text != orig
    }

    pub fn probe_models(&self) {
        if self.is_headless {
            return;
        }
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        let endpoint = self.llm_cfg.endpoint.clone();
        let api_kind = self.llm_cfg.api_kind;
        thread::spawn(move || {
            let models = llm::detect_models(&endpoint, api_kind);
            let _ = tx.send(WorkerMsg::ModelsDetected { models });
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Apply endpoint edits from the LLM sidebar and re-probe models.
    pub fn apply_llm_endpoint(&mut self) {
        let ep = self.llm_endpoint_edit.text.trim().to_owned();
        if ep.is_empty() {
            return;
        }
        self.llm_cfg.api_kind = ApiKind::infer_from_endpoint(&ep);
        self.llm_cfg.endpoint = ep.clone();
        self.status = format!("probing {ep} ({})…", self.llm_cfg.api_kind.label());
        self.probe_models();
    }

    /// Apply a quick local-server preset (`ollama`, `llama.cpp`, `omlx`).
    pub fn apply_llm_preset(&mut self, endpoint: &str, api_kind: ApiKind, use_gbnf: bool) {
        self.llm_cfg.endpoint = endpoint.to_owned();
        self.llm_endpoint_edit = TextEdit::new(endpoint);
        self.llm_cfg.api_kind = api_kind;
        self.llm_cfg.use_gbnf = use_gbnf;
        self.status = format!("probing {endpoint} ({})…", api_kind.label());
        self.probe_models();
    }

    /// Apply model name typed or clicked in the LLM sidebar.
    pub fn apply_llm_model(&mut self, model: String) {
        let trimmed = model.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.llm_cfg.model = trimmed.clone();
        self.llm_model_edit = TextEdit::new(&trimmed);
        self.status = format!("active local model: {trimmed}");
    }

    /// Toggle `ApiKind::Ollama` ↔ `ApiKind::OpenAiCompat`.
    pub fn toggle_api_kind(&mut self) {
        self.llm_cfg.api_kind = match self.llm_cfg.api_kind {
            ApiKind::Ollama => ApiKind::OpenAiCompat,
            ApiKind::OpenAiCompat => ApiKind::Ollama,
        };
        self.probe_models();
    }

    /// Start a fresh generation from the current prompt text (resets parent lineage).
    pub fn generate_fresh(&mut self) {
        let prompt = self.prompt_input.text.trim().to_owned();
        if prompt.is_empty() {
            self.status = "enter a shape prompt first (e.g. spaceship, mech, drone).".to_owned();
            return;
        }
        if !self.cells.is_empty() {
            self.push_undo();
        }
        self.active_prompt = prompt;
        self.active_steer.clear();
        self.generation = 1;
        self.parent_genomes.clear();
        self.parent_scripts.clear();
        self.parent_mesh = None;
        self.compare_ghost = false;
        let count = self.grid_count;
        self.spawn_batch(count);
    }

    /// Change how many sub-windows divide the grid (`1..=24`).
    pub fn set_grid_count(&mut self, next: usize) {
        let next = next.clamp(MIN_GRID, MAX_GRID);
        if next == self.grid_count && !self.cells.is_empty() {
            return;
        }
        self.grid_count = next;
        if self.cells.is_empty() {
            self.spawn_batch(next);
            return;
        }
        if next < self.cells.len() {
            self.cells.truncate(next);
            self.cell_rgba_cache.truncate(next);
            if self.inspected_index.is_some_and(|i| i >= next) {
                self.inspected_index = Some(next.saturating_sub(1));
                self.sync_inspector_editor();
            }
            let dims = self.render_dims();
            self.last_rendered_dims = dims;
            for i in 0..self.cells.len() {
                self.rerender_cell(i, dims);
            }
            self.status = format!("grid set to {next} sub-windows.");
            return;
        }

        let dims = self.render_dims();
        self.last_rendered_dims = dims;
        for i in 0..self.cells.len() {
            self.rerender_cell(i, dims);
        }
        let extra = next - self.cells.len();
        let candidates = self.build_candidates(extra);
        self.enqueue_candidates(candidates, false);
    }

    /// Toggle the pinned flag on cell `index` (pin 2+ cells to enable crossover breeding).
    pub fn toggle_pin(&mut self, index: usize) {
        let Some(cell) = self.cells.get_mut(index) else {
            return;
        };
        if !matches!(cell.state, CellState::Ready { .. }) {
            return;
        }
        cell.pinned = !cell.pinned;
        let n = self.pinned_count();
        self.status = if n >= 2 {
            format!("{n} cells pinned — click `breed ({n})` to crossover or pin more")
        } else if n == 1 {
            format!(
                "pinned cell {:02} — pin another cell to breed crossover",
                index + 1
            )
        } else {
            "cleared pins.".to_owned()
        };
    }

    /// Clear all pinned flags without advancing the generation.
    pub fn clear_pins(&mut self) {
        for cell in &mut self.cells {
            cell.pinned = false;
        }
    }

    /// Breed a new generation by crossing over all pinned cells (2+) and recording a multi-pick taste update.
    pub fn breed_pinned(&mut self) {
        let mut winner_feats = Vec::new();
        let mut winner_genomes = Vec::new();
        let mut winner_scripts = Vec::new();
        let mut first_parent_mesh: Option<(Arc<PolyMesh>, SceneStats)> = None;
        let mut labels = Vec::new();
        let mut loser_feats = Vec::new();

        let mut winner_models: Vec<String> = Vec::new();
        let mut loser_models: Vec<String> = Vec::new();
        for cell in &self.cells {
            if let CellState::Ready {
                script,
                features,
                mesh,
                stats,
                ..
            } = &cell.state
            {
                if cell.pinned {
                    winner_feats.push(**features);
                    winner_scripts.push(script.clone());
                    labels.push(cell.label.clone());
                    if let Some(m) = &cell.model_name {
                        winner_models.push(m.clone());
                    }
                    if first_parent_mesh.is_none()
                        && let Some(m) = mesh
                    {
                        first_parent_mesh = Some((Arc::clone(m), **stats));
                    }
                    if let Some(g) = cell.genome {
                        winner_genomes.push(g);
                    }
                } else {
                    loser_feats.push(**features);
                    if let Some(m) = &cell.model_name {
                        loser_models.push(m.clone());
                    }
                }
            }
        }
        if winner_scripts.len() < 2 {
            self.status = "pin at least 2 cells to breed crossover.".to_owned();
            return;
        }

        let w_refs: Vec<&FeatureVec> = winner_feats.iter().collect();
        let l_refs: Vec<&FeatureVec> = loser_feats.iter().collect();
        let summary = labels.join(" × ");
        self.taste.record_multi_pick(
            &w_refs,
            &l_refs,
            self.generation,
            &self.active_prompt,
            &summary,
        );
        if !winner_models.is_empty() && !loser_models.is_empty() {
            let wm: Vec<&str> = winner_models.iter().map(String::as_str).collect();
            let lm: Vec<&str> = loser_models.iter().map(String::as_str).collect();
            self.arena.record_matchup(&wm, &lm);
            if !self.is_headless {
                let _ = self.arena.save(&self.arena_path);
            }
        }
        if !self.is_headless
            && let Err(err) = self.taste.save(&self.taste_path)
        {
            self.status = format!("breed warning (taste save): {err}");
        }

        let first_pinned_raw = self
            .cells
            .iter()
            .enumerate()
            .find(|(_, c)| c.pinned)
            .and_then(|(i, _)| self.cell_rgba_cache.get(i).cloned().flatten());
        self.record_lineage(
            self.generation,
            summary.clone(),
            winner_genomes.first().copied(),
            winner_scripts[0].clone(),
            first_pinned_raw,
        );
        self.push_undo();
        self.generation += 1;
        self.parent_genomes = winner_genomes;
        self.parent_scripts = winner_scripts;
        self.parent_mesh = first_parent_mesh;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "breeding {} pinned parents → {} crossover variations for gen {}",
            w_refs.len(),
            count,
            self.generation
        );
    }

    /// Explicitly reject cell `index`: negatively train the taste model and immediately replace that slot.
    pub fn reject_cell(&mut self, index: usize) {
        let Some(cell) = self.cells.get(index) else {
            return;
        };
        let (rejected_feat, rejected_label) = match &cell.state {
            CellState::Ready { features, .. } => (**features, cell.label.clone()),
            _ => return,
        };
        let kept: Vec<FeatureVec> = self
            .cells
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .filter_map(|(_, c)| match &c.state {
                CellState::Ready { features, .. } => Some(**features),
                _ => None,
            })
            .collect();
        let kept_refs: Vec<&FeatureVec> = kept.iter().collect();
        self.taste.record_reject(
            &rejected_feat,
            &kept_refs,
            self.generation,
            &self.active_prompt,
            &rejected_label,
        );
        if !self.is_headless {
            let _ = self.taste.save(&self.taste_path);
        }

        let mut replacement = self.build_candidates(1);
        let Some(cand) = replacement.pop() else {
            return;
        };
        self.replace_single_cell(index, cand);
        self.status = format!(
            "rejected {:02} ({rejected_label}) — taste updated ({} rejects) · replacing slot",
            index + 1,
            self.taste.total_rejects
        );
    }

    fn replace_single_cell(&mut self, index: usize, cand: Candidate) {
        if index >= self.cells.len() {
            return;
        }
        let id = self.alloc_cell_id();
        let batch_id = self.batch_id;
        let has_parent = !self.parent_scripts.is_empty();
        let directive = match self.mode {
            GenerationMode::Parametric => cand.label.clone(),
            GenerationMode::LocalLlm => llm::directive_for(
                index + self.taste.total_rejects as usize,
                self.generation,
                has_parent,
            )
            .to_owned(),
        };
        let loading_msg = match self.mode {
            GenerationMode::Parametric => "rendering…".to_owned(),
            GenerationMode::LocalLlm => "streaming…".to_owned(),
        };
        let genome_opt = if self.parent_genomes.is_empty() && !self.parent_scripts.is_empty() {
            None
        } else {
            Some(cand.genome)
        };
        let mut llm_cfg = self.llm_cfg.clone();
        llm_cfg.temperature = self.temp.llm_temp();
        let model_name = if self.mode == GenerationMode::LocalLlm {
            if let Some(arena_m) = self
                .llm_cfg
                .arena_model_for_slot(index, &self.detected_models)
            {
                llm_cfg.model = arena_m.clone();
                Some(arena_m)
            } else {
                Some(llm_cfg.model.clone())
            }
        } else {
            None
        };
        self.cells[index] =
            Cell::loading(id, directive.clone(), genome_opt, model_name, &loading_msg);
        if let Some(slot) = self.cell_rgba_cache.get_mut(index) {
            *slot = None;
        }

        let job = CellJob {
            batch_id,
            index,
            prompt: self.active_prompt.clone(),
            directive,
            fallback_script: cand.script,
            parent_scripts: self.parent_scripts.clone(),
            mode: self.mode,
            backend: self.backend,
            cli_bin: self.cli_bin.clone(),
            llm_cfg,
            taste: self.taste.clone(),
            view: self.view_mode,
            render_dims: self.render_dims(),
            seed: self.next_seed(),
        };

        self.pending_count += 1;
        if self.is_headless {
            let outcome = run_job_sync(&job, None);
            self.apply_cell_done(job.batch_id, job.index, outcome);
            return;
        }

        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        thread::spawn(move || {
            let reporter = StatusReporter {
                tx: tx.clone(),
                waker: waker.clone(),
                batch_id: job.batch_id,
                index: job.index,
            };
            let outcome = run_job_sync(&job, Some(&reporter));
            let _ = tx.send(WorkerMsg::CellDone {
                batch_id: job.batch_id,
                index: job.index,
                outcome: Box::new(outcome),
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    /// Pick cell `index` as preferred, update learned taste, and evolve a new generation.
    pub fn pick_winner(&mut self, index: usize) {
        let Some(winner_cell) = self.cells.get(index) else {
            return;
        };
        let (
            winner_script,
            winner_features,
            winner_label,
            winner_genome,
            winner_mesh,
            winner_model,
        ) = match &winner_cell.state {
            CellState::Ready {
                script,
                features,
                mesh,
                stats,
                ..
            } => (
                script.clone(),
                **features,
                winner_cell.label.clone(),
                winner_cell.genome,
                mesh.as_ref().map(|m| (Arc::clone(m), **stats)),
                winner_cell.model_name.clone(),
            ),
            CellState::Loading { .. } | CellState::Error { .. } => return,
        };

        let losers: Vec<FeatureVec> = self
            .cells
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .filter_map(|(_, c)| match &c.state {
                CellState::Ready { features, .. } => Some(**features),
                _ => None,
            })
            .collect();
        let loser_models: Vec<String> = self
            .cells
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .filter_map(|(_, c)| {
                matches!(c.state, CellState::Ready { .. })
                    .then(|| c.model_name.clone())
                    .flatten()
            })
            .collect();
        let loser_refs: Vec<&FeatureVec> = losers.iter().collect();

        if !loser_refs.is_empty() {
            self.taste.record_pick(
                &winner_features,
                &loser_refs,
                self.generation,
                &self.active_prompt,
                &winner_label,
            );
            if !self.is_headless
                && let Err(err) = self.taste.save(&self.taste_path)
            {
                self.status = format!("picked {:02} (taste save warning: {err})", index + 1);
            }
        }
        if let Some(wm) = &winner_model
            && !loser_models.is_empty()
        {
            let lm: Vec<&str> = loser_models.iter().map(String::as_str).collect();
            self.arena.record_matchup(&[wm.as_str()], &lm);
            if !self.is_headless {
                let _ = self.arena.save(&self.arena_path);
            }
        }

        let winner_raw = self.cell_rgba_cache.get(index).cloned().flatten();
        self.record_lineage(
            self.generation,
            winner_label.clone(),
            winner_genome,
            winner_script.clone(),
            winner_raw,
        );
        self.push_undo();
        self.generation += 1;
        self.parent_genomes = winner_genome.into_iter().collect();
        self.parent_scripts = vec![winner_script];
        self.parent_mesh = winner_mesh;
        let count = self.grid_count;
        self.spawn_batch(count);
        self.status = format!(
            "picked {:02} ({winner_label}) — evolving {count} variations for gen {} · {} picks",
            index + 1,
            self.generation,
            self.taste.total_picks
        );
    }

    fn build_candidates(&mut self, count: usize) -> Vec<Candidate> {
        let seed = self.next_seed();
        // When evolving from manually edited / LLM-only script(s) without genomes, mutate the raw scripts directly!
        if self.parent_genomes.is_empty() && !self.parent_scripts.is_empty() {
            let dummy = Genome::random(
                synth::Archetype::from_prompt(&self.active_prompt),
                &mut synth::Rng::new(seed),
            );
            return (0..count)
                .map(|i| {
                    let base = &self.parent_scripts[i % self.parent_scripts.len()];
                    let temp = if i == 0 {
                        MutationTemp::Tight
                    } else {
                        self.temp
                    };
                    let script = synth::mutate_raw_script_steered(
                        base,
                        temp,
                        seed.wrapping_add((i as u64).wrapping_mul(7919)),
                        &self.active_steer,
                    );
                    let label = if !self.active_steer.is_empty() {
                        format!("{} · custom", self.active_steer)
                    } else if i == 0 {
                        "refine · custom".to_owned()
                    } else {
                        format!("var {:02} · custom", i + 1)
                    };
                    Candidate {
                        label,
                        genome: dummy,
                        script,
                    }
                })
                .collect();
        }
        synth::spawn_generation_steered(
            &self.active_prompt,
            count,
            &self.parent_genomes,
            &self.taste,
            self.temp,
            seed,
            &self.active_steer,
        )
    }

    fn spawn_batch(&mut self, count: usize) {
        self.batch_id = self.batch_id.wrapping_add(1);
        self.cells.clear();
        self.cell_rgba_cache.clear();
        self.inspected_index = None;
        self.inspector_error = None;
        self.pending_count = 0;
        self.completed_count = 0;

        let candidates = self.build_candidates(count);
        self.enqueue_candidates(candidates, true);
    }

    fn enqueue_candidates(&mut self, candidates: Vec<Candidate>, is_new_batch: bool) {
        let start_index = self.cells.len();
        let batch_id = self.batch_id;
        let render_dims = self.render_dims();
        self.last_rendered_dims = render_dims;
        let mut base_llm_cfg = self.llm_cfg.clone();
        base_llm_cfg.temperature = self.temp.llm_temp();
        let has_parent = !self.parent_scripts.is_empty();
        let from_custom_script = self.parent_genomes.is_empty() && has_parent;
        let arena_pool_len = self.llm_cfg.active_arena_pool(&self.detected_models).len();

        let mut jobs = VecDeque::with_capacity(candidates.len());
        for (offset, cand) in candidates.into_iter().enumerate() {
            let index = start_index + offset;
            let id = self.alloc_cell_id();
            let directive = match self.mode {
                GenerationMode::Parametric => cand.label.clone(),
                GenerationMode::LocalLlm => {
                    let base = llm::directive_for(index, self.generation, has_parent);
                    if self.active_steer.is_empty() {
                        base.to_owned()
                    } else {
                        format!("{} · {base}", self.active_steer)
                    }
                }
            };
            let mut job_llm_cfg = base_llm_cfg.clone();
            let model_name = if self.mode == GenerationMode::LocalLlm {
                if let Some(arena_m) = self
                    .llm_cfg
                    .arena_model_for_slot(index, &self.detected_models)
                {
                    job_llm_cfg.model = arena_m.clone();
                    Some(arena_m)
                } else {
                    Some(job_llm_cfg.model.clone())
                }
            } else {
                None
            };
            let loading_msg = match self.mode {
                GenerationMode::Parametric => "rendering…".to_owned(),
                GenerationMode::LocalLlm => match &model_name {
                    Some(m) => format!("streaming {m}…"),
                    None => "streaming llm…".to_owned(),
                },
            };
            let genome_opt = if from_custom_script {
                None
            } else {
                Some(cand.genome)
            };
            self.cells.push(Cell::loading(
                id,
                directive.clone(),
                genome_opt,
                model_name,
                &loading_msg,
            ));
            self.cell_rgba_cache.push(None);
            let job_seed = self.next_seed();
            jobs.push_back(CellJob {
                batch_id,
                index,
                prompt: self.active_prompt.clone(),
                directive,
                fallback_script: cand.script,
                parent_scripts: self.parent_scripts.clone(),
                mode: self.mode,
                backend: self.backend,
                cli_bin: self.cli_bin.clone(),
                llm_cfg: job_llm_cfg,
                taste: self.taste.clone(),
                view: self.view_mode,
                render_dims,
                seed: job_seed,
            });
        }

        let job_count = jobs.len();
        self.pending_count += job_count;
        if is_new_batch {
            self.status = match self.mode {
                GenerationMode::Parametric => {
                    format!(
                        "generating {job_count} variations for \"{}\"…",
                        self.active_prompt
                    )
                }
                GenerationMode::LocalLlm => {
                    if self.llm_cfg.arena_enabled && arena_pool_len >= 2 {
                        format!(
                            "arena: streaming {job_count} variations across {arena_pool_len} models…"
                        )
                    } else {
                        format!(
                            "streaming {job_count} variations via {}…",
                            self.llm_cfg.model
                        )
                    }
                }
            };
        }

        if self.is_headless {
            while let Some(job) = jobs.pop_front() {
                let outcome = run_job_sync(&job, None);
                self.apply_cell_done(job.batch_id, job.index, outcome);
            }
            return;
        }

        let max_workers = match self.mode {
            GenerationMode::Parametric => thread::available_parallelism()
                .map_or(4, std::num::NonZeroUsize::get)
                .clamp(2, 6),
            GenerationMode::LocalLlm => self.llm_cfg.concurrency.clamp(1, 4),
        };
        let worker_count = max_workers.min(job_count);
        let queue = Arc::new(Mutex::new(jobs));
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let tx = self.tx_msg.clone();
            let waker = self.waker.clone();
            thread::spawn(move || {
                loop {
                    let next_job = {
                        let mut guard = queue.lock().expect("job queue lock poisoned");
                        guard.pop_front()
                    };
                    let Some(job) = next_job else {
                        break;
                    };
                    let reporter = StatusReporter {
                        tx: tx.clone(),
                        waker: waker.clone(),
                        batch_id: job.batch_id,
                        index: job.index,
                    };
                    let outcome = run_job_sync(&job, Some(&reporter));
                    let _ = tx.send(WorkerMsg::CellDone {
                        batch_id: job.batch_id,
                        index: job.index,
                        outcome: Box::new(outcome),
                    });
                    if let Some(w) = &waker {
                        w();
                    }
                }
            });
        }
    }

    fn apply_cell_done(
        &mut self,
        batch_id: u64,
        index: usize,
        outcome: Result<CellResult, (String, String)>,
    ) {
        if batch_id != self.batch_id {
            return;
        }
        let compare_ref = self
            .compare_ghost
            .then(|| self.compare_reference())
            .flatten();
        let Some(cell) = self.cells.get_mut(index) else {
            return;
        };
        self.completed_count += 1;
        match outcome {
            Ok(mut res) => {
                match res.source {
                    CellSource::LocalLlm => {
                        self.llm_stats.ok_first_pass += 1;
                        self.llm_stats.total_ms += res.elapsed_ms;
                        if let Some(m) = &res.model_name {
                            self.arena
                                .record_run(m, ArenaRunOutcome::FirstPass, res.elapsed_ms);
                            if !self.is_headless {
                                let _ = self.arena.save(&self.arena_path);
                            }
                        }
                    }
                    CellSource::LlmRepaired => {
                        self.llm_stats.repaired += 1;
                        self.llm_stats.total_ms += res.elapsed_ms;
                        if let Some(m) = &res.model_name {
                            self.arena
                                .record_run(m, ArenaRunOutcome::Repaired, res.elapsed_ms);
                            if !self.is_headless {
                                let _ = self.arena.save(&self.arena_path);
                            }
                        }
                    }
                    CellSource::LlmFallback => {
                        self.llm_stats.fallbacks += 1;
                        self.llm_stats.total_ms += res.elapsed_ms;
                        self.llm_stats.last_error = res.note.clone();
                        if let Some(m) = &res.model_name {
                            self.arena
                                .record_run(m, ArenaRunOutcome::Fallback, res.elapsed_ms);
                            if !self.is_headless {
                                let _ = self.arena.save(&self.arena_path);
                            }
                        }
                    }
                    CellSource::Parametric | CellSource::Edited => {}
                }
                if res.model_name.is_some() {
                    cell.model_name = res.model_name;
                }
                // LLM-authored scripts have their own topology, so evolve from script text rather than dummy genome.
                if matches!(res.source, CellSource::LocalLlm | CellSource::LlmRepaired) {
                    cell.genome = None;
                }
                let features = FeatureVec::extract(&res.stats, &res.script);
                let mut tinted =
                    if let (Some(mesh), Some((p_mesh, p_stats))) = (&res.mesh, compare_ref) {
                        engine::render_compare_rgba(
                            mesh,
                            &p_mesh,
                            &res.stats,
                            &p_stats,
                            cell.orbit,
                            (res.width as usize, res.height as usize),
                            self.theme.viewport_bg_srgb(),
                            self.theme.ghost_srgb(),
                        )
                        .map(|(_, _, px)| px)
                        .unwrap_or_else(|_| {
                            let mut t = res.rgba.clone();
                            engine::recolor_studio_bg(
                                &mut t,
                                res.width,
                                res.height,
                                self.theme.viewport_bg_srgb(),
                            );
                            t
                        })
                    } else {
                        let mut t = res.rgba.clone();
                        engine::recolor_studio_bg(
                            &mut t,
                            res.width,
                            res.height,
                            self.theme.viewport_bg_srgb(),
                        );
                        t
                    };
                cell.apply_pixels(res.width, res.height, std::mem::take(&mut tinted));
                if let Some(slot) = self.cell_rgba_cache.get_mut(index) {
                    *slot = Some((res.width, res.height, std::mem::take(&mut res.rgba)));
                }
                cell.state = CellState::Ready {
                    script: res.script,
                    stats: Box::new(res.stats),
                    features: Box::new(features),
                    mesh: res.mesh,
                    elapsed_ms: res.elapsed_ms,
                    source: res.source,
                    note: res.note,
                    diagnostics: res.diagnostics,
                };
                if self.inspected_index == Some(index) && !self.inspector_code.focused {
                    self.sync_inspector_editor();
                }
            }
            Err((script, message)) => {
                self.llm_stats.last_error = Some(message.clone());
                cell.state = CellState::Error { script, message };
            }
        }

        if self.completed_count >= self.pending_count {
            self.status = format!(
                "gen {} ready ({} shapes) — click to evolve · drag to orbit · 1-9 pick · ⌘z undo",
                self.generation,
                self.cells.len()
            );
        } else {
            self.status = format!(
                "generating {}/{} for gen {}…",
                self.completed_count, self.pending_count, self.generation
            );
        }
    }

    /// Handle pointer press/drag/release on a cell viewport: drag orbits (optionally synced), tap evolves.
    pub fn handle_cell_drag(&mut self, index: usize, drag: &Drag, tx: &mut Tx) {
        if !matches!(
            self.cells.get(index).map(|c| &c.state),
            Some(CellState::Ready { .. })
        ) {
            return;
        }
        let dist = drag.dx.hypot(drag.dy);
        match drag.phase {
            Phase::Down => {
                if let Some(cell) = self.cells.get_mut(index) {
                    cell.drag_origin = cell.orbit.unwrap_or_default();
                    cell.dragging = false;
                }
            }
            Phase::Move => {
                if dist > DRAG_THRESHOLD_PX {
                    let origin = self.cells[index].drag_origin;
                    let angles = if tx.mods().shift {
                        let w_px = f64::from(drag.w.max(120.0));
                        let h_px = f64::from(drag.h.max(120.0));
                        let inv_z = 1.0 / origin.zoom.clamp(0.45, 3.2);
                        OrbitAngles {
                            pan_x: (origin.pan_x - f64::from(drag.dx) / w_px * 1.8 * inv_z)
                                .clamp(-1.4, 1.4),
                            pan_y: (origin.pan_y + f64::from(drag.dy) / h_px * 1.8 * inv_z)
                                .clamp(-1.4, 1.4),
                            ..origin
                        }
                    } else {
                        OrbitAngles {
                            yaw_deg: origin.yaw_deg - f64::from(drag.dx) * 0.72,
                            pitch_deg: (origin.pitch_deg + f64::from(drag.dy) * 0.55)
                                .clamp(-80.0, 80.0),
                            ..origin
                        }
                    };
                    self.cells[index].dragging = true;
                    let dims = self.drag_render_dims();
                    if self.sync_orbit {
                        for i in 0..self.cells.len() {
                            if matches!(self.cells[i].state, CellState::Ready { .. }) {
                                self.cells[i].view_override = Some(ViewMode::Iso);
                                self.cells[i].orbit = Some(angles);
                                self.rerender_cell(i, dims);
                            }
                        }
                    } else {
                        self.cells[index].view_override = Some(ViewMode::Iso);
                        self.cells[index].orbit = Some(angles);
                        self.rerender_cell(index, dims);
                    }
                    tx.instant();
                }
            }
            Phase::Up => {
                let was_drag = self.cells[index].dragging || dist > DRAG_THRESHOLD_PX;
                self.cells[index].dragging = false;
                if was_drag {
                    let dims = self.render_dims();
                    if self.sync_orbit {
                        for i in 0..self.cells.len() {
                            self.rerender_cell(i, dims);
                        }
                    } else {
                        self.rerender_cell(index, dims);
                    }
                } else if !drag.escaped {
                    self.pick_winner(index);
                }
            }
        }
    }

    /// Reset all cells back to the default hero front-3/4 orbit angle.
    pub fn reset_all_orbits(&mut self) {
        let mut any = false;
        for cell in &mut self.cells {
            if cell.orbit.is_some() || cell.view_override.is_some() {
                cell.orbit = None;
                cell.view_override = None;
                any = true;
            }
        }
        if any {
            let dims = self.render_dims();
            for i in 0..self.cells.len() {
                self.rerender_cell(i, dims);
            }
            self.status = "reset all viewport cameras.".to_owned();
        }
    }

    /// Toggle `Iso` <-> `Quad` view on one cell and re-render its cached mesh.
    pub fn toggle_cell_quad(&mut self, index: usize) {
        let global = self.view_mode;
        let Some(cell) = self.cells.get_mut(index) else {
            return;
        };
        let next = cell.effective_view(global).toggle_quad();
        cell.view_override = Some(next);
        if next == ViewMode::Quad {
            cell.orbit = None;
        }
        let dims = self.render_dims();
        self.rerender_cell(index, dims);
    }

    /// Switch the global view projection for all cells and re-render cached meshes.
    pub fn set_view_mode(&mut self, mode: ViewMode) {
        if self.view_mode == mode {
            return;
        }
        self.view_mode = mode;
        for cell in &mut self.cells {
            cell.view_override = None;
            cell.orbit = None;
        }
        let dims = self.render_dims();
        for i in 0..self.cells.len() {
            self.rerender_cell(i, dims);
        }
    }

    fn rerender_cell(&mut self, index: usize, dims: (usize, usize)) {
        let global = self.view_mode;
        let bg = self.theme.viewport_bg_srgb();
        let ghost = self.theme.ghost_srgb();
        let compare_ref = self
            .compare_ghost
            .then(|| self.compare_reference())
            .flatten();
        let Some(cell) = self.cells.get_mut(index) else {
            return;
        };
        let view = cell.effective_view(global);
        let orbit = cell.orbit;
        let use_compare = view == ViewMode::Iso && compare_ref.is_some();
        let rendered = match &cell.state {
            CellState::Ready {
                mesh: Some(mesh),
                stats,
                ..
            } => {
                if use_compare && let Some((p_mesh, p_stats)) = compare_ref {
                    engine::render_compare_rgba(
                        mesh, &p_mesh, stats, &p_stats, orbit, dims, bg, ghost,
                    )
                    .ok()
                    .map(|(w, h, px)| (w, h, px, true))
                } else {
                    engine::render_mesh_rgba(mesh, stats, view, orbit, dims)
                        .ok()
                        .map(|(w, h, px)| (w, h, px, false))
                }
            }
            _ => None,
        };
        if let Some((w, h, rgba, already_tinted)) = rendered {
            if already_tinted {
                cell.apply_pixels(w, h, rgba);
            } else {
                let mut tinted = rgba.clone();
                engine::recolor_studio_bg(&mut tinted, w, h, bg);
                cell.apply_pixels(w, h, tinted);
                if let Some(slot) = self.cell_rgba_cache.get_mut(index) {
                    *slot = Some((w, h, rgba));
                }
            }
        }
    }

    /// Toggle `paper` ↔ `ink` monochrome theme and re-tint all cached viewport backdrops.
    pub fn toggle_theme(&mut self) {
        self.theme = self.theme.toggled();
        let bg = self.theme.viewport_bg_srgb();
        for thumb in self.stash_thumbs.values_mut() {
            let (w, h, ref raw) = thumb.raw;
            let mut tinted = raw.clone();
            engine::recolor_studio_bg(&mut tinted, w, h, bg);
            thumb.pixels.set(w, h, tinted);
        }
        for node in &mut self.lineage {
            if let Some((w, h, ref raw)) = node.thumb_rgba {
                let mut tinted = raw.clone();
                engine::recolor_studio_bg(&mut tinted, w, h, bg);
                node.thumb.set(w, h, tinted);
            }
        }
        if self.compare_ghost {
            let dims = self.render_dims();
            for i in 0..self.cells.len() {
                self.rerender_cell(i, dims);
            }
            return;
        }
        for (i, cell) in self.cells.iter_mut().enumerate() {
            if let Some(Some((w, h, raw))) = self.cell_rgba_cache.get(i) {
                let mut tinted = raw.clone();
                engine::recolor_studio_bg(&mut tinted, *w, *h, bg);
                cell.apply_pixels(*w, *h, tinted);
            }
        }
    }

    /// Open the inspector drawer for `index` and load its script into the live code editor.
    pub fn inspect_cell(&mut self, index: usize) {
        if index < self.cells.len() {
            self.inspected_index = Some(index);
            self.drawer = DrawerTab::Inspector;
            self.sync_inspector_editor();
        }
    }

    fn sync_inspector_editor(&mut self) {
        self.inspector_error = None;
        if let Some(script) = self
            .inspected_index
            .and_then(|i| self.cells.get(i))
            .and_then(Cell::script)
            .map(str::to_owned)
        {
            self.inspector_params = synth::extract_script_params(&script, 8);
            self.inspector_code = TextEdit::new(&script);
        } else {
            self.inspector_params.clear();
            self.inspector_code = TextEdit::new("");
        }
    }

    /// Evaluate the edited Sculta-Pipe code in the Inspector and hot-update the inspected cell.
    pub fn rerun_inspected(&mut self) {
        let Some(index) = self.inspected_index.filter(|&i| i < self.cells.len()) else {
            return;
        };
        let code = self.inspector_code.text.clone();
        if code.trim().is_empty() {
            self.inspector_error = Some("script is empty".to_owned());
            return;
        }
        let view = self.cells[index].effective_view(self.view_mode);
        let orbit = self.cells[index].orbit;
        let dims = self.render_dims();
        match engine::eval_and_render(
            &code,
            self.backend,
            self.cli_bin.as_deref(),
            view,
            orbit,
            dims,
        ) {
            Ok(out) => {
                let features = FeatureVec::extract(&out.stats, &out.script);
                let mut tinted = out.rgba.clone();
                engine::recolor_studio_bg(
                    &mut tinted,
                    out.width,
                    out.height,
                    self.theme.viewport_bg_srgb(),
                );
                let cell = &mut self.cells[index];
                cell.genome = None;
                cell.apply_pixels(out.width, out.height, tinted);
                if let Some(slot) = self.cell_rgba_cache.get_mut(index) {
                    *slot = Some((out.width, out.height, out.rgba));
                }
                cell.state = CellState::Ready {
                    script: out.script,
                    stats: Box::new(out.stats),
                    features: Box::new(features),
                    mesh: out.mesh,
                    elapsed_ms: out.elapsed_ms,
                    source: CellSource::Edited,
                    note: None,
                    diagnostics: out.diagnostics,
                };
                self.inspector_error = None;
                self.status = format!(
                    "re-ran cell {:02} in {:.1}ms — click `evolve` to branch variations from your edit",
                    index + 1,
                    out.elapsed_ms
                );
            }
            Err(err) => {
                self.inspector_error = Some(err.clone());
                self.status = format!("cell {:02} edit error: {err}", index + 1);
            }
        }
    }

    /// Revert unsaved Inspector code edits back to the cell's last evaluated script.
    pub fn revert_inspected(&mut self) {
        self.sync_inspector_editor();
        self.status = "reverted unsaved code edits.".to_owned();
    }

    /// Toggle `LocalLlm` vs `Parametric` generation mode.
    pub fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            GenerationMode::Parametric => GenerationMode::LocalLlm,
            GenerationMode::LocalLlm => GenerationMode::Parametric,
        };
        self.status = match self.mode {
            GenerationMode::Parametric => {
                "switched to instant parametric evolutionary mode.".to_owned()
            }
            GenerationMode::LocalLlm => {
                if self.ollama_online {
                    format!(
                        "switched to local llm mode ({}). click generate or a shape to run.",
                        self.llm_cfg.model
                    )
                } else {
                    format!(
                        "switched to local llm mode ({} @ {}). failed cells fall back automatically.",
                        self.llm_cfg.model, self.llm_cfg.endpoint
                    )
                }
            }
        };
    }

    /// Toggle `Embedded` vs `Cli` Sculta execution backend.
    pub fn toggle_backend(&mut self) {
        match self.backend {
            ExecBackend::Embedded => {
                if self.cli_bin.is_none() {
                    self.cli_bin = engine::detect_cli_binary();
                }
                if let Some(bin) = &self.cli_bin {
                    self.backend = ExecBackend::Cli;
                    self.status = format!("runner: sculta cli ({})", bin.display());
                } else {
                    self.status =
                        "sculta cli binary not found (build with `cargo build --release` or set SCULTA_BIN)."
                            .to_owned();
                }
            }
            ExecBackend::Cli => {
                self.backend = ExecBackend::Embedded;
                self.status = "runner: embedded in-process sculta (orbit enabled).".to_owned();
            }
        }
    }

    /// Toggle a sidebar tab open or closed, re-fitting aspect-matched cell viewports if width changed.
    pub fn toggle_drawer(&mut self, tab: DrawerTab) {
        let was_open = self.drawer != DrawerTab::Closed;
        self.drawer = if self.drawer == tab {
            DrawerTab::Closed
        } else {
            if tab == DrawerTab::Inspector
                && self.inspected_index.is_none()
                && !self.cells.is_empty()
            {
                self.inspected_index = Some(0);
                self.sync_inspector_editor();
            }
            if tab == DrawerTab::Taste {
                self.ensure_stash_thumbs();
            }
            tab
        };
        let is_open = self.drawer != DrawerTab::Closed;
        if was_open != is_open && !self.cells.is_empty() {
            let dims = self.render_dims();
            self.last_rendered_dims = dims;
            for i in 0..self.cells.len() {
                self.rerender_cell(i, dims);
            }
        }
    }

    /// Reset all learned taste preferences and save.
    pub fn reset_taste(&mut self) {
        self.taste.reset();
        if !self.is_headless {
            let _ = self.taste.save(&self.taste_path);
        }
        self.status = "taste profile reset.".to_owned();
    }

    /// Export cell `index` to `./exports/gen{G}_cell{I:02}.{ext}`.
    pub fn export_cell(&mut self, index: usize, ext: &str) {
        let Some(script) = self
            .cells
            .get(index)
            .and_then(Cell::script)
            .map(str::to_owned)
        else {
            return;
        };
        let out_dir = self.export_dir.clone();
        let stem = format!("gen{}_cell{:02}", self.generation, index + 1);
        let ext = ext.to_owned();
        self.status = format!("exporting {stem}.{ext}…");
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        thread::spawn(move || {
            let result = engine::export_artifact(&script, &out_dir, &stem, &ext);
            let _ = tx.send(WorkerMsg::ExportDone { result });
            if let Some(w) = waker {
                w();
            }
        });
    }

    fn push_undo(&mut self) {
        let cells = self
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| CellSnapshot {
                label: c.label.clone(),
                genome: c.genome,
                model_name: c.model_name.clone(),
                pinned: c.pinned,
                state: c.state.clone(),
                rgba: self.cell_rgba_cache.get(i).cloned().flatten(),
                view_override: c.view_override,
            })
            .collect();
        self.undo_stack.push(GenSnapshot {
            generation: self.generation,
            prompt: self.active_prompt.clone(),
            grid_count: self.grid_count,
            parent_genomes: self.parent_genomes.clone(),
            parent_scripts: self.parent_scripts.clone(),
            parent_mesh: self.parent_mesh.clone(),
            cells,
        });
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
    }

    /// Whether a previous generation is available to restore.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Restore the most recent previous generation.
    pub fn undo(&mut self) {
        let Some(snap) = self.undo_stack.pop() else {
            return;
        };
        self.batch_id = self.batch_id.wrapping_add(1);
        self.generation = snap.generation;
        self.active_prompt = snap.prompt.clone();
        self.prompt_input = TextEdit::new(&snap.prompt);
        self.grid_count = snap.grid_count;
        self.parent_genomes = snap.parent_genomes;
        self.parent_scripts = snap.parent_scripts;
        self.parent_mesh = snap.parent_mesh;
        if self.parent_mesh.is_none() {
            self.compare_ghost = false;
        }
        self.cells.clear();
        self.cell_rgba_cache.clear();
        for cs in snap.cells {
            let id = self.alloc_cell_id();
            let mut cell = Cell {
                id,
                label: cs.label,
                genome: cs.genome,
                model_name: cs.model_name,
                pinned: cs.pinned,
                state: cs.state,
                pixels: Pixels::new(),
                has_pixels: false,
                orbit: None,
                drag_origin: OrbitAngles::default(),
                dragging: false,
                view_override: cs.view_override,
            };
            if let Some((w, h, mut rgba)) = cs.rgba.clone() {
                engine::recolor_studio_bg(&mut rgba, w, h, self.theme.viewport_bg_srgb());
                cell.apply_pixels(w, h, rgba);
            }
            self.cells.push(cell);
            self.cell_rgba_cache.push(cs.rgba);
        }
        self.pending_count = 0;
        self.completed_count = 0;
        self.inspected_index = None;
        self.inspector_error = None;
        self.status = format!("restored gen {}.", self.generation);
    }

    fn drain_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx_msg.try_recv() {
            changed = true;
            match msg {
                WorkerMsg::CellStatus {
                    batch_id,
                    index,
                    message,
                } => {
                    if batch_id == self.batch_id
                        && let Some(cell) = self.cells.get_mut(index)
                        && let CellState::Loading {
                            message: msg_slot, ..
                        } = &mut cell.state
                    {
                        *msg_slot = message;
                    }
                }
                WorkerMsg::CellStream {
                    batch_id,
                    index,
                    partial,
                    tokens,
                } => {
                    if batch_id == self.batch_id
                        && let Some(cell) = self.cells.get_mut(index)
                        && let CellState::Loading {
                            stream_preview,
                            tokens: tok_slot,
                            ..
                        } = &mut cell.state
                    {
                        *stream_preview = partial;
                        *tok_slot = tokens;
                        if self.inspected_index == Some(index) && !self.inspector_code.focused {
                            self.inspector_code = TextEdit::new(stream_preview.as_str());
                        }
                    }
                }
                WorkerMsg::CellDone {
                    batch_id,
                    index,
                    outcome,
                } => self.apply_cell_done(batch_id, index, *outcome),
                WorkerMsg::ModelsDetected { models } => match models {
                    Ok(list) if !list.is_empty() => {
                        self.ollama_online = true;
                        if !list.iter().any(|m| m == &self.llm_cfg.model) {
                            self.llm_cfg.model = list[0].clone();
                            self.llm_model_edit = TextEdit::new(&self.llm_cfg.model);
                        }
                        self.detected_models = list;
                        self.status = format!(
                            "connected to {} ({} models)",
                            self.llm_cfg.endpoint,
                            self.detected_models.len()
                        );
                    }
                    Ok(_) => {
                        self.ollama_online = false;
                        self.detected_models.clear();
                    }
                    Err(_) => {
                        self.ollama_online = false;
                        self.detected_models.clear();
                    }
                },
                WorkerMsg::ExportDone { result } => match result {
                    Ok(path) => {
                        self.status = format!("exported {}", path.display());
                    }
                    Err(err) => {
                        self.status = format!("export failed: {err}");
                    }
                },
            }
        }
        changed
    }
}

struct StatusReporter {
    tx: Sender<WorkerMsg>,
    waker: Option<Waker>,
    batch_id: u64,
    index: usize,
}

impl StatusReporter {
    fn send(&self, message: String) {
        let _ = self.tx.send(WorkerMsg::CellStatus {
            batch_id: self.batch_id,
            index: self.index,
            message,
        });
        if let Some(w) = &self.waker {
            w();
        }
    }

    fn send_stream(&self, partial: String, tokens: usize) {
        let _ = self.tx.send(WorkerMsg::CellStream {
            batch_id: self.batch_id,
            index: self.index,
            partial,
            tokens,
        });
        if let Some(w) = &self.waker {
            w();
        }
    }
}

fn run_job_sync(
    job: &CellJob,
    reporter: Option<&StatusReporter>,
) -> Result<CellResult, (String, String)> {
    match job.mode {
        GenerationMode::Parametric => {
            match engine::eval_and_render(
                &job.fallback_script,
                job.backend,
                job.cli_bin.as_deref(),
                job.view,
                None,
                job.render_dims,
            ) {
                Ok(out) => Ok(CellResult {
                    script: out.script,
                    rgba: out.rgba,
                    width: out.width,
                    height: out.height,
                    stats: out.stats,
                    mesh: out.mesh,
                    elapsed_ms: out.elapsed_ms,
                    source: CellSource::Parametric,
                    model_name: None,
                    note: None,
                    diagnostics: out.diagnostics,
                }),
                Err(err) => Err((job.fallback_script.clone(), err)),
            }
        }
        GenerationMode::LocalLlm => {
            let t0 = Instant::now();
            let model_used = job.llm_cfg.model.clone();
            let mut last_err = String::new();
            let anchor = job
                .parent_scripts
                .is_empty()
                .then_some(job.fallback_script.as_str());
            let mut stream_buf = String::new();
            let mut stream_toks = 0usize;
            let mut last_emit = Instant::now();
            let mut on_chunk = |delta: &str| {
                stream_buf.push_str(delta);
                stream_toks += 1;
                if let Some(r) = reporter
                    && (stream_toks <= 2 || last_emit.elapsed() >= Duration::from_millis(80))
                {
                    r.send_stream(stream_buf.clone(), stream_toks);
                    last_emit = Instant::now();
                }
            };
            let mut attempt_script = match llm::generate_script_streaming(
                &job.llm_cfg,
                &job.prompt,
                &job.directive,
                &job.parent_scripts,
                anchor,
                &job.taste,
                job.seed,
                &mut on_chunk,
            ) {
                Ok(s) => {
                    if let Some(r) = reporter {
                        r.send_stream(s.clone(), stream_toks);
                    }
                    Some(s)
                }
                Err(err) => {
                    last_err = err;
                    None
                }
            };

            let mut repairs = 0usize;
            while let Some(script) = attempt_script.take() {
                if let Some(r) = reporter {
                    r.send(if repairs == 0 {
                        "evaluating…".to_owned()
                    } else {
                        format!("evaluating fix {repairs}…")
                    });
                }
                match engine::eval_and_render(
                    &script,
                    job.backend,
                    job.cli_bin.as_deref(),
                    job.view,
                    None,
                    job.render_dims,
                ) {
                    Ok(out) => {
                        return Ok(CellResult {
                            script: out.script,
                            rgba: out.rgba,
                            width: out.width,
                            height: out.height,
                            stats: out.stats,
                            mesh: out.mesh,
                            elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
                            source: if repairs == 0 {
                                CellSource::LocalLlm
                            } else {
                                CellSource::LlmRepaired
                            },
                            model_name: Some(model_used),
                            note: (repairs > 0).then(|| format!("repaired in {repairs} pass(es)")),
                            diagnostics: out.diagnostics,
                        });
                    }
                    Err(err) => {
                        last_err = err.clone();
                        if repairs < job.llm_cfg.max_repairs {
                            repairs += 1;
                            if let Some(r) = reporter {
                                r.send(format!("repairing {repairs}/{}…", job.llm_cfg.max_repairs));
                            }
                            let mut fix_buf = String::new();
                            let mut fix_toks = 0usize;
                            let mut fix_emit = Instant::now();
                            let mut on_fix_chunk = |delta: &str| {
                                fix_buf.push_str(delta);
                                fix_toks += 1;
                                if let Some(r) = reporter
                                    && fix_emit.elapsed() >= Duration::from_millis(80)
                                {
                                    r.send_stream(fix_buf.clone(), fix_toks);
                                    fix_emit = Instant::now();
                                }
                            };
                            match llm::repair_script_streaming(
                                &job.llm_cfg,
                                &script,
                                &err,
                                job.seed.wrapping_add(repairs as u64),
                                &mut on_fix_chunk,
                            ) {
                                Ok(fixed) => attempt_script = Some(fixed),
                                Err(repair_err) => last_err = repair_err,
                            }
                        }
                    }
                }
            }

            // Graceful fallback to the parametric candidate so the grid slot stays usable.
            match engine::eval_and_render(
                &job.fallback_script,
                job.backend,
                job.cli_bin.as_deref(),
                job.view,
                None,
                job.render_dims,
            ) {
                Ok(out) => Ok(CellResult {
                    script: out.script,
                    rgba: out.rgba,
                    width: out.width,
                    height: out.height,
                    stats: out.stats,
                    mesh: out.mesh,
                    elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    source: CellSource::LlmFallback,
                    model_name: Some(model_used),
                    note: Some(format!("llm fallback: {last_err}")),
                    diagnostics: out.diagnostics,
                }),
                Err(err) => Err((job.fallback_script.clone(), format!("{last_err} | {err}"))),
            }
        }
    }
}

fn setup(state: &mut State, waker: Waker) {
    state.waker = Some(waker);
}

fn poll(state: &mut State, _now: f64, _tx: &mut Tx) -> bool {
    let msgs = state.drain_messages();
    let spin = state.tick_spin();
    msgs || spin
}

/// Window-level keyboard shortcuts (runs after focused input key handlers).
fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        tx.focus("prompt-input", true);
        return true;
    }
    if ev.mods.cmd && matches!(ev.key, Key::Enter) {
        if s.drawer == DrawerTab::Inspector && (s.inspector_code.focused || s.inspector_is_dirty())
        {
            s.rerun_inspected();
        } else {
            s.generate_fresh();
        }
        return true;
    }
    if s.any_input_focused() {
        return false;
    }
    if ev.is_command('z') && !ev.mods.shift {
        if s.can_undo() {
            s.undo();
            return true;
        }
        return false;
    }
    if matches!(ev.key, Key::Escape) {
        if s.pinned_count() > 0 {
            s.clear_pins();
            s.status = "cleared pins.".to_owned();
            return true;
        }
        if s.drawer != DrawerTab::Closed {
            s.drawer = DrawerTab::Closed;
            return true;
        }
        return false;
    }
    if !ev.mods.cmd
        && !ev.mods.ctrl
        && !ev.mods.alt
        && let Key::Text(ch) = &ev.key
    {
        if ch.eq_ignore_ascii_case("r") {
            s.reset_all_orbits();
            return true;
        }
        if let Some(digit) = ch.chars().next().filter(|c| ('1'..='9').contains(c))
            && ch.len() == 1
        {
            let idx = (digit as usize) - ('1' as usize);
            if idx < s.cells.len() {
                s.pick_winner(idx);
                return true;
            }
        }
    }
    false
}

fn scene_grid10(s: &mut State) {
    s.is_headless = true;
    s.seed_counter = 77;
    s.active_prompt = "spaceship".to_owned();
    s.prompt_input = TextEdit::new("spaceship");
    s.grid_count = 10;
    s.ollama_online = true;
    s.detected_models = vec!["qwen2.5:3b".to_owned()];
    s.llm_cfg.model = "qwen2.5:3b".to_owned();
    s.llm_model_edit = TextEdit::new("qwen2.5:3b");
    s.spawn_batch(10);
}

fn scene_taste(s: &mut State) {
    scene_grid10(s);
    s.available_profiles = vec![
        "default".to_owned(),
        "sci-fi".to_owned(),
        "furniture".to_owned(),
    ];
    s.pick_winner(0);
    s.pick_winner(2);
    s.reject_cell(9);
    s.pick_winner(1);
    s.stash.items.clear();
    s.stash_thumbs.clear();
    s.stash_cell(0);
    s.stash_cell(3);
    s.ensure_stash_thumbs();
    s.drawer = DrawerTab::Taste;
}

fn scene_inspector(s: &mut State) {
    s.is_headless = true;
    s.seed_counter = 99;
    s.grid_count = 6;
    s.spawn_batch(6);
    s.inspect_cell(0);
}

fn scene_llm(s: &mut State) {
    s.is_headless = true;
    s.seed_counter = 55;
    s.grid_count = 6;
    s.ollama_online = true;
    s.detected_models = vec!["qwen2.5:3b".to_owned(), "qwen2.5-coder:7b".to_owned()];
    s.llm_cfg.model = "qwen2.5:3b".to_owned();
    s.llm_model_edit = TextEdit::new("qwen2.5:3b");
    s.llm_cfg.arena_enabled = true;
    s.llm_cfg.arena_models = s.detected_models.clone();
    s.llm_stats.ok_first_pass = 4;
    s.llm_stats.repaired = 2;
    s.llm_stats.total_ms = 51_400.0;
    s.arena.reset();
    s.arena
        .record_run("qwen2.5-coder:7b", ArenaRunOutcome::FirstPass, 6_800.0);
    s.arena
        .record_run("qwen2.5-coder:7b", ArenaRunOutcome::FirstPass, 7_200.0);
    s.arena
        .record_run("qwen2.5:3b", ArenaRunOutcome::FirstPass, 4_100.0);
    s.arena
        .record_run("qwen2.5:3b", ArenaRunOutcome::Repaired, 8_900.0);
    s.arena
        .record_matchup(&["qwen2.5-coder:7b"], &["qwen2.5:3b"]);
    s.arena
        .record_matchup(&["qwen2.5-coder:7b"], &["qwen2.5:3b"]);
    s.arena
        .record_matchup(&["qwen2.5:3b"], &["qwen2.5-coder:7b"]);
    s.spawn_batch(6);
    for (i, cell) in s.cells.iter_mut().enumerate() {
        cell.model_name = Some(s.detected_models[i % s.detected_models.len()].clone());
    }
    s.toggle_pin(0);
    s.toggle_pin(3);
    s.drawer = DrawerTab::Llm;
}

fn scene_compare(s: &mut State) {
    s.is_headless = true;
    s.seed_counter = 77;
    s.active_prompt = "spaceship".to_owned();
    s.prompt_input = TextEdit::new("spaceship");
    s.grid_count = 6;
    s.sync_orbit = true;
    s.spawn_batch(6);
    s.pick_winner(0);
    s.toggle_compare();
}

fn scene_kitbash(s: &mut State) {
    s.is_headless = true;
    s.seed_counter = 31;
    s.active_prompt = "retro red synth".to_owned();
    s.prompt_input = TextEdit::new("retro red synth");
    s.grid_count = 6;
    s.spawn_batch(6);
}

fn main() {
    let mut spec = AppSpec::new("Sculta Grid", (1360.0, 860.0), State::new, ui::view);
    spec.fonts = &[OPEN_MONO_REGULAR, OPEN_MONO_MEDIUM, OPEN_MONO_SEMIBOLD];
    spec.families = ("Inter", "OpenMono, ui-monospace");
    spec.setup = Some(setup);
    spec.poll = Some(poll);
    spec.on_key = Some(on_key);
    spec.scenes = &[
        ("single", |s| {
            s.is_headless = true;
            s.seed_counter = 42;
            s.grid_count = 1;
            s.spawn_batch(1);
        }),
        ("grid10", scene_grid10),
        ("ink", |s| {
            s.theme = StudioTheme::Ink;
            scene_grid10(s);
        }),
        ("taste", scene_taste),
        ("inspector", scene_inspector),
        ("llm", scene_llm),
        ("compare", scene_compare),
        ("kitbash", scene_kitbash),
    ];

    let app = App::new(spec)
        .titlebar(Titlebar::new(ui::TITLEBAR_H))
        .menu_item(
            MenuItem::about("About Sculta Grid", |s: &mut State, _| {
                s.status =
                    "sculta grid v0.1.0 · sculta 0.4.6 + rune + openmono + nen-icons".to_owned();
            })
            .id("about"),
        )
        .menu_item(
            MenuItem::new("Quit Sculta Grid", |_: &mut State, tx| tx.quit())
                .id("quit")
                .key_equivalent("cmd+q".parse().expect("valid cmd+q")),
        )
        .menu_item(
            MenuItem::new("Generate Variations", |s: &mut State, _| {
                s.generate_fresh();
            })
            .id("generate")
            .menu("Session")
            .key_equivalent("cmd+e".parse().expect("valid cmd+e")),
        )
        .menu_item(
            MenuItem::new("Breed Pinned", |s: &mut State, _| s.breed_pinned())
                .id("breed")
                .menu("Session")
                .key_equivalent("cmd+b".parse().expect("valid cmd+b")),
        )
        .menu_item(
            MenuItem::new("Undo Generation", |s: &mut State, _| s.undo())
                .id("undo-gen")
                .menu("Session"),
        )
        .menu_item(
            MenuItem::new("Export Grid + Contact Sheet", |s: &mut State, _| {
                s.export_grid();
            })
            .id("export-grid")
            .menu("Session")
            .key_equivalent("cmd+shift+e".parse().expect("valid cmd+shift+e")),
        )
        .menu_item(
            MenuItem::new("Toggle Paper / Ink", |s: &mut State, _| s.toggle_theme())
                .id("toggle-theme")
                .menu("View")
                .key_equivalent("cmd+t".parse().expect("valid cmd+t")),
        )
        .menu_item(
            MenuItem::new("Toggle Turntable Spin", |s: &mut State, _| {
                s.toggle_spin();
            })
            .id("toggle-spin")
            .menu("View"),
        )
        .menu_item(
            MenuItem::new("Toggle Sync Orbit", |s: &mut State, _| {
                s.toggle_sync_orbit();
            })
            .id("toggle-sync")
            .menu("View"),
        )
        .menu_item(
            MenuItem::new("Toggle Ghost Compare", |s: &mut State, _| {
                s.toggle_compare();
            })
            .id("toggle-compare")
            .menu("View"),
        )
        .menu_item(
            MenuItem::new("Reset Orbit Cameras", |s: &mut State, _| {
                s.reset_all_orbits();
            })
            .id("reset-cams")
            .menu("View")
            .key_equivalent("cmd+r".parse().expect("valid cmd+r")),
        );

    let handle = app.handle();
    app.on_ready(move |_| {
        handle.update(|s, tx| {
            s.probe_models();
            s.ensure_stash_thumbs();
            if s.cells.is_empty() {
                s.seed_counter = 2026;
                s.spawn_batch(s.grid_count);
            }
            tx.instant();
        });
    })
    .run();
}
