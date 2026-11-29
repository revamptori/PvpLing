//! Persistent configuration (`config/pvpling/config.json`), native `SettingSpec`
//! registration, and PvPLing's dedicated touchscreen Settings Menu.

use crate::accounts::{AccountSwitcherUi, AccountsUiConfig};
use crate::armor::{ArmorConfig, ArmorLayout};
use crate::effects::{EffectSortMode, EffectsConfig};
use crate::hud::HudPosition;
use crate::saturation::SaturationConfig;
use crate::theme::{
    ACCENT_CYAN, BORDER_SUBTLE, CARD_BG_RGB, COLOR_BENEFICIAL, COLOR_DANGER,
    COLOR_SATURATION_DEFAULT, FONT_HEIGHT, PANEL_BG_RGB, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
    draw_panel, draw_pill_button, draw_slider, draw_toggle_switch, rect_contains, with_opacity,
};
use mod_api::{
    ClientHost, ConfigKind, ConfigSpec, DrawContext, Host, Registrar, SettingKey, SettingSpec,
    SettingValue,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;

pub const MOD_ID: &str = "pvpling";
pub const CONFIG_FILE_PATH: &str = "pvpling/config.json";
pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const MOD_VERSION: &str = env!("CARGO_PKG_VERSION");

// ----- Setting Keys Registered with Starling's Host --------------------------

pub const SET_ENABLED: &str = "enabled";
pub const SET_ARMOR_ENABLED: &str = "armor_enabled";
pub const SET_ARMOR_LAYOUT: &str = "armor_layout";
pub const SET_ARMOR_HIDE_EMPTY: &str = "armor_hide_empty";
pub const SET_ARMOR_SHOW_PERCENT: &str = "armor_show_percent";
pub const SET_ARMOR_SHOW_BAR: &str = "armor_show_bar";
pub const SET_ARMOR_LOW_THRESHOLD: &str = "armor_low_threshold";
pub const SET_SAT_ENABLED: &str = "saturation_enabled";
pub const SET_SAT_PREVIEW: &str = "saturation_food_preview";
pub const SET_SAT_EXHAUSTION: &str = "saturation_exhaustion";
pub const SET_SAT_NUMERIC: &str = "saturation_numeric";
pub const SET_SAT_TOOLTIP: &str = "saturation_tooltip";
pub const SET_SAT_COLOR: &str = "saturation_color";
pub const SET_EFFECTS_ENABLED: &str = "effects_enabled";
pub const SET_EFFECTS_COMPACT: &str = "effects_compact";
pub const SET_EFFECTS_HIDE_VANILLA: &str = "effects_hide_vanilla";
pub const SET_EFFECTS_SHOW_BAR: &str = "effects_show_bar";
pub const SET_EFFECTS_SORT: &str = "effects_sort";
pub const SET_PAUSE_BTN: &str = "general_pause_button";
pub const SET_TITLE_BTN: &str = "general_title_button";
pub const SET_HUD_PILL: &str = "general_hud_button";
pub const SET_SAFE_MARGIN: &str = "general_safe_margin";

/// Preset saturation rim colors (`0xRRGGBB`, label).
pub const SATURATION_COLOR_PRESETS: &[(u32, &str)] = &[
    (0xFFCC33, "Gold"),
    (0x38BDF8, "Cyan"),
    (0x34D399, "Mint"),
    (0xFB7185, "Rose"),
    (0xC084FC, "Violet"),
    (0xF8FAFC, "Ice"),
];

/// General HUD & accessibility settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub show_pause_button: bool,
    pub show_title_button: bool,
    pub show_hud_touch_pill: bool,
    pub safe_margin_px: f32,
    pub snap_to_grid: bool,
    pub prevent_overlap: bool,
    pub text_shadow: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            show_pause_button: true,
            show_title_button: true,
            show_hud_touch_pill: false,
            safe_margin_px: 6.0,
            snap_to_grid: true,
            prevent_overlap: true,
            text_shadow: true,
        }
    }
}

impl GeneralConfig {
    pub fn sanitize(&mut self) {
        if !self.safe_margin_px.is_finite() {
            self.safe_margin_px = 6.0;
        }
        self.safe_margin_px = self.safe_margin_px.clamp(0.0, 32.0);
    }
}

/// Top-level persistent configuration for PvPLing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PvpLingConfig {
    pub schema_version: u32,
    pub enabled: bool,
    pub armor: ArmorConfig,
    pub saturation: SaturationConfig,
    pub effects: EffectsConfig,
    pub accounts: AccountsUiConfig,
    pub general: GeneralConfig,
}

impl Default for PvpLingConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            enabled: true,
            armor: ArmorConfig::default(),
            saturation: SaturationConfig::default(),
            effects: EffectsConfig::default(),
            accounts: AccountsUiConfig::default(),
            general: GeneralConfig::default(),
        }
    }
}

impl PvpLingConfig {
    pub fn sanitize(&mut self) {
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.armor.sanitize();
        self.saturation.sanitize();
        self.effects.sanitize();
        self.general.sanitize();
    }

    pub fn from_json_lossy(bytes: &[u8]) -> Self {
        match serde_json::from_slice::<Self>(bytes) {
            Ok(mut cfg) => {
                cfg.sanitize();
                cfg
            }
            Err(err) => {
                log::warn!("PvPLing: invalid config JSON ({err}); falling back to defaults");
                Self::default()
            }
        }
    }

    pub fn to_json_pretty(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self).map_err(|e| e.to_string())
    }

    pub fn load_from_host(host: &dyn Host) -> Self {
        let path = host.config_dir().join(CONFIG_FILE_PATH);
        match fs::read(&path) {
            Ok(bytes) => Self::from_json_lossy(&bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => {
                log::warn!("PvPLing: failed reading {}: {err}", path.display());
                Self::default()
            }
        }
    }

    pub fn save_to_host(&self, host: &dyn Host) -> Result<(), String> {
        let path = host.config_dir().join(CONFIG_FILE_PATH);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = self.to_json_pretty()?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn reset_hud_positions(&mut self) {
        self.armor.position = HudPosition::default_armor();
        self.effects.position = HudPosition::default_effects();
    }

    /// Applies an external `SettingChangedEvent` from Starling's Options > Mods screen.
    pub fn apply_setting_value(&mut self, key: &str, value: SettingValue) -> bool {
        match (key, value) {
            (SET_ENABLED, SettingValue::Toggle(v)) => self.enabled = v,
            (SET_ARMOR_ENABLED, SettingValue::Toggle(v)) => self.armor.enabled = v,
            (SET_ARMOR_LAYOUT, SettingValue::Choice(idx)) => {
                self.armor.layout = if idx == 1 {
                    ArmorLayout::Horizontal
                } else {
                    ArmorLayout::Vertical
                };
            }
            (SET_ARMOR_HIDE_EMPTY, SettingValue::Toggle(v)) => self.armor.hide_empty_slots = v,
            (SET_ARMOR_SHOW_PERCENT, SettingValue::Toggle(v)) => self.armor.show_percent = v,
            (SET_ARMOR_SHOW_BAR, SettingValue::Toggle(v)) => self.armor.show_bar = v,
            (SET_ARMOR_LOW_THRESHOLD, SettingValue::Range(v)) => {
                self.armor.low_threshold_pct = (v as f32).clamp(1.0, 50.0);
            }
            (SET_SAT_ENABLED, SettingValue::Toggle(v)) => self.saturation.enabled = v,
            (SET_SAT_PREVIEW, SettingValue::Toggle(v)) => self.saturation.show_food_preview = v,
            (SET_SAT_EXHAUSTION, SettingValue::Toggle(v)) => {
                self.saturation.show_exhaustion_bar = v;
            }
            (SET_SAT_NUMERIC, SettingValue::Toggle(v)) => {
                self.saturation.show_numeric_saturation = v;
            }
            (SET_SAT_TOOLTIP, SettingValue::Toggle(v)) => self.saturation.show_item_tooltip = v,
            (SET_SAT_COLOR, SettingValue::Color(rgb)) => {
                self.saturation.highlight_rgb = rgb & 0x00FF_FFFF;
            }
            (SET_EFFECTS_ENABLED, SettingValue::Toggle(v)) => self.effects.enabled = v,
            (SET_EFFECTS_COMPACT, SettingValue::Toggle(v)) => self.effects.compact = v,
            (SET_EFFECTS_HIDE_VANILLA, SettingValue::Toggle(v)) => {
                self.effects.hide_vanilla_effects = v;
            }
            (SET_EFFECTS_SHOW_BAR, SettingValue::Toggle(v)) => {
                self.effects.show_progress_bar = v;
            }
            (SET_EFFECTS_SORT, SettingValue::Choice(idx)) => {
                if let Some(&mode) = EffectSortMode::ALL.get(idx) {
                    self.effects.sort_mode = mode;
                }
            }
            (SET_PAUSE_BTN, SettingValue::Toggle(v)) => self.general.show_pause_button = v,
            (SET_TITLE_BTN, SettingValue::Toggle(v)) => self.general.show_title_button = v,
            (SET_HUD_PILL, SettingValue::Toggle(v)) => self.general.show_hud_touch_pill = v,
            (SET_SAFE_MARGIN, SettingValue::Range(v)) => {
                self.general.safe_margin_px = (v as f32).clamp(0.0, 32.0);
            }
            _ => return false,
        }
        self.sanitize();
        true
    }

    /// Synchronizes `PvpLingConfig` values into Starling's owner-bound `SettingKey` store.
    pub fn sync_to_host_settings(
        &self,
        host: &mut dyn ClientHost,
        registered: &RegisteredSettings,
    ) {
        let mut put = |name: &str, val: SettingValue| {
            if let Some(&k) = registered.keys.get(name)
                && host.setting(k).ok() != Some(val)
            {
                let _ = host.set_setting(k, val);
            }
        };
        put(SET_ENABLED, SettingValue::Toggle(self.enabled));
        put(SET_ARMOR_ENABLED, SettingValue::Toggle(self.armor.enabled));
        put(
            SET_ARMOR_LAYOUT,
            SettingValue::Choice(match self.armor.layout {
                ArmorLayout::Vertical => 0,
                ArmorLayout::Horizontal => 1,
            }),
        );
        put(
            SET_ARMOR_HIDE_EMPTY,
            SettingValue::Toggle(self.armor.hide_empty_slots),
        );
        put(
            SET_ARMOR_SHOW_PERCENT,
            SettingValue::Toggle(self.armor.show_percent),
        );
        put(SET_ARMOR_SHOW_BAR, SettingValue::Toggle(self.armor.show_bar));
        put(
            SET_ARMOR_LOW_THRESHOLD,
            SettingValue::Range(f64::from(self.armor.low_threshold_pct.round())),
        );
        put(
            SET_SAT_ENABLED,
            SettingValue::Toggle(self.saturation.enabled),
        );
        put(
            SET_SAT_PREVIEW,
            SettingValue::Toggle(self.saturation.show_food_preview),
        );
        put(
            SET_SAT_EXHAUSTION,
            SettingValue::Toggle(self.saturation.show_exhaustion_bar),
        );
        put(
            SET_SAT_NUMERIC,
            SettingValue::Toggle(self.saturation.show_numeric_saturation),
        );
        put(
            SET_SAT_TOOLTIP,
            SettingValue::Toggle(self.saturation.show_item_tooltip),
        );
        put(
            SET_SAT_COLOR,
            SettingValue::Color(self.saturation.highlight_rgb & 0x00FF_FFFF),
        );
        put(
            SET_EFFECTS_ENABLED,
            SettingValue::Toggle(self.effects.enabled),
        );
        put(
            SET_EFFECTS_COMPACT,
            SettingValue::Toggle(self.effects.compact),
        );
        put(
            SET_EFFECTS_HIDE_VANILLA,
            SettingValue::Toggle(self.effects.hide_vanilla_effects),
        );
        put(
            SET_EFFECTS_SHOW_BAR,
            SettingValue::Toggle(self.effects.show_progress_bar),
        );
        let sort_idx = EffectSortMode::ALL
            .iter()
            .position(|&m| m == self.effects.sort_mode)
            .unwrap_or(0);
        put(SET_EFFECTS_SORT, SettingValue::Choice(sort_idx));
        put(
            SET_PAUSE_BTN,
            SettingValue::Toggle(self.general.show_pause_button),
        );
        put(
            SET_TITLE_BTN,
            SettingValue::Toggle(self.general.show_title_button),
        );
        put(
            SET_HUD_PILL,
            SettingValue::Toggle(self.general.show_hud_touch_pill),
        );
        put(
            SET_SAFE_MARGIN,
            SettingValue::Range(f64::from(self.general.safe_margin_px.round())),
        );
    }
}

/// Builds all `SettingSpec` descriptors registered during `Hooks::register`.
pub fn build_setting_specs() -> Vec<SettingSpec> {
    vec![
        SettingSpec::toggle(SET_ENABLED, "pvpling.setting.enabled", true)
            .tooltip("pvpling.setting.enabled.tooltip"),
        SettingSpec::toggle(SET_ARMOR_ENABLED, "pvpling.setting.armor.enabled", true)
            .tooltip("pvpling.setting.armor.enabled.tooltip"),
        SettingSpec::choice(
            SET_ARMOR_LAYOUT,
            "pvpling.setting.armor.layout",
            [
                "pvpling.setting.armor.layout.vertical",
                "pvpling.setting.armor.layout.horizontal",
            ],
            0,
        ),
        SettingSpec::toggle(SET_ARMOR_HIDE_EMPTY, "pvpling.setting.armor.hide_empty", true),
        SettingSpec::toggle(
            SET_ARMOR_SHOW_PERCENT,
            "pvpling.setting.armor.show_percent",
            false,
        ),
        SettingSpec::toggle(SET_ARMOR_SHOW_BAR, "pvpling.setting.armor.show_bar", true),
        SettingSpec::range(
            SET_ARMOR_LOW_THRESHOLD,
            "pvpling.setting.armor.low_threshold",
            1.0,
            50.0,
            1.0,
            15.0,
        ),
        SettingSpec::toggle(SET_SAT_ENABLED, "pvpling.setting.saturation.enabled", true)
            .tooltip("pvpling.setting.saturation.enabled.tooltip"),
        SettingSpec::toggle(
            SET_SAT_PREVIEW,
            "pvpling.setting.saturation.food_preview",
            true,
        ),
        SettingSpec::toggle(
            SET_SAT_EXHAUSTION,
            "pvpling.setting.saturation.exhaustion",
            true,
        ),
        SettingSpec::toggle(
            SET_SAT_NUMERIC,
            "pvpling.setting.saturation.numeric",
            false,
        ),
        SettingSpec::toggle(
            SET_SAT_TOOLTIP,
            "pvpling.setting.saturation.tooltip",
            true,
        ),
        SettingSpec::color(
            SET_SAT_COLOR,
            "pvpling.setting.saturation.color",
            COLOR_SATURATION_DEFAULT & 0x00FF_FFFF,
        ),
        SettingSpec::toggle(SET_EFFECTS_ENABLED, "pvpling.setting.effects.enabled", true)
            .tooltip("pvpling.setting.effects.enabled.tooltip"),
        SettingSpec::toggle(
            SET_EFFECTS_COMPACT,
            "pvpling.setting.effects.compact",
            false,
        ),
        SettingSpec::toggle(
            SET_EFFECTS_HIDE_VANILLA,
            "pvpling.setting.effects.hide_vanilla",
            true,
        ),
        SettingSpec::toggle(
            SET_EFFECTS_SHOW_BAR,
            "pvpling.setting.effects.show_bar",
            true,
        ),
        SettingSpec::choice(
            SET_EFFECTS_SORT,
            "pvpling.setting.effects.sort",
            [
                "pvpling.setting.effects.sort.duration_asc",
                "pvpling.setting.effects.sort.duration_desc",
                "pvpling.setting.effects.sort.category",
                "pvpling.setting.effects.sort.alphabetical",
                "pvpling.setting.effects.sort.vanilla",
            ],
            0,
        ),
        SettingSpec::toggle(
            SET_PAUSE_BTN,
            "pvpling.setting.general.pause_button",
            true,
        ),
        SettingSpec::toggle(
            SET_TITLE_BTN,
            "pvpling.setting.general.title_button",
            true,
        ),
        SettingSpec::toggle(SET_HUD_PILL, "pvpling.setting.general.hud_button", false),
        SettingSpec::range(
            SET_SAFE_MARGIN,
            "pvpling.setting.general.safe_margin",
            0.0,
            32.0,
            1.0,
            6.0,
        ),
    ]
}

/// Owner-bound `SettingKey` handles minted during `Hooks::register`.
#[derive(Clone, Default)]
pub struct RegisteredSettings {
    pub keys: HashMap<String, SettingKey>,
}

pub fn register_all_settings(registrar: &mut dyn Registrar) -> RegisteredSettings {
    if let Ok(default_bytes) = PvpLingConfig::default().to_json_pretty()
        && let Ok(default_text) = String::from_utf8(default_bytes)
    {
        let _ = registrar.register_config(
            ConfigSpec::new(ConfigKind::Client, default_text).file(CONFIG_FILE_PATH),
            None,
        );
    }

    let mut out = RegisteredSettings::default();
    for spec in build_setting_specs() {
        let key_name = spec.key.clone();
        let category = if key_name.starts_with("armor_") {
            "Armor HUD"
        } else if key_name.starts_with("saturation_") {
            "Saturation"
        } else if key_name.starts_with("effects_") {
            "Effects HUD"
        } else {
            "General"
        };
        if let Ok(handle) = registrar.register_setting(spec) {
            let _ = registrar.categorize_setting(&key_name, category);
            out.keys.insert(key_name, handle);
        }
    }
    out
}

// ----- Dedicated Touchscreen PvPLing Menu UI ---------------------------------

/// Primary sidebar sections in PvPLing's touchscreen menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuSection {
    #[default]
    Armor,
    Saturation,
    Effects,
    Accounts,
    General,
    About,
}

impl MenuSection {
    pub const SIDEBAR: [Self; 6] = [
        Self::Armor,
        Self::Saturation,
        Self::Effects,
        Self::Accounts,
        Self::General,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Armor => "Armor HUD",
            Self::Saturation => "Saturation",
            Self::Effects => "Effects HUD",
            Self::Accounts => "Accounts",
            Self::General => "General",
            Self::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SliderId {
    ArmorIconSize,
    ArmorSpacing,
    ArmorOpacity,
    ArmorLowThreshold,
    EffectsScale,
    EffectsOpacity,
    EffectsWarnSeconds,
    SafeMargin,
}

#[derive(Clone, Copy, Debug)]
enum ControlHit {
    SelectSection(MenuSection),
    OpenHudEditor,
    CloseMenu,
    Slider(SliderId, [f32; 4]),
    // Armor
    ToggleArmorEnabled,
    CycleArmorLayout,
    ToggleArmorHideEmpty,
    ToggleArmorNumbers,
    ToggleArmorPercent,
    ToggleArmorBar,
    ToggleArmorLowWarning,
    ResetArmorSection,
    // Saturation
    ToggleSatEnabled,
    ToggleSatPreview,
    ToggleSatExhaustion,
    ToggleSatNumeric,
    ToggleSatTooltip,
    SetSatColor(u32),
    ResetSatSection,
    // Effects
    ToggleEffectsEnabled,
    ToggleEffectsCompact,
    CycleEffectsLayout,
    CycleEffectsSort,
    ToggleEffectsHideVanilla,
    ToggleEffectsBar,
    ToggleEffectsLevelOne,
    ResetEffectsSection,
    // General
    ToggleMasterEnabled,
    TogglePauseBtn,
    ToggleTitleBtn,
    ToggleHudPill,
    ToggleSnap,
    ToggleOverlap,
    ToggleTextShadow,
    AskResetAll,
    ConfirmResetAll,
    CancelResetAll,
}

/// Outcome of user interaction inside `PvpLingMenuUi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    None,
    ConfigMutated,
    EnterHudEditor,
    CloseMenu,
}

/// Full touchscreen-ready PvPLing Settings & Account Switcher modal UI.
#[derive(Default)]
pub struct PvpLingMenuUi {
    pub section: MenuSection,
    pub scroll_y: f32,
    pub content_height: f32,
    pub viewport_height: f32,
    pub confirm_reset_all: bool,
    pub accounts_ui: AccountSwitcherUi,

    hits: Vec<([f32; 4], ControlHit)>,
    active_slider: Option<(SliderId, [f32; 4])>,
    touch_scroll: Option<TouchScrollGesture>,
    content_rect: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct TouchScrollGesture {
    start_pos: [f32; 2],
    start_scroll: f32,
    dragged: bool,
}

impl PvpLingMenuUi {
    pub fn on_open(&mut self, section: MenuSection, host: &dyn ClientHost) {
        self.section = section;
        self.scroll_y = 0.0;
        self.confirm_reset_all = false;
        self.active_slider = None;
        self.touch_scroll = None;
        self.accounts_ui.poll_host(host);
    }

    pub fn on_close(&mut self, host: &dyn ClientHost) {
        self.active_slider = None;
        self.touch_scroll = None;
        self.confirm_reset_all = false;
        self.accounts_ui.clear_focus(host);
        self.accounts_ui.scrub_secrets();
    }

    /// Corner shortcut button rectangle shown on the Pause and Title screens.
    pub fn shortcut_button_rect(_screen: [f32; 2], safe_margin: f32) -> [f32; 4] {
        let m = safe_margin.max(6.0);
        [m, m, 66.0, 22.0]
    }

    /// Optional floating HUD quick-open pill for pure-touchscreen gameplay without pausing.
    pub fn hud_touch_pill_rect(screen: [f32; 2], safe_margin: f32) -> [f32; 4] {
        let m = safe_margin.max(6.0);
        [((screen[0] - 48.0) * 0.5).round(), m, 48.0, 16.0]
    }

    pub fn modal_rect(screen: [f32; 2], safe_margin: f32) -> [f32; 4] {
        let m = safe_margin.max(6.0);
        let w = (screen[0] - m * 2.0).clamp(240.0, 420.0);
        let h = (screen[1] - m * 2.0).clamp(170.0, 256.0);
        let x = ((screen[0] - w) * 0.5).round();
        let y = ((screen[1] - h) * 0.5).round();
        [x, y, w, h]
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        self.scroll_y = (self.scroll_y - delta_y * 18.0).clamp(0.0, max_scroll);
    }

    pub fn handle_key_press(
        &mut self,
        key: &str,
        modifiers: u32,
        host: &dyn ClientHost,
    ) -> MenuEvent {
        if self.section == MenuSection::Accounts
            && self.accounts_ui.has_focused_input()
            && self.accounts_ui.handle_key_press(key, modifiers, host)
        {
            return MenuEvent::None;
        }
        if key == "key.keyboard.escape" {
            return MenuEvent::CloseMenu;
        }
        MenuEvent::None
    }

    pub fn handle_char(&mut self, ch: char, host: &dyn ClientHost) -> bool {
        self.section == MenuSection::Accounts && self.accounts_ui.handle_char(ch, host)
    }

    pub fn handle_pointer_down(
        &mut self,
        pos: [f32; 2],
        button: i32,
        modifiers: u32,
        host: &dyn ClientHost,
        cfg: &mut PvpLingConfig,
    ) -> MenuEvent {
        if button != 0 {
            return MenuEvent::None;
        }
        // Let Account `Widgets` (`TextField`s) claim focus / caret placement first
        if self.section == MenuSection::Accounts
            && rect_contains(self.content_rect, pos)
            && self
                .accounts_ui
                .handle_mouse_pressed(host, pos, button, modifiers)
        {
            return MenuEvent::None;
        }

        // Immediate slider engagement on press for responsive touch adjustment
        for &(rect, hit) in &self.hits {
            if let ControlHit::Slider(id, track) = hit
                && rect_contains(rect, pos)
            {
                self.active_slider = Some((id, track));
                apply_slider_pos(cfg, id, track, pos[0]);
                return MenuEvent::ConfigMutated;
            }
        }
        if rect_contains(self.content_rect, pos) {
            self.touch_scroll = Some(TouchScrollGesture {
                start_pos: pos,
                start_scroll: self.scroll_y,
                dragged: false,
            });
        }
        MenuEvent::None
    }

    pub fn handle_pointer_drag(
        &mut self,
        pos: [f32; 2],
        button: i32,
        host: &dyn ClientHost,
        cfg: &mut PvpLingConfig,
    ) -> MenuEvent {
        if self.section == MenuSection::Accounts
            && self.accounts_ui.handle_mouse_dragged(host, pos, button)
        {
            return MenuEvent::None;
        }
        if let Some((id, track)) = self.active_slider {
            apply_slider_pos(cfg, id, track, pos[0]);
            return MenuEvent::ConfigMutated;
        }
        if let Some(ref mut gesture) = self.touch_scroll {
            let dy = pos[1] - gesture.start_pos[1];
            if dy.abs() > 5.0 {
                gesture.dragged = true;
            }
            if gesture.dragged {
                let max_scroll = (self.content_height - self.viewport_height).max(0.0);
                self.scroll_y = (gesture.start_scroll - dy).clamp(0.0, max_scroll);
            }
        }
        MenuEvent::None
    }

    pub fn handle_pointer_up(
        &mut self,
        pos: [f32; 2],
        button: i32,
        host: &dyn ClientHost,
        cfg: &mut PvpLingConfig,
    ) -> MenuEvent {
        self.accounts_ui.handle_mouse_released(button);
        if button != 0 {
            return MenuEvent::None;
        }
        if self.active_slider.take().is_some() {
            return MenuEvent::ConfigMutated;
        }
        let was_scroll_drag = self.touch_scroll.take().is_some_and(|g| g.dragged);
        if was_scroll_drag {
            return MenuEvent::None;
        }

        let mut matched = None;
        for &(rect, hit) in &self.hits {
            if rect_contains(rect, pos) {
                matched = Some(hit);
                break;
            }
        }

        if let Some(hit) = matched {
            return self.apply_hit(hit, host, cfg);
        }

        if self.section == MenuSection::Accounts
            && rect_contains(self.content_rect, pos)
            && self.accounts_ui.handle_click(pos, host, &mut cfg.accounts)
        {
            return MenuEvent::ConfigMutated;
        }

        MenuEvent::None
    }

    fn apply_hit(
        &mut self,
        hit: ControlHit,
        host: &dyn ClientHost,
        cfg: &mut PvpLingConfig,
    ) -> MenuEvent {
        match hit {
            ControlHit::SelectSection(sec) => {
                if self.section == MenuSection::Accounts && sec != MenuSection::Accounts {
                    self.accounts_ui.clear_focus(host);
                    self.accounts_ui.scrub_secrets();
                }
                self.section = sec;
                self.scroll_y = 0.0;
                self.confirm_reset_all = false;
                if sec == MenuSection::Accounts {
                    self.accounts_ui.poll_host(host);
                }
                MenuEvent::None
            }
            ControlHit::OpenHudEditor => MenuEvent::EnterHudEditor,
            ControlHit::CloseMenu => MenuEvent::CloseMenu,
            ControlHit::Slider(_, _) => MenuEvent::None,
            ControlHit::ToggleArmorEnabled => {
                cfg.armor.enabled = !cfg.armor.enabled;
                MenuEvent::ConfigMutated
            }
            ControlHit::CycleArmorLayout => {
                cfg.armor.layout = cfg.armor.layout.next();
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleArmorHideEmpty => {
                cfg.armor.hide_empty_slots = !cfg.armor.hide_empty_slots;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleArmorNumbers => {
                cfg.armor.show_numbers = !cfg.armor.show_numbers;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleArmorPercent => {
                cfg.armor.show_percent = !cfg.armor.show_percent;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleArmorBar => {
                cfg.armor.show_bar = !cfg.armor.show_bar;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleArmorLowWarning => {
                cfg.armor.low_durability_warning = !cfg.armor.low_durability_warning;
                MenuEvent::ConfigMutated
            }
            ControlHit::ResetArmorSection => {
                let pos = cfg.armor.position;
                cfg.armor = ArmorConfig {
                    position: pos,
                    ..ArmorConfig::default()
                };
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSatEnabled => {
                cfg.saturation.enabled = !cfg.saturation.enabled;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSatPreview => {
                cfg.saturation.show_food_preview = !cfg.saturation.show_food_preview;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSatExhaustion => {
                cfg.saturation.show_exhaustion_bar = !cfg.saturation.show_exhaustion_bar;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSatNumeric => {
                cfg.saturation.show_numeric_saturation = !cfg.saturation.show_numeric_saturation;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSatTooltip => {
                cfg.saturation.show_item_tooltip = !cfg.saturation.show_item_tooltip;
                MenuEvent::ConfigMutated
            }
            ControlHit::SetSatColor(rgb) => {
                cfg.saturation.highlight_rgb = rgb & 0x00FF_FFFF;
                MenuEvent::ConfigMutated
            }
            ControlHit::ResetSatSection => {
                cfg.saturation = SaturationConfig::default();
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleEffectsEnabled => {
                cfg.effects.enabled = !cfg.effects.enabled;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleEffectsCompact => {
                cfg.effects.compact = !cfg.effects.compact;
                MenuEvent::ConfigMutated
            }
            ControlHit::CycleEffectsLayout => {
                cfg.effects.layout = cfg.effects.layout.next();
                MenuEvent::ConfigMutated
            }
            ControlHit::CycleEffectsSort => {
                cfg.effects.sort_mode = cfg.effects.sort_mode.next();
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleEffectsHideVanilla => {
                cfg.effects.hide_vanilla_effects = !cfg.effects.hide_vanilla_effects;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleEffectsBar => {
                cfg.effects.show_progress_bar = !cfg.effects.show_progress_bar;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleEffectsLevelOne => {
                cfg.effects.show_level_one = !cfg.effects.show_level_one;
                MenuEvent::ConfigMutated
            }
            ControlHit::ResetEffectsSection => {
                let pos = cfg.effects.position;
                cfg.effects = EffectsConfig {
                    position: pos,
                    ..EffectsConfig::default()
                };
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleMasterEnabled => {
                cfg.enabled = !cfg.enabled;
                MenuEvent::ConfigMutated
            }
            ControlHit::TogglePauseBtn => {
                cfg.general.show_pause_button = !cfg.general.show_pause_button;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleTitleBtn => {
                cfg.general.show_title_button = !cfg.general.show_title_button;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleHudPill => {
                cfg.general.show_hud_touch_pill = !cfg.general.show_hud_touch_pill;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleSnap => {
                cfg.general.snap_to_grid = !cfg.general.snap_to_grid;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleOverlap => {
                cfg.general.prevent_overlap = !cfg.general.prevent_overlap;
                MenuEvent::ConfigMutated
            }
            ControlHit::ToggleTextShadow => {
                cfg.general.text_shadow = !cfg.general.text_shadow;
                MenuEvent::ConfigMutated
            }
            ControlHit::AskResetAll => {
                self.confirm_reset_all = true;
                MenuEvent::None
            }
            ControlHit::ConfirmResetAll => {
                *cfg = PvpLingConfig::default();
                self.confirm_reset_all = false;
                MenuEvent::ConfigMutated
            }
            ControlHit::CancelResetAll => {
                self.confirm_reset_all = false;
                MenuEvent::None
            }
        }
    }

    /// Renders the full PvPLing Settings & Account Switcher window.
    pub fn render(
        &mut self,
        draw: &mut dyn DrawContext,
        host: &dyn ClientHost,
        screen: [f32; 2],
        mouse: [f32; 2],
        cfg: &PvpLingConfig,
    ) {
        self.hits.clear();
        draw.fill([0.0, 0.0, screen[0], screen[1]], 0x9906_0911);

        let modal = Self::modal_rect(screen, cfg.general.safe_margin_px);
        let [mx, my, mw, mh] = modal;
        draw_panel(draw, modal, with_opacity(PANEL_BG_RGB, 0.96), BORDER_SUBTLE);

        // Top Header Bar (26 px)
        let header_h = 26.0;
        draw.fill([mx + 1.0, my + 1.0, mw - 2.0, header_h], 0xCC11_1827);
        draw.fill([mx + 1.0, my + header_h, mw - 2.0, 1.0], BORDER_SUBTLE);

        draw.text("PvPLing", [mx + 10.0, my + 9.0], ACCENT_CYAN, true);
        let ver_str = format!("v{MOD_VERSION} • Starling 26.3");
        draw.text(
            &ver_str,
            [mx + 14.0 + draw.text_width("PvPLing"), my + 9.0],
            TEXT_DIM,
            false,
        );

        let editor_btn = [mx + mw - 122.0, my + 4.0, 66.0, 19.0];
        draw_pill_button(
            draw,
            editor_btn,
            "HUD Editor",
            true,
            false,
            rect_contains(editor_btn, mouse),
            false,
        );
        self.hits.push((editor_btn, ControlHit::OpenHudEditor));

        let close_btn = [mx + mw - 52.0, my + 4.0, 44.0, 19.0];
        draw_pill_button(
            draw,
            close_btn,
            "Close",
            true,
            false,
            rect_contains(close_btn, mouse),
            false,
        );
        self.hits.push((close_btn, ControlHit::CloseMenu));

        // Left Sidebar (88 px)
        let sidebar_w = 88.0;
        let body_y = my + header_h + 1.0;
        let body_h = mh - header_h - 2.0;
        draw.fill([mx + 1.0, body_y, sidebar_w, body_h], 0xAA0B_0F19);
        draw.fill([mx + sidebar_w, body_y, 1.0, body_h], BORDER_SUBTLE);

        let mut sy = body_y + 6.0;
        for sec in MenuSection::SIDEBAR {
            let btn_rect = [mx + 5.0, sy, sidebar_w - 9.0, 22.0];
            let selected = self.section == sec;
            draw_pill_button(
                draw,
                btn_rect,
                sec.label(),
                true,
                selected,
                rect_contains(btn_rect, mouse),
                false,
            );
            self.hits.push((btn_rect, ControlHit::SelectSection(sec)));
            sy += 25.0;
        }

        // Scrollable Right Content Area
        let content_x = mx + sidebar_w + 8.0;
        let content_w = (mw - sidebar_w - 16.0).max(100.0);
        let content_area = [content_x, body_y + 6.0, content_w, (body_h - 12.0).max(40.0)];
        self.content_rect = content_area;
        self.viewport_height = content_area[3];

        let total_h = match self.section {
            MenuSection::Armor => self.render_armor_tab(draw, content_area, mouse, cfg),
            MenuSection::Saturation => self.render_saturation_tab(draw, content_area, mouse, cfg),
            MenuSection::Effects => self.render_effects_tab(draw, content_area, mouse, cfg),
            MenuSection::Accounts => self.accounts_ui.render(
                draw,
                host,
                content_area,
                self.scroll_y,
                mouse,
                &cfg.accounts,
            ),
            MenuSection::General => self.render_general_tab(draw, content_area, mouse, cfg),
            MenuSection::About => self.render_about_tab(draw, host, content_area, cfg),
        };

        self.content_height = total_h;
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);

        if max_scroll > 1.0 {
            let track_x = mx + mw - 4.0;
            let track_y = content_area[1];
            let track_h = content_area[3];
            draw.fill([track_x, track_y, 2.0, track_h], 0x442A_364F);
            let thumb_h =
                ((self.viewport_height / self.content_height) * track_h).clamp(14.0, track_h);
            let thumb_y = track_y + (self.scroll_y / max_scroll) * (track_h - thumb_h);
            draw.fill([track_x, thumb_y, 2.0, thumb_h], ACCENT_CYAN);
        }
    }

    fn row_visible(area: [f32; 4], y: f32, h: f32) -> bool {
        y >= area[1] - 2.0 && y + h <= area[1] + area[3] + 2.0
    }

    fn render_armor_tab(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        mouse: [f32; 2],
        cfg: &PvpLingConfig,
    ) -> f32 {
        let mut y = area[1] - self.scroll_y;
        let a = &cfg.armor;

        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Enable Armor HUD",
            a.enabled,
            ControlHit::ToggleArmorEnabled,
        );
        y = self.row_choice(
            draw,
            area,
            y,
            mouse,
            "Orientation",
            a.layout.label(),
            ControlHit::CycleArmorLayout,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Hide Empty Armor Slots",
            a.hide_empty_slots,
            ControlHit::ToggleArmorHideEmpty,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Remaining Durability",
            a.show_numbers,
            ControlHit::ToggleArmorNumbers,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Percentage (%)",
            a.show_percent,
            ControlHit::ToggleArmorPercent,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Durability Bar",
            a.show_bar,
            ControlHit::ToggleArmorBar,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Low-Durability Warning Pulse",
            a.low_durability_warning,
            ControlHit::ToggleArmorLowWarning,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Warning Threshold",
            (a.low_threshold_pct - 1.0) / 49.0,
            &format!("{:.0}%", a.low_threshold_pct),
            SliderId::ArmorLowThreshold,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Icon Scale",
            (a.icon_size - 12.0) / 16.0,
            &format!("{:.0} px", a.icon_size),
            SliderId::ArmorIconSize,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Slot Spacing",
            a.spacing / 12.0,
            &format!("{:.0} px", a.spacing),
            SliderId::ArmorSpacing,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Background Opacity",
            a.background_opacity,
            &format!("{:.0}%", a.background_opacity * 100.0),
            SliderId::ArmorOpacity,
        );
        y = self.row_action_buttons(
            draw,
            area,
            y,
            mouse,
            ("Position in HUD Editor", ControlHit::OpenHudEditor, false),
            Some(("Reset Armor Defaults", ControlHit::ResetArmorSection, false)),
        );

        y - (area[1] - self.scroll_y)
    }

    fn render_saturation_tab(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        mouse: [f32; 2],
        cfg: &PvpLingConfig,
    ) -> f32 {
        let mut y = area[1] - self.scroll_y;
        let s = &cfg.saturation;

        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Enable Saturation Highlighter",
            s.enabled,
            ControlHit::ToggleSatEnabled,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Held Food Restoration Preview",
            s.show_food_preview,
            ControlHit::ToggleSatPreview,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Exhaustion Underlay",
            s.show_exhaustion_bar,
            ControlHit::ToggleSatExhaustion,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Numerical Saturation Readout",
            s.show_numeric_saturation,
            ControlHit::ToggleSatNumeric,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Food Values in Tooltips",
            s.show_item_tooltip,
            ControlHit::ToggleSatTooltip,
        );

        if Self::row_visible(area, y, 32.0) {
            let row_rect = [area[0], y, area[2], 32.0];
            draw_panel(draw, row_rect, with_opacity(CARD_BG_RGB, 0.80), BORDER_SUBTLE);
            draw.text(
                "Highlight Color",
                [area[0] + 8.0, y + 12.0],
                TEXT_PRIMARY,
                false,
            );
            let swatch_w = 24.0;
            let gap = 4.0;
            let total_sw = SATURATION_COLOR_PRESETS.len() as f32 * swatch_w
                + (SATURATION_COLOR_PRESETS.len() - 1) as f32 * gap;
            let mut sx = area[0] + area[2] - total_sw - 6.0;
            for &(rgb, _name) in SATURATION_COLOR_PRESETS {
                let sr = [sx, y + 7.0, swatch_w, 18.0];
                let selected = (s.highlight_rgb & 0x00FF_FFFF) == rgb;
                let border = if selected {
                    0xFFFF_FFFF
                } else if rect_contains(sr, mouse) {
                    ACCENT_CYAN
                } else {
                    BORDER_SUBTLE
                };
                draw_panel(draw, sr, 0xFF00_0000 | rgb, border);
                self.hits.push((sr, ControlHit::SetSatColor(rgb)));
                sx += swatch_w + gap;
            }
        }
        y += 36.0;

        y = self.row_action_buttons(
            draw,
            area,
            y,
            mouse,
            ("Reset Saturation Defaults", ControlHit::ResetSatSection, false),
            None,
        );

        y - (area[1] - self.scroll_y)
    }

    fn render_effects_tab(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        mouse: [f32; 2],
        cfg: &PvpLingConfig,
    ) -> f32 {
        let mut y = area[1] - self.scroll_y;
        let e = &cfg.effects;

        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Enable Effects HUD",
            e.enabled,
            ControlHit::ToggleEffectsEnabled,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Compact Mode (Icon + Timer)",
            e.compact,
            ControlHit::ToggleEffectsCompact,
        );
        y = self.row_choice(
            draw,
            area,
            y,
            mouse,
            "Orientation",
            e.layout.label(),
            ControlHit::CycleEffectsLayout,
        );
        y = self.row_choice(
            draw,
            area,
            y,
            mouse,
            "Sort Order",
            e.sort_mode.label(),
            ControlHit::CycleEffectsSort,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Hide Vanilla Effect Icons",
            e.hide_vanilla_effects,
            ControlHit::ToggleEffectsHideVanilla,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Remaining Duration Bar",
            e.show_progress_bar,
            ControlHit::ToggleEffectsBar,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Show Amplifier 'I' for Level 1",
            e.show_level_one,
            ControlHit::ToggleEffectsLevelOne,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Expiration Warning",
            (e.warning_seconds.saturating_sub(1)) as f32 / 59.0,
            &format!("{}s", e.warning_seconds),
            SliderId::EffectsWarnSeconds,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "HUD Scale",
            (e.scale - 0.75) / 0.75,
            &format!("{:.0}%", e.scale * 100.0),
            SliderId::EffectsScale,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Background Opacity",
            e.background_opacity,
            &format!("{:.0}%", e.background_opacity * 100.0),
            SliderId::EffectsOpacity,
        );
        y = self.row_action_buttons(
            draw,
            area,
            y,
            mouse,
            ("Position in HUD Editor", ControlHit::OpenHudEditor, false),
            Some(("Reset Effects Defaults", ControlHit::ResetEffectsSection, false)),
        );

        y - (area[1] - self.scroll_y)
    }

    fn render_general_tab(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        mouse: [f32; 2],
        cfg: &PvpLingConfig,
    ) -> f32 {
        let mut y = area[1] - self.scroll_y;
        let g = &cfg.general;

        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Master Enable PvPLing",
            cfg.enabled,
            ControlHit::ToggleMasterEnabled,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Pause Screen 'PvPLing' Button",
            g.show_pause_button,
            ControlHit::TogglePauseBtn,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Title Screen 'PvPLing' Button",
            g.show_title_button,
            ControlHit::ToggleTitleBtn,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "In-Game Touch Menu Pill",
            g.show_hud_touch_pill,
            ControlHit::ToggleHudPill,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "HUD Editor Edge/Center Snap",
            g.snap_to_grid,
            ControlHit::ToggleSnap,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Prevent HUD Element Overlap",
            g.prevent_overlap,
            ControlHit::ToggleOverlap,
        );
        y = self.row_toggle(
            draw,
            area,
            y,
            mouse,
            "Crisp HUD Text Drop-Shadow",
            g.text_shadow,
            ControlHit::ToggleTextShadow,
        );
        y = self.row_slider(
            draw,
            area,
            y,
            mouse,
            "Android Safe-Area Margin",
            g.safe_margin_px / 32.0,
            &format!("{:.0} px", g.safe_margin_px),
            SliderId::SafeMargin,
        );

        if self.confirm_reset_all {
            y = self.row_action_buttons(
                draw,
                area,
                y,
                mouse,
                ("Confirm Reset Everything", ControlHit::ConfirmResetAll, true),
                Some(("Cancel", ControlHit::CancelResetAll, false)),
            );
        } else {
            y = self.row_action_buttons(
                draw,
                area,
                y,
                mouse,
                ("Reset All PvPLing Settings", ControlHit::AskResetAll, true),
                None,
            );
        }

        y - (area[1] - self.scroll_y)
    }

    fn render_about_tab(
        &mut self,
        draw: &mut dyn DrawContext,
        host: &dyn ClientHost,
        area: [f32; 4],
        cfg: &PvpLingConfig,
    ) -> f32 {
        let mut y = area[1] - self.scroll_y;
        if Self::row_visible(area, y, 132.0) {
            let card = [area[0], y, area[2], 132.0];
            draw_panel(draw, card, with_opacity(CARD_BG_RGB, 0.86), BORDER_SUBTLE);

            draw.text(
                &format!("PvPLing v{MOD_VERSION} — Lightweight Android PvP Utility Mod"),
                [area[0] + 8.0, y + 8.0],
                ACCENT_CYAN,
                true,
            );
            draw.text(
                "Target: Starling Client (Horizon Engine • Minecraft Java Edition 26.3 • mod_api 0.2)",
                [area[0] + 8.0, y + 22.0],
                TEXT_PRIMARY,
                false,
            );

            let stats = host.client_session().client_frame_stats();
            let ping = host.client_session().client_latency();
            let gui_scale = host.gui_scale();
            let [sw, sh] = draw.size();
            let perf_line = match (stats, ping) {
                (Some(st), Some(ms)) => {
                    let frame_ms = st.frame_time_ns.unwrap_or(0) as f64 / 1_000_000.0;
                    format!("Live Telemetry: {} FPS ({frame_ms:.1} ms) • Ping: {ms} ms", st.fps)
                }
                (Some(st), None) => {
                    let frame_ms = st.frame_time_ns.unwrap_or(0) as f64 / 1_000_000.0;
                    format!("Live Telemetry: {} FPS ({frame_ms:.1} ms)", st.fps)
                }
                _ => "Live Telemetry: Standby".to_owned(),
            };
            draw.text(&perf_line, [area[0] + 8.0, y + 38.0], COLOR_BENEFICIAL, false);
            draw.text(
                &format!(
                    "Viewport: {:.0}×{:.0} GUI px (Scale: {})",
                    sw,
                    sh,
                    gui_scale.map_or_else(|| "Auto".to_owned(), |s| format!("{s}x"))
                ),
                [area[0] + 8.0, y + 51.0],
                TEXT_MUTED,
                false,
            );

            let active_count = [
                cfg.armor.enabled,
                cfg.saturation.enabled,
                cfg.effects.enabled,
            ]
            .into_iter()
            .filter(|b| *b)
            .count();
            draw.text(
                &format!(
                    "Modules Enabled: {active_count}/3 HUD Overlays + Touchscreen HUD Editor + Account Switcher"
                ),
                [area[0] + 8.0, y + 66.0],
                TEXT_MUTED,
                false,
            );
            draw.text(
                "Data Integrity: Exact item durability, PlayerFood saturation & LivingRef effect timers.",
                [area[0] + 8.0, y + 82.0],
                TEXT_DIM,
                false,
            );
            draw.text(
                "Security: Zero token/password storage; Android Keystore SealedStore remains authoritative.",
                [area[0] + 8.0, y + 95.0],
                TEXT_DIM,
                false,
            );
            draw.text(
                "License: MIT • Pure client-side cosmetic/UI utility (zero combat or movement cheats).",
                [area[0] + 8.0, y + 108.0],
                TEXT_DIM,
                false,
            );
        }
        y += 138.0;
        let _ = (FONT_HEIGHT, COLOR_DANGER);
        y - (area[1] - self.scroll_y)
    }

    // ----- Reusable Touch-Sized Control Rows (25–26 px height) ---------------

    #[allow(clippy::too_many_arguments)]
    fn row_toggle(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        y: f32,
        mouse: [f32; 2],
        label: &str,
        value: bool,
        hit: ControlHit,
    ) -> f32 {
        if Self::row_visible(area, y, 25.0) {
            let row = [area[0], y, area[2], 25.0];
            let hovered = rect_contains(row, mouse);
            draw_panel(draw, row, with_opacity(CARD_BG_RGB, 0.80), BORDER_SUBTLE);
            draw.text(label, [area[0] + 8.0, y + 8.0], TEXT_PRIMARY, false);
            let sw = [area[0] + area[2] - 46.0, y + 4.0, 38.0, 17.0];
            draw_toggle_switch(draw, sw, value, hovered);
            self.hits.push((row, hit));
        }
        y + 28.0
    }

    #[allow(clippy::too_many_arguments)]
    fn row_choice(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        y: f32,
        mouse: [f32; 2],
        label: &str,
        current_label: &str,
        hit: ControlHit,
    ) -> f32 {
        if Self::row_visible(area, y, 25.0) {
            let row = [area[0], y, area[2], 25.0];
            draw_panel(draw, row, with_opacity(CARD_BG_RGB, 0.80), BORDER_SUBTLE);
            draw.text(label, [area[0] + 8.0, y + 8.0], TEXT_PRIMARY, false);
            let btn = [area[0] + area[2] - 102.0, y + 3.0, 94.0, 19.0];
            draw_pill_button(
                draw,
                btn,
                current_label,
                true,
                true,
                rect_contains(btn, mouse),
                false,
            );
            self.hits.push((btn, hit));
        }
        y + 28.0
    }

    #[allow(clippy::too_many_arguments)]
    fn row_slider(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        y: f32,
        mouse: [f32; 2],
        label: &str,
        ratio: f32,
        value_text: &str,
        id: SliderId,
    ) -> f32 {
        if Self::row_visible(area, y, 26.0) {
            let row = [area[0], y, area[2], 26.0];
            draw_panel(draw, row, with_opacity(CARD_BG_RGB, 0.80), BORDER_SUBTLE);
            draw.text(label, [area[0] + 8.0, y + 9.0], TEXT_PRIMARY, false);
            let track = [area[0] + area[2] - 110.0, y + 4.0, 102.0, 18.0];
            draw_slider(
                draw,
                track,
                ratio,
                value_text,
                rect_contains(track, mouse) || self.active_slider.is_some_and(|(sid, _)| sid == id),
            );
            self.hits.push((track, ControlHit::Slider(id, track)));
        }
        y + 29.0
    }

    fn row_action_buttons(
        &mut self,
        draw: &mut dyn DrawContext,
        area: [f32; 4],
        y: f32,
        mouse: [f32; 2],
        left: (&str, ControlHit, bool),
        right: Option<(&str, ControlHit, bool)>,
    ) -> f32 {
        let y_top = y + 2.0;
        if Self::row_visible(area, y_top, 22.0) {
            match right {
                Some((r_lbl, r_hit, r_danger)) => {
                    let w = ((area[2] - 6.0) * 0.5).floor();
                    let lr = [area[0], y_top, w, 22.0];
                    let rr = [area[0] + w + 6.0, y_top, w, 22.0];
                    draw_pill_button(
                        draw,
                        lr,
                        left.0,
                        true,
                        false,
                        rect_contains(lr, mouse),
                        left.2,
                    );
                    draw_pill_button(
                        draw,
                        rr,
                        r_lbl,
                        true,
                        false,
                        rect_contains(rr, mouse),
                        r_danger,
                    );
                    self.hits.push((lr, left.1));
                    self.hits.push((rr, r_hit));
                }
                None => {
                    let lr = [area[0], y_top, area[2], 22.0];
                    draw_pill_button(
                        draw,
                        lr,
                        left.0,
                        true,
                        false,
                        rect_contains(lr, mouse),
                        left.2,
                    );
                    self.hits.push((lr, left.1));
                }
            }
        }
        y + 28.0
    }
}

fn apply_slider_pos(cfg: &mut PvpLingConfig, id: SliderId, track: [f32; 4], pointer_x: f32) {
    let ratio = ((pointer_x - track[0]) / track[2].max(1.0)).clamp(0.0, 1.0);
    match id {
        SliderId::ArmorIconSize => {
            cfg.armor.icon_size = (12.0 + ratio * 16.0).round();
        }
        SliderId::ArmorSpacing => {
            cfg.armor.spacing = (ratio * 12.0).round();
        }
        SliderId::ArmorOpacity => {
            cfg.armor.background_opacity = (ratio * 20.0).round() / 20.0;
        }
        SliderId::ArmorLowThreshold => {
            cfg.armor.low_threshold_pct = (1.0 + ratio * 49.0).round();
        }
        SliderId::EffectsScale => {
            cfg.effects.scale = ((0.75 + ratio * 0.75) * 20.0).round() / 20.0;
        }
        SliderId::EffectsOpacity => {
            cfg.effects.background_opacity = (ratio * 20.0).round() / 20.0;
        }
        SliderId::EffectsWarnSeconds => {
            cfg.effects.warning_seconds = (1.0 + ratio * 59.0).round() as u32;
        }
        SliderId::SafeMargin => {
            cfg.general.safe_margin_px = (ratio * 32.0).round();
        }
    }
    cfg.sanitize();
}
