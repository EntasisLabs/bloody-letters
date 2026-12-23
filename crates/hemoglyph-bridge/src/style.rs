use grapheme_runtime::eval_tree::{
    Color, EvalTree, FluidLength, FluidMarginEdge, LengthUnit, StyleLength, StylePadding,
    StyleSize, StyleSlots, StyleWeight, ThemePaint,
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
pub const HEMO_STYLE_IS_MONO: u32 = 1 << 21;
pub const HEMO_STYLE_MARGIN_X_AUTO: u32 = 1 << 22;
pub const HEMO_STYLE_TRANSFORM_UPPER: u32 = 1 << 23;
pub const HEMO_STYLE_HAS_HOVER_BORDER: u32 = 1 << 24;
pub const HEMO_STYLE_DIR_COLUMN: u32 = 1 << 25;
pub const HEMO_STYLE_HAS_MARGIN: u32 = 1 << 26;
pub const HEMO_STYLE_WRAP: u32 = 1 << 27;

pub const HEMO_ALIGN_START: u32 = 0;
pub const HEMO_ALIGN_CENTER: u32 = 1;
pub const HEMO_ALIGN_END: u32 = 2;
pub const HEMO_ALIGN_STRETCH: u32 = 3;

pub const HEMO_JUSTIFY_START: u32 = 0;
pub const HEMO_JUSTIFY_CENTER: u32 = 1;
pub const HEMO_JUSTIFY_END: u32 = 2;
pub const HEMO_JUSTIFY_BETWEEN: u32 = 3;

/// Default desktop viewport dimensions used when resolving fluid lengths (`vw`, `vh`, `clamp()`)
/// and `below(px)` responsive overrides.
pub const DEFAULT_VIEWPORT_W: f32 = 1200.0;
pub const DEFAULT_VIEWPORT_H: f32 = 820.0;
const ROOT_REM_PX: f32 = 16.0;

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
    pub hover_border_rgba: u32,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub _reserved: u32,
}

#[derive(Clone, Copy)]
struct ViewportCtx {
    vw: f32,
    vh: f32,
    em: f32,
}

impl ViewportCtx {
    fn eval_fluid(self, len: &FluidLength) -> f32 {
        match len {
            FluidLength::Unit { value, unit } => {
                let v = value.as_f64() as f32;
                match unit {
                    LengthUnit::Px => v,
                    LengthUnit::Rem => v * ROOT_REM_PX,
                    LengthUnit::Em => v * self.em,
                    LengthUnit::Vw => v * (self.vw * 0.01),
                    LengthUnit::Vh => v * (self.vh * 0.01),
                    LengthUnit::Ch => v * (self.em * 0.56),
                }
            }
            FluidLength::Clamp {
                min,
                preferred,
                max,
            } => {
                let lo = self.eval_fluid(min);
                let mid = self.eval_fluid(preferred);
                let hi = self.eval_fluid(max);
                mid.max(lo).min(hi)
            }
            FluidLength::Min(items) => items
                .iter()
                .map(|item| self.eval_fluid(item))
                .fold(f32::INFINITY, f32::min),
            FluidLength::Max(items) => items
                .iter()
                .map(|item| self.eval_fluid(item))
                .fold(f32::NEG_INFINITY, f32::max),
            FluidLength::Add { left, right } => self.eval_fluid(left) + self.eval_fluid(right),
            FluidLength::Sub { left, right } => self.eval_fluid(left) - self.eval_fluid(right),
        }
    }
}

pub fn resolve_style_info(
    slots: &StyleSlots,
    tree: &EvalTree,
    themes: &ThemeBook,
    dark_mode: bool,
) -> HemoStyleInfo {
    resolve_style_info_for_viewport(
        slots,
        tree,
        themes,
        dark_mode,
        DEFAULT_VIEWPORT_W,
        DEFAULT_VIEWPORT_H,
    )
}

pub fn resolve_style_info_for_viewport(
    slots: &StyleSlots,
    tree: &EvalTree,
    themes: &ThemeBook,
    dark_mode: bool,
    vp_w: f32,
    vp_h: f32,
) -> HemoStyleInfo {
    let mut out = HemoStyleInfo {
        opacity: 1.0,
        visible: 1,
        font_size: 14.0,
        ..Default::default()
    };

    apply_slots(&mut out, slots, tree, themes, dark_mode, vp_w, vp_h);

    // Apply responsive `below(px)` overrides widest-first so narrower breakpoints win.
    if !slots.below.is_empty() {
        let mut active: Vec<_> = slots
            .below
            .iter()
            .filter(|b| vp_w <= b.px as f32)
            .collect();
        active.sort_by(|a, b| b.px.cmp(&a.px));
        for br in active {
            apply_slots(&mut out, &br.style, tree, themes, dark_mode, vp_w, vp_h);
        }
    }

    out
}

fn apply_slots(
    out: &mut HemoStyleInfo,
    slots: &StyleSlots,
    tree: &EvalTree,
    themes: &ThemeBook,
    dark_mode: bool,
    vp_w: f32,
    vp_h: f32,
) {
    // Resolve font size first so `em` and `ch` lengths on this element use it.
    let base_ctx = ViewportCtx {
        vw: vp_w,
        vh: vp_h,
        em: if (out.has_flags & HEMO_STYLE_HAS_FONT_SIZE) != 0 {
            out.font_size
        } else {
            ROOT_REM_PX
        },
    };
    if let Some(fluid_sz) = &slots.fluid.size {
        out.has_flags |= HEMO_STYLE_HAS_FONT_SIZE;
        out.font_size = base_ctx.eval_fluid(fluid_sz).max(8.0);
    } else if let Some(size) = slots.size {
        out.has_flags |= HEMO_STYLE_HAS_FONT_SIZE;
        out.font_size = (size.as_f64() as f32).max(8.0);
    }

    let ctx = ViewportCtx {
        vw: vp_w,
        vh: vp_h,
        em: if (out.has_flags & HEMO_STYLE_HAS_FONT_SIZE) != 0 {
            out.font_size
        } else {
            ROOT_REM_PX
        },
    };

    if let Some(fluid_w) = &slots.fluid.width {
        out.has_flags |= HEMO_STYLE_HAS_WIDTH;
        out.width_kind = HEMO_SIZE_PX;
        out.width_px = ctx.eval_fluid(fluid_w).max(0.0);
    } else if let Some(w) = slots.width {
        out.has_flags |= HEMO_STYLE_HAS_WIDTH;
        let (k, px) = resolve_size(w);
        out.width_kind = k;
        out.width_px = px;
    }

    if let Some(fluid_h) = &slots.fluid.height {
        out.has_flags |= HEMO_STYLE_HAS_HEIGHT;
        out.height_kind = HEMO_SIZE_PX;
        out.height_px = ctx.eval_fluid(fluid_h).max(0.0);
    } else if let Some(h) = slots.height {
        out.has_flags |= HEMO_STYLE_HAS_HEIGHT;
        let (k, px) = resolve_size(h);
        out.height_kind = k;
        out.height_px = px;
    }

    if let Some(min) = &slots.fluid.min {
        if let Some(w) = &min.width {
            out.has_flags |= HEMO_STYLE_HAS_MIN_W;
            out.min_w = ctx.eval_fluid(w).max(0.0);
        }
        if let Some(h) = &min.height {
            out.has_flags |= HEMO_STYLE_HAS_MIN_H;
            out.min_h = ctx.eval_fluid(h).max(0.0);
        }
    } else if let Some(min) = slots.min {
        if let Some(w) = min.width {
            out.has_flags |= HEMO_STYLE_HAS_MIN_W;
            out.min_w = w.as_f64() as f32;
        }
        if let Some(h) = min.height {
            out.has_flags |= HEMO_STYLE_HAS_MIN_H;
            out.min_h = h.as_f64() as f32;
        }
    }

    if let Some(max) = &slots.fluid.max {
        if let Some(w) = &max.width {
            out.has_flags |= HEMO_STYLE_HAS_MAX_W;
            out.max_w = ctx.eval_fluid(w).max(0.0);
        }
        if let Some(h) = &max.height {
            out.has_flags |= HEMO_STYLE_HAS_MAX_H;
            out.max_h = ctx.eval_fluid(h).max(0.0);
        }
    } else if let Some(max) = slots.max {
        if let Some(w) = max.width {
            out.has_flags |= HEMO_STYLE_HAS_MAX_W;
            out.max_w = w.as_f64() as f32;
        }
        if let Some(h) = max.height {
            out.has_flags |= HEMO_STYLE_HAS_MAX_H;
            out.max_h = h.as_f64() as f32;
        }
    }

    if let Some(fpad) = &slots.fluid.padding {
        out.has_flags |= HEMO_STYLE_HAS_PADDING;
        if let Some(t) = &fpad.top {
            out.pad_top = ctx.eval_fluid(t).max(0.0);
        }
        if let Some(r) = &fpad.right {
            out.pad_right = ctx.eval_fluid(r).max(0.0);
        }
        if let Some(b) = &fpad.bottom {
            out.pad_bottom = ctx.eval_fluid(b).max(0.0);
        }
        if let Some(l) = &fpad.left {
            out.pad_left = ctx.eval_fluid(l).max(0.0);
        }
    } else if let Some(pad) = slots.padding {
        out.has_flags |= HEMO_STYLE_HAS_PADDING;
        match pad {
            StylePadding::Uniform(n) => {
                let p = (n.as_f64() as f32).max(0.0);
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
                if let Some(n) = top {
                    out.pad_top = (n.as_f64() as f32).max(0.0);
                }
                if let Some(n) = right {
                    out.pad_right = (n.as_f64() as f32).max(0.0);
                }
                if let Some(n) = bottom {
                    out.pad_bottom = (n.as_f64() as f32).max(0.0);
                }
                if let Some(n) = left {
                    out.pad_left = (n.as_f64() as f32).max(0.0);
                }
            }
        }
    }

    if let Some(fgap) = &slots.fluid.gap {
        out.has_flags |= HEMO_STYLE_HAS_GAP;
        out.gap = ctx.eval_fluid(fgap).max(0.0);
    } else if let Some(gap) = slots.gap {
        out.has_flags |= HEMO_STYLE_HAS_GAP;
        out.gap = (gap.as_f64() as f32).max(0.0);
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

    if let Some(font_id) = slots.font {
        let name = tree.resolve(font_id).to_ascii_lowercase();
        if name.contains("mono") || name.contains("code") || name.contains("courier") {
            out.has_flags |= HEMO_STYLE_IS_MONO;
        } else {
            out.has_flags &= !HEMO_STYLE_IS_MONO;
        }
    }

    if let Some(transform_id) = slots.transform {
        if tree.resolve(transform_id).eq_ignore_ascii_case("uppercase") {
            out.has_flags |= HEMO_STYLE_TRANSFORM_UPPER;
        } else {
            out.has_flags &= !HEMO_STYLE_TRANSFORM_UPPER;
        }
    }

    if let Some(dir_id) = slots.direction {
        if tree.resolve(dir_id).eq_ignore_ascii_case("column") {
            out.has_flags |= HEMO_STYLE_DIR_COLUMN;
        } else {
            out.has_flags &= !HEMO_STYLE_DIR_COLUMN;
        }
    }

    if let Some(fmargin) = &slots.fluid.margin {
        if matches!(fmargin.left, Some(FluidMarginEdge::Auto))
            && matches!(fmargin.right, Some(FluidMarginEdge::Auto))
        {
            out.has_flags |= HEMO_STYLE_MARGIN_X_AUTO;
        }
        let mut any_num = false;
        if let Some(FluidMarginEdge::Length(len)) = &fmargin.top {
            out.margin_top = ctx.eval_fluid(len).max(0.0);
            any_num = true;
        }
        if let Some(FluidMarginEdge::Length(len)) = &fmargin.right {
            out.margin_right = ctx.eval_fluid(len).max(0.0);
            any_num = true;
        }
        if let Some(FluidMarginEdge::Length(len)) = &fmargin.bottom {
            out.margin_bottom = ctx.eval_fluid(len).max(0.0);
            any_num = true;
        }
        if let Some(FluidMarginEdge::Length(len)) = &fmargin.left {
            out.margin_left = ctx.eval_fluid(len).max(0.0);
            any_num = true;
        }
        if any_num {
            out.has_flags |= HEMO_STYLE_HAS_MARGIN;
        }
    } else if let Some(margin) = slots.margin {
        if matches!(margin.left, Some(StyleLength::Auto))
            && matches!(margin.right, Some(StyleLength::Auto))
        {
            out.has_flags |= HEMO_STYLE_MARGIN_X_AUTO;
        }
        let mut any_num = false;
        if let Some(StyleLength::Px(n)) = margin.top {
            out.margin_top = (n.as_f64() as f32).max(0.0);
            any_num = true;
        }
        if let Some(StyleLength::Px(n)) = margin.right {
            out.margin_right = (n.as_f64() as f32).max(0.0);
            any_num = true;
        }
        if let Some(StyleLength::Px(n)) = margin.bottom {
            out.margin_bottom = (n.as_f64() as f32).max(0.0);
            any_num = true;
        }
        if let Some(StyleLength::Px(n)) = margin.left {
            out.margin_left = (n.as_f64() as f32).max(0.0);
            any_num = true;
        }
        if any_num {
            out.has_flags |= HEMO_STYLE_HAS_MARGIN;
        }
    }

    if let Some(wrap) = slots.wrap {
        if wrap {
            out.has_flags |= HEMO_STYLE_WRAP;
        } else {
            out.has_flags &= !HEMO_STYLE_WRAP;
        }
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

    if let Some(fradius) = &slots.fluid.radius {
        out.has_flags |= HEMO_STYLE_HAS_RADIUS;
        out.radius = ctx.eval_fluid(fradius).max(0.0);
    } else if let Some(radius) = slots.radius {
        out.has_flags |= HEMO_STYLE_HAS_RADIUS;
        out.radius = (radius.as_f64() as f32).max(0.0);
    }

    if let Some(fborder) = &slots.fluid.border {
        out.has_flags |= HEMO_STYLE_HAS_BORDER;
        out.border_width = ctx.eval_fluid(&fborder.width).max(0.0);
        if let Some(rgba) =
            resolve_paint(&fborder.theme, &fborder.color, tree, themes, dark_mode)
        {
            out.border_rgba = rgba;
        }
    } else if let Some(border) = &slots.border {
        out.has_flags |= HEMO_STYLE_HAS_BORDER;
        out.border_width = (border.width.as_f64() as f32).max(0.0);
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
        if let Some(fb) = &hover.fluid.border {
            if let Some(rgba) = resolve_paint(&fb.theme, &fb.color, tree, themes, dark_mode) {
                out.has_flags |= HEMO_STYLE_HAS_HOVER_BORDER;
                out.hover_border_rgba = rgba;
            }
        } else if let Some(b) = &hover.border
            && let Some(rgba) = resolve_paint(&b.theme, &b.color, tree, themes, dark_mode)
        {
            out.has_flags |= HEMO_STYLE_HAS_HOVER_BORDER;
            out.hover_border_rgba = rgba;
        }
    }
    if let Some(pressed) = &slots.pressed
        && let Some(rgba) =
            resolve_paint(&pressed.fill_theme, &pressed.fill, tree, themes, dark_mode)
    {
        out.has_flags |= HEMO_STYLE_HAS_PRESSED_FILL;
        out.pressed_fill_rgba = rgba;
    }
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
