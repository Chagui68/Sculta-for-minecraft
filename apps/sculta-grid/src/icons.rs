//! Embedded monochrome SVG icons from `wrong-nebula/nen-icons` (`rounded/`),
//! rasterized once at 32×32 as white alpha masks for zero-cost runtime tinting via `El::pixels_tint`.

use rune::{Color, El, Pixels, SurfaceFit, SvgRasterOptions, el, svg_rgba_with_options};

const ICON_RASTER_PX: u32 = 32;

/// Subset of `nen-icons` used across Sculta Grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    SplitViewport,
    Play,
    Undo,
    Bookmark,
    Properties,
    Export,
    OrthoViews,
    OrbitView,
    Clear,
    Delete,
    Contrast,
    Variants,
    Planner,
    NodeMix,
    Hotkeys,
    Search,
    Pin,
    Merge,
    Compare,
}

/// Pre-rasterized [`Pixels`] atlas of all embedded [`Icon`] variants.
pub struct IconSet {
    pub split_viewport: Pixels,
    pub play: Pixels,
    pub undo: Pixels,
    pub bookmark: Pixels,
    pub properties: Pixels,
    pub export: Pixels,
    pub ortho_views: Pixels,
    pub orbit_view: Pixels,
    pub clear: Pixels,
    pub delete: Pixels,
    pub contrast: Pixels,
    pub variants: Pixels,
    pub planner: Pixels,
    pub node_mix: Pixels,
    pub hotkeys: Pixels,
    pub search: Pixels,
    pub pin: Pixels,
    pub merge: Pixels,
    pub compare: Pixels,
}

impl IconSet {
    /// Rasterize all embedded SVGs into white-on-transparent `Pixels` buffers.
    #[must_use]
    pub fn load() -> Self {
        Self {
            split_viewport: raster(include_str!("../assets/icons/split-viewport.svg")),
            play: raster(include_str!("../assets/icons/play.svg")),
            undo: raster(include_str!("../assets/icons/undo.svg")),
            bookmark: raster(include_str!("../assets/icons/bookmark.svg")),
            properties: raster(include_str!("../assets/icons/properties.svg")),
            export: raster(include_str!("../assets/icons/export.svg")),
            ortho_views: raster(include_str!("../assets/icons/ortho-views.svg")),
            orbit_view: raster(include_str!("../assets/icons/orbit-view.svg")),
            clear: raster(include_str!("../assets/icons/clear.svg")),
            delete: raster(include_str!("../assets/icons/delete.svg")),
            contrast: raster(include_str!("../assets/icons/invert-select.svg")),
            variants: raster(include_str!("../assets/icons/variants.svg")),
            planner: raster(include_str!("../assets/icons/planner.svg")),
            node_mix: raster(include_str!("../assets/icons/node-mix.svg")),
            hotkeys: raster(include_str!("../assets/icons/hotkeys.svg")),
            search: raster(include_str!("../assets/icons/search.svg")),
            pin: raster(include_str!("../assets/icons/uv-pin.svg")),
            merge: raster(include_str!("../assets/icons/merge-weld.svg")),
            compare: raster(include_str!("../assets/icons/onion-skin.svg")),
        }
    }

    #[must_use]
    pub fn pixels(&self, icon: Icon) -> &Pixels {
        match icon {
            Icon::SplitViewport => &self.split_viewport,
            Icon::Play => &self.play,
            Icon::Undo => &self.undo,
            Icon::Bookmark => &self.bookmark,
            Icon::Properties => &self.properties,
            Icon::Export => &self.export,
            Icon::OrthoViews => &self.ortho_views,
            Icon::OrbitView => &self.orbit_view,
            Icon::Clear => &self.clear,
            Icon::Delete => &self.delete,
            Icon::Contrast => &self.contrast,
            Icon::Variants => &self.variants,
            Icon::Planner => &self.planner,
            Icon::NodeMix => &self.node_mix,
            Icon::Hotkeys => &self.hotkeys,
            Icon::Search => &self.search,
            Icon::Pin => &self.pin,
            Icon::Merge => &self.merge,
            Icon::Compare => &self.compare,
        }
    }

    /// Build a tinted Rune element for `icon` at logical `size` points.
    #[must_use]
    pub fn view(&self, icon: Icon, size: f32, color: Color) -> El {
        el().size(size, size)
            .pixels_fit(self.pixels(icon), SurfaceFit::Fit)
            .pixels_tint(color)
    }
}

fn raster(svg: &str) -> Pixels {
    let white = svg.replace("currentColor", "#ffffff");
    let opts = SvgRasterOptions::new(ICON_RASTER_PX);
    let px = Pixels::new();
    if let Ok((w, h, rgba)) = svg_rgba_with_options(white.as_bytes(), &opts) {
        px.set(w, h, rgba);
    }
    px
}
