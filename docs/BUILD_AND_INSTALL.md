# Building, Packaging, and Installing PvPLing

## Target Compatibility

| Component | Target Version / Pin |
|---|---|
| **Client** | [Starling](https://github.com/starling-client/starling) `0.9.0-preview.819c05ad2e` (`preview-2026.11.28.2`, Android & Desktop) |
| **Minecraft Version** | Java Edition `26.3` |
| **Mod API** | `sunrise-mod-api` `0.2` (`api = "0.2"`, `side = "client"`) |
| **Pinned `sunrise` Commit** | `819c05ad2e1cce11b2aadedd7e29c3d68b178b86` |
| **Compile v2 Base** | `starling-client/mod-builds` release `mods-819c05ad2e1cce11b2aadedd7e29c3d68b178b86` |

---

## 1. Packaging `pvpling.smod` / `pvpling.hnmod` (Starling Compile v2 Source Package)

Starling `0.9.0-preview.819c05ad2e` and `starling-client/mod-builds` distribute native mods as `.smod` (and `.hnmod`) ZIP archives containing validated Rust source, `sunrise-mod.toml`, localization assets, and `icon.png`, which Starling's Compile v2 service compiles into per-mod native shared libraries (`libpvpling.so` for `aarch64-linux-android`).

Build and validate `pvpling.smod` (and `pvpling.hnmod`) deterministically from the repository root:

```bash
python3 scripts/package_mod.py --also-hnmod
```

`scripts/package_mod.py` enforces all `sunrise-mod-package` and `mod_lib.py` rules:
- Verifies `sunrise-mod.toml` (`id = "pvpling"`, `api = "0.2"`, `side = "client"`, `capabilities = ["registries"]`, `[native] game = "26.3"`, `sunrise = "819c05ad2e1cce11b2aadedd7e29c3d68b178b86"`, no `[native.*]` mixin tables).
- Verifies `Cargo.toml` (no `build.rs`, `[features]`, `[build-dependencies]`, or git dependencies).
- Verifies `icon.png` (`128x128` square 8-bit RGBA PNG, `<= 256 KiB`) and `assets/pvpling/lang/en_us.json`.

---

## 2. Local Development & Compilation Against the Starling Sunrise SDK

1. Clone Starling at the exact commit and link `.sunrise/sdk/api/crates`:

```bash
git clone https://github.com/starling-client/starling.git ../starling
git -C ../starling checkout 819c05ad2e1cce11b2aadedd7e29c3d68b178b86

mkdir -p .sunrise/sdk/api
ln -sfn "$(realpath ../starling/crates)" .sunrise/sdk/api/crates
```

2. Check, lint, and test:

```bash
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## 3. Installing on Android (`Starling 0.9.0-preview.819c05ad2e`)

1. Copy or download **`pvpling.smod`** (or **`pvpling.hnmod`**) to your Android device.
2. Add the package to Starling's **`sunrise-native-mods/`** folder using **one** of these two methods:
   - **Method A — Android "Open with Starling" (Easiest)**:
     Open `pvpling.smod` from your Android Files / Downloads app and pick **Starling**. Starling's `import.rs` verifies `sunrise-mod.toml` via `Bundle::read`, copies the package into `sunrise-native-mods/pvpling.hnmod`, and shows:
     `Native mod "pvpling" added: compile it in Options > Mods`.
   - **Method B — Starling Launcher File Manager**:
     Open Starling -> **`Installed`** -> **`File Manager`** -> open the **`sunrise-native-mods`** folder -> tap **`Import Here`** -> select **`pvpling.smod`** (or **`pvpling.hnmod`**).
     *(Important: Do **not** use `Installed -> Library -> + Import` on the main library screen — that button writes content-only mods into `sunrise-mods/`, whereas `Options -> Mods -> Compile` reads native mods from `sunrise-native-mods/`.)*
3. Launch the game (**Play**), open **Options -> Mods**, confirm **PvPLing** is toggled **On**, and tap **Compile** at the top of the Mods screen.
4. Once Starling downloads and verifies the compiled native build, **restart Starling**.
5. Accessing PvPLing in-game:
   - **Touchscreen**: Tap the **PvPLing** button in the top-left corner of the **Pause Menu** or **Title Screen**, open **Options -> Mods -> PvPLing -> Configure**, or enable the floating **HUD Touch Pill** under **PvPLing -> General**.
   - **Keyboard / Controller Keybinds** (*Options -> Controls -> PvPLing*):
     - `Right Shift` — Open PvPLing Settings & Account Switcher
     - `H` — Open Drag-and-Drop HUD Layout Editor
     - `O` — Open In-Game Account Switcher directly
6. *(Optional)* For full live account switching (Microsoft Device Code, Ely.by, Offline profiles, and 1-tap server reconnect), build Starling with `patches/starling-account-bridge.patch` as documented in [`docs/UPSTREAM_INTEGRATION.md`](UPSTREAM_INTEGRATION.md).
