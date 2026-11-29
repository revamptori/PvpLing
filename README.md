# PvPLing

**PvPLing** (`pvpling`) is a lightweight, zero-bloat Android PvP & QoL client utility mod built natively in Rust for **[Starling](https://github.com/starling-client/starling)** (`v0.9.0`, Horizon native engine for **Minecraft: Java Edition 26.3**, `horizon-mod-api` `0.2`).

Designed from the ground up for **Android touchscreen gameplay** as well as keyboard/mouse and controller setups, PvPLing delivers crisp combat HUD telemetry and safe in-game account management without Mixins, bytecode hacks, frame-time spikes, or visual clutter.

---

## Features

### 1. Armor HUD (`src/armor/`)
- Renders all four equipped armor slots (`Helmet`, `Chestplate`, `Leggings`, `Boots`) using real game item icons (`DrawContext::item_stack` / `item`) with clean custom durability bars (suppressing vanilla's mini slot bar so bars never double-render).
- Exact durability remaining (`528`), percentage (`100%`), or combined (`528 (100%)`) modes, plus `∞` handling for `minecraft:unbreakable` and non-damageable headgear.
- Configurable low-durability pulse alert (default `<= 15%`), `Vertical` or `Horizontal` orientation, icon size, spacing, opacity, and automatic empty-slot collapsing.

### 2. Hunger Saturation Highlighter (`src/saturation/`)
- AppleSkin-style golden saturation rims rendered directly over vanilla's 10 Survival hunger shanks (`Above("minecraft:player_health")`), supporting full (`2.0`) and fractional/odd saturation points.
- Subtle `0.0 .. 4.0` exhaustion progress underlay behind the hunger bar.
- Pulsing held-food restoration preview reading exact Minecraft 26.3 `minecraft:food` item components (`nutrition`, IEEE-754 `saturation`, `can_always_eat`) from main-hand/off-hand items and active eating (`player.using_item`), obeying vanilla `FoodData::eat` caps (`saturation <= predicted_food`).
- Optional numeric saturation readout and food nutrition/saturation item tooltips (`ItemTooltipEvent`). Automatically hides in Creative, Spectator, or when mounted.

### 3. Effects HUD (`src/effects/`)
- Clean PvP status effects display using real `mob_effect/<id>` GUI sprites, localized effect names (`host.translate`), Roman numeral amplifiers (`II`, `III`, `IV`...), and exact tick-derived timers (`mm:ss`, `h:mm:ss`, `∞`).
- Color-coded polarity accents (`Beneficial`, `Harmful`, `Neutral`), observed-peak progress bars, configurable expiration warning pulse (default `<= 10s`), `Compact` icon+timer mode, 5 sort modes, and automatic suppression of vanilla's overlapping top-right effect icons (`GuiLayerPreEvent` on `minecraft:effects`).

### 4. In-Game Account Switcher (`src/accounts/`)
- Touchscreen-friendly account manager displaying the active player's 3D live entity preview (`DrawContext::entity`), username, UUID (with streamer redaction toggle), auth type badge, and current server/singleplayer session state.
- **Zero-Token Security Architecture**: PvPLing never stores tokens, passwords, or refresh secrets in mod files or logs. Transient password/TOTP buffers use `ZeroizingSecret` (`write_volatile` scrub on drop/close + redacted `Debug`), and text inputs use `mod_api::client::widgets::TextField` so Android's soft keyboard (IME) opens natively.
- Bridges cleanly to Starling's built-in Android Keystore account manager (`crates/starling-account` + `horizon_client::accounts`) via `patches/starling-account-bridge.patch` for Microsoft OAuth 2.0 Device Code sign-in, Ely.by + 2FA sign-in, Offline profile management (`OfflinePlayer:<name>` MD5 v3 UUID parity), and safe server disconnect/reconnect. On unpatched stock Starling `v0.9.0`, PvPLing detects the absent host bridge and degrades honestly to read-only session inspection.

### 5. Touchscreen HUD Editor & Unified Settings (`src/hud/`, `src/settings/`)
- **Multi-Resolution 9-Anchor Layout Engine**: Positions adapt across 16:9 phones, 20:9 ultra-wide Android screens, split-screen, and 4:3 tablets while clamping to notch/cutout safe margins and `host.screen_exclusion()` touch controls.
- **Interactive Drag-and-Drop HUD Editor**: Touch-drag widgets with live center/edge snap guides, automatic inter-widget overlap prevention, preview placeholders when unequipped, and 1-tap reset.
- **Touchscreen Access Without Keyboard**:Accessible via the **PvPLing** corner button on both the **Pause Screen** and **Title Screen**, an optional floating **HUD Touch Pill**, Starling's nativeMod Settings (`SettingSpec`), or keybinds (`Right Shift`, `H`, `O`).
- **Atomic JSON Persistence**: Saved under `config/pvpling/config.json` via `ConfigFiles` with schema versioning and `NaN`/bounds sanitization.

---

## Repository Layout

```text
PvpLing/
├── horizon-mod.toml                 # Starling/Horizon native client manifest (api = "0.2", MC 26.3)
├── Cargo.toml                       # Edition 2024 cdylib+rlib manifest for Starling Compile v2
├── icon.png                         # 128x128 RGBA mod icon
├── assets/pvpling/lang/en_us.json   # English localization strings
├── src/
│   ├── lib.rs                       # #[mod_api::horizon_mod] lifecycle, GUI layers & input routing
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
│   └── package_hmod.py              # Deterministic whitelist-validated .hmod packager
├── tests/
│   └── integration_suite.rs         # Unit, FakeHost & RecordingDrawContext integration suite
└── docs/
    ├── COMPATIBILITY_REPORT.md      # Starling v0.9.0 / Horizon MC 26.3 codebase audit
    ├── UPSTREAM_INTEGRATION.md      # Host account bridge design & security invariants
    ├── BUILD_AND_INSTALL.md         # Build, .hmod packaging & Android installation guide
    └── TESTING.md                   # Automated & on-device testing guide
```

---

## Quick Start

### Package `pvpling.hmod`

```bash
python3 scripts/package_hmod.py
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
