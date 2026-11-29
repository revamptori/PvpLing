//! Module 4: In-Game Account Switcher — touchscreen UI and zero-token host bridge
//! for Starling's Android account manager (`crates/starling-account` + `sunrise_client::accounts`).
//!
//! Security & Architectural Guarantees:
//! - Never stores access tokens, refresh tokens, passwords, or Keystore blobs in mod config or logs.
//! - Uses `ZeroizingSecret` for transient Ely.by password/2FA entry, overwriting bytes on clear/drop.
//! - Delegates all profile persistence and token sealing to Starling's `sunrise_client::accounts`.
//! - Detects unpatched stock `sunrise-mod-api` v0.2 hosts honestly and degrades cleanly to read-only
//!   session inspection without faking account switches.

use crate::theme::{
    ACCENT_CYAN, BORDER_SUBTLE, CARD_BG_RGB, COLOR_BENEFICIAL, COLOR_DANGER, COLOR_NEUTRAL,
    COLOR_WARNING, FONT_HEIGHT, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, draw_centered_text,
    draw_panel, draw_pill_button, rect_contains, with_opacity,
};
use mod_api::client::widgets::{EditKey, TextEdit, char_len};
use mod_api::{
    ClientHost, ClientModifiers, DrawContext, GuiEntity, GuiEntityLook, GuiEntityView, Identifier,
    PlayerRef,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::ptr;

pub const OWNER_MOD_ID: &str = "pvpling";
/// Ephemeral zero-token host bridge files inside `host.config_dir()` (consumed & removed by patched Starling).
pub const BRIDGE_STATUS_FILE: &str = ".starling-account-status.json";
pub const BRIDGE_ACTION_FILE: &str = ".starling-account-action.json";
pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;

// ----- Zeroizing Transient Secret --------------------------------------------

/// Transient in-memory credential buffer that redacts `Debug`, refuses `Serialize`,
/// and volatile-zeroes its backing UTF-8 bytes when cleared or dropped.
#[derive(Clone, Default)]
pub struct ZeroizingSecret {
    buf: Vec<u8>,
}

impl ZeroizingSecret {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn set_str(&mut self, value: &str) {
        self.zeroize();
        self.buf.extend_from_slice(value.as_bytes());
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn char_count(&self) -> usize {
        self.as_str().chars().count()
    }

    pub fn masked_display(&self) -> String {
        "•".repeat(self.char_count())
    }

    pub fn zeroize(&mut self) {
        for byte in &mut self.buf {
            // SAFETY: `byte` is a valid, aligned mutable reference into `self.buf`.
            unsafe {
                ptr::write_volatile(byte, 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        self.buf.clear();
    }
}

impl fmt::Debug for ZeroizingSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ZeroizingSecret(<redacted>)")
    }
}

impl Drop for ZeroizingSecret {
    fn drop(&mut self) {
        self.zeroize();
    }
}

// ----- Exact Starling Account Validation & OfflinePlayer v3 UUID -------------

/// Exact validation rule matching `starling_account::valid_offline_name`:
/// `1..=16` ASCII `[A-Za-z0-9_]` characters.
pub fn valid_offline_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 16
        && trimmed == name
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Computes the exact Minecraft Java Edition `OfflinePlayer:<name>` RFC 4122 version 3 (MD5) UUID,
/// matching `horizon_protocol::crypto::offline_uuid(name)` byte-for-byte.
pub fn offline_uuid(name: &str) -> u128 {
    let mut input = Vec::with_capacity(14 + name.len());
    input.extend_from_slice(b"OfflinePlayer:");
    input.extend_from_slice(name.as_bytes());
    let mut digest = md5_digest(&input);
    digest[6] = (digest[6] & 0x0F) | 0x30; // Version 3 (MD5 namespace)
    digest[8] = (digest[8] & 0x3F) | 0x80; // RFC 4122 IETF variant
    u128::from_be_bytes(digest)
}

/// Formats a 128-bit UUID in canonical lowercase `8-4-4-4-12` hexadecimal form.
pub fn format_uuid_hyphenated(uuid: u128) -> String {
    let b = uuid.to_be_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

/// Self-contained RFC 1321 MD5 implementation used solely for non-cryptographic
/// Minecraft `OfflinePlayer:<name>` UUID v3 derivation.
pub fn md5_digest(msg: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee,
        0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be,
        0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa,
        0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
        0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05,
        0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039,
        0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
        0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let bit_len = (msg.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((msg.len() + 72) & !63);
    padded.extend_from_slice(msg);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in padded.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            *word = u32::from_le_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(m[g])
                    .rotate_left(S[i]),
            );
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

// ----- Bridge Wire Types (`horizon_client::accounts` <-> PvPLing) ------------

/// Account provider matching `starling_account::Provider` + Offline profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountProvider {
    Microsoft,
    ElyBy,
    Offline,
}

impl AccountProvider {
    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Microsoft => "Microsoft",
            Self::ElyBy => "Ely.by",
            Self::Offline => "Offline",
        }
    }

    pub fn badge_color(self) -> u32 {
        match self {
            Self::Microsoft => COLOR_BENEFICIAL,
            Self::ElyBy => ACCENT_CYAN,
            Self::Offline => COLOR_NEUTRAL,
        }
    }
}

/// Non-secret saved profile summary returned by Starling's account bridge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProfile {
    /// Internal Starling selection key (`"<uuid>"`, `"ely:<uuid>"`, or `"offline:<name>"`).
    pub key: String,
    pub name: String,
    pub uuid: String,
    pub provider: AccountProvider,
    pub active: bool,
}

/// Async sign-in / refresh flow state reported by `horizon_client::accounts::state()`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeFlowStatus {
    #[default]
    Idle,
    /// Microsoft OAuth 2.0 device-code prompt (`microsoft.com/link`).
    Prompt {
        user_code: String,
        verification_uri: String,
    },
    /// Active stage (`"Signing in with Xbox Live..."`, `"Refreshing session..."`, etc.).
    Progress { stage: String },
    /// User-facing failure reason (invalid credentials, expired device code, network error).
    Error { message: String },
}

/// Read-only JSON payload read from `__starling_account_status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeStatusPayload {
    pub protocol: u32,
    pub profiles: Vec<SavedProfile>,
    pub active_key: Option<String>,
    pub flow: BridgeFlowStatus,
}

/// How an active world/multiplayer session should transition after switching accounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionTransitionPolicy {
    /// Disconnect cleanly to the Title screen when switching during an active world/server session.
    DisconnectToTitle,
    /// Disconnect from the current multiplayer server and immediately reconnect under the new account.
    #[default]
    ReconnectIfRemote,
}

impl SessionTransitionPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::DisconnectToTitle => "Disconnect to Title",
            Self::ReconnectIfRemote => "Reconnect to Server",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::DisconnectToTitle => Self::ReconnectIfRemote,
            Self::ReconnectIfRemote => Self::DisconnectToTitle,
        }
    }
}

/// Non-secret user preferences for the Account Switcher UI (persisted in `pvpling/config.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountsUiConfig {
    pub session_policy: SessionTransitionPolicy,
    /// Hide middle segments of UUIDs on screen during streaming/recording (`a1b2...f9e0`).
    pub redact_uuids: bool,
}

impl Default for AccountsUiConfig {
    fn default() -> Self {
        Self {
            session_policy: SessionTransitionPolicy::ReconnectIfRemote,
            redact_uuids: false,
        }
    }
}

/// Action command dispatched over `__starling_account_action` to Starling's host bridge.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BridgeActionRequest {
    Select {
        key: String,
        session_policy: SessionTransitionPolicy,
    },
    AddOffline {
        name: String,
        select_now: bool,
        session_policy: SessionTransitionPolicy,
    },
    StartMicrosoft,
    StartEly {
        username: String,
        password: String,
        totp: Option<String>,
    },
    Remove {
        key: String,
    },
    Cancel,
    OpenBrowser {
        url: String,
    },
}

impl fmt::Debug for BridgeActionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Select {
                key,
                session_policy,
            } => f
                .debug_struct("Select")
                .field("key", key)
                .field("session_policy", session_policy)
                .finish(),
            Self::AddOffline {
                name,
                select_now,
                session_policy,
            } => f
                .debug_struct("AddOffline")
                .field("name", name)
                .field("select_now", select_now)
                .field("session_policy", session_policy)
                .finish(),
            Self::StartMicrosoft => f.write_str("StartMicrosoft"),
            Self::StartEly {
                username,
                totp,
                ..
            } => f
                .debug_struct("StartEly")
                .field("username", username)
                .field("password", &"<redacted>")
                .field("has_totp", &totp.is_some())
                .finish(),
            Self::Remove { key } => f.debug_struct("Remove").field("key", key).finish(),
            Self::Cancel => f.write_str("Cancel"),
            Self::OpenBrowser { url } => f.debug_struct("OpenBrowser").field("url", url).finish(),
        }
    }
}

// ----- Runtime Account Switcher State & UI -----------------------------------

/// Runtime availability of the Starling host account bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeAvailability {
    /// Patched Starling host responded with `BridgeStatusPayload`.
    Connected,
    /// Stock unpatched `mod_api` v0.2 host (`__starling_account_status` returned `None`).
    UnavailableOnStockHost,
}

/// Sub-view inside the Account Switcher tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AccountSubView {
    #[default]
    Overview,
    AddOffline,
    AddMicrosoft,
    AddElyBy,
    ConfirmRemove {
        key: String,
        name: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusedField {
    OfflineName,
    ElyUser,
    ElyPass,
    ElyTotp,
}

#[derive(Clone, Debug)]
enum AccountHit {
    SubView(AccountSubView),
    TogglePolicy,
    ToggleMaskUuid,
    CopyActiveUuid(String),
    SelectProfile(String),
    AskRemove { key: String, name: String },
    ConfirmRemoveNow(String),
    ToggleShowPassword,
    PasteField(FocusedField),
    SubmitOffline,
    StartMicrosoftFlow,
    CopyDeviceCode(String),
    OpenDeviceUri(String),
    CancelFlow,
    SubmitElyBy,
}

/// Interactive state for the Account Switcher panel, backed by Sunrise's `TextEdit`
/// editing core plus touch focus, clipboard paste pills, and zeroized secret buffers.
pub struct AccountSwitcherUi {
    pub availability: BridgeAvailability,
    pub status: BridgeStatusPayload,
    pub sub_view: AccountSubView,
    pub feedback_banner: Option<(String, bool)>,

    focused_field: Option<FocusedField>,
    offline_name: TextEdit,
    offline_rect: [f32; 4],

    ely_user: TextEdit,
    ely_pass_edit: TextEdit,
    ely_totp_edit: TextEdit,
    ely_user_rect: [f32; 4],
    ely_pass_rect: [f32; 4],
    ely_totp_rect: [f32; 4],

    /// Authoritative secret buffers overwritten with volatile zeros on submit/close/drop.
    ely_password: ZeroizingSecret,
    ely_totp: ZeroizingSecret,
    show_password: bool,

    hits: Vec<([f32; 4], AccountHit)>,
}

impl Default for AccountSwitcherUi {
    fn default() -> Self {
        Self {
            availability: BridgeAvailability::UnavailableOnStockHost,
            status: BridgeStatusPayload::default(),
            sub_view: AccountSubView::Overview,
            feedback_banner: None,
            focused_field: None,
            offline_name: TextEdit::new(16),
            offline_rect: [0.0; 4],
            ely_user: TextEdit::new(128),
            ely_pass_edit: TextEdit::new(256),
            ely_totp_edit: TextEdit::new(12),
            ely_user_rect: [0.0; 4],
            ely_pass_rect: [0.0; 4],
            ely_totp_rect: [0.0; 4],
            ely_password: ZeroizingSecret::new(),
            ely_totp: ZeroizingSecret::new(),
            show_password: false,
            hits: Vec::new(),
        }
    }
}

fn zeroize_text_edit(edit: &mut TextEdit) {
    unsafe {
        for b in edit.value.as_bytes_mut() {
            ptr::write_volatile(b, 0);
        }
    }
    edit.set_value("");
}

fn draw_touch_text_edit(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    display_text: &str,
    placeholder: &str,
    focused: bool,
    cursor_chars: usize,
    millis: u64,
) {
    let border = if focused { ACCENT_CYAN } else { BORDER_SUBTLE };
    draw_panel(draw, rect, 0xCC09_0D16, border);

    let text_x = rect[0] + 6.0;
    let text_y = rect[1] + ((rect[3] - FONT_HEIGHT) * 0.5).floor();
    if display_text.is_empty() && !focused {
        draw.text(placeholder, [text_x, text_y], TEXT_DIM, false);
        return;
    }

    let max_text_w = (rect[2] - 12.0).max(20.0);
    let mut visible = display_text;
    while !visible.is_empty() && draw.text_width(visible) > max_text_w {
        let mut chars = visible.chars();
        let _ = chars.next();
        visible = chars.as_str();
    }
    draw.text(visible, [text_x, text_y], TEXT_PRIMARY, true);

    if focused && (millis / 500).is_multiple_of(2) {
        let prefix: String = display_text.chars().take(cursor_chars).collect();
        let caret_dx = draw.text_width(&prefix).min(max_text_w);
        draw.fill(
            [text_x + caret_dx, text_y - 1.0, 1.0, FONT_HEIGHT + 2.0],
            ACCENT_CYAN,
        );
    }
}

impl AccountSwitcherUi {
    /// Clears all transient credential inputs and volatile-zeroizes secrets when leaving the menu.
    pub fn scrub_secrets(&mut self) {
        self.ely_password.zeroize();
        self.ely_totp.zeroize();
        zeroize_text_edit(&mut self.ely_pass_edit);
        zeroize_text_edit(&mut self.ely_totp_edit);
        self.show_password = false;
    }

    pub fn clear_focus(&mut self, _host: &dyn ClientHost) {
        self.focused_field = None;
    }

    /// Polls `.starling-account-status.json` from `host.config_dir()` without blocking.
    pub fn poll_host(&mut self, host: &dyn ClientHost) {
        let status_path = host.config_dir().join(BRIDGE_STATUS_FILE);
        match fs::read_to_string(&status_path) {
            Ok(raw) if !raw.trim().is_empty() => {
                match serde_json::from_str::<BridgeStatusPayload>(&raw) {
                    Ok(parsed) => {
                        self.availability = BridgeAvailability::Connected;
                        if matches!(self.sub_view, AccountSubView::AddMicrosoft)
                            && matches!(parsed.flow, BridgeFlowStatus::Idle)
                            && matches!(
                                self.status.flow,
                                BridgeFlowStatus::Prompt { .. } | BridgeFlowStatus::Progress { .. }
                            )
                        {
                            self.sub_view = AccountSubView::Overview;
                            self.feedback_banner =
                                Some(("Microsoft account signed in.".to_owned(), false));
                        }
                        if matches!(self.sub_view, AccountSubView::AddElyBy)
                            && matches!(parsed.flow, BridgeFlowStatus::Idle)
                            && matches!(self.status.flow, BridgeFlowStatus::Progress { .. })
                        {
                            self.scrub_secrets();
                            self.sub_view = AccountSubView::Overview;
                            self.feedback_banner =
                                Some(("Ely.by account signed in.".to_owned(), false));
                        }
                        self.status = parsed;
                    }
                    Err(err) => {
                        log::warn!("PvPLing: malformed account bridge payload: {err}");
                        self.availability = BridgeAvailability::UnavailableOnStockHost;
                    }
                }
            }
            _ => {
                self.availability = BridgeAvailability::UnavailableOnStockHost;
            }
        }
    }

    fn dispatch(&mut self, host: &dyn ClientHost, action: &BridgeActionRequest) -> bool {
        if self.availability != BridgeAvailability::Connected {
            self.feedback_banner = Some((
                "Host account bridge unavailable on unpatched Starling build.".to_owned(),
                true,
            ));
            return false;
        }
        let Ok(mut json) = serde_json::to_string(action) else {
            return false;
        };
        let dir = host.config_dir();
        let _ = fs::create_dir_all(dir);
        let tmp_path = dir.join(".starling-account-action.json.tmp");
        let dst_path = dir.join(BRIDGE_ACTION_FILE);
        let write_ok = fs::write(&tmp_path, json.as_bytes())
            .and_then(|()| fs::rename(&tmp_path, &dst_path))
            .is_ok();
        // Zeroize serialized JSON buffer in case `action` carried an Ely.by password
        unsafe {
            for b in json.as_bytes_mut() {
                ptr::write_volatile(b, 0);
            }
        }
        if !write_ok {
            self.feedback_banner = Some((
                "Failed writing bridge request to config directory.".to_owned(),
                true,
            ));
            return false;
        }
        self.poll_host(host);
        true
    }

    pub fn has_focused_input(&self) -> bool {
        matches!(
            (&self.sub_view, self.focused_field),
            (AccountSubView::AddOffline, Some(FocusedField::OfflineName))
                | (
                    AccountSubView::AddElyBy,
                    Some(FocusedField::ElyUser | FocusedField::ElyPass | FocusedField::ElyTotp),
                )
        )
    }

    pub fn handle_mouse_pressed(
        &mut self,
        _host: &dyn ClientHost,
        at: [f32; 2],
        button: i32,
        _modifiers: u32,
    ) -> bool {
        if button != 0 {
            return false;
        }
        match self.sub_view {
            AccountSubView::AddOffline => {
                if rect_contains(self.offline_rect, at) {
                    self.focused_field = Some(FocusedField::OfflineName);
                    self.offline_name.move_cursor_to_end(false);
                    return true;
                }
                self.focused_field = None;
                false
            }
            AccountSubView::AddElyBy => {
                if rect_contains(self.ely_user_rect, at) {
                    self.focused_field = Some(FocusedField::ElyUser);
                    self.ely_user.move_cursor_to_end(false);
                    return true;
                }
                if rect_contains(self.ely_pass_rect, at) {
                    self.focused_field = Some(FocusedField::ElyPass);
                    self.ely_pass_edit.move_cursor_to_end(false);
                    return true;
                }
                if rect_contains(self.ely_totp_rect, at) {
                    self.focused_field = Some(FocusedField::ElyTotp);
                    self.ely_totp_edit.move_cursor_to_end(false);
                    return true;
                }
                self.focused_field = None;
                false
            }
            _ => false,
        }
    }

    pub fn handle_mouse_dragged(
        &mut self,
        _host: &dyn ClientHost,
        _at: [f32; 2],
        _button: i32,
    ) -> bool {
        false
    }

    pub fn handle_mouse_released(&mut self, _button: i32) {}

    fn paste_into_field(&mut self, field: FocusedField, text: &str) {
        self.focused_field = Some(field);
        match field {
            FocusedField::OfflineName => {
                let filtered: String = text
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                self.offline_name.insert_text(&filtered);
            }
            FocusedField::ElyUser => {
                self.ely_user.insert_text(text.trim());
            }
            FocusedField::ElyPass => {
                self.unmask_pass_for_edit();
                self.ely_pass_edit.insert_text(text);
                self.capture_and_remask_pass();
            }
            FocusedField::ElyTotp => {
                let digits: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
                self.ely_totp_edit.insert_text(&digits);
                self.ely_totp.set_str(&self.ely_totp_edit.value);
            }
        }
    }

    pub fn handle_key_press(
        &mut self,
        key: &str,
        modifiers: u32,
        host: &dyn ClientHost,
    ) -> bool {
        if key == "key.keyboard.escape" && self.has_focused_input() {
            self.clear_focus(host);
            return true;
        }
        let Some(focused) = self.focused_field else {
            return false;
        };
        if !self.has_focused_input() {
            return false;
        }

        if key == "key.keyboard.tab" {
            self.focused_field = match focused {
                FocusedField::OfflineName => Some(FocusedField::OfflineName),
                FocusedField::ElyUser => Some(FocusedField::ElyPass),
                FocusedField::ElyPass => Some(FocusedField::ElyTotp),
                FocusedField::ElyTotp => Some(FocusedField::ElyUser),
            };
            return true;
        }

        let mods = ClientModifiers::new(modifiers);
        let ctrl = mods.control() || mods.super_key();
        let shift = mods.shift();

        if ctrl && key == "key.keyboard.v" {
            if let Some(clip) = host.clipboard_text() {
                self.paste_into_field(focused, &clip);
            }
            return true;
        }
        if ctrl && key == "key.keyboard.a" {
            self.with_active_edit(focused, |ed| {
                let _ = ed.key(EditKey::SelectAll, true, false);
            });
            return true;
        }

        let edit_key = match key {
            "key.keyboard.backspace" => Some(EditKey::Backspace),
            "key.keyboard.delete" => Some(EditKey::Delete),
            "key.keyboard.left" => Some(EditKey::Left),
            "key.keyboard.right" => Some(EditKey::Right),
            "key.keyboard.home" => Some(EditKey::Home),
            "key.keyboard.end" => Some(EditKey::End),
            _ => None,
        };
        if let Some(ek) = edit_key {
            self.with_active_edit(focused, |ed| {
                let _ = ed.key(ek, ctrl, shift);
            });
            return true;
        }
        false
    }

    pub fn handle_char(&mut self, ch: char, _host: &dyn ClientHost) -> bool {
        let Some(focused) = self.focused_field else {
            return false;
        };
        if !self.has_focused_input() || ch.is_control() {
            return false;
        }
        match focused {
            FocusedField::OfflineName => {
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    let mut buf = [0u8; 4];
                    self.offline_name.insert_text(ch.encode_utf8(&mut buf));
                }
                true
            }
            FocusedField::ElyUser => {
                let mut buf = [0u8; 4];
                self.ely_user.insert_text(ch.encode_utf8(&mut buf));
                true
            }
            FocusedField::ElyPass => {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf).to_owned();
                self.with_active_edit(FocusedField::ElyPass, |ed| ed.insert_text(&s));
                true
            }
            FocusedField::ElyTotp => {
                if ch.is_ascii_alphanumeric() {
                    let mut buf = [0u8; 4];
                    self.ely_totp_edit.insert_text(ch.encode_utf8(&mut buf));
                    self.ely_totp.set_str(&self.ely_totp_edit.value);
                }
                true
            }
        }
    }

    fn with_active_edit(&mut self, field: FocusedField, f: impl FnOnce(&mut TextEdit)) {
        match field {
            FocusedField::OfflineName => f(&mut self.offline_name),
            FocusedField::ElyUser => f(&mut self.ely_user),
            FocusedField::ElyPass => {
                self.unmask_pass_for_edit();
                f(&mut self.ely_pass_edit);
                self.capture_and_remask_pass();
            }
            FocusedField::ElyTotp => {
                f(&mut self.ely_totp_edit);
                self.ely_totp.set_str(&self.ely_totp_edit.value);
            }
        }
    }

    fn unmask_pass_for_edit(&mut self) {
        if !self.show_password {
            let cur = self.ely_pass_edit.cursor;
            let hi = self.ely_pass_edit.highlight;
            self.ely_pass_edit.value.clear();
            self.ely_pass_edit.value.push_str(self.ely_password.as_str());
            let max_c = char_len(&self.ely_pass_edit.value);
            self.ely_pass_edit.cursor = cur.min(max_c);
            self.ely_pass_edit.highlight = hi.min(max_c);
        }
    }

    fn capture_and_remask_pass(&mut self) {
        self.ely_password.set_str(&self.ely_pass_edit.value);
        if !self.show_password {
            let cur = self.ely_pass_edit.cursor;
            let hi = self.ely_pass_edit.highlight;
            unsafe {
                for b in self.ely_pass_edit.value.as_bytes_mut() {
                    ptr::write_volatile(b, 0);
                }
            }
            self.ely_pass_edit.value = self.ely_password.masked_display();
            self.ely_pass_edit.cursor = cur.min(char_len(&self.ely_pass_edit.value));
            self.ely_pass_edit.highlight = hi.min(char_len(&self.ely_pass_edit.value));
        }
    }

    /// Handles a touch/mouse tap inside the Account Switcher content region.
    /// Returns `true` if `ui_cfg` was modified and should be saved.
    pub fn handle_click(
        &mut self,
        point: [f32; 2],
        host: &dyn ClientHost,
        ui_cfg: &mut AccountsUiConfig,
    ) -> bool {
        let mut hit_action = None;
        for (rect, action) in &self.hits {
            if rect_contains(*rect, point) {
                hit_action = Some(action.clone());
                break;
            }
        }

        let Some(action) = hit_action else {
            return false;
        };

        match action {
            AccountHit::SubView(next) => {
                if matches!(self.sub_view, AccountSubView::AddElyBy)
                    && !matches!(next, AccountSubView::AddElyBy)
                {
                    self.scrub_secrets();
                }
                self.clear_focus(host);
                self.feedback_banner = None;
                self.sub_view = next;
                false
            }
            AccountHit::TogglePolicy => {
                ui_cfg.session_policy = ui_cfg.session_policy.next();
                true
            }
            AccountHit::ToggleMaskUuid => {
                ui_cfg.redact_uuids = !ui_cfg.redact_uuids;
                true
            }
            AccountHit::CopyActiveUuid(uuid) => {
                if host.set_clipboard_text(&uuid) {
                    self.feedback_banner =
                        Some(("Copied active UUID to clipboard.".to_owned(), false));
                }
                false
            }
            AccountHit::SelectProfile(key) => {
                let policy = ui_cfg.session_policy;
                if self.dispatch(
                    host,
                    &BridgeActionRequest::Select {
                        key,
                        session_policy: policy,
                    },
                ) {
                    self.feedback_banner = Some((
                        "Switching profile via Starling account manager...".to_owned(),
                        false,
                    ));
                }
                false
            }
            AccountHit::AskRemove { key, name } => {
                self.sub_view = AccountSubView::ConfirmRemove { key, name };
                false
            }
            AccountHit::ConfirmRemoveNow(key) => {
                if self.dispatch(host, &BridgeActionRequest::Remove { key }) {
                    self.feedback_banner = Some(("Removed saved profile.".to_owned(), false));
                }
                self.sub_view = AccountSubView::Overview;
                false
            }
            AccountHit::ToggleShowPassword => {
                self.show_password = !self.show_password;
                if self.show_password {
                    self.ely_pass_edit.set_value(self.ely_password.as_str());
                } else {
                    unsafe {
                        for b in self.ely_pass_edit.value.as_bytes_mut() {
                            ptr::write_volatile(b, 0);
                        }
                    }
                    let masked = self.ely_password.masked_display();
                    self.ely_pass_edit.set_value(&masked);
                }
                false
            }
            AccountHit::PasteField(field) => {
                if let Some(clip) = host.clipboard_text() {
                    self.paste_into_field(field, &clip);
                }
                false
            }
            AccountHit::SubmitOffline => {
                let name = self.offline_name.value.trim().to_owned();
                if !valid_offline_name(&name) {
                    self.feedback_banner = Some((
                        "Invalid offline name: use 1–16 ASCII letters, digits, or '_'.".to_owned(),
                        true,
                    ));
                    return false;
                }
                let policy = ui_cfg.session_policy;
                if self.dispatch(
                    host,
                    &BridgeActionRequest::AddOffline {
                        name: name.clone(),
                        select_now: true,
                        session_policy: policy,
                    },
                ) {
                    self.offline_name.set_value("");
                    self.sub_view = AccountSubView::Overview;
                    self.feedback_banner =
                        Some((format!("Switched to offline account '{name}'."), false));
                }
                false
            }
            AccountHit::StartMicrosoftFlow => {
                let _ = self.dispatch(host, &BridgeActionRequest::StartMicrosoft);
                false
            }
            AccountHit::CopyDeviceCode(code) => {
                if host.set_clipboard_text(&code) {
                    self.feedback_banner =
                        Some((format!("Copied code {code} to clipboard."), false));
                }
                false
            }
            AccountHit::OpenDeviceUri(url) => {
                let _ = self.dispatch(host, &BridgeActionRequest::OpenBrowser { url });
                false
            }
            AccountHit::CancelFlow => {
                let _ = self.dispatch(host, &BridgeActionRequest::Cancel);
                self.scrub_secrets();
                self.sub_view = AccountSubView::Overview;
                false
            }
            AccountHit::SubmitElyBy => {
                let username = self.ely_user.value.trim().to_owned();
                if username.is_empty() || self.ely_password.is_empty() {
                    self.feedback_banner = Some((
                        "Enter both Ely.by username/email and password.".to_owned(),
                        true,
                    ));
                    return false;
                }
                let totp = (!self.ely_totp.as_str().trim().is_empty())
                    .then(|| self.ely_totp.as_str().trim().to_owned());
                let req = BridgeActionRequest::StartEly {
                    username,
                    password: self.ely_password.as_str().to_owned(),
                    totp,
                };
                self.scrub_secrets();
                let _ = self.dispatch(host, &req);
                if let BridgeActionRequest::StartEly {
                    mut password,
                    mut totp,
                    ..
                } = req
                {
                    unsafe {
                        for b in password.as_bytes_mut() {
                            ptr::write_volatile(b, 0);
                        }
                        if let Some(ref mut t) = totp {
                            for b in t.as_bytes_mut() {
                                ptr::write_volatile(b, 0);
                            }
                        }
                    }
                }
                false
            }
        }
    }

    /// Renders the Account Switcher inside `area` (`[x, y, w, h]`, scrolled by `scroll_y`)
    /// and returns total content height for scrolling.
    pub fn render(
        &mut self,
        draw: &mut dyn DrawContext,
        host: &dyn ClientHost,
        area: [f32; 4],
        scroll_y: f32,
        mouse: [f32; 2],
        ui_cfg: &AccountsUiConfig,
    ) -> f32 {
        self.hits.clear();
        let [ax, ay, aw, ah] = area;
        let view_top = ay;
        let view_bot = ay + ah;
        let in_view = |ry: f32, rh: f32| ry + rh >= view_top && ry <= view_bot;
        let mut y = ay - scroll_y;
        let millis = host.millis();

        // 1. Active Session Card (always grounded in real client/session state)
        let active_card_h = 62.0;
        let local_player: Option<PlayerRef> = host.local_player();
        let live_profile = local_player.and_then(|p| p.profile(host));
        let server = host.client_session().client_server();
        let bridge_active = self.status.profiles.iter().find(|p| p.active);

        let active_name = bridge_active
            .map(|p| p.name.clone())
            .or_else(|| live_profile.as_ref().map(|gp| gp.name.to_owned()))
            .unwrap_or_else(|| "Title Screen Session".to_owned());

        let (active_uuid_str, provider_badge, badge_col) = if let Some(bp) = bridge_active {
            (
                bp.uuid.clone(),
                bp.provider.badge_label(),
                bp.provider.badge_color(),
            )
        } else if let Some(ref gp) = live_profile {
            let uuid_fmt = format_uuid_hyphenated(gp.uuid);
            let is_offline = gp.uuid == offline_uuid(gp.name);
            let (lbl, col) = if is_offline {
                ("Offline (UUID v3)", COLOR_NEUTRAL)
            } else {
                ("Authenticated", COLOR_BENEFICIAL)
            };
            (uuid_fmt, lbl, col)
        } else {
            ("No world loaded".to_owned(), "Standby", TEXT_MUTED)
        };

        let can_copy = live_profile.is_some() || bridge_active.is_some();
        if in_view(y, active_card_h) {
            let card_rect = [ax, y, aw, active_card_h];
            draw_panel(draw, card_rect, with_opacity(CARD_BG_RGB, 0.92), BORDER_SUBTLE);

            let avatar_rect = [ax + 8.0, y + 7.0, 34.0, 48.0];
            draw_panel(draw, avatar_rect, 0x880B_0F19, BORDER_SUBTLE);
            let drew_3d = local_player.is_some_and(|p| {
                draw.entity(
                    &GuiEntity::Existing(p.entity()),
                    GuiEntityView::new(
                        [
                            avatar_rect[0],
                            avatar_rect[1],
                            avatar_rect[0] + avatar_rect[2],
                            avatar_rect[1] + avatar_rect[3],
                        ],
                        20.0,
                        0.0625,
                        GuiEntityLook::At(mouse),
                    ),
                )
                .is_ok()
            });
            if !drew_3d
                && let Ok(head_ident) = Identifier::parse("minecraft:player_head")
                && let Some(head_key) = host.item_key(&head_ident)
            {
                let _ = draw.item(head_key, [ax + 15.0, y + 21.0], 20.0);
            }

            let info_x = ax + 48.0;
            draw.text(&active_name, [info_x, y + 8.0], TEXT_PRIMARY, true);
            let badge_w = draw.text_width(provider_badge) + 8.0;
            let name_w = draw.text_width(&active_name);
            let badge_rect = [info_x + name_w + 6.0, y + 6.0, badge_w, 12.0];
            if badge_rect[0] + badge_rect[2] < ax + aw - 60.0 {
                draw_panel(draw, badge_rect, 0x331E_293B, badge_col);
                draw_centered_text(draw, provider_badge, badge_rect, badge_col, false);
            }

            let shown_uuid = if ui_cfg.redact_uuids && active_uuid_str.len() >= 12 {
                format!(
                    "{}…{}",
                    &active_uuid_str[..8],
                    &active_uuid_str[active_uuid_str.len() - 4..]
                )
            } else {
                active_uuid_str.clone()
            };
            draw.text(
                &format!("UUID: {shown_uuid}"),
                [info_x, y + 23.0],
                TEXT_MUTED,
                false,
            );

            let conn_line = match server {
                Some(ref s) if s.integrated_local => {
                    let world_name = s.name.unwrap_or("Singleplayer");
                    format!("World: {world_name} (Integrated)")
                }
                Some(ref s) => {
                    let addr = s.address.unwrap_or("Multiplayer");
                    format!("Server: {addr}")
                }
                None => "Not connected to a world/server".to_owned(),
            };
            draw.text(&conn_line, [info_x, y + 36.0], TEXT_DIM, false);

            let copy_btn = [ax + aw - 56.0, y + 8.0, 50.0, 18.0];
            draw_pill_button(
                draw,
                copy_btn,
                "Copy ID",
                can_copy,
                false,
                rect_contains(copy_btn, mouse),
                false,
            );
            if can_copy {
                self.hits
                    .push((copy_btn, AccountHit::CopyActiveUuid(active_uuid_str)));
            }

            let mask_btn = [ax + aw - 56.0, y + 30.0, 50.0, 18.0];
            draw_pill_button(
                draw,
                mask_btn,
                if ui_cfg.redact_uuids { "Show ID" } else { "Hide ID" },
                true,
                ui_cfg.redact_uuids,
                rect_contains(mask_btn, mouse),
                false,
            );
            self.hits.push((mask_btn, AccountHit::ToggleMaskUuid));
        }
        y += active_card_h + 6.0;

        // 2. Honest Host Bridge Status Banner when running on unpatched stock Starling
        let bridge_ok = self.availability == BridgeAvailability::Connected;
        if !bridge_ok {
            let warn_h = 34.0;
            if in_view(y, warn_h) {
                let warn_rect = [ax, y, aw, warn_h];
                draw_panel(draw, warn_rect, 0x3378_350F, COLOR_WARNING);
                draw.text(
                    "Read-Only Mode (Stock Host): mod_api v0.2 hides Android Keystore accounts.",
                    [ax + 6.0, y + 5.0],
                    COLOR_WARNING,
                    true,
                );
                draw.text(
                    "Apply patches/starling-account-bridge.patch for live Switch / Add / Remove.",
                    [ax + 6.0, y + 18.0],
                    TEXT_MUTED,
                    false,
                );
            }
            y += warn_h + 6.0;
        }

        if let BridgeFlowStatus::Error { ref message } = self.status.flow {
            if in_view(y, 20.0) {
                let r = [ax, y, aw, 20.0];
                draw_panel(draw, r, 0x38EF_4444, COLOR_DANGER);
                draw.text(
                    &format!("Auth Error: {message}"),
                    [ax + 6.0, y + 6.0],
                    0xFFFECACA,
                    true,
                );
            }
            y += 24.0;
        } else if let Some((ref msg, is_err)) = self.feedback_banner {
            if in_view(y, 20.0) {
                let r = [ax, y, aw, 20.0];
                let border = if is_err { COLOR_DANGER } else { ACCENT_CYAN };
                draw_panel(draw, r, 0x281E_293B, border);
                draw.text(msg, [ax + 6.0, y + 6.0], TEXT_PRIMARY, true);
            }
            y += 24.0;
        }

        // 3. Action Bar
        if in_view(y, 22.0) {
            let tab_gap = 4.0;
            let tab_w = ((aw - tab_gap * 3.0) / 4.0).floor();
            for (idx, (label, target, is_cur)) in [
                (
                    "Saved Accounts",
                    AccountSubView::Overview,
                    matches!(
                        self.sub_view,
                        AccountSubView::Overview | AccountSubView::ConfirmRemove { .. }
                    ),
                ),
                (
                    "+ Offline",
                    AccountSubView::AddOffline,
                    matches!(self.sub_view, AccountSubView::AddOffline),
                ),
                (
                    "+ Microsoft",
                    AccountSubView::AddMicrosoft,
                    matches!(self.sub_view, AccountSubView::AddMicrosoft),
                ),
                (
                    "+ Ely.by",
                    AccountSubView::AddElyBy,
                    matches!(self.sub_view, AccountSubView::AddElyBy),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let rect = [ax + idx as f32 * (tab_w + tab_gap), y, tab_w, 22.0];
                draw_pill_button(
                    draw,
                    rect,
                    label,
                    true,
                    is_cur,
                    rect_contains(rect, mouse),
                    false,
                );
                self.hits.push((rect, AccountHit::SubView(target)));
            }
        }
        y += 28.0;

        // Session Transition Policy selector row
        if in_view(y, 24.0) {
            let pol_rect = [ax, y, aw, 24.0];
            draw_panel(draw, pol_rect, with_opacity(CARD_BG_RGB, 0.78), BORDER_SUBTLE);
            draw.text(
                "Multiplayer switch behavior:",
                [ax + 6.0, y + 8.0],
                TEXT_MUTED,
                false,
            );
            let pol_btn = [ax + aw - 122.0, y + 3.0, 118.0, 18.0];
            draw_pill_button(
                draw,
                pol_btn,
                ui_cfg.session_policy.label(),
                true,
                true,
                rect_contains(pol_btn, mouse),
                false,
            );
            self.hits.push((pol_btn, AccountHit::TogglePolicy));
        }
        y += 30.0;

        // 4. Sub-view body
        match self.sub_view.clone() {
            AccountSubView::Overview => {
                if self.status.profiles.is_empty() {
                    if in_view(y, 36.0) {
                        let empty_rect = [ax, y, aw, 36.0];
                        draw_panel(draw, empty_rect, with_opacity(CARD_BG_RGB, 0.65), BORDER_SUBTLE);
                        let msg = if bridge_ok {
                            "No saved accounts yet. Tap + Offline, + Microsoft, or + Ely.by above."
                        } else {
                            "Saved account list requires Starling host bridge (see banner above)."
                        };
                        draw_centered_text(draw, msg, empty_rect, TEXT_MUTED, false);
                    }
                    y += 42.0;
                } else {
                    for prof in &self.status.profiles {
                        let row_h = 30.0;
                        if in_view(y, row_h) {
                            let row_rect = [ax, y, aw, row_h];
                            let border = if prof.active {
                                ACCENT_CYAN
                            } else {
                                BORDER_SUBTLE
                            };
                            draw_panel(draw, row_rect, with_opacity(CARD_BG_RGB, 0.85), border);
                            draw.fill(
                                [ax, y + 1.0, 3.0, row_h - 2.0],
                                prof.provider.badge_color(),
                            );
                            draw.text(&prof.name, [ax + 8.0, y + 5.0], TEXT_PRIMARY, true);
                            draw.text(
                                prof.provider.badge_label(),
                                [ax + 8.0, y + 17.0],
                                prof.provider.badge_color(),
                                false,
                            );

                            let sw_btn = [ax + aw - 104.0, y + 5.0, 52.0, 20.0];
                            let sw_label = if prof.active { "Active" } else { "Switch" };
                            draw_pill_button(
                                draw,
                                sw_btn,
                                sw_label,
                                bridge_ok && !prof.active,
                                prof.active,
                                rect_contains(sw_btn, mouse),
                                false,
                            );
                            if bridge_ok && !prof.active {
                                self.hits
                                    .push((sw_btn, AccountHit::SelectProfile(prof.key.clone())));
                            }

                            let rm_btn = [ax + aw - 48.0, y + 5.0, 44.0, 20.0];
                            draw_pill_button(
                                draw,
                                rm_btn,
                                "Remove",
                                bridge_ok,
                                false,
                                rect_contains(rm_btn, mouse),
                                true,
                            );
                            if bridge_ok {
                                self.hits.push((
                                    rm_btn,
                                    AccountHit::AskRemove {
                                        key: prof.key.clone(),
                                        name: prof.name.clone(),
                                    },
                                ));
                            }
                        }
                        y += row_h + 4.0;
                    }
                }
            }
            AccountSubView::ConfirmRemove { key, name } => {
                if in_view(y, 58.0) {
                    let modal = [ax, y, aw, 58.0];
                    draw_panel(draw, modal, 0xEE15_1C2B, COLOR_DANGER);
                    draw.text(
                        &format!("Remove saved account '{name}'?"),
                        [ax + 8.0, y + 8.0],
                        TEXT_PRIMARY,
                        true,
                    );
                    draw.text(
                        "Stored Android Keystore credentials for this profile will be deleted.",
                        [ax + 8.0, y + 20.0],
                        TEXT_MUTED,
                        false,
                    );
                    let confirm_btn = [ax + 8.0, y + 34.0, 96.0, 20.0];
                    draw_pill_button(
                        draw,
                        confirm_btn,
                        "Confirm Remove",
                        bridge_ok,
                        false,
                        rect_contains(confirm_btn, mouse),
                        true,
                    );
                    self.hits
                        .push((confirm_btn, AccountHit::ConfirmRemoveNow(key)));

                    let cancel_btn = [ax + 110.0, y + 34.0, 74.0, 20.0];
                    draw_pill_button(
                        draw,
                        cancel_btn,
                        "Cancel",
                        true,
                        false,
                        rect_contains(cancel_btn, mouse),
                        false,
                    );
                    self.hits
                        .push((cancel_btn, AccountHit::SubView(AccountSubView::Overview)));
                }
                y += 64.0;
            }
            AccountSubView::AddOffline => {
                if in_view(y, 86.0) {
                    let box_rect = [ax, y, aw, 86.0];
                    draw_panel(draw, box_rect, with_opacity(CARD_BG_RGB, 0.88), BORDER_SUBTLE);
                    draw.text(
                        "Add / Switch Offline Account (1–16 ASCII [A-Za-z0-9_]):",
                        [ax + 8.0, y + 7.0],
                        TEXT_PRIMARY,
                        true,
                    );

                    let full_fw = (aw - 16.0).max(80.0);
                    let field_w = (full_fw - 50.0).max(60.0);
                    let field_rect = [ax + 8.0, y + 21.0, field_w, 20.0];
                    self.offline_rect = field_rect;
                    draw_touch_text_edit(
                        draw,
                        field_rect,
                        &self.offline_name.value,
                        "Offline username (1-16 chars)",
                        self.focused_field == Some(FocusedField::OfflineName),
                        self.offline_name.cursor,
                        millis,
                    );

                    let paste_btn = [ax + 12.0 + field_w, y + 21.0, 46.0, 20.0];
                    draw_pill_button(
                        draw,
                        paste_btn,
                        "Paste",
                        true,
                        false,
                        rect_contains(paste_btn, mouse),
                        false,
                    );
                    self.hits.push((
                        paste_btn,
                        AccountHit::PasteField(FocusedField::OfflineName),
                    ));

                    let candidate = self.offline_name.value.trim().to_owned();
                    let valid = valid_offline_name(&candidate);
                    let preview = if candidate.is_empty() {
                        "UUID v3 Preview: tap field above or Paste to enter username".to_owned()
                    } else if valid {
                        format!(
                            "OfflinePlayer v3 UUID: {}",
                            format_uuid_hyphenated(offline_uuid(&candidate))
                        )
                    } else {
                        "Invalid username (allowed: A–Z, a–z, 0–9, '_', max 16 chars)".to_owned()
                    };
                    draw.text(
                        &preview,
                        [ax + 8.0, y + 46.0],
                        if valid || candidate.is_empty() {
                            TEXT_MUTED
                        } else {
                            COLOR_WARNING
                        },
                        false,
                    );

                    let submit_btn = [ax + 8.0, y + 60.0, 118.0, 20.0];
                    draw_pill_button(
                        draw,
                        submit_btn,
                        "Save & Switch",
                        bridge_ok && valid,
                        valid,
                        rect_contains(submit_btn, mouse),
                        false,
                    );
                    if bridge_ok && valid {
                        self.hits.push((submit_btn, AccountHit::SubmitOffline));
                    }
                }
                y += 92.0;
            }
            AccountSubView::AddMicrosoft => {
                if in_view(y, 92.0) {
                    let box_rect = [ax, y, aw, 92.0];
                    draw_panel(draw, box_rect, with_opacity(CARD_BG_RGB, 0.88), BORDER_SUBTLE);
                    draw.text(
                        "Microsoft Account Sign-In (OAuth 2.0 Device Code):",
                        [ax + 8.0, y + 7.0],
                        TEXT_PRIMARY,
                        true,
                    );

                    match &self.status.flow {
                        BridgeFlowStatus::Prompt {
                            user_code,
                            verification_uri,
                        } => {
                            draw.text(
                                &format!("1. Open: {verification_uri}"),
                                [ax + 8.0, y + 22.0],
                                TEXT_MUTED,
                                false,
                            );
                            draw.text(
                                &format!("2. Enter Code: {user_code}"),
                                [ax + 8.0, y + 36.0],
                                ACCENT_CYAN,
                                true,
                            );

                            let copy_btn = [ax + 8.0, y + 58.0, 84.0, 22.0];
                            draw_pill_button(
                                draw,
                                copy_btn,
                                "Copy Code",
                                true,
                                true,
                                rect_contains(copy_btn, mouse),
                                false,
                            );
                            self.hits
                                .push((copy_btn, AccountHit::CopyDeviceCode(user_code.clone())));

                            let open_btn = [ax + 98.0, y + 58.0, 96.0, 22.0];
                            draw_pill_button(
                                draw,
                                open_btn,
                                "Open Browser",
                                bridge_ok,
                                false,
                                rect_contains(open_btn, mouse),
                                false,
                            );
                            self.hits.push((
                                open_btn,
                                AccountHit::OpenDeviceUri(verification_uri.clone()),
                            ));

                            let cancel_btn = [ax + 200.0, y + 58.0, 64.0, 22.0];
                            draw_pill_button(
                                draw,
                                cancel_btn,
                                "Cancel",
                                bridge_ok,
                                false,
                                rect_contains(cancel_btn, mouse),
                                true,
                            );
                            self.hits.push((cancel_btn, AccountHit::CancelFlow));
                        }
                        BridgeFlowStatus::Progress { stage } => {
                            draw.text(
                                &format!("Signing in: {stage}"),
                                [ax + 8.0, y + 30.0],
                                ACCENT_CYAN,
                                true,
                            );
                            let cancel_btn = [ax + 8.0, y + 58.0, 74.0, 22.0];
                            draw_pill_button(
                                draw,
                                cancel_btn,
                                "Cancel",
                                bridge_ok,
                                false,
                                rect_contains(cancel_btn, mouse),
                                true,
                            );
                            self.hits.push((cancel_btn, AccountHit::CancelFlow));
                        }
                        BridgeFlowStatus::Idle | BridgeFlowStatus::Error { .. } => {
                            draw.text(
                                "Tokens seal directly into Android Keystore — PvPLing never sees tokens.",
                                [ax + 8.0, y + 23.0],
                                TEXT_MUTED,
                                false,
                            );
                            let start_btn = [ax + 8.0, y + 48.0, 146.0, 22.0];
                            draw_pill_button(
                                draw,
                                start_btn,
                                "Request Device Code",
                                bridge_ok,
                                true,
                                rect_contains(start_btn, mouse),
                                false,
                            );
                            if bridge_ok {
                                self.hits.push((start_btn, AccountHit::StartMicrosoftFlow));
                            }
                        }
                    }
                }
                y += 98.0;
            }
            AccountSubView::AddElyBy => {
                if in_view(y, 122.0) {
                    let box_rect = [ax, y, aw, 122.0];
                    draw_panel(draw, box_rect, with_opacity(CARD_BG_RGB, 0.88), BORDER_SUBTLE);
                    draw.text(
                        "Ely.by Account Sign-In (authserver.ely.by):",
                        [ax + 8.0, y + 7.0],
                        TEXT_PRIMARY,
                        true,
                    );

                    let fw = (aw - 16.0).max(90.0);
                    let u_w = (fw - 50.0).max(60.0);
                    let u_rect = [ax + 8.0, y + 21.0, u_w, 20.0];
                    let pw_w = (fw - 100.0).max(60.0);
                    let p_rect = [ax + 8.0, y + 45.0, pw_w, 20.0];
                    let t_rect = [ax + 8.0, y + 69.0, fw, 20.0];

                    self.ely_user_rect = u_rect;
                    self.ely_pass_rect = p_rect;
                    self.ely_totp_rect = t_rect;

                    draw_touch_text_edit(
                        draw,
                        u_rect,
                        &self.ely_user.value,
                        "Ely.by username or email",
                        self.focused_field == Some(FocusedField::ElyUser),
                        self.ely_user.cursor,
                        millis,
                    );
                    let paste_u = [ax + 12.0 + u_w, y + 21.0, 46.0, 20.0];
                    draw_pill_button(
                        draw,
                        paste_u,
                        "Paste",
                        true,
                        false,
                        rect_contains(paste_u, mouse),
                        false,
                    );
                    self.hits
                        .push((paste_u, AccountHit::PasteField(FocusedField::ElyUser)));

                    let pass_display = if self.show_password {
                        self.ely_password.as_str().to_owned()
                    } else {
                        self.ely_password.masked_display()
                    };
                    draw_touch_text_edit(
                        draw,
                        p_rect,
                        &pass_display,
                        "Password",
                        self.focused_field == Some(FocusedField::ElyPass),
                        self.ely_pass_edit.cursor,
                        millis,
                    );

                    let show_btn = [ax + 12.0 + pw_w, y + 45.0, 44.0, 20.0];
                    draw_pill_button(
                        draw,
                        show_btn,
                        if self.show_password { "Hide" } else { "Show" },
                        true,
                        self.show_password,
                        rect_contains(show_btn, mouse),
                        false,
                    );
                    self.hits.push((show_btn, AccountHit::ToggleShowPassword));

                    let paste_p = [ax + 60.0 + pw_w, y + 45.0, 44.0, 20.0];
                    draw_pill_button(
                        draw,
                        paste_p,
                        "Paste",
                        true,
                        false,
                        rect_contains(paste_p, mouse),
                        false,
                    );
                    self.hits
                        .push((paste_p, AccountHit::PasteField(FocusedField::ElyPass)));

                    draw_touch_text_edit(
                        draw,
                        t_rect,
                        &self.ely_totp_edit.value,
                        "2FA code (optional)",
                        self.focused_field == Some(FocusedField::ElyTotp),
                        self.ely_totp_edit.cursor,
                        millis,
                    );

                    let has_user = !self.ely_user.value.trim().is_empty();
                    let can_submit = bridge_ok && has_user && !self.ely_password.is_empty();
                    let sign_btn = [ax + 8.0, y + 95.0, 114.0, 20.0];
                    draw_pill_button(
                        draw,
                        sign_btn,
                        "Sign In to Ely.by",
                        can_submit,
                        can_submit,
                        rect_contains(sign_btn, mouse),
                        false,
                    );
                    if can_submit {
                        self.hits.push((sign_btn, AccountHit::SubmitElyBy));
                    }
                }
                y += 128.0;
            }
        }

        let _ = FONT_HEIGHT;
        (y - (ay - scroll_y)).max(0.0)
    }
}
