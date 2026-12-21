//! Declarative Rune UI for Sculta Grid, styled to match NEN (`wrong-nebula/nen`)
//! and Conductor: monochrome `paper` / `ink` themes, crisp 1px hairlines, 3px radii,
//! 38px native macOS titlebar, 24px statusbar, 324px 3-tab sidebar (`taste` / `inspector` / `llm`),
//! lowercase monospace chrome, and embedded `nen-icons`.

use crate::engine::{ExecBackend, ViewMode};
use crate::icons::Icon;
use crate::llm::{
    ApiKind, DEFAULT_LLAMACPP_ENDPOINT, DEFAULT_OLLAMA_ENDPOINT, DEFAULT_OMLX_ENDPOINT,
    GenerationMode,
};
use crate::synth::{GENE_SLIDERS, MutationTemp, STEER_PRESETS};
use crate::{
    Cell, CellSource, CellState, DrawerTab, GRID_PRESETS, MAX_GRID, MIN_GRID, State, StudioTheme,
};
use rune::tok::TextStyle;
use rune::{
    Color, Cursor, Cx, Drag, El, Key, KeyEvent, MagnifyEvent, Phase, ScrollSpec, SurfaceFit, Tx,
    WheelEvent, auto_grow, col, el, row, spacer, text, text_input,
};

// Exact typography tokens from `wrong-nebula/nen/src/styles.css`.
const FONT_BODY: TextStyle = TextStyle::new(11.5, 400.0).lh(16.0);
const FONT_INPUT: TextStyle = TextStyle::new(11.5, 400.0).mono();
const FONT_BTN: TextStyle = TextStyle::new(11.0, 400.0).mono();
const FONT_BTN_ACTIVE: TextStyle = TextStyle::new(11.0, 500.0).mono();
const FONT_CHIP: TextStyle = TextStyle::new(10.5, 400.0).mono();
const FONT_META: TextStyle = TextStyle::new(10.0, 400.0).mono();
const FONT_SECTION: TextStyle = TextStyle::new(10.0, 500.0).mono().tracking(0.8);
const FONT_CODE: TextStyle = TextStyle::new(10.0, 400.0).mono().lh(15.0);

pub const TITLEBAR_H: f32 = 38.0;
const SUBBAR_H: f32 = 32.0;
const STEERBAR_H: f32 = 28.0;
pub const LINEAGE_H: f32 = 64.0;
const STATUSBAR_H: f32 = 24.0;
pub const SIDEBAR_W: f32 = 324.0;
pub const CHROME_TOTAL_H: f32 = TITLEBAR_H + SUBBAR_H + STEERBAR_H + STATUSBAR_H;

#[derive(Debug, Clone, Copy)]
struct Tokens {
    bg_canvas: Color,
    bg_panel: Color,
    bg_surface: Color,
    bg_elevated: Color,
    border_subtle: Color,
    border_strong: Color,
    border_ink: Color,
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    inverted_bg: Color,
    inverted_fg: Color,
    viewport_bg: Color,
    danger: Color,
}

fn tokens(theme: StudioTheme) -> Tokens {
    match theme {
        StudioTheme::Paper => Tokens {
            bg_canvas: rgb(0xF4, 0xF4, 0xF2),
            bg_panel: rgb(0xFB, 0xFB, 0xFB),
            bg_surface: rgb(0xFF, 0xFF, 0xFF),
            bg_elevated: rgb(0xF1, 0xF1, 0xEF),
            border_subtle: rgb(0xE5, 0xE5, 0xE2),
            border_strong: rgb(0xCC, 0xCC, 0xCA),
            border_ink: rgb(0x16, 0x16, 0x16),
            text_primary: rgb(0x16, 0x16, 0x16),
            text_secondary: rgb(0x5A, 0x5A, 0x5A),
            text_muted: rgb(0x76, 0x76, 0x76),
            inverted_bg: rgb(0x16, 0x16, 0x16),
            inverted_fg: rgb(0xFB, 0xFB, 0xFB),
            viewport_bg: rgb(0xF4, 0xF4, 0xF2),
            danger: rgb(0x99, 0x1B, 0x1B),
        },
        StudioTheme::Ink => Tokens {
            bg_canvas: rgb(0x0A, 0x0A, 0x0A),
            bg_panel: rgb(0x0F, 0x0F, 0x0F),
            bg_surface: rgb(0x14, 0x14, 0x14),
            bg_elevated: rgb(0x1B, 0x1B, 0x1B),
            border_subtle: rgb(0x24, 0x24, 0x24),
            border_strong: rgb(0x3A, 0x3A, 0x3A),
            border_ink: rgb(0xF3, 0xF3, 0xF1),
            text_primary: rgb(0xF3, 0xF3, 0xF1),
            text_secondary: rgb(0xA1, 0xA1, 0xA1),
            text_muted: rgb(0x78, 0x78, 0x78),
            inverted_bg: rgb(0xF3, 0xF3, 0xF1),
            inverted_fg: rgb(0x0A, 0x0A, 0x0A),
            viewport_bg: rgb(0x14, 0x14, 0x14),
            danger: rgb(0xF8, 0x71, 0x71),
        },
    }
}

fn srgb_ch(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: srgb_ch(r),
        g: srgb_ch(g),
        b: srgb_ch(b),
        a: 1.0,
    }
}

/// Build the complete root element tree for the current frame.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tokens(s.theme);
    cx.caption_color(t.text_primary);
    cx.titlebar_height(TITLEBAR_H);
    let chrome = cx.chrome_insets();
    let (win_w, win_h) = cx.window_size();
    let sidebar_w = if s.drawer == DrawerTab::Closed {
        0.0
    } else {
        SIDEBAR_W
    };
    let avail_w = (win_w - sidebar_w - 20.0).max(200.0);
    let lineage_h = if s.lineage.is_empty() { 0.0 } else { LINEAGE_H };
    let avail_h = (win_h - CHROME_TOTAL_H - lineage_h - 20.0).max(160.0);

    let mut main_col = col()
        .key("main-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.bg_canvas)
        .child(viewport_subbar(s, t))
        .child(steer_bar(s, t))
        .child(viewport_grid(s, t, avail_w, avail_h));
    if !s.lineage.is_empty() {
        main_col = main_col.child(lineage_strip(s, t));
    }

    let mut workspace = row()
        .key("workspace")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(main_col);

    if s.drawer != DrawerTab::Closed {
        workspace = workspace.child(sidebar(s, t));
    }

    col()
        .key("studio-shell")
        .w_full()
        .h_full()
        .fill(t.bg_canvas)
        .on_layout(|s: &mut State, rect: [f32; 4]| {
            s.handle_window_layout(rect[2], rect[3]);
        })
        .child(titlebar(s, t, chrome.leading, chrome.trailing))
        .child(workspace)
        .child(statusbar(s, t))
}

fn titlebar(s: &State, t: Tokens, leading_inset: f32, trailing_inset: f32) -> El {
    let gen_chip = row()
        .key("gen-chip")
        .h(22.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .child(s.icons.view(Icon::Variants, 11.0, t.text_secondary))
        .child(
            text(format!("gen {}", s.generation))
                .font(FONT_CHIP)
                .color(t.text_secondary),
        );

    let undo_btn = ghost_icon_btn("btn-undo", s, t, Icon::Undo, 12.0, s.can_undo(), |s| {
        s.undo();
    });

    let prompt_wrap = row()
        .key("prompt-wrap")
        .grow(1.0)
        .shrink()
        .min_w(160.0)
        .h(24.0)
        .px(7.0)
        .gap(6.0)
        .center_y()
        .radius(3.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .hover_border(t.border_strong)
        .child(s.icons.view(Icon::Search, 11.0, t.text_muted))
        .child(
            text_input(&s.prompt_input, FONT_INPUT)
                .key("prompt-input")
                .label("Shape prompt")
                .placeholder("spaceship, mech, drone, chair… (⌘k)", t.text_muted)
                .color(t.text_primary)
                .grow(1.0)
                .shrink()
                .min_w(80.0)
                .h(22.0)
                .py(3.0)
                .center_y()
                .on_edit(|s: &mut State| &mut s.prompt_input)
                .on_submit(|s: &mut State, _| s.generate_fresh()),
        );

    let gen_btn = row()
        .key("btn-generate")
        .h(24.0)
        .px(9.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .fill(t.inverted_bg)
        .border(1.0, t.inverted_bg)
        .cursor(Cursor::Pointer)
        .child(s.icons.view(Icon::Play, 10.0, t.inverted_fg))
        .child(text("generate").font(FONT_BTN).color(t.inverted_fg))
        .on_press(|s: &mut State| s.generate_fresh());

    let mode_label = match s.mode {
        GenerationMode::Parametric => "parametric".to_owned(),
        GenerationMode::LocalLlm => {
            let pool = s.llm_cfg.active_arena_pool(&s.detected_models);
            if s.llm_cfg.arena_enabled && pool.len() >= 2 {
                format!("arena:{}", pool.len())
            } else {
                format!("llm:{}", s.llm_cfg.model)
            }
        }
    };
    let mode_chip = chip_btn(
        "btn-mode",
        s,
        t,
        Icon::Planner,
        mode_label,
        s.mode == GenerationMode::LocalLlm,
        |s| s.toggle_mode(),
    );

    let theme_btn = row()
        .key("btn-theme")
        .h(24.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .hover_fill(t.bg_elevated)
        .cursor(Cursor::Pointer)
        .child(s.icons.view(Icon::Contrast, 11.0, t.text_secondary))
        .child(text(s.theme.label()).font(FONT_BTN).color(t.text_secondary))
        .on_press(|s: &mut State| s.toggle_theme());

    let signals = s.taste.total_signals();
    let taste_label = if signals > 0 {
        format!("taste ({signals})")
    } else {
        "taste".to_owned()
    };
    let taste_btn = outline_btn(
        "btn-taste",
        s,
        t,
        Icon::Bookmark,
        taste_label,
        s.drawer == DrawerTab::Taste,
        |s| s.toggle_drawer(DrawerTab::Taste),
    );

    let insp_btn = outline_btn(
        "btn-inspector",
        s,
        t,
        Icon::Properties,
        "inspector".to_owned(),
        s.drawer == DrawerTab::Inspector,
        |s| s.toggle_drawer(DrawerTab::Inspector),
    );

    let llm_btn = outline_btn(
        "btn-llm-tab",
        s,
        t,
        Icon::Hotkeys,
        "llm".to_owned(),
        s.drawer == DrawerTab::Llm,
        |s| s.toggle_drawer(DrawerTab::Llm),
    );

    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pl(leading_inset + 12.0)
        .pr(trailing_inset + 12.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(gen_chip)
        .child(undo_btn)
        .child(sep(t))
        .child(prompt_wrap)
        .child(gen_btn)
        .child(sep(t))
        .child(mode_chip)
        .child(theme_btn)
        .child(taste_btn)
        .child(insp_btn)
        .child(llm_btn)
}

fn viewport_subbar(s: &State, t: Tokens) -> El {
    let compact_bar = s.drawer != DrawerTab::Closed;
    let mut grid_hdr = row()
        .gap(5.0)
        .pr(if compact_bar { 3.0 } else { 6.0 })
        .center_y()
        .child(s.icons.view(Icon::SplitViewport, 11.0, t.text_muted));
    if !compact_bar {
        grid_hdr = grid_hdr.child(text("grid").font(FONT_CHIP).color(t.text_muted));
    }
    let mut grid_group = row()
        .key("grid-group")
        .gap(2.0)
        .center_y()
        .child(grid_hdr)
        .child(step_btn(
            "grid-dec",
            t,
            "−",
            s.grid_count > MIN_GRID,
            |s| {
                s.set_grid_count(s.grid_count.saturating_sub(1));
            },
        ))
        .child(
            el().key("grid-val")
                .w(24.0)
                .h(20.0)
                .center()
                .radius(2.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .child(
                    text(s.grid_count.to_string())
                        .font(FONT_CHIP)
                        .color(t.text_primary),
                ),
        )
        .child(step_btn("grid-inc", t, "+", s.grid_count < MAX_GRID, |s| {
            s.set_grid_count(s.grid_count + 1);
        }))
        .child(el().w(if compact_bar { 3.0 } else { 6.0 }).h(1.0));

    for &preset in GRID_PRESETS {
        let active = s.grid_count == preset;
        grid_group = grid_group.child(seg_btn(
            format!("grid-p-{preset}"),
            t,
            preset.to_string(),
            active,
            move |s| s.set_grid_count(preset),
        ));
    }

    let mut mut_hdr = row()
        .gap(5.0)
        .pr(if compact_bar { 3.0 } else { 6.0 })
        .center_y()
        .child(s.icons.view(Icon::NodeMix, 11.0, t.text_muted));
    if !compact_bar {
        mut_hdr = mut_hdr.child(text("mutate").font(FONT_CHIP).color(t.text_muted));
    }
    let mut mutate_group = row().key("mutate-group").gap(2.0).center_y().child(mut_hdr);
    for temp in [
        MutationTemp::Tight,
        MutationTemp::Balanced,
        MutationTemp::Wild,
    ] {
        let lbl = temp.label().to_ascii_lowercase();
        mutate_group = mutate_group.child(seg_btn(
            format!("temp-{lbl}"),
            t,
            lbl,
            s.temp == temp,
            move |s| s.temp = temp,
        ));
    }

    let mut view_hdr = row()
        .gap(5.0)
        .pr(if compact_bar { 3.0 } else { 6.0 })
        .center_y()
        .child(s.icons.view(Icon::OrbitView, 11.0, t.text_muted));
    if !compact_bar {
        view_hdr = view_hdr.child(text("view").font(FONT_CHIP).color(t.text_muted));
    }
    let mut view_group = row().key("view-group").gap(2.0).center_y().child(view_hdr);
    for vm in [
        ViewMode::Iso,
        ViewMode::Quad,
        ViewMode::Front,
        ViewMode::Top,
    ] {
        let lbl = vm.label().to_ascii_lowercase();
        view_group = view_group.child(seg_btn(
            format!("view-{lbl}"),
            t,
            lbl,
            s.view_mode == vm,
            move |s| s.set_view_mode(vm),
        ));
    }

    let mut bar = row()
        .key("viewport-subbar")
        .w_full()
        .h(SUBBAR_H)
        .px(if compact_bar { 8.0 } else { 12.0 })
        .gap(if compact_bar { 6.0 } else { 10.0 })
        .center_y()
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(grid_group)
        .child(sep(t))
        .child(mutate_group);

    let pinned = s.pinned_count();
    if pinned >= 2 {
        bar = bar
            .child(sep(t))
            .child(
                row()
                    .key("btn-breed")
                    .h(20.0)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .radius(2.0)
                    .fill(t.inverted_bg)
                    .cursor(Cursor::Pointer)
                    .child(s.icons.view(Icon::Merge, 10.0, t.inverted_fg))
                    .child(
                        text(format!("breed ({pinned})"))
                            .font(FONT_BTN_ACTIVE)
                            .color(t.inverted_fg),
                    )
                    .on_press(|s: &mut State| s.breed_pinned()),
            )
            .child(seg_btn(
                "btn-clear-pins",
                t,
                "clear".to_owned(),
                false,
                |s| s.clear_pins(),
            ));
    }

    let sync_btn = row()
        .key("btn-sync-orbit")
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(2.0)
        .fill(if s.sync_orbit {
            t.inverted_bg
        } else {
            t.bg_surface
        })
        .border(
            1.0,
            if s.sync_orbit {
                t.inverted_bg
            } else {
                t.border_subtle
            },
        )
        .hover_border(if s.sync_orbit {
            t.inverted_bg
        } else {
            t.border_strong
        })
        .cursor(Cursor::Pointer)
        .child(s.icons.view(
            Icon::OrbitView,
            10.0,
            if s.sync_orbit {
                t.inverted_fg
            } else {
                t.text_secondary
            },
        ))
        .child(
            text("sync")
                .font(if s.sync_orbit {
                    FONT_BTN_ACTIVE
                } else {
                    FONT_CHIP
                })
                .color(if s.sync_orbit {
                    t.inverted_fg
                } else {
                    t.text_secondary
                }),
        )
        .on_press(|s: &mut State| s.toggle_sync_orbit());

    let can_diff = s.can_compare();
    let mut diff_btn = row()
        .key("btn-compare-ghost")
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(2.0)
        .fill(if s.compare_ghost {
            t.inverted_bg
        } else {
            t.bg_surface
        })
        .border(
            1.0,
            if s.compare_ghost {
                t.inverted_bg
            } else {
                t.border_subtle
            },
        )
        .child(s.icons.view(
            Icon::Compare,
            10.0,
            if s.compare_ghost {
                t.inverted_fg
            } else if can_diff {
                t.text_secondary
            } else {
                t.border_strong
            },
        ))
        .child(
            text("diff")
                .font(if s.compare_ghost {
                    FONT_BTN_ACTIVE
                } else {
                    FONT_CHIP
                })
                .color(if s.compare_ghost {
                    t.inverted_fg
                } else if can_diff {
                    t.text_secondary
                } else {
                    t.border_strong
                }),
        );
    if can_diff || s.compare_ghost {
        diff_btn = diff_btn
            .hover_border(if s.compare_ghost {
                t.inverted_bg
            } else {
                t.border_strong
            })
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State| s.toggle_compare());
    }

    let spin_btn = row()
        .key("btn-turntable-spin")
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(2.0)
        .fill(if s.turntable_spin {
            t.inverted_bg
        } else {
            t.bg_surface
        })
        .border(
            1.0,
            if s.turntable_spin {
                t.inverted_bg
            } else {
                t.border_subtle
            },
        )
        .hover_border(if s.turntable_spin {
            t.inverted_bg
        } else {
            t.border_strong
        })
        .cursor(Cursor::Pointer)
        .child(
            text("spin")
                .font(if s.turntable_spin {
                    FONT_BTN_ACTIVE
                } else {
                    FONT_CHIP
                })
                .color(if s.turntable_spin {
                    t.inverted_fg
                } else {
                    t.text_secondary
                }),
        )
        .on_press(|s: &mut State| s.toggle_spin());

    let export_grid_btn = row()
        .key("btn-export-grid")
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(2.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .hover_border(t.border_strong)
        .cursor(Cursor::Pointer)
        .child(s.icons.view(Icon::Export, 10.0, t.text_secondary))
        .child(
            text(if pinned >= 2 { "batch" } else { "sheet" })
                .font(FONT_CHIP)
                .color(t.text_secondary),
        )
        .on_press(|s: &mut State| s.export_grid());

    bar.child(spacer())
        .child(sync_btn)
        .child(spin_btn)
        .child(diff_btn)
        .child(export_grid_btn)
        .child(sep(t))
        .child(view_group)
}

fn steer_bar(s: &State, t: Tokens) -> El {
    let mut chips = row().gap(3.0).center_y();
    for &preset in STEER_PRESETS {
        let active = s.active_steer.eq_ignore_ascii_case(preset);
        chips = chips.child(seg_btn(
            format!("steer-{preset}"),
            t,
            preset.to_owned(),
            active,
            move |s| s.mutate_with_steer(preset),
        ));
    }

    let steer_field = text_input(&s.steer_input, FONT_META)
        .key("steer-input")
        .label("Directional mutation refinement")
        .placeholder("refine lineage (e.g. wider brutalist)…", t.text_muted)
        .color(t.text_primary)
        .grow(1.0)
        .shrink()
        .min_w(120.0)
        .h(20.0)
        .px(6.0)
        .py(2.0)
        .center_y()
        .radius(2.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .focus_border(t.border_ink)
        .on_edit(|s: &mut State| &mut s.steer_input)
        .on_submit(|s: &mut State, _| {
            let dir = s.steer_input.text.clone();
            s.mutate_with_steer(&dir);
        });

    row()
        .key("steer-bar")
        .w_full()
        .h(STEERBAR_H)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(text("steer").font(FONT_CHIP).color(t.text_muted))
        .child(chips)
        .child(sep(t))
        .child(steer_field)
        .child(seg_btn("steer-apply", t, "apply".to_owned(), false, |s| {
            let dir = s.steer_input.text.clone();
            s.mutate_with_steer(&dir);
        }))
}

fn lineage_strip(s: &State, t: Tokens) -> El {
    let mut nodes = row().gap(6.0).center_y();
    for (idx, node) in s.lineage.iter().enumerate() {
        let id = node.id;
        if idx > 0 {
            nodes = nodes.child(text("→").font(FONT_META).color(t.text_muted));
        }
        let thumb_el = if node.has_thumb {
            el().size(40.0, 40.0)
                .radius(2.0)
                .clip_rounded(2.0)
                .fill(t.viewport_bg)
                .border(1.0, t.border_subtle)
                .pixels_fit(&node.thumb, SurfaceFit::Fit)
        } else {
            el().size(40.0, 40.0)
                .radius(2.0)
                .fill(t.viewport_bg)
                .border(1.0, t.border_subtle)
        };
        nodes = nodes.child(
            row()
                .key(format!("lin-node-{id}"))
                .h(48.0)
                .px(5.0)
                .gap(6.0)
                .center_y()
                .radius(3.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .hover_border(t.border_ink)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .child(thumb_el)
                        .child(
                            col()
                                .gap(2.0)
                                .child(
                                    text(format!("g{}", node.generation))
                                        .font(FONT_BTN_ACTIVE)
                                        .color(t.text_primary),
                                )
                                .child(
                                    text(truncate_str(&node.label, 14))
                                        .font(FONT_META)
                                        .color(t.text_secondary),
                                ),
                        )
                        .on_press(move |s: &mut State| s.branch_from_lineage(id)),
                )
                .child(micro_icon(
                    format!("lin-cross-{id}"),
                    s,
                    t,
                    Icon::Merge,
                    false,
                    true,
                    move |s| s.cross_with_lineage(id),
                )),
        );
    }

    row()
        .key("lineage-strip")
        .w_full()
        .h(LINEAGE_H)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(t.bg_panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .child(
            col()
                .gap(2.0)
                .child(text("LINEAGE").font(FONT_SECTION).color(t.text_muted))
                .child(text("click to branch").font(FONT_META).color(t.text_muted)),
        )
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(0.0)
                .h_full()
                .center_y()
                .clip_rounded(0.0)
                .child(nodes),
        )
}

fn viewport_grid(s: &State, t: Tokens, avail_w: f32, avail_h: f32) -> El {
    let count = s.cells.len().max(1);
    let (cols, rows) = grid_dims(count, avail_w, avail_h);
    let gap = if count <= 4 {
        10.0
    } else if count <= 10 {
        8.0
    } else {
        6.0
    };

    let mut grid = col()
        .key("viewport-grid")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .padding(10.0)
        .gap(gap);

    for r in 0..rows {
        let mut line = row()
            .key(format!("grid-row-{r}"))
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .gap(gap);
        for c in 0..cols {
            let idx = r * cols + c;
            if let Some(cell) = s.cells.get(idx) {
                line = line.child(cell_card(s, t, cell, idx, count));
            } else {
                line = line.child(el().grow(1.0).shrink().h_full().min_w(0.0));
            }
        }
        grid = grid.child(line);
    }

    grid
}

fn cell_card(s: &State, t: Tokens, cell: &Cell, index: usize, total: usize) -> El {
    let inspected = s.drawer == DrawerTab::Inspector && s.inspected_index == Some(index);
    let compact = total >= 9 || (s.drawer != DrawerTab::Closed && total >= 6);

    let (mark_color, score_text, stats_text, source_badge, is_ready) = match &cell.state {
        CellState::Loading {
            message, tokens, ..
        } => {
            let meta = if *tokens > 0 {
                format!("streaming · {tokens} tok")
            } else {
                message.to_ascii_lowercase()
            };
            (t.border_strong, None, meta, "wait", false)
        }
        CellState::Ready {
            stats,
            features,
            elapsed_ms,
            source,
            ..
        } => {
            let mark = if !stats.watertight || matches!(source, CellSource::LlmFallback) {
                t.border_strong
            } else {
                t.inverted_bg
            };
            let score = (s.taste.total_signals() > 0).then(|| {
                let v = s.taste.score(features);
                format!("{v:+.2}")
            });
            let meta = if compact {
                format!("{}p · {}f", stats.part_count, stats.faces)
            } else {
                format!(
                    "{}p · {}f · {:.1}ms",
                    stats.part_count, stats.faces, elapsed_ms
                )
            };
            (mark, score, meta, source.badge(), true)
        }
        CellState::Error { message, .. } => {
            (t.danger, None, truncate_str(message, 42), "err", false)
        }
    };

    let mut header = row()
        .key(format!("cell-hdr-{}", cell.id))
        .w_full()
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(el().size(6.0, 6.0).fill(mark_color))
        .child(
            text(format!("{:02}", index + 1))
                .font(FONT_BTN_ACTIVE)
                .color(t.text_primary),
        )
        .child(
            text(cell.label.clone())
                .font(FONT_META)
                .color(t.text_secondary)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );

    if cell.pinned {
        header = header.child(
            row()
                .px(4.0)
                .py(1.0)
                .gap(3.0)
                .center_y()
                .radius(2.0)
                .fill(t.inverted_bg)
                .child(s.icons.view(Icon::Pin, 9.0, t.inverted_fg))
                .child(text("pin").font(FONT_META).color(t.inverted_fg)),
        );
    }

    if let Some(sc) = score_text {
        header = header.child(
            el().px(5.0)
                .py(1.0)
                .radius(2.0)
                .fill(t.bg_elevated)
                .border(1.0, t.border_subtle)
                .child(text(sc).font(FONT_META).color(t.text_primary)),
        );
    }

    if let Some(model) = &cell.model_name
        && (!compact || s.llm_cfg.arena_enabled)
    {
        header = header.child(
            el().px(4.0)
                .py(1.0)
                .radius(2.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .child(
                    text(truncate_str(model, 16))
                        .font(FONT_META)
                        .color(t.text_secondary),
                ),
        );
    }

    if !compact {
        header = header.child(text(source_badge).font(FONT_META).color(t.text_muted));
    }

    let viewport_content = if cell.has_pixels {
        el().key(format!("cell-px-{}", cell.id))
            .w_full()
            .h_full()
            .pixels_fit(&cell.pixels, SurfaceFit::Fit)
    } else {
        match &cell.state {
            CellState::Loading {
                message,
                stream_preview,
                tokens,
            } if !stream_preview.is_empty() => {
                let tail: Vec<&str> = stream_preview.lines().rev().take(7).collect();
                let snippet: String = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
                col()
                    .w_full()
                    .h_full()
                    .padding(10.0)
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(
                                text(message.to_ascii_lowercase())
                                    .font(FONT_META)
                                    .color(t.text_secondary),
                            )
                            .child(
                                text(format!("{tokens} tok"))
                                    .font(FONT_META)
                                    .color(t.text_primary),
                            ),
                    )
                    .child(text(snippet).font(FONT_CODE).color(t.text_muted).w_full())
            }
            CellState::Loading { message, .. } => {
                col().w_full().h_full().center().padding(12.0).child(
                    text(message.to_ascii_lowercase())
                        .font(FONT_CHIP)
                        .color(t.text_muted),
                )
            }
            CellState::Error { message, .. } => {
                col().w_full().h_full().center().padding(12.0).child(
                    text(truncate_str(message, 90))
                        .font(FONT_CHIP)
                        .color(t.danger),
                )
            }
            CellState::Ready { .. } => col()
                .w_full()
                .h_full()
                .center()
                .padding(12.0)
                .child(text("rendering…").font(FONT_CHIP).color(t.text_muted)),
        }
    };

    let mut viewport = el()
        .key(format!("cell-vp-{}", cell.id))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .fill(t.viewport_bg)
        .clip_rounded(0.0)
        .child(viewport_content);

    if is_ready {
        viewport = viewport
            .cursor(Cursor::Pointer)
            .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                s.handle_cell_drag(index, drag, tx);
            })
            .on_wheel(move |s: &mut State, ev: WheelEvent, tx: &mut Tx| {
                s.handle_cell_wheel(index, ev, tx)
            })
            .on_magnify(move |s: &mut State, ev: MagnifyEvent, tx: &mut Tx| {
                s.handle_cell_magnify(index, ev, tx)
            });
    }

    let is_quad = cell.effective_view(s.view_mode) == ViewMode::Quad;
    let narrow = total >= 9 && s.drawer != DrawerTab::Closed;
    let footer = row()
        .key(format!("cell-ftr-{}", cell.id))
        .w_full()
        .h(24.0)
        .px(6.0)
        .gap(2.0)
        .center_y()
        .fill(t.bg_panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .child(
            text(stats_text)
                .font(FONT_META)
                .color(if matches!(cell.state, CellState::Error { .. }) {
                    t.danger
                } else {
                    t.text_muted
                })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(micro_icon(
            format!("cell-pin-{}", cell.id),
            s,
            t,
            Icon::Pin,
            cell.pinned,
            is_ready,
            move |s| s.toggle_pin(index),
        ))
        .child(micro_icon(
            format!("cell-rej-{}", cell.id),
            s,
            t,
            Icon::Clear,
            false,
            is_ready,
            move |s| s.reject_cell(index),
        ))
        .child(if narrow {
            micro_icon(
                format!("cell-quad-{}", cell.id),
                s,
                t,
                Icon::OrthoViews,
                is_quad,
                is_ready,
                move |s| s.toggle_cell_quad(index),
            )
        } else {
            micro_action(
                format!("cell-quad-{}", cell.id),
                s,
                t,
                Icon::OrthoViews,
                if is_quad { "iso" } else { "quad" },
                is_ready,
                move |s| s.toggle_cell_quad(index),
            )
        })
        .child(if narrow {
            micro_icon(
                format!("cell-code-{}", cell.id),
                s,
                t,
                Icon::Properties,
                inspected,
                cell.script().is_some(),
                move |s| s.inspect_cell(index),
            )
        } else {
            micro_action(
                format!("cell-code-{}", cell.id),
                s,
                t,
                Icon::Properties,
                "code",
                cell.script().is_some(),
                move |s| s.inspect_cell(index),
            )
        })
        .child(if narrow {
            micro_icon(
                format!("cell-exp-{}", cell.id),
                s,
                t,
                Icon::Export,
                false,
                is_ready,
                move |s| s.export_cell(index, "glb"),
            )
        } else {
            micro_action(
                format!("cell-exp-{}", cell.id),
                s,
                t,
                Icon::Export,
                "glb",
                is_ready,
                move |s| s.export_cell(index, "glb"),
            )
        });

    let emphasized = inspected || cell.pinned;
    col()
        .key(format!("cell-card-{}", cell.id))
        .grow(1.0)
        .shrink()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .radius(3.0)
        .clip_rounded(3.0)
        .fill(t.bg_surface)
        .border(
            if emphasized { 1.5 } else { 1.0 },
            if emphasized {
                t.border_ink
            } else {
                t.border_subtle
            },
        )
        .hover_border(t.border_ink)
        .child(header)
        .child(viewport)
        .child(footer)
}

fn sidebar(s: &State, t: Tokens) -> El {
    let tabs = row()
        .key("sidebar-tabs")
        .w_full()
        .h(32.0)
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(sidebar_tab(
            "tab-taste",
            s,
            t,
            Icon::Bookmark,
            "taste",
            s.drawer == DrawerTab::Taste,
            |s| s.drawer = DrawerTab::Taste,
        ))
        .child(sidebar_tab(
            "tab-inspector",
            s,
            t,
            Icon::Properties,
            "inspect",
            s.drawer == DrawerTab::Inspector,
            |s| {
                if s.inspected_index.is_none() && !s.cells.is_empty() {
                    s.inspect_cell(0);
                } else {
                    s.drawer = DrawerTab::Inspector;
                }
            },
        ))
        .child(sidebar_tab(
            "tab-llm",
            s,
            t,
            Icon::Hotkeys,
            "llm",
            s.drawer == DrawerTab::Llm,
            |s| s.drawer = DrawerTab::Llm,
        ))
        .child(
            el().key("drawer-close")
                .w(28.0)
                .h_full()
                .center()
                .hover_fill(t.bg_elevated)
                .cursor(Cursor::Pointer)
                .child(s.icons.view(Icon::Clear, 11.0, t.text_muted))
                .on_press(|s: &mut State| s.drawer = DrawerTab::Closed),
        );

    let content = match s.drawer {
        DrawerTab::Taste => taste_panel(s, t),
        DrawerTab::Inspector => inspector_panel(s, t),
        DrawerTab::Llm => llm_panel(s, t),
        DrawerTab::Closed => el(),
    };

    col()
        .key("inspector-sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .fill(t.bg_panel)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.border_subtle)
        .child(tabs)
        .child(content)
}

fn sidebar_tab(
    key: &str,
    s: &State,
    t: Tokens,
    icon: Icon,
    label: &str,
    active: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let fg = if active { t.text_primary } else { t.text_muted };
    let mut tab = row()
        .key(key)
        .grow(1.0)
        .h_full()
        .center()
        .gap(4.0)
        .fill(if active { t.bg_surface } else { t.bg_panel })
        .hover_fill(t.bg_elevated)
        .cursor(Cursor::Pointer)
        .child(s.icons.view(icon, 11.0, fg))
        .child(
            text(label)
                .font(if active { FONT_BTN_ACTIVE } else { FONT_BTN })
                .color(fg),
        )
        .on_press(on_press);
    if active {
        tab = tab.border_sides([0.0, 0.0, 1.5, 0.0], t.border_ink);
    } else {
        tab = tab.border_sides([0.0, 1.0, 0.0, 0.0], t.border_subtle);
    }
    tab
}

fn taste_panel(s: &State, t: Tokens) -> El {
    let mut body = col()
        .key("taste-content")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .padding(12.0)
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    // Named taste profiles selector + creator
    let mut prof_chips = row().w_full().gap(4.0).flex_wrap();
    for prof in &s.available_profiles {
        let active = prof == &s.active_profile;
        let name = prof.clone();
        prof_chips = prof_chips.child(seg_btn(
            format!("prof-{prof}"),
            t,
            prof.clone(),
            active,
            move |s| s.switch_profile(&name),
        ));
    }
    let new_prof_input = text_input(&s.new_profile_edit, FONT_INPUT)
        .key("new-profile-input")
        .label("New taste profile name")
        .placeholder("new profile (e.g. sci-fi)…", t.text_muted)
        .color(t.text_primary)
        .grow(1.0)
        .shrink()
        .min_w(80.0)
        .h(22.0)
        .px(6.0)
        .py(2.0)
        .center_y()
        .radius(2.0)
        .fill(t.bg_panel)
        .border(1.0, t.border_subtle)
        .focus_border(t.border_ink)
        .on_edit(|s: &mut State| &mut s.new_profile_edit)
        .on_submit(|s: &mut State, _| s.create_profile());

    let profile_card = section_card(t)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pb(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
                .child(text("PROFILES").font(FONT_SECTION).color(t.text_muted))
                .child(
                    text(s.active_profile.clone())
                        .font(FONT_META)
                        .color(t.text_primary),
                ),
        )
        .child(prof_chips)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(new_prof_input)
                .child(seg_btn("prof-add", t, "+ add".to_owned(), false, |s| {
                    s.create_profile();
                })),
        );
    body = body.child(profile_card);

    let summary_head = row()
        .w_full()
        .justify_between()
        .center_y()
        .pb(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(
            text("PREFERENCE MODEL")
                .font(FONT_SECTION)
                .color(t.text_muted),
        )
        .child(
            text(format!(
                "{} picks · {} rej",
                s.taste.total_picks, s.taste.total_rejects
            ))
            .font(FONT_META)
            .color(t.text_secondary),
        );

    let mut summary_card = section_card(t).child(summary_head);
    if s.taste.total_signals() == 0 {
        summary_card = summary_card.child(
            text("Click a preferred shape to evolve, pin 2+ to breed crossover, or click × to reject and replace a slot. Every choice updates this profile's Bradley-Terry model over 14 features.")
                .font(FONT_BODY)
                .color(t.text_secondary)
                .w_full()
                .wrap(),
        );
        body = body.child(summary_card);
    } else {
        summary_card = summary_card.child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("bradley-terry · 14 features")
                        .font(FONT_META)
                        .color(t.text_muted),
                )
                .child(
                    row()
                        .key("taste-reset")
                        .h(22.0)
                        .px(7.0)
                        .gap(4.0)
                        .center_y()
                        .radius(2.0)
                        .border(1.0, t.border_strong)
                        .hover_fill(t.bg_elevated)
                        .cursor(Cursor::Pointer)
                        .child(s.icons.view(Icon::Delete, 10.0, t.danger))
                        .child(text("reset").font(FONT_META).color(t.danger))
                        .on_press(|s: &mut State| s.reset_taste()),
                ),
        );
        body = body.child(summary_card);

        let prefs = s.taste.top_preferred(6);
        if !prefs.is_empty() {
            let mut card = section_card(t).child(section_title(t, "FAVORING"));
            for sig in prefs {
                card = card.child(trait_bar(t, sig.label, sig.strength, t.inverted_bg));
            }
            body = body.child(card);
        }

        let avoids = s.taste.top_avoided(4);
        if !avoids.is_empty() {
            let mut card = section_card(t).child(section_title(t, "STEERING AWAY"));
            for sig in avoids {
                card = card.child(trait_bar(t, sig.label, sig.strength, t.border_strong));
            }
            body = body.child(card);
        }
    }

    // Persistent shape stash gallery
    let mut stash_card = section_card(t).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .pb(6.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
            .child(text("SHAPE STASH").font(FONT_SECTION).color(t.text_muted))
            .child(
                text(format!("{} saved", s.stash.items.len()))
                    .font(FONT_META)
                    .color(t.text_secondary),
            ),
    );
    if s.stash.items.is_empty() {
        stash_card = stash_card.child(
            text("Open any cell in Inspector and click `stash` to bookmark favorite shapes across sessions.")
                .font(FONT_BODY)
                .color(t.text_muted)
                .w_full()
                .wrap(),
        );
    } else {
        for item in s.stash.items.iter().rev().take(10) {
            let id = item.id;
            let thumb = if let Some(th) = s.stash_thumbs.get(&id) {
                el().size(44.0, 44.0)
                    .radius(2.0)
                    .clip_rounded(2.0)
                    .fill(t.viewport_bg)
                    .border(1.0, t.border_subtle)
                    .pixels_fit(&th.pixels, SurfaceFit::Fit)
            } else {
                el().size(44.0, 44.0)
                    .radius(2.0)
                    .fill(t.viewport_bg)
                    .border(1.0, t.border_subtle)
            };
            stash_card = stash_card.child(
                row()
                    .w_full()
                    .px(6.0)
                    .py(5.0)
                    .gap(7.0)
                    .center_y()
                    .radius(2.0)
                    .fill(t.bg_panel)
                    .border(1.0, t.border_subtle)
                    .child(thumb)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(5.0)
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .center_y()
                                    .gap(4.0)
                                    .child(
                                        text(truncate_str(&item.name, 20))
                                            .font(FONT_CHIP)
                                            .color(t.text_primary)
                                            .grow(1.0)
                                            .shrink()
                                            .min_w(0.0)
                                            .truncate(),
                                    )
                                    .child(
                                        text(format!(
                                            "{}p·{}f",
                                            item.stats.part_count, item.stats.faces
                                        ))
                                        .font(FONT_META)
                                        .color(t.text_muted),
                                    ),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .gap(3.0)
                                    .center_y()
                                    .child(seg_btn(
                                        format!("stash-load-{id}"),
                                        t,
                                        "load".to_owned(),
                                        false,
                                        move |s| s.load_stashed(id),
                                    ))
                                    .child(seg_btn(
                                        format!("stash-evo-{id}"),
                                        t,
                                        "evolve".to_owned(),
                                        false,
                                        move |s| s.evolve_stashed(id),
                                    ))
                                    .child(seg_btn(
                                        format!("stash-cross-{id}"),
                                        t,
                                        "cross".to_owned(),
                                        false,
                                        move |s| s.cross_stashed(id),
                                    ))
                                    .child(spacer())
                                    .child(micro_icon(
                                        format!("stash-del-{id}"),
                                        s,
                                        t,
                                        Icon::Clear,
                                        false,
                                        true,
                                        move |s| s.remove_stashed(id),
                                    )),
                            ),
                    ),
            );
        }
    }
    body = body.child(stash_card);

    if !s.taste.history.is_empty() {
        let mut card = section_card(t).child(section_title(t, "HISTORY"));
        for rec in s.taste.history.iter().rev().take(10) {
            let tag = if rec.rejected {
                format!("×g{}", rec.generation)
            } else {
                format!("g{}", rec.generation)
            };
            card = card.child(
                row()
                    .w_full()
                    .px(7.0)
                    .py(4.0)
                    .gap(6.0)
                    .center_y()
                    .radius(2.0)
                    .fill(t.bg_panel)
                    .border(1.0, t.border_subtle)
                    .child(text(tag).font(FONT_BTN_ACTIVE).color(if rec.rejected {
                        t.danger
                    } else {
                        t.text_primary
                    }))
                    .child(
                        text(format!("{} · {}", rec.prompt, rec.directive))
                            .font(FONT_META)
                            .color(t.text_secondary)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
        }
        body = body.child(card);
    }

    body
}

fn trait_bar(t: Tokens, label: &str, strength: f64, fill: Color) -> El {
    let pct = (strength.clamp(0.03, 1.0) as f32) * 276.0;
    col()
        .w_full()
        .gap(3.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text(label).font(FONT_CHIP).color(t.text_secondary))
                .child(
                    text(format!("{:.0}%", strength * 100.0))
                        .font(FONT_META)
                        .color(t.text_muted),
                ),
        )
        .child(
            el().w_full()
                .h(3.0)
                .radius(1.5)
                .fill(t.bg_elevated)
                .child(el().w(pct).h(3.0).radius(1.5).fill(fill)),
        )
}

fn inspector_panel(s: &State, t: Tokens) -> El {
    let Some(idx) = s.inspected_index.filter(|&i| i < s.cells.len()) else {
        return col().w_full().grow(1.0).center().padding(16.0).child(
            text("Click \"code\" on any cell to edit its Sculta-Pipe script live and export.")
                .font(FONT_BODY)
                .color(t.text_muted),
        );
    };
    let cell = &s.cells[idx];
    let dirty = s.inspector_is_dirty();
    let mut body = col()
        .key("insp-content")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .padding(12.0)
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    let head = row()
        .w_full()
        .justify_between()
        .center_y()
        .child(
            col()
                .gap(2.0)
                .child(
                    text(format!("cell {:02}", idx + 1))
                        .font(FONT_BTN_ACTIVE)
                        .color(t.text_primary),
                )
                .child(
                    text(cell.label.clone())
                        .font(FONT_META)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .gap(5.0)
                .center_y()
                .child(
                    row()
                        .key("insp-stash")
                        .h(24.0)
                        .px(7.0)
                        .gap(4.0)
                        .center_y()
                        .radius(3.0)
                        .fill(t.bg_surface)
                        .border(1.0, t.border_subtle)
                        .hover_border(t.border_strong)
                        .cursor(Cursor::Pointer)
                        .child(s.icons.view(Icon::Bookmark, 10.0, t.text_primary))
                        .child(text("stash").font(FONT_BTN).color(t.text_primary))
                        .on_press(move |s: &mut State| s.stash_cell(idx)),
                )
                .child(
                    row()
                        .key("insp-evolve")
                        .h(24.0)
                        .px(8.0)
                        .gap(4.0)
                        .center_y()
                        .radius(3.0)
                        .fill(t.inverted_bg)
                        .cursor(Cursor::Pointer)
                        .child(s.icons.view(Icon::Play, 10.0, t.inverted_fg))
                        .child(text("evolve").font(FONT_BTN).color(t.inverted_fg))
                        .on_press(move |s: &mut State| s.pick_winner(idx)),
                ),
        );
    body = body.child(head);

    if let CellState::Ready {
        stats,
        elapsed_ms,
        source,
        note,
        ..
    } = &cell.state
    {
        let mut geom_card = section_card(t)
            .child(section_title(t, "INVARIANTS"))
            .child(kv_row(t, "source", source.badge()));
        if let Some(m) = &cell.model_name {
            geom_card = geom_card.child(kv_row(t, "model", m));
        }
        geom_card = geom_card
            .child(kv_row(t, "eval time", &format!("{elapsed_ms:.1} ms")))
            .child(kv_row(t, "parts", &stats.part_count.to_string()))
            .child(kv_row(
                t,
                "watertight",
                if stats.watertight { "ok" } else { "no" },
            ))
            .child(kv_row(
                t,
                "verts / faces",
                &format!("{} / {}", stats.verts, stats.faces),
            ))
            .child(kv_row(t, "genus", &stats.genus.to_string()))
            .child(kv_row(t, "volume", &format!("{:.3}", stats.volume)))
            .child(kv_row(
                t,
                "size",
                &format!(
                    "{:.2} × {:.2} × {:.2}",
                    stats.size[0], stats.size[1], stats.size[2]
                ),
            ));
        if let Some(n) = note {
            geom_card = geom_card.child(text(n.clone()).font(FONT_META).color(t.danger).w_full());
        }
        body = body.child(geom_card);

        let mut exports = row().w_full().gap(4.0).center_y();
        for ext in ["sculta", "glb", "stl", "step", "svg"] {
            exports = exports.child(seg_btn(
                format!("exp-{ext}"),
                t,
                format!(".{ext}"),
                false,
                move |s| s.export_cell(idx, ext),
            ));
        }
        body = body.child(
            section_card(t)
                .child(section_title(t, "EXPORT"))
                .child(exports),
        );

        // Live parametric sculpting sliders (genome genes or parsed script constants)
        if let Some(genome) = cell.genome {
            let mut sliders = section_card(t).child(section_title(t, "PARAMETERS"));
            for &(gene_idx, name) in GENE_SLIDERS {
                let val = genome.genes[gene_idx];
                sliders = sliders.child(param_slider(
                    format!("gene-sl-{gene_idx}"),
                    t,
                    name,
                    val,
                    format!("{:.0}%", val * 100.0),
                    move |s, t_norm, fast| s.set_inspected_gene(gene_idx, t_norm, fast),
                ));
            }
            body = body.child(sliders);
        } else if !s.inspector_params.is_empty() {
            let mut sliders = section_card(t).child(section_title(t, "SCRIPT PARAMETERS"));
            for (p_idx, p) in s.inspector_params.iter().enumerate() {
                let norm = ((p.value - p.min) / (p.max - p.min).max(1e-6)).clamp(0.0, 1.0);
                let min = p.min;
                let max = p.max;
                sliders = sliders.child(param_slider(
                    format!("sp-sl-{p_idx}"),
                    t,
                    &p.label,
                    norm,
                    format!("{:.2}", p.value),
                    move |s, t_norm, fast| {
                        let next = min + (max - min) * t_norm;
                        s.set_inspected_script_param(p_idx, next, fast);
                    },
                ));
            }
            body = body.child(sliders);
        }
    }

    // Editable multi-line Sculta-Pipe code block with live re-run (⌘↵) and revert.
    let code_header = row()
        .w_full()
        .justify_between()
        .center_y()
        .pb(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(
            text(if dirty {
                "SCULTA-PIPE *"
            } else {
                "SCULTA-PIPE"
            })
            .font(FONT_SECTION)
            .color(if dirty { t.text_primary } else { t.text_muted }),
        )
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(if dirty {
                    seg_btn("code-revert", t, "revert".to_owned(), false, |s| {
                        s.revert_inspected();
                    })
                } else {
                    el()
                })
                .child(
                    row()
                        .key("code-rerun")
                        .h(20.0)
                        .px(7.0)
                        .gap(4.0)
                        .center_y()
                        .radius(2.0)
                        .fill(if dirty { t.inverted_bg } else { t.bg_elevated })
                        .border(
                            1.0,
                            if dirty {
                                t.inverted_bg
                            } else {
                                t.border_subtle
                            },
                        )
                        .cursor(Cursor::Pointer)
                        .child(s.icons.view(
                            Icon::Play,
                            9.0,
                            if dirty { t.inverted_fg } else { t.text_primary },
                        ))
                        .child(text("re-run ⌘↵").font(FONT_META).color(if dirty {
                            t.inverted_fg
                        } else {
                            t.text_primary
                        }))
                        .on_press(|s: &mut State| s.rerun_inspected()),
                ),
        );

    let code_field = text_input(&s.inspector_code, FONT_CODE)
        .key("inspector-code")
        .label("Sculta-Pipe script")
        .placeholder("# edit sculta-pipe and press ⌘↵ to re-run…", t.text_muted)
        .color(t.text_primary)
        .w_full()
        .padding(8.0)
        .on_edit(|s: &mut State| &mut s.inspector_code)
        .chain_on_input_key(|s: &mut State, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.mods.cmd && matches!(ev.key, Key::Enter) {
                s.rerun_inspected();
                true
            } else {
                false
            }
        });

    let code_box = el()
        .w_full()
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(t.bg_panel)
        .border(
            1.0,
            if s.inspector_error.is_some() {
                t.danger
            } else if s.inspector_code.focused {
                t.border_ink
            } else {
                t.border_subtle
            },
        )
        .child(auto_grow(code_field, 10, 22));

    let mut code_card = section_card(t).child(code_header).child(code_box);
    if let Some(err) = &s.inspector_error {
        code_card = code_card.child(
            el().w_full()
                .padding(6.0)
                .radius(2.0)
                .fill(t.bg_panel)
                .border(1.0, t.danger)
                .child(text(err.clone()).font(FONT_META).color(t.danger).w_full()),
        );
    }
    body = body.child(code_card);

    body
}

fn llm_panel(s: &State, t: Tokens) -> El {
    let mut body = col()
        .key("llm-content")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .padding(12.0)
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    // Mode & Runner card
    let engine_card = section_card(t)
        .child(section_title(t, "ENGINE"))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text("generator").font(FONT_CHIP).color(t.text_secondary))
                .child(
                    row()
                        .gap(3.0)
                        .child(seg_btn(
                            "llm-mode-param",
                            t,
                            "parametric".to_owned(),
                            s.mode == GenerationMode::Parametric,
                            |s| {
                                if s.mode != GenerationMode::Parametric {
                                    s.toggle_mode();
                                }
                            },
                        ))
                        .child(seg_btn(
                            "llm-mode-local",
                            t,
                            "local llm".to_owned(),
                            s.mode == GenerationMode::LocalLlm,
                            |s| {
                                if s.mode != GenerationMode::LocalLlm {
                                    s.toggle_mode();
                                }
                            },
                        )),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("sculta runner")
                        .font(FONT_CHIP)
                        .color(t.text_secondary),
                )
                .child(
                    row()
                        .gap(3.0)
                        .child(seg_btn(
                            "llm-run-emb",
                            t,
                            "in-process".to_owned(),
                            s.backend == ExecBackend::Embedded,
                            |s| {
                                if s.backend != ExecBackend::Embedded {
                                    s.toggle_backend();
                                }
                            },
                        ))
                        .child(seg_btn(
                            "llm-run-cli",
                            t,
                            "cli".to_owned(),
                            s.backend == ExecBackend::Cli,
                            |s| {
                                if s.backend != ExecBackend::Cli {
                                    s.toggle_backend();
                                }
                            },
                        )),
                ),
        );
    body = body.child(engine_card);

    // Endpoint & server presets
    let ep_input = text_input(&s.llm_endpoint_edit, FONT_INPUT)
        .key("llm-endpoint-input")
        .label("LLM endpoint URL")
        .placeholder("http://127.0.0.1:11434", t.text_muted)
        .color(t.text_primary)
        .grow(1.0)
        .shrink()
        .min_w(100.0)
        .h(24.0)
        .px(7.0)
        .py(3.0)
        .center_y()
        .radius(3.0)
        .fill(t.bg_panel)
        .border(1.0, t.border_subtle)
        .focus_border(t.border_ink)
        .on_edit(|s: &mut State| &mut s.llm_endpoint_edit)
        .on_submit(|s: &mut State, _| s.apply_llm_endpoint());

    let presets = row()
        .w_full()
        .gap(4.0)
        .child(seg_btn(
            "preset-ollama",
            t,
            "ollama".to_owned(),
            s.llm_cfg.endpoint == DEFAULT_OLLAMA_ENDPOINT,
            |s| s.apply_llm_preset(DEFAULT_OLLAMA_ENDPOINT, ApiKind::Ollama, false),
        ))
        .child(seg_btn(
            "preset-llamacpp",
            t,
            "llama.cpp".to_owned(),
            s.llm_cfg.endpoint == DEFAULT_LLAMACPP_ENDPOINT,
            |s| s.apply_llm_preset(DEFAULT_LLAMACPP_ENDPOINT, ApiKind::OpenAiCompat, true),
        ))
        .child(seg_btn(
            "preset-omlx",
            t,
            "omlx / mlx".to_owned(),
            s.llm_cfg.endpoint == DEFAULT_OMLX_ENDPOINT,
            |s| s.apply_llm_preset(DEFAULT_OMLX_ENDPOINT, ApiKind::OpenAiCompat, false),
        ));

    let ep_card = section_card(t)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pb(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
                .child(text("ENDPOINT").font(FONT_SECTION).color(t.text_muted))
                .child(
                    text(if s.ollama_online { "online" } else { "offline" })
                        .font(FONT_META)
                        .color(if s.ollama_online {
                            t.text_primary
                        } else {
                            t.text_muted
                        }),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(ep_input)
                .child(seg_btn("llm-probe", t, "probe".to_owned(), false, |s| {
                    s.apply_llm_endpoint();
                })),
        )
        .child(presets)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text("protocol").font(FONT_CHIP).color(t.text_secondary))
                .child(seg_btn(
                    "llm-api-kind",
                    t,
                    s.llm_cfg.api_kind.label().to_owned(),
                    false,
                    |s| s.toggle_api_kind(),
                )),
        );
    body = body.child(ep_card);

    // Model input + detected model chips
    let model_input = text_input(&s.llm_model_edit, FONT_INPUT)
        .key("llm-model-input")
        .label("Local LLM model name")
        .placeholder("qwen2.5:3b", t.text_muted)
        .color(t.text_primary)
        .grow(1.0)
        .shrink()
        .min_w(100.0)
        .h(24.0)
        .px(7.0)
        .py(3.0)
        .center_y()
        .radius(3.0)
        .fill(t.bg_panel)
        .border(1.0, t.border_subtle)
        .focus_border(t.border_ink)
        .on_edit(|s: &mut State| &mut s.llm_model_edit)
        .on_submit(|s: &mut State, _| {
            let m = s.llm_model_edit.text.clone();
            s.apply_llm_model(m);
        });

    let mut model_card = section_card(t).child(section_title(t, "MODEL")).child(
        row()
            .w_full()
            .gap(4.0)
            .center_y()
            .child(model_input)
            .child(seg_btn("llm-model-set", t, "set".to_owned(), false, |s| {
                let m = s.llm_model_edit.text.clone();
                s.apply_llm_model(m);
            })),
    );
    if !s.detected_models.is_empty() {
        let mut chips = col().w_full().gap(4.0);
        for m in &s.detected_models {
            let active = m == &s.llm_cfg.model;
            let name = m.clone();
            chips = chips.child(seg_btn(
                format!("llm-m-{m}"),
                t,
                m.clone(),
                active,
                move |s| s.apply_llm_model(name.clone()),
            ));
        }
        model_card = model_card.child(chips);
    }
    body = body.child(model_card);

    // Multi-model Arena & persistent Leaderboard
    let mut arena_card = section_card(t)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pb(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
                .child(
                    text("MULTI-MODEL ARENA")
                        .font(FONT_SECTION)
                        .color(t.text_muted),
                )
                .child(seg_btn(
                    "llm-arena-toggle",
                    t,
                    if s.llm_cfg.arena_enabled { "on" } else { "off" }.to_owned(),
                    s.llm_cfg.arena_enabled,
                    |s| s.toggle_arena(),
                )),
        )
        .child(
            text(
                "Round-robin cells across 2+ local models and rank winners from your taste picks.",
            )
            .font(FONT_BODY)
            .color(t.text_secondary)
            .w_full()
            .wrap(),
        );

    if !s.detected_models.is_empty() {
        let mut pool_chips = row().w_full().gap(4.0).flex_wrap();
        for m in &s.detected_models {
            let selected = s.llm_cfg.arena_models.iter().any(|x| x == m);
            let name = m.clone();
            pool_chips = pool_chips.child(seg_btn(
                format!("arena-m-{m}"),
                t,
                m.clone(),
                selected,
                move |s| s.toggle_arena_model(name.clone()),
            ));
        }
        arena_card = arena_card.child(pool_chips);
    }

    let ranked = s.arena.ranked();
    if !ranked.is_empty() {
        arena_card = arena_card.child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pt(4.0)
                .child(text("LEADERBOARD").font(FONT_SECTION).color(t.text_muted))
                .child(
                    text("reset")
                        .font(FONT_META)
                        .color(t.danger)
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut State| s.reset_arena()),
                ),
        );
        for (model, st) in ranked.into_iter().take(6) {
            let wr = st
                .win_rate()
                .map_or_else(|| "—".to_owned(), |r| format!("{:.0}%", r * 100.0));
            let score = format!(
                "{}-{} ({wr}) · {:.1}s",
                st.wins,
                st.losses,
                st.avg_ms() / 1000.0
            );
            arena_card = arena_card.child(
                row()
                    .w_full()
                    .px(7.0)
                    .py(4.0)
                    .justify_between()
                    .center_y()
                    .gap(6.0)
                    .radius(2.0)
                    .fill(t.bg_panel)
                    .border(1.0, t.border_subtle)
                    .child(
                        text(truncate_str(model, 17))
                            .font(FONT_CHIP)
                            .color(t.text_primary)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(text(score).font(FONT_META).color(t.text_secondary)),
            );
        }
    }
    body = body.child(arena_card);

    // Decoding options (GBNF, concurrency, repairs)
    let mut conc_row = row().gap(2.0);
    for c in 1..=4usize {
        conc_row = conc_row.child(seg_btn(
            format!("llm-conc-{c}"),
            t,
            c.to_string(),
            s.llm_cfg.concurrency == c,
            move |s| s.llm_cfg.concurrency = c,
        ));
    }
    let mut rep_row = row().gap(2.0);
    for r in 0..=3usize {
        rep_row = rep_row.child(seg_btn(
            format!("llm-rep-{r}"),
            t,
            r.to_string(),
            s.llm_cfg.max_repairs == r,
            move |s| s.llm_cfg.max_repairs = r,
        ));
    }

    let dec_card = section_card(t)
        .child(section_title(t, "DECODING & REPAIR"))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("gbnf grammar (llama.cpp)")
                        .font(FONT_CHIP)
                        .color(t.text_secondary),
                )
                .child(seg_btn(
                    "llm-gbnf",
                    t,
                    if s.llm_cfg.use_gbnf { "on" } else { "off" }.to_owned(),
                    s.llm_cfg.use_gbnf,
                    |s| s.llm_cfg.use_gbnf = !s.llm_cfg.use_gbnf,
                )),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text("concurrency").font(FONT_CHIP).color(t.text_secondary))
                .child(conc_row),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text("max repairs").font(FONT_CHIP).color(t.text_secondary))
                .child(rep_row),
        );
    body = body.child(dec_card);

    // Telemetry card
    let mut stats_card = section_card(t)
        .child(section_title(t, "SESSION TELEMETRY"))
        .child(kv_row(
            t,
            "first-pass ok",
            &s.llm_stats.ok_first_pass.to_string(),
        ))
        .child(kv_row(t, "repaired", &s.llm_stats.repaired.to_string()))
        .child(kv_row(t, "fallbacks", &s.llm_stats.fallbacks.to_string()))
        .child(kv_row(
            t,
            "avg latency",
            &format!("{:.1} s", s.llm_stats.avg_ms() / 1000.0),
        ));
    if let Some(err) = &s.llm_stats.last_error {
        stats_card = stats_card.child(
            text(truncate_str(err, 120))
                .font(FONT_META)
                .color(t.danger)
                .w_full(),
        );
    }
    body = body.child(stats_card);

    body
}

fn kv_row(t: Tokens, key: &str, val: &str) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text(key).font(FONT_CHIP).color(t.text_secondary))
        .child(text(val).font(FONT_CHIP).color(t.text_primary))
}

fn param_slider(
    key: String,
    t: Tokens,
    label: &str,
    norm_val: f64,
    display_val: String,
    on_change: impl Fn(&mut State, f64, bool) + 'static,
) -> El {
    let track_w = 276.0f32;
    let fill_w = (norm_val.clamp(0.0, 1.0) as f32) * track_w;
    col()
        .w_full()
        .gap(3.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text(label).font(FONT_META).color(t.text_secondary))
                .child(text(display_val).font(FONT_META).color(t.text_primary)),
        )
        .child(
            el().key(key)
                .w_full()
                .h(12.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .child(
                    el().w_full()
                        .h(4.0)
                        .radius(2.0)
                        .fill(t.bg_elevated)
                        .border(1.0, t.border_subtle)
                        .child(el().w(fill_w).h(4.0).radius(2.0).fill(t.inverted_bg)),
                )
                .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                    let frac = f64::from((drag.x / drag.w.max(1.0)).clamp(0.0, 1.0));
                    let fast = matches!(drag.phase, Phase::Move);
                    on_change(s, frac, fast);
                    tx.instant();
                }),
        )
}

fn section_card(t: Tokens) -> El {
    col()
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .radius(3.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
}

fn section_title(t: Tokens, title: &str) -> El {
    row()
        .w_full()
        .pb(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(text(title).font(FONT_SECTION).color(t.text_muted))
}

fn statusbar(s: &State, t: Tokens) -> El {
    let llm_str = if s.ollama_online {
        format!("{}: {}", s.llm_cfg.api_kind.label(), s.llm_cfg.model)
    } else {
        "llm: offline".to_owned()
    };
    row()
        .key("statusbar")
        .w_full()
        .h(STATUSBAR_H)
        .px(12.0)
        .justify_between()
        .center_y()
        .fill(t.bg_panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle)
        .child(
            text(s.status.to_ascii_lowercase())
                .font(FONT_META)
                .color(t.text_muted)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            row()
                .gap(14.0)
                .center_y()
                .child(
                    text("1-9 pick · r reset cam · ⌘k prompt · ⌘z undo")
                        .font(FONT_META)
                        .color(t.text_muted),
                )
                .child(
                    text("kernel: sculta 0.4.6")
                        .font(FONT_META)
                        .color(t.text_muted),
                )
                .child(text(llm_str).font(FONT_META).color(t.text_muted)),
        )
}

fn chip_btn(
    key: &str,
    s: &State,
    t: Tokens,
    icon: Icon,
    label: String,
    active: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (bg, border, fg) = if active {
        (t.bg_elevated, t.border_ink, t.text_primary)
    } else {
        (t.bg_surface, t.border_subtle, t.text_secondary)
    };
    row()
        .key(key)
        .h(22.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .fill(bg)
        .border(1.0, border)
        .hover_border(t.border_ink)
        .cursor(Cursor::Pointer)
        .child(s.icons.view(icon, 11.0, fg))
        .child(text(label).font(FONT_CHIP).color(fg))
        .on_press(on_press)
}

fn outline_btn(
    key: &str,
    s: &State,
    t: Tokens,
    icon: Icon,
    label: String,
    active: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (bg, border, fg) = if active {
        (t.inverted_bg, t.inverted_bg, t.inverted_fg)
    } else {
        (t.bg_surface, t.border_subtle, t.text_primary)
    };
    row()
        .key(key)
        .h(24.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(3.0)
        .fill(bg)
        .border(1.0, border)
        .hover_border(if active {
            t.inverted_bg
        } else {
            t.border_strong
        })
        .cursor(Cursor::Pointer)
        .child(s.icons.view(icon, 11.0, fg))
        .child(text(label).font(FONT_BTN).color(fg))
        .on_press(on_press)
}

fn ghost_icon_btn(
    key: &str,
    s: &State,
    t: Tokens,
    icon: Icon,
    size: f32,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let fg = if enabled {
        t.text_secondary
    } else {
        t.border_strong
    };
    let mut b = el()
        .key(key)
        .size(24.0, 24.0)
        .center()
        .radius(3.0)
        .child(s.icons.view(icon, size, fg));
    if enabled {
        b = b
            .hover_fill(t.bg_elevated)
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    }
    b
}

fn step_btn(
    key: &str,
    t: Tokens,
    label: &str,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut b = el()
        .key(key)
        .size(20.0, 20.0)
        .center()
        .radius(2.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .child(text(label).font(FONT_CHIP).color(if enabled {
            t.text_primary
        } else {
            t.border_strong
        }));
    if enabled {
        b = b
            .hover_fill(t.bg_elevated)
            .hover_border(t.border_strong)
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    }
    b
}

fn seg_btn(
    key: impl Into<String>,
    t: Tokens,
    label: String,
    active: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (bg, border, fg) = if active {
        (t.inverted_bg, t.inverted_bg, t.inverted_fg)
    } else {
        (t.bg_surface, t.border_subtle, t.text_secondary)
    };
    el().key(key.into())
        .h(20.0)
        .px(7.0)
        .center()
        .radius(2.0)
        .fill(bg)
        .border(1.0, border)
        .hover_border(if active {
            t.inverted_bg
        } else {
            t.border_strong
        })
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .font(if active { FONT_BTN_ACTIVE } else { FONT_CHIP })
                .color(fg),
        )
        .on_press(on_press)
}

fn micro_icon(
    key: impl Into<String>,
    s: &State,
    t: Tokens,
    icon: Icon,
    active: bool,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (bg, fg) = if active {
        (t.inverted_bg, t.inverted_fg)
    } else if enabled {
        (t.bg_panel, t.text_secondary)
    } else {
        (t.bg_panel, t.border_strong)
    };
    let mut b = el()
        .key(key.into())
        .size(18.0, 18.0)
        .center()
        .radius(2.0)
        .fill(bg)
        .child(s.icons.view(icon, 10.0, fg));
    if enabled {
        b = b
            .hover_fill(if active { t.inverted_bg } else { t.bg_elevated })
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    }
    b
}

fn micro_action(
    key: impl Into<String>,
    s: &State,
    t: Tokens,
    icon: Icon,
    label: &str,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let fg = if enabled {
        t.text_secondary
    } else {
        t.border_strong
    };
    let mut b = row()
        .key(key.into())
        .h(18.0)
        .px(4.0)
        .gap(3.0)
        .center_y()
        .radius(2.0)
        .child(s.icons.view(icon, 10.0, fg))
        .child(text(label).font(FONT_META).color(fg));
    if enabled {
        b = b
            .hover_fill(t.bg_elevated)
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    }
    b
}

fn sep(t: Tokens) -> El {
    el().w(1.0).h(14.0).fill(t.border_subtle)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Choose `(cols, rows)` maximizing the minimum square cell dimension inside `(avail_w, avail_h)`.
#[must_use]
pub fn grid_dims(count: usize, avail_w: f32, avail_h: f32) -> (usize, usize) {
    let count = count.max(1);
    let mut best = (1usize, count);
    let mut best_score = f32::NEG_INFINITY;
    for cols in 1..=count {
        let rows = count.div_ceil(cols);
        let cw = avail_w / cols as f32;
        let ch = avail_h / rows as f32;
        let side = cw.min(ch);
        let empty = (cols * rows - count) as f32;
        let aspect_penalty = (cw / ch - 1.0).abs() * 10.0;
        let score = side - empty * 28.0 - aspect_penalty;
        if score > best_score {
            best_score = score;
            best = (cols, rows);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_dims_balances_ten_cells_on_widescreen() {
        assert_eq!(grid_dims(1, 1300.0, 750.0), (1, 1));
        assert_eq!(grid_dims(4, 1300.0, 750.0), (2, 2));
        assert_eq!(grid_dims(6, 1300.0, 750.0), (3, 2));
        assert_eq!(grid_dims(10, 1300.0, 750.0), (5, 2));
        assert_eq!(grid_dims(12, 1300.0, 750.0), (4, 3));
    }
}
