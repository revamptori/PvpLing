//! Comprehensive unit & integration test suite for **PvPLing** (`pvpling`).
//!
//! Validates:
//! 1. Armor HUD durability math, NBT component parsing, layout measurement & rendering.
//! 2. Hunger Saturation Highlighter IEEE-754 `Tag::Float` decoding, vanilla `FoodData::eat`
//!    clamping, shank coverage & right-to-left HUD coordinates.
//! 3. Effects HUD tick duration formatting, Roman numerals, sprite resolution & sorting.
//! 4. Account Switcher offline name rules, Java `OfflinePlayer:<name>` MD5 UUID v3 parity,
//!    `ZeroizingSecret` scrubbing, `Debug` redaction & host bridge JSON wire schema.
//! 5. Multi-resolution 9-anchor HUD positioning, safe-area clamping, snapping & overlap avoidance.
//! 6. `SettingSpec::check()` validation, `en_us.json` localization completeness, config JSON
//!    round-trips/sanitization, and `mod_api::testing` `FakeHost` + `with_mods` lifecycle.

use mod_api::client::hud_layout::{Blend, PoseOp};
use mod_api::prelude::ItemsHost;
use mod_api::testing::{FakeHost, with_mods};
use mod_api::{
    Compound, DrawContext, EffectCategory, GuiBlitRegion, GuiCanvas, GuiDrawError, GuiEntity,
    GuiEntityError, GuiEntityView, GuiSpriteRegion, GuiVertex, Identifier, ItemKey, ItemStack,
    ModEntry, SettingValue, Tag, Text, TextLayoutSize, TextLayoutSpec,
};
use pvpling::accounts::{
    AccountProvider, BridgeActionRequest, BridgeFlowStatus, BridgeStatusPayload, SavedProfile,
    SessionTransitionPolicy, ZeroizingSecret, format_uuid_hyphenated, md5_digest, offline_uuid,
    valid_offline_name,
};
use pvpling::armor::{
    ArmorConfig, ArmorLayout, ArmorSlotKind, ArmorSlotView, PieceDurability, SlotIcon,
    build_editor_preview_armor, measure_armor_hud, render_armor_hud, tag_u32,
};
use pvpling::effects::{
    EffectEntryView, EffectPolarity, EffectSortMode, EffectsConfig, EffectsLayout,
    build_editor_preview_effects, effect_sprite_path, format_amplifier_roman,
    format_effect_duration, humanize_identifier, measure_effects_hud, render_effects_hud,
    sort_effects,
};
use pvpling::hud::{
    HudAnchor, HudEditorState, HudElementId, HudPosition, SnapGuides, clamp_to_safe_area,
    prevent_overlap, rects_overlap, snap_rect,
};
use pvpling::saturation::{
    FoodPrediction, FoodProperties, ShankSaturation, compute_shank_saturation, hunger_shank_origin,
    parse_food_tag,
};
use pvpling::settings::{MenuSection, PvpLingConfig, PvpLingMenuUi, build_setting_specs};
use pvpling::{LAYER_ARMOR, LAYER_EFFECTS, LAYER_SATURATION, MOD_ID, PvpLingMod};
use std::collections::{BTreeMap, HashSet};

// =============================================================================
// Recording DrawContext Test Double
// =============================================================================

type RecordedSprite = (String, [f32; 4], [f32; 4], Option<u32>);

#[derive(Default)]
struct RecordingDrawContext {
    screen: [f32; 2],
    fills: Vec<([f32; 4], u32)>,
    sprites: Vec<RecordedSprite>,
    items: Vec<(ItemKey, [f32; 2], f32)>,
    texts: Vec<(String, [f32; 2], u32, bool)>,
    gui_ops: usize,
}

impl RecordingDrawContext {
    fn new(width: f32, height: f32) -> Self {
        Self {
            screen: [width, height],
            ..Self::default()
        }
    }
}

impl DrawContext for RecordingDrawContext {
    fn size(&self) -> [f32; 2] {
        self.screen
    }

    fn fill(&mut self, rect: [f32; 4], argb: u32) {
        self.fills.push((rect, argb));
    }

    fn sprite(&mut self, name: &str, src: [f32; 4], dst: [f32; 4], tint: Option<u32>) -> bool {
        self.sprites.push((name.to_owned(), src, dst, tint));
        true
    }

    fn item(&mut self, item: ItemKey, at: [f32; 2], size: f32) -> bool {
        self.items.push((item, at, size));
        true
    }

    fn text(&mut self, text: &str, at: [f32; 2], argb: u32, shadow: bool) {
        self.texts.push((text.to_owned(), at, argb, shadow));
    }

    fn text_width(&self, text: &str) -> f32 {
        (text.chars().count() as f32) * 6.0
    }

    fn draw_gui(
        &mut self,
        draw: &mut dyn FnMut(&mut dyn GuiCanvas) -> Result<(), GuiDrawError>,
    ) -> Result<(), GuiDrawError> {
        draw(self)
    }

    fn entity(&mut self, _entity: &GuiEntity, _view: GuiEntityView) -> Result<(), GuiEntityError> {
        Ok(())
    }
}

impl GuiCanvas for RecordingDrawContext {
    fn size(&self) -> [f32; 2] {
        self.screen
    }

    fn scope(
        &mut self,
        _ops: &[PoseOp],
        _scissor: Option<[f32; 4]>,
        draw: &mut dyn FnMut(&mut dyn GuiCanvas) -> Result<(), GuiDrawError>,
    ) -> Result<(), GuiDrawError> {
        draw(self)
    }

    fn fill(&mut self, rect: [f32; 4], argb: u32) -> Result<(), GuiDrawError> {
        self.fills.push((rect, argb));
        Ok(())
    }

    fn fill_gradient(
        &mut self,
        rect: [f32; 4],
        top: u32,
        _bottom: u32,
    ) -> Result<(), GuiDrawError> {
        self.fills.push((rect, top));
        Ok(())
    }

    fn triangles(&mut self, _triangles: &[[GuiVertex; 3]]) -> Result<(), GuiDrawError> {
        Ok(())
    }

    fn text(
        &mut self,
        text: &Text,
        at: [f32; 2],
        argb: u32,
        shadow: bool,
    ) -> Result<(), GuiDrawError> {
        self.texts.push((format!("{text:?}"), at, argb, shadow));
        Ok(())
    }

    fn text_with_word_wrap(
        &mut self,
        _text: &Text,
        _at: [f32; 2],
        _spec: TextLayoutSpec,
        _argb: u32,
        _shadow: bool,
    ) -> Result<TextLayoutSize, GuiDrawError> {
        Err(GuiDrawError::Unavailable)
    }

    fn item(&mut self, stack: &ItemStack, at: [f32; 2], _seed: i32) -> Result<(), GuiDrawError> {
        self.items.push((stack.item(), at, 16.0));
        Ok(())
    }

    fn item_tinted(
        &mut self,
        stack: &ItemStack,
        at: [f32; 2],
        _seed: i32,
        _argb: u32,
    ) -> Result<(), GuiDrawError> {
        self.items.push((stack.item(), at, 16.0));
        Ok(())
    }

    fn item_decorations(
        &mut self,
        _stack: &ItemStack,
        _at: [f32; 2],
        _count: Option<&str>,
    ) -> Result<(), GuiDrawError> {
        Ok(())
    }

    fn blit_sprite(
        &mut self,
        name: &str,
        dst: [f32; 4],
        _region: Option<GuiSpriteRegion>,
        argb: u32,
        _blend: Blend,
    ) -> Result<(), GuiDrawError> {
        self.sprites
            .push((name.to_owned(), [0.0, 0.0, dst[2], dst[3]], dst, Some(argb)));
        self.gui_ops += 1;
        Ok(())
    }

    fn atlas_sprite(&mut self, name: &str, dst: [f32; 4], argb: u32) -> Result<(), GuiDrawError> {
        self.sprites
            .push((name.to_owned(), [0.0, 0.0, dst[2], dst[3]], dst, Some(argb)));
        Ok(())
    }

    fn blit(
        &mut self,
        texture: &str,
        dst: [f32; 4],
        _region: GuiBlitRegion,
        argb: u32,
        _blend: Blend,
    ) -> Result<(), GuiDrawError> {
        self.sprites.push((
            texture.to_owned(),
            [0.0, 0.0, dst[2], dst[3]],
            dst,
            Some(argb),
        ));
        Ok(())
    }

    fn texture(
        &mut self,
        id: &Identifier,
        dst: [f32; 4],
        _region: GuiBlitRegion,
        argb: u32,
    ) -> Result<(), GuiDrawError> {
        self.sprites.push((
            id.as_str().to_owned(),
            [0.0, 0.0, dst[2], dst[3]],
            dst,
            Some(argb),
        ));
        Ok(())
    }

    fn player_face(
        &mut self,
        _uuid: u128,
        _at: [f32; 2],
        _size: f32,
        _hat: bool,
        _flip: bool,
        _argb: u32,
    ) -> Result<(), GuiDrawError> {
        Ok(())
    }
}

// =============================================================================
// 1. Armor HUD Tests
// =============================================================================

#[test]
fn armor_durability_exact_calculations_and_edge_cases() {
    // Full Netherite Chestplate (0 / 592 damage -> 592 remaining, 100%)
    let full = PieceDurability::from_exact(0, Some(592), true);
    assert_eq!(
        full,
        PieceDurability::Damageable {
            damage: 0,
            max: 592,
            remaining: 592,
            percent: 100.0,
            ratio: 1.0,
        }
    );
    assert!(!full.is_low(15.0));
    assert_eq!(full.format_label(true, false).as_deref(), Some("592"));
    assert_eq!(full.format_label(false, true).as_deref(), Some("100%"));
    assert_eq!(
        full.format_label(true, true).as_deref(),
        Some("592 (100%)")
    );
    assert_eq!(full.format_label(false, false), None);

    // 50% damaged (296 / 592)
    let half = PieceDurability::from_exact(296, Some(592), true);
    assert!(!half.is_low(15.0));
    assert_eq!(half.format_label(true, true).as_deref(), Some("296 (50%)"));

    // Low durability: 520 / 592 damaged -> 72 remaining (~12.16% <= 15%)
    let low = PieceDurability::from_exact(520, Some(592), true);
    assert!(low.is_low(15.0));
    assert!(!low.is_low(10.0));
    assert_eq!(low.format_label(true, true).as_deref(), Some("72 (12%)"));

    // Critical 1 durability remaining & over-damaged clamp
    let crit = PieceDurability::from_exact(591, Some(592), true);
    assert!(crit.is_low(15.0));
    assert_eq!(crit.format_label(true, false).as_deref(), Some("1"));

    let over = PieceDurability::from_exact(9999, Some(592), true);
    assert_eq!(
        over,
        PieceDurability::Damageable {
            damage: 9999,
            max: 592,
            remaining: 0,
            percent: 0.0,
            ratio: 0.0,
        }
    );
    assert!(over.is_low(1.0));

    // Non-damageable / Unbreakable / Carved Pumpkin / max_damage = Some(0)
    let unbreakable = PieceDurability::from_exact(0, Some(432), false);
    assert_eq!(unbreakable, PieceDurability::NonDamageable);
    assert!(!unbreakable.is_low(50.0));
    assert_eq!(unbreakable.format_label(true, true).as_deref(), Some("∞"));

    assert_eq!(
        PieceDurability::from_exact(0, Some(0), true),
        PieceDurability::NonDamageable
    );
    assert_eq!(
        PieceDurability::from_exact(0, None, true),
        PieceDurability::NonDamageable
    );
}

#[test]
fn armor_tag_u32_handles_all_nbt_integer_variants() {
    assert_eq!(tag_u32(&Tag::Byte(12)), Some(12));
    assert_eq!(tag_u32(&Tag::Byte(-1)), None);
    assert_eq!(tag_u32(&Tag::Byte(0)), None);
    assert_eq!(tag_u32(&Tag::Short(432)), Some(432));
    assert_eq!(tag_u32(&Tag::Int(2031)), Some(2031));
    assert_eq!(tag_u32(&Tag::Long(592)), Some(592));
    assert_eq!(tag_u32(&Tag::Long(i64::MAX)), None);
    assert_eq!(tag_u32(&Tag::String("592".into())), None);
}

#[test]
fn armor_hud_measure_and_render_with_fake_host() {
    with_mods(vec![].into(), || {
        let mut host = FakeHost::new();
        let item_ids = [
            Identifier::parse("minecraft:diamond_helmet").unwrap(),
            Identifier::parse("minecraft:diamond_chestplate").unwrap(),
            Identifier::parse("minecraft:diamond_leggings").unwrap(),
            Identifier::parse("minecraft:diamond_boots").unwrap(),
        ];
        host.registries.resolve_items(item_ids.clone()).unwrap();

        let helm_key = host.item_key(&item_ids[0]).unwrap();
        let helm_stack = ItemStack::new(helm_key, 1).unwrap();
        assert_eq!(helm_stack.count(), 1);
        assert_eq!(helm_stack.damage(), 0);

        let preview = build_editor_preview_armor(&host);
        assert_eq!(preview.len(), 4);
        assert!(!preview[0].is_empty());
        assert!(matches!(preview[0].icon, SlotIcon::PreviewItem(Some(_))));
        assert!(preview[2].durability.unwrap().is_low(15.0));

        let mut draw = RecordingDrawContext::new(854.0, 480.0);
        let mut cfg = ArmorConfig::default();

        // Empty armor with hide_empty_slots = true measures to None
        let empty_slots = ArmorSlotKind::ALL.map(|slot| ArmorSlotView {
            slot,
            icon: SlotIcon::Empty,
            durability: None,
        });
        assert!(measure_armor_hud(&draw, &empty_slots, &cfg).is_none());

        // Showing empty slots produces non-zero box
        cfg.hide_empty_slots = false;
        let shown_empty_size = measure_armor_hud(&draw, &empty_slots, &cfg).unwrap();
        assert!(shown_empty_size[0] > 20.0 && shown_empty_size[1] > 60.0);

        // Render vertical & horizontal preview armor
        let vert_size = measure_armor_hud(&draw, &preview, &cfg).unwrap();
        render_armor_hud(
            &mut draw,
            &preview,
            &cfg,
            [16.0, 120.0, vert_size[0], vert_size[1]],
            1_250,
            true,
        );
        assert_eq!(draw.items.len(), 4);
        assert!(!draw.texts.is_empty());

        cfg.layout = ArmorLayout::Horizontal;
        cfg.show_percent = true;
        let horiz_size = measure_armor_hud(&draw, &preview, &cfg).unwrap();
        assert!(horiz_size[0] > vert_size[0]);
        assert!(horiz_size[1] < vert_size[1]);
    });
}

// =============================================================================
// 2. Hunger Saturation Highlighter Tests
// =============================================================================

#[test]
fn saturation_nbt_food_component_decodes_ieee754_float_bits() {
    let mut map = Compound::new();
    map.insert("nutrition".into(), Tag::Int(6));
    // Golden carrot: 14.4 saturation stored as IEEE-754 u32 bits in Tag::Float!
    map.insert("saturation".into(), Tag::Float(14.4_f32.to_bits()));
    map.insert("can_always_eat".into(), Tag::Byte(0));

    let parsed = parse_food_tag(&Tag::Compound(map)).expect("valid minecraft:food tag");
    assert_eq!(parsed.nutrition, 6);
    assert!((parsed.saturation - 14.4).abs() < 1e-5);
    assert!(!parsed.can_always_eat);

    // Golden apple with Tag::Double and can_always_eat = 1
    let mut gapple = Compound::new();
    gapple.insert("nutrition".into(), Tag::Short(4));
    gapple.insert("saturation".into(), Tag::Double(9.6_f64.to_bits()));
    gapple.insert("can_always_eat".into(), Tag::Byte(1));
    let parsed_gapple = parse_food_tag(&Tag::Compound(gapple)).expect("valid gapple food tag");
    assert_eq!(parsed_gapple.nutrition, 4);
    assert!((parsed_gapple.saturation - 9.6).abs() < 1e-5);
    assert!(parsed_gapple.can_always_eat);

    // Negative nutrition or NaN float rejected safely
    let mut bad = Compound::new();
    bad.insert("nutrition".into(), Tag::Int(-2));
    bad.insert("saturation".into(), Tag::Float(1.0_f32.to_bits()));
    assert!(parse_food_tag(&Tag::Compound(bad)).is_none());

    let mut nan_map = Compound::new();
    nan_map.insert("nutrition".into(), Tag::Int(4));
    nan_map.insert("saturation".into(), Tag::Float(f32::NAN.to_bits()));
    assert!(parse_food_tag(&Tag::Compound(nan_map)).is_none());
}

#[test]
fn saturation_food_prediction_matches_vanilla_food_data_eat() {
    let golden_carrot = FoodProperties {
        nutrition: 6,
        saturation: 14.4,
        can_always_eat: false,
    };
    // At 14 hunger & 2.0 saturation: new food = 20, new sat = min(20.0, 16.4) = 16.4
    let pred = FoodPrediction::compute_from_values(14, 2.0, golden_carrot).unwrap();
    assert_eq!(pred.predicted_food, 20);
    assert!((pred.predicted_saturation - 16.4).abs() < 1e-4);
    assert_eq!(pred.gained_food, 6);
    assert!((pred.gained_saturation - 14.4).abs() < 1e-4);

    // Vanilla cap invariant: saturation CANNOT exceed new food level!
    // At 4 hunger & 0.0 saturation + Golden Carrot (6, 14.4) -> food = 10, sat = min(10.0, 14.4) = 10.0!
    let capped = FoodPrediction::compute_from_values(4, 0.0, golden_carrot).unwrap();
    assert_eq!(capped.predicted_food, 10);
    assert!((capped.predicted_saturation - 10.0).abs() < 1e-4);
    assert!((capped.gained_saturation - 10.0).abs() < 1e-4);

    // Full hunger (20) blocks ordinary food, allows Golden Apple (can_always_eat = true)
    assert!(FoodPrediction::compute_from_values(20, 5.0, golden_carrot).is_none());

    let golden_apple = FoodProperties {
        nutrition: 4,
        saturation: 9.6,
        can_always_eat: true,
    };
    let gapple_pred = FoodPrediction::compute_from_values(20, 5.0, golden_apple).unwrap();
    assert_eq!(gapple_pred.predicted_food, 20);
    assert_eq!(gapple_pred.gained_food, 0);
    assert!((gapple_pred.predicted_saturation - 14.6).abs() < 1e-4);
    assert!((gapple_pred.gained_saturation - 9.6).abs() < 1e-4);
}

#[test]
fn saturation_shank_coverage_and_coordinates() {
    let zero = compute_shank_saturation(0.0);
    assert!(zero.iter().all(|s| *s == ShankSaturation::Empty));

    let five_half = compute_shank_saturation(5.5);
    assert_eq!(five_half[0], ShankSaturation::Full);
    assert_eq!(five_half[1], ShankSaturation::Full);
    assert_eq!(five_half[2], ShankSaturation::Partial(0.75));
    for shank in &five_half[3..] {
        assert_eq!(*shank, ShankSaturation::Empty);
    }

    let full = compute_shank_saturation(20.0);
    assert!(full.iter().all(|s| *s == ShankSaturation::Full));

    // Rightmost 9x9px shank (index 0) on 854x480: x = floor(427) + 91 - 9 = 509, y = 480 - 39 = 441
    assert_eq!(hunger_shank_origin(854.0, 480.0, 0), [509.0, 441.0]);
    assert_eq!(hunger_shank_origin(854.0, 480.0, 9), [437.0, 441.0]);
}

// =============================================================================
// 3. Effects HUD Tests
// =============================================================================

#[test]
fn effects_duration_roman_sprites_and_sorting() {
    assert_eq!(format_effect_duration(-1), "∞");
    assert_eq!(format_effect_duration(0), "0:00");
    assert_eq!(format_effect_duration(1), "0:01");
    assert_eq!(format_effect_duration(20), "0:01");
    assert_eq!(format_effect_duration(1800), "1:30");
    assert_eq!(format_effect_duration(72_100), "1:00:05");

    assert_eq!(format_amplifier_roman(0, false), None);
    assert_eq!(format_amplifier_roman(0, true).as_deref(), Some("I"));
    assert_eq!(format_amplifier_roman(1, false).as_deref(), Some("II"));
    assert_eq!(format_amplifier_roman(3, false).as_deref(), Some("IV"));
    assert_eq!(format_amplifier_roman(4, false).as_deref(), Some("V"));
    assert_eq!(format_amplifier_roman(9, false).as_deref(), Some("X"));
    assert_eq!(format_amplifier_roman(19, false).as_deref(), Some("XX"));
    assert_eq!(format_amplifier_roman(20, false).as_deref(), Some("XXI"));
    assert_eq!(format_amplifier_roman(254, false).as_deref(), Some("CCLV"));
    assert_eq!(format_amplifier_roman(400, false).as_deref(), Some("401"));

    assert_eq!(effect_sprite_path("minecraft:speed"), "mob_effect/speed");
    assert_eq!(effect_sprite_path("speed"), "mob_effect/speed");
    assert_eq!(
        effect_sprite_path("pvpling:adrenaline"),
        "pvpling:mob_effect/adrenaline"
    );
    assert_eq!(humanize_identifier("fire_resistance"), "Fire Resistance");
    assert_eq!(
        EffectPolarity::from_api(Some(EffectCategory::Beneficial)),
        EffectPolarity::Beneficial
    );
    assert_eq!(
        EffectPolarity::from_api(Some(EffectCategory::Harmful)),
        EffectPolarity::Harmful
    );

    let cfg = EffectsConfig::default();
    let mut entries = build_editor_preview_effects(&cfg);
    // Add an infinite effect to verify DurationAsc/DurationDesc infinite placement
    entries.push(EffectEntryView {
        vanilla_index: 99,
        sprite: "mob_effect/night_vision".into(),
        name: "Night Vision".into(),
        roman: None,
        timer: "∞".into(),
        duration_ticks: -1,
        progress_ratio: 1.0,
        polarity: EffectPolarity::Beneficial,
        ambient: false,
        expiring: false,
    });

    sort_effects(&mut entries, EffectSortMode::DurationAsc);
    assert_eq!(entries.last().unwrap().name, "Night Vision");
    assert!(entries[0].duration_ticks <= entries[1].duration_ticks);

    sort_effects(&mut entries, EffectSortMode::DurationDesc);
    assert_eq!(entries[0].name, "Night Vision");

    sort_effects(&mut entries, EffectSortMode::Alphabetical);
    assert_eq!(entries[0].name, "Fire Resistance");

    sort_effects(&mut entries, EffectSortMode::Category);
    assert_eq!(entries[0].polarity, EffectPolarity::Beneficial);

    // Measure & render both full and compact modes
    let mut draw = RecordingDrawContext::new(854.0, 480.0);
    let full_size = measure_effects_hud(&draw, &entries, &cfg).unwrap();
    render_effects_hud(
        &mut draw,
        &entries,
        &cfg,
        [700.0, 12.0, full_size[0], full_size[1]],
        900,
        true,
    );
    assert!(!draw.sprites.is_empty());

    let mut compact_cfg = cfg.clone();
    compact_cfg.compact = true;
    compact_cfg.layout = EffectsLayout::Horizontal;
    let compact_size = measure_effects_hud(&draw, &entries, &compact_cfg).unwrap();
    assert!(compact_size[1] < full_size[1]);
}

// =============================================================================
// 4. Account Switcher & Security Tests
// =============================================================================

#[test]
fn accounts_offline_name_and_md5_uuid_v3_exact_java_parity() {
    assert!(valid_offline_name("Steve"));
    assert!(valid_offline_name("PvPLing_1"));
    assert!(valid_offline_name("a"));
    assert!(valid_offline_name("SixteenCharsName"));

    assert!(!valid_offline_name(""));
    assert!(!valid_offline_name(" Steve"));
    assert!(!valid_offline_name("Steve "));
    assert!(!valid_offline_name("SeventeenCharName"));
    assert!(!valid_offline_name("bad-dash"));
    assert!(!valid_offline_name("bad.dot"));
    assert!(!valid_offline_name("emoji🔥"));

    assert_eq!(
        md5_digest(b"abc"),
        [
            0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x4f, 0xb0, 0xd6, 0x96, 0x3f, 0x7d, 0x28, 0xe1,
            0x7f, 0x72
        ]
    );

    // Exact Java `UUID.nameUUIDFromBytes("OfflinePlayer:<name>")` & `horizon_protocol::crypto::offline_uuid` parity
    let cases = [
        (
            "Steve",
            "5627dd98-e6be-3c21-b8a8-e92344183641",
            0x5627dd98e6be3c21b8a8e92344183641_u128,
        ),
        (
            "Alex",
            "36532b5e-c442-3dbb-a24c-c7e55d0f979a",
            0x36532b5ec4423dbba24cc7e55d0f979a_u128,
        ),
        (
            "Notch",
            "b50ad385-829d-3141-a216-7e7d7539ba7f",
            0xb50ad385829d3141a2167e7d7539ba7f_u128,
        ),
        (
            "PvPLing_1",
            "c92ce5c3-da2a-3aec-9da2-b5ed8b3fdb34",
            0xc92ce5c3da2a3aec9da2b5ed8b3fdb34_u128,
        ),
        (
            "a",
            "52428a0e-1e30-3cb1-976c-e728b2614047",
            0x52428a0e1e303cb1976ce728b2614047_u128,
        ),
        (
            "SixteenCharsName",
            "5408ae92-2376-352b-b3a4-01987a8ded67",
            0x5408ae922376352bb3a401987a8ded67_u128,
        ),
    ];

    for (name, expected_str, expected_u128) in cases {
        let uuid = offline_uuid(name);
        assert_eq!(uuid, expected_u128, "u128 mismatch for {name}");
        assert_eq!(
            format_uuid_hyphenated(uuid),
            expected_str,
            "hyphenated UUID mismatch for {name}"
        );
        let bytes = uuid.to_be_bytes();
        assert_eq!(bytes[6] >> 4, 3, "UUID version must be 3 (MD5)");
        assert_eq!(bytes[8] >> 6, 0b10, "UUID variant must be RFC 4122 IETF");
    }
}

#[test]
fn accounts_zeroizing_secret_and_debug_redaction_never_leak() {
    let mut secret = ZeroizingSecret::new();
    assert!(secret.is_empty());
    secret.set_str("TopSecretPass!42");
    assert_eq!(secret.as_str(), "TopSecretPass!42");
    assert_eq!(secret.char_count(), 16);
    assert_eq!(secret.masked_display(), "•".repeat(16));

    let dbg_str = format!("{secret:?}");
    assert_eq!(dbg_str, "ZeroizingSecret(<redacted>)");
    assert!(!dbg_str.contains("TopSecret"));

    secret.zeroize();
    assert!(secret.is_empty());
    assert_eq!(secret.as_str(), "");

    // BridgeActionRequest::StartEly Debug MUST redact password and TOTP value
    let req = BridgeActionRequest::StartEly {
        username: "player@example.com".into(),
        password: "MyPlaintextPassword99!".into(),
        totp: Some("482910".into()),
    };
    let req_dbg = format!("{req:?}");
    assert!(req_dbg.contains("player@example.com"));
    assert!(req_dbg.contains("<redacted>"));
    assert!(!req_dbg.contains("MyPlaintextPassword99!"));
    assert!(!req_dbg.contains("482910"));
}

#[test]
fn accounts_bridge_wire_schema_roundtrips_cleanly() {
    let status = BridgeStatusPayload {
        protocol: 1,
        profiles: vec![
            SavedProfile {
                key: "069a79f444e94726a5befca90e38aaf5".into(),
                name: "Notch".into(),
                uuid: "069a79f4-44e9-4726-a5be-fca90e38aaf5".into(),
                provider: AccountProvider::Microsoft,
                active: true,
            },
            SavedProfile {
                key: "ely36532b5ec4423dbba24cc7e55d0f979a".into(),
                name: "AlexEly".into(),
                uuid: "36532b5e-c442-3dbb-a24c-c7e55d0f979a".into(),
                provider: AccountProvider::ElyBy,
                active: false,
            },
            SavedProfile {
                key: "offline:PvPLing_1".into(),
                name: "PvPLing_1".into(),
                uuid: "c92ce5c3-da2a-3aec-9da2-b5ed8b3fdb34".into(),
                provider: AccountProvider::Offline,
                active: false,
            },
        ],
        active_key: Some("069a79f444e94726a5befca90e38aaf5".into()),
        flow: BridgeFlowStatus::Prompt {
            user_code: "ABCD-EFGH".into(),
            verification_uri: "https://www.microsoft.com/link".into(),
        },
    };

    let json = serde_json::to_string(&status).unwrap();
    assert!(json.contains("\"provider\":\"ely_by\""));
    assert!(json.contains("\"kind\":\"prompt\""));
    assert!(!json.contains("access_token"));
    assert!(!json.contains("refresh_token"));

    let decoded: BridgeStatusPayload = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, status);

    let select_json = serde_json::to_string(&BridgeActionRequest::Select {
        key: "offline:PvPLing_1".into(),
        session_policy: SessionTransitionPolicy::ReconnectIfRemote,
    })
    .unwrap();
    assert!(select_json.contains("\"op\":\"select\""));
    assert!(select_json.contains("\"session_policy\":\"reconnect_if_remote\""));
}

// =============================================================================
// 5. Multi-Resolution HUD Layout, Safe-Area, Snapping & Overlap Prevention
// =============================================================================

#[test]
fn hud_nine_anchor_roundtrip_across_mobile_and_tablet_resolutions() {
    let screens = [
        [854.0, 480.0],  // Standard phone 16:9 GUI scaled
        [960.0, 432.0],  // Modern 20:9 Android phone landscape
        [1024.0, 768.0], // 4:3 Android tablet
        [432.0, 960.0],  // Portrait split-screen / phone
    ];
    let elem_size = [72.0, 84.0];
    let safe_margin = 12.0;

    for screen in screens {
        for (idx, anchor) in [
            HudAnchor::TopLeft,
            HudAnchor::TopCenter,
            HudAnchor::TopRight,
            HudAnchor::CenterLeft,
            HudAnchor::CenterRight,
            HudAnchor::BottomLeft,
            HudAnchor::BottomCenter,
            HudAnchor::BottomRight,
        ]
        .into_iter()
        .enumerate()
        {
            let pos = HudPosition::new(anchor, (idx as f32) * 3.0 - 6.0, 4.0);
            let resolved = pos.resolve(elem_size, screen, safe_margin, &[]);
            assert!(
                resolved[0] >= safe_margin - 0.01
                    && resolved[0] + resolved[2] <= screen[0] - safe_margin + 0.01,
                "x out of safe bounds for {anchor:?} on {screen:?}: {resolved:?}"
            );
            assert!(
                resolved[1] >= safe_margin - 0.01
                    && resolved[1] + resolved[3] <= screen[1] - safe_margin + 0.01,
                "y out of safe bounds for {anchor:?} on {screen:?}: {resolved:?}"
            );

            // Converting screen rect back to nearest anchor preserves exact screen coordinates!
            let inferred = HudPosition::from_screen_rect(resolved, screen, safe_margin);
            let reresolved = inferred.resolve(elem_size, screen, safe_margin, &[]);
            assert!((reresolved[0] - resolved[0]).abs() < 0.5);
            assert!((reresolved[1] - resolved[1]).abs() < 0.5);
        }
    }
}

#[test]
fn hud_exclusion_clamping_snapping_and_overlap_prevention() {
    let screen = [854.0, 480.0];
    let hotbar_exclusion = [331.0, 436.0, 192.0, 44.0];

    // Placing Armor HUD directly on top of vanilla hotbar pushes it safely above the hotbar
    let colliding = [380.0, 420.0, 64.0, 52.0];
    let clamped = clamp_to_safe_area(colliding, screen, 6.0, &[hotbar_exclusion]);
    assert!(!rects_overlap(clamped, hotbar_exclusion, 0.0));
    assert!(clamped[1] + clamped[3] <= hotbar_exclusion[1] + 0.01);

    // Snapping near horizontal & vertical center locks onto exact center and sets SnapGuides
    let near_center = [427.0 - 30.0 + 3.0, 240.0 - 20.0 - 4.0, 60.0, 40.0];
    let (snapped, guides): ([f32; 4], SnapGuides) = snap_rect(near_center, screen, 6.0, true);
    assert_eq!(guides.vertical_x, Some(427.0));
    assert_eq!(guides.horizontal_y, Some(240.0));
    assert!((snapped[0] - (427.0 - 30.0)).abs() < 0.01);
    assert!((snapped[1] - (240.0 - 20.0)).abs() < 0.01);

    // Overlap prevention separates colliding movable HUD elements cleanly
    let fixed_armor = [24.0, 100.0, 70.0, 88.0];
    let overlapping_effects = [40.0, 120.0, 110.0, 64.0];
    let separated = prevent_overlap(overlapping_effects, fixed_armor, screen, 6.0);
    assert!(!rects_overlap(separated, fixed_armor, 1.5));

    // HUD Editor overlay & toolbar render cleanly
    let editor = HudEditorState::default();
    let mut draw = RecordingDrawContext::new(854.0, 480.0);
    editor.draw_overlay(
        &mut draw,
        screen,
        [200.0, 200.0],
        6.0,
        &[hotbar_exclusion],
        &[
            (HudElementId::Armor, fixed_armor, true),
            (HudElementId::Effects, separated, true),
        ],
        true,
        true,
    );
    assert!(!draw.texts.is_empty());
}

// =============================================================================
// 6. Settings Specs, Localization, Config Persistence & `with_mods` Lifecycle
// =============================================================================

#[test]
fn settings_specs_all_pass_sdk_check_and_match_en_us_lang() {
    let specs = build_setting_specs();
    assert!(specs.len() >= 18);

    let lang_raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pvpling/lang/en_us.json"),
    )
    .expect("assets/pvpling/lang/en_us.json must exist");
    let lang_map: BTreeMap<String, String> =
        serde_json::from_str(&lang_raw).expect("valid en_us.json");

    let mut seen_keys = HashSet::new();
    for spec in &specs {
        spec.check()
            .unwrap_or_else(|err| panic!("SettingSpec '{}' failed check(): {err:?}", spec.key));
        assert!(
            seen_keys.insert(spec.key.clone()),
            "duplicate SettingSpec key: {}",
            spec.key
        );
        assert!(
            lang_map.contains_key(&spec.label),
            "missing en_us.json translation for label '{}'",
            spec.label
        );
        if let Some(tip) = &spec.tooltip {
            assert!(
                lang_map.contains_key(tip),
                "missing en_us.json translation for tooltip '{tip}'"
            );
        }
    }

    for key_tr in [
        "key.categories.pvpling",
        "key.pvpling.open_menu",
        "key.pvpling.hud_editor",
        "key.pvpling.accounts",
    ] {
        assert!(
            lang_map.contains_key(key_tr),
            "missing keybind translation '{key_tr}'"
        );
    }
}

#[test]
fn config_json_roundtrip_sanitization_and_zero_credential_persistence() {
    let mut cfg = PvpLingConfig::default();
    cfg.armor.layout = ArmorLayout::Horizontal;
    cfg.armor.low_threshold_pct = 22.0;
    cfg.effects.sort_mode = EffectSortMode::DurationAsc;
    cfg.accounts.redact_uuids = true;

    let bytes = cfg.to_json_pretty().expect("serialize PvpLingConfig");
    let json_str = std::str::from_utf8(&bytes).unwrap();
    // Security invariant: config file NEVER contains tokens, passwords, or secrets
    assert!(!json_str.contains("password"));
    assert!(!json_str.contains("token"));
    assert!(!json_str.contains("totp"));

    let loaded = PvpLingConfig::from_json_lossy(&bytes);
    assert_eq!(loaded.armor.layout, ArmorLayout::Horizontal);
    assert_eq!(loaded.armor.low_threshold_pct, 22.0);
    assert_eq!(loaded.effects.sort_mode, EffectSortMode::DurationAsc);
    assert!(loaded.accounts.redact_uuids);

    // Corrupt JSON gracefully falls back to sanitized defaults without panicking
    let recovered = PvpLingConfig::from_json_lossy(b"{corrupt json!!!");
    assert!(recovered.enabled);
    assert_eq!(recovered.armor.icon_size, 16.0);

    // Extreme / NaN values are sanitized safely
    let mut extreme = PvpLingConfig::default();
    extreme.armor.icon_size = f32::NAN;
    extreme.armor.background_opacity = 99.0;
    extreme.armor.low_threshold_pct = -100.0;
    extreme.effects.scale = f32::INFINITY;
    extreme.saturation.highlight_rgb = 0xFF_112233;
    extreme.general.safe_margin_px = 9999.0;
    extreme.sanitize();
    assert_eq!(extreme.armor.icon_size, 16.0);
    assert_eq!(extreme.armor.background_opacity, 1.0);
    assert_eq!(extreme.armor.low_threshold_pct, 1.0);
    assert_eq!(extreme.effects.scale, 1.0);
    assert_eq!(extreme.saturation.highlight_rgb, 0x0011_2233);
    assert!(extreme.general.safe_margin_px <= 32.0);
}

#[test]
fn mod_registration_and_layout_helpers_smoke_test() {
    let mods: mod_api::Mods = vec![ModEntry::new(MOD_ID, Box::new(PvpLingMod::default()))].into();
    with_mods(mods, || {
        let mut cfg = PvpLingConfig::default();
        assert!(cfg.apply_setting_value("armor_layout", SettingValue::Choice(1)));
        assert_eq!(cfg.armor.layout, ArmorLayout::Horizontal);
        assert!(cfg.apply_setting_value("saturation_color", SettingValue::Color(0x38BDF8)));
        assert_eq!(cfg.saturation.highlight_rgb, 0x38BDF8);

        for section in MenuSection::SIDEBAR {
            assert!(!section.label().is_empty());
        }
        let modal = PvpLingMenuUi::modal_rect([854.0, 480.0], 6.0);
        assert!(modal[2] > 300.0 && modal[3] > 200.0);
        let shortcut = PvpLingMenuUi::shortcut_button_rect([854.0, 480.0], 6.0);
        assert_eq!([shortcut[2], shortcut[3]], [66.0, 22.0]);
        let pill = PvpLingMenuUi::hud_touch_pill_rect([854.0, 480.0], 6.0);
        assert_eq!([pill[2], pill[3]], [48.0, 16.0]);

        assert!(LAYER_SATURATION.starts_with("pvpling:"));
        assert!(LAYER_ARMOR.starts_with("pvpling:"));
        assert!(LAYER_EFFECTS.starts_with("pvpling:"));
    });
}
