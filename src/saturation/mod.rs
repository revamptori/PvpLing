//! Module 2: Hunger Saturation Highlighter — AppleSkin-inspired saturation & exhaustion
//! overlay and held-food restoration preview using exact `PlayerFood` and `minecraft:food`
//! component reads. Never approximates saturation from food level.

use crate::theme::{
    COLOR_SATURATION_DEFAULT, FONT_HEIGHT, TEXT_MUTED, pulse_wave, with_alpha, with_opacity,
};
use mod_api::client::hud_layout::Blend;
use mod_api::{
    ClientHost, ComponentId, DrawContext, Hand, Host, ItemKey, ItemResource, ItemStack,
    ItemTooltipEvent, LivingRef, PlayerFood, PlayerRef, Tag, Text,
};
use serde::{Deserialize, Serialize};

/// Persistent configuration for the Hunger Saturation Highlighter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaturationConfig {
    pub enabled: bool,
    /// 24-bit RGB (`0xRRGGBB`) saturation rim color (default golden `0xFFCC33`).
    pub highlight_rgb: u32,
    /// Preview restored hunger and saturation when holding edible food.
    pub show_food_preview: bool,
    /// Show subtle 0..4 exhaustion progress underlay behind the 10 hunger shanks.
    pub show_exhaustion_bar: bool,
    /// Show exact numerical saturation readout (`14.4`) beside the hunger bar.
    pub show_numeric_saturation: bool,
    /// Append food nutrition & saturation values to item tooltips.
    pub show_item_tooltip: bool,
}

impl Default for SaturationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            highlight_rgb: COLOR_SATURATION_DEFAULT & 0x00FF_FFFF,
            show_food_preview: true,
            show_exhaustion_bar: true,
            show_numeric_saturation: false,
            show_item_tooltip: true,
        }
    }
}

impl SaturationConfig {
    pub fn sanitize(&mut self) {
        self.highlight_rgb &= 0x00FF_FFFF;
    }
}

/// Exact food properties parsed from an item's `minecraft:food` component (Minecraft 26.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodProperties {
    /// Hunger half-shanks restored (`0..=20+`).
    pub nutrition: i32,
    /// Exact saturation points restored in MC 1.20.5+ / 26.3 (`f32`).
    pub saturation: f32,
    /// Whether the item can be eaten when `food == 20` (e.g. Golden Apple, Chorus Fruit).
    pub can_always_eat: bool,
}

/// Parses `minecraft:food` NBT `Tag` without approximations.
pub fn parse_food_tag(tag: &Tag) -> Option<FoodProperties> {
    if !matches!(tag, Tag::Compound(_)) {
        return None;
    }
    let nutrition = match tag.get("nutrition")? {
        Tag::Int(v) => *v,
        Tag::Short(v) => i32::from(*v),
        Tag::Byte(v) => i32::from(*v),
        Tag::Long(v) => i32::try_from(*v).unwrap_or(0),
        _ => return None,
    };
    let saturation = match tag.get("saturation")? {
        Tag::Float(bits) => f32::from_bits(*bits),
        Tag::Double(bits) => f64::from_bits(*bits) as f32,
        Tag::Int(v) => *v as f32,
        Tag::Short(v) => f32::from(*v),
        Tag::Byte(v) => f32::from(*v),
        _ => return None,
    };
    if !saturation.is_finite() || nutrition < 0 {
        return None;
    }
    let can_always_eat = match tag.get("can_always_eat") {
        Some(Tag::Byte(v)) => *v != 0,
        _ => false,
    };
    Some(FoodProperties {
        nutrition,
        saturation: saturation.max(0.0),
        can_always_eat,
    })
}

/// Reads `FoodProperties` of `stack` via `ItemResource::value(host, "minecraft:food")`.
pub fn read_stack_food(host: &dyn Host, stack: &ItemStack) -> Option<FoodProperties> {
    if stack.count() == 0 {
        return None;
    }
    let id = ComponentId::new("minecraft:food")?;
    let tag = ItemResource::of(stack).value(host, &id)?;
    parse_food_tag(&tag)
}

/// Lightweight cache for the player's held food item so steady frames avoid repeated NBT component lookups.
#[derive(Clone, Debug, Default)]
pub struct HeldFoodCache {
    cached_item: Option<(ItemKey, u32, u32)>,
    cached_food: Option<FoodProperties>,
}

impl HeldFoodCache {
    pub fn resolve(&mut self, host: &dyn ClientHost, living: LivingRef) -> Option<FoodProperties> {
        // If actively eating an item, prefer that hand; otherwise check MainHand then OffHand.
        let preferred_hand = host.local_item_use().map(|u| u.hand);
        let candidates = match preferred_hand {
            Some(Hand::Off) => [Hand::Off, Hand::Main],
            _ => [Hand::Main, Hand::Off],
        };

        for hand in candidates {
            if let Some(stack) = living
                .with_hand_item(host, hand, |v| v.project())
                .flatten()
                && stack.count() > 0
            {
                let sig = (stack.item(), stack.damage(), stack.count());
                if self.cached_item == Some(sig) {
                    if self.cached_food.is_some() {
                        return self.cached_food;
                    }
                } else {
                    let parsed = read_stack_food(host, &stack);
                    self.cached_item = Some(sig);
                    self.cached_food = parsed;
                    if parsed.is_some() {
                        return parsed;
                    }
                }
            }
        }
        None
    }

    pub fn clear(&mut self) {
        self.cached_item = None;
        self.cached_food = None;
    }
}

/// Predicted post-consumption hunger & saturation state (`FoodData::eat` in Minecraft 26.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodPrediction {
    pub predicted_food: i32,
    pub predicted_saturation: f32,
    pub gained_food: i32,
    pub gained_saturation: f32,
}

impl FoodPrediction {
    /// Computes exact post-eating hunger and saturation according to vanilla Minecraft 26.3 rules:
    /// `food = min(20, current_food + nutrition)`,
    /// `saturation = min(new_food as f32, current_saturation + food_saturation)`.
    pub fn compute(current: PlayerFood, item: FoodProperties) -> Option<Self> {
        Self::compute_from_values(current.level, current.saturation, item)
    }

    /// Computes predicted post-eating hunger & saturation from raw `level` and `saturation` values.
    pub fn compute_from_values(level: i32, saturation: f32, item: FoodProperties) -> Option<Self> {
        let cur_food = level.clamp(0, 20);
        let cur_sat = saturation.clamp(0.0, cur_food as f32);
        if cur_food >= 20 && !item.can_always_eat {
            return None;
        }
        let predicted_food = (cur_food + item.nutrition).clamp(0, 20);
        let predicted_saturation = (cur_sat + item.saturation).clamp(0.0, predicted_food as f32);
        Some(Self {
            predicted_food,
            predicted_saturation,
            gained_food: (predicted_food - cur_food).max(0),
            gained_saturation: (predicted_saturation - cur_sat).max(0.0),
        })
    }
}

/// Coverage of a single 2-point hunger shank (`n` in `0..10`, right-to-left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShankSaturation {
    Empty,
    /// Partial saturation (`0.0 < frac < 1.0`, where `0.5` = 1 saturation point).
    Partial(f32),
    /// Full 2.0+ saturation points covering this shank.
    Full,
}

/// Computes exact per-shank saturation coverage for `saturation` (`0.0..=20.0`) across the 10 shanks.
pub fn compute_shank_saturation(saturation: f32) -> [ShankSaturation; 10] {
    let sat = if saturation.is_finite() {
        saturation.clamp(0.0, 20.0)
    } else {
        0.0
    };
    std::array::from_fn(|n| {
        let base = (n * 2) as f32;
        let rem = sat - base;
        if rem >= 1.999 {
            ShankSaturation::Full
        } else if rem > 0.001 {
            ShankSaturation::Partial((rem / 2.0).clamp(0.0, 1.0))
        } else {
            ShankSaturation::Empty
        }
    })
}

/// Vanilla right-to-left hunger icon origin `(x, y)` (`9x9` px) for shank `n` (`0..10`),
/// matching `crates/horizon-client-render/src/hud_layout.rs:616,699`.
#[inline]
pub fn hunger_shank_origin(screen_w: f32, screen_h: f32, index_right_to_left: usize) -> [f32; 2] {
    let w = screen_w as i32;
    let h = screen_h as i32;
    let x_right = w / 2 + 91;
    let x = x_right - (index_right_to_left as i32) * 8 - 9;
    let y = h - 39;
    [x as f32, y as f32]
}

/// AppleSkin-inspired 9x9 pixel rim bitmap (`'#'` = bright gold edge, `'.'` = warm inner bevel)
/// contoured around vanilla's 9x9 hunger drumstick sprite so the inner drumstick stays visible.
const SHANK_RIM_FULL: [&[u8; 9]; 9] = [
    b"  ###    ",
    b" #...#   ",
    b"#.....#  ",
    b"#.....## ",
    b" #.....# ",
    b"  #...###",
    b"   ###..#",
    b"     #.##",
    b"      ## ",
];

/// Returns `true` when the vanilla hunger bar is visible for `player`.
pub fn should_render_hunger_overlay(host: &dyn ClientHost, player: PlayerRef) -> bool {
    if player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false) {
        return false;
    }
    // Vanilla hides the player's food row while riding a living mount (`vehicle_hearts > 0`).
    if let Some(vehicle) = player.entity().vehicle(host)
        && host.living(vehicle).is_some()
    {
        return false;
    }
    true
}

/// Renders the Hunger Saturation Highlighter directly over `minecraft:player_health`.
pub fn render_saturation_overlay(
    draw: &mut dyn DrawContext,
    host: &dyn ClientHost,
    player: PlayerRef,
    living: Option<LivingRef>,
    config: &SaturationConfig,
    food_cache: &mut HeldFoodCache,
    text_shadow: bool,
) {
    if !config.enabled || !should_render_hunger_overlay(host, player) {
        return;
    }
    let Some(food) = player.food(host) else {
        return;
    };
    let [sw, sh] = draw.size();
    let base_y = (sh as i32 - 39) as f32;
    let bar_right = ((sw as i32) / 2 + 91) as f32;
    let bar_left = bar_right - 81.0;

    // 1. Optional Exhaustion Underlay (`0.0..=4.0` -> `0..=100%` depleting right-to-left)
    if config.show_exhaustion_bar && food.exhaustion.is_finite() && food.exhaustion > 0.01 {
        let ratio = (food.exhaustion / 4.0).clamp(0.0, 1.0);
        let fill_w = (81.0 * ratio).round();
        if fill_w > 0.0 {
            draw.fill(
                [bar_right - fill_w, base_y - 2.0, fill_w, 1.0],
                0x9994_A3B8,
            );
            draw.fill(
                [bar_right - fill_w, base_y + 9.0, fill_w, 1.0],
                0x6664_748B,
            );
        }
    }

    // 2. Held Food Restoration Preview (pulsing shanks + predicted saturation rim)
    let prediction = if config.show_food_preview {
        living
            .and_then(|liv| food_cache.resolve(host, liv))
            .and_then(|props| FoodPrediction::compute(food, props))
    } else {
        None
    };

    let millis = host.millis();
    let actively_eating = host.local_item_use().is_some();
    let pulse = pulse_wave(millis, if actively_eating { 550 } else { 1300 });
    let preview_alpha = (55.0 + 145.0 * pulse).round() as u8;

    if let Some(pred) = prediction
        && pred.gained_food > 0
    {
        let mut sprites: Vec<(&'static str, [f32; 4])> = Vec::new();
        let cur_food = food.level.clamp(0, 20);
        for n in 0..10 {
            let shank_min = (n * 2) as i32;
            let shank_max = shank_min + 2;
            if pred.predicted_food > cur_food && pred.predicted_food > shank_min && cur_food < shank_max
            {
                let [sx, sy] = hunger_shank_origin(sw, sh, n);
                let sprite = if pred.predicted_food >= shank_max {
                    "hud/food_full"
                } else {
                    "hud/food_half"
                };
                sprites.push((sprite, [sx.round(), sy.round(), 9.0, 9.0]));
            }
        }
        if !sprites.is_empty() {
            let color = with_alpha(0xFFFF_FFFF, preview_alpha);
            let _ = draw.draw_gui(&mut |canvas| {
                for &(sprite, dst) in &sprites {
                    canvas.blit_sprite(sprite, dst, None, color, Blend::Textured)?;
                }
                Ok(())
            });
        }
    }

    // 3. Exact Saturation Highlight Rim on Saturation-Backed Shanks
    let current_shanks = compute_shank_saturation(food.saturation);
    let primary_rim = 0xFF00_0000 | (config.highlight_rgb & 0x00FF_FFFF);
    let secondary_rim = darken_rgb(config.highlight_rgb, 0.72, 0xCC);

    for (n, state) in current_shanks.iter().copied().enumerate() {
        if state == ShankSaturation::Empty {
            continue;
        }
        let [sx, sy] = hunger_shank_origin(sw, sh, n);
        draw_shank_rim(draw, [sx, sy], state, primary_rim, secondary_rim);
    }

    // Predicted additional saturation rim (pulsing translucent)
    if let Some(pred) = prediction
        && pred.gained_saturation > 0.01
    {
        let pred_shanks = compute_shank_saturation(pred.predicted_saturation);
        let pred_primary = with_alpha(primary_rim, preview_alpha);
        let pred_secondary = with_alpha(secondary_rim, preview_alpha / 2);
        for n in 0..10 {
            if current_shanks[n] != ShankSaturation::Full
                && pred_shanks[n] != ShankSaturation::Empty
                && pred_shanks[n] != current_shanks[n]
            {
                let [sx, sy] = hunger_shank_origin(sw, sh, n);
                draw_shank_rim(draw, [sx, sy], pred_shanks[n], pred_primary, pred_secondary);
            }
        }
    }

    // 4. Optional Numerical Saturation Readout
    if config.show_numeric_saturation {
        let label = match prediction {
            Some(pred) if pred.gained_saturation > 0.05 => {
                format!("{:.1} (+{:.1})", food.saturation.max(0.0), pred.gained_saturation)
            }
            _ => format!("{:.1}", food.saturation.max(0.0)),
        };
        let tw = draw.text_width(&label);
        let tx = bar_right + 4.0;
        let ty = base_y + 1.0;
        if tx + tw + 3.0 <= sw {
            draw.fill(
                [tx - 2.0, ty - 1.0, tw + 4.0, FONT_HEIGHT + 2.0],
                with_opacity(0x0E131D, 0.55),
            );
            draw.text(&label, [tx, ty], primary_rim, text_shadow);
        } else {
            // Compact screen fallback: right-aligned just above the hunger shanks
            draw.text(
                &label,
                [(bar_right - tw).max(bar_left), base_y - FONT_HEIGHT - 2.0],
                primary_rim,
                text_shadow,
            );
        }
    }
}

fn draw_shank_rim(
    draw: &mut dyn DrawContext,
    origin: [f32; 2],
    coverage: ShankSaturation,
    edge_argb: u32,
    bevel_argb: u32,
) {
    // Vanilla shanks fill from right to left within each 9x9 icon as well.
    let min_col = match coverage {
        ShankSaturation::Empty => return,
        ShankSaturation::Full => 0,
        ShankSaturation::Partial(frac) => {
            let cols = (frac * 9.0).ceil() as usize;
            9usize.saturating_sub(cols.clamp(1, 9))
        }
    };

    for (row, line) in SHANK_RIM_FULL.iter().enumerate() {
        for (col, &px) in line.iter().enumerate() {
            if col < min_col {
                continue;
            }
            let color = match px {
                b'#' => Some(edge_argb),
                b'.' => Some(bevel_argb),
                _ => None,
            };
            if let Some(argb) = color {
                draw.fill([origin[0] + col as f32, origin[1] + row as f32, 1.0, 1.0], argb);
            }
        }
    }
}

#[inline]
fn darken_rgb(rgb: u32, factor: f32, alpha: u8) -> u32 {
    let r = (((rgb >> 16) & 0xFF) as f32 * factor).round() as u32;
    let g = (((rgb >> 8) & 0xFF) as f32 * factor).round() as u32;
    let b = ((rgb & 0xFF) as f32 * factor).round() as u32;
    (u32::from(alpha) << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF)
}

/// Appends exact food restoration lines to `ItemTooltipEvent` when enabled.
pub fn append_food_tooltip(
    host: &dyn ClientHost,
    event: &mut ItemTooltipEvent<'_>,
    config: &SaturationConfig,
) {
    if !config.enabled || !config.show_item_tooltip {
        return;
    }
    let Some(stack) = event.stack.project() else {
        return;
    };
    let Some(food) = read_stack_food(host, &stack) else {
        return;
    };
    if food.nutrition == 0 && food.saturation <= 0.0 {
        return;
    }
    let shanks = food.nutrition as f32 * 0.5;
    let hunger_str = if food.nutrition % 2 == 0 {
        format!("+{} Hunger ({:.0} shanks)", food.nutrition, shanks)
    } else {
        format!("+{} Hunger ({:.1} shanks)", food.nutrition, shanks)
    };
    let sat_str = format!("+{:.1} Saturation", food.saturation);

    let mut line1 = Text::literal(hunger_str);
    line1.style.color = Some("#FBBF24".to_owned());
    let mut line2 = Text::literal(sat_str);
    line2.style.color = Some(format!("#{:06X}", config.highlight_rgb & 0x00FF_FFFF));

    let _ = event.lines.push(line1, u32::MAX);
    let _ = event.lines.push(line2, u32::MAX);
    let _ = TEXT_MUTED;
}
