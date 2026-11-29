//! Module 1: Armor HUD — displays equipped helmet, chestplate, leggings, and boots
//! with actual Minecraft item textures, exact durability, percentage, visual bars,
//! and low-durability warning highlights.

use crate::hud::HudPosition;
use crate::theme::{
    BORDER_SUBTLE, COLOR_DANGER, COLOR_WARNING, FONT_HEIGHT, PANEL_BG_RGB, TEXT_DIM, TEXT_MUTED,
    TEXT_PRIMARY, draw_bar, draw_panel, durability_color, pulse_wave, with_alpha, with_opacity,
};
use mod_api::client::hud_layout::{Blend, GuiDraw};
use mod_api::{
    ClientHost, ComponentId, DrawContext, EquipmentSlot, Host, Identifier, ItemKey, ItemResource,
    ItemStack, LivingRef, Tag,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Orientation of the Armor HUD box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorLayout {
    #[default]
    Vertical,
    Horizontal,
}

impl ArmorLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vertical => "Vertical",
            Self::Horizontal => "Horizontal",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }
}

/// Persistent configuration for the Armor HUD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArmorConfig {
    pub enabled: bool,
    pub layout: ArmorLayout,
    pub hide_empty_slots: bool,
    pub show_numbers: bool,
    pub show_percent: bool,
    pub show_bar: bool,
    pub low_durability_warning: bool,
    /// Percentage (`1.0..=50.0`) at or below which low-durability warning activates.
    pub low_threshold_pct: f32,
    /// Icon side length in GUI pixels (`12.0..=28.0`; `16.0` is vanilla slot scale).
    pub icon_size: f32,
    /// Gap between slots in GUI pixels (`0.0..=12.0`).
    pub spacing: f32,
    /// Panel background opacity (`0.0..=1.0`).
    pub background_opacity: f32,
    pub position: HudPosition,
}

impl Default for ArmorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            layout: ArmorLayout::Vertical,
            hide_empty_slots: true,
            show_numbers: true,
            show_percent: false,
            show_bar: true,
            low_durability_warning: true,
            low_threshold_pct: 15.0,
            icon_size: 16.0,
            spacing: 3.0,
            background_opacity: 0.58,
            position: HudPosition::default_armor(),
        }
    }
}

impl ArmorConfig {
    pub fn sanitize(&mut self) {
        if !self.low_threshold_pct.is_finite() {
            self.low_threshold_pct = 15.0;
        }
        self.low_threshold_pct = self.low_threshold_pct.clamp(1.0, 50.0);
        if !self.icon_size.is_finite() {
            self.icon_size = 16.0;
        }
        self.icon_size = self.icon_size.clamp(12.0, 28.0);
        if !self.spacing.is_finite() {
            self.spacing = 3.0;
        }
        self.spacing = self.spacing.clamp(0.0, 12.0);
        if !self.background_opacity.is_finite() {
            self.background_opacity = 0.58;
        }
        self.background_opacity = self.background_opacity.clamp(0.0, 1.0);
        self.position.sanitize();
    }
}

/// Ordered armor equipment slots from head to feet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmorSlotKind {
    Helmet,
    Chestplate,
    Leggings,
    Boots,
}

impl ArmorSlotKind {
    pub const ALL: [Self; 4] = [
        Self::Helmet,
        Self::Chestplate,
        Self::Leggings,
        Self::Boots,
    ];

    pub fn equipment_slot(self) -> EquipmentSlot {
        match self {
            Self::Helmet => EquipmentSlot::Head,
            Self::Chestplate => EquipmentSlot::Chest,
            Self::Leggings => EquipmentSlot::Legs,
            Self::Boots => EquipmentSlot::Feet,
        }
    }

    /// Vanilla GUI atlas sprite under `gui/sprites/` for an empty armor slot.
    pub fn empty_slot_sprite(self) -> &'static str {
        match self {
            Self::Helmet => "container/slot/helmet",
            Self::Chestplate => "container/slot/chestplate",
            Self::Leggings => "container/slot/leggings",
            Self::Boots => "container/slot/boots",
        }
    }

    /// Canonical vanilla diamond armor item id used ONLY for the HUD Editor layout preview
    /// when the player currently has no armor equipped.
    pub fn preview_item_id(self) -> &'static str {
        match self {
            Self::Helmet => "minecraft:diamond_helmet",
            Self::Chestplate => "minecraft:diamond_chestplate",
            Self::Leggings => "minecraft:diamond_leggings",
            Self::Boots => "minecraft:diamond_boots",
        }
    }
}

/// Exact durability state of an equipped item; never approximated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PieceDurability {
    /// Damageable item with exact `remaining` uses out of `max` (`max > 0`).
    Damageable {
        damage: u32,
        max: u32,
        remaining: u32,
        percent: f32,
        ratio: f32,
    },
    /// Item is unbreakable (`minecraft:unbreakable`) or has no durability component (`carved_pumpkin`, `elytra` unbreakable, etc.).
    NonDamageable,
}

impl PieceDurability {
    /// Computes exact durability from `damage`, `max_damage`, and `damageable` flag.
    pub fn from_exact(damage: u32, max_damage: Option<u32>, damageable: bool) -> Self {
        match max_damage {
            Some(max) if damageable && max > 0 => {
                let remaining = max.saturating_sub(damage);
                let ratio = (remaining as f32 / max as f32).clamp(0.0, 1.0);
                let percent = ratio * 100.0;
                Self::Damageable {
                    damage,
                    max,
                    remaining,
                    percent,
                    ratio,
                }
            }
            _ => Self::NonDamageable,
        }
    }

    pub fn is_low(self, threshold_pct: f32) -> bool {
        match self {
            Self::Damageable { percent, .. } => percent <= threshold_pct + 1e-4,
            Self::NonDamageable => false,
        }
    }

    /// Formats the text label according to `show_numbers` and `show_percent`.
    pub fn format_label(self, show_numbers: bool, show_percent: bool) -> Option<String> {
        match self {
            Self::Damageable {
                remaining, percent, ..
            } => match (show_numbers, show_percent) {
                (true, true) => Some(format!("{remaining} ({:.0}%)", percent.round())),
                (true, false) => Some(remaining.to_string()),
                (false, true) => Some(format!("{:.0}%", percent.round())),
                (false, false) => None,
            },
            Self::NonDamageable => {
                if show_numbers || show_percent {
                    Some("∞".to_owned())
                } else {
                    None
                }
            }
        }
    }
}

/// Extracts an integer from an NBT `Tag` (`minecraft:max_damage`).
pub fn tag_u32(tag: &Tag) -> Option<u32> {
    match tag {
        Tag::Int(v) if *v > 0 => u32::try_from(*v).ok(),
        Tag::Short(v) if *v > 0 => u32::try_from(*v).ok(),
        Tag::Long(v) if *v > 0 => u32::try_from(*v).ok(),
        Tag::Byte(v) if *v > 0 => u32::try_from(*v).ok(),
        _ => None,
    }
}

/// Resolves exact durability of an `ItemStack` from `Host`, checking per-stack
/// `minecraft:max_damage` overrides before falling back to `host.max_damage(item)`.
pub fn read_stack_durability(host: &dyn Host, stack: &ItemStack) -> PieceDurability {
    let resource = ItemResource::of(stack);
    let damageable = resource.damageable(host);
    let stack_max = ComponentId::new("minecraft:max_damage")
        .and_then(|id| resource.value(host, &id))
        .and_then(|tag| tag_u32(&tag));
    let max = stack_max.or_else(|| host.max_damage(stack.item()));
    PieceDurability::from_exact(stack.damage(), max, damageable)
}

/// Visual icon source for a slot.
#[derive(Clone, Debug)]
pub enum SlotIcon {
    /// Real equipped stack (with optional undamaged visual clone so custom durability bar doesn't double-draw).
    Equipped {
        raw: ItemStack,
        undamaged_visual: Option<ItemStack>,
    },
    /// HUD-Editor-only preview icon by `ItemKey`.
    PreviewItem(Option<ItemKey>),
    /// Empty armor slot silhouette.
    Empty,
}

/// Snapshot of a single armor slot for rendering.
#[derive(Clone, Debug)]
pub struct ArmorSlotView {
    pub slot: ArmorSlotKind,
    pub icon: SlotIcon,
    pub durability: Option<PieceDurability>,
}

impl ArmorSlotView {
    pub fn is_empty(&self) -> bool {
        matches!(self.icon, SlotIcon::Empty)
    }
}

/// Collects live equipped armor slots from the local player's `LivingRef`.
pub fn collect_live_armor(host: &dyn ClientHost, living: LivingRef) -> [ArmorSlotView; 4] {
    let damage_component = ComponentId::new("minecraft:damage");
    ArmorSlotKind::ALL.map(|slot| {
        match living.equipment(host, slot.equipment_slot()) {
            Some(stack) if stack.count() > 0 && stack.item().id(host) != "minecraft:air" => {
                let durability = read_stack_durability(host, &stack);
                let undamaged_visual = damage_component.as_ref().and_then(|dmg_id| {
                    ItemResource::of(&stack)
                        .without_component(host, dmg_id)
                        .to_stack(1)
                });
                ArmorSlotView {
                    slot,
                    icon: SlotIcon::Equipped {
                        raw: stack,
                        undamaged_visual,
                    },
                    durability: Some(durability),
                }
            }
            _ => ArmorSlotView {
                slot,
                icon: SlotIcon::Empty,
                durability: None,
            },
        }
    })
}

/// Builds clearly marked preview slots ONLY for the HUD Editor when the player wears no armor.
pub fn build_editor_preview_armor(host: &dyn ClientHost) -> [ArmorSlotView; 4] {
    let samples = [
        (ArmorSlotKind::Helmet, 329, 363),
        (ArmorSlotKind::Chestplate, 498, 528),
        (ArmorSlotKind::Leggings, 64, 495), // Exercises low-durability warning preview
        (ArmorSlotKind::Boots, 412, 429),
    ];
    samples.map(|(slot, rem, max)| {
        let dmg = max - rem;
        let key = Identifier::parse(slot.preview_item_id())
            .ok()
            .and_then(|ident| host.item_key(&ident));
        ArmorSlotView {
            slot,
            icon: SlotIcon::PreviewItem(key),
            durability: Some(PieceDurability::from_exact(dmg, Some(max), true)),
        }
    })
}

/// Measures the bounding box `[width, height]` of the Armor HUD for the visible slots.
pub fn measure_armor_hud(
    draw: &dyn DrawContext,
    slots: &[ArmorSlotView],
    config: &ArmorConfig,
) -> Option<[f32; 2]> {
    let visible: Vec<&ArmorSlotView> = slots
        .iter()
        .filter(|s| !(config.hide_empty_slots && s.is_empty()))
        .collect();
    if visible.is_empty() {
        return None;
    }

    let pad = 4.0;
    let icon = config.icon_size;
    let bar_h = if config.show_bar { 3.0 } else { 0.0 };

    match config.layout {
        ArmorLayout::Vertical => {
            let mut max_text_w = 0.0_f32;
            for s in &visible {
                if let Some(dur) = s.durability {
                    if let Some(label) = dur.format_label(config.show_numbers, config.show_percent)
                    {
                        max_text_w = max_text_w.max(draw.text_width(&label));
                    }
                } else if !config.hide_empty_slots
                    && (config.show_numbers || config.show_percent)
                {
                    max_text_w = max_text_w.max(draw.text_width("—"));
                }
            }
            let right_col_w = if config.show_bar {
                max_text_w.max(30.0)
            } else {
                max_text_w
            };
            let content_w = if right_col_w > 0.0 {
                icon + 4.0 + right_col_w
            } else {
                icon
            };
            let row_h = icon.max(FONT_HEIGHT + bar_h + 2.0);
            let total_h =
                visible.len() as f32 * row_h + (visible.len().saturating_sub(1)) as f32 * config.spacing;
            Some([(content_w + pad * 2.0).ceil(), (total_h + pad * 2.0).ceil()])
        }
        ArmorLayout::Horizontal => {
            let mut cell_widths = Vec::with_capacity(visible.len());
            let has_label = config.show_numbers || config.show_percent;
            for s in &visible {
                let lw = s
                    .durability
                    .and_then(|d| d.format_label(config.show_numbers, config.show_percent))
                    .map_or_else(
                        || if has_label { draw.text_width("—") } else { 0.0 },
                        |l| draw.text_width(&l),
                    );
                cell_widths.push(icon.max(lw).max(if config.show_bar { 18.0 } else { icon }) + 4.0);
            }
            let sum_w: f32 = cell_widths.iter().sum();
            let gaps = (visible.len().saturating_sub(1)) as f32 * config.spacing;
            let mut cell_h = icon;
            if config.show_bar {
                cell_h += 2.0 + bar_h;
            }
            if has_label {
                cell_h += 2.0 + FONT_HEIGHT;
            }
            Some([(sum_w + gaps + pad * 2.0).ceil(), (cell_h + pad * 2.0).ceil()])
        }
    }
}

/// Renders the Armor HUD inside `rect` (`[x, y, w, h]`).
pub fn render_armor_hud(
    draw: &mut dyn DrawContext,
    slots: &[ArmorSlotView],
    config: &ArmorConfig,
    rect: [f32; 4],
    millis: u64,
    text_shadow: bool,
) {
    let visible: Vec<&ArmorSlotView> = slots
        .iter()
        .filter(|s| !(config.hide_empty_slots && s.is_empty()))
        .collect();
    if visible.is_empty() {
        return;
    }

    let any_low = config.low_durability_warning
        && visible.iter().any(|s| {
            s.durability
                .is_some_and(|d| d.is_low(config.low_threshold_pct))
        });

    let pulse = pulse_wave(millis, 850);
    let border = if any_low {
        let alpha = (140.0 + 115.0 * pulse).round() as u8;
        with_alpha(COLOR_DANGER, alpha)
    } else {
        BORDER_SUBTLE
    };
    draw_panel(
        draw,
        rect,
        with_opacity(PANEL_BG_RGB, config.background_opacity),
        border,
    );

    let pad = 4.0;
    let icon_sz = config.icon_size;
    let bar_h = if config.show_bar { 2.0 } else { 0.0 };

    match config.layout {
        ArmorLayout::Vertical => {
            let row_h = icon_sz.max(FONT_HEIGHT + if config.show_bar { 5.0 } else { 0.0 });
            let mut cy = rect[1] + pad;
            let inner_right = rect[0] + rect[2] - pad;

            for entry in visible {
                let ix = rect[0] + pad;
                let iy = (cy + (row_h - icon_sz) * 0.5).floor();
                let is_low = config.low_durability_warning
                    && entry
                        .durability
                        .is_some_and(|d| d.is_low(config.low_threshold_pct));

                if is_low {
                    let warn_alpha = (35.0 + 55.0 * pulse).round() as u8;
                    draw.fill(
                        [ix - 1.0, cy - 1.0, rect[2] - pad * 2.0 + 2.0, row_h + 2.0],
                        with_alpha(COLOR_DANGER, warn_alpha),
                    );
                }

                draw_slot_icon(draw, entry, [ix, iy], icon_sz, config.show_bar);

                let text_x = ix + icon_sz + 4.0;
                let avail_w = (inner_right - text_x).max(0.0);
                if avail_w > 2.0 {
                    match entry.durability {
                        Some(dur) => {
                            let label = dur.format_label(config.show_numbers, config.show_percent);
                            let (ratio, col) = match dur {
                                PieceDurability::Damageable { ratio, .. } => {
                                    let base = durability_color(ratio);
                                    let c = if is_low && pulse > 0.5 {
                                        COLOR_WARNING
                                    } else {
                                        base
                                    };
                                    (ratio, c)
                                }
                                PieceDurability::NonDamageable => (1.0, TEXT_MUTED),
                            };

                            if let Some(lbl) = label {
                                let ty = if config.show_bar {
                                    cy + 1.0
                                } else {
                                    (cy + (row_h - FONT_HEIGHT) * 0.5).floor()
                                };
                                draw.text(&lbl, [text_x, ty], col, text_shadow);
                            }
                            if config.show_bar {
                                let by = if config.show_numbers || config.show_percent {
                                    cy + FONT_HEIGHT + 3.0
                                } else {
                                    (cy + (row_h - bar_h) * 0.5).floor()
                                };
                                draw_bar(
                                    draw,
                                    [text_x, by, avail_w, bar_h],
                                    ratio,
                                    col,
                                    0xAA09_0D16,
                                );
                            }
                        }
                        None => {
                            if config.show_numbers || config.show_percent {
                                let ty = (cy + (row_h - FONT_HEIGHT) * 0.5).floor();
                                draw.text("—", [text_x, ty], TEXT_DIM, false);
                            }
                        }
                    }
                }
                cy += row_h + config.spacing;
            }
        }
        ArmorLayout::Horizontal => {
            let mut cx = rect[0] + pad;
            let top_y = rect[1] + pad;
            let has_label = config.show_numbers || config.show_percent;

            for entry in visible {
                let label = entry
                    .durability
                    .and_then(|d| d.format_label(config.show_numbers, config.show_percent))
                    .or_else(|| has_label.then(|| "—".to_owned()));
                let lw = label.as_deref().map_or(0.0, |l| draw.text_width(l));
                let cell_w =
                    icon_sz.max(lw).max(if config.show_bar { 18.0 } else { icon_sz }) + 4.0;
                let is_low = config.low_durability_warning
                    && entry
                        .durability
                        .is_some_and(|d| d.is_low(config.low_threshold_pct));

                if is_low {
                    let warn_alpha = (35.0 + 55.0 * pulse).round() as u8;
                    draw.fill(
                        [cx, top_y - 1.0, cell_w, rect[3] - pad * 2.0 + 2.0],
                        with_alpha(COLOR_DANGER, warn_alpha),
                    );
                }

                let ix = (cx + (cell_w - icon_sz) * 0.5).floor();
                draw_slot_icon(draw, entry, [ix, top_y], icon_sz, config.show_bar);

                let mut cur_y = top_y + icon_sz + 2.0;
                let (ratio, col) = match entry.durability {
                    Some(PieceDurability::Damageable { ratio, .. }) => {
                        let base = durability_color(ratio);
                        let c = if is_low && pulse > 0.5 {
                            COLOR_WARNING
                        } else {
                            base
                        };
                        (ratio, c)
                    }
                    Some(PieceDurability::NonDamageable) => (1.0, TEXT_MUTED),
                    None => (0.0, TEXT_DIM),
                };

                if config.show_bar {
                    if entry.durability.is_some() {
                        draw_bar(
                            draw,
                            [cx + 1.0, cur_y, (cell_w - 2.0).max(2.0), bar_h],
                            ratio,
                            col,
                            0xAA09_0D16,
                        );
                    }
                    cur_y += bar_h + 2.0;
                }

                if let Some(lbl) = label {
                    let tx = (cx + (cell_w - lw) * 0.5).floor();
                    let text_col = if entry.durability.is_none() {
                        TEXT_DIM
                    } else {
                        col
                    };
                    draw.text(&lbl, [tx, cur_y], text_col, text_shadow && entry.durability.is_some());
                }

                cx += cell_w + config.spacing;
            }
        }
    }
}

fn draw_slot_icon(
    draw: &mut dyn DrawContext,
    entry: &ArmorSlotView,
    at: [f32; 2],
    size: f32,
    use_clean_visual: bool,
) {
    match &entry.icon {
        SlotIcon::Equipped {
            raw,
            undamaged_visual,
        } => {
            let chosen = if use_clean_visual {
                undamaged_visual.as_ref().unwrap_or(raw)
            } else {
                raw
            };
            if !draw.item_stack(chosen, at, size) {
                let _ = draw.item(raw.item(), at, size);
            }
        }
        SlotIcon::PreviewItem(Some(item_key)) => {
            if !draw.item(*item_key, at, size) {
                draw_empty_slot_silhouette(draw, entry.slot, at, size);
            }
        }
        SlotIcon::PreviewItem(None) | SlotIcon::Empty => {
            draw_empty_slot_silhouette(draw, entry.slot, at, size);
        }
    }
}

fn draw_empty_slot_silhouette(
    draw: &mut dyn DrawContext,
    slot: ArmorSlotKind,
    at: [f32; 2],
    size: f32,
) {
    let cmd = GuiDraw::Sprite {
        sprite: Cow::Borrowed(slot.empty_slot_sprite()),
        x: at[0].round() as i32,
        y: at[1].round() as i32,
        w: size.round() as i32,
        h: size.round() as i32,
        region: None,
        color: TEXT_PRIMARY & 0x88FF_FFFF,
        blend: Blend::Textured,
    };
    let _ = draw.gui_paint(&[cmd]);
}
