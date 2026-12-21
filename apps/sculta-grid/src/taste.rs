//! Online pairwise preference learning (Bradley-Terry logistic SGD) over
//! geometric and structural features extracted from evaluated Sculta scenes.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Number of normalized geometric and stylistic features tracked per model.
pub const NUM_FEATURES: usize = 14;

const LEARNING_RATE: f64 = 0.28;
const L2_DECAY: f64 = 0.015;
const MAX_WEIGHT: f64 = 3.5;
const MAX_HISTORY: usize = 64;
const SIGNAL_THRESHOLD: f64 = 0.08;

/// Human-readable polarity labels for a single taste feature.
#[derive(Debug, Clone, Copy)]
pub struct FeatureSpec {
    /// Positive-direction phrasing (when the model prefers higher values).
    pub high: &'static str,
    /// Negative-direction phrasing (when the model prefers lower values).
    pub low: &'static str,
}

/// Ordered metadata matching [`FeatureVec::values`].
pub const FEATURE_SPECS: [FeatureSpec; NUM_FEATURES] = [
    FeatureSpec {
        high: "wide lateral span / wingspan",
        low: "narrow compact width",
    },
    FeatureSpec {
        high: "elongated front-to-back length",
        low: "stubby short length",
    },
    FeatureSpec {
        high: "tall vertical silhouette",
        low: "sleek low-profile stance",
    },
    FeatureSpec {
        high: "solid blocky mass",
        low: "airy open silhouette",
    },
    FeatureSpec {
        high: "multi-part assembly",
        low: "minimal monolithic form",
    },
    FeatureSpec {
        high: "higher surface detail",
        low: "clean low-poly blockout",
    },
    FeatureSpec {
        high: "pierced / hollowed geometry",
        low: "closed solid volume",
    },
    FeatureSpec {
        high: "boolean cutouts and recesses",
        low: "unbroken outer surfaces",
    },
    FeatureSpec {
        high: "beveled or softened edges",
        low: "crisp hard-edged planes",
    },
    FeatureSpec {
        high: "curved cylindrical/conical forms",
        low: "angular boxy forms",
    },
    FeatureSpec {
        high: "symmetric / arrayed elements",
        low: "freeform placement",
    },
    FeatureSpec {
        high: "metallic machined finish",
        low: "matte ceramic/painted finish",
    },
    FeatureSpec {
        high: "rough tactical surface",
        low: "glossy slick surface",
    },
    FeatureSpec {
        high: "glowing emissive accents",
        low: "unlit neutral surfaces",
    },
];

/// Compact geometry metrics passed into [`FeatureVec::extract`].
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SceneStats {
    pub part_count: usize,
    pub verts: usize,
    pub faces: usize,
    pub watertight: bool,
    pub non_manifold: usize,
    pub boundary_edges: usize,
    pub genus: i64,
    pub volume: f64,
    pub surface_area: f64,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
    pub size: [f64; 3],
    pub components: usize,
}

/// Normalized feature vector extracted from a Sculta scene and its source script.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeatureVec {
    pub values: [f64; NUM_FEATURES],
}

impl Default for FeatureVec {
    fn default() -> Self {
        Self {
            values: [0.0; NUM_FEATURES],
        }
    }
}

impl FeatureVec {
    /// Extract bounded features from evaluated [`SceneStats`] and Sculta-Pipe source text.
    #[must_use]
    pub fn extract(stats: &SceneStats, script: &str) -> Self {
        let sx = stats.size[0].max(1e-3);
        let sy = stats.size[1].max(1e-3);
        let sz = stats.size[2].max(1e-3);
        let bbox_vol = (sx * sy * sz).max(1e-6);

        let width_ratio = (sx / sy.max(sz)).ln().clamp(-2.0, 2.0) / 2.0;
        let length_ratio = (sy / sx.max(sz)).ln().clamp(-2.0, 2.0) / 2.0;
        let height_ratio = (sz / sx.max(sy)).ln().clamp(-2.0, 2.0) / 2.0;
        let compactness = (stats.volume.max(0.0) / bbox_vol).clamp(0.0, 1.0) * 2.0 - 1.0;

        let parts = stats.part_count.max(1) as f64;
        let part_count = ((parts.ln() / 3.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let detail = (((stats.faces as f64).ln_1p() / 8.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let hole_genus = (((stats.genus.max(0) as f64).ln_1p() / 2.5) * 2.0 - 1.0).clamp(-1.0, 1.0);

        let lower = script.to_ascii_lowercase();
        let cuts = count_calls(&lower, "cut(") + count_calls(&lower, "sub(");
        let cut_density = ((cuts as f64 / parts) * 2.0).clamp(0.0, 1.0) * 2.0 - 1.0;

        let bevels = count_calls(&lower, "bevel(")
            + count_calls(&lower, "subsurf(")
            + count_calls(&lower, "smooth(");
        let bevel_usage = ((bevels as f64 / parts) * 1.5).clamp(0.0, 1.0) * 2.0 - 1.0;

        let curved = count_calls(&lower, "cyl(")
            + count_calls(&lower, "cylinder(")
            + count_calls(&lower, "cone(")
            + count_calls(&lower, "sphere(")
            + count_calls(&lower, "torus(")
            + count_calls(&lower, "revolve(")
            + count_calls(&lower, "pipe(")
            + count_calls(&lower, "tube(")
            + count_calls(&lower, "loft(");
        let angular = count_calls(&lower, "box(") + count_calls(&lower, "extrude2d(");
        let prim_total = (curved + angular).max(1) as f64;
        let cyl_cone_ratio = (curved as f64 / prim_total) * 2.0 - 1.0;

        let sym = count_calls(&lower, "mirror(")
            + count_calls(&lower, "radial(")
            + count_calls(&lower, "array(");
        let paired_names = count_suffix_pairs(&lower);
        let symmetry_cue = (((sym + paired_names) as f64 / 3.0).clamp(0.0, 1.0)) * 2.0 - 1.0;

        let metallic_avg = parse_avg_param(&lower, "metallic=").unwrap_or(0.25) * 2.0 - 1.0;
        let roughness_avg = parse_avg_param(&lower, "roughness=").unwrap_or(0.5) * 2.0 - 1.0;
        let emissive_present = if lower.contains("emissive=") {
            1.0
        } else {
            -1.0
        };

        Self {
            values: [
                width_ratio,
                length_ratio,
                height_ratio,
                compactness,
                part_count,
                detail,
                hole_genus,
                cut_density,
                bevel_usage,
                cyl_cone_ratio,
                symmetry_cue,
                metallic_avg,
                roughness_avg,
                emissive_present,
            ],
        }
    }

    /// Euclidean distance between two feature vectors, used for diversity scoring.
    #[must_use]
    pub fn distance(&self, other: &Self) -> f64 {
        self.values
            .iter()
            .zip(other.values.iter())
            .map(|(a, b)| {
                let d = a - b;
                d * d
            })
            .sum::<f64>()
            .sqrt()
    }
}

fn count_calls(src: &str, needle: &str) -> usize {
    src.match_indices(needle)
        .filter(|(idx, _)| {
            if *idx == 0 {
                return true;
            }
            let prev = src.as_bytes()[idx - 1];
            !(prev.is_ascii_alphanumeric() || prev == b'_')
        })
        .count()
}

fn count_suffix_pairs(src: &str) -> usize {
    src.lines()
        .filter(|line| {
            let lhs = line.split('=').next().map_or("", str::trim);
            lhs.ends_with("_l")
                || lhs.ends_with("_r")
                || lhs.ends_with("_lu")
                || lhs.ends_with("_ru")
                || lhs.ends_with("_ll")
                || lhs.ends_with("_rl")
                || lhs.ends_with("_left")
                || lhs.ends_with("_right")
        })
        .count()
        / 2
}

fn parse_avg_param(src: &str, key: &str) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0usize;
    for (idx, _) in src.match_indices(key) {
        let rest = &src[idx + key.len()..];
        let num: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect();
        if let Ok(val) = num.parse::<f64>()
            && val.is_finite()
        {
            sum += val.clamp(0.0, 1.0);
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

/// A single recorded user selection or rejection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PickRecord {
    pub generation: u32,
    pub prompt: String,
    pub directive: String,
    pub winner: FeatureVec,
    pub score_before: f64,
    #[serde(default)]
    pub rejected: bool,
}

/// A ranked, human-readable learned preference signal.
#[derive(Debug, Clone)]
pub struct TraitSignal {
    pub label: &'static str,
    /// Positive strength in `[0.0, 1.0]` normalized against [`MAX_WEIGHT`].
    pub strength: f64,
    /// Signed raw weight in the model.
    pub raw_weight: f64,
}

/// Persistent linear preference model trained from pairwise winner-vs-sibling picks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TasteModel {
    pub weights: [f64; NUM_FEATURES],
    pub total_picks: u64,
    #[serde(default)]
    pub total_rejects: u64,
    pub history: Vec<PickRecord>,
}

impl TasteModel {
    /// Create an empty, unbiased preference model.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the base on-disk application data directory for persisted studio state.
    #[must_use]
    pub fn data_dir() -> PathBuf {
        if let Ok(custom) = std::env::var("SCULTA_GRID_TASTE") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if let Some(parent) = p.parent()
                    && !parent.as_os_str().is_empty()
                {
                    return parent.to_path_buf();
                }
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            #[cfg(target_os = "macos")]
            {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("sculta-grid");
            }
            #[cfg(not(target_os = "macos"))]
            {
                return PathBuf::from(home).join(".config").join("sculta-grid");
            }
        }
        PathBuf::from(".")
    }

    /// Return the default on-disk path for legacy single-file taste state.
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Ok(custom) = std::env::var("SCULTA_GRID_TASTE") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        let dir = Self::data_dir();
        if dir == Path::new(".") {
            PathBuf::from("sculta-grid-taste.json")
        } else {
            dir.join("taste.json")
        }
    }

    /// Return the directory storing named taste profile JSON files.
    #[must_use]
    pub fn profiles_dir() -> PathBuf {
        Self::data_dir().join("profiles")
    }

    /// Normalize a user-provided profile name into a safe filename slug (`default` if empty).
    #[must_use]
    pub fn sanitize_profile_name(raw: &str) -> String {
        let mut out = String::new();
        let mut last_dash = false;
        for ch in raw.trim().chars() {
            let lower = ch.to_ascii_lowercase();
            if lower.is_ascii_alphanumeric() || lower == '_' {
                out.push(lower);
                last_dash = false;
            } else if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
            if out.len() >= 24 {
                break;
            }
        }
        let trimmed = out.trim_matches('-').to_owned();
        if trimmed.is_empty() {
            "default".to_owned()
        } else {
            trimmed
        }
    }

    /// Resolve the JSON file path for a named profile inside `profiles_dir`.
    #[must_use]
    pub fn profile_path(profiles_dir: &Path, name: &str) -> PathBuf {
        profiles_dir.join(format!("{}.json", Self::sanitize_profile_name(name)))
    }

    /// List available profile names in `profiles_dir`, always starting with `"default"`.
    #[must_use]
    pub fn list_profiles(profiles_dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        if let Ok(entries) = fs::read_dir(profiles_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json")
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    let slug = Self::sanitize_profile_name(stem);
                    if slug != "default" && !names.iter().any(|n| n == &slug) {
                        names.push(slug);
                    }
                }
            }
        }
        names.sort();
        let mut out = Vec::with_capacity(names.len() + 1);
        out.push("default".to_owned());
        out.extend(names);
        out
    }

    /// Load a named profile, transparently migrating legacy `taste.json` into `"default"` on first read.
    #[must_use]
    pub fn load_profile(profiles_dir: &Path, legacy_path: &Path, name: &str) -> (Self, PathBuf) {
        let slug = Self::sanitize_profile_name(name);
        if slug == "default"
            && std::env::var("SCULTA_GRID_TASTE")
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
        {
            return (
                Self::load_or_default(legacy_path),
                legacy_path.to_path_buf(),
            );
        }
        let path = Self::profile_path(profiles_dir, &slug);
        if path.exists() {
            return (Self::load_or_default(&path), path);
        }
        if slug == "default" && legacy_path.exists() {
            let migrated = Self::load_or_default(legacy_path);
            return (migrated, path);
        }
        (Self::new(), path)
    }

    /// Load a previously saved model, falling back to an empty model if missing or invalid.
    #[must_use]
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::new();
        };
        serde_json::from_str(&raw).unwrap_or_else(|_| Self::new())
    }

    /// Persist the model as formatted JSON, creating parent directories if needed.
    ///
    /// # Errors
    /// Returns an error string if the directory or file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create taste dir {}: {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("serialize taste model: {e}"))?;
        fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Score a candidate's feature vector; higher values better match learned taste.
    #[must_use]
    pub fn score(&self, features: &FeatureVec) -> f64 {
        self.weights
            .iter()
            .zip(features.values.iter())
            .map(|(w, x)| w * x)
            .sum()
    }

    /// Update preference weights when `winner` is chosen over `losers`.
    pub fn record_pick(
        &mut self,
        winner: &FeatureVec,
        losers: &[&FeatureVec],
        generation: u32,
        prompt: &str,
        directive: &str,
    ) {
        self.record_multi_pick(&[winner], losers, generation, prompt, directive);
    }

    /// Update preference weights when one or more pinned `winners` are chosen over `losers`.
    pub fn record_multi_pick(
        &mut self,
        winners: &[&FeatureVec],
        losers: &[&FeatureVec],
        generation: u32,
        prompt: &str,
        directive: &str,
    ) {
        if winners.is_empty() {
            return;
        }
        let score_before = self.score(winners[0]);
        if !losers.is_empty() {
            let mut grad = [0.0; NUM_FEATURES];
            let inv_pairs = 1.0 / (winners.len() * losers.len()) as f64;
            for winner in winners {
                for loser in losers {
                    let mut diff = [0.0; NUM_FEATURES];
                    let mut margin = 0.0;
                    for i in 0..NUM_FEATURES {
                        let d = winner.values[i] - loser.values[i];
                        diff[i] = d;
                        margin += self.weights[i] * d;
                    }
                    let err = sigmoid(-margin);
                    for i in 0..NUM_FEATURES {
                        grad[i] += err * diff[i] * inv_pairs;
                    }
                }
            }
            for i in 0..NUM_FEATURES {
                let updated = self.weights[i] * (1.0 - L2_DECAY) + LEARNING_RATE * grad[i];
                self.weights[i] = updated.clamp(-MAX_WEIGHT, MAX_WEIGHT);
            }
        }

        self.total_picks += 1;
        self.push_history(PickRecord {
            generation,
            prompt: prompt.to_owned(),
            directive: directive.to_owned(),
            winner: *winners[0],
            score_before,
            rejected: false,
        });
    }

    /// Update preference weights negatively when a user explicitly rejects a candidate.
    pub fn record_reject(
        &mut self,
        rejected: &FeatureVec,
        kept: &[&FeatureVec],
        generation: u32,
        prompt: &str,
        directive: &str,
    ) {
        let score_before = self.score(rejected);
        if !kept.is_empty() {
            let mut grad = [0.0; NUM_FEATURES];
            let inv_n = 1.0 / kept.len() as f64;
            for sibling in kept {
                let mut diff = [0.0; NUM_FEATURES];
                let mut margin = 0.0;
                for i in 0..NUM_FEATURES {
                    let d = sibling.values[i] - rejected.values[i];
                    diff[i] = d;
                    margin += self.weights[i] * d;
                }
                let err = sigmoid(-margin);
                for i in 0..NUM_FEATURES {
                    grad[i] += err * diff[i] * inv_n;
                }
            }
            let lr = LEARNING_RATE * 0.65;
            for i in 0..NUM_FEATURES {
                let updated = self.weights[i] * (1.0 - L2_DECAY * 0.5) + lr * grad[i];
                self.weights[i] = updated.clamp(-MAX_WEIGHT, MAX_WEIGHT);
            }
        }
        self.total_rejects += 1;
        self.push_history(PickRecord {
            generation,
            prompt: prompt.to_owned(),
            directive: directive.to_owned(),
            winner: *rejected,
            score_before,
            rejected: true,
        });
    }

    fn push_history(&mut self, record: PickRecord) {
        self.history.push(record);
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(0..excess);
        }
    }

    /// Total number of feedback signals (picks + rejects).
    #[must_use]
    pub fn total_signals(&self) -> u64 {
        self.total_picks + self.total_rejects
    }

    /// Return the strongest learned preferred traits (descending by magnitude).
    #[must_use]
    pub fn top_preferred(&self, limit: usize) -> Vec<TraitSignal> {
        let mut items: Vec<TraitSignal> = self
            .weights
            .iter()
            .enumerate()
            .filter(|(_, w)| w.abs() >= SIGNAL_THRESHOLD)
            .map(|(i, &w)| {
                let spec = FEATURE_SPECS[i];
                let label = if w >= 0.0 { spec.high } else { spec.low };
                TraitSignal {
                    label,
                    strength: (w.abs() / MAX_WEIGHT).clamp(0.0, 1.0),
                    raw_weight: w,
                }
            })
            .collect();
        items.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        items.truncate(limit);
        items
    }

    /// Return the strongest learned traits to steer away from (opposite poles of `top_preferred`).
    #[must_use]
    pub fn top_avoided(&self, limit: usize) -> Vec<TraitSignal> {
        let mut items: Vec<TraitSignal> = self
            .weights
            .iter()
            .enumerate()
            .filter(|(_, w)| w.abs() >= SIGNAL_THRESHOLD)
            .map(|(i, &w)| {
                let spec = FEATURE_SPECS[i];
                let label = if w >= 0.0 { spec.low } else { spec.high };
                TraitSignal {
                    label,
                    strength: (w.abs() / MAX_WEIGHT).clamp(0.0, 1.0),
                    raw_weight: -w.abs(),
                }
            })
            .collect();
        items.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        items.truncate(limit);
        items
    }

    /// Format a compact natural-language preference brief for LLM prompts.
    #[must_use]
    pub fn prompt_guidance(&self) -> String {
        if self.total_signals() == 0 {
            return String::from("No prior taste picks yet; maximize distinct silhouettes.");
        }
        let prefs = self.top_preferred(5);
        let avoids = self.top_avoided(3);
        let mut out = format!(
            "Learned user taste ({} picks, {} rejects):\n",
            self.total_picks, self.total_rejects
        );
        if !prefs.is_empty() {
            let list: Vec<&str> = prefs.iter().map(|p| p.label).collect();
            out.push_str("- Favor: ");
            out.push_str(&list.join(", "));
            out.push('\n');
        }
        if !avoids.is_empty() {
            let list: Vec<&str> = avoids.iter().map(|p| p.label).collect();
            out.push_str("- Avoid: ");
            out.push_str(&list.join(", "));
            out.push('\n');
        }
        out
    }

    /// Gently nudge taste weights when the user applies a directional steering command.
    pub fn nudge_from_steer(&mut self, steer: &str) {
        let s = steer.to_ascii_lowercase();
        let step = 0.22;
        let mut apply = |idx: usize, delta: f64| {
            self.weights[idx] = (self.weights[idx] + delta).clamp(-MAX_WEIGHT, MAX_WEIGHT);
        };
        if s.contains("wide") || s.contains("broad") {
            apply(0, step);
        }
        if s.contains("sleek") || s.contains("long") {
            apply(1, step);
            apply(2, -step * 0.7);
        }
        if s.contains("tall") || s.contains("spire") {
            apply(2, step);
        }
        if s.contains("chunk") || s.contains("heavy") {
            apply(3, step);
        }
        if s.contains("curv") || s.contains("round") {
            apply(9, step);
        }
        if s.contains("brutal") || s.contains("angular") || s.contains("box") {
            apply(9, -step);
            apply(8, -step * 0.6);
        }
        if s.contains("hollow") || s.contains("cut") {
            apply(6, step);
            apply(7, step);
        }
        if s.contains("metal") || s.contains("chrome") {
            apply(11, step);
            apply(12, -step * 0.6);
        }
        if s.contains("matte") || s.contains("rough") {
            apply(11, -step);
            apply(12, step);
        }
        if s.contains("glow") || s.contains("neon") {
            apply(13, step);
        }
    }

    /// Clear all learned weights and history.
    pub fn reset(&mut self) {
        self.weights = [0.0; NUM_FEATURES];
        self.total_picks = 0;
        self.total_rejects = 0;
        self.history.clear();
    }
}

fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        let z = (-x).exp();
        1.0 / (1.0 + z)
    } else {
        let z = x.exp();
        z / (1.0 + z)
    }
}

const MAX_STASH_ITEMS: usize = 48;

/// A bookmarked Sculta-Pipe blockout saved across sessions for recall, evolution, or crossover.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashedShape {
    pub id: u64,
    pub name: String,
    pub prompt: String,
    pub label: String,
    pub script: String,
    pub stats: SceneStats,
    pub features: FeatureVec,
}

/// Persistent gallery of favorite shapes saved to `stash.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShapeStash {
    pub items: Vec<StashedShape>,
    pub next_id: u64,
}

impl ShapeStash {
    /// Return the default on-disk path for persisted bookmarked shapes.
    #[must_use]
    pub fn default_path() -> PathBuf {
        TasteModel::data_dir().join("stash.json")
    }

    /// Load persisted stashed shapes, returning an empty stash if missing or unreadable.
    #[must_use]
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut stash: Self = serde_json::from_str(&raw).unwrap_or_default();
        let max_existing = stash.items.iter().map(|s| s.id).max().unwrap_or(0);
        if stash.next_id <= max_existing {
            stash.next_id = max_existing + 1;
        }
        stash
    }

    /// Persist the stash to disk as formatted JSON.
    ///
    /// # Errors
    /// Returns an error string if the directory or file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create stash dir {}: {e}", parent.display()))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize stash: {e}"))?;
        fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Bookmark a shape (deduplicating identical scripts) and return its assigned ID.
    pub fn add(
        &mut self,
        prompt: &str,
        label: &str,
        script: String,
        stats: SceneStats,
        features: FeatureVec,
    ) -> u64 {
        if let Some(existing) = self.items.iter().find(|item| item.script == script) {
            return existing.id;
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let name = format!("{prompt} · {label}");
        self.items.push(StashedShape {
            id,
            name,
            prompt: prompt.to_owned(),
            label: label.to_owned(),
            script,
            stats,
            features,
        });
        if self.items.len() > MAX_STASH_ITEMS {
            let excess = self.items.len() - MAX_STASH_ITEMS;
            self.items.drain(0..excess);
        }
        id
    }

    /// Look up a stashed shape by ID.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&StashedShape> {
        self.items.iter().find(|s| s.id == id)
    }

    /// Remove a stashed shape by ID.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|s| s.id != id);
        self.items.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide_stats() -> SceneStats {
        SceneStats {
            part_count: 6,
            faces: 180,
            volume: 2.0,
            size: [6.0, 2.0, 0.8],
            watertight: true,
            ..SceneStats::default()
        }
    }

    fn tall_stats() -> SceneStats {
        SceneStats {
            part_count: 2,
            faces: 48,
            volume: 5.0,
            size: [1.5, 1.5, 5.0],
            watertight: true,
            ..SceneStats::default()
        }
    }

    #[test]
    fn repeated_picks_raise_winner_score_over_loser() {
        let wide = FeatureVec::extract(
            &wide_stats(),
            "hull = box(2,2,0.5) | mat(\"a\", color=(0.8,0.8,0.8), metallic=0.8, roughness=0.2)\nwing_l = box(2,1,0.1)\nwing_r = box(2,1,0.1)",
        );
        let tall = FeatureVec::extract(
            &tall_stats(),
            "tower = box(1,1,5) | mat(\"b\", color=(0.5,0.5,0.5), metallic=0.0, roughness=0.9)",
        );

        let mut model = TasteModel::new();
        for g in 1..=5 {
            model.record_pick(&wide, &[&tall], g, "spaceship", "wide delta");
        }
        assert!(
            model.score(&wide) > model.score(&tall),
            "wide score {} should exceed tall score {}",
            model.score(&wide),
            model.score(&tall)
        );
        assert_eq!(model.total_picks, 5);
        assert!(!model.top_preferred(3).is_empty());
        assert!(model.prompt_guidance().contains("Favor:"));
    }

    #[test]
    fn reject_pushes_score_down_relative_to_kept_siblings() {
        let wide = FeatureVec::extract(
            &wide_stats(),
            "hull = box(2,2,0.5) | mat(\"a\", color=(0.8,0.8,0.8), metallic=0.8, roughness=0.2)",
        );
        let tall = FeatureVec::extract(
            &tall_stats(),
            "tower = box(1,1,5) | mat(\"b\", color=(0.5,0.5,0.5), metallic=0.0, roughness=0.9)",
        );
        let mut model = TasteModel::new();
        model.record_reject(&tall, &[&wide], 1, "spaceship", "tall");
        assert!(model.score(&tall) < model.score(&wide));
        assert_eq!(model.total_rejects, 1);
        assert!(model.history[0].rejected);
    }

    #[test]
    fn profile_name_sanitization_and_migration_work() {
        assert_eq!(
            TasteModel::sanitize_profile_name("  Sci-Fi / Ships! "),
            "sci-fi-ships"
        );
        assert_eq!(TasteModel::sanitize_profile_name("   "), "default");

        let base =
            std::env::temp_dir().join(format!("sculta_grid_prof_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let profiles = base.join("profiles");
        let legacy = base.join("taste.json");

        let mut legacy_model = TasteModel::new();
        legacy_model.total_picks = 42;
        legacy_model.save(&legacy).expect("save legacy");

        let (loaded, target) = TasteModel::load_profile(&profiles, &legacy, "default");
        assert_eq!(loaded.total_picks, 42);
        assert_eq!(target, profiles.join("default.json"));

        let mut custom = TasteModel::new();
        custom.total_picks = 7;
        custom
            .save(&TasteModel::profile_path(&profiles, "Furniture Lab"))
            .expect("save custom");
        let listed = TasteModel::list_profiles(&profiles);
        assert_eq!(
            listed,
            vec!["default".to_owned(), "furniture-lab".to_owned()]
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn shape_stash_round_trips_and_deduplicates() {
        let path = std::env::temp_dir().join(format!(
            "sculta_grid_stash_test_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);

        let mut stash = ShapeStash::default();
        let id1 = stash.add(
            "spaceship",
            "delta",
            "hull = box(1,2,0.5)".to_owned(),
            wide_stats(),
            FeatureVec::default(),
        );
        let id1_dup = stash.add(
            "spaceship",
            "delta",
            "hull = box(1,2,0.5)".to_owned(),
            wide_stats(),
            FeatureVec::default(),
        );
        assert_eq!(id1, id1_dup);
        let id2 = stash.add(
            "mech",
            "heavy",
            "torso = box(2,2,2)".to_owned(),
            tall_stats(),
            FeatureVec::default(),
        );
        assert_ne!(id1, id2);
        stash.save(&path).expect("save stash");

        let mut reloaded = ShapeStash::load_or_default(&path);
        assert_eq!(reloaded.items.len(), 2);
        assert!(reloaded.remove(id1));
        assert_eq!(reloaded.items.len(), 1);
        assert!(reloaded.get(id2).is_some());

        let _ = fs::remove_file(&path);
    }
}
