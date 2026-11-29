# PvPLing

**PvPLing** (`pvpling`) is a lightweight, zero-bloat Android PvP & QoL client utility mod built natively in Rust for **[Starling](https://github.com/starling-client/starling)** (`0.9.0-preview.819c05ad2e`, Sunrise native engine for **Minecraft: Java Edition 26.3**, `sunrise-mod-api` `0.2`).

Designed from the ground up for **Android touchscreen gameplay** as well as keyboard/mouse and controller setups, PvPLing delivers crisp combat HUD telemetry and safe in-game account management without Mixins, bytecode hacks, frame-time spikes, or visual clutter.

---

## Features

### 1. Armor HUD (`src/armor/`)
- Renders all four equipped armor slots (`Helmet`, `Chestplate`, `Leggings`, `Boots`) using real game item icons (`DrawContext::item_stack` / `item`) with clean custom durability bars (suppressing vanilla's mini slot bar so bars never double-render).
- Exact durability remaining (`528`), percentage (`100%`), or combined (`528 (100%)`) modes, plus `∞` handling for `minecraft:unbreakable` and non-damageable headgear.
- Configurable low-durability pulse alert (default `<= 15%`), `Vertical` or `Horizontal` orientation, icon size, spacing, opacity, and automatic empty-slot collapsing.

### 2. Hunger Saturation Highlighter (`src/saturation/`)
- AppleSkin-style golden saturation rims rendered directly over vanilla's 10 Survival hunger shanks (`Above("minecraft:food_level")`), supporting full (`2.0`) and fractional/odd saturation points.
- Subtle `0.0 .. 4.0` exhaustion progress underlay behind the hunger bar.
- Pulsing held-food restoration preview reading exact Minecraft 26.3 `minecraft:food` item components (`nutrition`, IEEE-754 `saturation`, `can_always_eat`) from main-hand/off-hand items and active eating (`local_item_use`), obeying vanilla `FoodData::eat` caps (`saturation <= predicted_food`).
- Optional numeric saturation readout and food nutrition/saturation item tooltips (`ItemTooltipEvent`). Automatically hides in Creative, Spectator, or when mounted.

### 3. Effects HUD (`src/effects/`)
- Clean PvP status effects display using real `mob_effect/<id>` GUI sprites (`GuiCanvas::blit_sprite`), localized effect names (`host.translate`), Roman numeral amplifiers (`II`, `III`, `IV`...), and exact tick-derived timers (`mm:ss`, `h:mm:ss`, `∞`).
- Color-coded polarity accents (`Beneficial`, `Harmful`, `Neutral`), observed-peak progress bars, configurable expiration warning pulse (default `<= 10s`), `Compact` icon+timer mode, 5 sort modes, and automatic suppression of vanilla's overlapping top-right effect icons (`GuiLayerPreEvent` on `minecraft:effects`).

### 4. In-Game Account Switcher (`src/accounts/`)
- Touchscreen-friendly account manager displaying the active player's 3D live entity preview (`DrawContext::entity`), username, UUID (with streamer redaction toggle), auth type badge, and current server/singleplayer session state.
- **Zero-Token Security Architecture**: PvPLing never stores tokens, passwords, or refresh secrets in mod files or logs. Transient password/TOTP buffers use `ZeroizingSecret` (`write_volatile` scrub on drop/close + redacted `Debug`), and text inputs use `TextEdit` / `TextFieldView` so Android's soft keyboard (IME) opens natively.
- Bridges cleanly to Starling's built-in Android Keystore account manager (`crates/starling-account` + `sunrise_client::accounts`) via `patches/starling-account-bridge.patch` for Microsoft OAuth 2.0 Device Code sign-in, Ely.by + 2FA sign-in, Offline profile management (`OfflinePlayer:<name>` MD5 v3 UUID parity), and safe server disconnect/reconnect. On unpatched stock Starling `0.9.0-preview.819c05ad2e`, PvPLing detects the absent host bridge and degrades honestly to read-only session inspection.

### 5. Touchscreen HUD Editor & Unified Settings (`src/hud/`, `src/settings/`)
- **Multi-Resolution 9-Anchor Layout Engine**: Positions adapt across 16:9 phones, 20:9 ultra-wide Android screens, split-screen, and 4:3 tablets while clamping to notch/cutout safe margins and `host.screen_exclusion()` touch controls.
- **Interactive Drag-and-Drop HUD Editor**: Touch-drag widgets with live center/edge snap guides, automatic inter-widget overlap prevention, preview placeholders when unequipped, and 1-tap reset.
- **Touchscreen Access Without Keyboard**: Accessible via the **PvPLing** corner button on both the **Pause Screen** and **Title Screen**, Starling's **Options -> Mods -> PvPLing -> Configure** (`ConfigScreenFactory`), an optional floating **HUD Touch Pill**, or keybinds (`Right Shift`, `H`, `O`).
- **Atomic JSON Persistence**: Saved under `<config_dir>/pvpling/config.json` via atomic write-and-rename with schema versioning and `NaN`/bounds sanitization.

---

## Installing on Android (`Starling 0.9.0-preview.819c05ad2e`)

1. Download **`pvpling.smod`** (or **`pvpling.hnmod`**).
2. Import into Starling's **`sunrise-native-mods/`** folder using **either** method:
   - **Android "Open with Starling"**: Tap `pvpling.smod` in your Android Files / Downloads app and choose **Starling** — Starling automatically verifies the native bundle and places it into `sunrise-native-mods/pvpling.hnmod` (`Native mod "pvpling" added: compile it in Options > Mods`).
   - **Starling Launcher File Manager**: In Starling's launcher tab, open **`Installed` -> `File Manager` -> `sunrise-native-mods` -> `Import Here`** and select `pvpling.smod` (or `pvpling.hnmod`). *(Note: Do not use `Installed > Library > + Import`, which imports content-only mods into `sunrise-mods/` instead of `sunrise-native-mods/`.)*
3. Tap **Play**, open **Options -> Mods**, verify **PvPLing** is toggled **On**, and tap **Compile** at the top of the Mods screen. Once the Compile v2 build downloads, restart Starling to play with PvPLing enabled.

---

## Repository Layout

```text
PvpLing/
├── sunrise-mod.toml                 # Sunrise/Starling native client manifest (api = "0.2", MC 26.3)
├── Cargo.toml                       # Edition 2024 cdylib+rlib manifest for Starling Compile v2
├── pvpling.smod                     # Ready-to-install Sunrise native mod package (819c05ad2e)
├── pvpling.hnmod                    # Identical .hnmod sibling archive for sunrise-native-mods/
├── icon.png                         # 128x128 RGBA mod icon
├── assets/pvpling/lang/en_us.json   # English localization strings
├── src/
│   ├── lib.rs                       # #[mod_api::sunrise_mod] lifecycle, GUI layers & input routing
│   ├── theme.rs                     # Dark translucent PvP palette & crisp UI primitives
│   ├── hud/mod.rs                   # 9-anchor positioning, safe-area clamping & touch HUD Editor
│   ├── armor/mod.rs                 # Module 1: Equipped Armor & Durability HUD
│   ├── saturation/mod.rs            # Module 2: Hunger Saturation, Exhaustion & Food Preview
│   ├── effects/mod.rs               # Module 3: Active Status Effects HUD
│   ├── accounts/mod.rs              # Module 4: In-Game Account Switcher & ZeroizingSecret
│   └── settings/mod.rs              # Persistent config, SettingSpec sync & 6-tab touchscreen UI
├── patches/
│   └── starling-account-bridge.patch # Optional upstream Starling host bridge for live switching
├── scripts/
│   └── package_mod.py               # Deterministic whitelist-validated .smod/.hnmod packager
├── tests/
│   └── integration_suite.rs         # Unit, FakeHost & RecordingDrawContext integration suite
└── docs/
    ├── COMPATIBILITY_REPORT.md      # Starling 0.9.0-preview.819c05ad2e codebase audit
    ├── UPSTREAM_INTEGRATION.md      # Host account bridge design & security invariants
    ├── BUILD_AND_INSTALL.md         # Build, .smod packaging & Android installation guide
    └── TESTING.md                   # Automated & on-device testing guide
```

---

## Quick Start

### Package `pvpling.smod` (and `pvpling.hnmod`)

```bash
python3 scripts/package_mod.py --also-hnmod
```

### Run Lints & Tests

See [`docs/BUILD_AND_INSTALL.md`](docs/BUILD_AND_INSTALL.md) and [`docs/TESTING.md`](docs/TESTING.md) for SDK linking and test execution:

```bash
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## Documentation

- [Compatibility & Starling Architecture Report](docs/COMPATIBILITY_REPORT.md)
- [Build, Packaging & Android Installation Guide](docs/BUILD_AND_INSTALL.md)
- [Upstream Starling Account Bridge Guide](docs/UPSTREAM_INTEGRATION.md)
- [Testing & On-Device Verification Guide](docs/TESTING.md)

## License

Released under the [MIT License](LICENSE).
