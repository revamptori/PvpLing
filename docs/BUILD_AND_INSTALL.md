# Building, Packaging, and Installing PvPLing

## Target Compatibility

| Component | Target Version / Pin |
|---|---|
| **Client** | [Starling](https://github.com/starling-client/starling) `v0.9.0` (Android & Desktop) |
| **Minecraft Version** | Java Edition `26.3` |
| **Mod API** | `horizon-mod-api` `0.2` (`api = "0.2"`, `side = "client"`) |
| **Pinned `horizon` Commit** | `97dd36553a67cbd7af3038603464f7725b9efaa0` |
| **Pinned `mixins` Commit** | `e59da9094f0c2fdda6c627fe9eff22dec6a906f0` |
| **Sunrise Migration Ready** | Auto-adoptable by `starling-client/mod-builds` (`sunrise-mod.toml` / `.sunrise/sdk`) |

---

## 1. Packaging `pvpling.hmod` (Starling Compile v2 Source Package)

Starling `v0.9.0` and `starling-client/mod-builds` distribute native mods as `.hmod` ZIP archives containing validated Rust source, manifest, localization assets, and icon, which Starling's Compile v2 toolchain compiles into signed per-ABI native libraries (`aarch64-linux-android`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`).

Build and validate `pvpling.hmod` deterministically from the repository root:

```bash
python3 scripts/package_hmod.py
```

`scripts/package_hmod.py` enforces all `horizon-mod-package` whitelist rules:
- Verifies `horizon-mod.toml` (`id = "pvpling"`, `api = "0.2"`, `game = "26.3"`, 40-char commit SHAs) and `Cargo.toml` (no `build.rs`, `[features]`, `[build-dependencies]`, or git dependencies).
- Verifies `icon.png` (`128x128` 8-bit RGBA PNG, `<= 256 KiB`).
- Packages only `horizon-mod.toml`, `Cargo.toml`, `icon.png`, `LICENSE`, `README.md`, `src/**`, and `assets/pvpling/**`.

---

## 2. Local Development & Compilation Against the Starling SDK

1. Clone Starling at the pinned commit and populate `.horizon/sdk/api/crates`:

```bash
git clone https://github.com/starling-client/starling.git ../starling
git -C ../starling checkout 97dd36553a67cbd7af3038603464f7725b9efaa0

mkdir -p .horizon/sdk/api
ln -sfn "$(realpath ../starling/crates)" .horizon/sdk/api/crates
```

2. Check, lint, and test:

```bash
cargo clippy --all-targets -- -D warnings
cargo test
```

3. Cross-compiling the `cdylib` for Android ARM64 (`aarch64-linux-android`) with Starling's NDK toolchain (when building outside Starling's automatic `.hmod` compiler):

```bash
rustup target add aarch64-linux-android
# With Android NDK r27+ clang configured in CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER:
cargo build --release --target aarch64-linux-android
```

---

## 3. Installing on Android (Starling Client)

1. Build or download `pvpling.hmod` (or import via Starling's in-app **Mods** browser / file importer).
2. On Android, copy `pvpling.hmod` into your Starling instance `mods/` directory:
   - Shared Starling folder (if enabled): `/storage/emulated/0/Starling/mods/pvpling.hmod`
   - Or use **Title Screen -> Mods -> Import `.hmod`** directly inside Starling, which invokes Android's Storage Access Framework picker (`imports.rs`) and compiles/loads the mod automatically.
3. Launch a world or server:
   - **Touchscreen Access**: Tap the **PvPLing** button in the top-left corner of the **Pause Menu** or **Title Screen** (or enable the optional **HUD Touch Pill** under **PvPLing -> General** for 1-tap access without pausing).
   - **Keyboard / Controller Keybinds** (*Options -> Controls -> PvPLing*):
     - `Right Shift` — Open PvPLing Settings & Account Switcher
     - `H` — Open Drag-and-Drop HUD Layout Editor
     - `O` — Open In-Game Account Switcher directly
4. *(Optional)* For full live account switching (Microsoft Device Code, Ely.by, Offline profiles, and 1-tap server reconnect), build Starling with `patches/starling-account-bridge.patch` as documented in [`docs/UPSTREAM_INTEGRATION.md`](UPSTREAM_INTEGRATION.md).
