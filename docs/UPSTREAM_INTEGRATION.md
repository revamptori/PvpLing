# Upstream Starling Host Integration (`starling-account-bridge.patch`)

## Why an Optional Host Bridge Exists

Starling's native Rust client (`starling-client/starling` `0.9.0-preview.819c05ad2e`, commit `819c05ad2e1cce11b2aadedd7e29c3d68b178b86`) includes a full built-in multi-account subsystem for Android and in-game profiles:

- `crates/starling-account` — Microsoft OAuth 2.0 Device Code flow (`XboxLive.signin offline_access`), Ely.by credential + TOTP sign-in, and offline username profiles (`1..=16` `[A-Za-z0-9_]`).
- `crates/sunrise-client/src/accounts.rs` — `SealedStore` backed by Android Keystore (`platform::seal` / `platform::open`), `accounts.json` profile metadata, background token renewal (`RENEW_EVERY = 20m`), and `auth::set_current(...)` session hand-off.

However, stock `sunrise-mod-api` v0.2 freezes its guest/host ABI and exposes only read-only identity on the active `PlayerRef` (`player.profile(host)` / `player.name(host)` / `player.uuid(host)`). It does **not** expose `sunrise_client::accounts::{profiles, state, select, add_offline, sign_in, sign_in_ely, remove}` to mods.

To honor both constraints simultaneously:

1. **Zero ABI Breakage**: `patches/starling-account-bridge.patch` keeps the `sunrise-mod-api` v0.2 wire protocol completely unchanged so `pvpling.smod` compiles cleanly on Starling Compile v2.
2. **Honest Stock-Host Fallback**: On unpatched stock Starling `0.9.0-preview.819c05ad2e`, `<config_dir>/pvpling/.starling-account-status.json` is absent. PvPLing detects this (`BridgeAvailability::UnavailableOnStockHost`), displays the real active player name, UUID, 3D skin preview, server status, and offline UUID v3 calculator in read-only mode, and disables profile-mutation actions with a clear explanation rather than faking switches or storing shadow credentials.
3. **Full Live Switching on Patched Starling**: Applying `patches/starling-account-bridge.patch` activates live profile listing, Microsoft Device Code sign-in, Ely.by sign-in, offline profile creation/removal, and clean world/server disconnect or automatic reconnect.

---

## Patch Architecture & Files Touched

`patches/starling-account-bridge.patch` touches two files in `starling-client/starling` (`819c05ad2e1cce11b2aadedd7e29c3d68b178b86`):

| File | Role |
|---|---|
| `crates/sunrise-client/src/game/starling/account_bridge.rs` | New module auto-discovered in `game/starling/`. Writes non-secret `.starling-account-status.json`, consumes + zeroizes + unlinks `.starling-account-action.json`, and implements `Game::account_bridge_step()`. |
| `crates/sunrise-client/src/game.rs` | Calls `self.account_bridge_step()?` right after `self.follow_retry()?` on the main client frame loop to synchronize bridge state and execute pending world/server disconnect or reconnect transitions once `accounts::state()` settles. |

---

## Security Invariants

1. **Zero Token Exposure**: `status_json()` serializes only `key`, `name`, `uuid`, `provider` (`microsoft` | `ely_by` | `offline`), `active`, and `BridgeFlowStatus` (`idle` | `prompt` | `progress` | `error`). Microsoft refresh tokens, Minecraft access tokens, Ely.by tokens, and Android Keystore `.sealed` blobs never leave `sunrise_client::accounts`.
2. **Immediate Volatile Zeroization**: One-shot `.starling-account-action.json` payloads are unlinked immediately on receipt and scrubbed in memory with `std::ptr::write_volatile` on both the PvPLing guest side and the Starling host side.
3. **Strict Verification URL Allowlist**: `OpenBrowser` only opens `https://` links hosted on `microsoft.com`, `www.microsoft.com`, `login.live.com`, `login.microsoftonline.com`, `ely.by`, or `account.ely.by` before invoking `sunrise_client::platform::open_link`.
4. **Safe Multiplayer & Singleplayer Transitions**: Switching accounts mid-session never mutates player identity underneath a live protocol socket. Instead, `account_bridge_step()` waits for `accounts::state()` to finish `State::Resuming`, calls `self.leave_server(None)?`, and—when `ReconnectIfRemote` is active on a remote server—reconnects via `self.connect_server_with_options(...)` with the refreshed `auth::current()` session.

---

## Applying the Patch to Starling (`819c05ad2e`)

```bash
git clone https://github.com/starling-client/starling.git
cd starling
git checkout 819c05ad2e1cce11b2aadedd7e29c3d68b178b86

# Verify cleanly before applying
git apply --check /path/to/PvpLing/patches/starling-account-bridge.patch

# Apply
git apply /path/to/PvpLing/patches/starling-account-bridge.patch
```
