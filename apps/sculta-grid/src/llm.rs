//! Local LLM client supporting Ollama (`/api/chat`) and OpenAI-compatible
//! endpoints (`/v1/chat/completions`, e.g. oMLX, mlx_lm.server, llama-server, LM Studio),
//! with optional GBNF constrained decoding (`sculta_lang::SPEC_PIPE_GBNF`) and
//! small-model script sanitization + error-driven self-repair.

use crate::taste::TasteModel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";
pub const DEFAULT_LLAMACPP_ENDPOINT: &str = "http://127.0.0.1:8080/v1";
pub const DEFAULT_OMLX_ENDPOINT: &str = "http://127.0.0.1:8000/v1";
const DEFAULT_MODEL: &str = "qwen2.5:3b";
const DETECT_TIMEOUT_SECS: u64 = 2;
const GENERATE_TIMEOUT_SECS: u64 = 90;

/// Wire format used by the configured local LLM server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKind {
    Ollama,
    OpenAiCompat,
}

impl ApiKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::OpenAiCompat => "openai /v1",
        }
    }

    #[must_use]
    pub fn infer_from_endpoint(endpoint: &str) -> Self {
        let lower = endpoint.to_ascii_lowercase();
        if lower.contains("/v1")
            || lower.contains(":8080")
            || lower.contains(":8000")
            || lower.contains(":1234")
        {
            Self::OpenAiCompat
        } else {
            Self::Ollama
        }
    }
}

/// Strategy used to produce Sculta-Pipe scripts for each grid cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationMode {
    /// Instant, deterministic evolutionary Sculta-Pipe synthesis (no LLM required).
    Parametric,
    /// Query a local LLM with the Sculta-Pipe spec, parent script(s), and taste profile.
    LocalLlm,
}

impl GenerationMode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Parametric => "Parametric",
            Self::LocalLlm => "Local LLM",
        }
    }
}

/// Connection & decoding configuration for a local LLM server.
#[derive(Debug, Clone)]
pub struct LlmConfig {
    pub endpoint: String,
    pub model: String,
    pub api_kind: ApiKind,
    pub temperature: f64,
    pub max_repairs: usize,
    pub concurrency: usize,
    /// Send `sculta_lang::SPEC_PIPE_GBNF` in `"grammar"` (supported by `llama-server` / vLLM).
    pub use_gbnf: bool,
    /// When enabled with 2+ models, round-robin cells across models and score picks on the Arena leaderboard.
    pub arena_enabled: bool,
    /// Explicit set of models selected for multi-model Arena runs.
    pub arena_models: Vec<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        let endpoint = std::env::var("SCULTA_LLM_ENDPOINT")
            .unwrap_or_else(|_| DEFAULT_OLLAMA_ENDPOINT.to_owned());
        let api_kind = ApiKind::infer_from_endpoint(&endpoint);
        let model = std::env::var("SCULTA_LLM_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_owned());
        let concurrency = std::env::var("SCULTA_LLM_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(2)
            .clamp(1, 4);
        let use_gbnf = std::env::var("SCULTA_LLM_GBNF")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        Self {
            endpoint,
            model,
            api_kind,
            temperature: 0.72,
            max_repairs: 2,
            concurrency,
            use_gbnf,
            arena_enabled: false,
            arena_models: Vec::new(),
        }
    }
}

impl LlmConfig {
    /// Return the active Arena model pool (at least 2 models required to run Arena).
    #[must_use]
    pub fn active_arena_pool<'a>(&'a self, detected: &'a [String]) -> &'a [String] {
        if self.arena_models.len() >= 2 {
            &self.arena_models
        } else if detected.len() >= 2 {
            detected
        } else {
            &[]
        }
    }

    /// Resolve which model should run for grid slot `index` (returning `Some(model)` when Arena is active).
    #[must_use]
    pub fn arena_model_for_slot(&self, index: usize, detected: &[String]) -> Option<String> {
        if !self.arena_enabled {
            return None;
        }
        let pool = self.active_arena_pool(detected);
        if pool.len() < 2 {
            return None;
        }
        Some(pool[index % pool.len()].clone())
    }
}

/// Persistent per-model Arena metrics across sessions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArenaModelStats {
    pub wins: u64,
    pub losses: u64,
    pub first_pass: u64,
    pub repaired: u64,
    pub fallbacks: u64,
    pub total_ms: f64,
}

impl ArenaModelStats {
    #[must_use]
    pub fn total_runs(&self) -> u64 {
        self.first_pass + self.repaired + self.fallbacks
    }

    #[must_use]
    pub fn avg_ms(&self) -> f64 {
        let n = self.total_runs();
        if n == 0 {
            0.0
        } else {
            self.total_ms / n as f64
        }
    }

    #[must_use]
    pub fn win_rate(&self) -> Option<f64> {
        let total = self.wins + self.losses;
        (total > 0).then(|| self.wins as f64 / total as f64)
    }
}

/// Persistent multi-model Arena leaderboard (`arena.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArenaLedger {
    pub models: BTreeMap<String, ArenaModelStats>,
}

impl ArenaLedger {
    #[must_use]
    pub fn default_path() -> PathBuf {
        TasteModel::data_dir().join("arena.json")
    }

    #[must_use]
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Persist the Arena ledger as formatted JSON.
    ///
    /// # Errors
    /// Returns an error string if the directory or file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create arena dir {}: {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("serialize arena ledger: {e}"))?;
        fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Record a completed LLM cell generation outcome for `model`.
    pub fn record_run(&mut self, model: &str, outcome: ArenaRunOutcome, elapsed_ms: f64) {
        let entry = self.models.entry(model.to_owned()).or_default();
        match outcome {
            ArenaRunOutcome::FirstPass => entry.first_pass += 1,
            ArenaRunOutcome::Repaired => entry.repaired += 1,
            ArenaRunOutcome::Fallback => entry.fallbacks += 1,
        }
        entry.total_ms += elapsed_ms;
    }

    /// Record a user pick matchup between winning model(s) and losing sibling model(s).
    /// Only counts cross-model comparisons (when at least one loser came from a different model).
    pub fn record_matchup(&mut self, winners: &[&str], losers: &[&str]) {
        if winners.is_empty() || losers.is_empty() {
            return;
        }
        for &w in winners {
            let distinct_losers = losers.iter().filter(|&&l| l != w).count();
            if distinct_losers > 0 {
                self.models.entry(w.to_owned()).or_default().wins += 1;
            }
        }
        for &l in losers {
            let distinct_winners = winners.iter().filter(|&&w| w != l).count();
            if distinct_winners > 0 {
                self.models.entry(l.to_owned()).or_default().losses += 1;
            }
        }
    }

    /// Models ranked by win rate descending, then wins descending, then lowest avg latency.
    #[must_use]
    pub fn ranked(&self) -> Vec<(&str, &ArenaModelStats)> {
        let mut rows: Vec<(&str, &ArenaModelStats)> =
            self.models.iter().map(|(k, v)| (k.as_str(), v)).collect();
        rows.sort_by(|(_, a), (_, b)| {
            b.win_rate()
                .unwrap_or(-1.0)
                .total_cmp(&a.win_rate().unwrap_or(-1.0))
                .then_with(|| b.wins.cmp(&a.wins))
                .then_with(|| a.avg_ms().total_cmp(&b.avg_ms()))
        });
        rows
    }

    pub fn reset(&mut self) {
        self.models.clear();
    }
}

/// Outcome category for one local LLM generation attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaRunOutcome {
    FirstPass,
    Repaired,
    Fallback,
}

/// Running telemetry for local LLM jobs in the current session.
#[derive(Debug, Clone, Default)]
pub struct LlmStats {
    pub ok_first_pass: u64,
    pub repaired: u64,
    pub fallbacks: u64,
    pub total_ms: f64,
    pub last_error: Option<String>,
}

impl LlmStats {
    #[must_use]
    pub fn total_attempts(&self) -> u64 {
        self.ok_first_pass + self.repaired + self.fallbacks
    }

    #[must_use]
    pub fn avg_ms(&self) -> f64 {
        let n = self.total_attempts();
        if n == 0 {
            0.0
        } else {
            self.total_ms / n as f64
        }
    }
}

/// Orthogonal variation directives assigned across cells in a generation so a local LLM
/// explores distinct silhouettes rather than repeating one design.
pub const VARIATION_DIRECTIVES: &[&str] = &[
    "tight refinement of winning proportions",
    "sleek swept-back high-speed silhouette",
    "wide heavy armored silhouette",
    "twin-boom split layout with central bay",
    "compact agile vertical-fin profile",
    "long elongated fuselage with forward mass",
    "angular stealth faceted wedge geometry",
    "cylindrical industrial utilitarian frame",
    "minimalist bold monolithic blockout",
    "asymmetric sensor pod and wing offset",
    "elevated dorsal ridge and twin pylons",
    "low-slung wide-stance flared geometry",
    "ringed or shrouded propulsion accent",
    "multi-tiered stepped silhouette with vents",
    "forward-swept aggressive proportions",
    "open skeletal truss with dark inner core",
];

/// Pick a deterministic directive for slot `index` in a generation.
#[must_use]
pub fn directive_for(index: usize, generation: u32, has_parent: bool) -> &'static str {
    if index == 0 && has_parent {
        return VARIATION_DIRECTIVES[0];
    }
    let pool = &VARIATION_DIRECTIVES[1..];
    let offset = (generation as usize).wrapping_mul(5);
    pool[(index + offset) % pool.len()]
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    models: Vec<OllamaModelEntry>,
}

#[derive(Deserialize)]
struct OllamaModelEntry {
    name: String,
}

#[derive(Deserialize)]
struct OpenAiModelsResponse {
    data: Vec<OpenAiModelEntry>,
}

#[derive(Deserialize)]
struct OpenAiModelEntry {
    id: String,
}

#[derive(Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Serialize)]
struct OllamaChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    stream: bool,
    options: OllamaOptions,
}

#[derive(Serialize)]
struct OllamaOptions {
    temperature: f64,
    seed: i64,
    num_predict: i32,
    repeat_penalty: f64,
}

#[derive(Deserialize)]
struct OllamaStreamChunk {
    #[serde(default)]
    message: Option<OllamaChatMessage>,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct OllamaChatMessage {
    #[serde(default)]
    content: String,
}

#[derive(Serialize)]
struct OpenAiChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    temperature: f64,
    seed: i64,
    max_tokens: i32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    grammar: Option<&'static str>,
}

#[derive(Deserialize)]
struct OpenAiStreamChunk {
    #[serde(default)]
    choices: Vec<OpenAiStreamChoice>,
}

#[derive(Deserialize)]
struct OpenAiStreamChoice {
    #[serde(default)]
    delta: Option<OpenAiDelta>,
    #[serde(default)]
    message: Option<OllamaChatMessage>,
}

#[derive(Deserialize)]
struct OpenAiDelta {
    #[serde(default)]
    content: Option<String>,
}

fn build_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build();
    config.into()
}

/// Probe either Ollama (`/api/tags`) or OpenAI-compatible (`/v1/models`) for available models.
///
/// # Errors
/// Returns an error string if the server is unreachable or returns invalid JSON.
pub fn detect_models(endpoint: &str, api_kind: ApiKind) -> Result<Vec<String>, String> {
    let base = endpoint.trim_end_matches('/');
    let agent = build_agent(DETECT_TIMEOUT_SECS);
    match api_kind {
        ApiKind::Ollama => {
            let url = format!("{base}/api/tags");
            let mut resp = agent
                .get(&url)
                .call()
                .map_err(|e| format!("probe {url}: {e}"))?;
            let parsed: OllamaTagsResponse = resp
                .body_mut()
                .read_json()
                .map_err(|e| format!("parse {url}: {e}"))?;
            Ok(parsed.models.into_iter().map(|m| m.name).collect())
        }
        ApiKind::OpenAiCompat => {
            let url = if base.ends_with("/v1") {
                format!("{base}/models")
            } else {
                format!("{base}/v1/models")
            };
            let mut resp = agent
                .get(&url)
                .call()
                .map_err(|e| format!("probe {url}: {e}"))?;
            let parsed: OpenAiModelsResponse = resp
                .body_mut()
                .read_json()
                .map_err(|e| format!("parse {url}: {e}"))?;
            Ok(parsed.data.into_iter().map(|m| m.id).collect())
        }
    }
}

/// Request a Sculta-Pipe script for one variation cell, supporting single-parent evolution
/// or multi-parent crossover (`parents.len() >= 2`).
///
/// # Errors
/// Returns an error string if the HTTP call fails or returns an empty response.
#[allow(dead_code)]
pub fn generate_script(
    cfg: &LlmConfig,
    prompt: &str,
    directive: &str,
    parents: &[String],
    anchor_script: Option<&str>,
    taste: &TasteModel,
    seed: u64,
) -> Result<String, String> {
    generate_script_streaming(
        cfg,
        prompt,
        directive,
        parents,
        anchor_script,
        taste,
        seed,
        &mut |_| {},
    )
}

/// Streaming variant of [`generate_script`], invoking `on_chunk` as token deltas arrive.
///
/// # Errors
/// Returns an error string if the HTTP call fails or returns an empty response.
#[allow(clippy::too_many_arguments)]
pub fn generate_script_streaming(
    cfg: &LlmConfig,
    prompt: &str,
    directive: &str,
    parents: &[String],
    anchor_script: Option<&str>,
    taste: &TasteModel,
    seed: u64,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let system = format!(
        "You are a 3D CAD concept modeler writing valid Sculta-Pipe scripts.\n\
         Output ONLY raw Sculta-Pipe assignments (5 to 10 named parts). No markdown fences, no prose.\n\
         Rules:\n\
         - Use `#` for comments (never `//`).\n\
         - Prefer `box(sx,sy,sz, at=(x,y,z), rot=(rx,ry,rz))`, `cyl(r,h, segs=10, axis=x|y|z, at=(x,y,z))`, `cone(r0,r1,h, segs=10, axis=y, at=(x,y,z))` (`r0` is +Y front, `r1` is -Y rear), `sphere(r, segs=12, rings=8, at=(x,y,z))`, `torus(R,r, segs=20, at=(x,y,z))`.\n\
         - If using `extrude2d([(x,y),...], z0, z1)`, always give at least 3 non-collinear points.\n\
         - Attach a material to every part with `| mat(\"name\", color=(r,g,b), metallic=0.4, roughness=0.4)`.\n\
         - Keep parts watertight, centered near (0,0,0), 2 to 6 units wide, Z-up, nose facing +Y.\n\
         {}\n\
         Valid example:\n\
         hull = box(0.9, 3.6, 0.55) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
         nose = cone(0.04, 0.45, 1.5, segs=8, axis=y, at=(0,2.5,0)) | mat(\"accent\", color=(0.82,0.30,0.16), metallic=0.2, roughness=0.45)\n\
         wing_r = extrude2d([(0.4,0.4),(2.4,-1.2),(0.4,-1.5)], -0.06, 0.06) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
         wing_l = extrude2d([(-0.4,0.4),(-0.4,-1.5),(-2.4,-1.2)], -0.06, 0.06) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
         canopy = box(0.44, 1.0, 0.34, at=(0,0.4,0.36)) | mat(\"glass\", color=(0.12,0.18,0.26), metallic=0.8, roughness=0.12)\n\
         eng_0 = cyl(0.24, 0.5, segs=10, axis=y, at=(0,-1.95,0)) | mat(\"dark\", color=(0.18,0.20,0.24), metallic=0.7, roughness=0.4)\n\
         glow_0 = cyl(0.18, 0.12, segs=10, axis=y, at=(0,-2.22,0)) | mat(\"eng\", color=(0.3,0.8,1.0), emissive=(0.5,1.8,3.0))",
        sculta_lang::SPEC_PIPE
    );

    let mut user = format!(
        "Subject: {prompt}\n\
         Variation direction: {directive}\n\
         {}\n",
        taste.prompt_guidance()
    );
    if parents.len() >= 2 {
        user.push_str(
            "CROSSOVER: Blend the best silhouette, proportions, and materials from these pinned parents along the variation direction:\n",
        );
        for (i, p) in parents.iter().take(3).enumerate() {
            user.push_str(&format!("# Parent {}\n{p}\n", i + 1));
        }
    } else if let Some(parent) = parents.first() {
        user.push_str(
            "EVOLVE from this winning parent script. Keep what works, shift proportions and details along the variation direction:\n",
        );
        user.push_str(parent);
        user.push('\n');
    } else if let Some(anchor) = anchor_script {
        user.push_str(
            "Start from this structural sketch and remix it strongly along the variation direction (change proportions, silhouette, part layout, and palette):\n",
        );
        user.push_str(anchor);
        user.push('\n');
    } else {
        user.push_str("Write 6 to 9 valid Sculta-Pipe part lines now:\n");
    }

    let messages = [
        ChatMessage {
            role: "system",
            content: system,
        },
        ChatMessage {
            role: "user",
            content: user,
        },
    ];
    let raw = call_chat_streaming(cfg, &messages, seed, on_chunk)?;
    Ok(extract_script(&raw))
}

/// Ask the local LLM to repair a Sculta-Pipe script given Sculta's exact error message.
///
/// # Errors
/// Returns an error string if the HTTP call fails or returns an empty response.
#[allow(dead_code)]
pub fn repair_script(
    cfg: &LlmConfig,
    broken_script: &str,
    error_message: &str,
    seed: u64,
) -> Result<String, String> {
    repair_script_streaming(cfg, broken_script, error_message, seed, &mut |_| {})
}

/// Streaming variant of [`repair_script`], invoking `on_chunk` as token deltas arrive.
///
/// # Errors
/// Returns an error string if the HTTP call fails or returns an empty response.
pub fn repair_script_streaming(
    cfg: &LlmConfig,
    broken_script: &str,
    error_message: &str,
    seed: u64,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let messages = [
        ChatMessage {
            role: "system",
            content: format!(
                "Fix the Sculta-Pipe script so it evaluates cleanly and watertightly.\n\
                 Output ONLY raw Sculta-Pipe lines, no markdown fences, no commentary. Use `#` for comments.\n\
                 If `extrude2d` has <3 points or fails, replace it with a `box(...)` or a valid 3+ point polygon.\n\
                 {}",
                sculta_lang::SPEC_PIPE
            ),
        },
        ChatMessage {
            role: "user",
            content: format!(
                "Sculta error:\n{error_message}\n\nBroken script:\n{broken_script}\n\nReturn the fixed script:"
            ),
        },
    ];
    let raw = call_chat_streaming(cfg, &messages, seed, on_chunk)?;
    Ok(extract_script(&raw))
}

fn call_chat_streaming(
    cfg: &LlmConfig,
    messages: &[ChatMessage],
    seed: u64,
    on_chunk: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let agent = build_agent(GENERATE_TIMEOUT_SECS);
    let base = cfg.endpoint.trim_end_matches('/');
    let seed_i64 = (seed & (i64::MAX as u64)) as i64;
    let mut full = String::new();

    match cfg.api_kind {
        ApiKind::Ollama => {
            let url = format!("{base}/api/chat");
            let body = OllamaChatRequest {
                model: &cfg.model,
                messages,
                stream: true,
                options: OllamaOptions {
                    temperature: cfg.temperature,
                    seed: seed_i64,
                    num_predict: 420,
                    repeat_penalty: 1.15,
                },
            };
            let resp = agent
                .post(&url)
                .send_json(&body)
                .map_err(|e| format!("ollama request failed: {e}"))?;
            let reader = BufReader::new(resp.into_body().into_reader());
            for line in reader.lines() {
                let line = line.map_err(|e| format!("ollama stream read failed: {e}"))?;
                if let Some((delta, done)) = parse_ollama_stream_line(&line) {
                    if !delta.is_empty() {
                        full.push_str(&delta);
                        on_chunk(&delta);
                    }
                    if done {
                        break;
                    }
                }
            }
        }
        ApiKind::OpenAiCompat => {
            let url = if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            };
            let body = OpenAiChatRequest {
                model: &cfg.model,
                messages,
                temperature: cfg.temperature,
                seed: seed_i64,
                max_tokens: 420,
                stream: true,
                grammar: cfg.use_gbnf.then_some(sculta_lang::SPEC_PIPE_GBNF),
            };
            let resp = agent
                .post(&url)
                .send_json(&body)
                .map_err(|e| format!("llm request failed: {e}"))?;
            let reader = BufReader::new(resp.into_body().into_reader());
            for line in reader.lines() {
                let line = line.map_err(|e| format!("llm stream read failed: {e}"))?;
                if let Some((delta, done)) = parse_openai_sse_line(&line) {
                    if !delta.is_empty() {
                        full.push_str(&delta);
                        on_chunk(&delta);
                    }
                    if done {
                        break;
                    }
                }
            }
        }
    }

    if full.trim().is_empty() {
        return Err("local LLM returned an empty response".to_owned());
    }
    Ok(full)
}

/// Parse one NDJSON line from Ollama `/api/chat` (`stream: true`).
#[must_use]
pub fn parse_ollama_stream_line(line: &str) -> Option<(String, bool)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chunk: OllamaStreamChunk = serde_json::from_str(trimmed).ok()?;
    let delta = chunk.message.map(|m| m.content).unwrap_or_default();
    Some((delta, chunk.done))
}

/// Parse one SSE `data: ...` line (or single non-streaming JSON fallback) from OpenAI `/v1/chat/completions`.
#[must_use]
pub fn parse_openai_sse_line(line: &str) -> Option<(String, bool)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return None;
    }
    let payload = trimmed.strip_prefix("data:").map_or(trimmed, str::trim);
    if payload == "[DONE]" {
        return Some((String::new(), true));
    }
    let chunk: OpenAiStreamChunk = serde_json::from_str(payload).ok()?;
    let choice = chunk.choices.into_iter().next()?;
    let delta = choice
        .delta
        .and_then(|d| d.content)
        .or_else(|| choice.message.map(|m| m.content))
        .unwrap_or_default();
    Some((delta, false))
}

/// Sanitize raw LLM output into clean Sculta-Pipe source:
/// strips markdown fences, converts `//` comments to `#`, filters surrounding prose,
/// and drops a trailing truncated line if token output cut off mid-expression.
#[must_use]
pub fn extract_script(raw: &str) -> String {
    let trimmed = raw.trim();
    let body = if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let body_start = after.find('\n').map_or(0, |i| i + 1);
        let rest = &after[body_start..];
        if let Some(end) = rest.find("```") {
            rest[..end].trim()
        } else {
            rest.trim()
        }
    } else {
        trimmed
    };

    let mut lines: Vec<String> = Vec::new();
    let mut started = false;
    for raw_line in body.lines() {
        let t = raw_line.trim();
        if t.is_empty() {
            if started {
                lines.push(String::new());
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("//") {
            lines.push(format!("#{}", rest));
            continue;
        }
        if t.starts_with('#') {
            lines.push(t.to_owned());
            continue;
        }
        let looks_like_code = t.starts_with('|')
            || t.starts_with("def ")
            || t.starts_with("units(")
            || t.starts_with("del(")
            || looks_like_assignment(t);
        if looks_like_code {
            started = true;
            // Strip inline `//` comments if not inside quotes.
            lines.push(strip_inline_slashes(t));
        } else if started {
            // Stop once trailing prose begins after code.
            break;
        }
    }

    // Drop trailing truncated line caused by hitting `num_predict` / `max_tokens`.
    while let Some(last) = lines.last() {
        let lt = last.trim();
        if lt.is_empty() {
            lines.pop();
            continue;
        }
        if !lt.starts_with('#') && is_truncated_line(lt) {
            lines.pop();
            continue;
        }
        break;
    }

    if lines.is_empty() {
        body.to_owned()
    } else {
        lines.join("\n").trim().to_owned()
    }
}

fn looks_like_assignment(line: &str) -> bool {
    let Some((lhs, _)) = line.split_once('=') else {
        return false;
    };
    let ident = lhs.trim();
    !ident.is_empty()
        && ident
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !ident.as_bytes()[0].is_ascii_digit()
}

fn strip_inline_slashes(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut in_quote = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_quote = !in_quote;
        } else if !in_quote && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            return line[..i].trim_end().to_owned();
        }
        i += 1;
    }
    line.to_owned()
}

fn is_truncated_line(line: &str) -> bool {
    let mut parens = 0i32;
    let mut brackets = 0i32;
    let mut in_quote = false;
    for b in line.bytes() {
        match b {
            b'"' => in_quote = !in_quote,
            b'(' if !in_quote => parens += 1,
            b')' if !in_quote => parens -= 1,
            b'[' if !in_quote => brackets += 1,
            b']' if !in_quote => brackets -= 1,
            _ => {}
        }
    }
    in_quote || parens != 0 || brackets != 0 || line.ends_with('|') || line.ends_with('=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_fenced_script() {
        let raw = "Here it is:\n```sculta\nhull = box(1, 2, 0.5)\n```\nDone.";
        assert_eq!(extract_script(raw), "hull = box(1, 2, 0.5)");
    }

    #[test]
    fn leaves_plain_script_intact() {
        let raw = "  hull = box(1, 2, 0.5)\nwing = box(3, 1, 0.1)  ";
        assert_eq!(
            extract_script(raw),
            "hull = box(1, 2, 0.5)\nwing = box(3, 1, 0.1)"
        );
    }

    #[test]
    fn converts_slash_comments_and_drops_truncated_tail() {
        let raw = "Sure!\n// Ship hull\nhull = box(1, 2, 0.5)\nwing = box(2, 1, 0.1) | mat(\"a\", color=(0.5,";
        assert_eq!(extract_script(raw), "# Ship hull\nhull = box(1, 2, 0.5)");
    }

    #[test]
    fn parses_ollama_ndjson_and_openai_sse_stream_lines() {
        assert_eq!(
            parse_ollama_stream_line(r#"{"message":{"content":"hull = "},"done":false}"#),
            Some(("hull = ".to_owned(), false))
        );
        assert_eq!(
            parse_ollama_stream_line(r#"{"message":{"content":""},"done":true}"#),
            Some((String::new(), true))
        );
        assert_eq!(
            parse_openai_sse_line(r#"data: {"choices":[{"delta":{"content":"box(1,2,3)"}}]}"#),
            Some(("box(1,2,3)".to_owned(), false))
        );
        assert_eq!(
            parse_openai_sse_line("data: [DONE]"),
            Some((String::new(), true))
        );
    }

    #[test]
    fn arena_ledger_ranks_models_from_cross_model_matchups() {
        let mut ledger = ArenaLedger::default();
        ledger.record_run("model-a", ArenaRunOutcome::FirstPass, 4200.0);
        ledger.record_run("model-b", ArenaRunOutcome::Repaired, 7800.0);
        ledger.record_matchup(&["model-a"], &["model-b", "model-a"]);
        ledger.record_matchup(&["model-a"], &["model-b"]);
        let ranked = ledger.ranked();
        assert_eq!(ranked[0].0, "model-a");
        assert_eq!(ranked[0].1.wins, 2);
        assert_eq!(ranked[1].0, "model-b");
        assert_eq!(ranked[1].1.losses, 2);
    }

    #[test]
    #[ignore = "requires a running local Ollama instance with qwen2.5:3b"]
    fn live_ollama_e2e_generates_valid_watertight_sculta() {
        let cfg = LlmConfig::default();
        let taste = TasteModel::new();
        let anchor = "hull = box(0.9, 3.6, 0.55) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
                      nose = cone(0.04, 0.45, 1.5, segs=8, axis=y, at=(0,2.5,0)) | mat(\"acc\", color=(0.8,0.3,0.15), metallic=0.2, roughness=0.45)\n\
                      wing_r = box(1.8, 1.1, 0.12, at=(1.3,-0.6,0)) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
                      wing_l = box(1.8, 1.1, 0.12, at=(-1.3,-0.6,0)) | mat(\"hull\", color=(0.86,0.88,0.92), metallic=0.25, roughness=0.4)\n\
                      canopy = box(0.42, 1.0, 0.32, at=(0,0.4,0.38)) | mat(\"glass\", color=(0.12,0.18,0.26), metallic=0.8, roughness=0.12)";
        let mut chunks = 0usize;
        let mut script = generate_script_streaming(
            &cfg,
            "spaceship",
            "wide heavy armored silhouette",
            &[],
            Some(anchor),
            &taste,
            42,
            &mut |_| chunks += 1,
        )
        .expect("ollama generate_script_streaming failed");
        assert!(
            chunks > 1,
            "expected multiple streaming chunks, got {chunks}"
        );
        let mut last_err = None;
        for attempt in 0..=cfg.max_repairs {
            let mut scene = sculta_core::Scene::new();
            scene.strict_manifold = true;
            match sculta_lang::eval_script(&mut scene, sculta_lang::Dialect::Pipe, &script) {
                Ok(obs) if !scene.part_names().is_empty() => {
                    eprintln!(
                        "live Ollama streaming OK on attempt {attempt} ({chunks} chunks): {} parts ({:.1}ms)\n{script}",
                        scene.part_names().len(),
                        obs.elapsed_ms
                    );
                    return;
                }
                Ok(_) => last_err = Some("empty scene".to_owned()),
                Err(e) => {
                    eprintln!("attempt {attempt} failed: {e}\n{script}");
                    last_err = Some(e.clone());
                    if attempt < cfg.max_repairs {
                        script = repair_script_streaming(
                            &cfg,
                            &script,
                            &e,
                            100 + attempt as u64,
                            &mut |_| {},
                        )
                        .expect("repair call failed");
                    }
                }
            }
        }
        panic!("live Ollama failed after repairs: {last_err:?}");
    }
}
