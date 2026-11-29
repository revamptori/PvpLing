# Starling Compatibility & API Verification Report — PvPLing (`pvpling`)

## 1. Executive Summary

This report documents the empirical inspection of the official **Starling** repository (`https://github.com/starling-client/starling`) and companion native mod build infrastructure (`https://github.com/starling-client/mod-builds`) prior to implementing **PvPLing** (`id = "pvpling"`).

Starling is an Android port of **Horizon** — a native Rust reimplementation of **Minecraft: Java Edition 26.3** — using `wgpu`/Vulkan rendering, Android touch/IME integration, and an in-game Android Keystore-backed account system (`crates/starling-account`). It is **not** Java, Forge, Fabric, NeoForge, Harpoon, or Minecraft 1.8.9.

| Property | Verified Upstream Value |
|---|---|
| Upstream Repository | `https://github.com/starling-client/starling` |
| Target Branch & Commit | `starling` @ `97dd36553a67cbd7af3038603464f7725b9efaa0` (Starling `v0.9.0`) |
| Preview / Migration Branch | `sync-sunrise-2` (Sunrise rename migration; `mod-builds` `adopted()` auto-adapts `horizon-mod.toml` `.hmod` packages) |
| Target Minecraft Version | `26.3` (`[native] game = "26.3"`) |
| Mod Package Format | `.hmod` ZIP archive (`DEFLATE`/`STORED`, max 64 MiB unpacked) |
| Manifest File & API Line | `horizon-mod.toml`, `api = "0.2"`, `side = "client"` |
| Mixins Tool Pin | `e59da9094f0c2fdda6c627fe9eff22dec6a906f0` (`crates/horizon-mod-package/src/mixins_tool.rs`) |
| Rust Edition & SDK Crate | Rust `edition = "2024"`, crate `horizon-mod-api` imported as `mod_api` (`#[mod_api::horizon_mod]`) |
| Android Compile Pipeline | Starling Compile v2 (`crates/horizon-client/src/game/starling/native_builds.rs` + `starling-client/mod-builds/scripts/mod_lib.py`) |

---

## 2. Manifest, Packaging & Compile v2 Constraints

Inspection of `crates/horizon-mod-package/src/manifest.rs` and `mod-builds/scripts/mod_lib.py` established strict schema and packaging rules:

1. **`horizon-mod.toml` (`#[serde(deny_unknown_fields)]`)**:
   - Required top-level fields: `id` (`[a-z0-9_]`, 1–64 chars), `name`, `version`, `api = "0.2"`, `capabilities = [...]`.
   - Optional metadata fields: `description`, `authors`, `license`, `license_url`, `credits`, `homepage`, `issues`, `side = "client"`.
   - Native code declaration:
     ```toml
     [native]
     game = "26.3"
     horizon = "97dd36553a67cbd7af3038603464f7725b9efaa0"
     mixins = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0"
     ```
   - Pure `mod_api` mods (no `[[native.mixin]]`, `[[native.module]]`, `[[native.bridge]]`, or `[[internals]]`) compile as standalone per-mod `.so` shared libraries on Starling Compile v2 and automatically forward-port onto Sunrise Preview builds via `mod_lib.py::adopted()`.
2. **`.hmod` Archive Path Whitelist (`Package::read` & `source_file`)**:
   - Allowed files inside `pvpling.hmod` are strictly: `horizon-mod.toml`, `Cargo.toml`, `Cargo.lock`, `icon.png` (square PNG `64..=512` px, `<= 256 KiB`), `src/**/*.rs` (excluding `.git`, `target`, `.horizon`), `assets/pvpling/**/*`, `data/pvpling/**/*`, and root `README*` / `LICENSE*` / `NOTICE*`.
   - Auxiliary repository directories (`docs/`, `tests/`, `scripts/`, `patches/`) must remain in the Git repository outside the `.hmod` archive.
3. **`Cargo.toml` Compile v2 Rules (`mod_lib.py::check_cargo_toml`)**:
   - Forbidden in root `Cargo.toml`: `build.rs` / `build` key, `[build-dependencies]`, `[features]`, git dependencies, and custom registry sources.
   - Allowed dependencies: `horizon-mod-api` (`path = ".horizon/sdk/api/crates/horizon-mod-api"`), `GAME_CRATES` (`serde_json`, `sha2`, `log`), and crates present in Starling's `Cargo.lock` (`serde` with `derive`).

---

## 3. Verified HUD, UI & Input Capabilities (`crates/horizon-mod-vocab`)

### 3.1 HUD Layer Lifecycle & Ordering
- `Hooks::register_gui_layers(&self, cx: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>)`:
  - Registers named HUD layers (`<mod_id>:<path>`) relative to vanilla's 15 ordered HUD layers (`crates/horizon-client/src/gui_layers.rs`), including `"minecraft:hotbar"`, `"minecraft:effects"`, `"minecraft:contextual_info_bar"`, and `"minecraft:player_health"`.
  - Layers registered via `register_gui_layers` automatically obey `F1` HUD hiding and pause-screen blur/scrim dimming.
- `Hooks::gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow`:
  - Setting `event.cancelled = true` and returning `Flow::Cancel` when `event.layer == "minecraft:effects"` cleanly suppresses vanilla top-right potion effect icons when PvPLing's Effects HUD replacement option is enabled.
- `Hooks::gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>)`:
  - Draws `pvpling:saturation`, `pvpling:armor`, and `pvpling:effects` using `event.draw: &mut dyn DrawContext`.
- `Hooks::gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>)`:
  - Foreground pass providing `event.gui_hidden` and `event.focused`.

### 3.2 `DrawContext` Rendering Primitives (`crates/horizon-mod-vocab/src/host/draw.rs`)
All rendering uses Starling's built-in `HudBatch` / GUI atlas through `DrawContext` (zero external rendering libraries, 100% compatible with Starling's `wgpu`/Vulkan backend):
- `size(&self) -> [f32; 2]` — current logical GUI dimensions in GUI pixels.
- `fill(&mut self, rect: [f32; 4], argb: u32)` — crisp solid/translucent ARGB rectangles.
- `sprite(&mut self, name: &str, src: [f32; 4], dst: [f32; 4], tint: Option<u32>) -> bool` — atlas sub-rectangle blitting.
- `gui_paint(&mut self, draws: &[GuiDraw])` — batched `GuiGraphicsExtractor` commands:
  - `GuiDraw::Sprite { sprite: "mob_effect/<path>" | "<ns>:mob_effect/<path>", ... }` resolves potion effect icons directly from the `mob_effect` atlas directory with automatic missing-sprite fallback (`crates/horizon-client-render/src/hud_layout.rs:780`).
  - `GuiDraw::Sprite { sprite: "container/slot/helmet" | "chestplate" | "leggings" | "boots", ... }` and `"hud/food_full"` / `"hud/food_half"` / `"hud/food_empty"` resolve vanilla GUI sprites under `"gui/sprites/"`.
- `item(&mut self, item: ItemKey, at: [f32; 2], size: f32) -> bool` and `item_stack(&mut self, stack: &ItemStack, at: [f32; 2], size: f32) -> bool` — renders actual Minecraft item models (including dyed leather tints, armor trims, and enchantment glint) scaled to `size` GUI pixels.
- `entity(&mut self, entity: &GuiEntity, view: GuiEntityView) -> bool` — renders the live 3D skinned local player (`GuiEntity::Existing(entity)`).
- `text(&mut self, text: &str, at: [f32; 2], argb: u32, shadow: bool)` and `text_width(&self, text: &str) -> f32`.
- `widget_button(&mut self, rect: [f32; 4], label: &Text, active: bool, highlighted: bool)` and `widget_text_field(&mut self, field: &TextFieldView) -> TextFieldLayout` — renders vanilla buttons and text boxes, and automatically reports `focused_field` to Starling's Android touch controller (`crates/horizon-client/src/game/starling/touch/mod.rs`) so tapping a focused `TextField` raises the Android soft keyboard (IME).

### 3.3 Custom Screens, Touch Input & Safe Areas
- `ClientHost::mod_screen_open("pvpling") -> bool`, `mod_screen_close("pvpling")`, `mod_screen() -> Option<&str>`:
  - Verified in `crates/horizon-client/src/game/native_hooks/shared.rs:3558`: `mod_screen_open` opens `Screen::Mod` when `self.screen == Screen::Playing`.
  - On non-playing screens (`screen.id == "paused"` on the Pause menu and `screen.id == "title"` on the Title screen), `Hooks::screen_render_post`, `screen_mouse_button_pressed_pre`, `screen_mouse_button_released_pre`, `screen_mouse_dragged_pre`, `screen_mouse_scrolled_pre`, `screen_key_pressed_pre`, and `screen_char_typed_pre` all fire directly (`crates/horizon-mod-vocab/src/client/types.rs:747`).
  - On Android (`crates/horizon-client/src/game/starling/touch/mod.rs`), single-finger taps, drags, and lifts outside `Screen::Playing` translate directly to pointer events (`button = 0`), and Android Back sends `key.keyboard.escape`.
  - Therefore, PvPLing provides **both** `Screen::Mod` (via keybind or optional in-game touch pill) **and** a touch-friendly **"PvPLing"** button on the Pause & Title screens so Android players without a hardware keyboard always have one-tap access.
- `ClientHost::screen_exclusion() -> Vec<[f32; 4]>`, `gui_scale() -> Option<u32>`, `clipboard_text()` / `set_clipboard_text()`, `is_paused()`.

---

## 4. Verified Player, Equipment, Hunger & Effect APIs

All gameplay data required by Modules 1–3 is exposed directly on the client with **zero approximations**:

| Feature Requirement | Verified `mod_api` Method / Type | Notes |
|---|---|---|
| Local player handle | `ClientHost::local_player() -> Option<PlayerRef>` | Returns local player in active client world |
| Camera / living handle | `ClientHost::camera_entity()` + `Host::living(entity) -> Option<LivingRef>` | Resolves `LivingRef` on client (`Side: both`) |
| Equipped armor | `LivingRef::equipment(host, EquipmentSlot::{Head, Chest, Legs, Feet}) -> Option<ItemStack>` | Exact `ItemStack` per armor slot |
| Exact item damage | `ItemStack::damage() -> u32`, `ItemResource::damageable(host) -> bool` | Exact worn damage & unbreakable check |
| Exact max durability | `ItemResource::of(&stack).value(host, "minecraft:max_damage")` + `Host::max_damage(item) -> Option<u32>` | Respects MC 26.3 per-stack `minecraft:max_damage` overrides and base item durability |
| Player food, saturation & exhaustion | `PlayerRef::food(host) -> Option<PlayerFood>` | Exact `level: i32` (`0..=20`), `saturation: f32` (`0.0..=20.0`), `exhaustion: f32` (`0.0..=4.0`) |
| Held food restoration | `LivingRef::hand_item(host, Hand::{Main, Off})` + `ItemResource::value(host, "minecraft:food")` | Reads MC 26.3 `Tag::Compound` fields `nutrition` (`i32`), `saturation` (`f32`), `can_always_eat` (`bool`) |
| Active eating state | `ClientHost::local_item_use() -> Option<ItemUse>` | Identifies active hand & remaining eat ticks |
| Vanilla hunger bar layout | `crates/horizon-client-render/src/hud_layout.rs:616,699` | `x = w/2 + 91 - n*8 - 9`, `y = h - 39` (`9x9` px); hidden in Creative, Spectator, or on living mounts |
| Active status effects | `LivingRef::effects(host) -> Option<Vec<ActiveEffect>>` | Exact `id: EffectKey`, `duration: i32` (`-1` = infinite), `amplifier: i32`, `ambient`, `visible`, `show_icon` |
| Effect ID, name & category | `EffectKey::id(host) -> String`, `EffectKey::category(host) -> Option<EffectCategory>`, `ClientHost::translate(...)` | Distinguishes `Beneficial`, `Harmful`, and `Neutral` natively |
| Persistent configuration | `Host::config_files() -> &'static dyn ConfigFiles` + `Registrar::register_setting(SettingSpec)` | Atomic file writes in `config/pvpling/` + native Options > Mods integration |

---

## 5. Android Account System Inspection & Upstream Gap Analysis

### 5.1 How Starling Manages Accounts on Android
Inspection of `crates/starling-account/src/{lib,profiles,ely,skins}.rs` and `crates/horizon-client/src/{accounts.rs,title/account.rs}` revealed:
- **Storage**: `horizon_client::accounts::dir()` (`private_home()/accounts/`):
  - `accounts.json` stores non-secret profile metadata (`Accounts { accounts: Vec<Account>, selected: Option<String>, offline: Vec<String>, offline_selected: Option<String> }`).
  - `accounts/secrets/<key>.sealed` stores refresh & access tokens encrypted by the **Android Keystore** (`SealedStore` via `platform::seal` / `platform::open`).
- **Providers & Keys**:
  - `Microsoft`: OAuth 2.0 device-code flow (`CLIENT_ID = "f2719b6f-5617-4631-b2d7-a21defa191fc"`) -> Xbox Live -> XSTS -> Minecraft Services -> Ownership check -> Profile; key `<32-hex-uuid>`.
  - `Ely.by`: `authserver.ely.by` username/password + optional 2FA OTP; key `ely:<32-hex-uuid>`.
  - `Offline`: validated by `starling_account::valid_offline_name` (`1..=16` ASCII `[A-Za-z0-9_]`), key `offline:<name>`, UUID derived via `horizon_protocol::crypto::offline_uuid(name)` (`MD5("OfflinePlayer:" + name)` RFC 4122 v3).
- **Session Lifecycle (`horizon_client::auth` & `remote/mod.rs` & `integrated.rs`)**:
  - Switching profiles calls `horizon_client::accounts::select(key)`, which refreshes credentials off the UI thread (leaving the prior profile intact if refresh fails) and updates `horizon_client::auth::current()`.
  - Because Minecraft binds `GameProfile` (UUID + name + session join) during the Login handshake (`Session::connect` / `open_integrated`), an active multiplayer or singleplayer session **must** disconnect (and optionally reconnect) for the new profile, UUID, and auth token to take effect in gameplay. Furthermore, `Options::player_name` (`launch_options.rs:96`) caches startup `session.name` unless cleared when switching to an offline profile.

### 5.2 Exact Missing Capabilities in Stock `mod_api` v0.2
Stock `horizon-mod-vocab` (`api = "0.2"`) exposes **zero** account-management host methods:
- `ClientSession` (`crates/horizon-mod-vocab/src/host/client_session.rs`) is strictly read-only (`client_server`, `client_latency`, `client_frame_stats`, `client_tab_list`), and `PlayerRef::profile(host)` only reads the current world's `GameProfile`.
- `Host::config_files()` and `Host::data_files()` are sandboxed to `config/pvpling` and `horizon-mod-data/pvpling` and cannot access `private_home()/accounts/`.

### 5.3 Minimal Upstream Starling Integration Strategy
To satisfy all security, ABI, and Compile v2 requirements:
1. **Zero-ABI-Breakage Host Bridge (`patches/starling-account-bridge.patch`)**:
   - Adds a small, token-free bridge in `crates/horizon-client/` wired through reserved owner-checked keys (`__starling_account_status` / `__starling_account_action`) delegating directly to `horizon_client::accounts::{in_game, state, profiles, select, add_offline, sign_in, sign_in_ely, remove, cancel}`, `platform::open_link`, and safe session disconnect/reconnect.
   - **Never** exposes access tokens, refresh tokens, or Keystore blobs across the mod boundary.
2. **Honest Runtime Detection in `pvpling.hmod`**:
   - The single `pvpling.hmod` package compiles purely against stock `mod_api` `0.2` (100% Compile v2 compatible).
   - At runtime, PvPLing probes `__starling_account_status`:
     - On **patched Starling**: full in-game account listing, switching (with safe disconnect/reconnect), Offline creation, Microsoft device-code sign-in, Ely.by sign-in, and confirmed removal work end-to-end against `horizon_client::accounts`.
     - On **unmodified stock Starling v0.9.0**: PvPLing displays real read-only active `GameProfile` / server state + live `OfflinePlayer` UUID v3 calculator, explicitly marks mutating operations as unavailable on unpatched hosts, and never fakes an account switch.
