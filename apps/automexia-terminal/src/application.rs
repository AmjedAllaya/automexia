use crate::event::{ClickState, EventPayload, EventProxy, RioEvent, RioEventType};
use crate::renderer::utils::update_colors_based_on_theme;
use crate::router::{routes::RoutePath, Router};
use crate::scheduler::{Scheduler, TimerId, Topic};
use crate::screen::touch::on_touch;
use crate::watcher::configuration_file_updates;
use automexia_extension_api::decision::DecisionAnswer;
#[cfg(all(
    feature = "audio",
    not(target_os = "macos"),
    not(target_os = "windows")
))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use raw_window_handle::HasDisplayHandle;
use rio_backend::clipboard::{Clipboard, ClipboardType};
use rio_backend::config::colors::{ColorRgb, NamedColor};
use rio_window::application::ApplicationHandler;
use rio_window::event::{
    ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, TouchPhase, WindowEvent,
};
use rio_window::event_loop::ActiveEventLoop;
use rio_window::event_loop::ControlFlow;
use rio_window::event_loop::{DeviceEvents, EventLoop};
#[cfg(target_os = "macos")]
use rio_window::platform::macos::ActiveEventLoopExtMacOS;
#[cfg(target_os = "macos")]
use rio_window::platform::macos::WindowExtMacOS;
use rio_window::window::WindowId;
use rio_window::window::{CursorIcon, Fullscreen, ResizeDirection};
use std::error::Error;
use std::time::{Duration, Instant};

use crate::automexia::preferences::{
    self as runtime_preferences, PreferenceErrorCode, PreferenceWriter, UserPreferences,
    MAX_FONT_POINTS, MIN_FONT_POINTS,
};

mod administrator;
mod alerts;
mod color_preview;
mod decisions;
mod default_terminal;
mod fonts;
mod profiles;
mod recovery;
mod settings;
mod themes;
mod updates;
mod wsl_resources;
#[cfg(windows)]
mod wsl_setup;

const CUSTOM_RESIZE_BORDER_PX: f64 = 6.0;

/// Desktop notification identity: the IDs the installers register (the
/// Windows Start menu shortcut's AppUserModelID, the Linux desktop entry).
const NOTIFICATION_IDENTITY: rio_notifier::AppIdentity = rio_notifier::AppIdentity {
    name: rio_backend::config::product::PRODUCT_NAME,
    windows_app_id: rio_backend::config::product::APPLICATION_ID,
    desktop_entry: rio_backend::config::product::DESKTOP_ENTRY,
};

#[derive(Debug, PartialEq, Eq)]
enum RouteRedrawDecision {
    Ready,
    Unfocused,
    Occluded,
}

fn prepare_route_redraw(
    pending: Option<&mut crate::context::renderable::PendingUpdate>,
    suppress_unfocused: bool,
    suppress_occluded: bool,
) -> RouteRedrawDecision {
    // PTY notifications stay coalesced until the renderer consumes their
    // damage. Keep each pane dirty even when this wake must not draw, so the
    // existing focus/unocclusion redraw can consume it without another event.
    if let Some(pending) = pending {
        pending.set_dirty();
    }
    if suppress_unfocused {
        return RouteRedrawDecision::Unfocused;
    }
    if suppress_occluded {
        return RouteRedrawDecision::Occluded;
    }
    RouteRedrawDecision::Ready
}

fn finish_overlay_pointer_release(
    scheduler: &mut Scheduler,
    screen: &mut crate::screen::Screen<'_>,
    button: MouseButton,
) {
    if matches!(button, MouseButton::Left | MouseButton::Right) {
        scheduler.unschedule(TimerId::new(
            Topic::SelectionScrolling,
            screen.ctx().current_route(),
        ));
    }
    if button == MouseButton::Left {
        screen.renderer.scrollbar.end_drag();
        screen.resize_state = None;
    }
}

enum RuntimeConfigReload {
    Apply(Box<rio_backend::config::Config>),
    KeepLastGood(rio_backend::config::ConfigError),
}

fn prepare_runtime_config_reload(
    loaded: Result<rio_backend::config::Config, rio_backend::config::ConfigError>,
) -> RuntimeConfigReload {
    match loaded {
        Ok(mut config) => {
            config.overwrite_based_on_platform();
            RuntimeConfigReload::Apply(Box::new(config))
        }
        Err(error) => RuntimeConfigReload::KeepLastGood(error),
    }
}
fn prepare_runtime_font_reload(
    has_font_updates: bool,
    fonts: rio_backend::sugarloaf::font::SugarloafFonts,
) -> Result<
    Option<rio_backend::sugarloaf::font::FontLibrary>,
    Vec<rio_backend::sugarloaf::font::SugarloafFont>,
> {
    if !has_font_updates {
        return Ok(None);
    }

    let (font_library, errors) = rio_backend::sugarloaf::font::FontLibrary::new(fonts);
    match errors {
        Some(error) => Err(error.fonts_not_found),
        None => Ok(Some(font_library)),
    }
}

fn preference_warning(
    error: PreferenceErrorCode,
    recovered: bool,
) -> rio_backend::error::RioError {
    let recovery = if recovered {
        " The last known-good saved settings were restored."
    } else {
        " The configured defaults remain active."
    };
    rio_backend::error::RioError {
        level: rio_backend::error::RioErrorLevel::Warning,
        report: rio_backend::error::RioErrorType::InvalidConfigurationFormat(format!(
            "saved terminal settings could not be applied ({error:?}).{recovery}"
        )),
    }
}

/// Compose a runtime preference from already-loaded configuration only.
fn resolve_runtime_preference_config(
    base: &rio_backend::config::Config,
    preferences: &UserPreferences,
    system_theme: Option<rio_window::window::Theme>,
) -> rio_backend::config::Config {
    let mut config = preferences.apply_to(base);
    crate::bindings::shortcut::recover_incompatible_overlay(&mut config);
    let theme = config
        .force_theme
        .map(|theme| theme.to_window_theme())
        .or(system_theme);
    update_colors_based_on_theme(&mut config, theme);
    config
}

fn apply_font_size_request(
    preferences: &mut UserPreferences,
    request: rio_backend::event::FontSizeRequest,
) -> Result<(), PreferenceErrorCode> {
    use rio_backend::event::FontSizeRequest;

    match request {
        FontSizeRequest::Set(points)
            if points.is_finite()
                && (MIN_FONT_POINTS..=MAX_FONT_POINTS).contains(&points) =>
        {
            preferences.font_size = Some(points);
            Ok(())
        }
        FontSizeRequest::Reset => {
            preferences.font_size = None;
            Ok(())
        }
        FontSizeRequest::Set(_) => Err(PreferenceErrorCode::InvalidData),
    }
}

/// Hit-test the resize frame that is normally supplied by native window
/// decorations. Automexia draws its own Windows/Linux chrome, so the client
/// area must expose the same eight resize directions explicitly.
fn custom_resize_direction(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Option<ResizeDirection> {
    let west = x <= CUSTOM_RESIZE_BORDER_PX;
    let east = x >= (width - CUSTOM_RESIZE_BORDER_PX).max(0.0);
    let north = y <= CUSTOM_RESIZE_BORDER_PX;
    let south = y >= (height - CUSTOM_RESIZE_BORDER_PX).max(0.0);

    match (west, east, north, south) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::West),
        (_, true, _, _) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

#[inline]
fn should_report_terminal_mouse(
    shift_key: bool,
    mouse_mode: bool,
    hint_click: bool,
) -> bool {
    !shift_key && mouse_mode && !hint_click
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseIntent {
    Window { window_count: usize },
    Application,
}

/// Output may replace the clipboard only when the user turned that on, and only
/// from the pane they are using: the active one of the focused window.
fn admits_program_clipboard_write(
    allowed: bool,
    window_focused: bool,
    active_route: usize,
    source_route: usize,
) -> bool {
    allowed && window_focused && active_route == source_route
}

#[inline]
fn close_requires_confirmation(intent: CloseIntent, enabled: bool) -> bool {
    enabled
        && match intent {
            CloseIntent::Window { window_count } => window_count == 1,
            CloseIntent::Application => true,
        }
}

/// Whether this window leaves the ordinary session's services alone: it has
/// administrator rights, or it shows a program that Windows handed over.
fn runs_apart() -> bool {
    crate::automexia::elevation::is_administrator_window()
        || crate::automexia::default_terminal::hosts_handoff()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WheelEventTarget {
    Blocked,
    CommandPalette,
    ConnectionHub,
    Terminal,
}

/// Resolve the single owner of a wheel event before any pane, terminal, or
/// PTY-facing behavior runs. The command palette is above secondary overlays
/// in the modal stack; confirmation and non-terminal routes remain absolute
/// blockers. The Connection Hub owns the wheel only while nothing is stacked
/// on top of it, and it scrolls its own list, never the terminal behind it.
#[inline]
fn wheel_event_target(
    route_is_terminal: bool,
    hard_blocker_active: bool,
    connection_hub_active: bool,
    secondary_modal_active: bool,
    command_palette_active: bool,
) -> WheelEventTarget {
    if !route_is_terminal || hard_blocker_active {
        WheelEventTarget::Blocked
    } else if connection_hub_active {
        if secondary_modal_active || command_palette_active {
            WheelEventTarget::Blocked
        } else {
            WheelEventTarget::ConnectionHub
        }
    } else if command_palette_active {
        WheelEventTarget::CommandPalette
    } else if secondary_modal_active {
        WheelEventTarget::Blocked
    } else {
        WheelEventTarget::Terminal
    }
}

/// Winit reports precision-trackpad motion in physical pixels while palette
/// geometry is logical. Fail closed for malformed scale state rather than
/// publishing an unbounded or direction-flipped delta.
#[inline]
fn logical_wheel_pixels(physical_pixels: f64, scale_factor: f32) -> f64 {
    if !physical_pixels.is_finite() || !scale_factor.is_finite() || scale_factor <= 0.0 {
        0.0
    } else {
        physical_pixels / scale_factor as f64
    }
}

pub struct Application<'a> {
    recovery: recovery::Recovery,
    /// Parsed config before runtime UI preferences are layered onto it.
    base_config: rio_backend::config::Config,
    config: rio_backend::config::Config,
    user_preferences: UserPreferences,
    /// Choices before the latest confirmed reset, for optional session-local undo.
    /// This snapshot never gates saving the current preferences.
    customization_restore_point: Option<UserPreferences>,
    preference_writer: PreferenceWriter,
    package_customizations:
        crate::automexia::package_customizations::PackageCustomizationService,
    settings_revision: u64,
    font_preparation: crate::font_loading::FontPreparation,
    pending_font: Option<fonts::PendingFont>,
    queued_font_picker: Option<fonts::PendingFont>,
    font_preview: Option<fonts::FontPreview>,
    theme_library: crate::automexia::theme_gallery_io::ThemeLibrary,
    profile_library: crate::automexia::profiles::ProfileLibrary,
    pending_profile: Option<profiles::PendingProfile>,
    #[cfg(windows)]
    wsl_setup: wsl_setup::WslSetup,
    update_checks: Option<updates::UpdateChecks>,
    default_terminal: default_terminal::DefaultTerminal,
    wsl_resources: wsl_resources::WslResources,
    /// The questions extensions ask, watched on their own thread.
    decisions: decisions::Decisions,
    pending_theme: Option<themes::PendingTheme>,
    theme_preview: Option<themes::ThemeTarget>,
    prepared_font: Option<(
        rio_backend::sugarloaf::font::SugarloafFonts,
        rio_backend::sugarloaf::font::FontLibrary,
    )>,
    event_proxy: EventProxy,
    router: Router<'a>,
    scheduler: Scheduler,
    app_id: Option<String>,
    global_hotkey: Option<crate::global_hotkey::GlobalHotkeys>,
    /// Frontmost app when the quake window was shown, re-activated
    /// when it hides so focus returns where the user was.
    #[cfg(target_os = "macos")]
    quake_previous_app: Option<i32>,
}

impl Application<'_> {
    pub fn new<'app>(
        config: rio_backend::config::Config,
        config_error: Option<rio_backend::config::ConfigError>,
        event_loop: &EventLoop<EventPayload>,
        app_id: Option<String>,
    ) -> Application<'app> {
        // SAFETY: Since this takes a pointer to the winit event loop, it MUST be dropped first,
        // which is done in `exiting`.
        let clipboard =
            unsafe { Clipboard::new(event_loop.display_handle().unwrap().as_raw()) };

        let base_config = config;
        let preference_load = runtime_preferences::load();
        let user_preferences = preference_load.preferences;
        let mut config = user_preferences.apply_to(&base_config);
        let incompatible_shortcuts =
            crate::bindings::shortcut::recover_incompatible_overlay(&mut config);

        let mut router = Router::new(config.fonts.to_owned(), clipboard);
        router
            .set_information_bar_recipe(user_preferences.visual.information_bar.recipe());
        if incompatible_shortcuts {
            router.propagate_error_to_next_route(preference_warning(
                runtime_preferences::PreferenceErrorCode::InvalidData,
                false,
            ));
        }
        if let Some(error) = config_error {
            router.propagate_error_to_next_route(error.into());
        }
        if let Some(error) = preference_load.warning {
            router.propagate_error_to_next_route(preference_warning(
                error,
                matches!(
                    preference_load.source,
                    runtime_preferences::PreferenceSource::Previous
                        | runtime_preferences::PreferenceSource::Version18Previous
                        | runtime_preferences::PreferenceSource::Version17Previous
                        | runtime_preferences::PreferenceSource::Version16Previous
                        | runtime_preferences::PreferenceSource::Version15Previous
                        | runtime_preferences::PreferenceSource::Version14Previous
                        | runtime_preferences::PreferenceSource::Version13Previous
                        | runtime_preferences::PreferenceSource::Version12Previous
                        | runtime_preferences::PreferenceSource::Version11Previous
                        | runtime_preferences::PreferenceSource::Version10Previous
                        | runtime_preferences::PreferenceSource::Version9Previous
                        | runtime_preferences::PreferenceSource::Version8Previous
                        | runtime_preferences::PreferenceSource::Version7Previous
                        | runtime_preferences::PreferenceSource::Version6Previous
                        | runtime_preferences::PreferenceSource::Version5Previous
                        | runtime_preferences::PreferenceSource::Version4Previous
                        | runtime_preferences::PreferenceSource::Version3Previous
                        | runtime_preferences::PreferenceSource::Version2Previous
                        | runtime_preferences::PreferenceSource::LegacyPrevious
                ),
            ));
        }

        let proxy = event_loop.create_proxy();
        let event_proxy = EventProxy::new(proxy.clone());
        let _ = configuration_file_updates(
            rio_backend::config::config_dir_path(),
            event_proxy.clone(),
        );
        let scheduler = Scheduler::new(proxy);
        event_loop.listen_device_events(DeviceEvents::Never);

        // Window closes belong to the Automexia overlay. macOS also needs
        // application-level Quit requests (menu/Dock/Cmd+Q) forwarded here.
        #[cfg(target_os = "windows")]
        event_loop.set_confirm_before_quit(false);
        #[cfg(target_os = "macos")]
        event_loop.set_confirm_before_quit(true);

        rio_notifier::request_authorization();

        // An administrator window, or one that shows a program Windows handed
        // over, runs beside the ordinary ones. It leaves their session,
        // updates, global hotkey and warm WSL to them.
        let apart = runs_apart();

        let mut application = Application {
            recovery: recovery::Recovery::new(&config, event_proxy.clone(), apart),
            settings_revision: 1,
            font_preparation: crate::font_loading::FontPreparation::new(
                event_proxy.clone(),
            ),
            pending_font: None,
            queued_font_picker: None,
            font_preview: None,
            theme_library: crate::automexia::theme_gallery_io::ThemeLibrary::new(
                rio_backend::config::config_dir_path(),
                Some(event_proxy.clone()),
            ),
            pending_theme: None,
            profile_library: crate::automexia::profiles::ProfileLibrary::new(
                rio_backend::config::config_dir_path(),
                Some(event_proxy.clone()),
            ),
            pending_profile: None,
            #[cfg(windows)]
            wsl_setup: wsl_setup::WslSetup::new(event_proxy.clone()),
            update_checks: (!apart)
                .then(|| updates::UpdateChecks::new(event_proxy.clone()))
                .flatten(),
            default_terminal: default_terminal::DefaultTerminal::new(apart),
            wsl_resources: wsl_resources::WslResources::new(event_proxy.clone()),
            decisions: {
                let proxy = event_proxy.clone();
                decisions::Decisions::new(
                    crate::automexia::extension_host::host()
                        .decision_providers()
                        .collect(),
                    move || {
                        proxy.send_event(
                            RioEventType::Rio(RioEvent::DecisionsChanged),
                            rio_backend::event::WindowId::from(0),
                        );
                    },
                )
            },
            theme_preview: None,
            prepared_font: None,
            base_config,
            config,
            user_preferences,
            customization_restore_point: None,
            preference_writer: {
                let mut writer = runtime_preferences::writer();
                let proxy = event_proxy.clone();
                writer.set_wake(std::sync::Arc::new(move || {
                    proxy.send_event(
                        RioEventType::Rio(RioEvent::PreferencesWritten),
                        rio_backend::event::WindowId::from(0),
                    );
                }));
                writer
            },
            package_customizations: {
                let proxy = event_proxy.clone();
                crate::automexia::package_customizations::PackageCustomizationService::new(
                    rio_backend::config::config_dir_path(),
                    std::sync::Arc::new(move || {
                        proxy.send_event(
                            RioEventType::Rio(RioEvent::ExtensionInventoryChanged),
                            rio_backend::event::WindowId::from(0),
                        );
                    }),
                )
            },
            event_proxy,
            router,
            scheduler,
            app_id,
            global_hotkey: None,
            #[cfg(target_os = "macos")]
            quake_previous_app: None,
        };
        // Off the startup path: the worker waits before warming a distribution.
        #[cfg(windows)]
        if !apart {
            crate::automexia::wsl::keep_warm::start(
                rio_backend::config::config_dir_path(),
                crate::context::launch_broker::windows_system_directory()
                    .map(|directory| directory.join("wsl.exe")),
                application.config.wsl.keep_warm,
            );
        }
        application.initialize_extension_inventory();
        application.package_customizations.request_refresh();
        application
    }

    fn apply_live_user_preferences(
        &mut self,
        event_loop: &ActiveEventLoop,
        has_font_updates: bool,
    ) {
        let old_line_height = self.config.line_height;
        let mut config = resolve_runtime_preference_config(
            &self.base_config,
            &self.user_preferences,
            event_loop.system_theme(),
        );
        crate::automexia::general_preferences::retain_restart_settings(
            &self.config,
            &mut config,
        );
        self.config = config;
        self.publish_git_changes_marker();
        self.router.set_information_bar_recipe(
            self.user_preferences.visual.information_bar.recipe(),
        );

        let prepared = self.take_prepared_font();
        if let Some(library) = &prepared {
            *self.router.font_library = library.clone();
        }
        let has_font_updates = has_font_updates
            || prepared.is_some()
            || old_line_height != self.config.line_height;
        for route in self.router.routes.values_mut() {
            route.window.screen.update_runtime_preferences(
                &self.config,
                has_font_updates,
                prepared.as_ref(),
            );
            route.window.configure_window(&self.config);
            route.request_redraw();
        }
        self.refresh_settings_catalogs();
    }

    fn publish_user_preferences(
        &mut self,
        event_loop: &ActiveEventLoop,
        has_font_updates: bool,
    ) -> u64 {
        self.apply_live_user_preferences(event_loop, has_font_updates);
        self.queue_preference_write(settings::PreferenceWriteKind::Settings)
    }

    fn apply_shortcut_edit(&mut self, window_id: rio_backend::event::WindowId) {
        let Some(change) = self.router.routes.get_mut(&window_id).and_then(|route| {
            route
                .window
                .screen
                .renderer
                .command_palette
                .take_shortcut_change()
        }) else {
            return;
        };
        let mut candidate = self.user_preferences.clone();
        let id = crate::bindings::shortcut::action_id(change.action);
        candidate.shortcuts.retain(|record| record.action != id);
        if let Some(trigger) = change.trigger {
            candidate
                .shortcuts
                .push(rio_backend::config::bindings::UiShortcut {
                    action: id,
                    trigger,
                });
        }
        let config = candidate.apply_to(&self.base_config);
        let snapshot = match crate::bindings::registry::build(&config) {
            Ok(snapshot) => snapshot,
            Err(_) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.renderer.command_palette.shortcut_save_failed("Shortcut conflicts with current configuration; choose another combination");
                    route.request_redraw();
                }
                return;
            }
        };
        self.user_preferences = candidate;
        // Preserve the prepared theme/font configuration. This transaction changes
        // only bindings, not window geometry, session state or OS registrations.
        self.config.bindings = config.bindings;
        for route in self.router.routes.values_mut() {
            route
                .window
                .screen
                .update_bindings(&self.config, snapshot.clone());
            route.request_redraw();
        }
        self.refresh_settings_catalogs();
        let revision =
            self.queue_preference_write(settings::PreferenceWriteKind::Settings);
        if let Some(route) = self.router.routes.get_mut(&window_id) {
            let palette = &mut route.window.screen.renderer.command_palette;
            if revision == 0 {
                palette.shortcut_save_failed(
                    "Active this session only; settings could not be queued",
                );
            } else {
                palette.shortcut_save_started(revision);
            }
        }
    }

    fn finish_shortcut_writes(&mut self) {
        if let Some((revision, result)) = self.preference_writer.completion() {
            for route in self.router.routes.values_mut() {
                route
                    .window
                    .screen
                    .settings_view
                    .save_completed(revision, result.is_ok());
                if route.window.screen.settings_view.is_open() {
                    route.request_overlay_redraw();
                }
                if route
                    .window
                    .screen
                    .renderer
                    .command_palette
                    .shortcut_write_finished(revision, result.is_ok())
                {
                    route.request_redraw();
                }
            }
        }
    }

    fn report_preference_write_failure(&mut self) {
        let Some(error) = self.preference_writer.take_error() else {
            return;
        };
        let report = preference_warning(error, false);
        for route in self.router.routes.values_mut() {
            // The editor already shows the exact save outcome. Do not stack
            // another modal over its retry and reset controls.
            if route
                .window
                .screen
                .renderer
                .command_palette
                .is_editing_shortcut()
                || route.window.screen.settings_view.is_open()
            {
                continue;
            }
            route.report_error(&report);
            route.request_redraw();
        }
    }

    fn skip_window_event(event: &WindowEvent) -> bool {
        matches!(
            event,
            WindowEvent::KeyboardInput {
                is_synthetic: true,
                ..
            } | WindowEvent::ActivationTokenDone { .. }
                | WindowEvent::DoubleTapGesture { .. }
                | WindowEvent::TouchpadPressure { .. }
                | WindowEvent::RotationGesture { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::AxisMotion { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::HoveredFileCancelled
                | WindowEvent::Destroyed
                | WindowEvent::HoveredFile(_)
                | WindowEvent::Moved(_)
        )
    }

    fn handle_audio_bell(&mut self) {
        #[cfg(target_os = "macos")]
        {
            // Use system bell sound on macOS
            unsafe {
                #[link(name = "AppKit", kind = "framework")]
                extern "C" {
                    fn NSBeep();
                }
                NSBeep();
            }
        }

        #[cfg(target_os = "windows")]
        {
            // Use MessageBeep on Windows with MB_OK (0x00000000) for default beep
            unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(0x00000000);
            }
        }

        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            #[cfg(feature = "audio")]
            {
                std::thread::spawn(|| {
                    if let Err(e) = play_bell_sound() {
                        tracing::warn!("Failed to play bell sound: {}", e);
                    }
                });
            }
            #[cfg(not(feature = "audio"))]
            {
                tracing::debug!("Audio bell requested but audio feature is not enabled");
            }
        }
    }

    fn handle_desktop_notification(&self, title: &str, body: &str) {
        rio_notifier::send_notification(NOTIFICATION_IDENTITY, title, body);
    }

    pub fn run(
        &mut self,
        event_loop: EventLoop<EventPayload>,
    ) -> Result<(), Box<dyn Error>> {
        let result = event_loop.run_app(self);
        result.map_err(Into::into)
    }
}

impl Application<'_> {
    /// Drop one window route and all route-scoped timers it owns. This is the
    /// only application-level per-window destruction path; explicit Quit is
    /// deliberately separate and remains process-wide.
    fn close_window_route(&mut self, window_id: rio_backend::event::WindowId) -> bool {
        if self.router.routes.len() == 1 {
            self.checkpoint_recovery(true);
        }
        self.recovery_window_closed(window_id);
        let (route_ids, shutdown_requests) = self
            .router
            .routes
            .get(&window_id)
            .map(|route| {
                // Native destruction can be queued behind the final callback.
                // Dismiss the confirmed window before any destructor can wait.
                route.window.winit_window.set_visible(false);
                let manager = &route.window.screen.context_manager;
                (manager.route_ids(), manager.request_pty_shutdown())
            })
            .unwrap_or_default();
        let Some(route) = self.router.remove_window(window_id) else {
            return false;
        };
        for route_id in route_ids {
            self.scheduler.unschedule_window(route_id);
        }
        drop(route);
        tracing::debug!(shutdown_requests, "window PTY shutdown broadcast completed");
        true
    }

    fn finish_configuration_creation(&mut self) {
        let Some(completion) = self.router.config_creation.take_completion() else {
            return;
        };
        if let Some(route) = self.router.routes.get_mut(&completion.window) {
            if completion.applies_to(
                completion.window,
                &route.welcome_identity,
                route.path == RoutePath::Welcome,
            ) {
                route.clear_errors();
                if let Some(Err(error)) = completion.outcome {
                    route.report_error(&rio_backend::error::RioError {
                        report: rio_backend::error::RioErrorType::InitializationError(
                            error.to_string(),
                        ),
                        level: rio_backend::error::RioErrorLevel::Error,
                    });
                }
                route.request_overlay_redraw();
            }
        }
        // Other Welcome windows may have displayed the shared busy state.
        for route in self.router.routes.values_mut() {
            if route.path == RoutePath::Welcome {
                route.request_overlay_redraw();
            }
        }
    }

    fn request_application_exit(&mut self, event_loop: &ActiveEventLoop) {
        self.checkpoint_recovery(true);
        self.recovery.cancel();
        self.router.config_creation.request_shutdown();
        self.router.hide_windows_for_exit();
        let shutdown_requests = self.router.request_pty_shutdown();
        tracing::debug!(
            shutdown_requests,
            "application PTY shutdown broadcast completed"
        );
        event_loop.exit();
    }

    fn close_window_and_maybe_exit(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: rio_backend::event::WindowId,
    ) {
        if self.close_window_route(window_id) && self.router.routes.is_empty() {
            event_loop.exit();
        }
    }

    /// Register a system-wide hotkey for every `ToggleQuake` binding
    /// in the config, so the quake window opens while Automexia is
    /// unfocused. No-op when quake is not bound; pure Wayland has no
    /// global hotkey API, the compositor keybinding + a regular
    /// binding cover it there.
    fn setup_quake_hotkey(&mut self) {
        if runs_apart() {
            return;
        }
        let typed_triggers = crate::bindings::registry::build(&self.config)
            .ok()
            .flatten()
            .map(|snapshot| snapshot.global_quake_triggers())
            .unwrap_or_default();
        match crate::global_hotkey::setup(
            self.event_proxy.clone(),
            &self.config.bindings.keys,
            &typed_triggers,
        ) {
            Ok(hotkeys) => self.global_hotkey = hotkeys,
            Err(error) => tracing::warn!("{error}"),
        }
    }

    fn replace_quake_hotkeys(
        &mut self,
        keys: &[rio_backend::config::bindings::KeyBinding],
        typed_triggers: &[String],
    ) -> Result<(), String> {
        if runs_apart() {
            return Ok(());
        }
        if let Some(hotkeys) = self.global_hotkey.as_mut() {
            hotkeys.try_replace(keys, typed_triggers)?;
            if hotkeys.is_empty() {
                self.global_hotkey = None;
            }
        } else {
            self.global_hotkey = crate::global_hotkey::setup(
                self.event_proxy.clone(),
                keys,
                typed_triggers,
            )?;
        }
        Ok(())
    }

    /// The monitor the quake window should drop down on: the one
    /// under the mouse cursor where the platform can tell us, the
    /// primary monitor otherwise.
    fn quake_monitor(
        &self,
        event_loop: &ActiveEventLoop,
    ) -> Option<rio_window::monitor::MonitorHandle> {
        event_loop
            .cursor_monitor()
            .or_else(|| event_loop.primary_monitor())
    }

    /// Anchor the quake window to the top of `monitor`, horizontally
    /// centered, sized by the configured percentages, then show it.
    fn show_quake_window(
        &mut self,
        id: rio_backend::event::WindowId,
        event_loop: &ActiveEventLoop,
    ) {
        #[cfg(target_os = "macos")]
        {
            self.quake_previous_app =
                rio_window::platform::macos::frontmost_application_pid();
        }

        let Some(route) = self.router.routes.get(&id) else {
            return;
        };
        let window = &route.window.winit_window;
        if let Some(monitor) = self.quake_monitor(event_loop) {
            let msize = monitor.size();
            let mpos = monitor.position();
            let width = (msize.width as f32
                * self.config.window.quake_width_percentage.clamp(0.1, 1.0))
                as u32;
            let height = (msize.height as f32
                * self.config.window.quake_height_percentage.clamp(0.1, 1.0))
                as u32;
            let x = mpos.x + (msize.width.saturating_sub(width) / 2) as i32;
            #[cfg(target_os = "macos")]
            {
                let scale = monitor.scale_factor();
                let size: rio_window::dpi::LogicalSize<f64> =
                    rio_window::dpi::PhysicalSize::new(width, height).to_logical(scale);
                let pos: rio_window::dpi::LogicalPosition<f64> =
                    rio_window::dpi::PhysicalPosition::new(x, mpos.y).to_logical(scale);
                let _ = window.request_inner_size(size);
                window.set_outer_position(pos);
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = window.request_inner_size(rio_window::dpi::PhysicalSize::new(
                    width, height,
                ));
                window.set_outer_position(rio_window::dpi::PhysicalPosition::new(
                    x, mpos.y,
                ));
            }
        }
        window.set_visible(true);
        window.focus_window();
    }

    /// Show, focus or hide the quake window; create it on first use.
    fn toggle_quake_window(&mut self, event_loop: &ActiveEventLoop) {
        let quake_id = self
            .router
            .quake_window_id
            .filter(|id| self.router.routes.contains_key(id));

        let Some(id) = quake_id else {
            self.router.quake_window_id = None;
            self.router.create_quake_window(
                event_loop,
                self.event_proxy.clone(),
                &self.config,
            );
            if let Some(id) = self.router.quake_window_id {
                self.show_quake_window(id, event_loop);
            }
            return;
        };

        if let Some(route) = self.router.routes.get_mut(&id) {
            let window = &route.window.winit_window;
            let visible = window.is_visible().unwrap_or(true);
            if !visible {
                self.show_quake_window(id, event_loop);
            } else if window.has_focus() {
                window.set_visible(false);
                #[cfg(target_os = "macos")]
                if let Some(pid) = self.quake_previous_app.take() {
                    rio_window::platform::macos::activate_application(pid);
                }
            } else {
                self.show_quake_window(id, event_loop);
            }
        }
    }
}

impl ApplicationHandler<EventPayload> for Application<'_> {
    fn resumed(&mut self, _active_event_loop: &ActiveEventLoop) {}

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::MacOSQuit {
            let target = self
                .router
                .get_focused_route()
                .or_else(|| {
                    self.router
                        .routes
                        .iter()
                        .find(|(_, route)| {
                            route.window.winit_window.is_visible() != Some(false)
                                && route.window.winit_window.is_minimized() != Some(true)
                        })
                        .map(|(id, _)| *id)
                })
                .or_else(|| self.router.routes.keys().next().copied());
            if close_requires_confirmation(
                CloseIntent::Application,
                self.config.confirm_before_quit,
            ) {
                if let Some(route) = target.and_then(|id| self.router.routes.get_mut(&id))
                {
                    if route.window.screen.renderer.confirm_quit.is_recovery() {
                        self.request_application_exit(event_loop);
                        return;
                    }
                    route.window.winit_window.set_visible(true);
                    route.window.winit_window.set_minimized(false);
                    route.window.winit_window.focus_window();
                    if !route.window.screen.renderer.confirm_quit.is_confirming() {
                        route.confirm_quit();
                    }
                    return;
                }
            }
            self.request_application_exit(event_loop);
            return;
        }
        if cause != StartCause::Init
            && cause != StartCause::CreateWindow
            && cause != StartCause::MacOSReopen
        {
            return;
        }

        if cause == StartCause::MacOSReopen && !self.router.routes.is_empty() {
            // Reopen (dock click) with every window minimized should
            // restore one; otherwise clicking the dock icon does
            // nothing at all.
            let all_minimized = self
                .router
                .routes
                .values()
                .all(|route| route.window.winit_window.is_minimized() == Some(true));
            if all_minimized {
                if let Some(route) = self.router.routes.values().next() {
                    route.window.winit_window.set_minimized(false);
                    route.window.winit_window.focus_window();
                }
            }
            return;
        }

        #[cfg(all(
            any(feature = "x11", feature = "wayland"),
            unix,
            not(any(target_os = "redox", target_family = "wasm", target_os = "macos"))
        ))]
        if cause == StartCause::Init
            && self.config.adaptive_colors.is_some()
            && self.config.force_theme.is_none()
        {
            use rio_window::platform::linux::ActiveEventLoopExtLinux;
            event_loop.start_system_theme_monitor();
        }

        let theme = self
            .config
            .force_theme
            .map(|t| t.to_window_theme())
            .or_else(|| event_loop.system_theme());
        update_colors_based_on_theme(&mut self.config, theme);

        let mut startup_config = self.config.clone();
        startup_config.defer_initial_pty = (cause == StartCause::Init
            && self.recovery.defers_startup())
            || (cause == StartCause::MacOSReopen && self.recovery.reopen());
        let window_id = self.router.create_window(
            event_loop,
            self.event_proxy.clone(),
            &startup_config,
            None,
            self.app_id.as_deref(),
        );
        // Windows gives a process that it starts for another program no right
        // to come to the front, yet the person has just started that program.
        if cause == StartCause::Init
            && crate::automexia::default_terminal::hosts_handoff()
        {
            if let Some(route) = self.router.routes.get(&window_id) {
                route.window.winit_window.focus_window();
            }
        }
        if startup_config.defer_initial_pty {
            self.recovery.window = self.router.routes.keys().next().copied();
            if let Some(route) = self
                .recovery
                .window
                .and_then(|window| self.router.routes.get_mut(&window))
            {
                route
                    .window
                    .screen
                    .renderer
                    .confirm_quit
                    .show_recovery(!self.recovery.choice_ready());
                route.request_redraw();
            }
        }

        if cause == StartCause::Init {
            self.setup_quake_hotkey();
        }

        // Refresh titles and the focused window's passive status clock every 2s.
        let timer_id = TimerId::new(Topic::UpdateTitles, 0);
        if !self.scheduler.scheduled(timer_id) {
            self.scheduler.schedule(
                EventPayload::new(RioEventType::Rio(RioEvent::UpdateTitles), unsafe {
                    rio_window::window::WindowId::dummy().into()
                }),
                Duration::from_secs(2),
                true,
                timer_id,
            );
        }

        let timer_id = TimerId::new(Topic::UpdateCheck, 0);
        if self.update_checks.is_some() && !self.scheduler.scheduled(timer_id) {
            self.scheduler.schedule(
                EventPayload::new(RioEventType::Rio(RioEvent::UpdateCheckTick), unsafe {
                    rio_window::window::WindowId::dummy().into()
                }),
                crate::automexia::update_background::TICK,
                true,
                timer_id,
            );
        }

        tracing::info!("Initialisation complete");
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: EventPayload) {
        // Drain before window lookup: a closed target must not strand the one
        // app-wide operation or prevent another Welcome route from retrying.
        self.finish_configuration_creation();
        self.finish_font_preparation(event_loop);
        self.finish_theme_work(event_loop);
        self.finish_profile_work(event_loop);
        let window_id = event.window_id;
        match event.payload {
            #[cfg(windows)]
            RioEventType::Rio(RioEvent::WslSetupHint { route, receipt }) => {
                // A bare `wsl` accepted at an integrated Windows prompt.
                crate::automexia::wsl::keep_warm::note_used(
                    crate::automexia::wsl::keep_warm::Target::Default,
                );
                self.start_wsl_setup(window_id, route, None, Some(receipt), false);
            }
            #[cfg(windows)]
            RioEventType::Rio(RioEvent::WslShutdown) => {
                // `wsl --shutdown` accepted at an integrated Windows prompt:
                // let go of what keeps WSL running before the command stops it.
                crate::automexia::wsl::keep_warm::release_for_stop();
            }
            #[cfg(windows)]
            RioEventType::Rio(RioEvent::WslSetupResponse { route, choice }) => {
                self.handle_wsl_setup_response(window_id, route, choice);
            }
            RioEventType::Rio(RioEvent::Render) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    // Skip rendering for unfocused windows if configured
                    if self.config.renderer.disable_unfocused_render
                        && !route.window.is_focused
                    {
                        return;
                    }

                    // Skip rendering for occluded windows if configured, unless we need to render after occlusion
                    if self.config.renderer.disable_occluded_render
                        && route.window.is_occluded
                        && !route.window.needs_render_after_occlusion
                    {
                        return;
                    }

                    // Clear the one-time render flag if it was set
                    if route.window.needs_render_after_occlusion {
                        route.window.needs_render_after_occlusion = false;
                    }

                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::RenderRoute(route_id)) => {
                if self.config.renderer.strategy.is_event_based() {
                    if let Some(route) = self.router.routes.get_mut(&window_id) {
                        let suppress_unfocused =
                            self.config.renderer.disable_unfocused_render
                                && !route.window.is_focused;
                        let suppress_occluded =
                            self.config.renderer.disable_occluded_render
                                && route.window.is_occluded
                                && !route.window.needs_render_after_occlusion;
                        let pending =
                            route.window.screen.ctx_mut().get_by_route_id(route_id).map(
                                |context| &mut context.renderable_content.pending_update,
                            );
                        match prepare_route_redraw(
                            pending,
                            suppress_unfocused,
                            suppress_occluded,
                        ) {
                            RouteRedrawDecision::Unfocused => {
                                if route.window.screen.renderer.scrollbar.needs_redraw() {
                                    route.request_redraw();
                                }
                                return;
                            }
                            RouteRedrawDecision::Occluded => return,
                            RouteRedrawDecision::Ready => {}
                        }

                        // Clear the one-time render flag if it was set
                        if route.window.needs_render_after_occlusion {
                            route.window.needs_render_after_occlusion = false;
                        }

                        // Check if we need to throttle based on timing
                        if let Some(wait_duration) = route.window.wait_until() {
                            // We need to wait before rendering again
                            let timer_id = TimerId::new(Topic::RenderRoute, route_id);
                            let event = EventPayload::new(
                                RioEventType::Rio(RioEvent::Render),
                                window_id,
                            );

                            self.scheduler.schedule_earliest(
                                event,
                                wait_duration,
                                timer_id,
                            );
                        } else {
                            // We can render immediately
                            route.request_redraw();
                        }
                    }
                }
            }

            RioEventType::Rio(RioEvent::TerminalDamaged(route_id)) => {
                if self.config.renderer.strategy.is_event_based() {
                    if let Some(route) = self.router.routes.get_mut(&window_id) {
                        let suppress_unfocused =
                            self.config.renderer.disable_unfocused_render
                                && !route.window.is_focused;
                        let suppress_occluded =
                            self.config.renderer.disable_occluded_render
                                && route.window.is_occluded
                                && !route.window.needs_render_after_occlusion;

                        if let Some(context) =
                            route.window.screen.ctx_mut().get_by_route_id(route_id)
                        {
                            if prepare_route_redraw(
                                Some(&mut context.renderable_content.pending_update),
                                suppress_unfocused,
                                suppress_occluded,
                            ) == RouteRedrawDecision::Ready
                            {
                                route.request_redraw();
                            }
                        }
                    }
                }
            }
            RioEventType::Rio(RioEvent::UpdateGraphics { route_id, queues }) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    // Process graphics directly in sugarloaf
                    let sugarloaf = &mut route.window.screen.sugarloaf;

                    // Atlas graphics (sixel/iTerm2) share the per-image
                    // texture store with kitty images, in a disjoint key
                    // namespace.
                    for graphic_data in queues.pending {
                        let key = crate::renderer::atlas_image_key(graphic_data.id.get());
                        sugarloaf.image_data.insert(
                            key,
                            rio_backend::sugarloaf::GraphicDataEntry::from_graphic_data(
                                graphic_data,
                            ),
                        );
                    }

                    // Image textures (kitty) → separate store, no clone
                    for (image_id, graphic_data) in queues.pending_images {
                        sugarloaf.image_data.insert(
                            crate::renderer::kitty_image_key(image_id),
                            rio_backend::sugarloaf::GraphicDataEntry::from_graphic_data(
                                graphic_data,
                            ),
                        );
                    }

                    // Removals arrive as final image keys (atlas refs
                    // dropped off scrollback, kitty evictions) and free
                    // both the pixel store and the cached GPU texture.
                    for key in queues.remove_queue {
                        sugarloaf.remove_image(key);
                    }

                    // Mark the panel dirty: the renderer skips non-dirty
                    // panels, so a bare redraw after the pixels arrive
                    // would no-op and leave the image blank until the
                    // next unrelated damage.
                    if let Some(context) =
                        route.window.screen.ctx_mut().get_by_route_id(route_id)
                    {
                        context.renderable_content.pending_update.set_dirty();
                    }

                    // Request a redraw to display the updated graphics
                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::PrepareUpdateConfig) => {
                let timer_id = TimerId::new(Topic::UpdateConfig, 0);
                let event = EventPayload::new(
                    RioEventType::Rio(RioEvent::UpdateConfig),
                    window_id,
                );

                if !self.scheduler.scheduled(timer_id) {
                    self.scheduler.schedule(
                        event,
                        Duration::from_millis(250),
                        false,
                        timer_id,
                    );
                }
            }
            RioEventType::Rio(RioEvent::ReportToAssistant(error)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.report_error(&error);
                }
            }
            RioEventType::Rio(RioEvent::UpdateConfig) => {
                let base_config = match prepare_runtime_config_reload(
                    crate::automexia::theme::load_config(),
                ) {
                    RuntimeConfigReload::Apply(config) => *config,
                    RuntimeConfigReload::KeepLastGood(error) => {
                        // A malformed config or theme is diagnostic-only. Keep
                        // the complete live config, bindings, fonts, hotkeys,
                        // windows, and PTYs unchanged until a valid file loads.
                        for route in self.router.routes.values_mut() {
                            route.report_error(&error.to_owned().into());
                            route.request_redraw();
                        }
                        return;
                    }
                };
                let mut config = self.user_preferences.apply_to(&base_config);
                crate::automexia::general_preferences::retain_restart_settings(
                    &self.config,
                    &mut config,
                );

                let system_theme = event_loop.system_theme();
                let theme = config
                    .force_theme
                    .map(|theme| theme.to_window_theme())
                    .or(system_theme);
                update_colors_based_on_theme(&mut config, theme);

                let has_font_updates = self.config.fonts != config.fonts;
                let has_binding_updates = self.config.bindings != config.bindings
                    || self.config.keyboard.binding_profile
                        != config.keyboard.binding_profile
                    || self.config.keyboard.binding_strict
                        != config.keyboard.binding_strict;
                let prepared_binding_registry = if has_binding_updates {
                    match crate::bindings::registry::build(&config) {
                        Ok(snapshot) => Some(snapshot),
                        Err(error) => {
                            let report = rio_backend::error::RioError {
                                level: rio_backend::error::RioErrorLevel::Warning,
                                report: rio_backend::error::RioErrorType::InvalidConfigurationFormat(
                                    format!(
                                        "keybinding profile preparation failed: {error}. The last known-good configuration remains active."
                                    ),
                                ),
                            };
                            for route in self.router.routes.values_mut() {
                                route.report_error(&report);
                                route.request_redraw();
                            }
                            return;
                        }
                    }
                } else {
                    None
                };

                let prepared_font_library = match prepare_runtime_font_reload(
                    has_font_updates,
                    config.fonts.to_owned(),
                ) {
                    Ok(font_library) => font_library,
                    Err(fonts_not_found) => {
                        // Font preparation is part of the candidate
                        // transaction. A missing requested face must not swap
                        // the live config or partially rebuild any window.
                        for route in self.router.routes.values_mut() {
                            route
                                .window
                                .screen
                                .context_manager
                                .report_error_fonts_not_found(fonts_not_found.clone());
                            route.request_redraw();
                        }
                        return;
                    }
                };

                if has_binding_updates {
                    let typed_triggers = prepared_binding_registry
                        .as_ref()
                        .and_then(|snapshot| snapshot.as_ref())
                        .map(|snapshot| snapshot.global_quake_triggers())
                        .unwrap_or_default();
                    if let Err(error) =
                        self.replace_quake_hotkeys(&config.bindings.keys, &typed_triggers)
                    {
                        let report = rio_backend::error::RioError {
                            level: rio_backend::error::RioErrorLevel::Warning,
                            report: rio_backend::error::RioErrorType::InvalidConfigurationFormat(
                                format!(
                                    "global hotkey preparation failed: {error}. The last known-good configuration remains active."
                                ),
                            ),
                        };
                        for route in self.router.routes.values_mut() {
                            route.report_error(&report);
                            route.request_redraw();
                        }
                        return;
                    }
                }

                if let Some(font_library) = prepared_font_library {
                    *self.router.font_library = font_library;
                }
                self.base_config = base_config;
                self.config = config;
                self.publish_git_changes_marker();

                for route in self.router.routes.values_mut() {
                    route.update_config(
                        &self.config,
                        &self.router.font_library,
                        has_font_updates,
                        prepared_binding_registry.clone().unwrap_or(None),
                        has_binding_updates,
                    );
                    route.window.configure_window(&self.config);
                    route.clear_errors();
                    route.request_redraw();
                }
                self.refresh_settings_catalogs();
            }
            RioEventType::Rio(RioEvent::Exit | RioEvent::Quit) => {
                let should_exit =
                    if let Some(route) = self.router.routes.get_mut(&window_id) {
                        if close_requires_confirmation(
                            CloseIntent::Application,
                            self.config.confirm_before_quit,
                        ) && !route.window.screen.renderer.confirm_quit.is_confirming()
                        {
                            route.confirm_quit();
                            false
                        } else {
                            true
                        }
                    } else {
                        false
                    };
                if should_exit {
                    self.request_application_exit(event_loop);
                }
            }
            RioEventType::Rio(RioEvent::GlyphProtocolInstalled {
                route_id,
                registry,
            }) => {
                if let Some(route) = self.router.routes.get(&window_id) {
                    route
                        .window
                        .screen
                        .sugarloaf
                        .font_library()
                        .install_glyph_registry(route_id, registry);
                }
            }
            RioEventType::Rio(RioEvent::GlyphProtocolQuery { route_id, cp }) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    use rio_backend::ansi::glyph_protocol::{
                        format_query_response, QueryStatus,
                    };
                    let library = route.window.screen.sugarloaf.font_library();
                    let in_glossary = library
                        .glyph_registry_for(route_id)
                        .is_some_and(|r| r.contains(cp));
                    let in_system = library.covers_codepoint(cp);
                    let status = match (in_glossary, in_system) {
                        (true, true) => QueryStatus::Both,
                        (true, false) => QueryStatus::Glossary,
                        (false, true) => QueryStatus::System,
                        (false, false) => QueryStatus::Free,
                    };
                    let resp = format_query_response(cp, status);
                    if let Some(context) = route
                        .window
                        .screen
                        .context_manager
                        .get_by_route_id(route_id)
                    {
                        context.messenger.send_reply(resp.into_bytes());
                    }
                }
            }
            RioEventType::Rio(RioEvent::ChildExited(route_id, raw_status)) => {
                #[cfg(windows)]
                self.finish_wsl_install(window_id, route_id, raw_status);
                self.recovery_child_exited(window_id);
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    if route
                        .window
                        .screen
                        .context_manager
                        .end_program_status(route_id)
                    {
                        route.request_overlay_redraw();
                    }
                }
                let notification =
                    self.router.routes.get_mut(&window_id).and_then(|route| {
                        route
                            .window
                            .screen
                            .context_manager
                            .reconcile_managed_child_exit(route_id, raw_status)
                    });
                if let Some(notification) = notification {
                    self.handle_desktop_notification(
                        notification.title,
                        notification.body,
                    );
                }
                // Before the CloseTerminal that follows for the same session.
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    let manager = &mut route.window.screen.context_manager;
                    manager.hold_failed_exit(route_id, raw_status);
                }
            }
            RioEventType::Rio(RioEvent::CloseTerminal(route_id)) => {
                let should_close_window =
                    self.router.routes.get_mut(&window_id).is_some_and(|route| {
                        route
                            .window
                            .screen
                            .sugarloaf
                            .font_library()
                            .remove_glyph_registry(route_id);

                        let should_close = route
                            .window
                            .screen
                            .context_manager
                            .should_close_context_manager(
                                route_id,
                                &mut route.window.screen.sugarloaf,
                            );
                        if !should_close {
                            route.window.screen.resize_top_or_bottom_line();
                        }
                        should_close
                    });

                // The terminal route may already have been removed from the
                // context manager, so cancel its timers explicitly before the
                // centralized whole-window teardown handles remaining routes.
                self.scheduler.unschedule_window(route_id);
                if should_close_window {
                    self.close_window_and_maybe_exit(event_loop, window_id);
                }
            }
            RioEventType::Rio(RioEvent::CursorBlinkingChange) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::CursorBlinkingChangeOnRoute(route_id)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    if route_id == route.window.screen.ctx().current_route() {
                        // Cursor blink toggles the cursor sprite (a
                        // separate quad), not cell content — so we
                        // signal `CursorOnly` and the GPU emit skips
                        // per-row rebuild while the cursor uniform
                        // updates downstream.
                        route
                            .window
                            .screen
                            .ctx_mut()
                            .current_mut()
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::CursorOnly,
                            );

                        route.request_redraw();
                    }
                }
            }
            RioEventType::Rio(RioEvent::ProgressReport(report)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    if let Some(island) = &mut route.window.screen.renderer.island {
                        island.set_progress_report(report);
                        route.request_redraw();
                    }
                }
            }
            RioEventType::Rio(RioEvent::ProgramStatus(route_id)) => {
                self.program_status_in_pane(window_id, route_id);
            }
            RioEventType::Rio(RioEvent::CommandFinished {
                route_id,
                elapsed_ms,
                exit_code,
            }) => {
                self.command_finished_in_pane(window_id, route_id, elapsed_ms, exit_code);
            }
            RioEventType::Rio(RioEvent::SelectionScrollTick) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.selection_scroll_tick();
                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::Bell(route_id)) => {
                // Handle audio bell
                if self.config.bell.audio {
                    self.handle_audio_bell();
                }
                self.bell_in_pane(window_id, route_id);
            }
            RioEventType::Rio(RioEvent::DesktopNotification { title, body }) => {
                // Output must not interrupt someone already looking at the
                // window; it only notifies about a window in the background.
                let focused = self
                    .router
                    .routes
                    .get(&window_id)
                    .map(|route| route.window.is_focused);
                if rio_backend::config::notifications::admits_output_notification(
                    &self.config.notifications,
                    focused,
                ) {
                    self.handle_desktop_notification(&title, &body);
                }
            }
            RioEventType::Rio(RioEvent::PrepareRender(millis)) => {
                if let Some(route) = self.router.routes.get(&window_id) {
                    let timer_id = TimerId::new(
                        Topic::Render,
                        route.window.screen.ctx().current_route(),
                    );
                    let event =
                        EventPayload::new(RioEventType::Rio(RioEvent::Render), window_id);

                    self.scheduler.schedule_earliest(
                        event,
                        Duration::from_millis(millis),
                        timer_id,
                    );
                }
            }
            RioEventType::Rio(RioEvent::PrepareRenderOnRoute(millis, route_id)) => {
                let timer_id = TimerId::new(Topic::ScheduledRenderRoute, route_id);
                let event = EventPayload::new(
                    RioEventType::Rio(RioEvent::RenderRoute(route_id)),
                    window_id,
                );

                self.scheduler.schedule_earliest(
                    event,
                    Duration::from_millis(millis),
                    timer_id,
                );
            }
            RioEventType::Rio(RioEvent::BlinkCursor(millis, route_id)) => {
                let timer_id = TimerId::new(Topic::CursorBlinking, route_id);
                let event = EventPayload::new(
                    RioEventType::Rio(RioEvent::CursorBlinkingChangeOnRoute(route_id)),
                    window_id,
                );

                if !self.scheduler.scheduled(timer_id) {
                    self.scheduler.schedule(
                        event,
                        Duration::from_millis(millis),
                        false,
                        timer_id,
                    );
                }
            }
            RioEventType::Rio(RioEvent::Title(title)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.set_window_title(&title);
                }
            }
            RioEventType::Rio(RioEvent::TitleWithSubtitle(title, subtitle)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.set_window_title(&title);
                    route.set_window_subtitle(&subtitle);
                }
            }
            RioEventType::Rio(RioEvent::UpdateTitles) => {
                self.router.update_titles();
                self.checkpoint_recovery(false);
                self.report_preference_write_failure();
            }
            RioEventType::Rio(RioEvent::MouseCursorDirty) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.reset_mouse();
                    route.window.screen.mark_dirty();
                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::Scroll(scroll)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    let mut terminal = route
                        .window
                        .screen
                        .context_manager
                        .current_mut()
                        .terminal
                        .lock();
                    terminal.scroll_display(scroll);
                    drop(terminal);
                }
            }
            RioEventType::Rio(RioEvent::ClipboardStore(route_id, target, text)) => {
                // The terminal sends this only when writes are allowed. Check
                // again here, where the setting and the focus are current.
                if let Some(route) = self.router.routes.get(&window_id) {
                    if admits_program_clipboard_write(
                        self.config.program_clipboard_write,
                        route.window.is_focused,
                        route.window.screen.context_manager.current().route_id,
                        route_id,
                    ) {
                        self.router.clipboard.set(target, text);
                    }
                }
            }
            RioEventType::Rio(RioEvent::ClipboardLoad(..)) => {
                // Output never reads the desktop clipboard. Explicit paste uses
                // its own user-action and live-route checks.
            }
            RioEventType::Rio(RioEvent::PtyWrite(route_id, text)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    // Route reply bytes (CSI / OSC responses) back to the
                    // PTY of the panel that emitted them, not whichever
                    // panel happens to be focused.
                    if let Some(context) = route
                        .window
                        .screen
                        .context_manager
                        .get_by_route_id(route_id)
                    {
                        context.messenger.send_reply(text.into_bytes());
                    }
                }
            }
            RioEventType::Rio(RioEvent::TextAreaSizeRequest(route_id, format)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    if let Some(context) = route
                        .window
                        .screen
                        .context_manager
                        .get_by_route_id(route_id)
                    {
                        let dimension = context.dimension;
                        let text = format(crate::renderer::utils::terminal_dimensions(
                            &dimension,
                        ));
                        context.messenger.send_reply(text.into_bytes());
                    }
                }
            }
            RioEventType::Rio(RioEvent::ColorSchemeRequest(route_id)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    let scheme = route.window.screen.color_scheme();
                    // Answer on the PTY that asked, not the focused one.
                    if let Some(context) = route
                        .window
                        .screen
                        .context_manager
                        .get_by_route_id(route_id)
                    {
                        context.messenger.send_reply(scheme.report().as_bytes());
                    }
                }
            }
            RioEventType::Rio(RioEvent::ColorRequest(route_id, index, format)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    // Read the originating panel's terminal colors and
                    // route the reply back to that same panel — color
                    // theme overrides via OSC 4 / OSC 10-19 are
                    // per-context, so reading from `current()` would
                    // mis-report when the user has focused a different
                    // split mid-flight.
                    let renderer_color = route.window.screen.renderer.colors[index];
                    let Some(context) = route
                        .window
                        .screen
                        .context_manager
                        .get_by_route_id(route_id)
                    else {
                        return;
                    };
                    let terminal = context.terminal.lock();
                    let color: ColorRgb = match terminal.colors()[index] {
                        Some(color) => ColorRgb::from_color_arr(color),
                        // Ignore cursor color requests unless it was changed.
                        None if index
                            == crate::crosswords::NamedColor::Cursor as usize =>
                        {
                            return
                        }
                        None => ColorRgb::from_color_arr(renderer_color),
                    };
                    drop(terminal);

                    context.messenger.send_reply(format(color).into_bytes());
                }
            }
            RioEventType::Rio(RioEvent::CreateWindow) => {
                self.router.create_window(
                    event_loop,
                    self.event_proxy.clone(),
                    &self.config,
                    None,
                    self.app_id.as_deref(),
                );
            }
            RioEventType::Rio(RioEvent::ToggleQuake) => {
                self.toggle_quake_window(event_loop);
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::CreateNativeTab(working_dir_overwrite)) => {
                if let Some(route) = self.router.routes.get(&window_id) {
                    // This case happens only for native tabs
                    // every time that a new tab is created through context
                    // it also reaches for the foreground process path if
                    // config.use_current_path is true
                    // For these case we need to make a workaround
                    let config = if working_dir_overwrite.is_some() {
                        rio_backend::config::Config {
                            working_dir: working_dir_overwrite,
                            ..self.config.clone()
                        }
                    } else {
                        self.config.clone()
                    };

                    self.router.create_native_tab(
                        event_loop,
                        self.event_proxy.clone(),
                        &config,
                        Some(&route.window.winit_window.tabbing_identifier()),
                        None,
                    );
                }
            }
            RioEventType::Rio(RioEvent::CreateConfigEditor) => {
                if self.config.navigation.open_config_with_split {
                    self.router.open_config_split(&self.config);
                } else {
                    self.router.open_config_window(
                        event_loop,
                        self.event_proxy.clone(),
                        &self.config,
                    );
                }
            }
            RioEventType::Rio(RioEvent::CloseWindow) => {
                let recovering =
                    self.router.routes.get(&window_id).is_some_and(|route| {
                        route.window.screen.renderer.confirm_quit.is_recovery()
                    });
                let agreed =
                    self.router.routes.get_mut(&window_id).is_some_and(|route| {
                        route.window.screen.take_window_close_agreement()
                    });
                if close_requires_confirmation(
                    CloseIntent::Window {
                        window_count: self.router.routes.len(),
                    },
                    self.config.confirm_before_quit && !recovering && !agreed,
                ) {
                    if let Some(route) = self.router.routes.get_mut(&window_id) {
                        route.confirm_quit();
                    }
                } else {
                    self.close_window_and_maybe_exit(event_loop, window_id);
                }
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::SelectNativeTabByIndex(tab_index)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.winit_window.select_tab_at_index(tab_index);
                }
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::SelectNativeTabLast) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route
                        .window
                        .winit_window
                        .select_tab_at_index(route.window.winit_window.num_tabs() - 1);
                }
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::SelectNativeTabNext) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.winit_window.select_next_tab();
                }
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::SelectNativeTabPrev) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.winit_window.select_previous_tab();
                }
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::Hide) => {
                event_loop.hide_application();
            }
            #[cfg(target_os = "macos")]
            RioEventType::Rio(RioEvent::HideOtherApplications) => {
                event_loop.hide_other_applications();
            }
            RioEventType::Rio(RioEvent::Minimize(set_minimize)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.winit_window.set_minimized(set_minimize);
                }
            }
            RioEventType::Rio(RioEvent::ToggleFullScreen) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    match route.window.winit_window.fullscreen() {
                        None => route
                            .window
                            .set_fullscreen(Some(Fullscreen::Borderless(None))),
                        _ => route.window.set_fullscreen(None),
                    }
                }
            }
            RioEventType::Rio(RioEvent::OpenSettings) => {
                // Full Settings and visual Customizations share the same catalog
                // and preference writer, with distinct entry points.
                self.open_settings(window_id, false)
            }
            RioEventType::Rio(RioEvent::RestorePreviousSession) => {
                self.restore_previous_session();
            }
            RioEventType::Rio(RioEvent::OpenProfiles) => self.open_profiles(window_id),
            RioEventType::Rio(RioEvent::OpenThemeGallery) => {
                self.open_settings(window_id, true);
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.settings_view.open_theme_gallery();
                    route.request_overlay_redraw();
                }
                self.apply_settings_edit(event_loop, window_id);
            }
            RioEventType::Rio(RioEvent::OpenTerminalAppearance) => {
                self.open_settings(window_id, true);
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.settings_view.show_terminal_appearance();
                    route.window.screen.fit_settings_view();
                }
            }
            RioEventType::Rio(RioEvent::OpenCustomizations) => {
                self.open_settings(window_id, true)
            }
            RioEventType::Rio(RioEvent::ExtensionInventoryChanged) => {
                self.extension_inventory_changed();
            }
            RioEventType::Rio(RioEvent::DecisionsChanged) => {
                self.show_decision_cards();
            }
            RioEventType::Rio(RioEvent::DecisionAnswered {
                provider,
                card,
                allow,
            }) => {
                let answer = if allow {
                    DecisionAnswer::Allow
                } else {
                    DecisionAnswer::Deny
                };
                self.decisions.answer(provider, card, answer);
            }
            RioEventType::Rio(RioEvent::ApplyShortcutEdit) => {
                self.apply_shortcut_edit(window_id)
            }
            RioEventType::Rio(RioEvent::CheckForUpdates) => {
                self.look_for_update_now(window_id);
            }
            RioEventType::Rio(RioEvent::OpenAsAdministrator) => {
                self.open_administrator_window(window_id);
            }
            RioEventType::Rio(RioEvent::SetDefaultTerminal(set)) => {
                self.change_default_terminal(set, window_id);
            }
            RioEventType::Rio(RioEvent::DefaultTerminalQuestion(ask)) => {
                self.default_terminal_question(ask);
            }
            RioEventType::Rio(RioEvent::Notice(text)) => {
                updates::banner_in(&mut self.router, window_id, text);
            }
            RioEventType::Rio(RioEvent::UpdateCheckTick) => {
                if let Some(checks) = &self.update_checks {
                    checks.tick(self.config.updates.check_automatically);
                }
            }
            RioEventType::Rio(RioEvent::PreferencesWritten) => {
                self.finish_shortcut_writes();
                self.report_preference_write_failure();
            }
            RioEventType::Rio(RioEvent::ClipboardPictureSaved) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    route.window.screen.finish_picture_paste();
                    route.request_redraw();
                }
            }
            RioEventType::Rio(RioEvent::ToggleAppearanceTheme) => {
                use rio_backend::config::theme::AppearanceTheme;
                let current = self
                    .config
                    .force_theme
                    .or_else(|| {
                        self.router.routes.get(&window_id).and_then(|route| {
                            route
                                .window
                                .winit_window
                                .theme()
                                .map(AppearanceTheme::from_window_theme)
                        })
                    })
                    .unwrap_or(AppearanceTheme::Dark);
                self.user_preferences.appearance_theme = Some(current.toggled());
                self.publish_user_preferences(event_loop, false);
            }
            RioEventType::Rio(RioEvent::UpdateFontSize(request)) => {
                if let Err(error) =
                    apply_font_size_request(&mut self.user_preferences, request)
                {
                    let report = preference_warning(error, false);
                    if let Some(route) = self.router.routes.get_mut(&window_id) {
                        route.report_error(&report);
                        route.request_redraw();
                    }
                    return;
                }
                self.publish_user_preferences(event_loop, true);
            }
            RioEventType::Rio(RioEvent::ColorChange(route_id, index, color)) => {
                if let Some(route) = self.router.routes.get_mut(&window_id) {
                    let screen = &mut route.window.screen;
                    // Background color is index 1 relative to NamedColor::Foreground
                    if index == NamedColor::Foreground as usize + 1 {
                        // The event carries a `route_id: usize` (global
                        // counter). `ContextGrid::get_mut` is keyed on
                        // taffy `NodeId` — a different identifier space,
                        // so `get_mut(route_id.into())` effectively
                        // never matches. Look the panel up by its
                        // actual route id.
                        if let Some(context) =
                            screen.context_manager.get_by_route_id(route_id)
                        {
                            use crate::context::renderable::BackgroundState;
                            context.renderable_content.background = Some(match color {
                                Some(c) => BackgroundState::Set(c.to_wgpu()),
                                None => BackgroundState::Reset,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }

    #[cfg(target_os = "macos")]
    fn open_urls(&mut self, active_event_loop: &ActiveEventLoop, urls: Vec<String>) {
        // As the default terminal, Automexia is also handed programs to run,
        // which it asks about first.
        let urls: Vec<String> = urls
            .into_iter()
            .filter(|url| match default_terminal::run_request(url) {
                Some(file) => {
                    self.ask_to_run(file);
                    false
                }
                None => true,
            })
            .collect();
        if urls.is_empty() {
            return;
        }
        if !self.config.navigation.is_native() {
            let config = &self.config;
            for url in urls {
                self.router.create_window(
                    active_event_loop,
                    self.event_proxy.clone(),
                    config,
                    Some(url),
                    self.app_id.as_deref(),
                );
            }
            return;
        }

        let mut tab_id = None;

        // In case only have one window
        for (_, route) in self.router.routes.iter() {
            if tab_id.is_none() {
                tab_id = Some(route.window.winit_window.tabbing_identifier());
            }

            if route.window.is_focused {
                tab_id = Some(route.window.winit_window.tabbing_identifier());
                break;
            }
        }

        if tab_id.is_some() {
            let config = &self.config;
            for url in urls {
                self.router.create_native_tab(
                    active_event_loop,
                    self.event_proxy.clone(),
                    config,
                    tab_id.as_deref(),
                    Some(url),
                );
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // Ignore all events we do not care about.
        if Self::skip_window_event(&event) {
            return;
        }

        // The event loop keys on rio-window's id; the router keys on the
        // core's `WindowId`. Convert once at this boundary.
        let window_id: rio_backend::event::WindowId = window_id.into();

        if matches!(event, WindowEvent::RedrawRequested) {
            self.sync_color_preview(window_id, event_loop.system_theme());
        }

        let window_count = self.router.routes.len();
        let route = match self.router.routes.get_mut(&window_id) {
            Some(window) => window,
            None => return,
        };

        // A switch made by the previous event is reported before this one can
        // send input to the newly focused program.
        route.window.screen.sync_terminal_focus();

        // A palette/welcome Enter can open a child before its physical release.
        // Retire that gesture before any child can consume the release or act
        // on repeats; the next distinct Enter must remain immediately usable.
        if route.consume_retained_enter_event(&event) {
            return;
        }

        #[cfg(windows)]
        let wsl_setup_handled = route.window.screen.handle_wsl_setup_window_event(&event);
        #[cfg(not(windows))]
        let wsl_setup_handled = false;
        if wsl_setup_handled
            || route
                .window
                .screen
                .handle_paste_preview_window_event(&event)
        {
            if let WindowEvent::MouseInput {
                state: ElementState::Released,
                button,
                ..
            } = &event
            {
                finish_overlay_pointer_release(
                    &mut self.scheduler,
                    &mut route.window.screen,
                    *button,
                );
            }
            route.window.winit_window.set_cursor(CursorIcon::Default);
            route.window.winit_window.set_cursor_visible(true);
            if route
                .window
                .screen
                .ctx()
                .current()
                .renderable_content
                .pending_update
                .is_dirty()
            {
                route.request_redraw();
            }
            return;
        }

        // The menu is painted above the approval card, so it answers first: a
        // click on one of its entries must never reach the card underneath.
        if route
            .window
            .screen
            .handle_context_menu_window_event(&event, &mut self.router.clipboard)
        {
            // A covered pane's resize/selection cursor must not leak into the view.
            route.window.winit_window.set_cursor(CursorIcon::Default);
            route.request_overlay_redraw();
            return;
        }

        // The Welcome screen draws no card, so none may take its input.
        if route.path == RoutePath::Terminal
            && route
                .window
                .screen
                .handle_decision_card_window_event(&event)
        {
            if let WindowEvent::MouseInput {
                state: ElementState::Released,
                button,
                ..
            } = &event
            {
                finish_overlay_pointer_release(
                    &mut self.scheduler,
                    &mut route.window.screen,
                    *button,
                );
            }
            if !matches!(event, WindowEvent::KeyboardInput { .. }) {
                route
                    .window
                    .winit_window
                    .set_cursor(route.window.screen.decision_cursor());
                route.window.winit_window.set_cursor_visible(true);
            }
            route.request_redraw();
            return;
        }

        if route.window.screen.reject_stale_terminal_ime(&event) {
            route.request_redraw();
            return;
        }

        if route
            .window
            .screen
            .handle_settings_window_event(&event, &mut self.router.clipboard)
        {
            let typing_release = matches!(&event, WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Released);
            self.finish_settings_input(event_loop, window_id, typing_release);
            return;
        }

        if route
            .window
            .screen
            .handle_table_window_event(&event, &mut self.router.clipboard)
            || route
                .window
                .screen
                .handle_hint_window_event(&event, &mut self.router.clipboard)
        {
            // A covered pane's resize/selection cursor must not leak into the view.
            route.window.winit_window.set_cursor(CursorIcon::Default);
            route.request_overlay_redraw();
            return;
        }

        let mut refresh_settings_for_theme = false;
        match event {
            WindowEvent::CloseRequested => {
                if close_requires_confirmation(
                    CloseIntent::Window { window_count },
                    self.config.confirm_before_quit
                        && !route.window.screen.renderer.confirm_quit.is_recovery(),
                ) {
                    route.confirm_quit();
                    return;
                }
                self.close_window_and_maybe_exit(event_loop, window_id);
            }

            WindowEvent::ModifiersChanged(modifiers) => {
                route.window.screen.set_modifiers(modifiers);

                // The pointer is usually stationary when the user presses
                // a hint modifier. Refresh now instead of waiting for a
                // CursorMoved event; always clear outside the text grid.
                let highlight_changed = route.path == RoutePath::Terminal
                    && if route.window.screen.mouse.inside_text_area {
                        route.window.screen.update_highlighted_hints()
                    } else {
                        route.window.screen.clear_highlighted_hint()
                    };
                let preview_changed = route.path == RoutePath::Terminal
                    && route.window.screen.update_image_preview_hover();
                if route.path == RoutePath::Terminal
                    && route.window.screen.update_link_hover()
                {
                    route.request_redraw();
                }
                if highlight_changed || preview_changed {
                    let cursor = if route.window.screen.highlighted_hint().is_some() {
                        CursorIcon::Pointer
                    } else if !route.window.screen.modifiers.state().shift_key()
                        && route.window.screen.mouse_mode()
                    {
                        CursorIcon::Default
                    } else {
                        CursorIcon::Text
                    };
                    route.window.winit_window.set_cursor(cursor);
                    route.window.screen.context_manager.request_render();
                }
            }

            WindowEvent::MouseInput { state, button, .. } => {
                if route.window.screen.mouse.palette_consumes_button(
                    button,
                    state,
                    route.window.screen.renderer.command_palette.is_enabled(),
                ) {
                    if state == ElementState::Released {
                        finish_overlay_pointer_release(
                            &mut self.scheduler,
                            &mut route.window.screen,
                            button,
                        );
                    }
                    return;
                }
                if route.window.screen.renderer.confirm_quit.is_active() {
                    if route.window.screen.renderer.confirm_quit.is_question() {
                        if state == ElementState::Released && button == MouseButton::Left
                        {
                            let scale = route.window.screen.sugarloaf.scale_factor();
                            let size = route.window.screen.sugarloaf.window_size();
                            let at = (
                                route.window.screen.mouse.x as f32 / scale,
                                route.window.screen.mouse.y as f32 / scale,
                            );
                            let size = (size.width, size.height, scale);
                            let card = &mut route.window.screen.renderer.confirm_quit;
                            if let Some(action) = card.hit_test(at.0, at.1, size) {
                                card.choose(action);
                                route
                                    .window
                                    .screen
                                    .answer_close_question(&mut self.router.clipboard);
                                route.window.screen.answer_report_question();
                                route.request_redraw();
                            } else if !card.covers(at.0, at.1, size) && card.set_aside() {
                                route.request_redraw();
                            }
                        }
                        // The press that asked the question is over.
                        if state == ElementState::Released && button == MouseButton::Left
                        {
                            route.window.screen.mouse.left_button_state =
                                ElementState::Released;
                        }
                        return;
                    }
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let scale = route.window.screen.sugarloaf.scale_factor();
                        let size = route.window.screen.sugarloaf.window_size();
                        let action = route.window.screen.renderer.confirm_quit.hit_test(
                            route.window.screen.mouse.x as f32 / scale,
                            route.window.screen.mouse.y as f32 / scale,
                            (size.width, size.height, scale),
                        );
                        match action {
                            Some(
                                crate::renderer::confirm_quit::ConfirmQuitAction::Cancel,
                            ) => {
                                route
                                    .window
                                    .screen
                                    .renderer
                                    .confirm_quit
                                    .set_active(false);
                                route.request_redraw();
                            }
                            Some(
                                crate::renderer::confirm_quit::ConfirmQuitAction::Quit,
                            ) => {
                                route.quit();
                            }
                            // The closing confirmation has two buttons.
                            Some(
                                crate::renderer::confirm_quit::ConfirmQuitAction::Later,
                            )
                            | None => {}
                        }
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                if route.window.screen.connection_hub_is_active()
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let scale = route.window.screen.sugarloaf.scale_factor();
                        let size = route.window.screen.sugarloaf.window_size();
                        let hit = route.window.screen.renderer.connection_hub.hit_test(
                            route.window.screen.mouse.x as f32 / scale,
                            route.window.screen.mouse.y as f32 / scale,
                            (size.width, size.height, scale),
                        );
                        if let Some(hit) = hit {
                            if hit
                                == crate::renderer::connection_hub::ConnectionHubHit::ReviewFiles
                            {
                                route.choose_connection_hub_files();
                            } else if hit
                                == crate::renderer::connection_hub::ConnectionHubHit::CopyCommand
                            {
                                route.window.screen.copy_reviewed_openssh_command(
                                    &mut self.router.clipboard,
                                );
                            } else if hit
                                == crate::renderer::connection_hub::ConnectionHubHit::CopySelected
                            {
                                route.window.screen.copy_selected_openssh_command(
                                    &mut self.router.clipboard,
                                );
                            } else {
                                route.window.screen.handle_connection_hub_hit(hit);
                            }
                            route.request_redraw();
                        }
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                if route.window.screen.renderer.assistant.is_active()
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    if state == ElementState::Pressed
                        && button == MouseButton::Left
                        && route.window.screen.handle_assistant_click()
                    {
                        if !route.window.screen.renderer.assistant.is_active() {
                            route.assistant.clear();
                        }
                        route.request_redraw();
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                if route
                    .window
                    .screen
                    .renderer
                    .compatibility_inspector
                    .is_active()
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let _ =
                            route.window.screen.handle_compatibility_inspector_click();
                        route.request_redraw();
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                let picker_open = route
                    .window
                    .screen
                    .renderer
                    .island
                    .as_ref()
                    .is_some_and(|island| island.is_color_picker_open());
                if picker_open
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let _ = route.window.screen.handle_tab_appearance_picker_click();
                        route.request_redraw();
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                if route.path != RoutePath::Terminal {
                    #[cfg(target_os = "macos")]
                    if state == ElementState::Pressed
                        && button == MouseButton::Left
                        && route.window.screen.allow_manual_dragging
                    {
                        if route.window.screen.mouse.y
                            <= route.window.screen.chrome_header_height_px()
                        {
                            let _ = route.window.winit_window.drag_window();
                        }
                    }
                    if state == ElementState::Pressed {
                        let _ = route.window.screen.take_chrome_press();
                    } else if state == ElementState::Released
                        && button == MouseButton::Left
                    {
                        route.window.screen.mouse.left_button_state =
                            ElementState::Released;
                        route.window.screen.mouse.hint_click_latched = None;
                        route.window.screen.mouse.image_preview_click_latched = false;
                        if let Some(ref mut island) = route.window.screen.renderer.island
                        {
                            island.cancel_drag();
                        }
                        route.window.screen.renderer.scrollbar.end_drag();
                        route.window.screen.resize_state = None;
                    }
                    return;
                }

                if state == ElementState::Pressed
                    && route.window.screen.dismiss_image_preview()
                {
                    route.request_redraw();
                }

                if self.config.hide_cursor_when_typing {
                    route.window.winit_window.set_cursor_visible(true);
                }

                match button {
                    MouseButton::Left => {
                        route.window.screen.mouse.left_button_state = state
                    }
                    MouseButton::Middle => {
                        route.window.screen.mouse.middle_button_state = state
                    }
                    MouseButton::Right => {
                        route.window.screen.mouse.right_button_state = state
                    }
                    _ => (),
                }

                // A new primary press starts a new ownership decision. Clear
                // any latch left behind by chrome/panel routing before one of
                // those paths can return early.
                if state == ElementState::Pressed && button == MouseButton::Left {
                    route.window.screen.mouse.hint_click_latched = None;
                    route.window.screen.mouse.image_preview_click_latched = false;
                    route.window.screen.mouse.selection_gesture = false;
                }

                if state == ElementState::Pressed
                    && button == MouseButton::Left
                    && route.window.screen.custom_chrome
                    && !cfg!(target_os = "macos")
                    && !route.window.winit_window.is_maximized()
                {
                    let size = route.window.screen.sugarloaf.window_size();
                    if let Some(direction) = custom_resize_direction(
                        route.window.screen.mouse.x,
                        route.window.screen.mouse.raw_y,
                        size.width as f64,
                        size.height as f64,
                    ) {
                        if route
                            .window
                            .winit_window
                            .drag_resize_window(direction)
                            .is_ok()
                        {
                            route.window.screen.mouse.left_button_state =
                                ElementState::Released;
                            return;
                        }
                    }
                }

                // Only the left and right buttons act on the list of tabs;
                // none of them pastes into the terminal from there.
                if state == ElementState::Pressed
                    && !matches!(button, MouseButton::Left | MouseButton::Right)
                    && route.window.screen.over_tab_sidebar()
                {
                    return;
                }

                if state == ElementState::Pressed {
                    route.window.screen.mouse.set_clipboard_press(button, true);
                }

                match state {
                    ElementState::Pressed => {
                        // Calculate time since the last click to handle double/triple clicks.
                        // Do this early so island clicks can use the click state
                        let now = Instant::now();
                        let elapsed =
                            now - route.window.screen.mouse.last_click_timestamp;
                        route.window.screen.mouse.last_click_timestamp = now;

                        let threshold = crate::constants::MULTI_CLICK_THRESHOLD;
                        let mouse = &route.window.screen.mouse;
                        route.window.screen.mouse.click_state = match mouse.click_state {
                            // Reset click state if button has changed.
                            _ if button != mouse.last_click_button => {
                                route.window.screen.mouse.last_click_button = button;
                                ClickState::Click
                            }
                            ClickState::Click if elapsed < threshold => {
                                ClickState::DoubleClick
                            }
                            ClickState::DoubleClick if elapsed < threshold => {
                                ClickState::TripleClick
                            }
                            _ => ClickState::Click,
                        };

                        let chrome_press = route.window.screen.take_chrome_press();

                        if let MouseButton::Left = button {
                            // The palette is the top modal; search remains above
                            // split borders, terminal content and window chrome.
                            if route
                                .window
                                .screen
                                .handle_palette_click(&mut self.router.clipboard)
                            {
                                route.request_redraw();
                                return;
                            }

                            if route
                                .window
                                .screen
                                .handle_search_click(&mut self.router.clipboard)
                            {
                                route.request_redraw();
                                return;
                            }

                            // Check if clicking on a panel border to start resize
                            {
                                let mx = route.window.screen.mouse.x as f32;
                                let my = route.window.screen.mouse.y as f32;
                                let grid =
                                    route.window.screen.context_manager.current_grid();
                                if let Some(border) = grid.find_border_at_position(mx, my)
                                {
                                    let start_pos = match border.direction {
                                        crate::layout::BorderDirection::Vertical => mx,
                                        crate::layout::BorderDirection::Horizontal => my,
                                    };
                                    let size_a = grid.get_panel_size(
                                        border.left_or_top,
                                        border.direction,
                                    );
                                    let size_b = grid.get_panel_size(
                                        border.right_or_bottom,
                                        border.direction,
                                    );
                                    route.window.screen.resize_state =
                                        Some(crate::layout::ResizeState {
                                            border,
                                            start_pos,
                                            original_sizes: (size_a, size_b),
                                        });
                                    return;
                                }
                            }

                            let handled_by_island =
                                route.window.screen.handle_island_click(
                                    &route.window.winit_window,
                                    &mut self.router.clipboard,
                                    false,
                                    chrome_press,
                                );

                            if handled_by_island {
                                route.request_redraw();
                                return;
                            }

                            if route.window.screen.handle_session_footer_click() {
                                route.request_redraw();
                                return;
                            }

                            #[cfg(target_os = "macos")]
                            if route.window.screen.allow_manual_dragging {
                                if route.window.screen.mouse.y
                                    <= route.window.screen.chrome_header_height_px()
                                {
                                    route
                                        .window
                                        .screen
                                        .start_window_drag(&route.window.winit_window);
                                }
                            }

                            if route.window.screen.handle_scrollbar_click() {
                                route.request_redraw();
                                return;
                            }
                        } else if let MouseButton::Right = button {
                            let handled_by_island =
                                route.window.screen.handle_island_click(
                                    &route.window.winit_window,
                                    &mut self.router.clipboard,
                                    true,
                                    chrome_press,
                                );

                            if handled_by_island {
                                route.request_redraw();
                                return;
                            }
                        }

                        // Switch panes before resolving an image path so a
                        // click always uses the target pane's cwd and shell
                        // metadata. The click still does not start a
                        // selection merely because focus changed.
                        let selected_new_panel = match button {
                            MouseButton::Left => {
                                route.window.screen.select_current_based_on_mouse()
                            }
                            MouseButton::Right | MouseButton::Middle => {
                                let Some(changed) =
                                    route.window.screen.select_mouse_clipboard_target()
                                else {
                                    return;
                                };
                                changed
                            }
                            _ => false,
                        };
                        if selected_new_panel {
                            route.request_redraw();
                        }

                        if button == MouseButton::Right
                            && route.window.screen.right_press_opens_menu()
                            && route.window.screen.open_context_menu()
                        {
                            route.request_redraw();
                            return;
                        }

                        if button == MouseButton::Left
                            && route.window.screen.activate_image_preview_at_pointer()
                        {
                            route.window.screen.mouse.image_preview_click_latched = true;
                            route.window.winit_window.set_cursor(CursorIcon::Pointer);
                            route.request_redraw();
                            return;
                        }

                        // Capture the exact press-time hint. A modifier
                        // change or pointer drag before release must not
                        // split a mouse event pair or execute another hint.
                        let latched_hint = if button == MouseButton::Left {
                            route.window.screen.highlighted_hint().cloned()
                        } else {
                            None
                        };
                        let hint_click = latched_hint.is_some();
                        if button == MouseButton::Left {
                            route.window.screen.mouse.hint_click_latched = latched_hint;
                        }

                        // Always try panel switching first: if the click
                        // targets a different panel, switch to it regardless
                        // of mouse mode (e.g. neovim capturing clicks).
                        if selected_new_panel && button == MouseButton::Left {
                            // Focus change owns this click.
                        } else if should_report_terminal_mouse(
                            route.window.screen.modifiers.state().shift_key(),
                            route.window.screen.mouse_mode(),
                            hint_click,
                        ) {
                            // Process mouse press before bindings to update the `click_state`.
                            route.window.screen.mouse.click_state = ClickState::None;

                            let code = match button {
                                MouseButton::Left => 0,
                                MouseButton::Middle => 1,
                                MouseButton::Right => 2,
                                // Can't properly report more than three buttons..
                                MouseButton::Back
                                | MouseButton::Forward
                                | MouseButton::Other(_) => return,
                            };

                            route
                                .window
                                .screen
                                .mouse_report(code, ElementState::Pressed);

                            route.window.screen.mouse.set_clipboard_press(button, false);
                        } else {
                            // Load mouse point, treating message bar and padding as the closest square.
                            let display_offset = route.window.screen.display_offset();

                            if let MouseButton::Left = button {
                                let pos =
                                    route.window.screen.mouse_position(display_offset);
                                route.window.screen.on_left_click(pos);
                            }

                            route.request_redraw();
                        }
                        route
                            .window
                            .screen
                            .process_mouse_bindings(button, &mut self.router.clipboard);
                    }
                    ElementState::Released => {
                        // Stop selection auto-scroll on button release.
                        if let MouseButton::Left | MouseButton::Right = button {
                            let scroll_timer_id =
                                route.window.screen.ctx().current_route();
                            let timer_id =
                                TimerId::new(Topic::SelectionScrolling, scroll_timer_id);
                            self.scheduler.unschedule(timer_id);
                        }

                        if route.window.screen.mouse.take_clipboard_release(button) {
                            return;
                        }

                        if button == MouseButton::Left
                            && route
                                .window
                                .screen
                                .handle_window_control_release(&route.window.winit_window)
                        {
                            route.request_redraw();
                            return;
                        }

                        if button == MouseButton::Left
                            && route
                                .window
                                .screen
                                .renderer
                                .island
                                .as_ref()
                                .is_some_and(|i| i.is_dragging())
                        {
                            let started = route.window.screen.handle_tab_drag_release();
                            if started {
                                route.request_redraw();
                                return;
                            }
                        }

                        if route.window.screen.renderer.scrollbar.is_dragging() {
                            route.window.screen.handle_scrollbar_release();
                            route.request_redraw();
                            return;
                        }

                        if route.window.screen.resize_state.is_some() {
                            route.window.screen.resize_state = None;
                            route.window.winit_window.set_cursor(CursorIcon::Default);
                            return;
                        }

                        if button == MouseButton::Left
                            && std::mem::take(
                                &mut route
                                    .window
                                    .screen
                                    .mouse
                                    .image_preview_click_latched,
                            )
                        {
                            return;
                        }

                        // Consume the press-time latch before deciding
                        // whether to report this release to the terminal app.
                        let latched_hint = if button == MouseButton::Left {
                            route.window.screen.mouse.hint_click_latched.take()
                        } else {
                            None
                        };
                        let hint_click = latched_hint.is_some();

                        // A press that made a selection was not reported, even
                        // if Shift is up again by now.
                        let selecting = button == MouseButton::Left
                            && std::mem::take(
                                &mut route.window.screen.mouse.selection_gesture,
                            );

                        if !selecting
                            && should_report_terminal_mouse(
                                route.window.screen.modifiers.state().shift_key(),
                                route.window.screen.mouse_mode(),
                                hint_click,
                            )
                        {
                            let code = match button {
                                MouseButton::Left => 0,
                                MouseButton::Middle => 1,
                                MouseButton::Right => 2,
                                // Can't properly report more than three buttons.
                                MouseButton::Back
                                | MouseButton::Forward
                                | MouseButton::Other(_) => return,
                            };
                            route
                                .window
                                .screen
                                .mouse_report(code, ElementState::Released);
                            return;
                        }

                        // Releasing a selection copies it and must not
                        // activate a hint sitting under the release point;
                        // hints fire on plain clicks only, when no selection
                        // exists.
                        if route.window.screen.selection_is_empty() {
                            if button == MouseButton::Left {
                                if let Some(latched) = latched_hint {
                                    if route
                                        .window
                                        .screen
                                        .latched_hint_still_highlighted(&latched)
                                    {
                                        route.window.screen.open_latched_hint(
                                            latched,
                                            &mut self.router.clipboard,
                                        );
                                        route
                                            .window
                                            .screen
                                            .context_manager
                                            .request_render();
                                    }
                                }
                            }
                        } else if selecting {
                            route.window.screen.copy_finished_selection(
                                self.config.copy_on_select,
                                &mut self.router.clipboard,
                            );
                        }
                    }
                }
            }

            WindowEvent::CursorLeft { .. } => {
                if route.window.screen.clear_close_button_hover()
                    | route.window.screen.clear_chrome_action_hover()
                    | route.window.screen.clear_tab_sidebar_hover()
                    | route.window.screen.dismiss_image_preview_hover()
                    | route.window.screen.clear_link_hover()
                {
                    route.request_redraw();
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                #[cfg(feature = "native-gui-test-hooks")]
                {
                    // A private native fixture publishes its control file before
                    // moving the pointer. Wake that test transport without waiting
                    // for the passive clock. Production and benchmark windows do
                    // not have this transport enabled.
                    static NATIVE_CONTROL: std::sync::OnceLock<bool> =
                        std::sync::OnceLock::new();
                    if *NATIVE_CONTROL.get_or_init(|| {
                        std::env::var_os("AUTOMEXIA_NATIVE_TEST_CONTROL").is_some()
                    }) {
                        route.request_overlay_redraw();
                    }
                }
                if self.config.hide_cursor_when_typing {
                    route.window.winit_window.set_cursor_visible(true);
                }

                let layout = route.window.screen.sugarloaf.window_size();

                // Keep f64 precision all the way to the cell-grid
                // divide. The old `as usize` cast here dropped
                // subpixel info from HiDPI events.
                let x = position.x.clamp(0.0, (layout.width as i32 - 1) as f64);
                let y = position.y.clamp(0.0, (layout.height as i32 - 1) as f64);

                route.window.screen.mouse.x = x;
                route.window.screen.mouse.y = y;
                route.window.screen.mouse.raw_y = position.y;
                // Before any overlay claims the move, so a pointer that left
                // the terminal text takes the link address with it.
                if route.path == RoutePath::Terminal
                    && route.window.screen.update_link_hover()
                {
                    route.request_redraw();
                }

                if route.window.screen.renderer.confirm_quit.is_active() {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    let size = route.window.screen.sugarloaf.window_size();
                    let mx = x as f32 / scale;
                    let my = y as f32 / scale;
                    if route.window.screen.renderer.confirm_quit.hover(
                        mx,
                        my,
                        (size.width, size.height, scale),
                    ) {
                        route.request_overlay_redraw();
                    }
                    let cursor = if route
                        .window
                        .screen
                        .renderer
                        .confirm_quit
                        .hovered_action()
                        .is_some()
                    {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    route.window.winit_window.set_cursor(cursor);
                    return;
                }

                if route.window.screen.renderer.assistant.is_active()
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    let win_size = route.window.screen.sugarloaf.window_size();
                    let mx = x as f32 / scale;
                    let my = y as f32 / scale;
                    if route.window.screen.renderer.assistant.hover(
                        mx,
                        my,
                        (win_size.width, win_size.height, scale),
                    ) {
                        route.request_overlay_redraw();
                    }
                    let cursor = if route
                        .window
                        .screen
                        .renderer
                        .assistant
                        .hovered_button()
                        .is_some()
                    {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    route.window.winit_window.set_cursor(cursor);
                    return;
                }

                if route
                    .window
                    .screen
                    .renderer
                    .compatibility_inspector
                    .is_active()
                    && !route.window.screen.renderer.command_palette.is_enabled()
                {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    let size = route.window.screen.sugarloaf.window_size();
                    let mx = x as f32 / scale;
                    let my = y as f32 / scale;
                    if route.window.screen.renderer.compatibility_inspector.hover(
                        mx,
                        my,
                        (size.width, size.height, scale),
                    ) {
                        route.request_overlay_redraw();
                    }
                    let cursor = if route
                        .window
                        .screen
                        .renderer
                        .compatibility_inspector
                        .hovered_action()
                        .is_some()
                    {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    route.window.winit_window.set_cursor(cursor);
                    return;
                }

                if route
                    .window
                    .screen
                    .renderer
                    .island
                    .as_ref()
                    .is_some_and(|island| island.is_color_picker_open())
                {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                if route.path != RoutePath::Terminal
                    || route.window.screen.renderer.confirm_quit.is_active()
                    || route.window.screen.connection_hub_is_active()
                {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                if route.window.screen.custom_chrome
                    && !cfg!(target_os = "macos")
                    && !route.window.winit_window.is_maximized()
                {
                    if let Some(direction) = custom_resize_direction(
                        position.x,
                        position.y,
                        layout.width as f64,
                        layout.height as f64,
                    ) {
                        route
                            .window
                            .winit_window
                            .set_cursor(CursorIcon::from(direction));
                        return;
                    }
                }

                // Handle command palette hover
                if route.window.screen.renderer.command_palette.is_enabled() {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    let win_size = route.window.screen.sugarloaf.window_size();
                    let win_w = win_size.width;
                    let mx = x as f32 / scale;
                    let my = y as f32 / scale;
                    if route.window.screen.renderer.command_palette.hover(
                        mx,
                        my,
                        win_w,
                        win_size.height,
                        scale,
                    ) {
                        route.request_overlay_redraw();
                    }
                    let clickable = route
                        .window
                        .screen
                        .renderer
                        .command_palette
                        .is_pointer_target(mx, my, (win_w, win_size.height, scale));
                    route.window.winit_window.set_cursor(if clickable {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    });
                    return;
                }

                if route.window.screen.mouse.left_button_state == ElementState::Pressed
                    && route
                        .window
                        .screen
                        .renderer
                        .island
                        .as_ref()
                        .is_some_and(|i| i.is_dragging())
                {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    route.window.screen.handle_tab_drag_move(x as f32 / scale);
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    route.request_redraw();
                    return;
                }

                let (over_search, search_hover_changed) =
                    route.window.screen.update_search_hover(x, y);
                if search_hover_changed {
                    route.request_redraw();
                }
                if over_search {
                    if route.window.screen.clear_close_button_hover() {
                        route.request_redraw();
                    }
                    if route.window.screen.clear_chrome_action_hover() {
                        route.request_redraw();
                    }
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                if route.window.screen.update_close_button_hover(x, y) {
                    route.request_redraw();
                }
                if route.window.screen.update_chrome_action_hover(x, y) {
                    route.request_redraw();
                }
                // A selection or a resize that started in a pane keeps the
                // pointer while it passes over the list of tabs.
                if route.window.screen.update_tab_sidebar_hover() {
                    route.request_redraw();
                }
                if route.window.screen.mouse.left_button_state == ElementState::Released
                    && route.window.screen.over_tab_sidebar()
                {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }
                if route.window.screen.is_hovering_session_footer(x, y) {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }
                if route.window.screen.is_hovering_local_tab_rail(x, y) {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                // Only force the default cursor while the island is
                // visible — when it's hidden (hide_if_single + single
                // tab on macOS) the band at the top has no tabs to
                // hover, and the I-beam from the terminal grid below
                // should stay during top-edge drags.
                let island_height_px = route.window.screen.chrome_header_height_px();
                let num_tabs = route.window.screen.ctx().len();
                if route.window.screen.renderer.island_visible(num_tabs)
                    && y <= island_height_px
                {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                // Handle scrollbar drag
                if route.window.screen.renderer.scrollbar.is_dragging() {
                    let scale = route.window.screen.sugarloaf.scale_factor();
                    let mouse_y = y as f32 / scale;
                    route.window.screen.handle_scrollbar_drag(mouse_y);
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    route.request_redraw();
                    return;
                }

                // Handle panel border resize
                if route.window.screen.resize_state.is_some() {
                    let state = route.window.screen.resize_state.unwrap();
                    let current_pos = match state.border.direction {
                        crate::layout::BorderDirection::Vertical => x as f32,
                        crate::layout::BorderDirection::Horizontal => y as f32,
                    };
                    let delta = current_pos - state.start_pos;
                    let border = state.border;
                    let original_sizes = state.original_sizes;
                    route
                        .window
                        .screen
                        .context_manager
                        .current_grid_mut()
                        .resize_border(
                            &border,
                            original_sizes,
                            delta,
                            &mut route.window.screen.sugarloaf,
                        );
                    let cursor = match border.direction {
                        crate::layout::BorderDirection::Vertical => CursorIcon::ColResize,
                        crate::layout::BorderDirection::Horizontal => {
                            CursorIcon::RowResize
                        }
                    };
                    route.window.winit_window.set_cursor(cursor);
                    route.window.screen.context_manager.request_render();
                    route.request_redraw();
                    return;
                }

                // Check if hovering over a panel border
                {
                    let grid = route.window.screen.context_manager.current_grid();
                    if let Some(border) = grid.find_border_at_position(x as f32, y as f32)
                    {
                        let cursor = match border.direction {
                            crate::layout::BorderDirection::Vertical => {
                                CursorIcon::ColResize
                            }
                            crate::layout::BorderDirection::Horizontal => {
                                CursorIcon::RowResize
                            }
                        };
                        route.window.winit_window.set_cursor(cursor);
                        route.window.screen.mouse.on_border = true;
                        return;
                    }
                }

                // Check if hovering over scrollbar
                if route.window.screen.is_hovering_scrollbar() {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    return;
                }

                // Track leaving a border to force cursor reset below
                let was_on_border = route.window.screen.mouse.on_border;
                route.window.screen.mouse.on_border = false;

                let lmb_pressed =
                    route.window.screen.mouse.left_button_state == ElementState::Pressed;
                let rmb_pressed =
                    route.window.screen.mouse.right_button_state == ElementState::Pressed;

                let has_selection = !route.window.screen.selection_is_empty();
                if has_selection && (lmb_pressed || rmb_pressed) {
                    // Only start the timer when the mouse enters the scroll
                    // zone. Once running, the tick reads mouse.raw_y each
                    // iteration so it keeps scrolling after CursorMoved
                    // stops (mouse left window). Cancelled on button release.
                    let delta = route.window.screen.selection_scroll_delta(position.y);
                    if delta != 0 {
                        let scroll_timer_id = route.window.screen.ctx().current_route();
                        let timer_id =
                            TimerId::new(Topic::SelectionScrolling, scroll_timer_id);
                        if !self.scheduler.scheduled(timer_id) {
                            let event = EventPayload::new(
                                RioEventType::Rio(RioEvent::SelectionScrollTick),
                                window_id,
                            );
                            self.scheduler.schedule(
                                event,
                                Duration::from_millis(15),
                                true,
                                timer_id,
                            );
                        }
                    }
                }

                let display_offset = route.window.screen.display_offset();
                let point = route.window.screen.mouse_position(display_offset);

                // Compare *cell* coordinates, not pixel coordinates, so
                // subpixel HiDPI jitter inside the same cell doesn't
                // re-fire hint / OSC-8 / hyperlink work every event.
                let prev_cell = route.window.screen.mouse.last_cell;
                let cell_changed = prev_cell != Some(point);
                route.window.screen.mouse.last_cell = Some(point);

                let inside_text_area = route.window.screen.contains_point(x, y);
                let square_side = route.window.screen.side_by_pos(x);

                // If the cursor hasn't changed cells, do nothing.
                // Force update when transitioning off a border so the cursor resets.
                if !cell_changed
                    && !was_on_border
                    && route.window.screen.mouse.square_side == square_side
                    && route.window.screen.mouse.inside_text_area == inside_text_area
                {
                    return;
                }

                // Skip hint/hyperlink highlighting during active selection
                // drag to avoid unnecessary terminal locks and regex matching.
                let is_selecting = (lmb_pressed || rmb_pressed)
                    && (route.window.screen.modifiers.state().shift_key()
                        || !route.window.screen.mouse_mode());

                if !is_selecting && route.window.screen.update_highlighted_hints() {
                    route.window.winit_window.set_cursor(CursorIcon::Pointer);
                    route.window.screen.context_manager.request_render();
                } else if !is_selecting {
                    let cursor_icon =
                        if !route.window.screen.modifiers.state().shift_key()
                            && route.window.screen.mouse_mode()
                        {
                            CursorIcon::Default
                        } else {
                            CursorIcon::Text
                        };

                    route.window.winit_window.set_cursor(cursor_icon);

                    // In case hyperlink range has cleaned trigger one more render
                    if route
                        .window
                        .screen
                        .context_manager
                        .current()
                        .has_hyperlink_range()
                    {
                        route
                            .window
                            .screen
                            .context_manager
                            .current_mut()
                            .set_hyperlink_range(None);
                        route.window.screen.context_manager.request_render();
                    }
                }

                route.window.screen.mouse.inside_text_area = inside_text_area;
                route.window.screen.mouse.square_side = square_side;

                let preview_changed = if is_selecting {
                    route.window.screen.dismiss_image_preview()
                } else {
                    route.window.screen.update_image_preview_hover()
                };
                if preview_changed {
                    route.request_redraw();
                }
                if !is_selecting && route.window.screen.image_preview_pointer_targeted() {
                    route.window.winit_window.set_cursor(CursorIcon::Pointer);
                }

                if is_selecting {
                    route.window.screen.update_selection(point, square_side);
                    route.window.screen.context_manager.request_render();
                } else if cell_changed && route.window.screen.has_mouse_motion_and_drag()
                {
                    if lmb_pressed {
                        // A latched hint hides the complete click from the
                        // application, including drag reports between press
                        // and release.
                        if route.window.screen.mouse.hint_click_latched.is_none() {
                            route.window.screen.mouse_report(32, ElementState::Pressed);
                        }
                    } else if route.window.screen.mouse.middle_button_state
                        == ElementState::Pressed
                    {
                        route.window.screen.mouse_report(33, ElementState::Pressed);
                    } else if route.window.screen.mouse.right_button_state
                        == ElementState::Pressed
                    {
                        route.window.screen.mouse_report(34, ElementState::Pressed);
                    } else if route.window.screen.has_mouse_motion() {
                        route.window.screen.mouse_report(35, ElementState::Pressed);
                    }
                }
            }

            WindowEvent::MouseWheel { delta, phase, .. } => {
                let hard_blocker_active =
                    route.window.screen.renderer.confirm_quit.is_active();
                let connection_hub_active =
                    route.window.screen.connection_hub_is_active();
                let secondary_modal_active =
                    route.window.screen.renderer.assistant.is_active()
                        || route
                            .window
                            .screen
                            .renderer
                            .compatibility_inspector
                            .is_active()
                        || route
                            .window
                            .screen
                            .renderer
                            .island
                            .as_ref()
                            .is_some_and(|island| island.is_color_picker_open());
                match wheel_event_target(
                    route.path == RoutePath::Terminal,
                    hard_blocker_active,
                    connection_hub_active,
                    secondary_modal_active,
                    route.window.screen.renderer.command_palette.is_enabled(),
                ) {
                    WheelEventTarget::Blocked => return,
                    WheelEventTarget::ConnectionHub => {
                        if self.config.hide_cursor_when_typing {
                            route.window.winit_window.set_cursor_visible(true);
                        }
                        let changed = match delta {
                            MouseScrollDelta::LineDelta(_, lines) => {
                                route.window.screen.scroll_connection_hub_lines(lines)
                            }
                            MouseScrollDelta::PixelDelta(lpos) => match phase {
                                TouchPhase::Moved => {
                                    let magnitude = lpos.x.hypot(lpos.y);
                                    let physical_vertical = if magnitude > 0.0
                                        && lpos.x.abs() / magnitude > 0.9
                                    {
                                        0.0
                                    } else {
                                        lpos.y
                                    };
                                    let vertical = logical_wheel_pixels(
                                        physical_vertical,
                                        route.window.screen.sugarloaf.scale_factor(),
                                    );
                                    route
                                        .window
                                        .screen
                                        .scroll_connection_hub_pixels(vertical)
                                }
                                _ => {
                                    route
                                        .window
                                        .screen
                                        .reset_connection_hub_scroll_gesture();
                                    false
                                }
                            },
                        };
                        if changed {
                            route.request_redraw();
                        }
                        return;
                    }
                    WheelEventTarget::CommandPalette => {
                        if self.config.hide_cursor_when_typing {
                            route.window.winit_window.set_cursor_visible(true);
                        }
                        let changed = match delta {
                            MouseScrollDelta::LineDelta(_, lines) => route
                                .window
                                .screen
                                .renderer
                                .command_palette
                                .scroll_line_delta(lines),
                            MouseScrollDelta::PixelDelta(lpos) => match phase {
                                TouchPhase::Started => {
                                    route
                                        .window
                                        .screen
                                        .renderer
                                        .command_palette
                                        .reset_scroll_gesture();
                                    false
                                }
                                TouchPhase::Moved => {
                                    let magnitude = lpos.x.hypot(lpos.y);
                                    let physical_vertical = if magnitude > 0.0
                                        && lpos.x.abs() / magnitude > 0.9
                                    {
                                        0.0
                                    } else {
                                        lpos.y
                                    };
                                    let vertical = logical_wheel_pixels(
                                        physical_vertical,
                                        route.window.screen.sugarloaf.scale_factor(),
                                    );
                                    route
                                        .window
                                        .screen
                                        .renderer
                                        .command_palette
                                        .scroll_pixel_delta(vertical)
                                }
                                _ => {
                                    route
                                        .window
                                        .screen
                                        .renderer
                                        .command_palette
                                        .reset_scroll_gesture();
                                    false
                                }
                            },
                        };
                        if changed {
                            route.request_overlay_redraw();
                        }
                        return;
                    }
                    WheelEventTarget::Terminal => {}
                }
                if route.window.screen.over_tab_sidebar() {
                    let distance = match delta {
                        MouseScrollDelta::LineDelta(_, lines) => lines * 32.0,
                        MouseScrollDelta::PixelDelta(position) => logical_wheel_pixels(
                            position.y,
                            route.window.screen.sugarloaf.scale_factor(),
                        )
                            as f32,
                    };
                    if route.window.screen.scroll_tab_sidebar(distance) {
                        route.request_redraw();
                    }
                    return;
                }
                // Focus the pane under the pointer before reading dimensions
                // or delivering this same wheel event.
                let _ = route.window.screen.select_current_based_on_wheel();

                let _ = route.window.screen.dismiss_image_preview();

                if self.config.hide_cursor_when_typing {
                    route.window.winit_window.set_cursor_visible(true);
                }

                match delta {
                    MouseScrollDelta::LineDelta(columns, lines) => {
                        // One wheel notch is one line/column. Convert
                        // with the cell size: scroll() divides the
                        // accumulated pixels by it, and converting
                        // with font_size (smaller than a cell) made
                        // single notches floor to zero lines (#1350).
                        let cell =
                            route.window.screen.ctx().current().dimension.dimension;
                        if cell.width > 0.0 && cell.height > 0.0 {
                            let new_scroll_px_x = columns * cell.width;
                            let new_scroll_px_y = lines * cell.height;
                            route
                                .window
                                .screen
                                .scroll(new_scroll_px_x as f64, new_scroll_px_y as f64);
                        }
                    }
                    MouseScrollDelta::PixelDelta(mut lpos) => {
                        match phase {
                            TouchPhase::Started => {
                                // Reset offset to zero.
                                route.window.screen.mouse.accumulated_scroll =
                                    Default::default();
                            }
                            TouchPhase::Moved => {
                                // When the angle between (x, 0) and (x, y) is lower than ~25 degrees
                                // (cosine is larger that 0.9) we consider this scrolling as horizontal.
                                if lpos.x.abs() / lpos.x.hypot(lpos.y) > 0.9 {
                                    lpos.y = 0.;
                                } else {
                                    lpos.x = 0.;
                                }

                                route.window.screen.scroll(lpos.x, lpos.y);
                            }
                            _ => (),
                        }
                    }
                }

                route.request_redraw();
            }

            WindowEvent::KeyboardInput {
                is_synthetic: false,
                event: key_event,
                ..
            } => {
                #[cfg(feature = "application-benchmarks")]
                if key_event.state == ElementState::Pressed {
                    crate::application_benchmarks::record(
                        window_id.into(),
                        crate::application_benchmarks::Kind::Input,
                        [u32::from(key_event.text.as_deref() == Some("x")), 0, 0],
                    );
                }
                let intent = route.has_key_wait(&key_event, &mut self.router.clipboard);
                if intent == crate::router::RouteKeyIntent::CreateConfiguration {
                    let proxy = self.event_proxy.clone();
                    let result = self.router.config_creation.submit(
                        window_id,
                        &route.welcome_identity,
                        crate::config_creation::CompletionSignal::Event(proxy),
                    );
                    if result
                        == automexia_extension_runtime::RefreshSubmission::Unavailable
                    {
                        route.clear_errors();
                        route.report_error(&rio_backend::error::RioError {
                            report: rio_backend::error::RioErrorType::InitializationError("Configuration creation is unavailable. Try creating the configuration with the command line.".into()),
                            level: rio_backend::error::RioErrorLevel::Error,
                        });
                    }
                    route.request_overlay_redraw();
                }
                if intent != crate::router::RouteKeyIntent::PassThrough {
                    if route.path != RoutePath::Terminal
                        && key_event.state == ElementState::Released
                    {
                        self.scheduler.unschedule(TimerId::new(
                            Topic::Render,
                            route.window.screen.ctx().current_route(),
                        ));
                    }
                    return;
                }

                route.window.screen.context_manager.set_last_typing();
                route
                    .window
                    .screen
                    .process_key_event(&key_event, &mut self.router.clipboard);
                // Local-only actions (VI/search/hints/palette/shortcuts) mark
                // pending UI damage and need an eager frame. Plain PTY-bound
                // keystrokes do not: the PTY worker wakes the window as soon
                // as real terminal damage arrives. Avoiding the speculative
                // pre-PTY frame removes one full renderer traversal from the
                // common typing path without delaying visible output.
                if route
                    .window
                    .screen
                    .ctx()
                    .current()
                    .renderable_content
                    .pending_update
                    .is_dirty()
                {
                    route.request_redraw();
                }

                if key_event.state == ElementState::Released
                    && self.config.hide_cursor_when_typing
                {
                    route.window.winit_window.set_cursor_visible(false);
                }
            }

            WindowEvent::Ime(ime) => {
                if route.window.screen.renderer.command_palette.is_enabled() {
                    route.window.screen.renderer.command_palette.set_composing(
                        match &ime {
                            Ime::Preedit(text, _) => text,
                            _ => "",
                        },
                    );
                    if route
                        .window
                        .screen
                        .renderer
                        .command_palette
                        .is_editing_shortcut()
                    {
                        route
                            .window
                            .screen
                            .renderer
                            .command_palette
                            .interrupt_shortcut_capture();
                    } else if let Ime::Commit(text) = ime {
                        let mut query = route
                            .window
                            .screen
                            .renderer
                            .command_palette
                            .action_query_prefix();
                        if text.len() <= 4096 {
                            query.push_str(&text);
                        }
                        if route
                            .window
                            .screen
                            .renderer
                            .command_palette
                            .is_action_search()
                        {
                            route.window.screen.set_action_query(query);
                        } else {
                            route
                                .window
                                .screen
                                .renderer
                                .command_palette
                                .set_query(query);
                        }
                    }
                    route.request_redraw();
                    return;
                }
                if route.window.screen.renderer.assistant.is_active()
                    || route
                        .window
                        .screen
                        .renderer
                        .compatibility_inspector
                        .is_active()
                    || route
                        .window
                        .screen
                        .renderer
                        .island
                        .as_ref()
                        .is_some_and(|island| island.is_color_picker_open())
                {
                    return;
                }

                if route.window.screen.connection_hub_is_active() {
                    match ime {
                        Ime::Commit(text) => {
                            route.window.screen.connection_hub_ime_commit(&text);
                        }
                        Ime::Preedit(text, _) => {
                            route.window.screen.connection_hub_ime_preedit(
                                (!text.is_empty()).then_some(text.as_str()),
                            );
                        }
                        Ime::Enabled | Ime::Disabled => {}
                    }
                    route.request_redraw();
                    return;
                }

                if route.window.screen.search_active() {
                    route.window.screen.search_ime(ime);
                } else {
                    route.window.screen.terminal_ime(ime);
                }
                route.request_redraw();
            }
            WindowEvent::Touch(touch) => {
                if route.window.screen.connection_hub_is_active() {
                    return;
                }
                on_touch(
                    route,
                    touch,
                    self.config.copy_on_select,
                    &mut self.router.clipboard,
                );
            }

            WindowEvent::Focused(focused) => {
                if !focused {
                    route
                        .window
                        .screen
                        .renderer
                        .command_palette
                        .interrupt_shortcut_capture();
                }
                if self.config.hide_cursor_when_typing {
                    route.window.winit_window.set_cursor_visible(true);
                }

                let focus_changed = route.window.is_focused != focused;
                route.window.is_focused = focused;

                // Focus is a cheap checkpoint to catch backing-scale changes
                // whose ScaleFactorChanged never arrived (sleep/wake display
                // reconfiguration).
                if focused
                    && route
                        .window
                        .screen
                        .reconcile_scale(&route.window.winit_window)
                {
                    route.window.update_vblank_interval();
                    route.request_redraw();
                } else if focus_changed {
                    route.request_redraw();
                }

                route.window.screen.on_focus_change(focused);
                if focused {
                    // Some window managers keep asking until told to stop.
                    route.window.winit_window.request_user_attention(None);
                }
            }

            WindowEvent::Occluded(occluded) => {
                let was_occluded = route.window.is_occluded;
                route.window.is_occluded = occluded;

                // If window was occluded and is now visible, mark for one-time render
                if was_occluded && !occluded {
                    route.window.needs_render_after_occlusion = true;
                    // Same checkpoint as focus: the un-occlusion after wake
                    // is often the first event the window receives.
                    if route
                        .window
                        .screen
                        .reconcile_scale(&route.window.winit_window)
                    {
                        route.window.update_vblank_interval();
                    }
                    // An idle terminal produces no PTY traffic to trigger the
                    // deferred post-occlusion render; request it directly.
                    route.request_redraw();
                }
            }

            WindowEvent::ThemeChanged(new_theme) => {
                if self.config.force_theme.is_some() {
                    return;
                }
                update_colors_based_on_theme(&mut self.config, Some(new_theme));
                route
                    .window
                    .screen
                    .update_runtime_preferences(&self.config, false, None);
                route.window.configure_window(&self.config);
                if route.window.screen.settings_view.is_open() {
                    route.window.winit_window.set_cursor(CursorIcon::Default);
                    route.window.winit_window.set_cursor_visible(true);
                }
                route.request_redraw();
                refresh_settings_for_theme = true;
            }

            WindowEvent::DroppedFile(path) => {
                if route.window.screen.renderer.command_palette.is_enabled() {
                    return;
                }
                if route.window.screen.renderer.assistant.is_active()
                    || route
                        .window
                        .screen
                        .renderer
                        .compatibility_inspector
                        .is_active()
                    || route
                        .window
                        .screen
                        .renderer
                        .island
                        .as_ref()
                        .is_some_and(|island| island.is_color_picker_open())
                {
                    return;
                }

                route.window.screen.paste_dropped_file(&path);
            }

            WindowEvent::Resized(new_size) => {
                if new_size.width == 0 || new_size.height == 0 {
                    return;
                }

                #[cfg(feature = "application-benchmarks")]
                crate::application_benchmarks::record(
                    window_id.into(),
                    crate::application_benchmarks::Kind::Resize,
                    [new_size.width, new_size.height, 0],
                );

                route.window.screen.resize(new_size);
                route.request_redraw();
            }

            WindowEvent::ScaleFactorChanged {
                inner_size_writer: _,
                scale_factor,
            } => {
                let scale = scale_factor as f32;
                route
                    .window
                    .screen
                    .set_scale(scale, route.window.winit_window.inner_size());
                route.window.update_vblank_interval();
                route.request_redraw();
            }

            WindowEvent::RedrawRequested => {
                if route.window.screen.settings_view.is_open() {
                    let view = &mut route.window.screen.settings_view;
                    view.set_color_favorites(&self.user_preferences.color_favorites);
                    view.set_recent_colors(&self.user_preferences.recent_colors);
                    view.set_terminal_palette(&self.config.colors);
                }
                let maximized = route.window.winit_window.is_maximized();
                if let Some(island) = route.window.screen.renderer.island.as_mut() {
                    island.set_window_maximized(maximized);
                }

                route.begin_render();

                match route.path {
                    RoutePath::Welcome => {
                        route
                            .window
                            .screen
                            .render_welcome(self.router.config_creation.is_pending());
                    }
                    RoutePath::Terminal => {
                        if let Some(window_update) = route.window.screen.render() {
                            use crate::context::renderable::{
                                BackgroundState, WindowUpdate,
                            };
                            match window_update {
                                WindowUpdate::Background(bg_state) => {
                                    // for now setting this as allowed because it fails on linux builds
                                    #[allow(unused_variables)]
                                    let bg_color = match bg_state {
                                        BackgroundState::Set(color) => color,
                                        BackgroundState::Reset => {
                                            self.config.colors.background.1
                                        }
                                    };

                                    #[cfg(target_os = "macos")]
                                    {
                                        route.window.winit_window.set_background_color(
                                            bg_color.r, bg_color.g, bg_color.b,
                                            bg_color.a,
                                        );
                                    }

                                    #[cfg(target_os = "windows")]
                                    {
                                        use rio_window::platform::windows::WindowExtWindows;
                                        route
                                            .window
                                            .winit_window
                                            .set_title_bar_background_color(
                                                bg_color.r, bg_color.g, bg_color.b,
                                                bg_color.a,
                                            );
                                    }
                                }
                            }
                        }

                        // Update IME cursor position after rendering to ensure it's current
                        route.window.screen.update_ime_cursor_position_if_needed(
                            &route.window.winit_window,
                        );
                    }
                }

                if let Some(adapter) = &mut route.window.accessibility {
                    let caption = adapter.publish(
                        &route.window.winit_window,
                        route.window.is_focused,
                        || {
                            route.window.screen.accessibility_frame(matches!(
                                route.path,
                                RoutePath::Welcome
                            ))
                        },
                    );
                    if let Some(action) = caption {
                        route
                            .window
                            .screen
                            .activate_window_control(action, &route.window.winit_window);
                    }
                }

                #[cfg(target_os = "windows")]
                if !route.window.initial_frame_rendered {
                    // Keep the native window cloaked until the first complete
                    // render has been submitted. Uncloaking earlier can expose
                    // the blank native surface during GPU/PTY startup.
                    use rio_window::platform::windows::WindowExtWindows;
                    route.window.winit_window.set_cloaked(false);
                    route.window.initial_frame_rendered = true;
                }

                // let duration = start.elapsed();
                // println!("Time elapsed in render() is: {:?}", duration);
                // }

                // Game mode = unlocked framerate, so keep the event loop
                // spinning. Every other case is vsync-paced: a
                // `request_redraw` tells winit to deliver
                // `RedrawRequested` at the next platform vsync, and the
                // OS parks the thread until that event arrives. Busy-
                // polling between vsyncs here would burn CPU without
                // delivering more frames.
                if self.config.renderer.strategy.is_game() {
                    route.request_redraw();
                    event_loop.set_control_flow(ControlFlow::Poll);
                } else {
                    if route
                        .window
                        .screen
                        .ctx()
                        .current()
                        .renderable_content
                        .pending_update
                        .is_dirty()
                    {
                        route.request_redraw();
                    }
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
            }
            _ => {}
        }
        if refresh_settings_for_theme {
            self.refresh_settings_catalogs();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_recovery(event_loop);
        self.finish_font_preparation(event_loop);
        self.finish_theme_work(event_loop);
        self.finish_profile_work(event_loop);
        self.finish_update_checks(event_loop);
        self.finish_default_terminal();
        // Reads the providers' settings from memory only.
        self.decisions.follow();
        #[cfg(windows)]
        self.finish_wsl_setup();
        // Also covers switches that no window event follows, such as a pane
        // whose program exited or a restored session.
        self.router.sync_terminal_focus();
        #[cfg(windows)]
        self.finish_wsl_resources();
        #[cfg(windows)]
        crate::automexia::wsl::keep_warm::set_enabled(self.config.wsl.keep_warm);
        #[cfg(windows)]
        crate::automexia::wsl::keep_warm::set_configured_after_close(
            self.config.wsl.keep_warm_after_close_minutes,
        );
        let scheduled = self.scheduler.update();
        let cleanup = self.router.workers.poll_cleanup();
        let next_wake = scheduled
            .into_iter()
            .chain(cleanup)
            .chain(self.font_preparation.deadline())
            .chain(self.theme_library.deadline())
            .chain(self.profile_library.deadline())
            .chain(self.recovery.deadline())
            .min();
        let control_flow = match next_wake {
            Some(instant) => ControlFlow::WaitUntil(instant),
            None => ControlFlow::Wait,
        };
        event_loop.set_control_flow(control_flow);
    }

    fn open_config(&mut self, event_loop: &ActiveEventLoop) {
        if self.config.navigation.open_config_with_split {
            self.router.open_config_split(&self.config);
        } else {
            self.router.open_config_window(
                event_loop,
                self.event_proxy.clone(),
                &self.config,
            );
        }
    }

    fn hook_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        key: &rio_window::event::KeyEvent,
        modifiers: &rio_window::event::Modifiers,
    ) {
        let window_id = match self.router.get_focused_route() {
            Some(window_id) => window_id,
            None => return,
        };

        let route = match self.router.routes.get_mut(&window_id) {
            Some(window) => window,
            None => return,
        };

        // For menu-triggered events, we need to temporarily set the correct modifiers
        // since menu events don't trigger ModifiersChanged events.
        let original_modifiers = route.window.screen.modifiers;

        // Use the modifiers passed from the menu action
        route.window.screen.set_modifiers(*modifiers);

        // Native menus share the view key adapter without acquiring physical
        // release latches: a clicked menu item need not produce a key-up event.
        let settings_handled = route
            .window
            .screen
            .handle_settings_menu_key(key, &mut self.router.clipboard);
        if !settings_handled {
            route
                .window
                .screen
                .process_key_event(key, &mut self.router.clipboard);
        }

        // Restore the original modifiers
        route.window.screen.set_modifiers(original_modifiers);
        if settings_handled {
            self.finish_settings_input(
                event_loop,
                window_id,
                key.state == ElementState::Released,
            );
        }
    }

    // Emitted when the event loop is being shut down.
    // This is irreversible - if this event is emitted, it is guaranteed to be the last event that gets emitted.
    // You generally want to treat this as an “do on quit” event.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.checkpoint_recovery(true);
        // OS-driven termination may bypass the explicit Quit event. Start every
        // owned PTY concurrently before waiting on settings, services, or route
        // destructors in that path as well.
        self.router.config_creation.request_shutdown();
        self.router.hide_windows_for_exit();
        #[cfg(windows)]
        self.wsl_setup.request_shutdown();
        #[cfg(windows)]
        self.wsl_resources.request_shutdown();
        #[cfg(windows)]
        crate::automexia::wsl::keep_warm::request_shutdown();
        if let Some(checks) = &self.update_checks {
            checks.request_shutdown();
        }
        // Waiting approvals go back to their agents before the panes close.
        self.decisions.request_shutdown();
        if !self.decisions.finish_shutdown() {
            tracing::warn!("approval cards did not close before shutdown");
        }
        let shutdown_requests = self.router.request_pty_shutdown();
        tracing::debug!(shutdown_requests, "final PTY shutdown broadcast completed");
        // Destroy native surfaces before service waits, including backends
        // without visibility control. Context drops only retire worker leases.
        self.router.routes.clear();
        self.recovery.shutdown();
        #[cfg(windows)]
        if !self.wsl_setup.finish_shutdown() {
            tracing::warn!("WSL setup check did not finish before shutdown");
        }
        #[cfg(windows)]
        if !self.wsl_resources.finish_shutdown() {
            tracing::warn!("WSL resource change did not finish before shutdown");
        }
        #[cfg(windows)]
        if !crate::automexia::wsl::keep_warm::finish_shutdown() {
            tracing::warn!("WSL keep-warm did not stop before shutdown");
        }
        if self
            .update_checks
            .as_ref()
            .is_some_and(|checks| !checks.finish_shutdown())
        {
            tracing::warn!("update check did not stop before shutdown");
        }
        if !self
            .router
            .config_creation
            .shutdown_timeout(Duration::from_secs(2))
        {
            tracing::warn!("configuration creation did not finish before shutdown");
        }
        if !self.preference_writer.shutdown(Duration::from_secs(2)) {
            tracing::warn!(
                "saved terminal settings did not finish flushing before shutdown"
            );
        }
        self.router.shutdown_services();

        let pending = self.router.workers.finish_shutdown(Duration::from_secs(10));
        if pending != 0 {
            tracing::error!(pending, "PTY workers remain at final application exit");
        }

        // SAFETY: The clipboard must be dropped before the event loop, so
        // replace it with a safe no-op placeholder.
        self.router.clipboard = Clipboard::new_nop();

        #[cfg(feature = "application-benchmarks")]
        if crate::application_benchmarks::finish(pending == 0).is_err() {
            tracing::error!("application benchmark observation could not be finalized");
            std::process::exit(2);
        }
        std::process::exit(0);
    }
}

#[cfg(all(
    feature = "audio",
    not(target_os = "macos"),
    not(target_os = "windows")
))]
fn play_bell_sound() -> Result<(), Box<dyn Error>> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("No output device available")?;

    let config = device.default_output_config()?;

    match config.sample_format() {
        cpal::SampleFormat::F32 => run_bell::<f32>(&device, &config.into()),
        cpal::SampleFormat::I16 => run_bell::<i16>(&device, &config.into()),
        cpal::SampleFormat::U16 => run_bell::<u16>(&device, &config.into()),
        _ => Err("Unsupported sample format".into()),
    }
}

#[cfg(all(
    feature = "audio",
    not(target_os = "macos"),
    not(target_os = "windows")
))]
fn run_bell<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
) -> Result<(), Box<dyn Error>>
where
    T: cpal::Sample + cpal::SizedSample + cpal::FromSample<f32>,
{
    let sample_rate = config.sample_rate as f32;
    let channels = config.channels as usize;
    let duration_secs = crate::constants::BELL_DURATION.as_secs_f32();
    let total_samples = (sample_rate * duration_secs) as usize;

    let mut sample_clock = 0f32;
    let mut samples_played = 0usize;

    let stream = device.build_output_stream(
        *config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for frame in data.chunks_mut(channels) {
                if samples_played >= total_samples {
                    for sample in frame.iter_mut() {
                        *sample = T::from_sample(0.0);
                    }
                } else {
                    let value = (sample_clock * 440.0 * 2.0 * std::f32::consts::PI
                        / sample_rate)
                        .sin()
                        * 0.2;
                    for sample in frame.iter_mut() {
                        *sample = T::from_sample(value);
                    }
                    sample_clock += 1.0;
                    samples_played += 1;
                }
            }
        },
        |err| tracing::error!("Audio stream error: {}", err),
        None,
    )?;

    stream.play()?;
    std::thread::sleep(crate::constants::BELL_DURATION);

    Ok(())
}

#[cfg(test)]
mod program_clipboard_tests {
    use super::admits_program_clipboard_write;

    #[test]
    fn only_the_pane_in_use_may_replace_the_clipboard_and_only_when_allowed() {
        assert!(admits_program_clipboard_write(true, true, 3, 3));
        // Turned off, a background window, or another pane or tab.
        assert!(!admits_program_clipboard_write(false, true, 3, 3));
        assert!(!admits_program_clipboard_write(true, false, 3, 3));
        assert!(!admits_program_clipboard_write(true, true, 3, 4));
    }
}

#[cfg(test)]
mod window_damage_tests {
    use super::{prepare_route_redraw, RouteRedrawDecision};
    use crate::context::renderable::PendingUpdate;
    use rio_backend::event::TerminalDamage;

    #[test]
    fn suppressed_route_damage_remains_pending_without_requesting_redraw() {
        for (unfocused, occluded, expected) in [
            (true, false, RouteRedrawDecision::Unfocused),
            (false, true, RouteRedrawDecision::Occluded),
            (true, true, RouteRedrawDecision::Unfocused),
        ] {
            let mut pending = PendingUpdate::default();
            assert_eq!(
                prepare_route_redraw(Some(&mut pending), unfocused, occluded),
                expected,
            );
            assert!(pending.is_dirty(), "suppression discarded the pane update");
        }
    }

    #[test]
    fn visible_route_damage_requests_redraw_and_preserves_damage_hint() {
        let mut pending = PendingUpdate::default();
        pending.set_terminal_damage(TerminalDamage::Partial);
        assert_eq!(
            prepare_route_redraw(Some(&mut pending), false, false),
            RouteRedrawDecision::Ready,
        );
        assert!(pending.is_dirty());
        assert_eq!(
            pending.take_terminal_damage(),
            Some(TerminalDamage::Partial)
        );
    }

    #[test]
    fn restored_window_keeps_every_affected_pane_ready_without_new_pty_output() {
        // The renderer consumes every dirty visible pane, not only the focused
        // pane. PTY damage notifications are coalesced until that consumption.
        let mut panes = [
            PendingUpdate::default(),
            PendingUpdate::default(),
            PendingUpdate::default(),
        ];
        assert_eq!(
            prepare_route_redraw(Some(&mut panes[0]), true, false),
            RouteRedrawDecision::Unfocused,
        );
        assert_eq!(
            prepare_route_redraw(Some(&mut panes[1]), false, true),
            RouteRedrawDecision::Occluded,
        );
        // A repeated wake does not clear pending work or dirty unrelated panes.
        prepare_route_redraw(Some(&mut panes[1]), true, true);
        assert!(panes[0].is_dirty());
        assert!(panes[1].is_dirty());
        assert!(!panes[2].is_dirty());
        for pane in &mut panes[..2] {
            pane.reset();
        }
        assert!(panes.iter().all(|pane| !pane.is_dirty()));
    }

    #[test]
    fn stale_route_redraw_keeps_existing_window_suppression_policy() {
        assert_eq!(
            prepare_route_redraw(None, false, false),
            RouteRedrawDecision::Ready
        );
        assert_eq!(
            prepare_route_redraw(None, true, false),
            RouteRedrawDecision::Unfocused
        );
        assert_eq!(
            prepare_route_redraw(None, false, true),
            RouteRedrawDecision::Occluded
        );
    }
}

#[cfg(test)]
mod custom_chrome_tests {
    use super::*;

    #[test]
    fn font_preference_request_accepts_exact_bounds_and_reset() {
        use rio_backend::event::FontSizeRequest;

        let mut preferences = UserPreferences::default();
        apply_font_size_request(&mut preferences, FontSizeRequest::Set(MIN_FONT_POINTS))
            .unwrap();
        assert_eq!(preferences.font_size, Some(MIN_FONT_POINTS));
        apply_font_size_request(&mut preferences, FontSizeRequest::Set(MAX_FONT_POINTS))
            .unwrap();
        assert_eq!(preferences.font_size, Some(MAX_FONT_POINTS));
        apply_font_size_request(&mut preferences, FontSizeRequest::Reset).unwrap();
        assert_eq!(preferences.font_size, None);
    }

    #[test]
    fn invalid_font_preference_request_is_side_effect_free() {
        use rio_backend::event::FontSizeRequest;

        for invalid in [
            f32::NAN,
            f32::INFINITY,
            MIN_FONT_POINTS - 0.01,
            MAX_FONT_POINTS + 0.01,
        ] {
            let mut preferences = UserPreferences {
                font_size: Some(18.0),
                appearance_theme: None,
                ..UserPreferences::default()
            };
            assert_eq!(
                apply_font_size_request(&mut preferences, FontSizeRequest::Set(invalid)),
                Err(PreferenceErrorCode::InvalidData)
            );
            assert_eq!(preferences.font_size, Some(18.0));
        }
    }

    #[test]
    fn every_runtime_load_failure_keeps_the_last_known_good_config() {
        let errors = [
            rio_backend::config::ConfigError::ErrLoadingConfig(
                "invalid test config".to_string(),
            ),
            rio_backend::config::ConfigError::ErrLoadingTheme(
                "invalid test theme".to_string(),
            ),
            rio_backend::config::ConfigError::PathNotFound,
        ];

        for error in errors {
            let decision = prepare_runtime_config_reload(Err(error));
            assert!(matches!(decision, RuntimeConfigReload::KeepLastGood(_)));
        }
    }

    #[test]
    fn runtime_reload_appends_platform_environment_once() {
        let mut loaded = rio_backend::config::Config {
            env_vars: vec!["BASE=value".into()],
            ..Default::default()
        };
        let platform = rio_backend::config::platform::PlatformConfig {
            env_vars: Some(vec!["PLATFORM=value".into()]),
            ..Default::default()
        };
        loaded.platform.windows = Some(platform.clone());
        loaded.platform.linux = Some(platform.clone());
        loaded.platform.macos = Some(platform);
        let RuntimeConfigReload::Apply(prepared) =
            prepare_runtime_config_reload(Ok(loaded))
        else {
            panic!("valid candidate must apply");
        };
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        assert_eq!(prepared.env_vars, ["BASE=value", "PLATFORM=value"]);
    }

    #[test]
    fn valid_runtime_reload_preserves_loaded_values() {
        let loaded = rio_backend::config::Config {
            line_height: 1.375,
            ..Default::default()
        };

        let RuntimeConfigReload::Apply(prepared) =
            prepare_runtime_config_reload(Ok(loaded))
        else {
            panic!("valid config must be applied");
        };

        assert_eq!(prepared.line_height, 1.375);
    }

    #[test]
    fn missing_font_reload_is_rejected_before_live_state_mutation() {
        let mut fonts = rio_backend::sugarloaf::font::SugarloafFonts::default();
        fonts.regular.family = "Automexia Definitely Missing Font 8f0ad83c".to_string();

        let fonts_not_found = match prepare_runtime_font_reload(true, fonts) {
            Err(fonts_not_found) => fonts_not_found,
            Ok(_) => panic!("an explicitly missing font must reject the candidate"),
        };

        assert!(fonts_not_found
            .iter()
            .any(|font| { font.family == "Automexia Definitely Missing Font 8f0ad83c" }));
    }

    #[test]
    fn resize_frame_covers_edges_and_corners() {
        assert_eq!(
            custom_resize_direction(0.0, 0.0, 1_280.0, 760.0),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            custom_resize_direction(1_279.0, 759.0, 1_280.0, 760.0),
            Some(ResizeDirection::SouthEast)
        );
        assert_eq!(
            custom_resize_direction(640.0, 759.0, 1_280.0, 760.0),
            Some(ResizeDirection::South)
        );
        assert_eq!(custom_resize_direction(640.0, 380.0, 1_280.0, 760.0), None);
    }

    #[test]
    fn hint_click_owns_both_halves_of_the_mouse_event() {
        assert!(should_report_terminal_mouse(false, true, false));
        assert!(!should_report_terminal_mouse(false, true, true));
        assert!(!should_report_terminal_mouse(true, true, false));
        assert!(!should_report_terminal_mouse(false, false, false));
    }

    #[test]
    fn palette_owns_wheel_before_pane_selection_terminal_scrollback_or_pty_input() {
        assert_eq!(
            wheel_event_target(true, false, false, false, true),
            WheelEventTarget::CommandPalette
        );
        assert_eq!(
            wheel_event_target(true, false, false, false, false),
            WheelEventTarget::Terminal
        );
        assert_eq!(
            wheel_event_target(true, true, false, false, true),
            WheelEventTarget::Blocked
        );
        assert_eq!(
            wheel_event_target(false, false, false, false, true),
            WheelEventTarget::Blocked
        );
        assert_eq!(
            wheel_event_target(true, false, false, true, true),
            WheelEventTarget::CommandPalette
        );
        assert_eq!(
            wheel_event_target(true, false, false, true, false),
            WheelEventTarget::Blocked
        );
    }

    #[test]
    fn connection_hub_owns_wheel_unless_something_is_stacked_above_it() {
        // The Hub scrolls its own list and never the terminal behind it.
        assert_eq!(
            wheel_event_target(true, false, true, false, false),
            WheelEventTarget::ConnectionHub
        );
        // Quit confirmation, other modals, the palette and non-terminal routes
        // still win, exactly as they did when the Hub blocked the wheel.
        assert_eq!(
            wheel_event_target(true, true, true, false, false),
            WheelEventTarget::Blocked
        );
        assert_eq!(
            wheel_event_target(true, false, true, true, false),
            WheelEventTarget::Blocked
        );
        assert_eq!(
            wheel_event_target(true, false, true, false, true),
            WheelEventTarget::Blocked
        );
        assert_eq!(
            wheel_event_target(false, false, true, false, false),
            WheelEventTarget::Blocked
        );
    }

    #[test]
    fn precision_trackpad_pixels_follow_logical_hidpi_geometry() {
        assert_eq!(logical_wheel_pixels(44.0, 1.0), 44.0);
        assert_eq!(logical_wheel_pixels(88.0, 2.0), 44.0);
        assert_eq!(logical_wheel_pixels(-132.0, 3.0), -44.0);
        assert_eq!(logical_wheel_pixels(f64::NAN, 1.0), 0.0);
        assert_eq!(logical_wheel_pixels(44.0, f32::INFINITY), 0.0);
        assert_eq!(logical_wheel_pixels(44.0, 0.0), 0.0);
        assert_eq!(logical_wheel_pixels(44.0, -1.0), 0.0);
    }

    #[test]
    fn intermediate_window_close_never_becomes_global_quit() {
        for count in [2, 8] {
            assert!(!close_requires_confirmation(
                CloseIntent::Window {
                    window_count: count
                },
                true
            ));
        }
        assert!(close_requires_confirmation(CloseIntent::Application, true));
    }

    #[test]
    fn all_last_window_close_routes_use_confirmation_overlay_when_enabled() {
        for enabled in [false, true] {
            assert_eq!(
                close_requires_confirmation(
                    CloseIntent::Window { window_count: 1 },
                    enabled
                ),
                enabled
            );
            assert_eq!(
                close_requires_confirmation(CloseIntent::Application, enabled),
                enabled
            );
        }
    }

    #[test]
    fn zero_window_teardown_never_reopens_confirmation() {
        assert!(!close_requires_confirmation(
            CloseIntent::Window { window_count: 0 },
            false
        ));
        assert!(!close_requires_confirmation(
            CloseIntent::Window { window_count: 0 },
            true
        ));
    }
}
