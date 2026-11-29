//! **PvPLing** (`pvpling`) — Lightweight Android PvP utility mod for **Starling**
//! (Sunrise native Rust client • Minecraft: Java Edition 26.3 • `sunrise-mod-api` v0.2).
//!
//! Modules:
//! - [`armor`] — Equipped Armor HUD with real item icons, exact durability & low-armor warnings.
//! - [`saturation`] — Hunger Saturation Highlighter, exhaustion underlay & held-food preview.
//! - [`effects`] — Active Effects HUD with real sprites, Roman amplifiers, categories & sorting.
//! - [`accounts`] — In-Game Account Switcher bridged safely to `sunrise_client::accounts`.
//! - [`hud`] — Multi-resolution anchor positioning, safe-area clamping & touchscreen HUD Editor.
//! - [`settings`] — Persistent JSON configuration, `SettingSpec` sync & touchscreen Settings Menu.

pub mod accounts;
pub mod armor;
pub mod effects;
pub mod hud;
pub mod saturation;
pub mod settings;
pub mod theme;

use crate::armor::{
    ArmorSlotView, build_editor_preview_armor, collect_live_armor, measure_armor_hud,
    render_armor_hud,
};
use crate::effects::{
    EffectEntryView, EffectsRuntimeCache, build_editor_preview_effects, measure_effects_hud,
    render_effects_hud,
};
use crate::hud::{
    ActiveDrag, EditorAction, HudEditorState, HudElementId, HudPosition, prevent_overlap,
    snap_rect,
};
use crate::saturation::{HeldFoodCache, append_food_tooltip, render_saturation_overlay};
use crate::settings::{
    MenuEvent, MenuSection, PvpLingConfig, PvpLingMenuUi, RegisteredSettings,
    register_all_settings,
};
use crate::theme::{draw_pill_button, rect_contains};

use mod_api::{
    ClientHost, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent, ClientSetupContext,
    ClientSetupEvent, ClientStoppingEvent, ClientTickPreEvent, ConfigScreenFactory, DrawContext,
    Flow, GuiLayerPlacement, GuiLayerPreEvent, Hooks, Host, HudMode, ItemTooltipEvent,
    KeyConflictContext, KeyRegistration, LivingRef, ModKeyMappingRef, RegisterGuiLayersEvent,
    Registrar, RegistrationContext, RenderGuiPostEvent, ScreenCharTypedPreEvent,
    ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    SettingChangedEvent, WindowResizeEvent,
};
use std::sync::{Arc, Mutex};

pub const MOD_ID: &str = "pvpling";
pub const KEY_OPEN_MENU: &str = "open_menu";
pub const KEY_HUD_EDITOR: &str = "hud_editor";
pub const KEY_ACCOUNTS: &str = "accounts";

pub const LAYER_SATURATION: &str = "pvpling:saturation";
pub const LAYER_ARMOR: &str = "pvpling:armor";
pub const LAYER_EFFECTS: &str = "pvpling:effects";
const VANILLA_FOOD_LAYER: &str = "minecraft:food_level";
const VANILLA_EFFECTS_LAYER: &str = "minecraft:effects";

/// Active interactive modal mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayMode {
    #[default]
    Closed,
    Menu,
    HudEditor,
}

#[derive(Default)]
struct RuntimeState {
    initialized: bool,
    host_settings_synced: bool,
    registered_settings: RegisteredSettings,
    key_open_menu: Option<ModKeyMappingRef>,
    key_hud_editor: Option<ModKeyMappingRef>,
    key_accounts: Option<ModKeyMappingRef>,

    config: PvpLingConfig,
    config_dirty: bool,
    last_save_ms: u64,

    overlay: OverlayMode,
    /// Tracks whether the overlay was opened via `host.mod_screen_open("pvpling")` (`true`)
    /// or over an existing vanilla screen such as `paused` / `title` (`false`).
    opened_via_mod_screen: bool,
    /// Deferred request to close `mod_screen` on the next mutable `client_tick_pre`.
    pending_mod_screen_close: bool,
    last_bridge_poll_ms: u64,

    /// Cached live Armor HUD bounding box on the current frame for cross-layer overlap prevention.
    frame_armor_rect: Option<[f32; 4]>,

    food_cache: HeldFoodCache,
    effects_cache: EffectsRuntimeCache,
    menu_ui: PvpLingMenuUi,
    editor_ui: HudEditorState,
}

impl RuntimeState {
    fn ensure_loaded(&mut self, host: &dyn ClientHost) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.config = PvpLingConfig::load_from_host(host);
        self.menu_ui.accounts_ui.poll_host(host);
    }

    fn ensure_loaded_mut(&mut self, host: &mut dyn ClientHost) {
        self.ensure_loaded(host);
        if !self.host_settings_synced {
            self.host_settings_synced = true;
            let regs = self.registered_settings.clone();
            self.config.sync_to_host_settings(host, &regs);
        }
        if self.key_open_menu.is_none() {
            self.key_open_menu = host.mod_key_mapping(MOD_ID, KEY_OPEN_MENU).ok();
        }
        if self.key_hud_editor.is_none() {
            self.key_hud_editor = host.mod_key_mapping(MOD_ID, KEY_HUD_EDITOR).ok();
        }
        if self.key_accounts.is_none() {
            self.key_accounts = host.mod_key_mapping(MOD_ID, KEY_ACCOUNTS).ok();
        }
    }

    fn flush_disk_if_dirty(&mut self, host: &dyn ClientHost, force: bool) {
        if !self.config_dirty {
            return;
        }
        let now = host.millis();
        if !force && now.saturating_sub(self.last_save_ms) < 400 {
            return;
        }
        if let Err(err) = self.config.save_to_host(host) {
            log::warn!("PvPLing: failed saving config: {err}");
        }
        self.config_dirty = false;
        self.last_save_ms = now;
        self.host_settings_synced = false;
    }

    fn flush_mut(&mut self, host: &mut dyn ClientHost, force: bool) {
        if self.config_dirty {
            let now = host.millis();
            if force || now.saturating_sub(self.last_save_ms) >= 400 {
                let regs = self.registered_settings.clone();
                self.config.sync_to_host_settings(host, &regs);
                if let Err(err) = self.config.save_to_host(host) {
                    log::warn!("PvPLing: failed saving config: {err}");
                }
                self.config_dirty = false;
                self.last_save_ms = now;
                self.host_settings_synced = true;
            }
        } else if !self.host_settings_synced {
            self.host_settings_synced = true;
            let regs = self.registered_settings.clone();
            self.config.sync_to_host_settings(host, &regs);
        }
    }

    fn open_overlay(
        &mut self,
        target: OverlayMode,
        section: MenuSection,
        via_mod_screen: bool,
        host: &dyn ClientHost,
    ) {
        self.overlay = target;
        self.opened_via_mod_screen = via_mod_screen;
        self.pending_mod_screen_close = false;
        self.editor_ui.clear_drag();
        if target == OverlayMode::Menu {
            self.menu_ui.on_open(section, host);
        }
    }

    fn request_close_overlay(&mut self, host: &dyn ClientHost) {
        self.overlay = OverlayMode::Closed;
        self.editor_ui.clear_drag();
        self.menu_ui.on_close(host);
        self.flush_disk_if_dirty(host, true);
        if self.opened_via_mod_screen {
            self.pending_mod_screen_close = true;
        }
    }
}

struct PvpLingConfigScreenFactory(Arc<Mutex<RuntimeState>>);

impl ConfigScreenFactory for PvpLingConfigScreenFactory {
    fn create_screen(&self, host: &dyn ClientHost) -> bool {
        let mut st = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        st.ensure_loaded(host);
        st.open_overlay(OverlayMode::Menu, MenuSection::Armor, true, host);
        true
    }
}

/// Resolves the local player's `LivingRef` via `local_player().entity()` or `camera_entity()`.
fn resolve_local_living(host: &dyn ClientHost) -> Option<LivingRef> {
    host.local_player()
        .and_then(|p| host.living(p.entity()))
        .or_else(|| host.camera_entity().and_then(|e| host.living(e)))
}

#[derive(Default)]
pub struct PvpLingMod {
    state: Arc<Mutex<RuntimeState>>,
}

impl PvpLingMod {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct EditorBoxesSnapshot {
    armor_slots: [ArmorSlotView; 4],
    armor_rect: Option<[f32; 4]>,
    armor_is_preview: bool,
    effect_entries: Vec<EffectEntryView>,
    effects_rect: Option<[f32; 4]>,
    effects_is_preview: bool,
}

/// Computes movable HUD rectangles (and whether each uses preview data) for the HUD Editor.
fn collect_editor_boxes(
    st: &mut RuntimeState,
    draw: &dyn DrawContext,
    host: &dyn ClientHost,
    screen: [f32; 2],
    exclusions: &[[f32; 4]],
) -> EditorBoxesSnapshot {
    let safe = st.config.general.safe_margin_px;
    let living = resolve_local_living(host);

    let live_armor = living.map(|l| collect_live_armor(host, l));
    let has_live_armor = live_armor
        .as_ref()
        .is_some_and(|arr| arr.iter().any(|s| !s.is_empty()));
    let (armor_slots, armor_is_preview) = if let Some(arr) = live_armor
        && has_live_armor
    {
        (arr, false)
    } else {
        (build_editor_preview_armor(host), true)
    };
    let armor_rect = measure_armor_hud(draw, &armor_slots, &st.config.armor).map(|sz| {
        if let Some(drag) = st.editor_ui.active_drag
            && drag.element == HudElementId::Armor
        {
            [drag.current_rect[0], drag.current_rect[1], sz[0], sz[1]]
        } else {
            st.config
                .armor
                .position
                .resolve(sz, screen, safe, exclusions)
        }
    });

    let live_effects = living
        .map(|l| {
            st.effects_cache
                .collect_live_effects(host, l, &st.config.effects)
        })
        .unwrap_or_default();
    let (effect_entries, effects_is_preview) = if !live_effects.is_empty() {
        (live_effects, false)
    } else {
        (build_editor_preview_effects(&st.config.effects), true)
    };
    let mut effects_rect =
        measure_effects_hud(draw, &effect_entries, &st.config.effects).map(|sz| {
            if let Some(drag) = st.editor_ui.active_drag
                && drag.element == HudElementId::Effects
            {
                [drag.current_rect[0], drag.current_rect[1], sz[0], sz[1]]
            } else {
                st.config
                    .effects
                    .position
                    .resolve(sz, screen, safe, exclusions)
            }
        });

    if st.config.general.prevent_overlap
        && st.editor_ui.active_drag.is_none()
        && let (Some(ar), Some(er)) = (armor_rect, effects_rect)
    {
        effects_rect = Some(prevent_overlap(er, ar, screen, safe));
    }

    EditorBoxesSnapshot {
        armor_slots,
        armor_rect,
        armor_is_preview,
        effect_entries,
        effects_rect,
        effects_is_preview,
    }
}

#[mod_api::sunrise_mod]
impl Hooks for PvpLingMod {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        let regs = register_all_settings(registrar);
        {
            let mut st = self.lock_state();
            st.registered_settings = regs;
        }
        let _ = registrar.register_config_screen(Arc::new(PvpLingConfigScreenFactory(Arc::clone(
            &self.state,
        ))));

        for (id, label, default_key) in [
            (
                KEY_OPEN_MENU,
                "key.pvpling.open_menu",
                "key.keyboard.right.shift",
            ),
            (KEY_HUD_EDITOR, "key.pvpling.hud_editor", "key.keyboard.h"),
            (KEY_ACCOUNTS, "key.pvpling.accounts", "key.keyboard.o"),
        ] {
            registrar.register_key_mapping(
                KeyRegistration::new(id, default_key)
                    .label(label)
                    .category("key.categories.pvpling")
                    .context(KeyConflictContext::InGame),
            );
        }
    }

    fn register_gui_layers(
        &self,
        _cx: &RegistrationContext,
        event: &mut RegisterGuiLayersEvent<'_>,
    ) {
        let sat_state = Arc::clone(&self.state);
        let _ = event.layers.register(
            LAYER_SATURATION.to_owned(),
            GuiLayerPlacement::Above(VANILLA_FOOD_LAYER.to_owned()),
            Box::new(move |host, draw| {
                if !host.on(MOD_ID) || host.hud_mode() != HudMode::AllVisible {
                    return;
                }
                let mut st = sat_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                st.ensure_loaded(host);
                if !st.config.enabled {
                    return;
                }
                if let Some(player) = host.local_player() {
                    let living = resolve_local_living(host);
                    let sat_cfg = st.config.saturation.clone();
                    let text_shadow = st.config.general.text_shadow;
                    render_saturation_overlay(
                        draw,
                        host,
                        player,
                        living,
                        &sat_cfg,
                        &mut st.food_cache,
                        text_shadow,
                    );
                }
            }),
        );

        let armor_state = Arc::clone(&self.state);
        let _ = event.layers.register(
            LAYER_ARMOR.to_owned(),
            GuiLayerPlacement::Above(LAYER_SATURATION.to_owned()),
            Box::new(move |host, draw| {
                let mut st = armor_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                st.ensure_loaded(host);
                st.frame_armor_rect = None;
                if !host.on(MOD_ID)
                    || host.hud_mode() != HudMode::AllVisible
                    || !st.config.enabled
                    || st.overlay == OverlayMode::HudEditor
                    || !st.config.armor.enabled
                {
                    return;
                }
                let Some(living) = resolve_local_living(host) else {
                    return;
                };
                let slots = collect_live_armor(host, living);
                let Some(box_size) = measure_armor_hud(draw, &slots, &st.config.armor) else {
                    return;
                };
                let screen = draw.size();
                let exclusions = host.screen_exclusion();
                let rect = st.config.armor.position.resolve(
                    box_size,
                    screen,
                    st.config.general.safe_margin_px,
                    &exclusions,
                );
                st.frame_armor_rect = Some(rect);
                render_armor_hud(
                    draw,
                    &slots,
                    &st.config.armor,
                    rect,
                    host.millis(),
                    st.config.general.text_shadow,
                );
            }),
        );

        let effects_state = Arc::clone(&self.state);
        let _ = event.layers.register(
            LAYER_EFFECTS.to_owned(),
            GuiLayerPlacement::Above(LAYER_ARMOR.to_owned()),
            Box::new(move |host, draw| {
                let mut st = effects_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                st.ensure_loaded(host);
                if !host.on(MOD_ID)
                    || host.hud_mode() != HudMode::AllVisible
                    || !st.config.enabled
                    || st.overlay == OverlayMode::HudEditor
                    || !st.config.effects.enabled
                {
                    return;
                }
                let Some(living) = resolve_local_living(host) else {
                    return;
                };
                let eff_cfg = st.config.effects.clone();
                let entries = st.effects_cache.collect_live_effects(host, living, &eff_cfg);
                let Some(box_size) = measure_effects_hud(draw, &entries, &eff_cfg) else {
                    return;
                };
                let screen = draw.size();
                let exclusions = host.screen_exclusion();
                let safe = st.config.general.safe_margin_px;
                let mut rect = eff_cfg.position.resolve(box_size, screen, safe, &exclusions);
                if st.config.general.prevent_overlap
                    && let Some(armor_rect) = st.frame_armor_rect
                {
                    rect = prevent_overlap(rect, armor_rect, screen, safe);
                }
                render_effects_hud(
                    draw,
                    &entries,
                    &eff_cfg,
                    rect,
                    host.millis(),
                    st.config.general.text_shadow,
                );
            }),
        );
    }

    fn client_setup(&self, context: &mut dyn ClientSetupContext, _event: &mut ClientSetupEvent) {
        let mut st = self.lock_state();
        st.key_open_menu = context.mod_key_mapping(MOD_ID, KEY_OPEN_MENU).ok();
        st.key_hud_editor = context.mod_key_mapping(MOD_ID, KEY_HUD_EDITOR).ok();
        st.key_accounts = context.mod_key_mapping(MOD_ID, KEY_ACCOUNTS).ok();
    }

    fn client_stopping(&self, host: &mut dyn ClientHost, _event: &mut ClientStoppingEvent) {
        let mut st = self.lock_state();
        st.menu_ui.accounts_ui.scrub_secrets();
        st.flush_mut(host, true);
    }

    fn client_player_logging_in(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        let mut st = self.lock_state();
        st.ensure_loaded_mut(host);
        st.food_cache.clear();
        st.effects_cache.clear_session();
        st.menu_ui.accounts_ui.poll_host(host);
    }

    fn client_player_logging_out(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingOutEvent,
    ) {
        let mut st = self.lock_state();
        st.food_cache.clear();
        st.effects_cache.clear_session();
        st.frame_armor_rect = None;
        if st.opened_via_mod_screen {
            st.overlay = OverlayMode::Closed;
            st.opened_via_mod_screen = false;
            st.pending_mod_screen_close = false;
            st.menu_ui.on_close(host);
        }
    }

    fn window_resize(&self, _host: &mut dyn ClientHost, _event: &mut WindowResizeEvent) {
        let mut st = self.lock_state();
        st.editor_ui.clear_drag();
        st.frame_armor_rect = None;
    }

    fn setting_changed(&self, host: &dyn Host, event: &mut SettingChangedEvent<'_>) {
        if event.mod_id != MOD_ID {
            return;
        }
        let mut st = self.lock_state();
        if !st.initialized {
            st.initialized = true;
            st.config = PvpLingConfig::load_from_host(host);
        }
        if st.config.apply_setting_value(event.key, event.value)
            && let Err(err) = st.config.save_to_host(host)
        {
            log::warn!("PvPLing: failed saving setting override: {err}");
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if !host.on(MOD_ID) {
            return;
        }
        let mut st = self.lock_state();
        st.ensure_loaded_mut(host);

        if st.pending_mod_screen_close {
            st.pending_mod_screen_close = false;
            st.opened_via_mod_screen = false;
            host.mod_screen_close(MOD_ID);
        } else if st.opened_via_mod_screen && host.mod_screen() != Some(MOD_ID) {
            st.overlay = OverlayMode::Closed;
            st.opened_via_mod_screen = false;
            st.menu_ui.on_close(host);
        }

        // Poll registered keybinds
        let mut open_req: Option<(OverlayMode, MenuSection)> = None;
        if let Some(km) = st.key_open_menu {
            while km.consume_click(host) == Ok(true) {
                open_req = Some((OverlayMode::Menu, MenuSection::Armor));
            }
        }
        if let Some(km) = st.key_hud_editor {
            while km.consume_click(host) == Ok(true) {
                open_req = Some((OverlayMode::HudEditor, MenuSection::Armor));
            }
        }
        if let Some(km) = st.key_accounts {
            while km.consume_click(host) == Ok(true) {
                open_req = Some((OverlayMode::Menu, MenuSection::Accounts));
            }
        }

        if let Some((mode, section)) = open_req {
            if st.overlay == mode && (mode != OverlayMode::Menu || st.menu_ui.section == section) {
                st.request_close_overlay(host);
                if st.pending_mod_screen_close {
                    st.pending_mod_screen_close = false;
                    st.opened_via_mod_screen = false;
                    host.mod_screen_close(MOD_ID);
                }
            } else if host.mod_screen() == Some(MOD_ID) || host.mod_screen_open(MOD_ID) {
                st.open_overlay(mode, section, true, host);
            }
        }

        // Periodically poll async Microsoft/Ely.by sign-in progress while Accounts tab is open
        if st.overlay == OverlayMode::Menu && st.menu_ui.section == MenuSection::Accounts {
            let now = host.millis();
            if now.saturating_sub(st.last_bridge_poll_ms) >= 350 {
                st.last_bridge_poll_ms = now;
                st.menu_ui.accounts_ui.poll_host(host);
            }
        }

        st.flush_mut(host, false);
    }

    fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        if event.layer != VANILLA_EFFECTS_LAYER || !host.on(MOD_ID) {
            return Flow::Continue;
        }
        let mut st = self.lock_state();
        st.ensure_loaded(host);
        if st.config.enabled
            && st.config.effects.enabled
            && st.config.effects.hide_vanilla_effects
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.on(MOD_ID)
            || host.hud_mode() != HudMode::AllVisible
            || !host.window_focused()
        {
            return;
        }
        let st = self.lock_state();
        if !st.config.enabled
            || !st.config.general.show_hud_touch_pill
            || st.overlay != OverlayMode::Closed
        {
            return;
        }
        let screen = event.draw.size();
        let pill = PvpLingMenuUi::hud_touch_pill_rect(screen, st.config.general.safe_margin_px);
        draw_pill_button(event.draw, pill, "PvPLing", true, false, false, false);
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let mut st = self.lock_state();
        st.ensure_loaded(host);
        if !st.config.enabled {
            return;
        }
        append_food_tooltip(host, event, &st.config.saturation);
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        let mut st = self.lock_state();
        st.ensure_loaded(host);
        let screen = event.draw.size();
        let mouse = event.screen.mouse;
        let is_mod_scr = host.mod_screen() == Some(MOD_ID);

        if is_mod_scr && st.overlay == OverlayMode::Closed && !st.pending_mod_screen_close {
            st.open_overlay(OverlayMode::Menu, MenuSection::Armor, true, host);
        }
        if !is_mod_scr
            && st.overlay != OverlayMode::Closed
            && event.screen.id != "paused"
            && event.screen.id != "title"
        {
            st.overlay = OverlayMode::Closed;
            st.menu_ui.on_close(host);
        }

        match st.overlay {
            OverlayMode::Closed => {
                let show_shortcut = (event.screen.id == "paused"
                    && st.config.general.show_pause_button)
                    || (event.screen.id == "title" && st.config.general.show_title_button);
                if show_shortcut {
                    let btn = PvpLingMenuUi::shortcut_button_rect(
                        screen,
                        st.config.general.safe_margin_px,
                    );
                    draw_pill_button(
                        event.draw,
                        btn,
                        "PvPLing",
                        true,
                        true,
                        rect_contains(btn, mouse),
                        false,
                    );
                }
            }
            OverlayMode::Menu => {
                let cfg_snapshot = st.config.clone();
                st.menu_ui
                    .render(event.draw, host, screen, mouse, &cfg_snapshot);
            }
            OverlayMode::HudEditor => {
                event.draw.fill([0.0, 0.0, screen[0], screen[1]], 0x6606_0911);
                let exclusions = host.screen_exclusion();
                let snap =
                    collect_editor_boxes(&mut st, event.draw, host, screen, &exclusions);

                let millis = host.millis();
                let shadow = st.config.general.text_shadow;
                let mut boxes = Vec::with_capacity(2);

                if let Some(ar) = snap.armor_rect {
                    render_armor_hud(
                        event.draw,
                        &snap.armor_slots,
                        &st.config.armor,
                        ar,
                        millis,
                        shadow,
                    );
                    boxes.push((HudElementId::Armor, ar, snap.armor_is_preview));
                }
                if let Some(er) = snap.effects_rect {
                    render_effects_hud(
                        event.draw,
                        &snap.effect_entries,
                        &st.config.effects,
                        er,
                        millis,
                        shadow,
                    );
                    boxes.push((HudElementId::Effects, er, snap.effects_is_preview));
                }

                st.editor_ui.draw_overlay(
                    event.draw,
                    screen,
                    mouse,
                    st.config.general.safe_margin_px,
                    &exclusions,
                    &boxes,
                    st.config.general.snap_to_grid,
                    st.config.general.prevent_overlap,
                );
            }
        }
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        st.ensure_loaded(host);
        let screen = [event.screen.rect[2], event.screen.rect[3]];
        let pos = event.screen.mouse;

        match st.overlay {
            OverlayMode::Closed => {
                let show_shortcut = (event.screen.id == "paused"
                    && st.config.general.show_pause_button)
                    || (event.screen.id == "title" && st.config.general.show_title_button);
                if event.button == 0 && show_shortcut {
                    let btn = PvpLingMenuUi::shortcut_button_rect(
                        screen,
                        st.config.general.safe_margin_px,
                    );
                    if rect_contains(btn, pos) {
                        st.open_overlay(OverlayMode::Menu, MenuSection::Armor, false, host);
                        event.cancelled = true;
                        return Flow::Cancel;
                    }
                }
                Flow::Continue
            }
            OverlayMode::Menu => {
                let mut cfg = st.config.clone();
                if st.menu_ui.handle_pointer_down(
                    pos,
                    event.button,
                    event.modifiers,
                    host,
                    &mut cfg,
                ) == MenuEvent::ConfigMutated
                {
                    st.config = cfg;
                    st.config_dirty = true;
                }
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                if event.button == 0 {
                    for (action, rect, _, active, _) in HudEditorState::toolbar_buttons(
                        screen,
                        st.config.general.snap_to_grid,
                        st.config.general.prevent_overlap,
                        st.editor_ui.selected.is_some(),
                    ) {
                        if active && rect_contains(rect, pos) {
                            match action {
                                EditorAction::ToggleSnap => {
                                    st.config.general.snap_to_grid =
                                        !st.config.general.snap_to_grid;
                                    st.config_dirty = true;
                                }
                                EditorAction::ToggleOverlapPrevention => {
                                    st.config.general.prevent_overlap =
                                        !st.config.general.prevent_overlap;
                                    st.config_dirty = true;
                                }
                                EditorAction::ResetSelected => match st.editor_ui.selected {
                                    Some(HudElementId::Armor) => {
                                        st.config.armor.position = HudPosition::default_armor();
                                        st.config_dirty = true;
                                    }
                                    Some(HudElementId::Effects) => {
                                        st.config.effects.position =
                                            HudPosition::default_effects();
                                        st.config_dirty = true;
                                    }
                                    None => {}
                                },
                                EditorAction::ResetAll => {
                                    st.config.reset_hud_positions();
                                    st.config_dirty = true;
                                }
                                EditorAction::BackToSettings => {
                                    st.editor_ui.clear_drag();
                                    st.overlay = OverlayMode::Menu;
                                    st.flush_disk_if_dirty(host, true);
                                }
                            }
                            event.cancelled = true;
                            return Flow::Cancel;
                        }
                    }

                    let exclusions = host.screen_exclusion();
                    let safe = st.config.general.safe_margin_px;
                    let approx_armor_sz = [62.0, 76.0];
                    let approx_eff_sz = if st.config.effects.compact {
                        [64.0, 76.0]
                    } else {
                        [116.0, 82.0]
                    };
                    let ar =
                        st.config
                            .armor
                            .position
                            .resolve(approx_armor_sz, screen, safe, &exclusions);
                    let er =
                        st.config
                            .effects
                            .position
                            .resolve(approx_eff_sz, screen, safe, &exclusions);

                    let expand = |r: [f32; 4]| [r[0] - 4.0, r[1] - 4.0, r[2] + 8.0, r[3] + 8.0];
                    if rect_contains(expand(er), pos) {
                        st.editor_ui.selected = Some(HudElementId::Effects);
                        st.editor_ui.active_drag = Some(ActiveDrag {
                            element: HudElementId::Effects,
                            grab_dx: pos[0] - er[0],
                            grab_dy: pos[1] - er[1],
                            current_rect: er,
                        });
                    } else if rect_contains(expand(ar), pos) {
                        st.editor_ui.selected = Some(HudElementId::Armor);
                        st.editor_ui.active_drag = Some(ActiveDrag {
                            element: HudElementId::Armor,
                            grab_dx: pos[0] - ar[0],
                            grab_dy: pos[1] - ar[1],
                            current_rect: ar,
                        });
                    } else {
                        st.editor_ui.selected = None;
                    }
                }
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        let screen = [event.screen.rect[2], event.screen.rect[3]];
        let pos = event.screen.mouse;

        match st.overlay {
            OverlayMode::Closed => Flow::Continue,
            OverlayMode::Menu => {
                let mut cfg = st.config.clone();
                if st
                    .menu_ui
                    .handle_pointer_drag(pos, event.button, host, &mut cfg)
                    == MenuEvent::ConfigMutated
                {
                    st.config = cfg;
                    st.config_dirty = true;
                }
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                if event.button == 0
                    && let Some(mut drag) = st.editor_ui.active_drag
                {
                    let safe = st.config.general.safe_margin_px;
                    let exclusions = host.screen_exclusion();
                    let raw = [
                        pos[0] - drag.grab_dx,
                        pos[1] - drag.grab_dy,
                        drag.current_rect[2],
                        drag.current_rect[3],
                    ];
                    let clamped = hud::clamp_to_safe_area(raw, screen, safe, &exclusions);
                    let (mut snapped, guides) =
                        snap_rect(clamped, screen, safe, st.config.general.snap_to_grid);

                    if st.config.general.prevent_overlap {
                        let other = match drag.element {
                            HudElementId::Armor => st.config.effects.position.resolve(
                                [96.0, 76.0],
                                screen,
                                safe,
                                &exclusions,
                            ),
                            HudElementId::Effects => st.config.armor.position.resolve(
                                [62.0, 76.0],
                                screen,
                                safe,
                                &exclusions,
                            ),
                        };
                        snapped = prevent_overlap(snapped, other, screen, safe);
                    }

                    drag.current_rect = snapped;
                    st.editor_ui.active_drag = Some(drag);
                    st.editor_ui.guides = guides;

                    let encoded = HudPosition::from_screen_rect(snapped, screen, safe);
                    match drag.element {
                        HudElementId::Armor => st.config.armor.position = encoded,
                        HudElementId::Effects => st.config.effects.position = encoded,
                    }
                    st.config_dirty = true;
                }
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        let pos = event.screen.mouse;
        match st.overlay {
            OverlayMode::Closed => Flow::Continue,
            OverlayMode::Menu => {
                let mut cfg = st.config.clone();
                match st
                    .menu_ui
                    .handle_pointer_up(pos, event.button, host, &mut cfg)
                {
                    MenuEvent::ConfigMutated => {
                        st.config = cfg;
                        st.config_dirty = true;
                        st.flush_disk_if_dirty(host, true);
                    }
                    MenuEvent::EnterHudEditor => {
                        st.overlay = OverlayMode::HudEditor;
                        st.editor_ui.clear_drag();
                    }
                    MenuEvent::CloseMenu => {
                        st.request_close_overlay(host);
                    }
                    MenuEvent::None => {}
                }
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                if st.editor_ui.active_drag.is_some() {
                    st.editor_ui.clear_drag();
                    st.flush_disk_if_dirty(host, true);
                }
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }

    fn screen_mouse_scrolled_pre(
        &self,
        _host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        match st.overlay {
            OverlayMode::Closed => Flow::Continue,
            OverlayMode::Menu => {
                st.menu_ui.handle_scroll(event.scroll[1] as f32);
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        match st.overlay {
            OverlayMode::Closed => Flow::Continue,
            OverlayMode::Menu => {
                if st
                    .menu_ui
                    .handle_key_press(event.key, event.modifiers, host)
                    == MenuEvent::CloseMenu
                {
                    st.request_close_overlay(host);
                }
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                if event.key == "key.keyboard.escape" {
                    st.editor_ui.clear_drag();
                    st.overlay = OverlayMode::Menu;
                    st.flush_disk_if_dirty(host, true);
                }
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }

    fn screen_char_typed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        let mut st = self.lock_state();
        match st.overlay {
            OverlayMode::Closed => Flow::Continue,
            OverlayMode::Menu => {
                let _ = st.menu_ui.handle_char(event.c, host);
                event.cancelled = true;
                Flow::Cancel
            }
            OverlayMode::HudEditor => {
                event.cancelled = true;
                Flow::Cancel
            }
        }
    }
}
