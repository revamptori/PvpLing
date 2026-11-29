//! Module 3: Effects HUD (PvPLing Effects) — compact/expanded active status effect display
//! with real `mob_effect/*` atlas icons, exact tick-to-clock timers, infinite duration support,
//! Roman numeral amplifiers, Beneficial/Harmful/Neutral styling, expiration warnings, sorting,
//! and optional suppression of vanilla top-right effect icons.

use crate::hud::HudPosition;
use crate::theme::{
    BORDER_SUBTLE, COLOR_BENEFICIAL, COLOR_HARMFUL, COLOR_NEUTRAL, COLOR_WARNING, FONT_HEIGHT,
    PANEL_BG_RGB, TEXT_MUTED, TEXT_PRIMARY, draw_bar, draw_panel, pulse_wave, with_alpha,
    with_opacity,
};
use mod_api::client::hud_layout::Blend;
use mod_api::{ActiveEffect, ClientHost, DrawContext, EffectCategory, EffectKey, LivingRef};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::ControlFlow;

/// Layout orientation of the Effects HUD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectsLayout {
    #[default]
    Vertical,
    Horizontal,
}

impl EffectsLayout {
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

/// Sorting order for active status effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectSortMode {
    #[default]
    DurationAsc,
    DurationDesc,
    Category,
    Alphabetical,
    VanillaOrder,
}

impl EffectSortMode {
    pub const ALL: [Self; 5] = [
        Self::DurationAsc,
        Self::DurationDesc,
        Self::Category,
        Self::Alphabetical,
        Self::VanillaOrder,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::DurationAsc => "duration_asc",
            Self::DurationDesc => "duration_desc",
            Self::Category => "category",
            Self::Alphabetical => "alphabetical",
            Self::VanillaOrder => "vanilla",
        }
    }

    pub fn from_id_str(s: &str) -> Option<Self> {
        match s {
            "duration_asc" => Some(Self::DurationAsc),
            "duration_desc" => Some(Self::DurationDesc),
            "category" => Some(Self::Category),
            "alphabetical" => Some(Self::Alphabetical),
            "vanilla" => Some(Self::VanillaOrder),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DurationAsc => "Shortest First",
            Self::DurationDesc => "Longest First",
            Self::Category => "Category",
            Self::Alphabetical => "A–Z",
            Self::VanillaOrder => "Vanilla",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::DurationAsc => Self::DurationDesc,
            Self::DurationDesc => Self::Category,
            Self::Category => Self::Alphabetical,
            Self::Alphabetical => Self::VanillaOrder,
            Self::VanillaOrder => Self::DurationAsc,
        }
    }
}

/// Persistent configuration for PvPLing Effects HUD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectsConfig {
    pub enabled: bool,
    /// Compact mode shows icon + Roman badge + timer; Expanded adds full name + progress bar.
    pub compact: bool,
    pub layout: EffectsLayout,
    pub sort_mode: EffectSortMode,
    /// Suppress vanilla's top-right `minecraft:effects` HUD layer when Effects HUD is active.
    pub hide_vanilla_effects: bool,
    /// Show smooth remaining-time progress bar (relative to observed peak duration).
    pub show_progress_bar: bool,
    /// Show Roman numeral `I` for amplifier `0` (`false` hides `I` and shows `II`+ only).
    pub show_level_one: bool,
    /// Seconds remaining (`1..=60`) at or below which expiration warning activates.
    pub warning_seconds: u32,
    /// UI scale factor (`0.75..=1.50`).
    pub scale: f32,
    /// Panel background opacity (`0.0..=1.0`).
    pub background_opacity: f32,
    pub position: HudPosition,
}

impl Default for EffectsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            compact: false,
            layout: EffectsLayout::Vertical,
            sort_mode: EffectSortMode::DurationAsc,
            hide_vanilla_effects: true,
            show_progress_bar: true,
            show_level_one: false,
            warning_seconds: 10,
            scale: 1.0,
            background_opacity: 0.62,
            position: HudPosition::default_effects(),
        }
    }
}

impl EffectsConfig {
    pub fn sanitize(&mut self) {
        self.warning_seconds = self.warning_seconds.clamp(1, 60);
        if !self.scale.is_finite() {
            self.scale = 1.0;
        }
        self.scale = self.scale.clamp(0.75, 1.50);
        if !self.background_opacity.is_finite() {
            self.background_opacity = 0.62;
        }
        self.background_opacity = self.background_opacity.clamp(0.0, 1.0);
        self.position.sanitize();
    }
}

/// Effect polarity used for styling and sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EffectPolarity {
    Beneficial = 0,
    Neutral = 1,
    Harmful = 2,
}

impl EffectPolarity {
    pub fn from_api(cat: Option<EffectCategory>) -> Self {
        match cat {
            Some(EffectCategory::Beneficial) => Self::Beneficial,
            Some(EffectCategory::Harmful) => Self::Harmful,
            Some(EffectCategory::Neutral) | Some(_) | None => Self::Neutral,
        }
    }

    pub fn accent_color(self) -> u32 {
        match self {
            Self::Beneficial => COLOR_BENEFICIAL,
            Self::Harmful => COLOR_HARMFUL,
            Self::Neutral => COLOR_NEUTRAL,
        }
    }
}

/// Formats an effect duration in game ticks (`20` ticks = `1` second) into a crisp timer string.
///
/// - Negative ticks (`-1` in Minecraft 1.19.4+ / 26.3) represent infinite duration (`"∞"`).
/// - Positive ticks round up to the nearest whole second (`(ticks + 19) / 20`), matching
///   vanilla `MobEffectUtil.formatDuration`, formatted as `MM:SS` or `HH:MM:SS`.
pub fn format_effect_duration(duration_ticks: i32) -> String {
    if duration_ticks < 0 {
        return "∞".to_owned();
    }
    if duration_ticks == 0 {
        return "0:00".to_owned();
    }
    let total_secs = ((i64::from(duration_ticks) + 19) / 20).max(0) as u64;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Formats a zero-based Minecraft effect `amplifier` (`0` = level I, `1` = level II, ...)
/// into standard Roman numerals.
pub fn format_amplifier_roman(amplifier: i32, show_level_one: bool) -> Option<String> {
    if amplifier < 0 {
        return None;
    }
    if amplifier == 0 && !show_level_one {
        return None;
    }
    let level = (amplifier as u32).saturating_add(1);
    if level > 399 {
        return Some(format!("{level}"));
    }
    const NUMERALS: &[(u32, &str)] = &[
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut rem = level;
    let mut out = String::with_capacity(6);
    for &(val, sym) in NUMERALS {
        while rem >= val {
            out.push_str(sym);
            rem -= val;
        }
    }
    Some(out)
}

/// Converts a namespaced effect id (`"minecraft:speed"` or `"custom:rage"`) into Horizon's
/// `mob_effect` GUI sprite identifier (`"mob_effect/speed"` or `"custom:mob_effect/rage"`).
pub fn effect_sprite_path(effect_id: &str) -> String {
    match effect_id.split_once(':') {
        Some(("minecraft", path)) => format!("mob_effect/{path}"),
        Some((ns, path)) => format!("{ns}:mob_effect/{path}"),
        None => format!("mob_effect/{effect_id}"),
    }
}

/// Converts `"minecraft:fire_resistance"` into `"effect.minecraft.fire_resistance"` and
/// builds a clean Title Case fallback (`"Fire Resistance"`).
pub fn resolve_effect_display_name(host: &dyn ClientHost, effect_id: &str) -> String {
    let (ns, path) = effect_id.split_once(':').unwrap_or(("minecraft", effect_id));
    let trans_key = format!("effect.{ns}.{path}");
    if let Some(translated) = host.translate(&trans_key)
        && !translated.is_empty()
        && translated != trans_key
    {
        return translated;
    }
    humanize_identifier(path)
}

/// Converts `"fire_resistance"` -> `"Fire Resistance"`.
pub fn humanize_identifier(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 2);
    for part in path.split(['_', '/', '.']).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            for up in first.to_uppercase() {
                out.push(up);
            }
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        path.to_owned()
    } else {
        out
    }
}

#[derive(Clone, Debug)]
struct CachedEffectMeta {
    sprite: String,
    name: String,
    polarity: EffectPolarity,
}

/// Session-scoped non-blocking metadata & peak-duration cache for active effects.
#[derive(Clone, Debug, Default)]
pub struct EffectsRuntimeCache {
    meta: HashMap<EffectKey, CachedEffectMeta>,
    /// Tracks observed peak ticks per `(EffectKey, amplifier)` so progress bars deplete smoothly
    /// without inventing hardcoded potion durations.
    peak_ticks: HashMap<(EffectKey, i32), i32>,
}

impl EffectsRuntimeCache {
    pub fn clear_session(&mut self) {
        self.peak_ticks.clear();
    }

    fn metadata(&mut self, host: &dyn ClientHost, key: EffectKey) -> &CachedEffectMeta {
        self.meta.entry(key).or_insert_with(|| {
            let id = key.id(host).unwrap_or("minecraft:speed");
            let sprite = effect_sprite_path(id);
            let name = resolve_effect_display_name(host, id);
            let polarity = EffectPolarity::from_api(key.category(host));
            CachedEffectMeta {
                sprite,
                name,
                polarity,
            }
        })
    }

    /// Collects and sorts all visible active effects on `living`.
    pub fn collect_live_effects(
        &mut self,
        host: &dyn ClientHost,
        living: LivingRef,
        config: &EffectsConfig,
    ) -> Vec<EffectEntryView> {
        let mut active = Vec::new();
        if living
            .visit_effects(host, &mut |eff| {
                active.push(eff);
                ControlFlow::Continue(())
            })
            .is_err()
        {
            self.peak_ticks.clear();
            return Vec::new();
        }

        // Prune expired peak-duration trackers when effect disappears.
        self.peak_ticks.retain(|&(k, amp), _| {
            active
                .iter()
                .any(|e| e.id == k && e.amplifier == amp && e.duration != 0)
        });

        let warn_ticks = (config.warning_seconds as i32).saturating_mul(20);
        let mut out = Vec::with_capacity(active.len());

        for (vanilla_index, eff) in active.into_iter().enumerate() {
            if !eff.show_icon && !eff.visible {
                continue;
            }
            let ratio = self.observe_ratio(&eff);
            let meta = self.metadata(host, eff.id).clone();
            let roman = format_amplifier_roman(eff.amplifier, config.show_level_one);
            let timer = format_effect_duration(eff.duration);
            let expiring = eff.duration >= 0 && eff.duration <= warn_ticks;

            out.push(EffectEntryView {
                vanilla_index,
                sprite: meta.sprite,
                name: meta.name,
                roman,
                timer,
                duration_ticks: eff.duration,
                progress_ratio: ratio,
                polarity: meta.polarity,
                ambient: eff.ambient,
                expiring,
            });
        }

        sort_effects(&mut out, config.sort_mode);
        out
    }

    fn observe_ratio(&mut self, eff: &ActiveEffect) -> f32 {
        if eff.duration < 0 {
            return 1.0;
        }
        if eff.duration == 0 {
            return 0.0;
        }
        let peak = self
            .peak_ticks
            .entry((eff.id, eff.amplifier))
            .and_modify(|prev| {
                if eff.duration > *prev {
                    *prev = eff.duration;
                }
            })
            .or_insert(eff.duration);
        (eff.duration as f32 / (*peak).max(1) as f32).clamp(0.0, 1.0)
    }
}

/// Snapshot of a single effect row/card ready for deterministic measurement and rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectEntryView {
    pub vanilla_index: usize,
    pub sprite: String,
    pub name: String,
    pub roman: Option<String>,
    pub timer: String,
    pub duration_ticks: i32,
    pub progress_ratio: f32,
    pub polarity: EffectPolarity,
    pub ambient: bool,
    pub expiring: bool,
}

impl EffectEntryView {
    pub fn title_text(&self) -> Cow<'_, str> {
        match &self.roman {
            Some(r) => Cow::Owned(format!("{} {r}", self.name)),
            None => Cow::Borrowed(&self.name),
        }
    }
}

/// Sorts effect views according to `mode`. Infinite effects (`duration_ticks < 0`) are treated
/// as having the longest possible duration.
pub fn sort_effects(entries: &mut [EffectEntryView], mode: EffectSortMode) {
    let duration_rank = |ticks: i32| -> u64 {
        if ticks < 0 {
            u64::MAX
        } else {
            ticks as u64
        }
    };

    entries.sort_by(|a, b| match mode {
        EffectSortMode::DurationAsc => duration_rank(a.duration_ticks)
            .cmp(&duration_rank(b.duration_ticks))
            .then_with(|| a.name.cmp(&b.name)),
        EffectSortMode::DurationDesc => duration_rank(b.duration_ticks)
            .cmp(&duration_rank(a.duration_ticks))
            .then_with(|| a.name.cmp(&b.name)),
        EffectSortMode::Category => a
            .polarity
            .cmp(&b.polarity)
            .then_with(|| duration_rank(a.duration_ticks).cmp(&duration_rank(b.duration_ticks)))
            .then_with(|| a.name.cmp(&b.name)),
        EffectSortMode::Alphabetical => a
            .name
            .cmp(&b.name)
            .then_with(|| a.vanilla_index.cmp(&b.vanilla_index)),
        EffectSortMode::VanillaOrder => a.vanilla_index.cmp(&b.vanilla_index),
    });
    let _ = Ordering::Equal;
}

/// Builds clearly labeled HUD-Editor-only preview entries when the player has 0 active effects.
pub fn build_editor_preview_effects(config: &EffectsConfig) -> Vec<EffectEntryView> {
    let mut list = vec![
        EffectEntryView {
            vanilla_index: 0,
            sprite: "mob_effect/speed".to_owned(),
            name: "Speed".to_owned(),
            roman: format_amplifier_roman(1, config.show_level_one),
            timer: format_effect_duration(1740),
            duration_ticks: 1740,
            progress_ratio: 0.72,
            polarity: EffectPolarity::Beneficial,
            ambient: false,
            expiring: false,
        },
        EffectEntryView {
            vanilla_index: 1,
            sprite: "mob_effect/fire_resistance".to_owned(),
            name: "Fire Resistance".to_owned(),
            roman: format_amplifier_roman(0, config.show_level_one),
            timer: format_effect_duration(160),
            duration_ticks: 160,
            progress_ratio: 0.14,
            polarity: EffectPolarity::Beneficial,
            ambient: false,
            expiring: 160 <= (config.warning_seconds as i32) * 20,
        },
        EffectEntryView {
            vanilla_index: 2,
            sprite: "mob_effect/weakness".to_owned(),
            name: "Weakness".to_owned(),
            roman: format_amplifier_roman(0, config.show_level_one),
            timer: format_effect_duration(640),
            duration_ticks: 640,
            progress_ratio: 0.45,
            polarity: EffectPolarity::Harmful,
            ambient: false,
            expiring: false,
        },
    ];
    sort_effects(&mut list, config.sort_mode);
    list
}

/// Measures the bounding box `[width, height]` of the Effects HUD.
pub fn measure_effects_hud(
    draw: &dyn DrawContext,
    entries: &[EffectEntryView],
    config: &EffectsConfig,
) -> Option<[f32; 2]> {
    if entries.is_empty() {
        return None;
    }
    let scale = config.scale;
    let icon_sz = (18.0 * scale).round().max(12.0);
    let gap = (3.0 * scale).round().max(2.0);
    let pad = (4.0 * scale).round().max(3.0);

    if config.compact {
        let cell_h = icon_sz + 3.0 + FONT_HEIGHT + if config.show_progress_bar { 3.0 } else { 0.0 } + 4.0;
        match config.layout {
            EffectsLayout::Vertical => {
                let mut max_w = 0.0_f32;
                for e in entries {
                    let badge_w = e
                        .roman
                        .as_deref()
                        .map_or(0.0, |r| draw.text_width(r) + 3.0);
                    let row_w = icon_sz + 4.0 + draw.text_width(&e.timer).max(badge_w) + 6.0;
                    max_w = max_w.max(row_w);
                }
                let row_h = icon_sz.max(FONT_HEIGHT * 2.0 + 2.0) + 4.0;
                let total_h =
                    entries.len() as f32 * row_h + (entries.len().saturating_sub(1)) as f32 * gap;
                Some([max_w.ceil(), (total_h + 2.0).ceil()])
            }
            EffectsLayout::Horizontal => {
                let mut sum_w = 0.0_f32;
                for e in entries {
                    let tw = draw.text_width(&e.timer);
                    sum_w += icon_sz.max(tw) + pad * 2.0;
                }
                let total_w = sum_w + (entries.len().saturating_sub(1)) as f32 * gap;
                Some([total_w.ceil(), cell_h.ceil()])
            }
        }
    } else {
        // Expanded card layout
        let bar_extra = if config.show_progress_bar { 4.0 } else { 0.0 };
        let card_h = (icon_sz + 6.0).max(FONT_HEIGHT * 2.0 + 7.0 + bar_extra);
        match config.layout {
            EffectsLayout::Vertical => {
                let mut max_w = 0.0_f32;
                for e in entries {
                    let title = e.title_text();
                    let text_w = draw.text_width(&title).max(draw.text_width(&e.timer));
                    max_w = max_w.max(icon_sz + 7.0 + text_w + pad * 2.0 + 3.0);
                }
                let total_h =
                    entries.len() as f32 * card_h + (entries.len().saturating_sub(1)) as f32 * gap;
                Some([max_w.ceil(), total_h.ceil()])
            }
            EffectsLayout::Horizontal => {
                let mut sum_w = 0.0_f32;
                for e in entries {
                    let title = e.title_text();
                    let text_w = draw.text_width(&title).max(draw.text_width(&e.timer));
                    sum_w += icon_sz + 7.0 + text_w + pad * 2.0 + 3.0;
                }
                let total_w = sum_w + (entries.len().saturating_sub(1)) as f32 * gap;
                Some([total_w.ceil(), card_h.ceil()])
            }
        }
    }
}

/// Renders the Effects HUD inside `rect`.
pub fn render_effects_hud(
    draw: &mut dyn DrawContext,
    entries: &[EffectEntryView],
    config: &EffectsConfig,
    rect: [f32; 4],
    millis: u64,
    text_shadow: bool,
) {
    if entries.is_empty() {
        return;
    }
    let scale = config.scale;
    let icon_sz = (18.0 * scale).round().max(12.0);
    let gap = (3.0 * scale).round().max(2.0);
    let pad = (4.0 * scale).round().max(3.0);
    let pulse = pulse_wave(millis, 750);
    let bg_argb = with_opacity(PANEL_BG_RGB, config.background_opacity);

    if config.compact {
        match config.layout {
            EffectsLayout::Vertical => {
                let row_h = icon_sz.max(FONT_HEIGHT * 2.0 + 2.0) + 4.0;
                let mut cy = rect[1];
                for e in entries {
                    let card_rect = [rect[0], cy, rect[2], row_h];
                    draw_effect_card_shell(draw, card_rect, e, bg_argb, pulse);

                    let ix = rect[0] + 4.0;
                    let iy = (cy + (row_h - icon_sz) * 0.5).floor();
                    draw_effect_sprite(draw, &e.sprite, [ix, iy], icon_sz, e.expiring, pulse);

                    let tx = ix + icon_sz + 4.0;
                    if let Some(roman) = &e.roman {
                        draw.text(roman, [tx, cy + 2.0], e.polarity.accent_color(), text_shadow);
                        draw.text(
                            &e.timer,
                            [tx, cy + FONT_HEIGHT + 3.0],
                            timer_color(e, pulse),
                            text_shadow,
                        );
                    } else {
                        let ty = (cy + (row_h - FONT_HEIGHT) * 0.5).floor();
                        draw.text(&e.timer, [tx, ty], timer_color(e, pulse), text_shadow);
                    }

                    if config.show_progress_bar {
                        draw_bar(
                            draw,
                            [rect[0] + 3.0, cy + row_h - 2.0, (rect[2] - 4.0).max(2.0), 1.0],
                            e.progress_ratio,
                            e.polarity.accent_color(),
                            0x8809_0D16,
                        );
                    }
                    cy += row_h + gap;
                }
            }
            EffectsLayout::Horizontal => {
                let cell_h =
                    icon_sz + 3.0 + FONT_HEIGHT + if config.show_progress_bar { 3.0 } else { 0.0 } + 4.0;
                let mut cx = rect[0];
                for e in entries {
                    let tw = draw.text_width(&e.timer);
                    let cell_w = icon_sz.max(tw) + pad * 2.0;
                    let card_rect = [cx, rect[1], cell_w, cell_h];
                    draw_effect_card_shell(draw, card_rect, e, bg_argb, pulse);

                    let ix = (cx + (cell_w - icon_sz) * 0.5).floor();
                    let iy = rect[1] + 2.0;
                    draw_effect_sprite(draw, &e.sprite, [ix, iy], icon_sz, e.expiring, pulse);

                    if let Some(roman) = &e.roman {
                        let rw = draw.text_width(roman);
                        draw.text(
                            roman,
                            [(cx + cell_w - rw - 2.0).floor(), iy],
                            e.polarity.accent_color(),
                            true,
                        );
                    }

                    let ty = iy + icon_sz + 2.0;
                    draw.text(
                        &e.timer,
                        [(cx + (cell_w - tw) * 0.5).floor(), ty],
                        timer_color(e, pulse),
                        text_shadow,
                    );

                    if config.show_progress_bar {
                        draw_bar(
                            draw,
                            [cx + 2.0, rect[1] + cell_h - 3.0, (cell_w - 4.0).max(2.0), 2.0],
                            e.progress_ratio,
                            e.polarity.accent_color(),
                            0xAA09_0D16,
                        );
                    }
                    cx += cell_w + gap;
                }
            }
        }
    } else {
        // Expanded mode
        let bar_extra = if config.show_progress_bar { 4.0 } else { 0.0 };
        let card_h = (icon_sz + 6.0).max(FONT_HEIGHT * 2.0 + 7.0 + bar_extra);
        let mut cursor = [rect[0], rect[1]];

        for e in entries {
            let title = e.title_text();
            let text_w = draw.text_width(&title).max(draw.text_width(&e.timer));
            let card_w = match config.layout {
                EffectsLayout::Vertical => rect[2],
                EffectsLayout::Horizontal => icon_sz + 7.0 + text_w + pad * 2.0 + 3.0,
            };
            let card_rect = [cursor[0], cursor[1], card_w, card_h];
            draw_effect_card_shell(draw, card_rect, e, bg_argb, pulse);

            let ix = card_rect[0] + 5.0;
            let iy = (card_rect[1] + (card_h - bar_extra - icon_sz) * 0.5).floor();
            draw_effect_sprite(draw, &e.sprite, [ix, iy], icon_sz, e.expiring, pulse);

            let tx = ix + icon_sz + 5.0;
            let ty = card_rect[1] + 3.0;
            draw.text(&title, [tx, ty], TEXT_PRIMARY, text_shadow);
            draw.text(
                &e.timer,
                [tx, ty + FONT_HEIGHT + 2.0],
                timer_color(e, pulse),
                text_shadow,
            );

            if config.show_progress_bar {
                let bx = tx;
                let bw = (card_rect[0] + card_w - pad - bx).max(8.0);
                let by = card_rect[1] + card_h - 4.0;
                draw_bar(
                    draw,
                    [bx, by, bw, 2.0],
                    e.progress_ratio,
                    e.polarity.accent_color(),
                    0xAA09_0D16,
                );
            }

            match config.layout {
                EffectsLayout::Vertical => cursor[1] += card_h + gap,
                EffectsLayout::Horizontal => cursor[0] += card_w + gap,
            }
        }
    }
}

fn draw_effect_card_shell(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    entry: &EffectEntryView,
    bg_argb: u32,
    pulse: f32,
) {
    let accent = entry.polarity.accent_color();
    let border = if entry.expiring {
        let a = (120.0 + 135.0 * pulse).round() as u8;
        with_alpha(COLOR_WARNING, a)
    } else if entry.ambient {
        0x7738_BDF8
    } else {
        BORDER_SUBTLE
    };
    draw_panel(draw, rect, bg_argb, border);
    // 2px left category indicator bar (Beneficial = emerald, Harmful = red, Neutral = slate-blue)
    if rect[3] > 2.0 {
        draw.fill([rect[0], rect[1] + 1.0, 2.0, rect[3] - 2.0], accent);
    }
}

fn draw_effect_sprite(
    draw: &mut dyn DrawContext,
    sprite: &str,
    at: [f32; 2],
    size: f32,
    expiring: bool,
    pulse: f32,
) {
    let alpha = if expiring {
        (135.0 + 120.0 * pulse).round() as u8
    } else {
        255
    };
    let dst = [at[0].round(), at[1].round(), size.round(), size.round()];
    let color = with_alpha(0xFFFF_FFFF, alpha);
    let _ = draw.draw_gui(&mut |canvas| {
        canvas.blit_sprite(sprite, dst, None, color, Blend::Textured)
    });
}

#[inline]
fn timer_color(entry: &EffectEntryView, pulse: f32) -> u32 {
    if entry.duration_ticks < 0 {
        entry.polarity.accent_color()
    } else if entry.expiring {
        if pulse > 0.45 {
            COLOR_WARNING
        } else {
            TEXT_PRIMARY
        }
    } else {
        TEXT_MUTED
    }
}
