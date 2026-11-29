# Testing & Verification Guide

## 1. Automated Unit, Integration & SDK Validation Suite

PvPLing includes an offline-capable Rust integration test suite (`tests/integration_suite.rs`) backed by `sunrise-mod-api`'s `testing` harness (`FakeHost` + `with_mods`) and a `RecordingDrawContext` (`DrawContext` + `GuiCanvas`) renderer double.

### Running Tests & Lints

When `.sunrise/sdk/api/crates` points to Starling `819c05ad2e`'s SDK crates:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

### What the Automated Suite Verifies (15/15 Passing)

1. **Armor HUD (`armor_*`)**
   - Exact durability math (`remaining = max - damage`, percentages, ratios) across undamaged, half-damaged, low-durability (`<= 15%`), `1` remaining use, `0` remaining / over-damaged clamping, `NonDamageable` (`minecraft:unbreakable`, carved pumpkins, `max_damage = 0`).
   - All NBT integer variants (`Byte`, `Short`, `Int`, `Long`) and negative/overflow rejection in `tag_u32`.
   - `FakeHost` item registration (`minecraft:diamond_helmet`..`boots`), empty-slot auto-collapse (`hide_empty_slots = true` -> `None`), empty silhouette sprite fallback via `GuiCanvas::blit_sprite`, and Vertical vs Horizontal `RecordingDrawContext` draw calls.

2. **Hunger Saturation Highlighter (`saturation_*`)**
   - IEEE-754 raw bit decoding for `Tag::Float(u32)` (`f32::from_bits`) and `Tag::Double(u64)` (`f64::from_bits`) on `Compound` `minecraft:food` components (`nutrition`, `saturation`, `can_always_eat`), plus rejection of negative nutrition and `NaN` floats.
   - Exact vanilla Minecraft 26.3 `FoodData::eat` clamping (`predicted_food <= 20`, `predicted_saturation <= predicted_food as f32`), blocking ordinary food at `20` hunger while permitting `can_always_eat = true` items (Golden Apples, Enchanted Golden Apples, Chorus Fruit).
   - Per-shank `ShankSaturation` (`Full`, `Partial(0.75)`, `Empty`) and right-to-left vanilla HUD coordinates (`center_x + 91 - i * 8 - 9`, `screen_h - 39`).

3. **Effects HUD (`effects_*`)**
   - Tick-to-clock formatting (`-1` -> `∞`, `0` -> `0:00`, sub-second ceiling `1..=20` -> `0:01`, `1800` -> `1:30`, `72100` -> `1:00:05`).
   - Roman numeral formatting (`I`..`CCLV` up to `399`, `show_level_one` suppression, Arabic fallback above `399`).
   - Vanilla & custom namespaced sprite resolution (`mob_effect/<path>` vs `<ns>:mob_effect/<path>`), identifier humanization, and all sort modes (`DurationAsc`, `DurationDesc`, `Category`, `Alphabetical`, `VanillaOrder`).

4. **Account Switcher & Security (`accounts_*`)**
   - Exact `valid_offline_name` parity with `starling_account::valid_offline_name` (`1..=16` ASCII `[A-Za-z0-9_]`).
   - Byte-for-byte parity between `pvpling::accounts::offline_uuid` and Java's `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)` / `sunrise_protocol::crypto::offline_uuid` across 6 reference vectors (`Steve`, `Alex`, `Notch`, `PvPLing_1`, `a`, `SixteenCharsName`), plus RFC 4122 v3 & IETF variant nibble checks.
   - `ZeroizingSecret` masking, volatile zeroization, and `Debug` redaction (`ZeroizingSecret(<redacted>)`), plus `BridgeActionRequest::StartEly` `Debug` redaction ensuring passwords and TOTP codes never appear in formatted logs.
   - Full JSON wire round-trips for `BridgeStatusPayload` and `BridgeActionRequest`.

5. **Multi-Resolution HUD Positioning & Touchscreen Editor (`hud_*`)**
   - Round-trip anchor resolution (`resolve` <-> `from_screen_rect`) across all `HudAnchor`s on 16:9 (`854x480`), 20:9 (`960x432`), 4:3 tablet (`1024x768`), and portrait (`432x960`) viewports.
   - Safe-area margin clamping, vanilla hotbar exclusion-zone avoidance, center/edge axis snapping (`SnapGuides`), inter-widget overlap prevention, and `HudEditorState::draw_overlay`.

6. **Settings Validation, Localization & Package Integrity (`settings_*`, `mod_registration_*`)**
   - Every `SettingSpec` passes `SettingSpec::check()` with unique lowercase keys and 24-bit `0xRRGGBB` color values, and `PvpLingConfig::apply_setting_value` synchronizes host `SettingChangedEvent` updates cleanly.
   - Every setting label, tooltip, and keybind translation key is verified to exist in `assets/pvpling/lang/en_us.json`.
   - `PvpLingConfig` JSON round-trips, corrupt-JSON recovery, `NaN`/`Infinity` sanitization, and verification that serialized config never contains credential fields.

---

## 2. Package, Compile v2 & Upstream Patch Verification Commands

```bash
# 1. Build deterministic pvpling.smod & pvpling.hnmod and validate Sunrise 0.2 schema
python3 scripts/package_mod.py --also-hnmod

# 2. Verify clean patch application against Starling 0.9.0-preview.819c05ad2e
git -C /path/to/starling apply --check patches/starling-account-bridge.patch
```

---

## 3. On-Device Android PvP Verification Checklist (`Starling 0.9.0-preview.819c05ad2e`)

- [ ] **Install & Compile**: Import `pvpling.smod` via Android **Open with Starling** (or `Installed -> File Manager -> sunrise-native-mods -> Import Here`), open **Options -> Mods**, tap **Compile**, and restart Starling once downloaded.
- [ ] **Touch Access**: Open Pause Menu -> tap top-left **PvPLing** pill (or **Options -> Mods -> PvPLing -> Configure**) -> verify all 6 sidebar sections (`Armor HUD`, `Saturation`, `Effects HUD`, `Accounts`, `General`, `About`) respond smoothly to tap, slider drag, and touch swipe scrolling.
- [ ] **HUD Editor**: Tap **Edit HUD Layout** -> drag Armor HUD and Effects HUD with one finger across landscape & split-screen orientations -> verify center/edge snap guides, hotbar exclusion clamping, and **Reset All** / **Done** persistence across game restarts.
- [ ] **Armor HUD**: Equip damaged diamond/netherite armor, an unbreakable item, and empty slots -> verify real item icons, crisp durability bar, low-durability (`<= 15%`) pulse alert, and zero overlap with touch D-pad/action buttons.
- [ ] **Saturation Highlighter**: Eat Steak / Golden Carrots / Golden Apples in Survival -> verify golden saturation rims track real server saturation above `minecraft:food_level`, exhaustion bar progresses smoothly `0..4` and resets on drop, and holding food previews restored hunger + saturation (capped at predicted food level). Switch to Creative/Spectator or press `F1` -> verify hunger overlay hides automatically.
- [ ] **Effects HUD**: Drink Speed II, Fire Resistance, and Poison potions -> verify real `mob_effect/*` sprites, `II` Roman badge, beneficial/harmful color accents, `< 10s` pulse warning, and vanilla top-right indicator suppression when `Hide Vanilla Indicator` is enabled.
- [ ] **Account Switcher**:
  - On stock Starling `0.9.0-preview.819c05ad2e`: verify active player name, UUID, 3D entity preview, and clear read-only host bridge notice.
  - On patched Starling (`starling-account-bridge.patch`): verify Offline profile creation, Microsoft Device Code copy + browser launch, Ely.by masked password entry (with Android soft keyboard via `TextEdit` / `TextFieldView`), and clean server disconnect/reconnect when switching profiles.
