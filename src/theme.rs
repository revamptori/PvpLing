//! Minimal dark translucent PvP visual design palette and 2D drawing primitives.
//!
//! Built exclusively on Starling/Horizon's `DrawContext` (`fill`, `text`, `gui_paint`),
//! keeping batch state flat and avoiding external rendering dependencies.

use mod_api::DrawContext;

// ----- Core Dark PvP Palette (0xAARRGGBB) ------------------------------------

/// Deep obsidian glass surface.
pub const PANEL_BG_RGB: u32 = 0x0E131D;
/// Elevated card surface inside menus.
pub const CARD_BG_RGB: u32 = 0x151C2B;
/// Subtle cool-slate border.
pub const BORDER_SUBTLE: u32 = 0x992A364F;
/// Highlighted / active PvP sky-cyan accent.
pub const ACCENT_CYAN: u32 = 0xFF38BDF8;
/// Soft translucent cyan fill for active tabs/pills.
pub const ACCENT_CYAN_FILL: u32 = 0x3838BDF8;
/// Crisp primary white text.
pub const TEXT_PRIMARY: u32 = 0xFFF1F5F9;
/// Muted secondary slate text.
pub const TEXT_MUTED: u32 = 0xFF94A3B8;
/// Dim tertiary label text.
pub const TEXT_DIM: u32 = 0xFF64748B;

/// Semantic status colors.
pub const COLOR_BENEFICIAL: u32 = 0xFF34D399;
pub const COLOR_HARMFUL: u32 = 0xFFF87171;
pub const COLOR_NEUTRAL: u32 = 0xFF93C5FD;
pub const COLOR_WARNING: u32 = 0xFFFBBF24;
pub const COLOR_DANGER: u32 = 0xFFEF4444;
pub const COLOR_SATURATION_DEFAULT: u32 = 0xFFFFCC33;

/// Standard font line height in Horizon's GUI coordinate space.
pub const FONT_HEIGHT: f32 = 8.0;

// ----- Color & Geometry Helpers ----------------------------------------------

/// Combines an `opacity` in `0.0..=1.0` with a 24-bit `0xRRGGBB` color into `0xAARRGGBB`.
#[inline]
pub fn with_opacity(rgb: u32, opacity: f32) -> u32 {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    (alpha << 24) | (rgb & 0x00FF_FFFF)
}

/// Replaces the alpha channel of `argb` while preserving RGB.
#[inline]
pub fn with_alpha(argb: u32, alpha: u8) -> u32 {
    (u32::from(alpha) << 24) | (argb & 0x00FF_FFFF)
}

/// Linearly interpolates between two `0xRRGGBB` colors at `t` (`0.0..=1.0`), returning `0xFFRRGGBB`.
#[inline]
pub fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar + (br - ar) * t).round() as u32;
    let g = (ag + (bg - ag) * t).round() as u32;
    let bl = (ab + (bb - ab) * t).round() as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | bl
}

/// Vanilla-inspired green -> amber -> red durability hue (`0xFFRRGGBB`) for `ratio` in `0.0..=1.0`.
#[inline]
pub fn durability_color(ratio: f32) -> u32 {
    let r = ratio.clamp(0.0, 1.0);
    if r >= 0.5 {
        lerp_rgb(0xFACC15, 0x34D399, (r - 0.5) * 2.0)
    } else {
        lerp_rgb(0xEF4444, 0xFACC15, r * 2.0)
    }
}

/// Smooth triangle-wave pulse in `0.0..=1.0` with period `period_ms`, driven by `host.millis()`.
#[inline]
pub fn pulse_wave(millis: u64, period_ms: u64) -> f32 {
    if period_ms == 0 {
        return 1.0;
    }
    let phase = (millis % period_ms) as f32 / period_ms as f32;
    if phase < 0.5 {
        phase * 2.0
    } else {
        (1.0 - phase) * 2.0
    }
}

/// Returns `true` when `point` (`[x, y]`) lies inside `rect` (`[x, y, w, h]`).
#[inline]
pub fn rect_contains(rect: [f32; 4], point: [f32; 2]) -> bool {
    let [rx, ry, rw, rh] = rect;
    rw > 0.0
        && rh > 0.0
        && point[0] >= rx
        && point[0] <= rx + rw
        && point[1] >= ry
        && point[1] <= ry + rh
}

// ----- Crisp 2D UI Drawing Helpers -------------------------------------------

/// Draws a 1px-bordered translucent PvP panel.
pub fn draw_panel(draw: &mut dyn DrawContext, rect: [f32; 4], bg_argb: u32, border_argb: u32) {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if (bg_argb >> 24) > 0 {
        draw.fill([x, y, w, h], bg_argb);
    }
    if (border_argb >> 24) > 0 && w >= 2.0 && h >= 2.0 {
        draw.fill([x, y, w, 1.0], border_argb);
        draw.fill([x, y + h - 1.0, w, 1.0], border_argb);
        draw.fill([x, y + 1.0, 1.0, h - 2.0], border_argb);
        draw.fill([x + w - 1.0, y + 1.0, 1.0, h - 2.0], border_argb);
    }
}

/// Draws a horizontal progress/durability bar with a dark track and colored fill.
pub fn draw_bar(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    ratio: f32,
    fill_argb: u32,
    track_argb: u32,
) {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    draw.fill([x, y, w, h], track_argb);
    let filled = (w * ratio.clamp(0.0, 1.0)).round().clamp(0.0, w);
    if filled > 0.0 {
        draw.fill([x, y, filled, h], fill_argb);
    }
}

/// Draws centered single-line text inside `rect`.
pub fn draw_centered_text(
    draw: &mut dyn DrawContext,
    label: &str,
    rect: [f32; 4],
    color: u32,
    shadow: bool,
) {
    let tw = draw.text_width(label);
    let tx = (rect[0] + (rect[2] - tw) * 0.5).floor();
    let ty = (rect[1] + (rect[3] - FONT_HEIGHT) * 0.5).floor();
    draw.text(label, [tx, ty], color, shadow);
}

/// Draws a touchscreen-friendly PvP pill button.
pub fn draw_pill_button(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    label: &str,
    active: bool,
    selected: bool,
    hovered: bool,
    danger: bool,
) {
    let (bg, border, fg) = if !active {
        (0x66111622, 0x442A364F, TEXT_DIM)
    } else if danger {
        let bg = if hovered { 0x66EF4444 } else { 0x38EF4444 };
        (bg, COLOR_DANGER, 0xFFFECACA)
    } else if selected {
        let bg = if hovered { 0x5538BDF8 } else { ACCENT_CYAN_FILL };
        (bg, ACCENT_CYAN, TEXT_PRIMARY)
    } else if hovered {
        (0xCC1E293B, 0xCC475569, TEXT_PRIMARY)
    } else {
        (0xAA151C2B, BORDER_SUBTLE, TEXT_PRIMARY)
    };
    draw_panel(draw, rect, bg, border);
    draw_centered_text(draw, label, rect, fg, active);
}

/// Draws a modern PvP toggle switch (`40x18` recommended) inside `rect`.
pub fn draw_toggle_switch(draw: &mut dyn DrawContext, rect: [f32; 4], value: bool, hovered: bool) {
    let [x, y, w, h] = rect;
    let bg = if value {
        if hovered { 0x8838BDF8 } else { 0x5538BDF8 }
    } else if hovered {
        0xCC1E293B
    } else {
        0xAA0F172A
    };
    let border = if value { ACCENT_CYAN } else { BORDER_SUBTLE };
    draw_panel(draw, rect, bg, border);
    let knob_w = (w * 0.44).round().max(8.0);
    let knob_x = if value {
        x + w - knob_w - 2.0
    } else {
        x + 2.0
    };
    let knob_color = if value { ACCENT_CYAN } else { TEXT_MUTED };
    draw.fill([knob_x, y + 2.0, knob_w, (h - 4.0).max(4.0)], knob_color);
}

/// Draws a horizontal touchscreen slider track + thumb inside `rect`.
pub fn draw_slider(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    ratio: f32,
    value_text: &str,
    hovered: bool,
) {
    let [x, y, w, h] = rect;
    let r = ratio.clamp(0.0, 1.0);
    let bg = if hovered { 0xCC1E293B } else { 0xAA0F172A };
    draw_panel(draw, rect, bg, BORDER_SUBTLE);
    let fill_w = ((w - 2.0) * r).round();
    if fill_w > 0.0 {
        draw.fill([x + 1.0, y + 1.0, fill_w, (h - 2.0).max(1.0)], ACCENT_CYAN_FILL);
    }
    let thumb_x = (x + 1.0 + (w - 6.0).max(0.0) * r).round();
    draw.fill([thumb_x, y + 1.0, 4.0, (h - 2.0).max(2.0)], ACCENT_CYAN);
    draw_centered_text(draw, value_text, rect, TEXT_PRIMARY, true);
}
