//! HUD positioning, multi-resolution anchoring, Android safe-area clamping,
//! edge/center snapping, overlap prevention, and touchscreen HUD Editor state.

use crate::theme::{
    ACCENT_CYAN, ACCENT_CYAN_FILL, BORDER_SUBTLE, COLOR_WARNING, FONT_HEIGHT, PANEL_BG_RGB,
    TEXT_MUTED, TEXT_PRIMARY, draw_centered_text, draw_panel, draw_pill_button, rect_contains,
    with_opacity,
};
use mod_api::DrawContext;
use serde::{Deserialize, Serialize};

/// Snap threshold in logical GUI pixels when dragging HUD boxes near screen edges or center lines.
pub const SNAP_DISTANCE: f32 = 6.0;
/// Minimum gap maintained between movable HUD boxes when overlap prevention is enabled.
pub const OVERLAP_GAP: f32 = 4.0;

/// Movable HUD elements managed by PvPLing's HUD Editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudElementId {
    Armor,
    Effects,
}

impl HudElementId {
    pub const ALL: [Self; 2] = [Self::Armor, Self::Effects];

    pub fn label(self) -> &'static str {
        match self {
            Self::Armor => "Armor HUD",
            Self::Effects => "Effects HUD",
        }
    }
}

/// Nine-point screen anchor so HUD placements adapt naturally across phone/tablet aspect ratios.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudAnchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl HudAnchor {
    /// Anchor reference point `(ax, ay)` on a screen of `[width, height]` with `safe_margin`.
    pub fn origin(self, screen: [f32; 2], safe_margin: f32) -> [f32; 2] {
        let [w, h] = screen;
        let m = safe_margin.max(0.0);
        match self {
            Self::TopLeft => [m, m],
            Self::TopCenter => [w * 0.5, m],
            Self::TopRight => [w - m, m],
            Self::CenterLeft => [m, h * 0.5],
            Self::CenterRight => [w - m, h * 0.5],
            Self::BottomLeft => [m, h - m],
            Self::BottomCenter => [w * 0.5, h - m],
            Self::BottomRight => [w - m, h - m],
        }
    }

    /// Alignment factor `(fx, fy)` of the element's own `[width, height]` relative to the anchor.
    pub fn self_pivot(self) -> [f32; 2] {
        match self {
            Self::TopLeft => [0.0, 0.0],
            Self::TopCenter => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::CenterLeft => [0.0, 0.5],
            Self::CenterRight => [1.0, 0.5],
            Self::BottomLeft => [0.0, 1.0],
            Self::BottomCenter => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        }
    }
}

/// Persistent anchor-relative placement of a movable HUD element.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudPosition {
    pub anchor: HudAnchor,
    /// Offset in logical GUI pixels from the anchor pivot.
    pub offset_x: f32,
    pub offset_y: f32,
}

impl HudPosition {
    pub const fn new(anchor: HudAnchor, offset_x: f32, offset_y: f32) -> Self {
        Self {
            anchor,
            offset_x,
            offset_y,
        }
    }

    /// Default Android-friendly Armor HUD placement: left of the hotbar or upper-left safe zone
    /// clear of the vanilla hotbar, health rows, and bottom-left mobile movement stick.
    pub const fn default_armor() -> Self {
        Self::new(HudAnchor::TopLeft, 6.0, 28.0)
    }

    /// Default Android-friendly Effects HUD placement: upper-right safe zone clear of bottom-right
    /// look/jump touch buttons and centered hotbar.
    pub const fn default_effects() -> Self {
        Self::new(HudAnchor::TopRight, -6.0, 28.0)
    }

    pub fn sanitize(&mut self) {
        if !self.offset_x.is_finite() {
            self.offset_x = 0.0;
        }
        if !self.offset_y.is_finite() {
            self.offset_y = 0.0;
        }
        self.offset_x = self.offset_x.clamp(-2048.0, 2048.0);
        self.offset_y = self.offset_y.clamp(-2048.0, 2048.0);
    }

    /// Resolves this anchored placement to a clamped `[x, y, w, h]` rectangle on `screen`.
    pub fn resolve(
        self,
        size: [f32; 2],
        screen: [f32; 2],
        safe_margin: f32,
        exclusions: &[[f32; 4]],
    ) -> [f32; 4] {
        let [bw, bh] = [size[0].max(0.0), size[1].max(0.0)];
        let [ origin_x, origin_y ] = self.anchor.origin(screen, safe_margin);
        let [ px, py ] = self.anchor.self_pivot();
        let raw_x = origin_x - bw * px + self.offset_x;
        let raw_y = origin_y - bh * py + self.offset_y;
        clamp_to_safe_area([raw_x, raw_y, bw, bh], screen, safe_margin, exclusions)
    }

    /// Encodes a top-left `[x, y, w, h]` screen rectangle into the nearest `HudAnchor` + offset
    /// so dragging on one resolution adapts proportionally when the window or orientation changes.
    pub fn from_screen_rect(rect: [f32; 4], screen: [f32; 2], safe_margin: f32) -> Self {
        let [x, y, w, h] = rect;
        let [sw, sh] = [screen[0].max(1.0), screen[1].max(1.0)];
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;

        let horiz = if (cx - sw * 0.5).abs() <= sw * 0.14 {
            1 // Center
        } else if cx < sw * 0.5 {
            0 // Left
        } else {
            2 // Right
        };
        let vert = if cy < sh * 0.34 {
            0 // Top
        } else if cy > sh * 0.68 {
            2 // Bottom
        } else {
            1 // Center
        };

        let anchor = match (vert, horiz) {
            (0, 0) => HudAnchor::TopLeft,
            (0, 1) => HudAnchor::TopCenter,
            (0, 2) => HudAnchor::TopRight,
            (1, 0) => HudAnchor::CenterLeft,
            (1, _) => HudAnchor::CenterRight,
            (2, 0) => HudAnchor::BottomLeft,
            (2, 1) => HudAnchor::BottomCenter,
            _ => HudAnchor::BottomRight,
        };

        let [ox, oy] = anchor.origin(screen, safe_margin);
        let [px, py] = anchor.self_pivot();
        Self {
            anchor,
            offset_x: (x - (ox - w * px)).round(),
            offset_y: (y - (oy - h * py)).round(),
        }
    }
}

/// Clamps `rect` inside `screen` respecting `safe_margin` and pushing out of small edge exclusions.
pub fn clamp_to_safe_area(
    rect: [f32; 4],
    screen: [f32; 2],
    safe_margin: f32,
    exclusions: &[[f32; 4]],
) -> [f32; 4] {
    let [mut x, mut y, w, h] = rect;
    let margin = safe_margin.max(0.0);
    let min_x = margin;
    let min_y = margin;
    let max_x = (screen[0] - margin - w).max(min_x);
    let max_y = (screen[1] - margin - h).max(min_y);
    x = x.clamp(min_x, max_x);
    y = y.clamp(min_y, max_y);

    for &[ex, ey, ew, eh] in exclusions {
        if ew <= 0.0 || eh <= 0.0 {
            continue;
        }
        if rects_overlap([x, y, w, h], [ex, ey, ew, eh], 0.0) {
            // Push along shortest axis that stays inside safe screen bounds.
            let push_down = (ey + eh + 2.0) - y;
            let push_up = y - (ey - h - 2.0);
            let push_right = (ex + ew + 2.0) - x;
            let push_left = x - (ex - w - 2.0);

            let mut best_dist = f32::INFINITY;
            let mut best = [x, y];
            for (cand_x, cand_y, dist) in [
                (x, y + push_down, push_down),
                (x, y - push_up, push_up),
                (x + push_right, y, push_right),
                (x - push_left, y, push_left),
            ] {
                if dist >= 0.0
                    && cand_x >= min_x
                    && cand_x <= max_x
                    && cand_y >= min_y
                    && cand_y <= max_y
                    && dist < best_dist
                {
                    best_dist = dist;
                    best = [cand_x, cand_y];
                }
            }
            x = best[0];
            y = best[1];
        }
    }
    [x.round(), y.round(), w, h]
}

/// Active snap guide lines produced while dragging a HUD box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnapGuides {
    pub vertical_x: Option<f32>,
    pub horizontal_y: Option<f32>,
}

/// Snaps `rect` to safe-area edges and screen center axes within `SNAP_DISTANCE`.
pub fn snap_rect(
    rect: [f32; 4],
    screen: [f32; 2],
    safe_margin: f32,
    snap_enabled: bool,
) -> ([f32; 4], SnapGuides) {
    let [mut x, mut y, w, h] = rect;
    let mut guides = SnapGuides::default();
    if !snap_enabled {
        return ([x, y, w, h], guides);
    }

    let m = safe_margin.max(0.0);
    let left_edge = m;
    let right_edge = (screen[0] - m - w).max(m);
    let center_x = (screen[0] - w) * 0.5;

    if (x - left_edge).abs() <= SNAP_DISTANCE {
        x = left_edge;
        guides.vertical_x = Some(left_edge);
    } else if (x - right_edge).abs() <= SNAP_DISTANCE {
        x = right_edge;
        guides.vertical_x = Some(right_edge + w);
    } else if (x - center_x).abs() <= SNAP_DISTANCE {
        x = center_x.round();
        guides.vertical_x = Some((screen[0] * 0.5).round());
    }

    let top_edge = m;
    let bottom_edge = (screen[1] - m - h).max(m);
    let center_y = (screen[1] - h) * 0.5;

    if (y - top_edge).abs() <= SNAP_DISTANCE {
        y = top_edge;
        guides.horizontal_y = Some(top_edge);
    } else if (y - bottom_edge).abs() <= SNAP_DISTANCE {
        y = bottom_edge;
        guides.horizontal_y = Some(bottom_edge + h);
    } else if (y - center_y).abs() <= SNAP_DISTANCE {
        y = center_y.round();
        guides.horizontal_y = Some((screen[1] * 0.5).round());
    }

    ([x.round(), y.round(), w, h], guides)
}

/// Returns `true` when `a` and `b` overlap (expanded by `gap`).
#[inline]
pub fn rects_overlap(a: [f32; 4], b: [f32; 4], gap: f32) -> bool {
    a[2] > 0.0
        && a[3] > 0.0
        && b[2] > 0.0
        && b[3] > 0.0
        && a[0] < b[0] + b[2] + gap
        && a[0] + a[2] + gap > b[0]
        && a[1] < b[1] + b[3] + gap
        && a[1] + a[3] + gap > b[1]
}

/// Prevents `moving` from overlapping `other` by pushing `moving` along the minimum-translation
/// direction that remains inside the safe screen bounds.
pub fn prevent_overlap(
    moving: [f32; 4],
    other: [f32; 4],
    screen: [f32; 2],
    safe_margin: f32,
) -> [f32; 4] {
    if !rects_overlap(moving, other, OVERLAP_GAP) {
        return moving;
    }
    let [x, y, w, h] = moving;
    let [ox, oy, ow, oh] = other;
    let m = safe_margin.max(0.0);
    let max_x = (screen[0] - m - w).max(m);
    let max_y = (screen[1] - m - h).max(m);

    let candidates = [
        [ox - w - OVERLAP_GAP, y],
        [ox + ow + OVERLAP_GAP, y],
        [x, oy - h - OVERLAP_GAP],
        [x, oy + oh + OVERLAP_GAP],
    ];

    let mut best = [x, y];
    let mut best_dist = f32::INFINITY;
    for [cx, cy] in candidates {
        let clamped_x = cx.clamp(m, max_x);
        let clamped_y = cy.clamp(m, max_y);
        if !rects_overlap([clamped_x, clamped_y, w, h], other, OVERLAP_GAP * 0.5) {
            let d = (clamped_x - x).hypot(clamped_y - y);
            if d < best_dist {
                best_dist = d;
                best = [clamped_x, clamped_y];
            }
        }
    }
    [best[0].round(), best[1].round(), w, h]
}

// ----- Interactive Touchscreen HUD Editor ------------------------------------

#[derive(Clone, Debug, Default)]
pub struct HudEditorState {
    pub active_drag: Option<ActiveDrag>,
    pub selected: Option<HudElementId>,
    pub guides: SnapGuides,
}

#[derive(Clone, Copy, Debug)]
pub struct ActiveDrag {
    pub element: HudElementId,
    /// Pointer offset from the element's top-left corner when the drag started.
    pub grab_dx: f32,
    pub grab_dy: f32,
    pub current_rect: [f32; 4],
}

/// Toolbar action returned by tapping HUD Editor controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    ToggleSnap,
    ToggleOverlapPrevention,
    ResetSelected,
    ResetAll,
    BackToSettings,
}

impl HudEditorState {
    pub fn clear_drag(&mut self) {
        self.active_drag = None;
        self.guides = SnapGuides::default();
    }

    pub fn toolbar_rect(screen: [f32; 2]) -> [f32; 4] {
        let w = 316.0_f32.min((screen[0] - 16.0).max(200.0));
        let h = 48.0;
        let x = ((screen[0] - w) * 0.5).round();
        let y = (screen[1] - h - 26.0).max(8.0).round();
        [x, y, w, h]
    }

    pub fn toolbar_buttons(
        screen: [f32; 2],
        snap_enabled: bool,
        prevent_overlap_enabled: bool,
        has_selection: bool,
    ) -> [(EditorAction, [f32; 4], &'static str, bool, bool); 5] {
        let [tx, ty, tw, _] = Self::toolbar_rect(screen);
        let row_y = ty + 22.0;
        let pad = 4.0;
        let btn_w = ((tw - pad * 6.0) / 5.0).floor();
        [
            (
                EditorAction::ToggleSnap,
                [tx + pad, row_y, btn_w, 20.0],
                if snap_enabled { "Snap: ON" } else { "Snap: OFF" },
                true,
                snap_enabled,
            ),
            (
                EditorAction::ToggleOverlapPrevention,
                [tx + pad * 2.0 + btn_w, row_y, btn_w, 20.0],
                if prevent_overlap_enabled {
                    "No-Overlap"
                } else {
                    "Free Overlap"
                },
                true,
                prevent_overlap_enabled,
            ),
            (
                EditorAction::ResetSelected,
                [tx + pad * 3.0 + btn_w * 2.0, row_y, btn_w, 20.0],
                "Reset Box",
                has_selection,
                false,
            ),
            (
                EditorAction::ResetAll,
                [tx + pad * 4.0 + btn_w * 3.0, row_y, btn_w, 20.0],
                "Reset All",
                true,
                false,
            ),
            (
                EditorAction::BackToSettings,
                [tx + pad * 5.0 + btn_w * 4.0, row_y, btn_w, 20.0],
                "Done",
                true,
                true,
            ),
        ]
    }

    /// Draws the HUD Editor safe-area frame, exclusion zones, snap guides, element outlines,
    /// and floating touchscreen toolbar.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_overlay(
        &self,
        draw: &mut dyn DrawContext,
        screen: [f32; 2],
        mouse: [f32; 2],
        safe_margin: f32,
        exclusions: &[[f32; 4]],
        boxes: &[(HudElementId, [f32; 4], bool)],
        snap_enabled: bool,
        prevent_overlap_enabled: bool,
    ) {
        let m = safe_margin.max(0.0);
        // Safe-area boundary frame
        if m >= 1.0 && screen[0] > m * 2.0 && screen[1] > m * 2.0 {
            draw_panel(
                draw,
                [m, m, screen[0] - m * 2.0, screen[1] - m * 2.0],
                0x0000_0000,
                0x4438_BDF8,
            );
        }

        // Visualize Android / screen exclusion zones subtly
        for &[ex, ey, ew, eh] in exclusions {
            if ew > 0.0 && eh > 0.0 {
                draw_panel(draw, [ex, ey, ew, eh], 0x22EF_4444, 0x66EF_4444);
            }
        }

        // Active snap lines
        if let Some(vx) = self.guides.vertical_x {
            draw.fill([vx, 0.0, 1.0, screen[1]], 0xAA38_BDF8);
        }
        if let Some(hy) = self.guides.horizontal_y {
            draw.fill([0.0, hy, screen[0], 1.0], 0xAA38_BDF8);
        }

        // Selection & drag handles around each movable HUD box
        for &(id, rect, is_preview) in boxes {
            let is_selected = self.selected == Some(id);
            let is_dragging = self.active_drag.is_some_and(|d| d.element == id);
            let hovered = rect_contains(rect, mouse);
            let border = if is_dragging {
                COLOR_WARNING
            } else if is_selected || hovered {
                ACCENT_CYAN
            } else {
                0x9994_A3B8
            };
            let fill = if is_dragging {
                0x28FB_BF24
            } else if is_selected {
                ACCENT_CYAN_FILL
            } else {
                0x14FF_FFFF
            };
            let expanded = [rect[0] - 2.0, rect[1] - 2.0, rect[2] + 4.0, rect[3] + 4.0];
            draw_panel(draw, expanded, fill, border);

            // Corner grip squares for touch visibility
            for [gx, gy] in [
                [expanded[0] - 1.0, expanded[1] - 1.0],
                [expanded[0] + expanded[2] - 2.0, expanded[1] - 1.0],
                [expanded[0] - 1.0, expanded[1] + expanded[3] - 2.0],
                [
                    expanded[0] + expanded[2] - 2.0,
                    expanded[1] + expanded[3] - 2.0,
                ],
            ] {
                draw.fill([gx, gy, 3.0, 3.0], border);
            }

            let tag = if is_preview {
                format!("{} (Preview)", id.label())
            } else {
                id.label().to_owned()
            };
            let label_y = if expanded[1] >= 12.0 {
                expanded[1] - 10.0
            } else {
                expanded[1] + expanded[3] + 2.0
            };
            draw.text(&tag, [expanded[0], label_y], TEXT_PRIMARY, true);
        }

        // Floating touchscreen toolbar
        let toolbar = Self::toolbar_rect(screen);
        draw_panel(
            draw,
            toolbar,
            with_opacity(PANEL_BG_RGB, 0.92),
            BORDER_SUBTLE,
        );
        let hint = "Drag HUD boxes with finger/mouse  •  Tap Done when finished";
        draw_centered_text(
            draw,
            hint,
            [toolbar[0], toolbar[1] + 5.0, toolbar[2], FONT_HEIGHT + 4.0],
            TEXT_MUTED,
            true,
        );

        for (_, btn_rect, label, active, selected) in Self::toolbar_buttons(
            screen,
            snap_enabled,
            prevent_overlap_enabled,
            self.selected.is_some(),
        ) {
            draw_pill_button(
                draw,
                btn_rect,
                label,
                active,
                selected,
                rect_contains(btn_rect, mouse),
                false,
            );
        }
    }
}
