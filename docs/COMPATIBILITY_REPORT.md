# Starling Compatibility & API Verification Report — PvPLing (`pvpling`)

## 1. Executive Summary

This report documents the empirical inspection of the official **Starling** repository (`https://github.com/starling-client/starling`) at exact preview release **`Starling 0.9.0-preview.819c05ad2e`** (`preview-2026.11.28.2`, commit `819c05ad2e1cce11b2aadedd7e29c3d68b178b86`) and companion native mod build service (`https://github.com/starling-client/mod-builds`, live Compile v2 base `mods-819c05ad2e1cce11b2aadedd7e29c3d68b178b86`).

Starling `0.9.0-preview.819c05ad2e` runs on **Sunrise** — a native Rust implementation of **Minecraft: Java Edition 26.3** — using `wgpu`/Vulkan rendering, Android touch/IME integration, and an in-game Android Keystore-backed account system (`crates/starling-account`).

| Property | Verified Upstream Value |
|---|---|
| Upstream Repository | `https://github.com/starling-client/starling` |
| Target Release & Commit | `preview-2026.11.28.2` @ `819c05ad2e1cce11b2aadedd7e29c3d68b178b86` (`Starling 0.9.0-preview.819c05ad2e`) |
| Live Compile v2 Base | `starling-client/mod-builds` tag `mods-819c05ad2e1cce11b2aadedd7e29c3d68b178b86` |
| Target Minecraft Version | `26.3` (`[native] game = "26.3"`) |
| Mod Package Format | `.smod` / `.hnmod` ZIP archive (`DEFLATE`, max 64 MiB unpacked) |
| Manifest File & API Line | `sunrise-mod.toml`, `api = "0.2"`, `side = "client"`, `capabilities = ["registries"]` |
| Rust Edition & SDK Crate | Rust `edition = "2024"`, package `sunrise-mod-api` (`[lib] name = "mod_api"`, `#[mod_api::sunrise_mod]`) |
| Android Compile Pipeline | Starling Compile v2 (`crates/sunrise-client/src/game/starling/native_builds.rs` + `tools/android_native_sdk.py` + `mod-builds/scripts/mod_lib.py`) |

---

## 2. Manifest, Packaging & Compile v2 Constraints (`819c05ad2e`)

Inspection of `crates/sunrise-mod-package/src/{manifest.rs,index/native.rs}`, `tools/android_native_sdk.py`, and `mod-builds/scripts/mod_lib.py` established strict schema and packaging rules:

1. **`sunrise-mod.toml` (`#[serde(deny_unknown_fields)]`)**:
   - Top-level fields: `id = "pvpling"`, `name = "PvPLing"`, `version = "0.1.0"`, `api = "0.2"`, `side = "client"`, `capabilities = ["registries"]` (Sunrise `0.2` `Capability` enum only accepts `"registries"`), plus `description`, `authors`, `license`, `homepage`, `issues`.
   - Native code table (`game` belongs inside `[native]`, never at top-level):
     ```toml
     [native]
     game = "26.3"
     sunrise = "819c05ad2e1cce11b2aadedd7e29c3d68b178b86"
     ```
   - Pure API native mods (no `[native.mixin]`, `[native.module]`, `[native.bridge]`) compile on Starling Compile v2's fast path (`android_native_sdk.py::stage_package`) into a standalone `libpvpling.so` shared library (`-C prefer-dynamic`) without needing a whole-game rebuild.
2. **`.smod` / `.hnmod` Archive Rules (`Bundle::read` & `Icon::parse`)**:
   - `sunrise-mod.toml` at archive root, square `icon.png` (`<= 512x512`, `<= 256 KiB`), `assets/pvpling/**`, `Cargo.toml`, and Rust source files (`src/**/*.rs`).
   - Android import (`crates/sunrise-client/src/import.rs`) inspects `.smod` archives with `sunrise_mod_package::index::native::holds(path)` and automatically installs native `.smod` packages into `sunrise-native-mods/pvpling.hnmod` for `Options > Mods > Compile`.
3. **`Cargo.toml` Compile v2 Rules (`mod_lib.py::refusal`)**:
   - Forbidden: `build.rs` / `package.build`, `[build-dependencies]`, `[features]`, git dependencies, and external path dependencies.
   - Allowed: `sunrise-mod-api = { path = ".sunrise/sdk/api/crates/sunrise-mod-api" }` plus crates already in Starling's `Cargo.lock` (`serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`, `log = "0.4"`).

---

## 3. Verified `sunrise-mod-api` (`819c05ad2e`) Capabilities

### 3.1 `Hooks` Trait (`&self` Receiver + Host-First Signatures)
- `Hooks` takes `&self` (backed by `Arc<Mutex<RuntimeState>>`) with `(host/context, &mut Event)` parameter ordering:
  - `fn register(&self, registrar: &mut dyn Registrar)` — registers 24 `SettingSpec`s (`Result<SettingKey, SettingError>`), `PvpLingConfigScreenFactory` (`register_config_screen`), and 3 `KeyRegistration`s (`Right Shift`, `H`, `O`).
  - `fn register_gui_layers(&self, host: &dyn ClientHost, event: &mut RegisterGuiLayersEvent<'_>)` — registers closure-backed `GuiLayerDraw` layers (`pvpling:saturation` `Above("minecraft:food_level")`, `pvpling:armor`, `pvpling:effects`), honoring `host.on("pvpling")` and `host.hud_mode() == HudMode::AllVisible` (`F1`).
  - `fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>)` — sets `event.cancelled = true` when `event.layer == "minecraft:effects"` and `hide_vanilla_indicator` is enabled.
  - `fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>)` — renders the optional HUD Touch Pill and active `Screen::Mod` overlay.
  - `fn screen_render_post`, `screen_mouse_button_pressed_pre`, `screen_mouse_dragged_pre`, `screen_mouse_button_released_pre`, `screen_mouse_scrolled_pre`, `screen_key_pressed_pre`, `screen_char_typed_pre` — powers both `ConfigScreenFactory`, `Screen::Mod`, and the Pause/Title `PvPLing` modal.

### 3.2 `DrawContext` & `GuiCanvas` Primitives
- `draw.draw_gui(&mut |canvas: &mut dyn GuiCanvas| { canvas.blit_sprite(sprite, dst, None, color, Blend::Textured) })` renders `mob_effect/*`, `container/slot/*`, and `hud/food_*` sprites from the GUI atlas.
- `draw.item_stack(&stack, at, size)` / `draw.item(item, at, size)` renders scaled 3D/2D item models.
- `draw.entity(&GuiEntity::Existing(entity), view)` renders the live 3D local player model.
- `draw.widget_text_field(&TextFieldView)` integrates with Starling's Android touch controller so tapping a text input raises the Android soft keyboard (`TextEdit` in `ScreenCharTypedPreEvent.field`).

### 3.3 Persistence, Keybinds & Gameplay Reads
- `host.config_dir()` (`<game_dir>/config/`) provides atomic JSON persistence under `config/pvpling/config.json`.
- `host.mod_key_mapping("pvpling", id)` -> `ModKeyMappingRef::consume_click(host)` polls keybind presses cleanly each tick.
- `ItemStackView::project() -> Option<ItemStack>` (with Rust 2024 `&dyn ClientHost` -> `&dyn Host` trait upcasting), `PlayerRef::food(host)`, `LivingRef::equipment(host, slot)`, `LivingRef::effects(host)`, and `ItemResource::of(&stack).value(host, "minecraft:food")` supply exact gameplay telemetry.

---

## 4. Android Account System & Optional Host Bridge

- Starling seals Microsoft and Ely.by refresh/access tokens in the **Android Keystore** (`crates/starling-account` + `crates/sunrise-client/src/accounts.rs`).
- Stock `sunrise-mod-api` `0.2` intentionally exposes read-only `GameProfile` identity (`player.profile(host)`) and does not expose `sunrise_client::accounts` mutations across the mod boundary.
- `patches/starling-account-bridge.patch` adds `crates/sunrise-client/src/game/starling/account_bridge.rs` cleanly on top of `819c05ad2e`, synchronizing token-free profile metadata via `<config_dir>/pvpling/.starling-account-status.json` and consuming + zeroizing one-shot actions from `.starling-account-action.json`. On unpatched stock Starling `0.9.0-preview.819c05ad2e`, PvPLing automatically detects the absent status file and operates in honest read-only inspection mode.
