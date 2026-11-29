# Upstream Starling Host Integration (`starling-account-bridge.patch`)

## Why an Optional Host Bridge Exists

Starling's native Rust client (`starling-client/starling` `v0.9.0`, commit `97dd36553a67cbd7af3038603464f7725b9efaa0`) includes a full built-in multi-account subsystem for Android and in-game profiles:

- `crates/starling-account` — Microsoft OAuth 2.0 Device Code flow (`XboxLive.signin offline_access`), Ely.by credential + TOTP sign-in, and offline username profiles (`1..=16` `[A-Za-z0-9_]`).
- `crates/horizon-client/src/accounts.rs` — `SealedStore` backed by Android Keystore (`platform::seal` / `platform::open`), `accounts.json` profile metadata, background token renewal (`RENEW_EVERY = 20m`), and `auth::set_current(...)` session hand-off.

However, the stock `horizon-mod-api` v0.2 guest/host boundary intentionally freezes its wire ABI and exposes only read-only identity on the active `PlayerRef` (`player.game_profile(host)` / `player.name(host)` / `player.uuid(host)`). Stock `mod_api` v0.2 does **not** expose `horizon_client::accounts::{profiles, state, select, add_offline, sign_in, sign_in_ely, remove}` to mods.

To honor both constraints simultaneously:

1. **Zero ABI Breakage**: `patches/starling-account-bridge.patch` keeps the `horizon-mod-api` v0.2 wire protocol completely unchanged so precompiled `.hmod` binaries remain 100% ABI-compatible with Starling Compile v2.
2. **Honest Stock-Host Fallback**: When PvPLing runs on an unpatched stock Starling `v0.9.0` build, `host.setting("pvpling", "__starling_account_status")` returns `None`. PvPLing detects this (`BridgeAvailability::UnavailableOnStockHost`), displays the real active player name, UUID, skin preview, and server status in read-only mode, and disables profile-mutation buttons with a clear explanation rather than faking switches or storing shadow credentials.
3. **Full Live Switching on Patched Starling**: Applying `patches/starling-account-bridge.patch` to Starling activates live profile listing, Microsoft Device Code sign-in, Ely.by sign-in, offline profile creation/removal, and clean world/server disconnect or automatic reconnect.

---

## Patch Architecture & Files Touched

`patches/starling-account-bridge.patch` touches three locations in `starling-client/starling`:

| File | Role |
|---|---|
| `crates/horizon-client/src/game/starling/account_bridge.rs` | New module auto-discovered via `.game-area` (`horizon_game_discovery::declarations`). Implements `status_json()`, `dispatch_action()`, and `Game::account_bridge_step()`. |
| `crates/horizon-client/src/game/native_hooks/base.rs` | Intercepts `__starling_account_status` in `Game::setting` and `__starling_account_action` in `Game::set_setting` **after** `Self::another_mods(mod_id)` owner verification, without writing anything to `mod_settings.json`. |
| `crates/horizon-client/src/game.rs` | Calls `self.account_bridge_step()?` immediately after `self.extras_retry()?` on the main client frame loop to execute pending world/server disconnect or reconnect transitions once `accounts::state()` settles. |

---

## Security Invariants

1. **Owner-Verified Access**: `Game::setting` and `Game::set_setting` enforce `Self::another_mods(mod_id)` (`current_native_mod()`), preventing cross-mod spoofing.
2. **Zero Token Exposure**: `status_json()` serializes only `key`, `name`, `uuid`, `provider` (`microsoft` | `ely_by` | `offline`), `active`, and `BridgeFlowStatus` (`idle` | `prompt` | `progress` | `error`). Microsoft refresh tokens, Minecraft access tokens, Ely.by tokens, and Android Keystore `.sealed` blobs never cross the FFI boundary.
3. **Zero Plaintext Credential Persistence**: `__starling_account_action` intercepts `StartEly` in memory before `self.store_setting(...)` is ever reached, so `mod_settings.json` never receives action payloads. On the PvPLing guest side, `ZeroizingSecret` and the serialized action buffer are overwritten via `std::ptr::write_volatile` immediately after dispatch.
4. **Strict Verification URL Allowlist**: `OpenBrowser` only opens `https://` links hosted on `microsoft.com`, `www.microsoft.com`, `login.live.com`, `login.microsoftonline.com`, `ely.by`, or `account.ely.by` before invoking `horizon_client::platform::open_link`.
5. **Safe Multiplayer & Singleplayer Transitions**: Switching accounts mid-session never mutates player identity underneath a live netty/protocol socket. Instead, `account_bridge_step()` waits for `accounts::state()` to finish `State::Resuming`, calls `self.leave_server(None)?` (saving integrated singleplayer worlds cleanly via `begin_closing_save(false)`), and—when `ReconnectIfRemote` is active on a remote server—immediately calls `self.connect_server_with_options(...)` using the refreshed `auth::current()` session.

---

## Applying the Patch to Starling

```bash
git clone https://github.com/starling-client/starling.git
cd starling
git checkout 97dd36553a67cbd7af3038603464f7725b9efaa0

# Verify cleanly before applying
git apply --check /path/to/PvpLing/patches/starling-account-bridge.patch

# Apply
git apply /path/to/PvpLing/patches/starling-account-bridge.patch
```
