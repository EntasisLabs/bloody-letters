use grapheme_runtime::eval_tree::{
    Color, EvalTree, StylePadding, StyleSize, StyleSlots, StyleWeight, ThemePaint,
};

use crate::theme::{ThemeBook, pack_rgba, resolve_role_color};

pub const HEMO_SIZE_UNSET: u32 = 0;
pub const HEMO_SIZE_FILL: u32 = 1;
pub const HEMO_SIZE_HUG: u32 = 2;
pub const HEMO_SIZE_PX: u32 = 3;

pub const HEMO_STYLE_HAS_WIDTH: u32 = 1 << 0;
pub const HEMO_STYLE_HAS_HEIGHT: u32 = 1 << 1;
pub const HEMO_STYLE_HAS_MIN_W: u32 = 1 << 2;
pub const HEMO_STYLE_HAS_MAX_W: u32 = 1 << 3;
pub const HEMO_STYLE_HAS_MIN_H: u32 = 1 << 4;
pub const HEMO_STYLE_HAS_MAX_H: u32 = 1 << 5;
pub const HEMO_STYLE_HAS_PADDING: u32 = 1 << 6;
pub const HEMO_STYLE_HAS_GAP: u32 = 1 << 7;
pub const HEMO_STYLE_HAS_ALIGN: u32 = 1 << 8;
pub const HEMO_STYLE_HAS_JUSTIFY: u32 = 1 << 9;
pub const HEMO_STYLE_HAS_FILL: u32 = 1 << 10;
pub const HEMO_STYLE_HAS_COLOR: u32 = 1 << 11;
pub const HEMO_STYLE_HAS_FONT_SIZE: u32 = 1 << 12;
pub const HEMO_STYLE_HAS_FONT_WEIGHT: u32 = 1 << 13;
pub const HEMO_STYLE_HAS_RADIUS: u32 = 1 << 14;
pub const HEMO_STYLE_HAS_BORDER: u32 = 1 << 15;
pub const HEMO_STYLE_HAS_OPACITY: u32 = 1 << 16;
pub const HEMO_STYLE_HAS_VISIBLE: u32 = 1 << 17;
pub const HEMO_STYLE_HAS_HOVER_FILL: u32 = 1 << 18;
pub const HEMO_STYLE_HAS_HOVER_COLOR: u32 = 1 << 19;
pub const HEMO_STYLE_HAS_PRESSED_FILL: u32 = 1 << 20;

pub const HEMO_ALIGN_START: u32 = 0;
pub const HEMO_ALIGN_CENTER: u32 = 1;
pub const HEMO_ALIGN_END: u32 = 2;
pub const HEMO_ALIGN_STRETCH: u32 = 3;

pub const HEMO_JUSTIFY_START: u32 = 0;
pub const HEMO_JUSTIFY_CENTER: u32 = 1;
pub const HEMO_JUSTIFY_END: u32 = 2;
pub const HEMO_JUSTIFY_BETWEEN: u32 = 3;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoStyleInfo {
    pub has_flags: u32,
    pub width_kind: u32,
    pub width_px: f32,
    pub height_kind: u32,
    pub height_px: f32,
    pub min_w: f32,
    pub max_w: f32,
    pub min_h: f32,
    pub max_h: f32,
    pub pad_top: f32,
    pub pad_right: f32,
    pub pad_bottom: f32,
    pub pad_left: f32,
    pub gap: f32,
    pub radius: f32,
    pub border_width: f32,
    pub opacity: f32,
    pub font_size: f32,
    pub font_weight: u32,
    pub align: u32,
    pub justify: u32,
    pub visible: u32,
    pub fill_rgba: u32,
    pub color_rgba: u32,
    pub border_rgba: u32,
    pub hover_fill_rgba: u32,
    pub hover_color_rgba: u32,
    pub pressed_fill_rgba: u32,
}

pub fn resolve_style_info(
    slots: &StyleSlots,
    tree: &EvalTree,
    themes: &ThemeBook,
    dark_mode: bool,
) -> HemoStyleInfo {
    let mut out = HemoStyleInfo {
        opacity: 1.0,
        visible: 1,
        ..Default::default()
    };

    if let Some(w) = slots.width {
        out.has_flags |= HEMO_STYLE_HAS_WIDTH;
        let (k, px) = resolve_size(w);
        out.width_kind = k;
        out.width_px = px;
    }
    if let Some(h) = slots.height {
        out.has_flags |= HEMO_STYLE_HAS_HEIGHT;
        let (k, px) = resolve_size(h);
        out.height_kind = k;
        out.height_px = px;
    }
    if let Some(min) = slots.min {
        if let Some(w) = min.width {
            out.has_flags |= HEMO_STYLE_HAS_MIN_W;
            out.min_w = w.as_f64() as f32;
        }
        if let Some(h) = min.height {
            out.has_flags |= HEMO_STYLE_HAS_MIN_H;
            out.min_h = h.as_f64() as f32;
        }
    }
    if let Some(max) = slots.max {
        if let Some(w) = max.width {
            out.has_flags |= HEMO_STYLE_HAS_MAX_W;
            out.max_w = w.as_f64() as f32;
        }
        if let Some(h) = max.height {
            out.has_flags |= HEMO_STYLE_HAS_MAX_H;
            out.max_h = h.as_f64() as f32;
        }
    }
    if let Some(pad) = slots.padding {
        out.has_flags |= HEMO_STYLE_HAS_PADDING;
        match pad {
            StylePadding::Uniform(n) => {
                let p = n.as_f64() as f32;
                out.pad_top = p;
                out.pad_right = p;
                out.pad_bottom = p;
                out.pad_left = p;
            }
            StylePadding::Edges {
                top,
                right,
                bottom,
                left,
            } => {
                out.pad_top = top.map(|n| n.as_f64() as f32).unwrap_or(0.0);
                out.pad_right = right.map(|n| n.as_f64() as f32).unwrap_or(0.0);
                out.pad_bottom = bottom.map(|n| n.as_f64() as f32).unwrap_or(0.0);
                out.pad_left = left.map(|n| n.as_f64() as f32).unwrap_or(0.0);
            }
        }
    }
    if let Some(gap) = slots.gap {
        out.has_flags |= HEMO_STYLE_HAS_GAP;
        out.gap = gap.as_f64() as f32;
    }
    if let Some(align) = slots.align {
        out.has_flags |= HEMO_STYLE_HAS_ALIGN;
        out.align = match tree.resolve(align) {
            "center" => HEMO_ALIGN_CENTER,
            "end" => HEMO_ALIGN_END,
            "stretch" => HEMO_ALIGN_STRETCH,
            _ => HEMO_ALIGN_START,
        };
    }
    if let Some(justify) = slots.justify {
        out.has_flags |= HEMO_STYLE_HAS_JUSTIFY;
        out.justify = match tree.resolve(justify) {
            "center" => HEMO_JUSTIFY_CENTER,
            "end" => HEMO_JUSTIFY_END,
            "between" | "space-between" | "space_between" => HEMO_JUSTIFY_BETWEEN,
            _ => HEMO_JUSTIFY_START,
        };
    }

    if let Some(rgba) = resolve_paint(&slots.fill_theme, &slots.fill, tree, themes, dark_mode) {
        out.has_flags |= HEMO_STYLE_HAS_FILL;
        out.fill_rgba = rgba;
    }
    if let Some(rgba) = resolve_paint(&slots.color_theme, &slots.color, tree, themes, dark_mode) {
        out.has_flags |= HEMO_STYLE_HAS_COLOR;
        out.color_rgba = rgba;
    }
    if let Some(size) = slots.size {
        out.has_flags |= HEMO_STYLE_HAS_FONT_SIZE;
        out.font_size = size.as_f64() as f32;
    }
    if let Some(weight) = slots.weight {
        out.has_flags |= HEMO_STYLE_HAS_FONT_WEIGHT;
        out.font_weight = match weight {
            StyleWeight::Steps(s) => s.clamp(100, 900) as u32,
            StyleWeight::Named(id) => match tree.resolve(id) {
                "thin" => 100,
                "light" => 300,
                "regular" | "normal" => 400,
                "medium" => 500,
                "semibold" | "semi_bold" => 600,
                "bold" => 700,
                "heavy" | "black" => 900,
                _ => 400,
            },
        };
    }
    if let Some(radius) = slots.radius {
        out.has_flags |= HEMO_STYLE_HAS_RADIUS;
        out.radius = radius.as_f64() as f32;
    }
    if let Some(border) = &slots.border {
        out.has_flags |= HEMO_STYLE_HAS_BORDER;
        out.border_width = border.width.as_f64() as f32;
        if let Some(rgba) = resolve_paint(&border.theme, &border.color, tree, themes, dark_mode) {
            out.border_rgba = rgba;
        }
    }
    if let Some(opacity) = slots.opacity {
        out.has_flags |= HEMO_STYLE_HAS_OPACITY;
        out.opacity = (opacity.as_f64() as f32).clamp(0.0, 1.0);
    }
    if let Some(vis) = slots.visible {
        out.has_flags |= HEMO_STYLE_HAS_VISIBLE;
        out.visible = if vis { 1 } else { 0 };
    }
    if let Some(hover) = &slots.hover {
        if let Some(rgba) =
            resolve_paint(&hover.fill_theme, &hover.fill, tree, themes, dark_mode)
        {
            out.has_flags |= HEMO_STYLE_HAS_HOVER_FILL;
            out.hover_fill_rgba = rgba;
        }
        if let Some(rgba) =
            resolve_paint(&hover.color_theme, &hover.color, tree, themes, dark_mode)
        {
            out.has_flags |= HEMO_STYLE_HAS_HOVER_COLOR;
            out.hover_color_rgba = rgba;
        }
    }
    if let Some(pressed) = &slots.pressed {
        if let Some(rgba) =
            resolve_paint(&pressed.fill_theme, &pressed.fill, tree, themes, dark_mode)
        {
            out.has_flags |= HEMO_STYLE_HAS_PRESSED_FILL;
            out.pressed_fill_rgba = rgba;
        }
    }

    out
}

fn resolve_size(size: StyleSize) -> (u32, f32) {
    match size {
        StyleSize::Fill => (HEMO_SIZE_FILL, 0.0),
        StyleSize::Hug => (HEMO_SIZE_HUG, 0.0),
        StyleSize::Px(n) => (HEMO_SIZE_PX, n.as_f64() as f32),
    }
}

fn resolve_paint(
    theme_paint: &Option<ThemePaint>,
    color: &Option<Color>,
    tree: &EvalTree,
    themes: &ThemeBook,
    dark_mode: bool,
) -> Option<u32> {
    if let Some(tp) = theme_paint {
        let theme_name = tree.resolve(tp.theme);
        let key_name = tree.resolve(tp.key);
        if let Some(rgba) = themes.resolve_color(theme_name, key_name, dark_mode) {
            return Some(rgba);
        }
    }
    if let Some(c) = color {
        return match c {
            Color::Rgba(rgba) => Some(pack_rgba(rgba.r, rgba.g, rgba.b, rgba.a)),
            Color::Role(role_id) => resolve_role_color(tree.resolve(*role_id), dark_mode),
        };
    }
    None
}
