//! Instant, deterministic evolutionary Sculta-Pipe generator for rapid 3D blockouts.
//!
//! Produces genuinely varied, watertight, multi-part silhouettes with PBR materials across
//! multiple archetypes (spaceship, mech, drone, vehicle, building, furniture, weapon, abstract),
//! and uses learned [`TasteModel`] scores plus pairwise diversity to evolve each generation.

use crate::taste::{FeatureVec, NUM_FEATURES, TasteModel};
use std::fmt::Write as _;

const CANDIDATE_MULTIPLIER: usize = 5;
const DIVERSITY_WEIGHT: f64 = 0.45;

/// Broad silhouette family inferred from the user's prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Archetype {
    Spaceship,
    Mech,
    Drone,
    Vehicle,
    Building,
    Furniture,
    Weapon,
    Helmet,
    Gadget,
    Vessel,
    Crystal,
    Kitbash,
}

impl Archetype {
    /// Infer an archetype from free-form prompt keywords.
    #[must_use]
    pub fn from_prompt(prompt: &str) -> Self {
        let p = prompt.to_ascii_lowercase();
        if p.contains("ship")
            || p.contains("fighter")
            || p.contains("cruiser")
            || p.contains("rocket")
            || p.contains("shuttle")
            || p.contains("star")
            || p.contains("space")
            || p.contains("jet")
            || p.contains("plane")
            || p.contains("aircraft")
            || p.contains("glider")
        {
            Self::Spaceship
        } else if p.contains("helmet")
            || p.contains("mask")
            || p.contains("visor")
            || p.contains("headgear")
            || p.contains("armor")
            || p.contains("crown")
        {
            Self::Helmet
        } else if p.contains("mech")
            || p.contains("robot")
            || p.contains("bot")
            || p.contains("walker")
            || p.contains("gundam")
            || p.contains("android")
            || p.contains("exosuit")
        {
            Self::Mech
        } else if p.contains("drone")
            || p.contains("quad")
            || p.contains("heli")
            || p.contains("probe")
            || p.contains("satellite")
            || p.contains("ufo")
        {
            Self::Drone
        } else if p.contains("car")
            || p.contains("rover")
            || p.contains("tank")
            || p.contains("truck")
            || p.contains("bike")
            || p.contains("speeder")
            || p.contains("vehicle")
            || p.contains("buggy")
        {
            Self::Vehicle
        } else if p.contains("synth")
            || p.contains("camera")
            || p.contains("speaker")
            || p.contains("radio")
            || p.contains("console")
            || p.contains("controller")
            || p.contains("gadget")
            || p.contains("deck")
            || p.contains("recorder")
            || p.contains("device")
            || p.contains("turntable")
        {
            Self::Gadget
        } else if p.contains("vase")
            || p.contains("bottle")
            || p.contains("cup")
            || p.contains("mug")
            || p.contains("bowl")
            || p.contains("pot")
            || p.contains("chalice")
            || p.contains("vessel")
            || p.contains("jar")
            || p.contains("flask")
        {
            Self::Vessel
        } else if p.contains("crystal")
            || p.contains("tree")
            || p.contains("plant")
            || p.contains("coral")
            || p.contains("rock")
            || p.contains("gem")
            || p.contains("cactus")
            || p.contains("bonsai")
        {
            Self::Crystal
        } else if p.contains("tower")
            || p.contains("building")
            || p.contains("house")
            || p.contains("citadel")
            || p.contains("temple")
            || p.contains("castle")
            || p.contains("outpost")
            || p.contains("bunker")
            || p.contains("monument")
        {
            Self::Building
        } else if p.contains("chair")
            || p.contains("table")
            || p.contains("desk")
            || p.contains("stool")
            || p.contains("lamp")
            || p.contains("shelf")
            || p.contains("sofa")
            || p.contains("bench")
        {
            Self::Furniture
        } else if p.contains("rifle")
            || p.contains("gun")
            || p.contains("blaster")
            || p.contains("pistol")
            || p.contains("cannon")
            || p.contains("sword")
            || p.contains("blade")
        {
            Self::Weapon
        } else {
            Self::Kitbash
        }
    }
}

/// Semantic modifiers parsed from free-form prompt keywords to steer both
/// initial genomes and the open-ended parametric kitbasher.
#[derive(Debug, Clone, Copy, Default)]
struct PromptHints {
    tall: bool,
    wide: bool,
    long: bool,
    curved: bool,
    angular: bool,
    ring: bool,
    winged: bool,
    legged: bool,
    hollow: bool,
    glow: bool,
    palette_idx: Option<usize>,
}

impl PromptHints {
    fn parse(prompt: &str) -> Self {
        let p = prompt.to_ascii_lowercase();
        let palette_idx = if p.contains("white") || p.contains("ceramic") || p.contains("nasa") {
            Some(0)
        } else if p.contains("black")
            || p.contains("dark")
            || p.contains("stealth")
            || p.contains("obsidian")
        {
            Some(1)
        } else if p.contains("blue") || p.contains("cobalt") || p.contains("cyan") {
            Some(2)
        } else if p.contains("gold")
            || p.contains("yellow")
            || p.contains("ochre")
            || p.contains("amber")
        {
            Some(3)
        } else if p.contains("green")
            || p.contains("olive")
            || p.contains("military")
            || p.contains("forest")
        {
            Some(4)
        } else if p.contains("red") || p.contains("crimson") || p.contains("scarlet") {
            Some(5)
        } else if p.contains("silver")
            || p.contains("titanium")
            || p.contains("chrome")
            || p.contains("metal")
        {
            Some(6)
        } else if p.contains("sand")
            || p.contains("tan")
            || p.contains("desert")
            || p.contains("concrete")
            || p.contains("stone")
        {
            Some(7)
        } else {
            None
        };
        Self {
            tall: p.contains("tall")
                || p.contains("slender")
                || p.contains("spire")
                || p.contains("obelisk"),
            wide: p.contains("wide")
                || p.contains("broad")
                || p.contains("flat")
                || p.contains("low")
                || p.contains("heavy"),
            long: p.contains("long") || p.contains("sleek") || p.contains("stretched"),
            curved: p.contains("round")
                || p.contains("curved")
                || p.contains("organic")
                || p.contains("pod")
                || p.contains("dome")
                || p.contains("sphere"),
            angular: p.contains("boxy")
                || p.contains("brutalist")
                || p.contains("angular")
                || p.contains("blocky")
                || p.contains("faceted"),
            ring: p.contains("ring")
                || p.contains("halo")
                || p.contains("portal")
                || p.contains("torus")
                || p.contains("gate"),
            winged: p.contains("wing")
                || p.contains("fin")
                || p.contains("blade")
                || p.contains("sail"),
            legged: p.contains("leg")
                || p.contains("tripod")
                || p.contains("stand")
                || p.contains("walker"),
            hollow: p.contains("hollow")
                || p.contains("arch")
                || p.contains("frame")
                || p.contains("cut")
                || p.contains("window"),
            glow: p.contains("glow")
                || p.contains("neon")
                || p.contains("cyber")
                || p.contains("sci-fi")
                || p.contains("core")
                || p.contains("reactor"),
            palette_idx,
        }
    }

    fn apply_to_genome(self, g: &mut Genome) {
        if self.tall {
            g.genes[2] = g.genes[2].max(0.75);
            g.genes[9] = g.genes[9].max(0.65);
        }
        if self.wide {
            g.genes[1] = g.genes[1].max(0.72);
            g.genes[4] = g.genes[4].max(0.72);
            g.genes[2] = g.genes[2].min(0.45);
        }
        if self.long {
            g.genes[0] = g.genes[0].max(0.75);
        }
        if self.curved {
            g.genes[7] = 0.55 + g.genes[7] * 0.45;
        } else if self.angular {
            g.genes[7] *= 0.4;
        }
        if self.hollow {
            g.genes[14] = g.genes[14].max(0.76);
        }
        if let Some(idx) = self.palette_idx {
            g.genes[15] = (idx as f64 + 0.5) / PALETTES.len() as f64;
        }
    }
}

/// Curated industrial PBR color palette (hull, accent, dark frame, canopy, emissive).
#[derive(Debug, Clone, Copy)]
struct Palette {
    name: &'static str,
    primary: (f64, f64, f64),
    accent: (f64, f64, f64),
    dark: (f64, f64, f64),
    glass: (f64, f64, f64),
    emissive: (f64, f64, f64),
}

const PALETTES: &[Palette] = &[
    Palette {
        name: "ceramic",
        primary: (0.87, 0.88, 0.90),
        accent: (0.86, 0.31, 0.14),
        dark: (0.20, 0.22, 0.26),
        glass: (0.10, 0.18, 0.28),
        emissive: (0.4, 1.9, 3.2),
    },
    Palette {
        name: "stealth",
        primary: (0.23, 0.25, 0.29),
        accent: (0.92, 0.62, 0.12),
        dark: (0.12, 0.13, 0.16),
        glass: (0.24, 0.16, 0.08),
        emissive: (2.8, 1.4, 0.3),
    },
    Palette {
        name: "cobalt",
        primary: (0.76, 0.81, 0.88),
        accent: (0.16, 0.42, 0.78),
        dark: (0.16, 0.19, 0.24),
        glass: (0.08, 0.22, 0.30),
        emissive: (0.3, 2.2, 2.8),
    },
    Palette {
        name: "ochre",
        primary: (0.82, 0.66, 0.34),
        accent: (0.30, 0.32, 0.30),
        dark: (0.18, 0.17, 0.15),
        glass: (0.10, 0.16, 0.18),
        emissive: (0.6, 2.4, 1.5),
    },
    Palette {
        name: "olive",
        primary: (0.42, 0.47, 0.36),
        accent: (0.78, 0.72, 0.56),
        dark: (0.19, 0.20, 0.18),
        glass: (0.12, 0.18, 0.16),
        emissive: (2.4, 0.9, 0.2),
    },
    Palette {
        name: "crimson",
        primary: (0.78, 0.19, 0.18),
        accent: (0.92, 0.91, 0.88),
        dark: (0.16, 0.16, 0.18),
        glass: (0.09, 0.11, 0.16),
        emissive: (1.2, 2.0, 3.2),
    },
    Palette {
        name: "titanium",
        primary: (0.60, 0.64, 0.70),
        accent: (0.20, 0.72, 0.62),
        dark: (0.22, 0.24, 0.28),
        glass: (0.08, 0.14, 0.20),
        emissive: (0.4, 2.6, 2.0),
    },
    Palette {
        name: "sand",
        primary: (0.84, 0.79, 0.71),
        accent: (0.64, 0.28, 0.22),
        dark: (0.26, 0.24, 0.23),
        glass: (0.14, 0.18, 0.22),
        emissive: (2.6, 1.2, 0.4),
    },
];

/// Mutation magnitude preset controlling exploration vs exploitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationTemp {
    Tight,
    Balanced,
    Wild,
}

impl MutationTemp {
    #[must_use]
    pub fn sigma(self) -> f64 {
        match self {
            Self::Tight => 0.10,
            Self::Balanced => 0.22,
            Self::Wild => 0.40,
        }
    }

    #[must_use]
    pub fn llm_temp(self) -> f64 {
        match self {
            Self::Tight => 0.45,
            Self::Balanced => 0.75,
            Self::Wild => 1.05,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Tight => "Tight",
            Self::Balanced => "Balanced",
            Self::Wild => "Wild",
        }
    }
}

/// Parametric chromosome spanning `[0.0, 1.0]` normalized genes.
#[derive(Debug, Clone, Copy)]
pub struct Genome {
    pub archetype: Archetype,
    /// `[length, width, height, taper, wing_span, wing_sweep, wing_style, hull_style,
    ///   engine_count, fin_height, canopy_pos, pod_style, metallic, roughness, detail, palette]`
    pub genes: [f64; 16],
}

impl Genome {
    /// Sample a fresh, diverse genome using `rng`.
    #[must_use]
    pub fn random(archetype: Archetype, rng: &mut Rng) -> Self {
        let mut genes = [0.0; 16];
        for g in &mut genes {
            *g = rng.unit();
        }
        Self { archetype, genes }
    }

    /// Create a mutated offspring around `self` with Gaussian-like perturbation `sigma`.
    #[must_use]
    pub fn mutate(&self, sigma: f64, rng: &mut Rng) -> Self {
        let mut next = *self;
        for g in &mut next.genes {
            // Subtle probability of a larger jump to escape local optima.
            let step = if rng.unit() < 0.08 {
                sigma * 2.2
            } else {
                sigma
            };
            let delta = rng.signed() * step;
            *g = (*g + delta).clamp(0.0, 1.0);
        }
        next
    }

    /// Blend two parent genomes via hybrid continuous interpolation + discrete trait inheritance,
    /// followed by mild mutation `sigma`.
    #[must_use]
    pub fn crossover(a: &Self, b: &Self, sigma: f64, rng: &mut Rng) -> Self {
        let mut genes = [0.0; 16];
        for i in 0..16 {
            let discrete = matches!(i, 6 | 7 | 8 | 15);
            let base = if discrete {
                if rng.unit() < 0.5 {
                    a.genes[i]
                } else {
                    b.genes[i]
                }
            } else {
                let alpha = 0.2 + rng.unit() * 0.6;
                a.genes[i] * alpha + b.genes[i] * (1.0 - alpha)
            };
            let step = if discrete { sigma * 0.35 } else { sigma * 0.75 };
            genes[i] = (base + rng.signed() * step).clamp(0.0, 1.0);
        }
        Self {
            archetype: a.archetype,
            genes,
        }
    }

    fn palette(&self) -> Palette {
        let idx = ((self.genes[15] * PALETTES.len() as f64) as usize).min(PALETTES.len() - 1);
        PALETTES[idx]
    }

    /// Fast approximate feature vector used to pre-rank candidates against [`TasteModel`].
    #[must_use]
    pub fn approx_features(&self) -> FeatureVec {
        let g = self.genes;
        let width_ratio = lerp(-0.8, 0.9, g[4] * 0.65 + g[1] * 0.35);
        let length_ratio = lerp(-0.7, 0.9, g[0]);
        let height_ratio = lerp(-0.85, 0.85, g[2] * 0.55 + g[9] * 0.45);
        let compactness = lerp(-0.8, 0.7, g[1] * 0.5 + (1.0 - g[4]) * 0.5);
        let part_count = lerp(-0.4, 0.8, g[8] * 0.4 + g[11] * 0.3 + g[14] * 0.3);
        let detail = lerp(-0.5, 0.8, g[14]);
        let hole_genus = if g[14] > 0.72 { 0.3 } else { -0.8 };
        let cut_density = if g[14] > 0.72 { 0.4 } else { -0.9 };
        let bevel_usage = if g[14] > 0.55 { 0.3 } else { -0.9 };
        let cyl_cone_ratio = lerp(-0.8, 0.8, g[7]);
        let symmetry_cue = 0.85;
        let metallic_avg = g[12] * 2.0 - 1.0;
        let roughness_avg = g[13] * 2.0 - 1.0;
        let emissive_present = if g[8] > 0.1 || matches!(self.archetype, Archetype::Spaceship) {
            1.0
        } else {
            -1.0
        };
        let mut values = [0.0; NUM_FEATURES];
        values[0] = width_ratio;
        values[1] = length_ratio;
        values[2] = height_ratio;
        values[3] = compactness;
        values[4] = part_count;
        values[5] = detail;
        values[6] = hole_genus;
        values[7] = cut_density;
        values[8] = bevel_usage;
        values[9] = cyl_cone_ratio;
        values[10] = symmetry_cue;
        values[11] = metallic_avg;
        values[12] = roughness_avg;
        values[13] = emissive_present;
        FeatureVec { values }
    }

    /// Emit a compact label summarizing the variant's key traits.
    #[must_use]
    pub fn tag(&self) -> String {
        let pal = self.palette().name;
        match self.archetype {
            Archetype::Spaceship => {
                let wing = match pick_bin(self.genes[6], 5) {
                    0 => "delta",
                    1 => "swept",
                    2 => "fwd-wing",
                    3 => "x-wing",
                    _ => "twin-boom",
                };
                let eng = match pick_bin(self.genes[8], 4) {
                    0 => "1-jet",
                    1 => "twin",
                    2 => "tri",
                    _ => "quad",
                };
                format!("{wing} · {eng} · {pal}")
            }
            Archetype::Mech => {
                let build = if self.genes[1] > 0.6 {
                    "heavy"
                } else if self.genes[0] > 0.6 {
                    "recon"
                } else {
                    "striker"
                };
                format!("{build} · {pal}")
            }
            Archetype::Drone => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "quad",
                    1 => "ring",
                    _ => "tri-probe",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Vehicle => {
                let kind = if self.genes[2] > 0.65 {
                    "rover"
                } else if self.genes[0] > 0.65 {
                    "speeder"
                } else {
                    "buggy"
                };
                format!("{kind} · {pal}")
            }
            Archetype::Building => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "spire",
                    1 => "stepped",
                    _ => "citadel",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Furniture => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "chair",
                    1 => "table",
                    _ => "lamp",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Weapon => {
                let kind = if self.genes[0] > 0.55 {
                    "carbine"
                } else {
                    "blaster"
                };
                format!("{kind} · {pal}")
            }
            Archetype::Helmet => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "pilot",
                    1 => "knight",
                    _ => "recon",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Gadget => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "synth",
                    1 => "camera",
                    _ => "monitor",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Vessel => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "amphora",
                    1 => "flask",
                    _ => "bowl",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Crystal => {
                let kind = match pick_bin(self.genes[6], 3) {
                    0 => "cluster",
                    1 => "spire",
                    _ => "canopy",
                };
                format!("{kind} · {pal}")
            }
            Archetype::Kitbash => {
                let kind = match pick_bin(self.genes[6], 4) {
                    0 => "arch",
                    1 => "portal",
                    2 => "reactor",
                    _ => "totem",
                };
                format!("{kind} · {pal}")
            }
        }
    }

    /// Compile this genome into valid, watertight Sculta-Pipe source code.
    #[must_use]
    pub fn to_sculta(self, prompt: &str) -> String {
        let hints = PromptHints::parse(prompt);
        match self.archetype {
            Archetype::Spaceship => self.emit_spaceship(),
            Archetype::Mech => self.emit_mech(),
            Archetype::Drone => self.emit_drone(),
            Archetype::Vehicle => self.emit_vehicle(),
            Archetype::Building => self.emit_building(),
            Archetype::Furniture => self.emit_furniture(),
            Archetype::Weapon => self.emit_weapon(),
            Archetype::Helmet => self.emit_helmet(),
            Archetype::Gadget => self.emit_gadget(),
            Archetype::Vessel => self.emit_vessel(),
            Archetype::Crystal => self.emit_crystal(),
            Archetype::Kitbash => self.emit_kitbash(hints),
        }
    }

    fn mat_str(&self, name: &str, rgb: (f64, f64, f64), met: f64, rough: f64) -> String {
        format!(
            "mat(\"{name}\", color=({:.2},{:.2},{:.2}), metallic={:.2}, roughness={:.2})",
            rgb.0, rgb.1, rgb.2, met, rough
        )
    }

    fn emit_spaceship(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.10, 0.88, g[12]);
        let rough = lerp(0.16, 0.72, g[13]);

        let hull_len = lerp(2.8, 5.8, g[0]);
        let hull_w = lerp(0.55, 1.35, g[1]);
        let hull_h = lerp(0.38, 0.92, g[2]);
        let nose_len = lerp(1.1, 2.5, g[3]);
        let span = lerp(1.6, 3.8, g[4]);
        let sweep = lerp(-1.2, 1.8, g[5]);
        let wing_style = pick_bin(g[6], 5);
        let hull_style = pick_bin(g[7], 3);
        let eng_count = pick_bin(g[8], 4) + 1;
        let fin_h = lerp(0.0, 1.35, g[9]);
        let canopy_y = lerp(-0.3, hull_len * 0.28, g[10]);
        let has_pods = g[11] > 0.42;
        let has_winglets = g[11] > 0.68 || wing_style == 2;
        let has_cut = g[14] > 0.70;
        let wing_t = lerp(0.08, 0.18, g[2]);

        let m_hull = self.mat_str("hull", pal.primary, met, rough);
        let m_acc = self.mat_str("accent", pal.accent, (met * 0.7).max(0.08), rough);
        let m_dark = self.mat_str(
            "frame",
            pal.dark,
            (met + 0.2).min(0.95),
            (rough + 0.1).min(0.85),
        );
        let m_glass = self.mat_str("glass", pal.glass, 0.82, 0.10);
        let m_glow = format!(
            "mat(\"glow\", color=({:.2},{:.2},{:.2}), emissive=({:.2},{:.2},{:.2}))",
            (pal.emissive.0 / 3.0).clamp(0.1, 1.0),
            (pal.emissive.1 / 3.0).clamp(0.1, 1.0),
            (pal.emissive.2 / 3.0).clamp(0.1, 1.0),
            pal.emissive.0,
            pal.emissive.1,
            pal.emissive.2
        );

        let mut s = String::with_capacity(1200);
        let _ = writeln!(s, "# Spaceship - {}", self.tag().replace(" · ", " / "));

        // Main fuselage
        match hull_style {
            0 => {
                // Sleek faceted box fuselage + tapered nose cone
                let _ = write!(s, "hull = box({hull_w:.2}, {hull_len:.2}, {hull_h:.2})");
                if has_cut && hull_w > 0.75 {
                    let vent_w = hull_w * 0.36;
                    let vent_l = hull_len * 0.22;
                    let vent_y = -hull_len * 0.18;
                    let _ = write!(
                        s,
                        " | cut(box({vent_w:.2}, {vent_l:.2}, {:.2}, at=(0,{vent_y:.2},{:.2})))",
                        hull_h * 0.55,
                        hull_h * 0.42
                    );
                }
                let _ = writeln!(s, " | {m_hull}");
                let nose_r0 = hull_w.min(hull_h) * 0.56;
                let nose_y = hull_len * 0.5 + nose_len * 0.45;
                let _ = writeln!(
                    s,
                    "nose = cone(0.04, {nose_r0:.2}, {nose_len:.2}, segs=6, axis=y, at=(0,{nose_y:.2},0)) | {m_acc}"
                );
            }
            1 => {
                // Tapered cylindrical interceptor fuselage
                let r_rear = hull_w.max(hull_h) * 0.52;
                let r_mid = r_rear * lerp(0.55, 0.85, g[3]);
                let _ = writeln!(
                    s,
                    "hull = cone({r_mid:.2}, {r_rear:.2}, {hull_len:.2}, segs=10, axis=y) | {m_hull}"
                );
                let nose_y = hull_len * 0.5 + nose_len * 0.46;
                let _ = writeln!(
                    s,
                    "nose = cone(0.03, {r_mid:.2}, {nose_len:.2}, segs=10, axis=y, at=(0,{nose_y:.2},0)) | {m_acc}"
                );
                let collar_y = hull_len * 0.46;
                let _ = writeln!(
                    s,
                    "collar = cyl({:.2}, 0.18, segs=10, axis=y, at=(0,{collar_y:.2},0)) | {m_dark}",
                    r_mid * 1.06
                );
            }
            _ => {
                // Wedge / split-prong angular cruiser
                let hw = hull_w * 0.55;
                let hl = hull_len * 0.5;
                let tip_y = hl + nose_len;
                let tip_x = hw * lerp(0.18, 0.45, g[3]);
                let _ = writeln!(
                    s,
                    "hull = extrude2d([({tip_x:.2},{tip_y:.2}),({hw:.2},{:.2}),({:.2},-{hl:.2}),(-{:.2},-{hl:.2}),(-{hw:.2},{:.2}),(-{tip_x:.2},{tip_y:.2})], {:.2}, {:.2}) | {m_hull}",
                    hl * 0.25,
                    hw * 1.12,
                    hw * 1.12,
                    hl * 0.25,
                    -hull_h * 0.5,
                    hull_h * 0.5
                );
                let spine_l = hull_len * 0.78;
                let _ = writeln!(
                    s,
                    "spine = box({:.2}, {spine_l:.2}, {:.2}, at=(0,{:.2},{:.2})) | {m_dark}",
                    hull_w * 0.34,
                    hull_h * 0.38,
                    -hull_len * 0.06,
                    hull_h * 0.55
                );
            }
        }

        // Cockpit canopy
        let cap_w = hull_w * lerp(0.42, 0.62, 1.0 - g[0] * 0.3);
        let cap_l = hull_len * lerp(0.24, 0.40, g[10]);
        let cap_h = hull_h * lerp(0.42, 0.68, g[2]);
        let cap_z = hull_h * 0.48 + cap_h * 0.22;
        if hull_style == 1 {
            let _ = writeln!(
                s,
                "canopy = sphere({:.2}, segs=12, rings=8) | scale({:.2}, {:.2}, {:.2}) | move(0,{canopy_y:.2},{cap_z:.2}) | {m_glass}",
                cap_w * 0.6,
                1.0,
                (cap_l / cap_w).clamp(1.2, 2.4),
                0.78
            );
        } else {
            let _ = writeln!(
                s,
                "canopy = box({cap_w:.2}, {cap_l:.2}, {cap_h:.2}, at=(0,{canopy_y:.2},{cap_z:.2})) | rot(-8,0,0) | {m_glass}"
            );
        }

        // Wings
        let root_x = hull_w * 0.36;
        let root_f = hull_len * lerp(0.05, 0.32, 1.0 - g[5]);
        let root_r = -hull_len * lerp(0.28, 0.48, g[5]);
        let z0 = -wing_t * 0.5;
        let z1 = wing_t * 0.5;
        let tip_x = root_x + span;

        match wing_style {
            0 => {
                // Classic delta
                let tip_y = root_r + 0.15;
                let _ = writeln!(
                    s,
                    "wing_r = extrude2d([({root_x:.2},{root_f:.2}),({tip_x:.2},{tip_y:.2}),({root_x:.2},{root_r:.2})], {z0:.2}, {z1:.2}) | {m_hull}"
                );
                let _ = writeln!(
                    s,
                    "wing_l = extrude2d([(-{root_x:.2},{root_f:.2}),(-{root_x:.2},{root_r:.2}),(-{tip_x:.2},{tip_y:.2})], {z0:.2}, {z1:.2}) | {m_hull}"
                );
            }
            1 | 2 => {
                // Swept-back (1) or forward-swept (2) trapezoid
                let dir = if wing_style == 2 { 1.0 } else { -1.0 };
                let sw = sweep.abs().max(0.55) * dir;
                let chord_tip = lerp(0.35, 0.85, g[1]);
                let tip_f = root_f + sw;
                let tip_r = tip_f - chord_tip;
                let _ = writeln!(
                    s,
                    "wing_r = extrude2d([({root_x:.2},{root_f:.2}),({tip_x:.2},{tip_f:.2}),({tip_x:.2},{tip_r:.2}),({root_x:.2},{root_r:.2})], {z0:.2}, {z1:.2}) | {m_hull}"
                );
                let _ = writeln!(
                    s,
                    "wing_l = extrude2d([(-{root_x:.2},{root_f:.2}),(-{root_x:.2},{root_r:.2}),(-{tip_x:.2},{tip_r:.2}),(-{tip_x:.2},{tip_f:.2})], {z0:.2}, {z1:.2}) | {m_hull}"
                );
                if has_winglets {
                    let wl_h = lerp(0.45, 0.95, g[9].max(0.3));
                    let wl_y = (tip_f + tip_r) * 0.5;
                    for (side, sign) in [("r", 1.0), ("l", -1.0)] {
                        let _ = writeln!(
                            s,
                            "winglet_{side} = box(0.08, {:.2}, {wl_h:.2}, at=({:.2},{wl_y:.2},{:.2})) | {m_acc}",
                            chord_tip * 0.95,
                            sign * tip_x,
                            wl_h * 0.35
                        );
                    }
                }
            }
            3 => {
                // X-wing s-foils
                let chord = lerp(0.65, 1.15, g[1]);
                let wy = -hull_len * 0.22;
                let angle = lerp(14.0, 26.0, g[9]);
                let wx = root_x + span * 0.45;
                for (name, sx, rz, dz) in [
                    ("wing_ru", 1.0, angle, 0.14),
                    ("wing_rl", 1.0, -angle, -0.14),
                    ("wing_lu", -1.0, -angle, 0.14),
                    ("wing_ll", -1.0, angle, -0.14),
                ] {
                    let _ = writeln!(
                        s,
                        "{name} = box({span:.2}, {chord:.2}, {wing_t:.2}, at=({:.2},{wy:.2},{dz:.2}), rot=(0,{rz:.1},0)) | {m_hull}",
                        sx * wx
                    );
                }
            }
            _ => {
                // Twin-boom heavy craft
                let boom_x = hull_w * 0.7 + span * 0.52;
                let boom_l = hull_len * lerp(0.85, 1.15, g[0]);
                let boom_r = lerp(0.24, 0.44, g[1]);
                let bridge_l = lerp(0.65, 1.25, g[3]);
                let bridge_y = -hull_len * 0.12;
                let _ = writeln!(
                    s,
                    "bridge = box({:.2}, {bridge_l:.2}, {:.2}, at=(0,{bridge_y:.2},0)) | {m_dark}",
                    boom_x * 2.0,
                    hull_h * 0.36
                );
                for (side, sign) in [("r", 1.0), ("l", -1.0)] {
                    let _ = writeln!(
                        s,
                        "boom_{side} = cyl({boom_r:.2}, {boom_l:.2}, segs=8, axis=y, at=({:.2},{:.2},0)) | {m_hull}",
                        sign * boom_x,
                        -hull_len * 0.08
                    );
                    let _ = writeln!(
                        s,
                        "boom_cap_{side} = cone(0.05, {boom_r:.2}, 0.75, segs=8, axis=y, at=({:.2},{:.2},0)) | {m_acc}",
                        sign * boom_x,
                        -hull_len * 0.08 + boom_l * 0.5 + 0.35
                    );
                }
            }
        }

        // Dorsal vertical stabilizer fin(s)
        if fin_h > 0.24 {
            let fin_l = hull_len * lerp(0.26, 0.48, g[0]);
            let fin_y = -hull_len * 0.30;
            let fin_z = hull_h * 0.46 + fin_h * 0.46;
            if wing_style == 4 || g[9] > 0.72 {
                let fx = hull_w * 0.52;
                for (side, sign) in [("r", 1.0), ("l", -1.0)] {
                    let _ = writeln!(
                        s,
                        "fin_{side} = box(0.08, {fin_l:.2}, {fin_h:.2}, at=({:.2},{fin_y:.2},{fin_z:.2}), rot=(0,{:.1},0)) | {m_acc}",
                        sign * fx,
                        sign * 14.0
                    );
                }
            } else {
                let _ = writeln!(
                    s,
                    "fin = box(0.09, {fin_l:.2}, {fin_h:.2}, at=(0,{fin_y:.2},{fin_z:.2})) | {m_acc}"
                );
            }
        }

        // Side intake / weapon pods
        if has_pods && wing_style != 4 {
            let px = hull_w * 0.56 + span * 0.26;
            let pl = hull_len * lerp(0.28, 0.48, g[11]);
            let pr = lerp(0.11, 0.22, g[1]);
            let py = lerp(-0.35, 0.35, g[10]);
            for (side, sign) in [("r", 1.0), ("l", -1.0)] {
                let _ = writeln!(
                    s,
                    "pod_{side} = cyl({pr:.2}, {pl:.2}, segs=8, axis=y, at=({:.2},{py:.2},-{:.2})) | {m_dark}",
                    sign * px,
                    wing_t * 0.9
                );
            }
        }

        // Engines & glowing cores
        let eng_y = -hull_len * 0.52;
        let eng_l = lerp(0.45, 0.85, g[8]);
        let eng_r = lerp(0.18, 0.34, g[2] * 0.6 + (1.0 / eng_count as f64) * 0.4);
        let offsets: Vec<(f64, f64)> = match eng_count {
            1 => vec![(0.0, 0.0)],
            2 => {
                let dx = hull_w * 0.42;
                vec![(dx, 0.0), (-dx, 0.0)]
            }
            3 => {
                let dx = hull_w * 0.48;
                vec![
                    (0.0, hull_h * 0.24),
                    (dx, -hull_h * 0.14),
                    (-dx, -hull_h * 0.14),
                ]
            }
            _ => {
                let dx = hull_w * 0.42;
                let dz = hull_h * 0.28;
                vec![(dx, dz), (-dx, dz), (dx, -dz), (-dx, -dz)]
            }
        };
        for (i, (ex, ez)) in offsets.iter().enumerate() {
            let _ = writeln!(
                s,
                "eng_{i} = cone({:.2}, {:.2}, {eng_l:.2}, segs=10, axis=y, at=({ex:.2},{eng_y:.2},{ez:.2})) | {m_dark}",
                eng_r * 1.12,
                eng_r * 0.82
            );
            let _ = writeln!(
                s,
                "glow_{i} = cyl({:.2}, 0.12, segs=10, axis=y, at=({ex:.2},{:.2},{ez:.2})) | {m_glow}",
                eng_r * 0.72,
                eng_y - eng_l * 0.48
            );
        }

        s
    }

    fn emit_mech(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.25, 0.85, g[12]);
        let rough = lerp(0.25, 0.75, g[13]);
        let m_armor = self.mat_str("armor", pal.primary, met, rough);
        let m_acc = self.mat_str("accent", pal.accent, met * 0.7, rough);
        let m_joint = self.mat_str("joint", pal.dark, 0.75, 0.45);
        let m_visor = format!(
            "mat(\"visor\", color=(0.9,0.9,0.9), emissive=({:.2},{:.2},{:.2}))",
            pal.emissive.0, pal.emissive.1, pal.emissive.2
        );

        let leg_h = lerp(1.6, 2.8, g[0]);
        let stance = lerp(0.55, 1.05, g[1]);
        let torso_w = lerp(1.3, 2.3, g[4]);
        let torso_d = lerp(0.95, 1.65, g[1]);
        let torso_h = lerp(1.1, 1.8, g[2]);
        let hip_z = leg_h;
        let torso_z = hip_z + torso_h * 0.55;
        let sh_s = lerp(0.55, 1.05, g[9]);

        let mut s = String::new();
        let _ = writeln!(s, "# Mech - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "pelvis = box({:.2}, {:.2}, 0.48, at=(0,0,{hip_z:.2})) | {m_joint}",
            stance * 1.6,
            torso_d * 0.72
        );
        let _ = writeln!(
            s,
            "torso = box({torso_w:.2}, {torso_d:.2}, {torso_h:.2}, at=(0,0,{torso_z:.2})) | {m_armor}"
        );
        let _ = writeln!(
            s,
            "chest = box({:.2}, {:.2}, {:.2}, at=(0,{:.2},{:.2})) | {m_acc}",
            torso_w * 0.62,
            torso_d * 0.35,
            torso_h * 0.52,
            torso_d * 0.45,
            torso_z + 0.08
        );
        let head_z = torso_z + torso_h * 0.5 + 0.36;
        let _ = writeln!(
            s,
            "head = box(0.62, 0.66, 0.54, at=(0,0.08,{head_z:.2})) | {m_armor}"
        );
        let _ = writeln!(
            s,
            "visor = box(0.46, 0.14, 0.14, at=(0,0.40,{:.2})) | {m_visor}",
            head_z + 0.04
        );
        for (side, sign) in [("r", 1.0), ("l", -1.0)] {
            let lx = sign * stance;
            let _ = writeln!(
                s,
                "leg_{side} = box(0.44, 0.52, {leg_h:.2}, at=({lx:.2},0,{:.2})) | {m_armor}",
                leg_h * 0.5
            );
            let _ = writeln!(
                s,
                "foot_{side} = box(0.56, 0.88, 0.24, at=({lx:.2},0.16,0.12)) | {m_joint}"
            );
            let ax = sign * (torso_w * 0.5 + sh_s * 0.52);
            let _ = writeln!(
                s,
                "sh_{side} = box({sh_s:.2}, {sh_s:.2}, {sh_s:.2}, at=({ax:.2},0,{:.2})) | {m_acc}",
                torso_z + torso_h * 0.26
            );
            let _ = writeln!(
                s,
                "arm_{side} = cyl(0.22, {:.2}, segs=8, at=({ax:.2},0,{:.2})) | {m_joint}",
                torso_h * 0.95,
                torso_z - torso_h * 0.22
            );
        }
        if g[11] > 0.4 {
            let _ = writeln!(
                s,
                "pack = box({:.2}, 0.65, {:.2}, at=(0,-{:.2},{:.2})) | {m_joint}",
                torso_w * 0.72,
                torso_h * 0.82,
                torso_d * 0.65,
                torso_z + 0.1
            );
        }
        s
    }

    fn emit_drone(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.15, 0.8, g[12]);
        let rough = lerp(0.2, 0.65, g[13]);
        let m_body = self.mat_str("body", pal.primary, met, rough);
        let m_acc = self.mat_str("accent", pal.accent, met * 0.6, rough);
        let m_dark = self.mat_str("dark", pal.dark, 0.7, 0.45);
        let m_lens = format!(
            "mat(\"lens\", color=(0.2,0.8,1.0), emissive=({:.2},{:.2},{:.2}))",
            pal.emissive.0, pal.emissive.1, pal.emissive.2
        );

        let kind = pick_bin(g[6], 3);
        let core_r = lerp(0.55, 1.05, g[1]);
        let arm_r = lerp(1.5, 2.8, g[4]);
        let mut s = String::new();
        let _ = writeln!(s, "# Drone - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "core = sphere({core_r:.2}, segs=16, rings=10) | scale(1.0, {:.2}, {:.2}) | {m_body}",
            lerp(0.9, 1.5, g[0]),
            lerp(0.55, 0.95, g[2])
        );
        let _ = writeln!(
            s,
            "eye = cyl({:.2}, 0.28, segs=12, axis=y, at=(0,{:.2},0)) | {m_lens}",
            core_r * 0.34,
            core_r * 0.92
        );
        if kind == 1 {
            let _ = writeln!(
                s,
                "ring = torus({arm_r:.2}, {:.2}, segs=24) | {m_acc}",
                lerp(0.16, 0.34, g[2])
            );
            let _ = writeln!(
                s,
                "strut_x = box({:.2}, 0.16, 0.12) | {m_dark}",
                arm_r * 2.0
            );
            let _ = writeln!(
                s,
                "strut_y = box(0.16, {:.2}, 0.12) | {m_dark}",
                arm_r * 2.0
            );
        } else {
            let n = if kind == 2 { 3 } else { 4 };
            let rotor_r = lerp(0.45, 0.78, g[4]);
            for i in 0..n {
                let ang = (i as f64 / n as f64) * std::f64::consts::TAU + 0.4;
                let x = ang.cos() * arm_r;
                let y = ang.sin() * arm_r;
                let _ = writeln!(
                    s,
                    "arm_{i} = box(0.14, {arm_r:.2}, 0.10, at=({:.2},{:.2},0), rot=(0,0,{:.1})) | {m_dark}",
                    x * 0.5,
                    y * 0.5,
                    ang.to_degrees() - 90.0
                );
                let _ = writeln!(
                    s,
                    "shroud_{i} = pipe({rotor_r:.2}, {:.2}, 0.18, segs=14, at=({x:.2},{y:.2},0.08)) | {m_acc}",
                    rotor_r * 0.78
                );
                let _ = writeln!(
                    s,
                    "hub_{i} = cyl(0.12, 0.28, segs=8, at=({x:.2},{y:.2},0.08)) | {m_dark}"
                );
            }
        }
        s
    }

    fn emit_vehicle(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.2, 0.85, g[12]);
        let rough = lerp(0.18, 0.68, g[13]);
        let m_body = self.mat_str("body", pal.primary, met, rough);
        let m_acc = self.mat_str("accent", pal.accent, met * 0.8, rough);
        let m_dark = self.mat_str("tire", pal.dark, 0.15, 0.82);
        let m_glass = self.mat_str("glass", pal.glass, 0.85, 0.08);

        let len = lerp(3.4, 5.4, g[0]);
        let wid = lerp(1.5, 2.4, g[1]);
        let h = lerp(0.6, 1.15, g[2]);
        let wr = lerp(0.38, 0.66, g[9]);
        let mut s = String::new();
        let _ = writeln!(s, "# Vehicle - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "chassis = box({wid:.2}, {len:.2}, {h:.2}, at=(0,0,{:.2})) | {m_body}",
            wr + h * 0.45
        );
        let cab_l = len * lerp(0.36, 0.56, g[3]);
        let cab_h = h * lerp(0.65, 1.05, g[2]);
        let _ = writeln!(
            s,
            "cabin = box({:.2}, {cab_l:.2}, {cab_h:.2}, at=(0,{:.2},{:.2})) | {m_glass}",
            wid * 0.82,
            lerp(-0.3, 0.3, g[10]),
            wr + h + cab_h * 0.42
        );
        let _ = writeln!(
            s,
            "roof = box({:.2}, {:.2}, 0.12, at=(0,{:.2},{:.2})) | {m_acc}",
            wid * 0.84,
            cab_l * 0.88,
            lerp(-0.3, 0.3, g[10]),
            wr + h + cab_h + 0.02
        );
        let wx = wid * 0.5 + 0.16;
        let wy = len * 0.32;
        for (i, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)]
            .iter()
            .enumerate()
        {
            let _ = writeln!(
                s,
                "wheel_{i} = cyl({wr:.2}, 0.36, segs=14, axis=x, at=({:.2},{:.2},{wr:.2})) | {m_dark}",
                sx * wx,
                sy * wy
            );
        }
        s
    }

    fn emit_building(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let m_wall = self.mat_str(
            "wall",
            pal.primary,
            lerp(0.05, 0.45, g[12]),
            lerp(0.45, 0.85, g[13]),
        );
        let m_acc = self.mat_str("trim", pal.accent, 0.3, 0.55);
        let m_glass = self.mat_str("glass", pal.glass, 0.8, 0.12);
        let base_w = lerp(2.0, 3.8, g[1]);
        let base_d = lerp(2.0, 3.8, g[0]);
        let total_h = lerp(2.8, 6.4, g[2]);
        let tiers = pick_bin(g[14], 4) + 2;
        let mut s = String::new();
        let _ = writeln!(s, "# Building - {}", self.tag().replace(" · ", " / "));
        let mut z = 0.0;
        for i in 0..tiers {
            let f = 1.0 - (i as f64 / tiers as f64) * lerp(0.3, 0.65, g[3]);
            let th = total_h / tiers as f64;
            let _ = writeln!(
                s,
                "tier_{i} = box({:.2}, {:.2}, {th:.2}, z0={z:.2}) | {}",
                base_w * f,
                base_d * f,
                if i % 2 == 0 { &m_wall } else { &m_glass }
            );
            z += th;
        }
        let _ = writeln!(
            s,
            "crown = box({:.2}, {:.2}, 0.24, z0={z:.2}) | {m_acc}",
            base_w * 0.45,
            base_d * 0.45
        );
        if g[9] > 0.45 {
            let _ = writeln!(
                s,
                "spire = cone(0.22, 0.02, {:.2}, segs=8, z0={:.2}) | {m_acc}",
                lerp(0.8, 2.2, g[9]),
                z + 0.24
            );
        }
        s
    }

    fn emit_furniture(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let m_main = self.mat_str(
            "main",
            pal.primary,
            lerp(0.05, 0.5, g[12]),
            lerp(0.35, 0.78, g[13]),
        );
        let m_frame = self.mat_str("frame", pal.dark, 0.75, 0.35);
        let m_acc = self.mat_str("accent", pal.accent, 0.15, 0.6);
        let kind = pick_bin(g[6], 3);
        let mut s = String::new();
        let _ = writeln!(s, "# Furniture - {}", self.tag().replace(" · ", " / "));
        match kind {
            0 => {
                // Chair
                let w = lerp(1.2, 1.9, g[1]);
                let d = lerp(1.1, 1.7, g[0]);
                let sh = lerp(0.9, 1.4, g[2]);
                let bh = lerp(1.0, 2.0, g[9]);
                let _ = writeln!(s, "seat = box({w:.2}, {d:.2}, 0.16, z0={sh:.2}) | {m_main}");
                let _ = writeln!(
                    s,
                    "back = box({w:.2}, 0.16, {bh:.2}, at=(0,-{:.2},{:.2})) | {m_acc}",
                    d * 0.44,
                    sh + 0.16 + bh * 0.5
                );
                for (i, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)]
                    .iter()
                    .enumerate()
                {
                    let _ = writeln!(
                        s,
                        "leg_{i} = cyl(0.07, {sh:.2}, segs=8, at=({:.2},{:.2},{:.2})) | {m_frame}",
                        sx * (w * 0.42),
                        sy * (d * 0.42),
                        sh * 0.5
                    );
                }
            }
            1 => {
                // Table
                let w = lerp(2.2, 4.0, g[4]);
                let d = lerp(1.2, 2.2, g[0]);
                let h = lerp(1.2, 2.0, g[2]);
                let _ = writeln!(s, "top = box({w:.2}, {d:.2}, 0.14, z0={h:.2}) | {m_main}");
                for (i, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)]
                    .iter()
                    .enumerate()
                {
                    let _ = writeln!(
                        s,
                        "leg_{i} = box(0.14, 0.14, {h:.2}, at=({:.2},{:.2},{:.2})) | {m_frame}",
                        sx * (w * 0.42),
                        sy * (d * 0.40),
                        h * 0.5
                    );
                }
            }
            _ => {
                // Lamp
                let h = lerp(1.8, 3.6, g[2]);
                let r = lerp(0.55, 1.2, g[1]);
                let _ = writeln!(
                    s,
                    "base = cyl({:.2}, 0.14, segs=18, z0=0) | {m_frame}",
                    r * 0.65
                );
                let _ = writeln!(s, "stem = cyl(0.08, {h:.2}, segs=10, z0=0.14) | {m_frame}");
                let _ = writeln!(
                    s,
                    "shade = cone({r:.2}, {:.2}, {:.2}, segs=20, z0={:.2}) | {m_acc}",
                    r * 0.38,
                    lerp(0.5, 1.1, g[3]),
                    h - 0.15
                );
            }
        }
        s
    }

    fn emit_weapon(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let m_body = self.mat_str(
            "body",
            pal.primary,
            lerp(0.3, 0.85, g[12]),
            lerp(0.25, 0.6, g[13]),
        );
        let m_dark = self.mat_str("dark", pal.dark, 0.8, 0.35);
        let m_acc = self.mat_str("accent", pal.accent, 0.4, 0.45);
        let len = lerp(2.8, 5.2, g[0]);
        let mut s = String::new();
        let _ = writeln!(s, "# Weapon - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(s, "receiver = box(0.38, {len:.2}, 0.58) | {m_body}");
        let _ = writeln!(
            s,
            "barrel = cyl(0.11, {:.2}, segs=10, axis=y, at=(0,{:.2},0.12)) | {m_dark}",
            len * 0.45,
            len * 0.68
        );
        let _ = writeln!(
            s,
            "grip = box(0.26, 0.38, 0.88, at=(0,-{:.2},-0.62), rot=(18,0,0)) | {m_dark}",
            len * 0.22
        );
        let _ = writeln!(
            s,
            "stock = box(0.30, 1.05, 0.52, at=(0,-{:.2},-0.08)) | {m_acc}",
            len * 0.62
        );
        if g[9] > 0.35 {
            let _ = writeln!(
                s,
                "optic = cyl(0.14, 0.85, segs=12, axis=y, at=(0,0.2,0.48)) | {m_dark}"
            );
        }
        s
    }

    fn emit_helmet(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.2, 0.88, g[12]);
        let rough = lerp(0.15, 0.65, g[13]);
        let m_shell = self.mat_str("shell", pal.primary, met, rough);
        let m_acc = self.mat_str("trim", pal.accent, met * 0.7, rough);
        let m_dark = self.mat_str("chin", pal.dark, 0.7, 0.4);
        let m_visor = self.mat_str("visor", pal.glass, 0.88, 0.08);
        let m_glow = format!(
            "mat(\"lamp\", color=(0.9,0.9,0.9), emissive=({:.2},{:.2},{:.2}))",
            pal.emissive.0, pal.emissive.1, pal.emissive.2
        );

        let r = lerp(0.95, 1.35, g[1]);
        let stretch_y = lerp(1.0, 1.35, g[0]);
        let stretch_z = lerp(0.95, 1.30, g[2]);
        let mut s = String::new();
        let _ = writeln!(s, "# Helmet - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "dome = sphere({r:.2}, segs=18, rings=12) | scale(1.0, {stretch_y:.2}, {stretch_z:.2}) | move(0,0,{:.2}) | {m_shell}",
            r * 0.9
        );
        let _ = writeln!(
            s,
            "visor = box({:.2}, {:.2}, {:.2}, at=(0,{:.2},{:.2})) | {m_visor}",
            r * 1.48,
            r * 0.65,
            r * 0.56,
            r * stretch_y * 0.72,
            r * 0.95
        );
        let _ = writeln!(
            s,
            "jaw = box({:.2}, {:.2}, {:.2}, at=(0,{:.2},{:.2})) | {m_dark}",
            r * 1.36,
            r * 0.95,
            r * 0.62,
            r * 0.42,
            r * 0.38
        );
        let _ = writeln!(
            s,
            "collar = cyl({:.2}, 0.28, segs=16, z0=0) | {m_dark}",
            r * 0.88
        );
        if g[9] > 0.35 {
            let _ = writeln!(
                s,
                "crest = box(0.20, {:.2}, {:.2}, at=(0,-0.08,{:.2})) | {m_acc}",
                r * stretch_y * 1.4,
                lerp(0.28, 0.65, g[9]),
                r * (0.9 + stretch_z * 0.85)
            );
        }
        for (side, sign) in [("r", 1.0), ("l", -1.0)] {
            let _ = writeln!(
                s,
                "ear_{side} = cyl({:.2}, 0.28, segs=12, axis=x, at=({:.2},0,{:.2})) | {m_acc}",
                r * 0.32,
                sign * (r * 0.98),
                r * 0.82
            );
        }
        if g[11] > 0.5 {
            let _ = writeln!(
                s,
                "antenna = cyl(0.05, {:.2}, segs=8, at=({:.2},-0.1,{:.2})) | {m_glow}",
                lerp(0.8, 1.5, g[9]),
                r * 1.08,
                r * 1.45
            );
        }
        s
    }

    fn emit_gadget(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.25, 0.85, g[12]);
        let rough = lerp(0.2, 0.65, g[13]);
        let m_body = self.mat_str("body", pal.primary, met, rough);
        let m_acc = self.mat_str("accent", pal.accent, 0.25, 0.45);
        let m_dark = self.mat_str("dark", pal.dark, 0.75, 0.35);
        let m_glass = self.mat_str("screen", pal.glass, 0.85, 0.10);
        let m_led = format!(
            "mat(\"led\", color=(0.9,0.4,0.2), emissive=({:.2},{:.2},{:.2}))",
            pal.emissive.0, pal.emissive.1, pal.emissive.2
        );

        let kind = pick_bin(g[6], 3);
        let w = lerp(2.2, 4.2, g[4]);
        let d = lerp(1.0, 2.2, g[0]);
        let h = lerp(0.35, 1.4, g[2]);
        let mut s = String::new();
        let _ = writeln!(s, "# Gadget - {}", self.tag().replace(" · ", " / "));
        match kind {
            0 => {
                let bh = h.min(0.55);
                let _ = writeln!(s, "chassis = box({w:.2}, {d:.2}, {bh:.2}, z0=0) | {m_body}");
                let _ = writeln!(
                    s,
                    "screen = box({:.2}, {:.2}, 0.08, at=(-{:.2},{:.2},{:.2})) | {m_glass}",
                    w * 0.28,
                    d * 0.34,
                    w * 0.26,
                    d * 0.22,
                    bh + 0.02
                );
                for i in 0..4 {
                    let kx = -w * 0.05 + (i as f64) * (w * 0.14);
                    let _ = writeln!(
                        s,
                        "knob_{i} = cyl(0.16, 0.22, segs=12, at=({kx:.2},{:.2},{:.2})) | {}",
                        d * 0.22,
                        bh + 0.11,
                        if i == 0 { &m_acc } else { &m_dark }
                    );
                }
                let kw = (w * 0.84) / 6.0;
                for i in 0..6 {
                    let kx = -w * 0.42 + (i as f64 + 0.5) * kw;
                    let _ = writeln!(
                        s,
                        "key_{i} = box({:.2}, {:.2}, 0.10, at=({kx:.2},-{:.2},{:.2})) | {m_dark}",
                        kw * 0.82,
                        d * 0.36,
                        d * 0.22,
                        bh + 0.04
                    );
                }
            }
            1 => {
                let ch = lerp(1.1, 1.65, g[2]);
                let cd = lerp(0.65, 1.0, g[0]);
                let _ = writeln!(s, "body = box({w:.2}, {cd:.2}, {ch:.2}, z0=0) | {m_body}");
                let _ = writeln!(
                    s,
                    "top_plate = box({:.2}, {:.2}, 0.22, z0={ch:.2}) | {m_dark}",
                    w * 0.96,
                    cd * 0.94
                );
                let lr = ch * lerp(0.32, 0.44, g[3]);
                let ll = lerp(0.75, 1.55, g[1]);
                let _ = writeln!(
                    s,
                    "lens = cyl({lr:.2}, {ll:.2}, segs=18, axis=y, at=(0,{:.2},{:.2})) | {m_dark}",
                    cd * 0.5 + ll * 0.45,
                    ch * 0.5
                );
                let _ = writeln!(
                    s,
                    "glass = cyl({:.2}, 0.08, segs=18, axis=y, at=(0,{:.2},{:.2})) | {m_glass}",
                    lr * 0.78,
                    cd * 0.5 + ll * 0.92,
                    ch * 0.5
                );
                let _ = writeln!(
                    s,
                    "shutter = cyl(0.14, 0.16, segs=12, at=({:.2},0,{:.2})) | {m_acc}",
                    w * 0.34,
                    ch + 0.28
                );
            }
            _ => {
                let sw = lerp(1.5, 2.4, g[1]);
                let sd = lerp(1.3, 2.1, g[0]);
                let sh = lerp(2.2, 3.6, g[2]);
                let _ = writeln!(s, "cab = box({sw:.2}, {sd:.2}, {sh:.2}, z0=0) | {m_body}");
                let _ = writeln!(
                    s,
                    "woofer = cyl({:.2}, 0.18, segs=20, axis=y, at=(0,{:.2},{:.2})) | {m_dark}",
                    sw * 0.36,
                    sd * 0.52,
                    sh * 0.35
                );
                let _ = writeln!(
                    s,
                    "tweeter = cyl({:.2}, 0.16, segs=16, axis=y, at=(0,{:.2},{:.2})) | {m_acc}",
                    sw * 0.18,
                    sd * 0.52,
                    sh * 0.74
                );
                let _ = writeln!(
                    s,
                    "led = box(0.14, 0.08, 0.06, at=({:.2},{:.2},{:.2})) | {m_led}",
                    sw * 0.32,
                    sd * 0.52,
                    sh * 0.88
                );
            }
        }
        s
    }

    fn emit_vessel(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.05, 0.75, g[12]);
        let rough = lerp(0.12, 0.72, g[13]);
        let m_body = self.mat_str("vessel", pal.primary, met, rough);
        let m_trim = self.mat_str("rim", pal.accent, (met + 0.2).min(0.95), rough * 0.8);

        let h = lerp(1.6, 3.8, g[2]);
        let r_base = lerp(0.42, 0.95, g[1]);
        let r_belly = r_base * lerp(1.05, 1.95, g[4]);
        let r_neck = r_belly * lerp(0.32, 0.88, g[3]);
        let r_lip = r_neck * lerp(0.95, 1.35, g[9]);
        let z_belly = h * lerp(0.28, 0.62, g[5]);
        let z_neck = h * lerp(0.72, 0.88, g[10]);

        let mut s = String::new();
        let _ = writeln!(s, "# Vessel - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "body = revolve([(0.0,0.0),({r_base:.2},0.0),({r_belly:.2},{z_belly:.2}),({r_neck:.2},{z_neck:.2}),({r_lip:.2},{h:.2}),(0.0,{h:.2})], segs=24) | {m_body}"
        );
        let _ = writeln!(
            s,
            "collar = torus({:.2}, {:.2}, segs=24, at=(0,0,{z_neck:.2})) | {m_trim}",
            r_neck * 1.02,
            (r_neck * 0.12).clamp(0.05, 0.16)
        );
        if g[11] > 0.55 {
            let _ = writeln!(
                s,
                "handle = arc_tube(center=({:.2},0,{:.2}), rx={:.2}, rz={:.2}, start=-80, end=80, r=0.09) | {m_trim}",
                r_belly * 0.92,
                h * 0.54,
                r_belly * 0.45,
                h * 0.26
            );
        }
        s
    }

    fn emit_crystal(&self) -> String {
        let g = self.genes;
        let pal = self.palette();
        let met = lerp(0.15, 0.78, g[12]);
        let rough = lerp(0.10, 0.45, g[13]);
        let m_main = self.mat_str("crystal", pal.accent, met, rough);
        let m_base = self.mat_str("stone", pal.dark, 0.1, 0.85);
        let m_glow = format!(
            "mat(\"core\", color=({:.2},{:.2},{:.2}), emissive=({:.2},{:.2},{:.2}))",
            pal.primary.0,
            pal.primary.1,
            pal.primary.2,
            pal.emissive.0 * 0.6,
            pal.emissive.1 * 0.6,
            pal.emissive.2 * 0.6
        );

        let h = lerp(2.2, 4.6, g[2]);
        let r = lerp(0.32, 0.72, g[1]);
        let count = pick_bin(g[8], 4) + 3;
        let mut s = String::new();
        let _ = writeln!(s, "# Crystal - {}", self.tag().replace(" · ", " / "));
        let _ = writeln!(
            s,
            "base = cone({:.2}, {:.2}, 0.55, segs=7, z0=0) | {m_base}",
            r * 2.4,
            r * 1.8
        );
        let _ = writeln!(
            s,
            "main = cone({r:.2}, 0.04, {h:.2}, segs=6, z0=0.35) | {m_glow}"
        );
        for i in 0..count {
            let ang = (i as f64 / count as f64) * std::f64::consts::TAU + g[5] * 2.0;
            let dist = r * lerp(0.95, 1.65, (i as f64 * 0.37) % 1.0);
            let sh = h * lerp(0.38, 0.76, (i as f64 * 0.61 + g[0]) % 1.0);
            let sr = r * lerp(0.45, 0.75, (i as f64 * 0.29 + g[3]) % 1.0);
            let tilt = lerp(12.0, 32.0, g[9]);
            let _ = writeln!(
                s,
                "shard_{i} = cone({sr:.2}, 0.03, {sh:.2}, segs=6, at=({:.2},{:.2},{:.2}), rot=({:.1},{:.1},0)) | {m_main}",
                ang.cos() * dist,
                ang.sin() * dist,
                0.3 + sh * 0.4,
                ang.sin() * tilt,
                -ang.cos() * tilt
            );
        }
        s
    }

    fn emit_kitbash(&self, hints: PromptHints) -> String {
        let g = self.genes;
        let pal = self.palette();
        let m_a = self.mat_str(
            "primary",
            pal.primary,
            lerp(0.12, 0.85, g[12]),
            lerp(0.18, 0.75, g[13]),
        );
        let m_b = self.mat_str(
            "accent",
            pal.accent,
            lerp(0.15, 0.70, g[12]),
            lerp(0.2, 0.65, g[13]),
        );
        let m_c = self.mat_str("frame", pal.dark, 0.75, 0.38);
        let m_glow = format!(
            "mat(\"core\", color=(0.9,0.9,0.9), emissive=({:.2},{:.2},{:.2}))",
            pal.emissive.0, pal.emissive.1, pal.emissive.2
        );

        let sx = lerp(1.1, 3.0, g[1]) * if hints.wide { 1.35 } else { 1.0 };
        let sy = lerp(1.1, 3.0, g[0]) * if hints.long { 1.35 } else { 1.0 };
        let sz = lerp(1.2, 3.8, g[2]) * if hints.tall { 1.35 } else { 1.0 };
        let mut s = String::new();
        let _ = writeln!(s, "# Kitbash - {}", self.tag().replace(" · ", " / "));

        if hints.legged {
            let lh = sz * 0.42;
            for (i, (lx, ly)) in [
                (sx * 0.42, sy * 0.42),
                (-sx * 0.42, sy * 0.42),
                (sx * 0.42, -sy * 0.42),
                (-sx * 0.42, -sy * 0.42),
            ]
            .iter()
            .enumerate()
            {
                let _ = writeln!(
                    s,
                    "leg_{i} = cyl(0.12, {lh:.2}, segs=8, at=({lx:.2},{ly:.2},{:.2})) | {m_c}",
                    lh * 0.5
                );
            }
        } else {
            let _ = writeln!(
                s,
                "plinth = box({:.2}, {:.2}, 0.24, z0=0) | {m_c}",
                sx.max(sy) * 1.12,
                sx.max(sy) * 1.12
            );
        }

        let z_base = if hints.legged { sz * 0.4 } else { 0.24 };
        if hints.hollow || pick_bin(g[6], 4) == 0 {
            let _ = writeln!(
                s,
                "mass = box({sx:.2}, {sy:.2}, {sz:.2}, z0={z_base:.2}) | cut(box({:.2}, {:.2}, {:.2}, at=(0,0,{:.2}))) | {m_a}",
                sx * 0.52,
                sy * 1.4,
                sz * 0.58,
                z_base + sz * 0.46
            );
        } else if hints.curved || g[7] > 0.62 {
            let r = sx.min(sy) * 0.52;
            let _ = writeln!(
                s,
                "mass = cyl({r:.2}, {sz:.2}, segs=20, z0={z_base:.2}) | {m_a}"
            );
        } else {
            let _ = writeln!(
                s,
                "mass = box({sx:.2}, {sy:.2}, {sz:.2}, z0={z_base:.2}) | {m_a}"
            );
        }

        let r_feat = sx.min(sy) * lerp(0.45, 0.85, g[3]);
        if hints.ring || pick_bin(g[6], 4) == 1 {
            let _ = writeln!(
                s,
                "halo = torus({:.2}, {:.2}, segs=24, at=(0,0,{:.2}), rot=(72,0,{:.1})) | {m_b}",
                r_feat * 1.25,
                (r_feat * 0.18).clamp(0.08, 0.28),
                z_base + sz * 0.58,
                g[5] * 180.0
            );
        } else {
            let _ = writeln!(
                s,
                "crown = sphere({r_feat:.2}, segs=18, rings=12, at=(0,0,{:.2})) | {}",
                z_base + sz + r_feat * 0.42,
                if hints.glow { &m_glow } else { &m_b }
            );
        }

        if hints.winged || g[9] > 0.55 {
            let span = sx * lerp(0.55, 1.15, g[4]);
            for (side, sign) in [("r", 1.0), ("l", -1.0)] {
                let _ = writeln!(
                    s,
                    "fin_{side} = box({span:.2}, 0.18, {:.2}, at=({:.2},0,{:.2}), rot=(0,{:.1},0)) | {m_b}",
                    sz * 0.72,
                    sign * (sx * 0.5 + span * 0.35),
                    z_base + sz * 0.52,
                    sign * lerp(8.0, 26.0, g[5])
                );
            }
        }

        if hints.glow || pick_bin(g[6], 4) == 2 {
            let _ = writeln!(
                s,
                "core = cyl({:.2}, {:.2}, segs=12, at=(0,0,{:.2})) | {m_glow}",
                r_feat * 0.42,
                sz * 0.65,
                z_base + sz * 0.5
            );
        }
        s
    }
}

/// Output candidate returned by [`spawn_generation`].
#[derive(Debug, Clone)]
pub struct Candidate {
    pub label: String,
    pub genome: Genome,
    pub script: String,
}

/// Generate `count` diverse, taste-guided candidates for the given prompt and optional parent.
#[must_use]
#[cfg(test)]
pub fn spawn_generation(
    prompt: &str,
    count: usize,
    parent: Option<&Genome>,
    taste: &TasteModel,
    temp: MutationTemp,
    seed: u64,
) -> Vec<Candidate> {
    let parents: Vec<Genome> = parent.copied().into_iter().collect();
    spawn_generation_multi(prompt, count, &parents, taste, temp, seed)
}

/// Generate `count` diverse, taste-guided candidates from zero, one, or multiple pinned parents.
#[must_use]
pub fn spawn_generation_multi(
    prompt: &str,
    count: usize,
    parents: &[Genome],
    taste: &TasteModel,
    temp: MutationTemp,
    seed: u64,
) -> Vec<Candidate> {
    if count == 0 {
        return Vec::new();
    }
    let archetype = Archetype::from_prompt(prompt);
    let hints = PromptHints::parse(prompt);
    let mut rng = Rng::new(seed ^ hash_str(prompt));
    let pool_size = (count * CANDIDATE_MULTIPLIER).max(count);
    let sigma = temp.sigma();
    let is_crossover = parents.len() >= 2;
    let has_parent = !parents.is_empty();

    let mut pool: Vec<(Genome, FeatureVec, f64)> = Vec::with_capacity(pool_size);
    for i in 0..pool_size {
        let genome = if is_crossover {
            let a = &parents[i % parents.len()];
            let b = &parents[(i + 1 + (i / parents.len())) % parents.len()];
            let s = if i == 0 { sigma * 0.45 } else { sigma };
            let mut child = Genome::crossover(a, b, s, &mut rng);
            child.archetype = archetype;
            child
        } else if let Some(p) = parents.first() {
            if i == 0 {
                let mut child = p.mutate(sigma * 0.45, &mut rng);
                child.archetype = archetype;
                child
            } else {
                let s = if i % 7 == 0 { sigma * 1.65 } else { sigma };
                let mut mutated = p.mutate(s, &mut rng);
                mutated.archetype = archetype;
                mutated
            }
        } else {
            let mut fresh = Genome::random(archetype, &mut rng);
            if i < count {
                fresh.genes[6] = ((i as f64) + 0.5) / count as f64;
                fresh.genes[15] = (((i * 3) % PALETTES.len()) as f64 + 0.5) / PALETTES.len() as f64;
            }
            hints.apply_to_genome(&mut fresh);
            fresh
        };
        let feat = genome.approx_features();
        let score = if taste.total_signals() > 0 {
            taste.score(&feat)
        } else {
            0.0
        };
        pool.push((genome, feat, score));
    }

    // Greedy max-marginal-relevance selection: balance learned taste score with diversity.
    let mut chosen: Vec<(Genome, FeatureVec)> = Vec::with_capacity(count);
    let mut used = vec![false; pool.len()];

    if has_parent {
        used[0] = true;
        chosen.push((pool[0].0, pool[0].1));
    }

    while chosen.len() < count {
        let mut best_idx = 0usize;
        let mut best_val = f64::NEG_INFINITY;
        for (i, (_, feat, score)) in pool.iter().enumerate() {
            if used[i] {
                continue;
            }
            let min_dist = if chosen.is_empty() {
                1.0
            } else {
                chosen
                    .iter()
                    .map(|(_, cf)| feat.distance(cf))
                    .fold(f64::INFINITY, f64::min)
            };
            let val = *score + DIVERSITY_WEIGHT * min_dist;
            if val > best_val {
                best_val = val;
                best_idx = i;
            }
        }
        used[best_idx] = true;
        chosen.push((pool[best_idx].0, pool[best_idx].1));
    }

    chosen
        .into_iter()
        .enumerate()
        .map(|(i, (genome, _))| {
            let tag = genome.tag();
            let label = if is_crossover {
                format!("cross · {tag}")
            } else if i == 0 && has_parent {
                format!("refine · {tag}")
            } else {
                tag
            };
            let script = genome.to_sculta(prompt);
            Candidate {
                label,
                genome,
                script,
            }
        })
        .collect()
}

/// Named continuous gene sliders exposed in the Inspector for live parametric sculpting.
pub const GENE_SLIDERS: &[(usize, &str)] = &[
    (0, "length"),
    (1, "width"),
    (2, "height"),
    (4, "span"),
    (7, "curvature"),
    (12, "metallic"),
    (13, "roughness"),
    (14, "detail"),
    (15, "palette"),
];

/// Quick one-click directional mutation presets for the steering bar.
pub const STEER_PRESETS: &[&str] = &[
    "wider",
    "sleeker",
    "taller",
    "chunkier",
    "curved",
    "brutalist",
    "hollowed",
    "metallic",
    "matte",
    "glow",
];

/// An editable numeric constant parsed from an arbitrary Sculta-Pipe script (for LLM/edited cells).
#[derive(Debug, Clone)]
pub struct ScriptParam {
    pub label: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub byte_start: usize,
    pub byte_end: usize,
}

/// Apply directional refinement keywords (e.g. `"wider"`, `"brutalist"`, `"metallic"`) to a genome.
pub fn apply_steering_to_genome(g: &mut Genome, steer: &str) {
    let s = steer.to_ascii_lowercase();
    if s.contains("wide") || s.contains("broad") || s.contains("wing") {
        g.genes[1] = (g.genes[1] + 0.28).clamp(0.0, 1.0);
        g.genes[4] = (g.genes[4] + 0.34).clamp(0.0, 1.0);
    }
    if s.contains("sleek") || s.contains("long") || s.contains("slim") || s.contains("narrow") {
        g.genes[0] = (g.genes[0] + 0.32).clamp(0.0, 1.0);
        g.genes[2] = (g.genes[2] - 0.26).clamp(0.0, 1.0);
        g.genes[3] = (g.genes[3] + 0.20).clamp(0.0, 1.0);
    }
    if s.contains("tall") || s.contains("high") || s.contains("spire") {
        g.genes[2] = (g.genes[2] + 0.34).clamp(0.0, 1.0);
        g.genes[9] = (g.genes[9] + 0.30).clamp(0.0, 1.0);
    }
    if s.contains("chunk") || s.contains("heavy") || s.contains("thick") || s.contains("bulk") {
        g.genes[1] = (g.genes[1] + 0.30).clamp(0.0, 1.0);
        g.genes[2] = (g.genes[2] + 0.24).clamp(0.0, 1.0);
        g.genes[4] = (g.genes[4] - 0.16).clamp(0.0, 1.0);
    }
    if s.contains("curv") || s.contains("round") || s.contains("smooth") || s.contains("organic") {
        g.genes[7] = (g.genes[7] + 0.40).clamp(0.0, 1.0);
    }
    if s.contains("brutal") || s.contains("angular") || s.contains("sharp") || s.contains("box") {
        g.genes[7] = (g.genes[7] - 0.45).clamp(0.0, 1.0);
        g.genes[1] = (g.genes[1] + 0.16).clamp(0.0, 1.0);
    }
    if s.contains("hollow") || s.contains("cut") || s.contains("pierce") || s.contains("detail") {
        g.genes[14] = (g.genes[14] + 0.38).clamp(0.0, 1.0);
    }
    if s.contains("minimal") || s.contains("clean") || s.contains("simple") {
        g.genes[14] = (g.genes[14] - 0.38).clamp(0.0, 1.0);
    }
    if s.contains("metal") || s.contains("chrome") || s.contains("steel") {
        g.genes[12] = (g.genes[12] + 0.42).clamp(0.0, 1.0);
        g.genes[13] = (g.genes[13] - 0.22).clamp(0.0, 1.0);
    }
    if s.contains("matte") || s.contains("rough") || s.contains("ceramic") || s.contains("clay") {
        g.genes[12] = (g.genes[12] - 0.38).clamp(0.0, 1.0);
        g.genes[13] = (g.genes[13] + 0.34).clamp(0.0, 1.0);
    }
    if s.contains("glow") || s.contains("neon") || s.contains("engine") {
        g.genes[8] = (g.genes[8] + 0.35).clamp(0.0, 1.0);
        g.genes[11] = (g.genes[11] + 0.28).clamp(0.0, 1.0);
    }
    let hints = PromptHints::parse(steer);
    if let Some(idx) = hints.palette_idx {
        g.genes[15] = (idx as f64 + 0.5) / PALETTES.len() as f64;
    }
}

/// Extract up to `limit` tweakable decimal parameters from any Sculta-Pipe script.
#[must_use]
pub fn extract_script_params(script: &str, limit: usize) -> Vec<ScriptParam> {
    let mut params = Vec::new();
    let mut line_offset = 0usize;
    for line in script.split_inclusive('\n') {
        if params.len() >= limit {
            break;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            line_offset += line.len();
            continue;
        }
        let part_name = trimmed
            .split('=')
            .next()
            .map_or("part", str::trim)
            .to_owned();
        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut in_quote = false;
        let mut num_idx = 0usize;
        while i < bytes.len() && params.len() < limit {
            let b = bytes[i];
            if b == b'"' {
                in_quote = !in_quote;
                i += 1;
                continue;
            }
            if !in_quote && b == b'#' {
                break;
            }
            if !in_quote {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let starts_num = (b.is_ascii_digit()
                    || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
                    && !prev.is_ascii_alphanumeric()
                    && prev != b'_';
                if starts_num {
                    let start = i;
                    if b == b'-' {
                        i += 1;
                    }
                    let mut has_dot = false;
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                        if bytes[i] == b'.' {
                            has_dot = true;
                        }
                        i += 1;
                    }
                    if has_dot
                        && let Ok(val) = line[start..i].parse::<f64>()
                        && val.abs() >= 0.04
                    {
                        let prefix = &line[..start];
                        let (label, min, max) = if prefix.ends_with("metallic=") {
                            (format!("{part_name}.met"), 0.0, 1.0)
                        } else if prefix.ends_with("roughness=") {
                            (format!("{part_name}.rgh"), 0.05, 1.0)
                        } else {
                            let axis = match num_idx {
                                0 => "x",
                                1 => "y",
                                2 => "z",
                                _ => "p",
                            };
                            let span = val.abs().max(0.5);
                            let (lo, hi) = if val > 0.0 {
                                ((val * 0.25).max(0.05), (val * 2.2).max(val + span))
                            } else {
                                (val * 2.0 - span * 0.5, (val * 0.2).min(-0.05))
                            };
                            (format!("{part_name}.{axis}"), lo, hi)
                        };
                        num_idx += 1;
                        if num_idx <= 3
                            || prefix.ends_with("metallic=")
                            || prefix.ends_with("roughness=")
                        {
                            params.push(ScriptParam {
                                label,
                                value: val,
                                min,
                                max,
                                byte_start: line_offset + start,
                                byte_end: line_offset + i,
                            });
                        }
                    }
                    continue;
                }
            }
            i += 1;
        }
        line_offset += line.len();
    }
    params
}

/// Replace one extracted [`ScriptParam`] literal inside `script` with `next_val`.
#[must_use]
pub fn replace_script_param(script: &str, param: &ScriptParam, next_val: f64) -> String {
    if param.byte_start > param.byte_end || param.byte_end > script.len() {
        return script.to_owned();
    }
    let clamped = next_val.clamp(param.min, param.max);
    let mut out = String::with_capacity(script.len() + 8);
    out.push_str(&script[..param.byte_start]);
    let _ = write!(out, "{clamped:.2}");
    out.push_str(&script[param.byte_end..]);
    out
}

/// Generate a steered batch of `count` candidates from 0, 1, or 2+ parent genomes.
#[must_use]
pub fn spawn_generation_steered(
    prompt: &str,
    count: usize,
    parents: &[Genome],
    taste: &TasteModel,
    temp: MutationTemp,
    seed: u64,
    steer: &str,
) -> Vec<Candidate> {
    let mut cands = spawn_generation_multi(prompt, count, parents, taste, temp, seed);
    let trimmed = steer.trim();
    if trimmed.is_empty() {
        return cands;
    }
    let mut rng = Rng::new(seed ^ 0x51A7_EED1);
    for (i, c) in cands.iter_mut().enumerate() {
        apply_steering_to_genome(&mut c.genome, trimmed);
        if i > 0 {
            c.genome = c.genome.mutate(temp.sigma() * 0.45, &mut rng);
            apply_steering_to_genome(&mut c.genome, trimmed);
        }
        c.script = c.genome.to_sculta(prompt);
        c.label = format!("{trimmed} · {}", c.genome.tag());
    }
    cands
}

/// Perturb floating-point numeric literals in an arbitrary hand-edited Sculta-Pipe script
/// while preserving comments, strings, identifiers, and integer counts (`segs=`, `rings=`).
#[cfg(test)]
#[must_use]
pub fn mutate_raw_script(script: &str, temp: MutationTemp, seed: u64) -> String {
    mutate_raw_script_steered(script, temp, seed, "")
}

/// Steered variant of [`mutate_raw_script`] biasing X/Y/metallic/roughness according to `steer`.
#[must_use]
pub fn mutate_raw_script_steered(
    script: &str,
    temp: MutationTemp,
    seed: u64,
    steer: &str,
) -> String {
    let mut rng = Rng::new(seed);
    let rel_scale = match temp {
        MutationTemp::Tight => 0.08,
        MutationTemp::Balanced => 0.18,
        MutationTemp::Wild => 0.34,
    };
    let s = steer.to_ascii_lowercase();
    let bias_x = if s.contains("wide") || s.contains("chunk") {
        1.24
    } else if s.contains("sleek") || s.contains("narrow") {
        0.84
    } else {
        1.0
    };
    let bias_y = if s.contains("sleek") || s.contains("long") || s.contains("tall") {
        1.22
    } else if s.contains("chunk") {
        0.90
    } else {
        1.0
    };
    // Keep one consistent global aspect/color shift per variant so symmetry looks intentional.
    let global_x = (1.0 + rng.signed() * rel_scale) * bias_x;
    let global_y = (1.0 + rng.signed() * rel_scale) * bias_y;
    let global_hue_shift = [
        rng.signed() * rel_scale * 0.45,
        rng.signed() * rel_scale * 0.45,
        rng.signed() * rel_scale * 0.45,
    ];

    let mut out = String::with_capacity(script.len() + 64);
    for (line_idx, line) in script.lines().enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            out.push_str(line);
            continue;
        }
        out.push_str(&mutate_script_line(
            line,
            rel_scale,
            global_x,
            global_y,
            global_hue_shift,
            &mut rng,
        ));
    }
    out
}

fn mutate_script_line(
    line: &str,
    rel_scale: f64,
    global_x: f64,
    global_y: f64,
    hue_shift: [f64; 3],
    rng: &mut Rng,
) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + 16);
    let mut i = 0;
    let mut in_quote = false;
    let mut in_mat = false;
    let mut mat_color_idx = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quote = !in_quote;
            out.push('"');
            i += 1;
            continue;
        }
        if !in_quote && b == b'#' {
            out.push_str(&line[i..]);
            break;
        }
        if !in_quote && line[i..].starts_with("mat(") {
            in_mat = true;
            mat_color_idx = 0;
        }
        if !in_quote {
            let prev = if i > 0 { bytes[i - 1] } else { b' ' };
            let starts_num = (b.is_ascii_digit()
                || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
                && !prev.is_ascii_alphanumeric()
                && prev != b'_';
            if starts_num {
                let start = i;
                if b == b'-' {
                    i += 1;
                }
                let mut has_dot = false;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    if bytes[i] == b'.' {
                        has_dot = true;
                    }
                    i += 1;
                }
                let token = &line[start..i];
                // Only perturb decimals (never integer segment counts or zero origins like `z0=0`).
                if has_dot && let Ok(val) = token.parse::<f64>() {
                    let next_val = if in_mat {
                        if mat_color_idx < 3 {
                            let v = (val + hue_shift[mat_color_idx]).clamp(0.04, 0.96);
                            mat_color_idx += 1;
                            v
                        } else {
                            (val + rng.signed() * rel_scale * 0.5).clamp(0.06, 0.94)
                        }
                    } else if val.abs() < 0.05 {
                        val
                    } else {
                        let scale = if (start + line.len()).is_multiple_of(2) {
                            global_x
                        } else {
                            global_y
                        };
                        let jitter = 1.0 + rng.signed() * rel_scale * 0.35;
                        let candidate = val * scale * jitter;
                        // Preserve sign so positive radii/dimensions never flip negative.
                        if val > 0.0 {
                            candidate.max(0.04)
                        } else {
                            candidate.min(-0.04)
                        }
                    };
                    let _ = write!(out, "{next_val:.2}");
                    continue;
                }
                out.push_str(token);
                continue;
            }
        }
        out.push(b as char);
        i += 1;
    }
    out
}

/// Tiny deterministic SplitMix64 PRNG.
#[derive(Debug, Clone, Copy)]
pub struct Rng(u64);

impl Rng {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    #[must_use]
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform value in `[0.0, 1.0)`.
    #[must_use]
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    /// Triangular-distributed value in `[-1.0, 1.0]`.
    #[must_use]
    pub fn signed(&mut self) -> f64 {
        self.unit() - self.unit()
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn pick_bin(t: f64, bins: usize) -> usize {
    ((t.clamp(0.0, 0.999_999) * bins as f64) as usize).min(bins.saturating_sub(1))
}

fn hash_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use sculta_core::Scene;
    use sculta_lang::{Dialect, eval_script};

    #[test]
    fn all_archetypes_emit_valid_watertight_sculta() {
        let prompts = [
            "spaceship",
            "mech",
            "drone",
            "rover",
            "tower",
            "chair",
            "blaster",
            "stealth helmet",
            "retro red synth",
            "ceramic vase",
            "glowing crystal",
            "brutalist concrete arch with neon core and halo",
        ];
        let taste = TasteModel::new();
        for (pi, prompt) in prompts.iter().enumerate() {
            let candidates = spawn_generation(
                prompt,
                4,
                None,
                &taste,
                MutationTemp::Balanced,
                42 + pi as u64,
            );
            assert_eq!(candidates.len(), 4);
            for c in candidates {
                let mut scene = Scene::new();
                scene.strict_manifold = true;
                let res = eval_script(&mut scene, Dialect::Pipe, &c.script);
                assert!(
                    res.is_ok(),
                    "prompt={prompt} label={} failed: {:?}\n{}",
                    c.label,
                    res.err(),
                    c.script
                );
            }
        }
    }

    #[test]
    fn crossover_and_raw_script_mutation_emit_valid_watertight_sculta() {
        let taste = TasteModel::new();
        let gen1 = spawn_generation("spaceship", 4, None, &taste, MutationTemp::Balanced, 7);
        let parents = [gen1[0].genome, gen1[2].genome];
        let bred =
            spawn_generation_multi("spaceship", 4, &parents, &taste, MutationTemp::Balanced, 99);
        assert_eq!(bred.len(), 4);
        assert!(bred[0].label.starts_with("cross"));
        for c in &bred {
            let mut scene = Scene::new();
            scene.strict_manifold = true;
            assert!(eval_script(&mut scene, Dialect::Pipe, &c.script).is_ok());
        }

        let mutated = mutate_raw_script(&gen1[0].script, MutationTemp::Balanced, 123);
        assert_ne!(mutated, gen1[0].script);
        let mut scene = Scene::new();
        scene.strict_manifold = true;
        assert!(
            eval_script(&mut scene, Dialect::Pipe, &mutated).is_ok(),
            "mutated script failed:\n{mutated}"
        );

        let steered = spawn_generation_steered(
            "spaceship",
            4,
            &[gen1[0].genome],
            &taste,
            MutationTemp::Balanced,
            202,
            "wider metallic",
        );
        assert_eq!(steered.len(), 4);
        assert!(steered[0].genome.genes[4] >= gen1[0].genome.genes[4]);

        let params = extract_script_params(&gen1[0].script, 6);
        assert!(!params.is_empty());
        let tweaked = replace_script_param(&gen1[0].script, &params[0], params[0].value * 1.15);
        let mut scene2 = Scene::new();
        scene2.strict_manifold = true;
        assert!(eval_script(&mut scene2, Dialect::Pipe, &tweaked).is_ok());
    }
}
