pub mod activity;
pub(crate) mod attention;
mod closing_routes;
pub(crate) mod command_actions;
mod every_pane;
mod exit;
pub mod external_tool_runner;
mod focus;
pub mod launch;
pub mod launch_broker;
pub(crate) mod paste;
mod program_status;
mod recovery;
pub mod renderable;
mod start_folder;
#[cfg(test)]
mod start_folder_tests;
pub mod title;
#[cfg(any(windows, test))]
mod wsl_preflight;

use automexia_extension_api::{EnvironmentCapsule, OperationId, SessionId};

use crate::ansi::CursorShape;
use crate::context::title::{
    create_title_extra_from_context, update_title, ContextTitle,
};
use crate::event::sync::FairMutex;
use crate::event::{Msg, RioEvent};
use crate::ime::Ime;
pub use crate::layout::{ContextDimension, ContextGrid, ContextGridItem};
use crate::messenger::Messenger;
use crate::performer::{Machine, PtyWorkerLease, PtyWorkerRegistry};
use closing_routes::ClosingRoutes;
use launch::{LiveSessionMetadata, SessionLaunchDescriptor};
use renderable::Cursor;
use renderable::RenderableContent;
use rio_backend::config::layout::Margin;
use rio_backend::config::{working_dir, Shell};
use smallvec::{smallvec, SmallVec};

use rio_backend::crosswords::{Crosswords, MIN_COLUMNS, MIN_LINES};
use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};
use rio_backend::event::EventListener;
use rio_backend::event::WindowId;
use rio_backend::selection::SelectionRange;
use rio_backend::sugarloaf::{font::SugarloafFont, Rect, Sugarloaf, SugarloafErrors};
use std::collections::VecDeque;
use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Global atomic counter for generating unique route IDs
static ROUTE_ID_COUNTER: AtomicUsize = AtomicUsize::new(1);

// Global atomic counter for generating unique rich text IDs
static RICH_TEXT_ID_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Generate a unique rich text ID for terminal contexts
pub fn next_rich_text_id() -> usize {
    RICH_TEXT_ID_COUNTER.fetch_add(1, Ordering::Relaxed)
}

#[cfg(target_os = "windows")]
use teletypewriter::create_pty;
#[cfg(not(target_os = "windows"))]
use teletypewriter::{create_pty_with_fork_environment, create_pty_with_spawn};

#[allow(
    dead_code,
    reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedRouteReservation {
    route_id: usize,
    operation_id: OperationId,
    session_id: SessionId,
    capsule_revision: u64,
}

#[allow(
    dead_code,
    reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
)]
impl ManagedRouteReservation {
    pub const fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    pub const fn session_id(&self) -> SessionId {
        self.session_id
    }

    pub const fn capsule_revision(&self) -> u64 {
        self.capsule_revision
    }
    #[cfg(test)]
    pub(crate) fn test(route_id: usize) -> Self {
        let numeric_id = u64::try_from(route_id).expect("test route fits in u64");
        Self {
            route_id,
            operation_id: OperationId::new(numeric_id),
            session_id: SessionId::new(numeric_id),
            capsule_revision: 1,
        }
    }
}

#[allow(
    dead_code,
    reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedPublishError {
    CapacityExceeded,
    InvalidScope,
    PtyUnavailable,
    PublicationFailed,
}

impl std::fmt::Display for ManagedPublishError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::CapacityExceeded => "the terminal tab limit was reached",
            Self::InvalidScope => "the reviewed session scope is stale",
            Self::PtyUnavailable => "the reviewed external tool could not start",
            Self::PublicationFailed => "the new terminal route could not be published",
        })
    }
}

impl std::error::Error for ManagedPublishError {}

struct ManagedSessionGuard {
    runner: external_tool_runner::ExternalToolRunner,
    lease: launch_broker::OperationLease,
    reconciled: bool,
}

impl ManagedSessionGuard {
    fn complete(
        &mut self,
        outcome: external_tool_runner::ManagedProcessOutcome,
    ) -> Option<external_tool_runner::ManagedCompletion> {
        if self.reconciled {
            return None;
        }
        let completion = self
            .runner
            .complete_with_outcome(
                self.lease,
                external_tool_runner::current_time_ms(),
                outcome,
            )
            .ok()?;
        self.reconciled = true;
        Some(completion)
    }
}

impl Drop for ManagedSessionGuard {
    fn drop(&mut self) {
        if !self.reconciled {
            let _ = self
                .runner
                .cancel(self.lease, external_tool_runner::current_time_ms());
        }
        self.runner.revoke_session(
            self.lease.session_id(),
            external_tool_runner::current_time_ms(),
        );
    }
}

pub struct Context<T: EventListener> {
    pub route_id: usize,
    pub terminal: Arc<FairMutex<Crosswords<T>>>,
    pub renderable_content: RenderableContent,
    pub messenger: Messenger,
    #[cfg(not(target_os = "windows"))]
    pub main_fd: Arc<i32>,
    pub shell_pid: u32,
    /// Immutable launch intent used to create independent session clones.
    pub launch_descriptor: SessionLaunchDescriptor,
    pub profile_colors: Option<rio_backend::config::colors::Colors>,
    pub profile_icon: Option<String>,
    /// Typed recovery identity, separate from user-facing launch labels.
    recovery_profile: Option<crate::automexia::session_recovery::Profile>,
    /// Non-secret identity capsule owned by this route. Clones always receive
    /// a new session ID and never share this object or extension cache state.
    pub environment_capsule: EnvironmentCapsule,
    pub rich_text_id: usize,
    pub dimension: ContextDimension,
    pub title: ContextTitle,
    pub ime: Ime,
    /// What this pane's programs report with OSC 7501.
    pub program_status: Option<rio_backend::ansi::program_status::ProgramStatus>,
    /// What happened here while the user was looking elsewhere.
    unseen: Option<attention::Unseen>,
    /// The newest program status already offered as a desktop notification.
    announced_revision: u64,
    managed_session: Option<ManagedSessionGuard>,
    _io_thread: Option<PtyWorkerLease>,
    shutdown_requested: AtomicBool,
    /// Runs one of Automexia's own screens, which is closed without asking.
    pub(crate) is_app_screen: bool,
    /// Something was typed or pasted into this session.
    pub(crate) received_input: bool,
    /// Its program failed before any input, and the pane stays open to show it.
    pub(crate) held: bool,
    /// Windows handed this program over, so its pane closes when it ends.
    pub(crate) handed_over: bool,
    /// The shell this pane was asked to run, before Automexia adds its own
    /// arguments, so that an administrator window can start it again.
    pub(crate) requested_shell: Option<Shell>,
}

impl<T: rio_backend::event::EventListener> Drop for Context<T> {
    fn drop(&mut self) {
        crate::automexia::runtime::retire_devops_session(self.route_id);
        // Application/window teardown broadcasts before contexts are dropped so
        // every owned PTY can consume its graceful budget concurrently. Keep
        // this request as the single-context fallback for every other drop path.
        let _ = self.request_pty_shutdown();
        #[cfg(not(target_os = "windows"))]
        let managed = self.managed_session.is_some();

        // `create_dead_context` uses 1 as a placeholder PID, so guard against
        // signalling init (1) or our own process group (0).
        #[cfg(not(target_os = "windows"))]
        if !managed && self.shell_pid > 1 {
            teletypewriter::kill_pid(self.shell_pid as i32);
        }

        // The application retains join ownership after this pane disappears.
        // Dropping the lease schedules bounded, nonblocking completion polling.
        drop(self._io_thread.take());
    }
}

impl<T: EventListener> Context<T> {
    /// This pane shows a program that was started elsewhere. The configured
    /// shell's launch says nothing about what it is or where it runs.
    pub(crate) fn mark_handed_over(&mut self) {
        self.handed_over = true;
        self.requested_shell = None;
        self.launch_descriptor =
            SessionLaunchDescriptor::new(None, Vec::new(), Vec::new(), None, None);
        self.environment_capsule.cwd = None;
    }

    /// Both tab strips consume the same route-owned snapshot, never OSC titles
    /// or a blocking terminal lock. Shell startup text is not OS identity.
    pub fn tab_profile_identity(&self) -> Option<String> {
        let content = &self.renderable_content;
        // Scope transitions can precede the next render snapshot. Observe
        // them immediately when available, but never wait for the PTY lock.
        if let Some(terminal) = self.terminal.try_lock_unfair() {
            if terminal.integration_scope_active() {
                return Some(
                    terminal
                        .integration_scope()
                        .filter(|scope| scope.shell != "unknown")
                        .map_or_else(
                            || "SSH".to_owned(),
                            |scope| format!("SSH · {}", scope.shell),
                        ),
                );
            }
        } else if content.remote_session.active() {
            return Some(content.remote_session.presentation().map_or_else(
                || "SSH".to_owned(),
                |remote| format!("SSH · {}", remote.shell),
            ));
        }
        let os_name = content.shell_os_name.as_deref().filter(|name| {
            content.shell_integration
                && automexia_extension_api::valid_os_name(name)
                && !name.eq_ignore_ascii_case("Windows")
        });
        let seed_name = content
            .initial_os_brand
            .filter(|brand| *brand != automexia_ui_model::os_brand::WINDOWS)
            .map(|brand| brand.name);
        [
            os_name,
            content.shell_distro.as_deref(),
            content.shell_name.as_deref(),
            seed_name,
            self.launch_descriptor.wsl_distro(),
            self.launch_descriptor.profile_identity(),
            self.launch_descriptor.program(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(ToOwned::to_owned)
    }

    pub fn tab_os_brand(&self) -> Option<automexia_ui_model::os_brand::OsBrand> {
        use automexia_ui_model::os_brand::OsBrand;
        let content = &self.renderable_content;
        let program = self.launch_descriptor.program().unwrap_or_default();
        let executable = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let remote = self.terminal.try_lock_unfair().map_or_else(
            || content.remote_session.active(),
            |terminal| terminal.integration_scope_active(),
        );
        if remote
            || executable.eq_ignore_ascii_case("ssh")
            || executable.eq_ignore_ascii_case("ssh.exe")
        {
            return None;
        }
        if !content.session_context_rejected {
            if let Some(name) = content.shell_os_name.as_deref().filter(|name| {
                content.shell_integration && automexia_extension_api::valid_os_name(name)
            }) {
                return Some(OsBrand::from_name(name));
            }
            if let Some(distro) = content.shell_distro.as_deref() {
                return Some(OsBrand::from_name(distro));
            }
            if let Some(brand) = content.initial_os_brand {
                return Some(brand);
            }
        }
        Some(self.launch_descriptor.wsl_distro().map_or_else(
            || {
                if executable.eq_ignore_ascii_case("wsl")
                    || executable.eq_ignore_ascii_case("wsl.exe")
                {
                    automexia_ui_model::os_brand::LINUX
                } else {
                    OsBrand::host()
                }
            },
            OsBrand::from_name,
        ))
    }

    /// Ask this context's PTY worker to terminate exactly once.
    ///
    /// Returning whether this call won the request race lets aggregate owners
    /// prove that active, background, split, pane-tab, and parked contexts were
    /// all covered without publishing process identities.
    #[inline]
    pub fn request_pty_shutdown(&self) -> bool {
        if self.shutdown_requested.swap(true, Ordering::AcqRel) {
            return false;
        }
        let _ = self.messenger.channel.send(Msg::Shutdown);
        true
    }

    #[inline]
    pub fn set_selection(&mut self, selection_range: Option<SelectionRange>) {
        let old_selection = self.renderable_content.selection_range;
        let has_updated = old_selection != selection_range;

        if has_updated {
            // Selection affects terminal line rendering, so use terminal damage
            self.renderable_content
                .pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
        }

        self.renderable_content.selection_range = selection_range;
    }

    #[inline]
    pub fn set_hyperlink_range(&mut self, hyperlink_range: Option<SelectionRange>) {
        let old_hyperlink = self.renderable_content.hyperlink_range;

        if old_hyperlink != hyperlink_range {
            // Hyperlinks affect terminal line rendering, so use terminal damage
            self.renderable_content
                .pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
        }

        self.renderable_content.hyperlink_range = hyperlink_range;
    }

    #[inline]
    pub fn has_hyperlink_range(&self) -> bool {
        self.renderable_content.hyperlink_range.is_some()
    }

    #[inline]
    pub fn cursor_from_ref(&self) -> Cursor {
        Cursor {
            state: self.renderable_content.cursor.state.new_from_self(),
            content: self.renderable_content.cursor.content_ref,
            content_ref: self.renderable_content.cursor.content_ref,
            is_ime_enabled: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct ContextManagerConfig {
    pub defer_initial_pty: bool,
    pub workers: PtyWorkerRegistry,
    /// Build contexts without spawning a PTY (see
    /// `create_dead_context`). Unit tests fork one real `$SHELL` per
    /// context otherwise, which is slow and flaky under the parallel
    /// test runner (fork failures surface as random test panics).
    #[cfg(test)]
    pub dead_pty: bool,
    pub shell: Shell,
    /// Configuration-owned overrides only; the inherited process environment
    /// remains owned by the OS launch path.
    pub environment: Vec<(String, String)>,
    pub profile_identity: Option<String>,
    #[cfg(not(target_os = "windows"))]
    pub use_fork: bool,
    pub working_dir: Option<String>,
    pub spawn_performer: bool,
    pub cwd: bool,
    pub is_native: bool,
    pub should_update_title_extra: bool,
    pub split_color: [f32; 4],
    pub split_active_color: [f32; 4],
    pub panel: rio_backend::config::layout::Panel,
    pub footer_appearance: rio_backend::config::presentation::FooterAppearance,
    pub title: rio_backend::config::title::Title,
    pub keyboard: rio_backend::config::keyboard::Keyboard,
    pub scrollback_history_limit: usize,
    /// Whether panes let programs replace the clipboard with OSC 52.
    pub program_clipboard_write: bool,
    /// Whether new sessions keep the person's own shell prompt.
    pub keep_shell_prompt: bool,
}

const DEFAULT_CONTEXT_CAPACITY: usize = 28;

const MAX_PARKED_TOPOLOGIES: usize = 8;
const MAX_PARKED_HISTORY_LINES: usize = 250_000;
const PARKED_TOPOLOGY_TTL: Duration = Duration::from_secs(5 * 60);

struct ParkedTopLevel<T: EventListener> {
    grid: ContextGrid<T>,
    index: usize,
    parked_at: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParkedTopologySummary {
    pub sessions: usize,
    pub history_lines: usize,
    pub remaining_seconds: u64,
}

#[derive(Clone, Copy, Debug)]
struct RestoredTopLevel {
    route_id: usize,
    index: usize,
}
/// A tab color edit follows tab reordering, but rejects changed pane ownership.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabColorTarget(Vec<usize>);

#[cfg(test)]
impl TabColorTarget {
    pub(crate) fn for_test(routes: Vec<usize>) -> Self {
        Self(routes)
    }
}

pub struct ContextManager<T: EventListener> {
    contexts: SmallVec<[ContextGrid<T>; DEFAULT_CONTEXT_CAPACITY]>,
    current_index: usize,
    current_route: usize,
    /// The pane last reported as focused (DECSET 1004); `None` while the
    /// window is unfocused. A new window counts as focused until told not.
    focused_route: Option<usize>,
    capacity: usize,
    event_proxy: T,
    window_id: WindowId,
    pub config: ContextManagerConfig,
    last_title_update: Option<Instant>,
    /// PTYs intentionally removed by UI actions. Their asynchronous shutdown
    /// events are acknowledgements, not requests to close another tab.
    closing_routes: ClosingRoutes,
    /// Closed top-level tabs whose independent PTYs remain parked for a
    /// bounded undo window. They are isolated per OS-window manager.
    parked_topologies: VecDeque<ParkedTopLevel<T>>,
    restored_topologies: VecDeque<RestoredTopLevel>,
    #[cfg(windows)]
    wsl_preflight: wsl_preflight::WslPreflight,
}

/// Take the folder of the running program, unless it has since been removed or
/// cannot be entered. The configured folder then stays.
#[cfg(not(target_os = "windows"))]
fn inherit_folder(configured: &mut Option<String>, running: &std::path::Path) {
    let running = running.to_string_lossy();
    if working_dir::is_usable(&running) {
        *configured = Some(running.into_owned());
    }
}

pub fn create_dead_context<T: rio_backend::event::EventListener>(
    event_proxy: T,
    window_id: WindowId,
    route_id: usize,
    rich_text_id: usize,
    dimension: ContextDimension,
) -> Context<T> {
    let launch_descriptor = SessionLaunchDescriptor::default();
    let environment_capsule = launch_descriptor
        .environment_capsule(SessionId::new(route_id as u64), 1)
        .expect("the default launch descriptor produces a valid capsule");
    let terminal = Crosswords::new(
        dimension,
        CursorShape::Block,
        event_proxy,
        window_id,
        route_id,
        // Dead context never sees new input — no scrollback needed.
        0,
    );
    let terminal: Arc<FairMutex<Crosswords<T>>> = Arc::new(FairMutex::new(terminal));
    let (sender, _receiver) = corcovado::channel::channel();

    Context {
        route_id,
        #[cfg(not(target_os = "windows"))]
        main_fd: Arc::new(-1),
        shell_pid: 1,
        launch_descriptor,
        profile_colors: None,
        profile_icon: None,
        recovery_profile: None,
        environment_capsule,
        messenger: Messenger::new(sender),
        renderable_content: RenderableContent::new(Cursor::default()),
        terminal,
        rich_text_id,
        dimension,
        title: ContextTitle::default(),
        ime: Ime::new(),
        program_status: None,
        unseen: None,
        announced_revision: 0,
        managed_session: None,
        _io_thread: None,
        shutdown_requested: AtomicBool::new(false),
        is_app_screen: false,
        received_input: false,
        held: false,
        handed_over: false,
        requested_shell: None,
    }
}

#[cfg(test)]
pub fn create_mock_context<
    T: rio_backend::event::EventListener + Clone + std::marker::Send + 'static,
>(
    event_proxy: T,
    window_id: WindowId,
    rich_text_id: usize,
    dimension: ContextDimension,
) -> Context<T> {
    let config = ContextManagerConfig {
        dead_pty: true,
        ..ContextManagerConfig::default()
    };
    ContextManager::create_context(
        (&Cursor::default(), false),
        event_proxy.clone(),
        window_id,
        rich_text_id,
        dimension,
        &config,
    )
    .unwrap()
}

impl<T: EventListener + Clone + std::marker::Send + 'static> ContextManager<T> {
    #[inline]
    fn acknowledge_intentional_close(&mut self, route_id: usize) -> bool {
        self.closing_routes.remove(&route_id)
    }

    #[allow(
        dead_code,
        reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
    )]
    #[inline]
    pub fn reserve_managed_route(
        &self,
    ) -> Result<ManagedRouteReservation, ManagedPublishError> {
        if self.contexts.len() >= self.capacity {
            return Err(ManagedPublishError::CapacityExceeded);
        }
        let route_id = ROUTE_ID_COUNTER.fetch_add(1, Ordering::SeqCst);
        let numeric_id =
            u64::try_from(route_id).map_err(|_| ManagedPublishError::InvalidScope)?;
        if numeric_id == 0 {
            return Err(ManagedPublishError::InvalidScope);
        }
        Ok(ManagedRouteReservation {
            route_id,
            operation_id: OperationId::new(numeric_id),
            session_id: SessionId::new(numeric_id),
            capsule_revision: 1,
        })
    }

    #[allow(
        dead_code,
        reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
    )]
    #[allow(clippy::too_many_arguments)]
    fn create_managed_context(
        cursor_state: (&Cursor, bool),
        event_proxy: T,
        window_id: WindowId,
        rich_text_id: usize,
        dimension: ContextDimension,
        config: &ContextManagerConfig,
        reservation: ManagedRouteReservation,
        guarded: external_tool_runner::GuardedLaunch,
        runner: external_tool_runner::ExternalToolRunner,
    ) -> Result<Context<T>, ManagedPublishError> {
        let (launch_descriptor, executable, lease) = guarded.into_parts();
        if lease.operation_id() != reservation.operation_id
            || lease.session_id() != reservation.session_id
            || lease.capsule_revision() != reservation.capsule_revision
        {
            return Err(ManagedPublishError::InvalidScope);
        }
        let environment_capsule = launch_descriptor
            .environment_capsule(reservation.session_id, reservation.capsule_revision)
            .map_err(|_| ManagedPublishError::InvalidScope)?;

        let worker_slot = config
            .workers
            .reserve()
            .map_err(|_| ManagedPublishError::CapacityExceeded)?;

        let cols: u16 = dimension.columns.try_into().unwrap_or(MIN_COLUMNS as u16);
        let rows: u16 = dimension.lines.try_into().unwrap_or(MIN_LINES as u16);
        #[cfg(not(target_os = "windows"))]
        let initial_winsize = crate::renderer::utils::terminal_dimensions(&dimension);

        let mut terminal = Crosswords::new(
            dimension,
            cursor_state.0.state.content,
            event_proxy.clone(),
            window_id,
            reservation.route_id,
            config.scrollback_history_limit,
        );
        terminal.set_default_cursor_style(cursor_state.0.state.content, cursor_state.1);
        terminal.set_program_clipboard_write(config.program_clipboard_write);
        let terminal: Arc<FairMutex<Crosswords<T>>> = Arc::new(FairMutex::new(terminal));

        #[cfg(not(target_os = "windows"))]
        let pty = teletypewriter::create_exact_pty(
            executable,
            launch_descriptor.args().to_vec(),
            &launch_descriptor
                .starting_directory()
                .map(ToOwned::to_owned),
            launch_descriptor.environment().to_vec(),
            cols,
            rows,
            initial_winsize.width,
            initial_winsize.height,
        )
        .map_err(|_| ManagedPublishError::PtyUnavailable)?;

        #[cfg(target_os = "windows")]
        let pty = teletypewriter::create_exact_pty(
            executable,
            launch_descriptor.args().to_vec(),
            &launch_descriptor
                .starting_directory()
                .map(ToOwned::to_owned),
            launch_descriptor.environment().to_vec(),
            cols,
            rows,
        )
        .map_err(|_| ManagedPublishError::PtyUnavailable)?;

        #[cfg(not(target_os = "windows"))]
        let main_fd = pty.child.id.clone();
        #[cfg(not(target_os = "windows"))]
        let shell_pid = *pty.child.pid.clone() as u32;
        #[cfg(target_os = "windows")]
        let shell_pid = {
            pty.set_owner_window(window_id.into());
            pty.child_watcher()
                .pid()
                .map(std::num::NonZeroU32::get)
                .unwrap_or(0)
        };

        let machine = Machine::new(
            Arc::clone(&terminal),
            pty,
            event_proxy,
            window_id,
            reservation.route_id,
        )
        .map_err(|_| ManagedPublishError::PtyUnavailable)?;
        let messenger = Messenger::new(machine.channel());
        let io_thread = Some(worker_slot.attach(machine.spawn()));

        Ok(Context {
            route_id: reservation.route_id,
            #[cfg(not(target_os = "windows"))]
            main_fd,
            shell_pid,
            launch_descriptor,
            profile_colors: None,
            profile_icon: None,
            recovery_profile: None,
            environment_capsule,
            messenger,
            terminal,
            rich_text_id,
            renderable_content: RenderableContent::new(cursor_state.0.clone()),
            dimension,
            title: ContextTitle::default(),
            ime: Ime::new(),
            program_status: None,
            unseen: None,
            announced_revision: 0,
            managed_session: Some(ManagedSessionGuard {
                runner,
                lease,
                reconciled: false,
            }),
            _io_thread: io_thread,
            shutdown_requested: AtomicBool::new(false),
            is_app_screen: false,
            received_input: false,
            held: false,
            handed_over: false,
            requested_shell: None,
        })
    }

    #[allow(
        dead_code,
        reason = "the reviewed M3 route seam remains dormant until managed SSH activation is approved"
    )]
    pub fn publish_managed_context(
        &mut self,
        reservation: ManagedRouteReservation,
        guarded: external_tool_runner::GuardedLaunch,
        runner: external_tool_runner::ExternalToolRunner,
        rich_text_id: usize,
    ) -> Result<usize, ManagedPublishError> {
        if self.contexts.len() >= self.capacity {
            let lease = guarded.lease();
            let _ = runner.cancel(lease, external_tool_runner::current_time_ms());
            runner.revoke_session(
                lease.session_id(),
                external_tool_runner::current_time_ms(),
            );
            return Err(ManagedPublishError::CapacityExceeded);
        }

        let lease = guarded.lease();
        if lease.operation_id() != reservation.operation_id
            || lease.session_id() != reservation.session_id
            || lease.capsule_revision() != reservation.capsule_revision
        {
            let _ = runner.cancel(lease, external_tool_runner::current_time_ms());
            runner.revoke_session(
                lease.session_id(),
                external_tool_runner::current_time_ms(),
            );
            return Err(ManagedPublishError::InvalidScope);
        }

        let (cursor, blinking, dimension, viewport, scaled_margin) = {
            let current = self.current();
            let dimension = if self.current_grid().len() > 1 {
                self.current_grid().grid_dimension()
            } else {
                current.dimension
            };
            (
                current.cursor_from_ref(),
                current.renderable_content.has_blinking_enabled,
                dimension,
                (
                    self.contexts[self.current_index].width,
                    self.contexts[self.current_index].height,
                ),
                self.contexts[self.current_index].scaled_margin,
            )
        };

        let new_context = match Self::create_managed_context(
            (&cursor, blinking),
            self.event_proxy.clone(),
            self.window_id,
            rich_text_id,
            dimension,
            &self.config,
            reservation,
            guarded,
            runner.clone(),
        ) {
            Ok(context) => context,
            Err(error) => {
                let _ = runner.cancel(lease, external_tool_runner::current_time_ms());
                runner.revoke_session(
                    lease.session_id(),
                    external_tool_runner::current_time_ms(),
                );
                return Err(error);
            }
        };

        let route_id = new_context.route_id;
        self.contexts.push(
            ContextGrid::new_with_viewport(
                new_context,
                scaled_margin,
                self.config.split_color,
                self.config.split_active_color,
                self.config.panel,
                viewport.0,
                viewport.1,
            )
            .with_footer(self.config.footer_appearance),
        );

        if runner.mark_published(lease, route_id).is_err() {
            self.contexts.pop();
            return Err(ManagedPublishError::PublicationFailed);
        }

        self.current_index = self.contexts.len() - 1;
        self.current_route = route_id;
        Ok(route_id)
    }

    fn create_context(
        cursor_state: (&Cursor, bool),
        event_proxy: T,
        window_id: WindowId,
        rich_text_id: usize,
        dimension: ContextDimension,
        config: &ContextManagerConfig,
    ) -> Result<Context<T>, Box<dyn Error>> {
        Self::create_context_with_history(
            cursor_state,
            event_proxy,
            window_id,
            rich_text_id,
            dimension,
            config,
            None,
        )
    }

    fn create_context_with_history(
        cursor_state: (&Cursor, bool),
        event_proxy: T,
        window_id: WindowId,
        rich_text_id: usize,
        dimension: ContextDimension,
        config: &ContextManagerConfig,
        history: Option<&rio_backend::crosswords::archive::DisplayArchive>,
    ) -> Result<Context<T>, Box<dyn Error>> {
        let route_id = ROUTE_ID_COUNTER.fetch_add(1, Ordering::SeqCst);

        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let launch_program =
            crate::automexia::shell::normalized_program(config.shell.program.as_deref());
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        let launch_program = config.shell.program.clone();

        #[cfg(target_os = "windows")]
        let launch_args = crate::automexia::shell::normalized_args(
            launch_program.as_deref(),
            &config.shell.args,
            crate::automexia::shell_integration::session_available(),
        );
        #[cfg(not(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        )))]
        let launch_args = config.shell.args.clone();

        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        let mut launch_environment = config.environment.clone();
        #[cfg(not(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        )))]
        let launch_environment = config.environment.clone();
        #[cfg(target_os = "windows")]
        {
            let module_root =
                std::env::var(crate::automexia::shell_integration::POWERSHELL_MODULE_ENV)
                    .ok();
            let policy_permits = crate::automexia::shell::windows_editor_policy_permits(
                &config.shell.args,
                &launch_environment,
            );
            crate::automexia::shell::prepare_windows_session_environment(
                launch_program.as_deref(),
                &config.shell.args,
                &mut launch_environment,
                module_root.as_deref(),
                crate::automexia::shell_integration::session_available(),
                policy_permits,
            );
        }
        #[cfg(target_os = "linux")]
        let launch_args = {
            let root = std::env::var_os(crate::automexia::shell_integration::ROOT_ENV)
                .map(std::path::PathBuf::from);
            crate::automexia::shell::prepare_linux_session(
                launch_program.as_deref(),
                &config.shell.args,
                &mut launch_environment,
                root.as_deref(),
            )
        };

        #[cfg(target_os = "macos")]
        let launch_args = {
            let root = std::env::var_os(crate::automexia::shell_integration::ROOT_ENV)
                .map(std::path::PathBuf::from);
            crate::automexia::shell::prepare_macos_session(
                launch_program.as_deref(),
                &config.shell.args,
                &mut launch_environment,
                root.as_deref(),
                config.use_fork,
            )
        };

        crate::automexia::shell_integration::apply_prompt_preference(
            &mut launch_environment,
            config.keep_shell_prompt,
            std::env::var_os(crate::automexia::shell_integration::KEEP_PROMPT_ENV)
                .is_some(),
        );

        // Let any extension that offers a pane environment add its variables,
        // for example so an agent started here can find the agent workspace.
        // The host validates what it is offered; this reads memory only.
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        crate::automexia::extension_host::host().apply_pane_environment(
            route_id,
            &mut launch_environment,
            std::env::var("WSLENV").ok().as_deref(),
            cfg!(windows),
        );

        let starting_directory = config
            .working_dir
            .as_deref()
            // An empty setting is an unset one.
            .filter(|directory| !directory.is_empty())
            .map(|directory| {
                working_dir::expand_home(directory, dirs::home_dir().as_deref())
            });
        let mut launch_descriptor = SessionLaunchDescriptor::new(
            launch_program,
            launch_args,
            launch_environment,
            config.profile_identity.clone(),
            starting_directory,
        );
        let mut environment_capsule =
            launch_descriptor.environment_capsule(SessionId::new(route_id as u64), 1)?;
        let _launch_contract = launch_descriptor.launch_contract(
            OperationId::new(route_id as u64),
            SessionId::new(route_id as u64),
            environment_capsule.revision,
        );

        #[cfg(test)]
        if config.dead_pty {
            let mut context = create_dead_context(
                event_proxy,
                window_id,
                route_id,
                rich_text_id,
                dimension,
            );
            context.launch_descriptor = launch_descriptor;
            context.environment_capsule = environment_capsule;
            context.requested_shell = Some(config.shell.clone());
            if history
                .is_some_and(|history| !context.terminal.lock().restore_display(history))
            {
                return Err("Invalid recovered display history".into());
            }
            return Ok(context);
        }

        // The first tab of a handed-over launch shows the program that Windows
        // gave this process instead of starting one (ADR 0133).
        let handed_over = crate::automexia::default_terminal::take_session();
        let started_here = handed_over.is_none();

        // No process can start in a folder that is not there. The session then
        // starts as if none had been asked for.
        if let Some(directory) = launch_descriptor
            .starting_directory()
            .filter(|_| started_here)
        {
            if !working_dir::is_usable(directory) {
                start_folder::explain(directory, &event_proxy, window_id);
                launch_descriptor.clear_starting_directory();
                environment_capsule.cwd = None;
            }
        }

        // Capacity is reserved before native process creation, including errors
        // and rapid close/open storms. Never launch an unowned overflow worker.
        let worker_slot = config
            .spawn_performer
            .then(|| config.workers.reserve())
            .transpose()?;

        let cols: u16 = dimension.columns.try_into().unwrap_or(MIN_COLUMNS as u16);
        let rows: u16 = dimension.lines.try_into().unwrap_or(MIN_LINES as u16);
        #[cfg(not(target_os = "windows"))]
        let initial_winsize = crate::renderer::utils::terminal_dimensions(&dimension);

        let mut terminal = Crosswords::new(
            dimension,
            cursor_state.0.state.content,
            event_proxy.clone(),
            window_id,
            route_id,
            config.scrollback_history_limit,
        );
        terminal.set_default_cursor_style(cursor_state.0.state.content, cursor_state.1);
        terminal.set_program_clipboard_write(config.program_clipboard_write);
        if history.is_some_and(|history| !terminal.restore_display(history)) {
            return Err("Invalid recovered display history".into());
        }
        // Installing WSL reports its own progress; a distribution that has to
        // boot first leaves the pane empty.
        if started_here
            && launch_descriptor.is_wsl()
            && !launch_descriptor.is_wsl_setup_install()
        {
            terminal.expect_wsl_start();
        }
        if let Some(title) = handed_over.as_ref().and_then(|session| session.title()) {
            rio_backend::performer::handler::Handler::set_title(
                &mut terminal,
                Some(title.into()),
            );
        }
        let terminal: Arc<FairMutex<Crosswords<T>>> = Arc::new(FairMutex::new(terminal));

        let pty;
        #[cfg(not(target_os = "windows"))]
        {
            // Both policies use the same transactional owner. Deliver the
            // complete descriptor without changing macOS native login policy.
            if config.use_fork {
                tracing::info!("automexia -> teletypewriter: create_pty_with_fork");
                pty = match create_pty_with_fork_environment(
                    launch_descriptor.program(),
                    launch_descriptor.args(),
                    &launch_descriptor
                        .starting_directory()
                        .map(ToOwned::to_owned),
                    (!launch_descriptor.environment().is_empty())
                        .then(|| launch_descriptor.environment().to_vec()),
                    cols,
                    rows,
                    initial_winsize.width,
                    initial_winsize.height,
                ) {
                    Ok(created_pty) => created_pty,
                    Err(err) => {
                        tracing::error!("{err:?}");
                        return Err(Box::new(err));
                    }
                }
            } else {
                tracing::info!("automexia -> teletypewriter: create_pty_with_spawn");
                pty = match create_pty_with_spawn(
                    launch_descriptor.program(),
                    launch_descriptor.args().to_vec(),
                    &launch_descriptor
                        .starting_directory()
                        .map(ToOwned::to_owned),
                    (!launch_descriptor.environment().is_empty())
                        .then(|| launch_descriptor.environment().to_vec()),
                    cols,
                    rows,
                    initial_winsize.width,
                    initial_winsize.height,
                ) {
                    Ok(created_pty) => created_pty,
                    Err(err) => {
                        tracing::error!("{err:?}");
                        return Err(Box::new(err));
                    }
                }
            };
        }

        #[cfg(not(target_os = "windows"))]
        let main_fd = pty.child.id.clone();
        #[cfg(not(target_os = "windows"))]
        let shell_pid = *pty.child.pid.clone() as u32;
        #[cfg(target_os = "windows")]
        let shell_pid;

        #[cfg(target_os = "windows")]
        {
            let session = match handed_over {
                Some(session) => session.attach(cols, rows),
                None => create_pty(
                    launch_descriptor.program(),
                    launch_descriptor.args().to_vec(),
                    &launch_descriptor
                        .starting_directory()
                        .map(ToOwned::to_owned),
                    (!launch_descriptor.environment().is_empty())
                        .then(|| launch_descriptor.environment().to_vec()),
                    cols,
                    rows,
                ),
            };
            pty = match session {
                Ok(created_pty) => created_pty,
                Err(err) => {
                    tracing::error!("{err:?}");
                    return Err(Box::new(err));
                }
            };
            pty.set_owner_window(window_id.into());
            shell_pid = pty
                .child_watcher()
                .pid()
                .map(std::num::NonZeroU32::get)
                .unwrap_or(0);
            // A WSL profile, split, clone or recovered session counts as WSL use.
            if started_here && launch_descriptor.is_wsl() {
                use crate::automexia::wsl::keep_warm;
                if let Some(target) = keep_warm::Target::from_launch(
                    launch_descriptor.args(),
                    launch_descriptor.wsl_distro(),
                ) {
                    keep_warm::note_used(target);
                }
            }
        }

        let machine = Machine::new(
            Arc::clone(&terminal),
            pty,
            event_proxy.clone(),
            window_id,
            route_id,
        )?;
        let channel = machine.channel();
        let io_thread = worker_slot.map(|slot| slot.attach(machine.spawn()));

        let messenger = Messenger::new(channel);

        let mut context = Context {
            route_id,
            #[cfg(not(target_os = "windows"))]
            main_fd,
            shell_pid,
            launch_descriptor,
            profile_colors: None,
            profile_icon: None,
            recovery_profile: None,
            environment_capsule,
            messenger,
            terminal,
            rich_text_id,
            renderable_content: RenderableContent::new(cursor_state.0.clone()),
            dimension,
            title: ContextTitle::default(),
            ime: Ime::new(),
            program_status: None,
            unseen: None,
            announced_revision: 0,
            managed_session: None,
            _io_thread: io_thread,
            shutdown_requested: AtomicBool::new(false),
            is_app_screen: false,
            received_input: false,
            held: false,
            handed_over: false,
            requested_shell: Some(config.shell.clone()),
        };
        if !started_here {
            context.mark_handed_over();
        }
        Ok(context)
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        cursor_state: (&Cursor, bool),
        event_proxy: T,
        window_id: WindowId,
        route_id: usize,
        rich_text_id: usize,
        ctx_config: ContextManagerConfig,
        size: ContextDimension,
        scaled_margin: Margin,
        sugarloaf_errors: Option<SugarloafErrors>,
    ) -> Result<Self, Box<dyn Error>> {
        let initial_context = if ctx_config.defer_initial_pty {
            create_dead_context(
                event_proxy.clone(),
                window_id,
                ROUTE_ID_COUNTER.fetch_add(1, Ordering::SeqCst),
                rich_text_id,
                size,
            )
        } else {
            match ContextManager::create_context(
                cursor_state,
                event_proxy.clone(),
                window_id,
                rich_text_id,
                size,
                &ctx_config,
            ) {
                Ok(context) => context,
                Err(err_message) => {
                    tracing::error!("{:?}", err_message);

                    event_proxy.send_event(
                        RioEvent::ReportToAssistant(RioError {
                            report: RioErrorType::InitializationError(
                                err_message.to_string(),
                            ),
                            level: RioErrorLevel::Error,
                        }),
                        window_id,
                    );

                    create_dead_context(
                        event_proxy.clone(),
                        window_id,
                        route_id,
                        0,
                        ContextDimension::default(),
                    )
                }
            }
        };

        // Sugarloaf has found errors and context need to notify it for the user
        if let Some(errors) = sugarloaf_errors {
            if !errors.fonts_not_found.is_empty() {
                event_proxy.send_event(
                    RioEvent::ReportToAssistant({
                        RioError {
                            report: RioErrorType::FontsNotFound(errors.fonts_not_found),
                            level: RioErrorLevel::Warning,
                        }
                    }),
                    window_id,
                );
            }
        }

        let initial_route = initial_context.route_id;
        Ok(ContextManager {
            current_index: 0,
            current_route: initial_route,
            focused_route: Some(initial_route),
            contexts: smallvec![ContextGrid::new(
                initial_context,
                scaled_margin,
                ctx_config.split_color,
                ctx_config.split_active_color,
                ctx_config.panel,
            )
            .with_footer(ctx_config.footer_appearance)],
            capacity: DEFAULT_CONTEXT_CAPACITY,
            event_proxy,
            window_id,
            config: ctx_config,
            last_title_update: None,
            closing_routes: ClosingRoutes::default(),
            parked_topologies: VecDeque::new(),
            restored_topologies: VecDeque::new(),
            #[cfg(windows)]
            wsl_preflight: wsl_preflight::WslPreflight::new(),
        })
    }

    #[cfg(test)]
    pub fn start_with_capacity(
        capacity: usize,
        event_proxy: T,
        window_id: WindowId,
    ) -> Result<Self, Box<dyn Error>> {
        let config = ContextManagerConfig {
            #[cfg(test)]
            dead_pty: true,
            ..ContextManagerConfig::default()
        };
        let initial_context = ContextManager::create_context(
            (&Cursor::default(), false),
            event_proxy.clone(),
            window_id,
            0,
            ContextDimension::default(),
            &config,
        )?;

        let initial_route = initial_context.route_id;
        Ok(ContextManager {
            current_index: 0,
            current_route: initial_route,
            focused_route: Some(initial_route),
            contexts: smallvec![ContextGrid::new(
                initial_context,
                Margin::default(),
                config.split_color,
                config.split_active_color,
                config.panel,
            )
            .with_footer(config.footer_appearance)],
            capacity,
            event_proxy,
            window_id,
            config,
            last_title_update: None,
            closing_routes: ClosingRoutes::default(),
            parked_topologies: VecDeque::new(),
            restored_topologies: VecDeque::new(),
            #[cfg(windows)]
            wsl_preflight: wsl_preflight::WslPreflight::new(),
        })
    }

    pub fn reconcile_managed_child_exit(
        &mut self,
        route_id: usize,
        raw_status: Option<i32>,
    ) -> Option<external_tool_runner::ManagedSessionNotification> {
        let managed = self
            .contexts
            .iter_mut()
            .find_map(|grid| grid.get_by_route_id(route_id))
            .and_then(|context| context.managed_session.as_mut())?;
        managed
            .complete(managed_process_outcome(raw_status))
            .and_then(|completion| completion.notification)
    }
    fn close_parked_route(&mut self, route_id: usize) -> bool {
        let Some(index) = self
            .parked_topologies
            .iter()
            .position(|parked| parked.grid.route_ids().contains(&route_id))
        else {
            return false;
        };
        if self.parked_topologies[index].grid.route_ids().len() == 1 {
            self.parked_topologies.remove(index);
        } else if !self.parked_topologies[index]
            .grid
            .remove_parked_route(route_id)
        {
            // Preserve siblings even if topology reconciliation fails. A
            // failed removal must never become authority to destroy the grid.
            tracing::error!("could not reconcile an exited parked session");
        }
        self.restored_topologies
            .retain(|entry| entry.route_id != route_id);
        true
    }

    #[inline]
    pub fn should_close_context_manager(
        &mut self,
        route_id: usize,
        sugarloaf: &mut Sugarloaf,
    ) -> bool {
        // Dropping an explicitly closed Context causes its IO worker to emit a
        // delayed CloseTerminal. Consume that exact route once; never infer a
        // close for whichever tab happens to be active by then.
        if self.acknowledge_intentional_close(route_id) {
            return false;
        }

        if self.close_parked_route(route_id) {
            return false;
        }

        let Some(grid_index) = self.contexts.iter().position(|grid| {
            grid.contexts()
                .values()
                .any(|item| item.contains_route(route_id))
        }) else {
            return self.contexts.is_empty();
        };

        // A failed program's pane stays until it is dismissed.
        if self.contexts[grid_index]
            .get_by_route_id(route_id)
            .is_some_and(|context| context.held)
        {
            return false;
        }

        let local_tab_count = self.contexts[grid_index]
            .tab_count_for_route(route_id)
            .unwrap_or(0);
        if local_tab_count > 1 {
            self.contexts[grid_index].remove_local_route(route_id, sugarloaf);
            if grid_index == self.current_index {
                self.current_route = self.current().route_id;
            }
            return false;
        }

        if self.contexts[grid_index].len() > 1 {
            self.contexts[grid_index].remove_pane_by_route(route_id, sugarloaf);
            if grid_index == self.current_index {
                self.current_route = self.current().route_id;
            }
            return false;
        }

        self.contexts[grid_index].remove_all_rich_text(sugarloaf);
        self.contexts.remove(grid_index);
        if self.contexts.is_empty() {
            return true;
        }

        if grid_index < self.current_index {
            self.current_index -= 1;
        } else if self.current_index >= self.contexts.len() {
            self.current_index = self.contexts.len() - 1;
        }
        self.current_route = self.current().route_id;
        self.keep_only_active_context_visible(sugarloaf);
        false
    }

    #[inline]
    pub fn request_render(&mut self) {
        self.event_proxy
            .send_event(RioEvent::RenderRoute(self.current_route), self.window_id);
    }

    #[cfg(windows)]
    pub(crate) fn send_wsl_setup_response(
        &self,
        route: usize,
        choice: rio_backend::event::WslSetupChoice,
    ) {
        self.event_proxy
            .send_event(RioEvent::WslSetupResponse { route, choice }, self.window_id);
    }

    /// Build a one-shot wake-up for an asynchronous DevOps context refresh.
    /// The route is captured explicitly so a result can never repaint or dirty
    /// whichever tab happens to be active when background discovery completes.
    #[inline]
    pub fn devops_refresh_completion(
        &self,
        route_id: usize,
    ) -> crate::automexia::runtime::DevOpsRefreshCompletion {
        let event_proxy = self.event_proxy.clone();
        let window_id = self.window_id;
        Box::new(move || {
            event_proxy.send_event(RioEvent::RenderRoute(route_id), window_id);
        })
    }

    #[inline]
    pub fn blink_cursor(&mut self, scheduled_time: u64) {
        // PrepareRender will force a render for any route that is focused on window
        // PrepareRenderOnRoute only call render function for specific route ids.
        self.event_proxy.send_event(
            RioEvent::BlinkCursor(scheduled_time, self.current_route),
            self.window_id,
        );
    }

    #[inline]
    pub fn schedule_render_on_route(&mut self, millis: u64) {
        self.event_proxy.send_event(
            RioEvent::PrepareRenderOnRoute(millis, self.current_route),
            self.window_id,
        );
    }

    #[inline]
    pub fn report_error_fonts_not_found(&mut self, fonts_not_found: Vec<SugarloafFont>) {
        if !fonts_not_found.is_empty() {
            self.event_proxy.send_event(
                RioEvent::ReportToAssistant({
                    RioError {
                        report: RioErrorType::FontsNotFound(fonts_not_found),
                        level: RioErrorLevel::Warning,
                    }
                }),
                self.window_id,
            );
        }
    }

    #[inline]
    pub fn create_new_window(&self) {
        self.event_proxy
            .send_event(RioEvent::CreateWindow, self.window_id);
    }

    #[inline]
    pub fn toggle_quake(&self) {
        self.event_proxy
            .send_event(RioEvent::ToggleQuake, self.window_id);
    }

    #[inline]
    pub fn close_unfocused_tabs(&mut self) {
        let current_route_id = self.current().route_id;
        let closing = self
            .contexts
            .iter()
            .filter(|grid| grid.current().route_id != current_route_id)
            .flat_map(ContextGrid::route_ids)
            .collect::<Vec<_>>();
        self.closing_routes.extend(closing);
        self.contexts
            .retain(|ctx| ctx.current().route_id == current_route_id);
        self.current_route = self.contexts[0].current().route_id;
        self.set_current(0);
    }

    #[inline]
    pub fn set_last_typing(&mut self) {
        self.current_mut().renderable_content.last_typing = Some(Instant::now());
    }

    #[inline]
    pub fn select_next_split(&mut self) {
        self.contexts[self.current_index].select_next_split();
        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn select_prev_split(&mut self) {
        self.contexts[self.current_index].select_prev_split();
        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn select_next_split_no_loop(&mut self) -> bool {
        if !self.contexts[self.current_index].select_next_split_no_loop() {
            return false;
        }
        self.current_route = self.current().route_id;
        true
    }

    #[inline]
    pub fn select_prev_split_no_loop(&mut self) -> bool {
        if !self.contexts[self.current_index].select_prev_split_no_loop() {
            return false;
        }
        self.current_route = self.current().route_id;
        true
    }

    #[inline]
    pub fn select_split_direction(
        &mut self,
        direction: crate::layout::PaneDirection,
    ) -> bool {
        if !self.contexts[self.current_index].select_split_direction(direction) {
            return false;
        }
        self.current_route = self.current().route_id;
        true
    }

    #[inline]
    pub fn switch_to_next_split_or_tab(&mut self) {
        if self.contexts[self.current_index].select_next_split_no_loop() {
            self.current_route = self.current().route_id;
            return;
        }
        self.switch_to_next();
        // Make sure first split is selected - get the root key
        let current_tab = &mut self.contexts[self.current_index];
        if let Some(root) = current_tab.root {
            current_tab.current = root;
        }
        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn switch_to_prev_split_or_tab(&mut self) {
        if self.contexts[self.current_index].select_prev_split_no_loop() {
            self.current_route = self.current().route_id;
            return;
        }
        self.switch_to_prev();
        // Make sure last split is selected - get the last key in order
        let current_tab = &mut self.contexts[self.current_index];
        let ordered_keys = current_tab.get_ordered_keys();
        if let Some(&last_key) = ordered_keys.last() {
            current_tab.current = last_key;
        }
        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn is_split_zoomed(&self) -> bool {
        self.contexts[self.current_index].is_zoomed()
    }

    #[inline]
    pub fn toggle_split_zoom(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].toggle_split_zoom(sugarloaf)
    }

    #[inline]
    pub fn equalize_splits(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].equalize_splits(sugarloaf)
    }

    #[inline]
    pub fn unzoom_if_focus_hidden(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].unzoom_if_focus_hidden(sugarloaf)
    }

    #[inline]
    pub fn move_divider_up(&mut self, amount: f32, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].move_divider_up(amount, sugarloaf)
    }

    #[inline]
    pub fn move_divider_down(&mut self, amount: f32, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].move_divider_down(amount, sugarloaf)
    }

    #[inline]
    pub fn move_divider_left(&mut self, amount: f32, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].move_divider_left(amount, sugarloaf)
    }

    #[inline]
    pub fn move_divider_right(&mut self, amount: f32, sugarloaf: &mut Sugarloaf) -> bool {
        self.contexts[self.current_index].move_divider_right(amount, sugarloaf)
    }

    #[inline]
    pub fn select_tab(&mut self, tab_index: usize) {
        if self.config.is_native {
            self.event_proxy
                .send_event(RioEvent::SelectNativeTabByIndex(tab_index), self.window_id);
            return;
        }

        self.set_current(tab_index);
    }

    #[inline]
    pub fn toggle_full_screen(&mut self) {
        self.event_proxy
            .send_event(RioEvent::ToggleFullScreen, self.window_id);
    }

    #[inline]
    pub fn reload_config(&mut self) {
        self.event_proxy
            .send_event(RioEvent::UpdateConfig, self.window_id);
    }

    #[inline]
    pub fn close_window(&mut self) {
        self.event_proxy
            .send_event(RioEvent::CloseWindow, self.window_id);
    }

    #[inline]
    pub fn toggle_appearance_theme(&mut self) {
        self.event_proxy
            .send_event(RioEvent::ToggleAppearanceTheme, self.window_id);
    }

    #[inline]
    pub fn request_shortcut_edit(&self) {
        self.event_proxy
            .send_event(RioEvent::ApplyShortcutEdit, self.window_id);
    }

    pub fn update_font_size(&mut self, request: rio_backend::event::FontSizeRequest) {
        self.event_proxy
            .send_event(RioEvent::UpdateFontSize(request), self.window_id);
    }

    #[inline]
    pub fn minimize(&mut self) {
        self.event_proxy
            .send_event(RioEvent::Minimize(true), self.window_id);
    }

    #[inline]
    pub fn hide(&mut self) {
        self.event_proxy.send_event(RioEvent::Hide, self.window_id);
    }

    #[inline]
    pub fn quit(&mut self) {
        self.event_proxy.send_event(RioEvent::Quit, self.window_id);
    }

    #[cfg(target_os = "macos")]
    #[inline]
    pub fn hide_other_apps(&mut self) {
        self.event_proxy
            .send_event(RioEvent::HideOtherApplications, self.window_id);
    }

    #[inline]
    pub fn select_last_tab(&mut self) {
        if self.config.is_native {
            self.event_proxy
                .send_event(RioEvent::SelectNativeTabLast, self.window_id);
            return;
        }

        self.set_current(self.contexts.len() - 1);
    }

    #[inline]
    pub fn open_settings(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenSettings, self.window_id);
    }

    #[inline]
    pub fn restore_previous_session(&self) {
        self.event_proxy
            .send_event(RioEvent::RestorePreviousSession, self.window_id);
    }

    pub fn open_profiles(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenProfiles, self.window_id);
    }

    pub fn check_for_updates(&self) {
        self.event_proxy
            .send_event(RioEvent::CheckForUpdates, self.window_id);
    }

    pub fn open_as_administrator(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenAsAdministrator, self.window_id);
    }

    pub fn set_default_terminal(&self, set: bool) {
        self.event_proxy
            .send_event(RioEvent::SetDefaultTerminal(set), self.window_id);
    }

    /// What "Open as Administrator" starts for the selected pane.
    pub fn administrator_request(&self) -> crate::automexia::elevation::Request {
        let current = self.current();
        let pane = current.requested_shell.as_ref().filter(|_| {
            !current.is_app_screen && !current.launch_descriptor.is_wsl_setup_install()
        });
        crate::automexia::elevation::Request::new(
            pane,
            self.config.working_dir.as_deref(),
            dirs::home_dir(),
        )
    }

    pub fn open_theme_gallery(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenThemeGallery, self.window_id);
    }

    pub fn open_customizations(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenCustomizations, self.window_id);
    }
    pub fn open_terminal_appearance(&self) {
        self.event_proxy
            .send_event(RioEvent::OpenTerminalAppearance, self.window_id);
    }

    #[inline]
    pub fn extension_inventory_changed(&self) {
        self.event_proxy
            .send_event(RioEvent::ExtensionInventoryChanged, self.window_id);
    }

    #[inline]
    pub fn switch_to_settings(&mut self) {
        self.event_proxy
            .send_event(RioEvent::CreateConfigEditor, self.window_id);
    }

    #[inline]
    pub fn select_route_from_current_grid(&mut self) {
        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.contexts.len()
    }

    /// Every PTY route owned by this OS window, including background
    /// top-level tabs, splits, pane-local tabs, and parked undo topologies.
    pub fn route_ids(&self) -> Vec<usize> {
        self.contexts
            .iter()
            .chain(self.parked_topologies.iter().map(|entry| &entry.grid))
            .flat_map(ContextGrid::route_ids)
            .collect()
    }

    /// Start shutdown for every PTY owned by this OS window before any grid is
    /// dropped. Parked topologies remain live PTYs and therefore participate;
    /// redo entries only reference active grids and must not be counted twice.
    pub fn request_pty_shutdown(&self) -> usize {
        self.contexts
            .iter()
            .chain(self.parked_topologies.iter().map(|entry| &entry.grid))
            .map(ContextGrid::request_pty_shutdown)
            .sum()
    }

    /// Active local-tab routes for every visible pane in the selected
    /// workspace tab, ordered top-to-bottom then left-to-right.
    pub fn visible_route_ids_in_search_order(&self) -> Vec<usize> {
        self.current_grid().active_route_ids_in_visual_order()
    }

    /// Focus an already-visible pane route. Workspace search never activates a
    /// hidden top-level or pane-local tab as a side effect.
    pub fn select_visible_route(&mut self, route_id: usize) -> bool {
        if !self.current_grid_mut().select_active_route(route_id) {
            return false;
        }
        self.current_route = route_id;
        true
    }

    #[inline]
    pub fn title(&self, index: usize) -> Option<&ContextTitle> {
        self.contexts.get(index).map(|grid| &grid.current().title)
    }

    /// Raw OSC/window title from the terminal engine. The renderer-owned tab
    /// strip uses this ahead of the formatted title template so Windows can
    /// identify PowerShell/WSL profiles without relying on Unix-only process
    /// inspection.
    pub fn raw_terminal_title(&self, index: usize) -> Option<String> {
        self.contexts.get(index).and_then(|grid| {
            let title = grid.current().terminal.lock().title.to_string();
            (!title.trim().is_empty()).then_some(title)
        })
    }

    /// Stable launch/profile identity for the top-level tab strip.
    ///
    /// Shells may emit several transient OSC titles while loading profiles.
    /// The tab must have a useful identity before that output arrives and must
    /// not flicker through paths or environment setup commands. Live semantic
    /// shell metadata wins once available (so entering CMD or WSL is reflected),
    /// followed by the immutable launch descriptor used to create the PTY.
    pub fn tab_profile_identity(&self, index: usize) -> Option<String> {
        self.contexts.get(index)?.current().tab_profile_identity()
    }

    pub fn tab_os_brand(
        &self,
        index: usize,
    ) -> Option<automexia_ui_model::os_brand::OsBrand> {
        self.contexts.get(index)?.current().tab_os_brand()
    }

    #[inline]
    pub fn profile_icon(&self, index: usize) -> Option<&str> {
        self.contexts.get(index)?.current().profile_icon.as_deref()
    }

    pub fn custom_title(&self, index: usize) -> Option<&str> {
        self.contexts
            .get(index)
            .and_then(|grid| grid.custom_title.as_deref())
    }

    #[inline]
    pub fn set_custom_title(&mut self, index: usize, title: Option<String>) {
        if let Some(grid) = self.contexts.get_mut(index) {
            grid.custom_title = title;
        }
    }

    #[inline]
    /// The color the tab shows: a preview, else the saved one.
    pub fn custom_color(&self, index: usize) -> Option<[f32; 4]> {
        self.contexts
            .get(index)
            .and_then(|grid| grid.preview_color.or(grid.custom_color))
    }

    /// Show a color on one tab without setting it; `None` ends every preview.
    pub(crate) fn preview_tab_color(
        &mut self,
        preview: Option<(&TabColorTarget, [u8; 4])>,
    ) {
        for grid in &mut self.contexts {
            grid.preview_color = None;
        }
        if let Some((target, color)) = preview {
            if let Some(grid) = self.tab_color_grid(target) {
                grid.preview_color = Some(color.map(|value| value as f32 / 255.0));
            }
        }
    }

    fn tab_color_grid(&mut self, target: &TabColorTarget) -> Option<&mut ContextGrid<T>> {
        self.contexts.iter_mut().find(|grid| {
            let mut routes = grid.route_ids();
            routes.sort_unstable();
            routes == target.0
        })
    }

    pub(crate) fn tab_color_target(&self, index: usize) -> Option<TabColorTarget> {
        let mut routes = self.contexts.get(index)?.route_ids();
        if routes.is_empty() || routes.len() > 256 {
            return None;
        }
        routes.sort_unstable();
        Some(TabColorTarget(routes))
    }

    pub(crate) fn apply_tab_color(
        &mut self,
        target: &TabColorTarget,
        color: Option<[u8; 4]>,
    ) -> bool {
        let Some(grid) = self.tab_color_grid(target) else {
            return false;
        };
        grid.custom_color = color.map(|color| color.map(|value| value as f32 / 255.0));
        true
    }

    #[inline]
    pub fn set_custom_color(&mut self, index: usize, color: Option<[f32; 4]>) {
        if let Some(grid) = self.contexts.get_mut(index) {
            grid.custom_color = color;
        }
    }

    #[inline]
    pub fn resize_all_grids(
        &mut self,
        width: f32,
        height: f32,
        sugarloaf: &mut Sugarloaf,
    ) {
        for context_grid in self.contexts.iter_mut() {
            context_grid.resize(width, height, sugarloaf);
        }
    }

    /// Refresh every tab's title at most once per interval. Returns whether
    /// any title or program name changed, which is what a repaint needs.
    pub fn update_titles(&mut self) -> bool {
        let interval_time = Duration::from_secs(2);
        if !self
            .last_title_update
            .map(|i| i.elapsed() > interval_time)
            .unwrap_or(true)
        {
            return false;
        }
        self.last_title_update = Some(Instant::now());
        let mut changed = false;
        for (index, grid) in self.contexts.iter_mut().enumerate() {
            let content = update_title(&self.config.title.content, grid.current());

            // The window shows the selected tab. Sending every tab's
            // title made the last tab win and re-set the native title
            // once per tab on each refresh.
            if index == self.current_index {
                self.event_proxy
                    .send_event(RioEvent::Title(content.to_owned()), self.window_id);
            }

            let extra = if self.config.should_update_title_extra {
                create_title_extra_from_context(grid.current())
            } else {
                None
            };

            let title = ContextTitle { content, extra };
            if grid.current().title != title {
                grid.current_mut().title = title;
                changed = true;
            }
        }
        changed
    }

    #[inline]
    pub fn get_by_route_id(&mut self, route_id: usize) -> Option<&mut Context<T>> {
        // Search every tab, current first: per-route events (damage marks,
        // titles, color/size requests) must reach panes in background tabs,
        // otherwise their state is silently dropped until the pane's own
        // PTY speaks again.
        let current = self.current_index;
        if self.contexts[current].get_by_route_id(route_id).is_some() {
            return self.contexts[current].get_by_route_id(route_id);
        }
        self.contexts
            .iter_mut()
            .enumerate()
            .filter(|(i, _)| *i != current)
            .find_map(|(_, grid)| grid.get_by_route_id(route_id))
    }

    #[inline]
    pub fn contexts_mut(
        &mut self,
    ) -> &mut SmallVec<[ContextGrid<T>; DEFAULT_CONTEXT_CAPACITY]> {
        &mut self.contexts
    }

    /// Tell every pane that asked for colour scheme notifications
    /// (`CSI ? 2031 h`) which scheme is now in effect, across every tab and
    /// split. A pane that did not ask hears nothing. Returns how many were told.
    pub fn notify_color_scheme(
        &mut self,
        scheme: rio_backend::ansi::color_scheme::ColorScheme,
    ) -> usize {
        let mut notified = 0;
        for grid in self.contexts.iter_mut() {
            for item in grid.contexts_mut().values_mut() {
                for context in item.contexts_mut() {
                    let subscribed = context
                        .terminal
                        .lock()
                        .mode()
                        .contains(rio_backend::crosswords::Mode::REPORT_COLOR_SCHEME);
                    if subscribed {
                        context.messenger.send_reply(scheme.report().as_bytes());
                        notified += 1;
                    }
                }
            }
        }
        notified
    }

    #[inline]
    pub fn current_grid_len(&self) -> usize {
        self.contexts[self.current_index].len()
    }

    #[inline]
    pub fn local_tab_count(&self) -> usize {
        self.current_grid()
            .current_item()
            .map_or(0, ContextGridItem::tab_count)
    }

    pub fn select_local_tab(&mut self, index: usize, sugarloaf: &mut Sugarloaf) -> bool {
        let Some(item) = self.contexts[self.current_index].current_item_mut() else {
            return false;
        };
        if !item.select_tab(index, sugarloaf) {
            return false;
        }
        self.current_route = item.val.route_id;
        true
    }

    pub fn select_next_local_tab(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        let Some(item) = self.contexts[self.current_index].current_item_mut() else {
            return false;
        };
        if !item.select_next_tab(sugarloaf) {
            return false;
        }
        self.current_route = item.val.route_id;
        true
    }

    pub fn select_prev_local_tab(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        let Some(item) = self.contexts[self.current_index].current_item_mut() else {
            return false;
        };
        if !item.select_prev_tab(sugarloaf) {
            return false;
        }
        self.current_route = item.val.route_id;
        true
    }

    /// Close only the selected pane's active local tab. The last local tab is
    /// intentionally retained; callers can then close the pane or window tab
    /// according to their explicit scope.
    pub fn close_current_local_tab(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        if self.local_tab_count() <= 1 {
            return false;
        }
        let route_id = self.current().route_id;
        self.closing_routes.insert(route_id);
        let Some(item) = self.contexts[self.current_index].current_item_mut() else {
            self.closing_routes.remove(&route_id);
            return false;
        };
        if item.close_active_tab(sugarloaf).is_none() {
            self.closing_routes.remove(&route_id);
            return false;
        }
        self.current_route = item.val.route_id;
        true
    }

    pub fn close_local_tab(&mut self, index: usize, sugarloaf: &mut Sugarloaf) -> bool {
        if index >= self.local_tab_count() || self.local_tab_count() <= 1 {
            return false;
        }
        let Some(route_id) = self
            .contexts
            .get(self.current_index)
            .and_then(ContextGrid::current_item)
            .and_then(|item| item.context_at(index))
            .map(|context| context.route_id)
        else {
            return false;
        };
        self.closing_routes.insert(route_id);
        let Some(item) = self.contexts[self.current_index].current_item_mut() else {
            self.closing_routes.remove(&route_id);
            return false;
        };
        if item.close_tab(index, sugarloaf).is_none() {
            self.closing_routes.remove(&route_id);
            return false;
        }
        self.current_route = item.val.route_id;
        true
    }

    #[inline]
    pub fn remove_current_grid(&mut self, sugarloaf: &mut Sugarloaf) {
        if let Some(item) = self.contexts[self.current_index].current_item() {
            self.closing_routes.extend(item.route_ids());
        }
        self.contexts[self.current_index].remove_current(sugarloaf);
        self.current_route = self.contexts[self.current_index].current().route_id;
    }

    #[inline]
    pub fn current_grid_mut(&mut self) -> &mut ContextGrid<T> {
        &mut self.contexts[self.current_index]
    }

    #[inline]
    pub fn current_grid(&self) -> &ContextGrid<T> {
        &self.contexts[self.current_index]
    }

    #[inline]
    pub fn get_panel_borders(&self) -> Vec<Rect> {
        self.contexts[self.current_index].get_panel_borders()
    }

    #[inline]
    pub fn get_current_grid_scaled_margin(&self) -> rio_backend::config::layout::Margin {
        self.contexts[self.current_index].get_scaled_margin()
    }

    #[cfg(test)]
    pub fn increase_capacity(&mut self, inc_val: usize) {
        self.capacity += inc_val;
    }

    #[inline]
    pub fn set_current(&mut self, context_id: usize) {
        if context_id < self.contexts.len() {
            self.current_index = context_id;
            self.current_route = self.current().route_id;
        }
    }

    #[inline]
    pub fn close_current_context(&mut self, sugarloaf: &mut Sugarloaf) {
        if self.contexts.len() == 1 {
            // MacOS: Close last tab will work, leading to hide and
            // keep Automexia running in background.
            #[cfg(target_os = "macos")]
            {
                self.event_proxy
                    .send_event(RioEvent::CloseWindow, self.window_id);
            }
            return;
        }

        self.contexts[self.current_index].remove_all_rich_text(sugarloaf);
        if self.park_current_topology_model() {
            self.keep_only_active_context_visible(sugarloaf);
        }
    }

    #[cfg(test)]
    pub(crate) fn test_park_current_topology(&mut self) -> bool {
        self.park_current_topology_model()
    }

    #[cfg(test)]
    pub(crate) fn test_undo_topology(&mut self) -> bool {
        self.undo_topology_model()
    }

    /// Move the complete current top-level tab into bounded memory-only
    /// history without touching renderer state. The public close wrapper owns
    /// rich-text cleanup and visibility publication.
    fn park_current_topology_model(&mut self) -> bool {
        if self.contexts.len() <= 1 {
            return false;
        }
        self.prune_topology_history();
        self.restored_topologies.clear();
        let index_to_remove = self.current_index;
        let grid = self.contexts.remove(index_to_remove);
        self.parked_topologies.push_back(ParkedTopLevel {
            grid,
            index: index_to_remove,
            parked_at: Instant::now(),
        });
        self.enforce_topology_history_limits();
        self.current_index = index_to_remove
            .saturating_sub(1)
            .min(self.contexts.len().saturating_sub(1));
        self.current_route = self.current().route_id;
        true
    }

    /// Whether closing the current window tab would keep it for reopening.
    pub(crate) fn retains_current_tab_on_close(&self) -> bool {
        self.contexts.len() > 1
            && self.current_grid().retained_history_lines() <= MAX_PARKED_HISTORY_LINES
    }

    pub fn can_undo_topology(&self) -> bool {
        !self.parked_topologies.is_empty()
    }

    pub fn can_redo_topology(&self) -> bool {
        !self.restored_topologies.is_empty()
    }

    /// Return newest-first, redacted lifecycle summaries. Route IDs, titles,
    /// commands, remote destinations, and terminal contents never leave the
    /// session owner through this projection.
    pub fn parked_topology_summaries(&mut self) -> Vec<ParkedTopologySummary> {
        self.prune_topology_history();
        self.parked_topologies
            .iter()
            .rev()
            .map(|entry| ParkedTopologySummary {
                sessions: entry.grid.route_ids().len(),
                history_lines: entry.grid.retained_history_lines(),
                remaining_seconds: PARKED_TOPOLOGY_TTL
                    .saturating_sub(entry.parked_at.elapsed())
                    .as_secs(),
            })
            .collect()
    }

    /// Explicitly terminate every currently parked topology in this native
    /// window. Dropping each grid delegates child cleanup to the existing
    /// Context/PTY owner and also invalidates redo references.
    pub fn clear_parked_topologies(&mut self) -> usize {
        self.prune_topology_history();
        let cleared = self.parked_topologies.len();
        self.parked_topologies.clear();
        self.restored_topologies.clear();
        cleared
    }

    pub fn invalidate_topology_redo(&mut self) {
        self.restored_topologies.clear();
    }

    pub fn undo_topology(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        if !self.undo_topology_model() {
            return false;
        }
        // Refresh font metrics and PTY sizes before exposing the restored grid.
        // A caller's margin-only refresh may correctly be a no-op.
        self.current_grid_mut().update_dimensions(sugarloaf);
        self.keep_only_active_context_visible(sugarloaf);
        true
    }

    fn undo_topology_model(&mut self) -> bool {
        self.prune_topology_history();
        let Some(mut parked) = self.parked_topologies.pop_back() else {
            return false;
        };
        if self.contexts.len() >= self.capacity {
            self.parked_topologies.push_back(parked);
            return false;
        }
        parked.grid.update_panel_appearance(
            self.config.panel,
            self.config.footer_appearance,
            self.config.split_color,
            self.config.split_active_color,
        );
        let live = self.current_grid();
        if !parked.grid.prepare_restore(
            live.width,
            live.height,
            live.current().dimension.dimension.scale,
            live.scaled_margin,
        ) {
            self.parked_topologies.push_back(parked);
            return false;
        }
        // Reports made while the tab was closed reached no one.
        for item in parked.grid.contexts_mut().values_mut() {
            for context in item.contexts_mut() {
                context.refresh_program_status(false);
            }
        }
        let index = parked.index.min(self.contexts.len());
        let route_id = parked.grid.current().route_id;
        self.contexts.insert(index, parked.grid);
        self.current_index = index;
        self.current_route = route_id;
        self.restored_topologies
            .push_back(RestoredTopLevel { route_id, index });
        while self.restored_topologies.len() > MAX_PARKED_TOPOLOGIES {
            self.restored_topologies.pop_front();
        }
        true
    }

    pub fn redo_topology(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        // Discard renderer-owned overlays before the model moves this exact
        // grid out of the visible topology. Terminal glyphs remain dynamic.
        if self.contexts.len() > 1 {
            let restored_route =
                self.restored_topologies.back().map(|entry| entry.route_id);
            if let Some(index) = restored_route.and_then(|route_id| {
                self.contexts
                    .iter()
                    .position(|grid| grid.route_ids().contains(&route_id))
            }) {
                self.contexts[index].remove_all_rich_text(sugarloaf);
            }
        }
        if !self.redo_topology_model() {
            return false;
        }
        self.keep_only_active_context_visible(sugarloaf);
        true
    }

    fn redo_topology_model(&mut self) -> bool {
        self.prune_topology_history();
        let Some(restored) = self.restored_topologies.pop_back() else {
            return false;
        };
        let Some(index) = self
            .contexts
            .iter()
            .position(|grid| grid.route_ids().contains(&restored.route_id))
        else {
            return false;
        };
        if self.contexts.len() <= 1 {
            return false;
        }
        let grid = self.contexts.remove(index);
        self.parked_topologies.push_back(ParkedTopLevel {
            grid,
            index: restored.index,
            parked_at: Instant::now(),
        });
        self.enforce_topology_history_limits();
        self.current_index = index
            .saturating_sub(1)
            .min(self.contexts.len().saturating_sub(1));
        self.current_route = self.current().route_id;
        true
    }
    fn prune_topology_history(&mut self) {
        while self
            .parked_topologies
            .front()
            .is_some_and(|entry| entry.parked_at.elapsed() >= PARKED_TOPOLOGY_TTL)
        {
            self.parked_topologies.pop_front();
        }
        self.enforce_topology_history_limits();
    }

    fn enforce_topology_history_limits(&mut self) {
        while self.parked_topologies.len() > MAX_PARKED_TOPOLOGIES {
            self.parked_topologies.pop_front();
        }
        while self
            .parked_topologies
            .iter()
            .map(|entry| entry.grid.retained_history_lines())
            .fold(0usize, usize::saturating_add)
            > MAX_PARKED_HISTORY_LINES
        {
            if self.parked_topologies.pop_front().is_none() {
                break;
            }
        }
    }

    #[inline]
    pub fn current_index(&self) -> usize {
        self.current_index
    }

    #[inline]
    pub fn current_route(&self) -> usize {
        self.current_route
    }

    #[inline]
    pub fn current(&self) -> &Context<T> {
        self.contexts[self.current_index].current()
    }

    #[inline]
    /// Update core runtime state and defaults for future PTYs independently.
    /// Existing launch descriptors, history, processes and routes remain owned
    /// by their current contexts. Cursor updates occur only for cursor edits.
    pub(crate) fn update_core_preferences(
        &mut self,
        config: &rio_backend::config::Config,
        cursor_changed: bool,
    ) {
        self.config.keyboard = config.keyboard.clone();
        self.config.cwd = config.navigation.current_working_directory;
        self.config.scrollback_history_limit = config.scrollback_history_limit;
        self.config.keep_shell_prompt = config.keep_shell_prompt;
        if self.config.program_clipboard_write != config.program_clipboard_write {
            self.config.program_clipboard_write = config.program_clipboard_write;
            // Every live terminal, including hidden local tabs and closed tabs
            // that can still be restored.
            let parked = self
                .parked_topologies
                .iter_mut()
                .map(|entry| &mut entry.grid);
            for grid in self.contexts.iter_mut().chain(parked) {
                for item in grid.contexts_mut().values_mut() {
                    for context in item.contexts_mut() {
                        context
                            .terminal
                            .lock()
                            .set_program_clipboard_write(config.program_clipboard_write);
                    }
                }
            }
        }
        crate::automexia::builtins::agent_workspace::publish_settings(config);
        if cursor_changed {
            for grid in self.contexts_mut() {
                for item in grid.contexts_mut().values_mut() {
                    let context = item.context_mut();
                    context
                        .renderable_content
                        .update_cursor_config(&config.cursor);
                    let mut terminal = context.terminal.lock();
                    // A program's own cursor style survives the reload; the
                    // new default shows once the program selects it again.
                    terminal.set_default_cursor_style(
                        config.cursor.shape,
                        config.cursor.blinking,
                    );
                }
            }
        }
    }

    pub fn current_mut(&mut self) -> &mut Context<T> {
        self.contexts[self.current_index].current_mut()
    }

    #[cfg(feature = "native-gui-test-hooks")]
    pub fn native_test_panel_snapshots(&self) -> Vec<serde_json::Value> {
        let active_route = self.current().route_id;
        self.contexts[self.current_index]
            .contexts()
            .values()
            .map(|item| {
                let context = item.context();
                let active_local_tab_index = item.active_tab_index();
                let pane_scale = context.dimension.dimension.scale;
                let terminal_rect = crate::layout::pane_terminal_rect_with_footer(
                    item.layout_rect,
                    pane_scale,
                    item.tab_count(), self.config.footer_appearance);
                let pane_rail_height = crate::layout::pane_tab_rail_reserved_height(
                    item.layout_rect[3],
                    pane_scale,
                    item.tab_count(),
                );
                let grid_origin = [
                    self.contexts[self.current_index].scaled_margin.left
                        + item.layout_rect[0],
                    self.contexts[self.current_index].scaled_margin.top
                        + item.layout_rect[1]
                        + pane_rail_height,
                ];
                let local_tab_rail_rect = crate::layout::pane_tab_rail_rect(
                    item.layout_rect,
                    pane_scale,
                    item.tab_count(),
                );
                let local_tabs = item
                    .contexts()
                    .enumerate()
                    .map(|(index, tab)| {
                        serde_json::json!({
                            "index": index,
                            "route_id": tab.route_id,
                            "shell_pid": tab.shell_pid,
                            "active": index == active_local_tab_index,
                            "launch_program": tab.launch_descriptor.program(),
                            "launch_args": tab.launch_descriptor.args(),
                            "profile_identity": tab.launch_descriptor.profile_identity(),
                            "starting_directory": tab.launch_descriptor.starting_directory(),
                            "current_directory": tab.renderable_content.current_directory.as_ref().map(|path| path.to_string_lossy().into_owned()),
                        })
                    })
                    .collect::<Vec<_>>();
                let (
                    raw_cursor_line_text,
                    raw_cursor_logical_line_text,
                    raw_cursor_prompt_id,
                    raw_damage,
                    selection_text,
                    display_offset,
                ) = {
                    let terminal = context.terminal.lock();
                    let cursor_row = terminal.cursor().pos.row;
                    let raw_cursor_line_text = terminal.grid[cursor_row]
                        .inner
                        .iter()
                        .map(|square| square.c())
                        .collect::<String>()
                        .trim_end_matches(['\0', ' '])
                        .to_string();
                    let cursor = terminal.cursor().pos;
                    // Test input may wrap during native resize/startup. Read the
                    // existing grid owner without changing the user's selection.
                    let raw_cursor_logical_line_text = terminal
                        .bounds_to_string_bounded(
                            terminal.line_search_left(cursor),
                            terminal.line_search_right(cursor),
                            8192,
                        )
                        .ok()
                        .map(|text| text.trim_end_matches(['\0', ' ', '\n']).to_string());
                    (
                        raw_cursor_line_text,
                        raw_cursor_logical_line_text,
                        terminal.grid[cursor_row].semantic_prompt_id,
                        format!("{:?}", terminal.peek_damage_event()),
                        terminal.selection_to_string(),
                        terminal.display_offset(),
                    )
                };
                let visible_text = context
                    .renderable_content
                    .visible_rows
                    .iter()
                    .map(|row| {
                        row.inner
                            .iter()
                            .map(|square| square.c())
                            .collect::<String>()
                            .trim_end_matches(['\0', ' '])
                            .to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let cursor_row = context
                    .renderable_content
                    .cursor
                    .state
                    .pos
                    .row
                    .0;
                let cursor_line_text = usize::try_from(cursor_row)
                    .ok()
                    .and_then(|row| context.renderable_content.visible_rows.get(row))
                    .map(|row| {
                        row.inner
                            .iter()
                            .map(|square| square.c())
                            .collect::<String>()
                            .trim_end_matches(['\0', ' '])
                            .to_string()
                    });
                // Source text and painted rows differ when a prompt header or
                // inline table expands. Publish the same bounded projection
                // used by painting, never raw row indices as pixel geometry.
                let content = &context.renderable_content;
                let source_row_visual_origins = (0..content.visible_rows.len())
                    .map(|source| {
                        let visual = content.command_rows.visual_row(source);
                        (visual >= 0 && visual < content.screen_lines as isize
                            && !content.inline_tables.hides_native(source))
                            .then_some(visual)
                    }).collect::<Vec<_>>();
                // Feature-gated capture facts: no extra copy of terminal text.
                // Preserve ownership flags and first-cell style so a native
                // color failure can distinguish explicit ANSI from classifier
                // or shell-boundary errors without guessing from screenshots.
                let row_render_facts = content.visible_rows.iter().take(1024).map(|row| {
                    let first = row.inner.first();
                    serde_json::json!({
                        "prompt": format!("{:?}", row.semantic_prompt),
                        "wraps": row.inner.last().is_some_and(|cell| cell.wrapline()),
                        "first_foreground": first.and_then(|cell| content.style_table.get(usize::from(cell.style_id())))
                            .map(|style| format!("{:?}",style.fg)),
                    })
                }).collect::<Vec<_>>();
                let mut panel = serde_json::json!({
                    "route_id": context.route_id,
                    "active": context.route_id == active_route,
                    "layout_rect": item.layout_rect,
                    "terminal_rect": terminal_rect,
                    "grid_origin": grid_origin,
                    "cell_width": context.dimension.cell.cell_width,
                    "cell_height": context.dimension.cell.cell_height,
                    "font_size": context.dimension.font_size,
                    "original_font_size": context.dimension.original_font_size,
                    "scaled_font_size": context.dimension.scaled_font_size,
                    "line_height": context.dimension.line_height,
                    "local_tab_rail_rect": local_tab_rail_rect,
                    "local_tab_count": item.tab_count(),
                    "active_local_tab_index": active_local_tab_index,
                    "local_tabs": local_tabs,
                    "shell_pid": context.shell_pid,
                    "launch_program": context.launch_descriptor.program(),
                    "launch_args": context.launch_descriptor.args(),
                    "profile_identity": context.launch_descriptor.profile_identity(),
                    "starting_directory": context.launch_descriptor.starting_directory(),
                    "current_directory": context.renderable_content.current_directory.as_ref().map(|path| path.to_string_lossy().into_owned()),
                    "shell_distro": context.renderable_content.shell_distro.as_deref(),
                    "shell_os_name": context.renderable_content.shell_os_name.as_deref(),
                    "shell_os_version": context.renderable_content.shell_os_version.as_deref(),
                    "shell_name": context.renderable_content.shell_name.as_deref(),
                    "shell_user": context.renderable_content.shell_user.as_deref(),
                    "shell_path": context.renderable_content.shell_path.as_deref(),
                    "shell_integration": context.renderable_content.shell_integration,
                    "shell_prompt_active": context.renderable_content.shell_prompt_active,
                    "cursor_row": cursor_row,
                    "cursor_line_text": cursor_line_text,
                    "raw_cursor_line_text": raw_cursor_line_text,
                    "raw_cursor_logical_line_text": raw_cursor_logical_line_text,
                    "raw_cursor_prompt_id": raw_cursor_prompt_id,
                    "raw_damage": raw_damage,
                    "display_offset": display_offset,
                    "selection_text": selection_text,
                    "selection_rendered": context.renderable_content.selection_range.is_some(),
                    "visible_text": visible_text,
                    "source_row_visual_origins": source_row_visual_origins,
                    "row_render_facts": row_render_facts,
                });
                panel["tab_os_brand"] = serde_json::json!(context.tab_os_brand().map(|brand| serde_json::json!({
                    "name": brand.name, "glyph": brand.glyph, "color": brand.color,
                })));
                panel["local_tab_brands"] = serde_json::json!(item.contexts().map(|tab| tab.tab_os_brand().map(|brand| brand.name)).collect::<Vec<_>>());
                panel
            })
            .collect()
    }

    #[inline]
    pub fn switch_to_next(&mut self) {
        if self.config.is_native {
            self.event_proxy
                .send_event(RioEvent::SelectNativeTabNext, self.window_id);
            return;
        }

        if self.contexts.len() - 1 == self.current_index {
            self.current_index = 0;
        } else {
            self.current_index += 1;
        }

        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn switch_to_prev(&mut self) {
        if self.config.is_native {
            self.event_proxy
                .send_event(RioEvent::SelectNativeTabPrev, self.window_id);
            return;
        }

        if self.current_index == 0 {
            self.current_index = self.contexts.len() - 1;
        } else {
            self.current_index -= 1;
        }

        self.current_route = self.current().route_id;
    }

    #[inline]
    pub fn move_current_to_prev(&mut self) {
        let len = self.contexts.len();
        if len <= 1 {
            return;
        }

        let current = self.current_index;
        let target_index = if current == 0 { len - 1 } else { current - 1 };
        self.contexts.swap(current, target_index);
        self.select_tab(target_index);
    }

    #[inline]
    pub fn move_current_to_next(&mut self) {
        let len = self.contexts.len();
        if len <= 1 {
            return;
        }

        let current = self.current_index;
        let target_index = if current == len - 1 { 0 } else { current + 1 };
        self.contexts.swap(current, target_index);
        self.select_tab(target_index);
    }

    #[inline]
    pub fn move_current_tab_to(&mut self, target: usize) {
        if self.config.is_native {
            return;
        }

        let current = self.current_index;
        if target == current || target >= self.contexts.len() {
            return;
        }

        let grid = self.contexts.remove(current);
        self.contexts.insert(target, grid);
        self.set_current(target);
    }

    pub fn split(
        &mut self,
        rich_text_id: usize,
        split_down: bool,
        sugarloaf: &mut Sugarloaf,
    ) {
        let mut working_dir = self.config.working_dir.clone();
        if self.config.cwd {
            #[cfg(not(target_os = "windows"))]
            {
                let current_context = self.current();
                if let Ok(path) = teletypewriter::foreground_process_path(
                    *current_context.main_fd,
                    current_context.shell_pid,
                ) {
                    inherit_folder(&mut working_dir, &path);
                }
            }

            #[cfg(target_os = "windows")]
            {
                // if let Ok(path) = teletypewriter::foreground_process_path() {
                //     working_dir =
                //         Some(path.to_string_lossy().to_string());
                // }
                working_dir = None;
            }
        }

        let mut cloned_config = self.config.clone();
        if working_dir.is_some() {
            cloned_config.working_dir = working_dir;
        }

        let current = self.current();
        let cursor = current.cursor_from_ref();

        match ContextManager::create_context(
            (&cursor, current.renderable_content.has_blinking_enabled),
            self.event_proxy.clone(),
            self.window_id,
            rich_text_id,
            self.current().dimension,
            &cloned_config,
        ) {
            Ok(new_context) => {
                let new_route_id = new_context.route_id;
                if split_down {
                    self.contexts[self.current_index].split_down(new_context, sugarloaf);
                } else {
                    self.contexts[self.current_index].split_right(new_context, sugarloaf);
                }

                self.current_route = new_route_id;
            }
            Err(..) => {
                tracing::error!("not able to create a new context");
            }
        }
    }

    /// Create a new, independent PTY from the active session's launch intent.
    /// Only immutable launch data and strictly equivalent display metadata are
    /// carried across; terminal/process/editor state remains session-local.
    pub fn clone_split(
        &mut self,
        rich_text_id: usize,
        split_down: bool,
        sugarloaf: &mut Sugarloaf,
    ) -> bool {
        #[cfg(windows)]
        if self.defer_wsl_clone(
            rich_text_id,
            wsl_preflight::Action::Split { down: split_down },
        ) {
            return false;
        }
        self.clone_split_now(rich_text_id, split_down, sugarloaf)
    }

    fn clone_split_now(
        &mut self,
        rich_text_id: usize,
        split_down: bool,
        sugarloaf: &mut Sugarloaf,
    ) -> bool {
        match self.create_cloned_context(rich_text_id) {
            Ok(new_context) => {
                let new_route_id = new_context.route_id;
                if split_down {
                    self.contexts[self.current_index].split_down(new_context, sugarloaf);
                } else {
                    self.contexts[self.current_index].split_right(new_context, sugarloaf);
                }
                self.current_route = new_route_id;
                true
            }
            Err(error) => {
                self.report_clone_error(error);
                false
            }
        }
    }

    /// Add an independent tab to the selected pane. It starts from the same
    /// shell/profile/distro/user/current-directory intent as the visible tab,
    /// but owns a separate PTY, terminal grid, history and input queue.
    pub fn clone_local_tab(
        &mut self,
        rich_text_id: usize,
        sugarloaf: &mut Sugarloaf,
    ) -> bool {
        #[cfg(windows)]
        if self.defer_wsl_clone(rich_text_id, wsl_preflight::Action::LocalTab) {
            return false;
        }
        self.clone_local_tab_now(rich_text_id, sugarloaf)
    }

    fn clone_local_tab_now(
        &mut self,
        rich_text_id: usize,
        sugarloaf: &mut Sugarloaf,
    ) -> bool {
        if self.local_tab_count() >= self.capacity {
            self.report_clone_error(format!(
                "The selected pane has reached its {}-tab safety limit.",
                self.capacity
            ));
            return false;
        }
        match self.create_cloned_context(rich_text_id) {
            Ok(new_context) => {
                let new_route_id = new_context.route_id;
                let Some(item) = self.contexts[self.current_index].current_item_mut()
                else {
                    self.report_clone_error("The selected pane no longer exists.".into());
                    return false;
                };
                item.push_tab(new_context, sugarloaf);
                self.current_route = new_route_id;
                true
            }
            Err(error) => {
                self.report_clone_error(error);
                false
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn test_create_cloned_context(
        &self,
        rich_text_id: usize,
    ) -> Result<Context<T>, String> {
        self.create_cloned_context(rich_text_id)
    }

    fn cloned_launch(&self) -> Result<SessionLaunchDescriptor, String> {
        let source = self.current();
        if source.terminal.lock().integration_scope_active() {
            return Err("This SSH session cannot be cloned automatically. Open a new terminal and connect explicitly.".to_owned());
        }
        let live = if source.renderable_content.session_metadata.readiness()
            == crate::renderer::session_metadata::MetadataReadiness::Complete
        {
            LiveSessionMetadata {
                current_directory: source.renderable_content.current_directory.clone(),
                distro: source.renderable_content.shell_distro.clone(),
                user: source.renderable_content.shell_user.clone(),
                shell_name: source.renderable_content.shell_name.clone(),
                shell_path: source.renderable_content.shell_path.clone(),
            }
        } else {
            // Incomplete metadata retains old labels for history, but cannot
            // select a guest shell or directory for a new independent PTY.
            LiveSessionMetadata::default()
        };
        source
            .launch_descriptor
            .fresh_clone(&live)
            .map_err(|error| error.to_string())
    }

    #[cfg(windows)]
    fn defer_wsl_clone(
        &mut self,
        rich_text: usize,
        action: wsl_preflight::Action,
    ) -> bool {
        // Model-only contexts intentionally have no native process adapter.
        #[cfg(test)]
        if self.config.dead_pty {
            return false;
        }
        let launch = match self.cloned_launch() {
            Ok(launch) => launch,
            Err(error) => {
                self.report_clone_error(error);
                return true;
            }
        };
        if !launch.is_wsl() {
            return false;
        }
        let proxy = self.event_proxy.clone();
        let window = self.window_id;
        let request = wsl_preflight::Request {
            route: self.current_route,
            launch,
            action,
            rich_text,
        };
        match self.wsl_preflight.start(request, move || proxy.send_event(RioEvent::Render, window)) {
            automexia_extension_runtime::RefreshSubmission::Queued => {},
            automexia_extension_runtime::RefreshSubmission::Busy => self.report_clone_error("A WSL clone check is already running. Wait for it to finish, then retry.".into()),
            _ => self.report_clone_error("The WSL clone check could not start. Retry when background work finishes.".into()),
        }
        true
    }

    #[cfg(windows)]
    pub fn finish_wsl_clone(&mut self, sugarloaf: &mut Sugarloaf) -> bool {
        if !self.wsl_preflight.is_pending() {
            return false;
        }
        let launch = self.cloned_launch().ok();
        let Some((request, result)) =
            self.wsl_preflight.take(self.current_route, launch.as_ref())
        else {
            return false;
        };
        if let Err(error) = result {
            self.report_clone_error(error.into());
            return false;
        }
        match request.action {
            wsl_preflight::Action::Split { down } => {
                self.clone_split_now(request.rich_text, down, sugarloaf)
            }
            wsl_preflight::Action::LocalTab => {
                self.clone_local_tab_now(request.rich_text, sugarloaf)
            }
        }
    }

    fn create_cloned_context(&self, rich_text_id: usize) -> Result<Context<T>, String> {
        let (launch, cursor, blinking, dimension, seed, brand, source_capsule_id) = {
            let launch = self.cloned_launch()?;
            let source = self.current();
            (
                launch,
                source.cursor_from_ref(),
                source.renderable_content.has_blinking_enabled,
                source.dimension,
                source.renderable_content.session_metadata_seed(),
                if source.renderable_content.session_metadata.readiness()
                    == crate::renderer::session_metadata::MetadataReadiness::Complete
                {
                    source.tab_os_brand()
                } else {
                    // A pending nested shell may show retained child metadata,
                    // but fresh_clone correctly uses the original launch owner.
                    source.renderable_content.initial_os_brand
                },
                source.environment_capsule.session_id,
            )
        };

        let mut cloned_config = self.config.clone();
        // A program that was started elsewhere has no launch to repeat, so its
        // pane is cloned with the configured shell, as a new tab starts.
        if !self.current().handed_over {
            cloned_config.shell = Shell {
                program: launch.program().map(ToOwned::to_owned),
                args: launch.args().to_vec(),
            };
            cloned_config.environment = launch.environment().to_vec();
            cloned_config.profile_identity =
                launch.profile_identity().map(ToOwned::to_owned);
            cloned_config.working_dir =
                launch.starting_directory().map(ToOwned::to_owned);
        }
        #[cfg(not(target_os = "windows"))]
        {
            // Spawn is required for a per-clone working directory and explicit
            // environment. Fork mode remains available for ordinary sessions.
            cloned_config.use_fork = false;
        }

        let mut new_context = ContextManager::create_context(
            (&cursor, blinking),
            self.event_proxy.clone(),
            self.window_id,
            rich_text_id,
            dimension,
            &cloned_config,
        )
        .map_err(|error| format!("Could not create the independent session: {error}"))?;
        // Display-only inheritance survives rapid clone chains without admitting
        // incomplete shell metadata as launch, directory or credential authority.
        new_context.renderable_content.initial_os_brand =
            brand.filter(|_| !self.current().handed_over);
        new_context.profile_colors = self.current().profile_colors;
        new_context.profile_icon = self.current().profile_icon.clone();
        // Seed chrome only; the terminal grid, scrollback and input queue stay
        // empty and independent.
        new_context
            .renderable_content
            .apply_session_metadata_seed(seed);
        debug_assert_ne!(
            new_context.environment_capsule.session_id, source_capsule_id,
            "independent session clones must never share an environment capsule"
        );
        Ok(new_context)
    }

    fn report_clone_error(&self, message: String) {
        tracing::error!("Automexia session clone failed: {message}");
        self.event_proxy.send_event(
            RioEvent::ReportToAssistant(RioError {
                report: RioErrorType::InitializationError(format!(
                    "Automexia session clone failed. {message}"
                )),
                level: RioErrorLevel::Error,
            }),
            self.window_id,
        );
    }

    pub fn split_from_config(
        &mut self,
        rich_text_id: usize,
        split_down: bool,
        config: rio_backend::config::Config,
        sugarloaf: &mut Sugarloaf,
    ) {
        let environment = match launch::environment_overrides(&config.env_vars) {
            Ok(environment) => environment,
            Err(error) => {
                self.event_proxy.send_event(
                    RioEvent::ReportToAssistant(RioError {
                        report: RioErrorType::InitializationError(error.to_string()),
                        level: RioErrorLevel::Error,
                    }),
                    self.window_id,
                );
                return;
            }
        };
        let (shell, working_dir) = process_open_url(
            config.shell.to_owned(),
            config.working_dir.to_owned(),
            config.editor.to_owned(),
            None,
        );

        let context_manager_config = ContextManagerConfig {
            defer_initial_pty: false,
            workers: self.config.workers.clone(),
            #[cfg(test)]
            dead_pty: false,
            cwd: config.navigation.current_working_directory,
            shell,
            environment,
            profile_identity: config.shell.program.clone(),
            working_dir,
            spawn_performer: true,
            #[cfg(not(target_os = "windows"))]
            use_fork: config.use_fork,
            is_native: config.navigation.is_native(),
            // When navigation is collapsed and does not contain any color rule
            // does not make sense fetch for foreground process names
            should_update_title_extra: !config.navigation.color_automation.is_empty(),
            split_color: config.colors.split,
            split_active_color: config.colors.split_active,
            panel: config.panel,
            footer_appearance: config.presentation.interface.footer,
            title: config.title,
            keyboard: config.keyboard,
            scrollback_history_limit: config.scrollback_history_limit,
            program_clipboard_write: config.program_clipboard_write,
            keep_shell_prompt: config.keep_shell_prompt,
        };

        let current = self.current();
        let cursor = current.cursor_from_ref();

        match ContextManager::create_context(
            (&cursor, current.renderable_content.has_blinking_enabled),
            self.event_proxy.clone(),
            self.window_id,
            rich_text_id,
            self.current().dimension,
            &context_manager_config,
        ) {
            Ok(new_context) => {
                let new_route_id = new_context.route_id;
                if split_down {
                    self.contexts[self.current_index].split_down(new_context, sugarloaf);
                } else {
                    self.contexts[self.current_index].split_right(new_context, sugarloaf);
                }

                self.current_route = new_route_id;
            }
            Err(..) => {
                tracing::error!("not able to create a new context");
            }
        }
    }

    #[inline]
    pub fn add_context(&mut self, redirect: bool, rich_text_id: usize) {
        self.add_context_with_profile(redirect, rich_text_id, None);
    }

    pub fn restore_launch_defaults(&mut self, base: &ContextManagerConfig) {
        self.config.shell = base.shell.clone();
        self.config.environment = base.environment.clone();
        self.config.working_dir = base.working_dir.clone();
        self.config.cwd = base.cwd;
        self.config.profile_identity = base.profile_identity.clone();
        #[cfg(not(target_os = "windows"))]
        {
            self.config.use_fork = base.use_fork;
        }
    }

    pub fn add_profile_context(
        &mut self,
        rich_text_id: usize,
        config: &rio_backend::config::Config,
    ) -> bool {
        let count = self.len();
        self.add_context_with_profile(true, rich_text_id, Some(config));
        self.len() > count
    }

    fn add_context_with_profile(
        &mut self,
        redirect: bool,
        rich_text_id: usize,
        profile: Option<&rio_backend::config::Config>,
    ) {
        let mut working_dir = self.config.working_dir.clone();
        if profile.is_none() && self.config.cwd {
            #[cfg(not(target_os = "windows"))]
            {
                let current_context = self.current();
                if let Ok(path) = teletypewriter::foreground_process_path(
                    *current_context.main_fd,
                    current_context.shell_pid,
                ) {
                    inherit_folder(&mut working_dir, &path);
                }
            }

            #[cfg(target_os = "windows")]
            {
                // if let Ok(path) = teletypewriter::foreground_process_path() {
                //     working_dir =
                //         Some(path.to_string_lossy().to_string());
                // }
                working_dir = None;
            }
        }

        if profile.is_none() && self.config.is_native {
            self.event_proxy
                .send_event(RioEvent::CreateNativeTab(working_dir), self.window_id);
            return;
        }

        let size = self.contexts.len();
        if size < self.capacity {
            let last_index = self.contexts.len();
            // Context dimensions become pane-local after layout, whereas a
            // ContextGrid root is window-local. Preserve the latter so Ctrl+T
            // cannot inherit a shortened PTY height and place its footer in
            // the middle of the window until another OS resize arrives.
            let viewport = (
                self.contexts[self.current_index].width,
                self.contexts[self.current_index].height,
            );

            let mut cloned_config = self.config.clone();
            if working_dir.is_some() {
                cloned_config.working_dir = working_dir;
            }

            if let Some(profile) = profile {
                let Ok(environment) = launch::environment_overrides(&profile.env_vars)
                else {
                    return;
                };
                cloned_config.shell = profile.shell.clone();
                cloned_config.environment = environment;
                cloned_config.working_dir = profile.working_dir.clone();
                cloned_config.profile_identity = profile.named_profile_identity.clone();
                #[cfg(not(target_os = "windows"))]
                {
                    cloned_config.use_fork = false;
                }
            }
            let current = self.current();
            let cursor = current.cursor_from_ref();
            let mut dimension = current.dimension;

            // If current has splits then shouldn't use that dimension
            if self.current_grid().len() > 1 {
                dimension = self.current_grid().grid_dimension();
            }

            match ContextManager::create_context(
                (&cursor, current.renderable_content.has_blinking_enabled),
                self.event_proxy.clone(),
                self.window_id,
                rich_text_id,
                dimension,
                &cloned_config,
            ) {
                Ok(new_context) => {
                    let previous_scaled_margin =
                        self.contexts[self.current_index].scaled_margin;
                    self.contexts.push(
                        ContextGrid::new_with_viewport(
                            new_context,
                            previous_scaled_margin,
                            self.config.split_color,
                            self.config.split_active_color,
                            self.config.panel,
                            viewport.0,
                            viewport.1,
                        )
                        .with_footer(self.config.footer_appearance),
                    );
                    if redirect {
                        self.current_index = last_index;
                        self.current_route = self.current().route_id;
                    }
                }
                Err(..) => {
                    tracing::error!("not able to create a new context");
                }
            }
        }
    }

    /// Hide all rich text components except for the current tab
    #[inline]
    pub fn keep_only_active_context_visible(&self, sugarloaf: &mut Sugarloaf) {
        for (idx, context) in self.contexts.iter().enumerate() {
            // Skip the current tab
            if idx == self.current_index {
                context.set_all_rich_text_visibility(sugarloaf, true);
                continue;
            }

            context.set_all_rich_text_visibility(sugarloaf, false);
        }
    }

    /// Switch visibility between two contexts (hide old, show new)
    #[inline]
    pub fn switch_context_visibility(
        &self,
        sugarloaf: &mut Sugarloaf,
        old_index: usize,
        new_index: usize,
    ) {
        if let Some(old_context) = self.contexts.get(old_index) {
            old_context.set_all_rich_text_visibility(sugarloaf, false);
        }
        if let Some(new_context) = self.contexts.get(new_index) {
            new_context.set_all_rich_text_visibility(sugarloaf, true);
        }
    }
}

fn managed_process_outcome(
    raw_status: Option<i32>,
) -> external_tool_runner::ManagedProcessOutcome {
    let Some(raw_status) = raw_status else {
        return external_tool_runner::ManagedProcessOutcome::StatusUnavailable;
    };

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if std::process::ExitStatus::from_raw(raw_status).success() {
            external_tool_runner::ManagedProcessOutcome::Succeeded
        } else {
            external_tool_runner::ManagedProcessOutcome::Failed
        }
    }
    #[cfg(windows)]
    {
        if raw_status == 0 {
            external_tool_runner::ManagedProcessOutcome::Succeeded
        } else {
            external_tool_runner::ManagedProcessOutcome::Failed
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = raw_status;
        external_tool_runner::ManagedProcessOutcome::StatusUnavailable
    }
}
pub fn process_open_url(
    mut shell: Shell,
    mut working_dir: Option<String>,
    editor: Shell,
    open_url: Option<&str>,
) -> (Shell, Option<String>) {
    if open_url.is_none() {
        return (shell, working_dir);
    }

    if let Ok(url) = url::Url::parse(open_url.unwrap_or_default()) {
        if let Ok(path_buf) = url.to_file_path() {
            if path_buf.exists() {
                if path_buf.is_file() {
                    let mut args = editor.args;
                    args.push(path_buf.display().to_string());
                    shell = Shell {
                        program: editor.program,
                        args,
                    }
                } else if path_buf.is_dir() {
                    working_dir = Some(path_buf.display().to_string());
                }
            }
        }
    }

    (shell, working_dir)
}

#[cfg(test)]
pub mod test {
    use super::*;
    use crate::event::VoidListener;
    use std::sync::Mutex;

    #[cfg(feature = "native-gui-test-hooks")]
    #[test]
    fn native_snapshot_cursor_logical_line_preserves_wrap_and_hard_breaks() {
        use rio_backend::crosswords::CrosswordsSize;
        use rio_backend::performer::handler::Processor;
        let manager =
            ContextManager::start_with_capacity(1, VoidListener {}, WindowId::from(87))
                .unwrap();
        for (input, expected) in [
            (
                "Write-Output AMX_SELECTION_PROBE_74129",
                "Write-Output AMX_SELECTION_PROBE_74129",
            ),
            (
                "previous line\r\nAMX_SELECTION_PROBE_74129",
                "AMX_SELECTION_PROBE_74129",
            ),
        ] {
            {
                let mut terminal = manager.current().terminal.lock();
                *terminal = Crosswords::new(
                    CrosswordsSize::new(20, 8),
                    CursorShape::Block,
                    VoidListener {},
                    WindowId::from(87),
                    0,
                    128,
                );
                Processor::default().advance(&mut *terminal, input.as_bytes());
                assert!(terminal.selection.is_none());
            }
            let snapshots = manager.native_test_panel_snapshots();
            assert_eq!(
                snapshots[0]["raw_cursor_logical_line_text"].as_str(),
                Some(expected)
            );
            assert!(!snapshots[0]["raw_cursor_line_text"]
                .as_str()
                .unwrap()
                .contains(expected));
            assert!(manager.current().terminal.lock().selection.is_none());
        }
    }

    #[cfg(feature = "native-gui-test-hooks")]
    #[test]
    fn viewport_contract_native_snapshot_reports_projected_image_rows() {
        let mut manager =
            ContextManager::start_with_capacity(1, VoidListener {}, WindowId::from(86))
                .unwrap();
        for (rows, bands) in [
            (15, vec![]),
            (15, vec![(10, 2)]),
            (18, vec![(10, 4)]),
            (15, vec![]),
        ] {
            let content = &mut manager.current_mut().renderable_content;
            content.visible_rows = (0..rows)
                .map(|_| rio_backend::crosswords::grid::row::Row::new(32))
                .collect();
            content.screen_lines = rows;
            content.command_rows.rebuild(rows, &bands);
            content.command_rows.settle(Some(rows - 1), rows);
            let expected: Vec<_> = (0..rows)
                .map(|row| content.command_rows.visual_row(row))
                .collect();
            let snapshots = manager.native_test_panel_snapshots();
            let published = snapshots[0]["source_row_visual_origins"]
                .as_array()
                .expect("native snapshot must expose painted row geometry");
            assert_eq!(published.len(), rows);
            for (source, visual) in expected.iter().enumerate() {
                if *visual < 0 || *visual >= rows as isize {
                    assert!(
                        published[source].is_null(),
                        "clipped source has no pointer target"
                    );
                } else {
                    assert_eq!(published[source].as_i64(), Some(*visual as i64));
                }
            }
            for source in [8, 9] {
                assert_eq!(published[source].as_i64(), Some(expected[source] as i64));
                assert_eq!(
                    manager
                        .current()
                        .renderable_content
                        .command_rows
                        .native_row(expected[source] as usize),
                    source
                );
            }
            if bands == [(10, 2)] {
                assert_eq!(
                    expected[9], 8,
                    "source row index is not a pixel row after expansion"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn native_context_close_does_not_wait_for_conpty_grace() {
        assert_native_context_close("cmd.exe", &["/D", "/Q"]);
        assert_native_context_close(
            "powershell.exe",
            &["-NoLogo", "-NoProfile", "-NoExit"],
        );
    }

    #[cfg(windows)]
    fn assert_native_context_close(program: &str, args: &[&str]) {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        // A real idle cmd owns a ConPTY Job Object. Its graceful close can take
        // seconds; removing the UI context must not inherit that waiting budget.
        let config = ContextManagerConfig {
            shell: Shell {
                program: Some(program.into()),
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            },
            spawn_performer: true,
            ..ContextManagerConfig::default()
        };
        let context = ContextManager::create_context(
            (&Cursor::default(), false),
            VoidListener {},
            WindowId::from(30),
            0,
            ContextDimension::default(),
            &config,
        )
        .expect("native fixture starts");
        // Hold the actual kernel identity before closing, not a PID lookup
        // afterward that could observe reuse or miss a surviving process.
        // SAFETY: SYNCHRONIZE grants waiting only; PID comes from our live PTY.
        let process = unsafe { OpenProcess(0x0010_0000, 0, context.shell_pid) };
        assert!(
            !process.is_null(),
            "fixture process handle opens for synchronization"
        );
        // SAFETY: successful OpenProcess transfers one owned, non-null handle.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        assert_eq!(
            unsafe { WaitForSingleObject(process.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );
        let started = Instant::now();
        drop(context);
        let elapsed = started.elapsed();
        // Joining remains mandatory, just outside the UI removal operation.
        let pending = config.workers.finish_shutdown(Duration::from_secs(10));
        assert_eq!(pending, 0, "native worker and ConPTY cleanup complete");
        let remaining = Duration::from_secs(10).saturating_sub(started.elapsed());
        // Job-empty and process-signaled are distinct OS observations. Await
        // the latter within the SAME deadline, rather than assuming it follows
        // the worker acknowledgement synchronously. This is not an extra sleep.
        assert_eq!(
            unsafe {
                WaitForSingleObject(process.as_raw_handle(), remaining.as_millis() as u32)
            },
            WAIT_OBJECT_0,
            "the exact native shell must exit, not just its worker bookkeeping"
        );
        eprintln!(
            "native context close ({program}): {} microseconds; exact child exited",
            elapsed.as_micros()
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "context close blocked for {} ms",
            elapsed.as_millis()
        );
    }

    #[test]
    fn initial_route_tracks_the_authoritative_active_context() {
        let manager =
            ContextManager::start_with_capacity(4, VoidListener {}, WindowId::from(30))
                .expect("dead context manager");

        assert_ne!(manager.current_route(), 0);
        assert_eq!(manager.current_route(), manager.current().route_id);
    }
    #[test]
    fn parked_topology_history_is_count_and_time_bounded() {
        let window_id = WindowId::from(0);
        let mut manager =
            ContextManager::start_with_capacity(16, VoidListener {}, window_id).unwrap();
        for route_id in 100..110 {
            let context = create_dead_context(
                VoidListener {},
                window_id,
                route_id,
                route_id,
                ContextDimension::default(),
            );
            manager.parked_topologies.push_back(ParkedTopLevel {
                grid: ContextGrid::new(
                    context,
                    Margin::default(),
                    manager.config.split_color,
                    manager.config.split_active_color,
                    manager.config.panel,
                )
                .with_footer(manager.config.footer_appearance),
                index: 0,
                parked_at: Instant::now(),
            });
        }
        manager.enforce_topology_history_limits();
        assert_eq!(manager.parked_topologies.len(), MAX_PARKED_TOPOLOGIES);

        manager.parked_topologies.front_mut().unwrap().parked_at =
            Instant::now() - PARKED_TOPOLOGY_TTL;
        manager.prune_topology_history();
        assert_eq!(manager.parked_topologies.len(), MAX_PARKED_TOPOLOGIES - 1);
    }
    #[test]
    fn parked_topology_restores_exact_order_and_route_and_capacity_refuses_safely() {
        let window_id = WindowId::from(73);
        let mut manager =
            ContextManager::start_with_capacity(3, VoidListener {}, window_id).unwrap();
        manager.add_context(true, 0);
        let original_routes = manager.route_ids();
        let closed_route = manager.current().route_id;
        assert_eq!(manager.current_index(), 1);

        assert!(manager.park_current_topology_model());
        assert_eq!(manager.len(), 1);
        assert!(manager.can_undo_topology());

        manager.capacity = 1;
        assert!(!manager.undo_topology_model());
        assert_eq!(manager.len(), 1);
        assert!(manager.can_undo_topology());

        manager.capacity = 3;
        assert!(manager.undo_topology_model());
        assert_eq!(manager.route_ids(), original_routes);
        assert_eq!(manager.current_index(), 1);
        assert_eq!(manager.current().route_id, closed_route);
        assert!(manager.can_redo_topology());

        assert!(manager.redo_topology_model());
        assert_eq!(manager.len(), 1);
        assert_eq!(manager.parked_topologies.back().unwrap().index, 1);
        assert!(manager.can_undo_topology());
        assert!(!manager.can_redo_topology());
    }

    #[test]
    fn interface_parked_topology_uses_current_footer_and_spacing_on_restore() {
        let mut manager =
            ContextManager::start_with_capacity(3, VoidListener {}, WindowId::from(74))
                .unwrap();
        manager.add_context(true, 0);
        let routes = manager.route_ids();
        assert!(manager.park_current_topology_model());
        manager.config.footer_appearance.visible = Some(false);
        manager.config.panel.padding.left = 19.0;
        assert!(manager.undo_topology_model());
        assert!(!manager.current_grid().footer_appearance.is_visible());
        assert_eq!(manager.route_ids(), routes);
    }

    #[test]
    fn only_a_tab_with_another_beside_it_is_retained_on_close() {
        let window_id = WindowId::from(75);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window_id).unwrap();
        assert!(!manager.retains_current_tab_on_close());

        manager.add_context(true, 0);
        assert!(manager.retains_current_tab_on_close());
        assert!(manager.park_current_topology_model());
        assert!(!manager.retains_current_tab_on_close());
        assert!(manager.undo_topology_model());
        assert!(manager.retains_current_tab_on_close());
    }

    #[test]
    fn parked_topology_summary_is_redacted_bounded_and_clear_is_exact() {
        let window_id = WindowId::from(74);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window_id).unwrap();
        manager.add_context(true, 0);
        assert!(manager.park_current_topology_model());

        let summaries = manager.parked_topology_summaries();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].sessions, 1);
        assert!(summaries[0].remaining_seconds <= PARKED_TOPOLOGY_TTL.as_secs());
        assert_eq!(manager.clear_parked_topologies(), 1);
        assert!(manager.parked_topology_summaries().is_empty());
        assert!(!manager.can_undo_topology());
        assert!(!manager.can_redo_topology());
        assert_eq!(manager.clear_parked_topologies(), 0);
    }

    /// A manager with `extra` more panes stacked in the first pane's tab set,
    /// each wired to a real channel so what reaches its PTY can be read back.
    fn manager_with_observed_panes(
        extra: usize,
    ) -> (
        ContextManager<VoidListener>,
        Vec<(usize, corcovado::channel::Receiver<Msg>)>,
    ) {
        let window_id = WindowId::from(91);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window_id).unwrap();
        manager.add_context(true, 0);
        for _ in 0..extra {
            let context = create_mock_context(
                VoidListener {},
                window_id,
                0,
                ContextDimension::default(),
            );
            manager
                .current_grid_mut()
                .contexts_mut()
                .values_mut()
                .next()
                .unwrap()
                .push_tab_core(context);
        }
        let mut receivers = Vec::new();
        for grid in manager.contexts_mut().iter_mut() {
            for item in grid.contexts_mut().values_mut() {
                for context in item.contexts_mut() {
                    let (sender, receiver) = corcovado::channel::channel();
                    context.messenger = Messenger::new(sender);
                    receivers.push((context.route_id, receiver));
                }
            }
        }
        (manager, receivers)
    }

    fn subscribe_color_scheme(
        manager: &mut ContextManager<VoidListener>,
        route_id: usize,
        enable: bool,
    ) {
        use rio_backend::performer::handler::Processor;
        let context = manager.get_by_route_id(route_id).unwrap();
        let mut terminal = context.terminal.lock();
        let bytes: &[u8] = if enable {
            b"\x1b[?2031h"
        } else {
            b"\x1b[?2031l"
        };
        Processor::default().advance(&mut *terminal, bytes);
    }

    fn drained_input(receiver: &corcovado::channel::Receiver<Msg>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(message) = receiver.try_recv() {
            match message {
                Msg::Reply(bytes) => out.push(bytes.into_owned()),
                other => panic!("unexpected message {other:?}"),
            }
        }
        out
    }

    #[test]
    fn color_scheme_changes_reach_only_the_panes_that_asked() {
        use rio_backend::ansi::color_scheme::ColorScheme;
        let (mut manager, receivers) = manager_with_observed_panes(2);
        assert!(receivers.len() >= 3, "the fixture needs several panes");
        let asked = receivers[1].0;
        subscribe_color_scheme(&mut manager, asked, true);

        assert_eq!(manager.notify_color_scheme(ColorScheme::Light), 1);

        for (route_id, receiver) in &receivers {
            let heard = drained_input(receiver);
            if *route_id == asked {
                assert_eq!(heard, vec![b"\x1b[?997;2n".to_vec()]);
            } else {
                assert!(heard.is_empty(), "pane {route_id} did not ask");
            }
        }
        assert_eq!(manager.notify_color_scheme(ColorScheme::Dark), 1);
        let (_, receiver) = receivers.iter().find(|(id, _)| *id == asked).unwrap();
        assert_eq!(drained_input(receiver), vec![b"\x1b[?997;1n".to_vec()]);
    }

    #[test]
    fn color_scheme_changes_reach_every_asking_pane_and_stop_when_they_opt_out() {
        use rio_backend::ansi::color_scheme::ColorScheme;
        let (mut manager, receivers) = manager_with_observed_panes(2);
        for (route_id, _) in &receivers {
            subscribe_color_scheme(&mut manager, *route_id, true);
        }
        let panes = receivers.len();
        assert_eq!(manager.notify_color_scheme(ColorScheme::Dark), panes);
        for (_, receiver) in &receivers {
            assert_eq!(drained_input(receiver), vec![b"\x1b[?997;1n".to_vec()]);
        }

        let opted_out = receivers[0].0;
        subscribe_color_scheme(&mut manager, opted_out, false);
        assert_eq!(manager.notify_color_scheme(ColorScheme::Light), panes - 1);
        for (route_id, receiver) in &receivers {
            let heard = drained_input(receiver);
            if *route_id == opted_out {
                assert!(heard.is_empty());
            } else {
                assert_eq!(heard, vec![b"\x1b[?997;2n".to_vec()]);
            }
        }
    }

    #[test]
    fn color_scheme_notification_with_no_subscribers_sends_nothing() {
        use rio_backend::ansi::color_scheme::ColorScheme;
        let (mut manager, receivers) = manager_with_observed_panes(1);
        assert_eq!(manager.notify_color_scheme(ColorScheme::Light), 0);
        for (_, receiver) in &receivers {
            assert!(drained_input(receiver).is_empty());
        }
    }

    #[test]
    fn parked_exit_removes_only_its_local_tab_and_preserves_undo() {
        for exiting_index in 0..3 {
            let window_id = WindowId::from(76);
            let mut manager =
                ContextManager::start_with_capacity(4, VoidListener {}, window_id)
                    .unwrap();
            manager.add_context(true, 0);
            for _ in 0..2 {
                let context = create_mock_context(
                    VoidListener {},
                    window_id,
                    0,
                    ContextDimension::default(),
                );
                manager
                    .current_grid_mut()
                    .contexts_mut()
                    .values_mut()
                    .next()
                    .unwrap()
                    .push_tab_core(context);
            }
            let routes = manager.current_grid().route_ids();
            let exiting = routes[exiting_index];
            let survivors = routes
                .iter()
                .copied()
                .filter(|id| *id != exiting)
                .collect::<Vec<_>>();
            let mut receivers = Vec::new();
            for item in manager.current_grid_mut().contexts_mut().values_mut() {
                for context in item.contexts_mut() {
                    let (sender, receiver) = corcovado::channel::channel();
                    context.messenger = Messenger::new(sender);
                    receivers.push((context.route_id, receiver));
                }
            }
            assert!(manager.park_current_topology_model());
            let foreground = manager.current_route();
            assert!(manager.close_parked_route(exiting));
            // Observe actual Context drops through their real message channels,
            // not merely the surviving topology's self-reported route count.
            for (route_id, receiver) in &receivers {
                if *route_id == exiting {
                    assert!(matches!(receiver.try_recv(), Ok(Msg::Shutdown)));
                } else {
                    assert!(
                        matches!(
                            receiver.try_recv(),
                            Err(std::sync::mpsc::TryRecvError::Empty)
                        ),
                        "a healthy parked session was terminated"
                    );
                }
            }
            assert_eq!(manager.current_route(), foreground);
            assert_eq!(manager.len(), 1);
            assert_eq!(manager.parked_topologies.len(), 1);
            assert_eq!(manager.parked_topologies[0].grid.route_ids(), survivors);
            assert!(!manager.close_parked_route(exiting));
            assert!(manager.undo_topology_model());
            assert_eq!(manager.current_grid().route_ids(), survivors);
            assert!(manager.redo_topology_model());
            for survivor in survivors {
                assert!(manager.close_parked_route(survivor));
            }
            assert!(!manager.can_undo_topology());
            assert_eq!(manager.current_route(), foreground);
        }
    }

    #[test]
    fn parked_exit_split_journal_preserves_siblings_and_restores_live_geometry() {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let window_id = WindowId::from(77);
            let mut manager =
                ContextManager::start_with_capacity(4, VoidListener {}, window_id)
                    .unwrap();
            let untouched = ContextManager::start_with_capacity(
                4,
                VoidListener {},
                WindowId::from(78),
            )
            .unwrap();
            let untouched_routes = untouched.route_ids();
            for cycle in 0..16 {
                manager.add_context(true, 0);
                let first = manager.current_route();
                let local = create_mock_context(
                    VoidListener {},
                    window_id,
                    0,
                    ContextDimension::default(),
                );
                let second = local.route_id;
                manager
                    .current_grid_mut()
                    .contexts_mut()
                    .values_mut()
                    .next()
                    .unwrap()
                    .push_tab_core(local);
                let split = create_mock_context(
                    VoidListener {},
                    window_id,
                    0,
                    ContextDimension::default(),
                );
                let third = split.route_id;
                assert!(manager.current_grid_mut().split_right_core(split));
                manager.current_grid_mut().width = 800.0;
                manager.current_grid_mut().height = 600.0;
                let routes = [first, second, third];
                let mut receivers = Vec::new();
                let mut terminals = Vec::new();
                for item in manager.current_grid_mut().contexts_mut().values_mut() {
                    for context in item.contexts_mut() {
                        let (sender, receiver) = corcovado::channel::channel();
                        context.messenger = Messenger::new(sender);
                        receivers.push((context.route_id, receiver));
                        terminals
                            .push((context.route_id, Arc::downgrade(&context.terminal)));
                    }
                }
                assert!(manager.park_current_topology_model());
                let foreground = manager.current_route();
                // The visible window changed while this topology was parked.
                // Unchanged top padding must not suppress its restore layout.
                let width = if cycle % 2 == 0 { 1440.0 } else { 640.0 };
                let height = if cycle % 2 == 0 { 900.0 } else { 480.0 };
                let scale = if cycle % 2 == 0 { 2.0 } else { 1.0 };
                let active = manager.current_grid_mut();
                active.width = width;
                active.height = height;
                active.current_mut().dimension.update_scale(scale);
                assert!(!manager.close_parked_route(usize::MAX));
                assert!(!manager.close_parked_route(untouched.current_route()));
                let mut survivors = routes.to_vec();
                for position in order {
                    let exiting = routes[position];
                    let previous_selection =
                        manager.parked_topologies[0].grid.current().route_id;
                    assert!(manager.close_parked_route(exiting));
                    survivors.retain(|route| *route != exiting);
                    assert!(!manager.close_parked_route(exiting));
                    assert_eq!(manager.current_route(), foreground);
                    for (route, receiver) in &receivers {
                        if *route == exiting {
                            assert!(matches!(receiver.try_recv(), Ok(Msg::Shutdown)));
                        } else if survivors.contains(route) {
                            assert!(
                                matches!(
                                    receiver.try_recv(),
                                    Err(std::sync::mpsc::TryRecvError::Empty)
                                ),
                                "healthy parked PTY received a message or was dropped"
                            );
                        }
                    }
                    for (route, terminal) in &terminals {
                        assert_eq!(
                            terminal.upgrade().is_some(),
                            survivors.contains(route)
                        );
                    }
                    if !survivors.is_empty() {
                        let selected =
                            manager.parked_topologies[0].grid.current().route_id;
                        if survivors.contains(&previous_selection) {
                            assert_eq!(selected, previous_selection);
                        }
                        assert!(manager.undo_topology_model());
                        assert_eq!(manager.current_route(), selected);
                        let restored = manager.current_grid();
                        assert_eq!((restored.width, restored.height), (width, height));
                        let mut actual_routes = restored.route_ids();
                        actual_routes.sort_unstable();
                        let mut expected_routes = survivors.clone();
                        expected_routes.sort_unstable();
                        assert_eq!(actual_routes, expected_routes);
                        for item in restored.contexts().values() {
                            let [x, y, w, h] = item.layout_rect;
                            assert!(w > 0.0 && h > 0.0);
                            assert!(
                                x >= 0.0 && y >= 0.0 && x + w <= width && y + h <= height
                            );
                            for context in item.contexts() {
                                assert_eq!(context.dimension.dimension.scale, scale);
                            }
                        }
                        if restored.panel_count() == 1 {
                            let rect =
                                restored.contexts().values().next().unwrap().layout_rect;
                            assert_eq!(
                                rect[2],
                                width
                                    - restored.scaled_margin.left
                                    - restored.scaled_margin.right
                                    - (manager.config.panel.margin.left
                                        + manager.config.panel.margin.right)
                                        * scale
                            );
                        }
                        assert!(manager.redo_topology_model());
                    }
                }
                assert_eq!(manager.len(), 1);
                assert!(manager.parked_topologies.is_empty());
                assert!(manager.restored_topologies.is_empty());
                assert_eq!(untouched.route_ids(), untouched_routes);
            }
        }
    }

    #[test]
    fn parked_restore_rejects_invalid_geometry_without_consuming_undo() {
        for (width, height, scale) in [
            (f32::NAN, 600.0, 1.0),
            (800.0, -1.0, 1.0),
            (800.0, 600.0, 0.0),
            (800.0, 600.0, f32::INFINITY),
        ] {
            let mut manager = ContextManager::start_with_capacity(
                3,
                VoidListener {},
                WindowId::from(79),
            )
            .unwrap();
            manager.add_context(true, 0);
            let parked = manager.current_route();
            assert!(manager.park_current_topology_model());
            let foreground = manager.current_route();
            let active = manager.current_grid_mut();
            active.width = width;
            active.height = height;
            active.current_mut().dimension.update_scale(scale);
            assert!(!manager.undo_topology_model());
            assert_eq!(manager.current_route(), foreground);
            assert_eq!(manager.parked_topologies[0].grid.current().route_id, parked);
            assert!(!manager.can_redo_topology());
        }
    }

    #[test]
    fn window_shutdown_broadcast_includes_active_and_parked_topologies_once() {
        let window_id = WindowId::from(75);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window_id).unwrap();
        manager.add_context(true, 0);
        assert!(manager.park_current_topology_model());
        manager.add_context(true, 0);

        assert_eq!(manager.len(), 2);
        assert_eq!(manager.parked_topologies.len(), 1);
        assert_eq!(manager.request_pty_shutdown(), 3);
        assert_eq!(manager.request_pty_shutdown(), 0);
    }
    #[derive(Clone, Default)]
    struct RecordingListener {
        renders: Arc<Mutex<Vec<(usize, WindowId)>>>,
    }

    impl EventListener for RecordingListener {
        fn send_event(&self, event: RioEvent, window_id: WindowId) {
            if let RioEvent::RenderRoute(route_id) = event {
                self.renders.lock().unwrap().push((route_id, window_id));
            }
        }
    }

    #[test]
    fn devops_completion_wakes_the_originating_route_immediately() {
        let window_id = WindowId::from(73);
        let listener = RecordingListener::default();
        let context_manager =
            ContextManager::start_with_capacity(1, listener.clone(), window_id).unwrap();

        context_manager.devops_refresh_completion(912).wake();

        assert_eq!(*listener.renders.lock().unwrap(), [(912, window_id)]);
    }

    #[derive(Clone, Default)]
    struct TitleRecorder {
        titles: Arc<Mutex<Vec<String>>>,
    }

    impl EventListener for TitleRecorder {
        fn send_event(&self, event: RioEvent, _: WindowId) {
            if let RioEvent::Title(title) = event {
                self.titles.lock().unwrap().push(title);
            }
        }
    }

    #[test]
    fn title_refresh_sets_only_the_selected_tab_as_window_title() {
        let listener = TitleRecorder::default();
        let mut manager =
            ContextManager::start_with_capacity(4, listener.clone(), WindowId::from(76))
                .unwrap();
        manager.add_context(false, 0);
        manager.add_context(false, 0);
        assert_eq!(manager.len(), 3);
        manager.config.title.content = String::from("{{ TITLE }}");
        for (index, title) in ["first", "second", "third"].into_iter().enumerate() {
            manager.contexts[index].current().terminal.lock().title = title.into();
        }
        manager.set_current(1);
        listener.titles.lock().unwrap().clear();

        manager.update_titles();

        assert_eq!(*listener.titles.lock().unwrap(), ["second"]);
        // Each tab still refreshes the title shown on its own tab.
        assert_eq!(manager.title(0).unwrap().content, "first");
        assert_eq!(manager.title(2).unwrap().content, "third");
    }

    #[test]
    fn managed_child_status_is_classified_without_guessing_missing_status() {
        use external_tool_runner::ManagedProcessOutcome;

        assert_eq!(
            managed_process_outcome(None),
            ManagedProcessOutcome::StatusUnavailable
        );
        assert_eq!(
            managed_process_outcome(Some(0)),
            ManagedProcessOutcome::Succeeded
        );
        #[cfg(unix)]
        assert_eq!(
            managed_process_outcome(Some(1 << 8)),
            ManagedProcessOutcome::Failed
        );
        #[cfg(windows)]
        assert_eq!(
            managed_process_outcome(Some(1)),
            ManagedProcessOutcome::Failed
        );
    }
    #[test]
    fn intentional_close_acknowledges_only_the_exact_route_once() {
        let window_id = WindowId::from(74);
        let mut context_manager =
            ContextManager::start_with_capacity(3, VoidListener {}, window_id).unwrap();
        let surviving_route = context_manager.current().route_id;
        context_manager.closing_routes.insert(9_001);

        assert!(context_manager.acknowledge_intentional_close(9_001));
        assert!(!context_manager.acknowledge_intentional_close(9_001));
        assert!(!context_manager.acknowledge_intentional_close(9_002));
        assert_eq!(context_manager.len(), 1);
        assert_eq!(context_manager.current().route_id, surviving_route);
    }

    #[test]
    fn test_capacity() {
        let window_id: WindowId = WindowId::from(0);

        let context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        assert_eq!(context_manager.capacity, 5);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        context_manager.increase_capacity(3);
        assert_eq!(context_manager.capacity, 8);
    }

    #[test]
    fn core_settings_update_live_cursor_and_future_defaults_without_replacing_sessions() {
        let mut manager =
            ContextManager::start_with_capacity(3, VoidListener {}, WindowId::from(0))
                .unwrap();
        manager.add_context(true, 1);
        let routes = manager.route_ids();
        let descriptor = manager.current().launch_descriptor.clone();
        let mut config = rio_backend::config::Config {
            scrollback_history_limit: 4321,
            ..Default::default()
        };
        config.navigation.current_working_directory = false;
        config.keyboard.ime_cursor_positioning = false;
        config.cursor.shape = rio_backend::ansi::CursorShape::Underline;
        config.cursor.blinking = true;
        manager.update_core_preferences(&config, true);
        assert_eq!(manager.route_ids(), routes);
        assert_eq!(manager.current().launch_descriptor, descriptor);
        assert_eq!(manager.config.scrollback_history_limit, 4321);
        assert!(!manager.config.cwd);
        assert!(!manager.config.keyboard.ime_cursor_positioning);
        for grid in &manager.contexts {
            for item in grid.contexts().values() {
                let terminal = item.context().terminal.lock();
                assert_eq!(terminal.cursor_shape, config.cursor.shape);
                assert!(terminal.blinking_cursor);
            }
        }
        manager.current().terminal.lock().cursor_shape =
            rio_backend::ansi::CursorShape::Beam;
        manager.update_core_preferences(&config, false);
        assert_eq!(
            manager.current().terminal.lock().cursor_shape,
            rio_backend::ansi::CursorShape::Beam
        );
        manager.add_context(true, 2);
        assert_eq!(manager.len(), 3);
        assert_eq!(manager.config.scrollback_history_limit, 4321);
    }

    #[test]
    fn the_clipboard_permission_reaches_every_live_terminal() {
        let window_id = WindowId::from(0);
        let mut manager =
            ContextManager::start_with_capacity(3, VoidListener {}, window_id).unwrap();
        manager.add_context(true, 1);
        // A closed tab that can still be restored keeps a live terminal too.
        let parked = create_dead_context(
            VoidListener {},
            window_id,
            100,
            100,
            ContextDimension::default(),
        );
        manager.parked_topologies.push_back(ParkedTopLevel {
            grid: ContextGrid::new(
                parked,
                Margin::default(),
                manager.config.split_color,
                manager.config.split_active_color,
                manager.config.panel,
            ),
            index: 0,
            parked_at: Instant::now(),
        });
        let allowed = |manager: &ContextManager<VoidListener>| {
            manager
                .contexts
                .iter()
                .chain(manager.parked_topologies.iter().map(|entry| &entry.grid))
                .flat_map(|grid| grid.contexts().values())
                .flat_map(|item| item.contexts())
                .map(|context| context.terminal.lock().program_clipboard_write())
                .collect::<Vec<_>>()
        };
        assert_eq!(allowed(&manager), [false; 3]);

        let mut config = rio_backend::config::Config {
            program_clipboard_write: true,
            ..Default::default()
        };
        manager.update_core_preferences(&config, false);
        assert_eq!(allowed(&manager), [true; 3]);
        assert!(manager.config.program_clipboard_write);

        config.program_clipboard_write = false;
        manager.update_core_preferences(&config, false);
        assert_eq!(allowed(&manager), [false; 3]);
        assert!(!manager.config.program_clipboard_write);
    }

    #[test]
    fn a_cursor_reload_leaves_the_style_a_program_chose_alone() {
        use rio_backend::ansi::CursorShape;
        let mut manager =
            ContextManager::start_with_capacity(1, VoidListener {}, WindowId::from(0))
                .unwrap();
        let mut config = rio_backend::config::Config::default();
        config.cursor.shape = CursorShape::Underline;
        config.cursor.blinking = true;
        manager.update_core_preferences(&config, true);

        // An editor switches to a steady beam for insert mode.
        let mut parser = rio_backend::performer::handler::Processor::default();
        {
            let mut terminal = manager.current().terminal.lock();
            parser.advance(&mut *terminal, b"\x1b[6 q");
            assert_eq!(terminal.cursor_shape, CursorShape::Beam);
            assert!(!terminal.blinking_cursor);
        }

        // Saving the configuration with another cursor must not undo it.
        config.cursor.shape = CursorShape::Block;
        config.cursor.blinking = false;
        manager.update_core_preferences(&config, true);
        {
            let mut terminal = manager.current().terminal.lock();
            assert_eq!(terminal.cursor_shape, CursorShape::Beam);
            assert!(!terminal.blinking_cursor);

            // Selecting the default gives the new one.
            parser.advance(&mut *terminal, b"\x1b[0 q");
            assert_eq!(terminal.cursor_shape, CursorShape::Block);
            assert!(!terminal.blinking_cursor);
        }

        // With no program in charge, the next reload shows at once.
        config.cursor.shape = CursorShape::Underline;
        config.cursor.blinking = true;
        manager.update_core_preferences(&config, true);
        let terminal = manager.current().terminal.lock();
        assert_eq!(terminal.cursor_shape, CursorShape::Underline);
        assert!(terminal.blinking_cursor);
    }

    #[test]
    fn test_add_context() {
        let window_id: WindowId = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        assert_eq!(context_manager.capacity, 5);
        assert_eq!(context_manager.current_index, 0);

        let should_redirect = false;
        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.capacity, 5);
        assert_eq!(context_manager.current_index, 0);

        let should_redirect = true;
        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.capacity, 5);
        assert_eq!(context_manager.current_index, 2);
        let route_ids = context_manager.route_ids();
        assert_eq!(route_ids.len(), 3);
        assert_eq!(
            route_ids
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3
        );
    }

    #[test]
    fn test_add_context_start_with_capacity_limit() {
        let window_id: WindowId = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(3, VoidListener {}, window_id).unwrap();
        assert_eq!(context_manager.capacity, 3);
        assert_eq!(context_manager.current_index, 0);
        let should_redirect = false;
        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.len(), 2);
        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.len(), 3);

        for _ in 0..20 {
            context_manager.add_context(should_redirect, 0);
        }

        assert_eq!(context_manager.len(), 3);
        assert_eq!(context_manager.capacity, 3);
    }

    #[test]
    fn top_level_tab_inherits_the_window_viewport_not_the_terminal_extent() {
        let window_id = WindowId::from(81);
        let mut context_manager =
            ContextManager::start_with_capacity(3, VoidListener {}, window_id).unwrap();

        // Reproduce a maximized window whose active ContextDimension has
        // already been reduced to the terminal surface below chrome/footer.
        context_manager.current_grid_mut().width = 1_919.0;
        context_manager.current_grid_mut().height = 1_024.0;
        context_manager.current_mut().dimension.width = 1_600.0;
        context_manager.current_mut().dimension.height = 320.0;

        context_manager.add_context(true, 99);

        let grid = context_manager.current_grid();
        assert_eq!((grid.width, grid.height), (1_919.0, 1_024.0));
        assert_eq!(grid.current().dimension.height, 320.0);
        let rect = grid.current_item().expect("new tab pane").layout_rect;
        assert!(rect[2] > 1_850.0);
        assert!(rect[3] > 950.0);
        let configured_bottom_inset = grid.height - (rect[1] + rect[3]);
        assert!((0.0..=32.0).contains(&configured_bottom_inset));
    }

    #[test]
    fn top_level_tab_has_a_stable_profile_before_shell_output() {
        let window_id = WindowId::from(82);
        let mut context_manager =
            ContextManager::start_with_capacity(2, VoidListener {}, window_id).unwrap();
        context_manager.current_mut().launch_descriptor = SessionLaunchDescriptor::new(
            Some("powershell.exe".to_string()),
            vec!["-NoLogo".to_string()],
            Vec::new(),
            None,
            None,
        );

        assert_eq!(
            context_manager.tab_profile_identity(0).as_deref(),
            Some("powershell.exe")
        );

        context_manager.current_mut().renderable_content.shell_name =
            Some("CMD".to_string());
        assert_eq!(
            context_manager.tab_profile_identity(0).as_deref(),
            Some("CMD")
        );

        context_manager
            .current_mut()
            .renderable_content
            .shell_distro = Some("Ubuntu-24.04".to_string());
        assert_eq!(
            context_manager.tab_profile_identity(0).as_deref(),
            Some("Ubuntu-24.04")
        );
    }

    #[test]
    fn a_handed_over_pane_is_not_taken_for_the_configured_shell() {
        let mut manager =
            ContextManager::start_with_capacity(2, VoidListener {}, WindowId::from(84))
                .unwrap();
        manager.config.shell.program = Some("powershell".to_string());
        manager.current_mut().launch_descriptor = SessionLaunchDescriptor::new(
            Some("powershell".to_string()),
            Vec::new(),
            Vec::new(),
            Some("work".to_string()),
            Some("C:/configured".to_string()),
        );

        manager.current_mut().mark_handed_over();

        // The tab then shows the program's own title.
        assert_eq!(manager.tab_profile_identity(0), None);
        assert_eq!(manager.current().launch_descriptor.program(), None);
        assert_eq!(
            manager.current().launch_descriptor.starting_directory(),
            None
        );
        assert!(manager.current().requested_shell.is_none());
        // A split or new tab starts the configured shell.
        let cloned = manager.create_cloned_context(next_rich_text_id()).unwrap();
        assert_eq!(cloned.launch_descriptor.program(), Some("powershell"));
        assert!(!cloned.handed_over);
    }

    #[test]
    fn profile_window_restores_defaults_without_rewriting_its_first_session() {
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, WindowId::from(0))
                .unwrap();
        let defaults = manager.config.clone();
        manager.config.shell = Shell {
            program: Some("profile-shell".into()),
            args: vec!["--profile".into()],
        };
        manager.config.environment = vec![("PUBLIC_MODE".into(), "profile".into())];
        manager.add_context(true, 2);
        let first = manager.current().launch_descriptor.clone();
        manager.restore_launch_defaults(&defaults);
        assert_eq!(
            manager.current().launch_descriptor.program(),
            first.program()
        );
        manager.add_context(true, 3);
        assert_eq!(
            manager.current().launch_descriptor.environment(),
            defaults.environment
        );
        assert_ne!(
            manager.current().launch_descriptor.program(),
            first.program()
        );
    }

    #[test]
    fn named_profile_uses_normal_descriptor_without_changing_new_tab_defaults() {
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, WindowId::from(0))
                .unwrap();
        let original = manager.current().launch_descriptor.clone();
        let profile = rio_backend::config::Config {
            shell: Shell {
                program: Some("profile-shell".into()),
                args: vec!["a b".into(), "$literal".into(), String::new()],
            },
            env_vars: vec!["PUBLIC_MODE=work".into()],
            named_profile_identity: Some("work".into()),
            ..Default::default()
        };
        assert!(manager.add_profile_context(2, &profile));
        assert_eq!(
            manager.current().launch_descriptor.profile_identity(),
            Some("work")
        );
        assert_eq!(
            manager.current().launch_descriptor.args(),
            ["a b", "$literal", ""]
        );
        assert_eq!(
            manager.current().launch_descriptor.environment(),
            [("PUBLIC_MODE".into(), "work".into())]
        );
        manager.add_context(true, 3);
        assert_eq!(
            manager.current().launch_descriptor.program(),
            original.program()
        );
        assert_eq!(
            manager.current().launch_descriptor.environment(),
            original.environment()
        );
    }

    #[test]
    fn test_set_current() {
        let window_id: WindowId = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(8, VoidListener {}, window_id).unwrap();
        let should_redirect = true;

        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.current_index, 1);
        context_manager.set_current(0);
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.len(), 2);
        assert_eq!(context_manager.capacity, 8);

        let should_redirect = false;
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.set_current(3);
        assert_eq!(context_manager.current_index, 3);

        context_manager.set_current(8);
        assert_eq!(context_manager.current_index, 3);
    }

    fn set_tab_title(cm: &mut ContextManager<VoidListener>, index: usize, content: &str) {
        cm.contexts[index].current_mut().title.content = content.to_string();
    }

    fn tab_titles(cm: &ContextManager<VoidListener>) -> Vec<String> {
        (0..cm.len())
            .map(|i| cm.title(i).unwrap().content.clone())
            .collect()
    }

    #[test]
    fn test_title_follows_tab_move() {
        let window_id = WindowId::from(0);
        let mut cm =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        for _ in 0..3 {
            cm.add_context(false, 0);
        }
        assert_eq!(cm.len(), 4);
        for (i, label) in ["a", "b", "c", "d"].iter().enumerate() {
            set_tab_title(&mut cm, i, label);
        }

        // Drag tab 1 to slot 3 (rotate). The title must track the moved
        // tab immediately, without waiting on the next update_titles tick.
        cm.set_current(1);
        cm.move_current_tab_to(3);

        assert_eq!(tab_titles(&cm), ["a", "c", "d", "b"]);
        assert_eq!(cm.current().title.content, "b");
    }

    #[test]
    fn test_title_follows_tab_swap() {
        let window_id = WindowId::from(0);
        let mut cm =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        for _ in 0..3 {
            cm.add_context(false, 0);
        }
        for (i, label) in ["a", "b", "c", "d"].iter().enumerate() {
            set_tab_title(&mut cm, i, label);
        }

        // Swap current (0) with its neighbor (1).
        cm.set_current(0);
        cm.move_current_to_next();

        assert_eq!(tab_titles(&cm), ["b", "a", "c", "d"]);
    }

    #[test]
    fn test_custom_title_follows_tab_move() {
        let window_id = WindowId::from(0);
        let mut cm =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        for _ in 0..3 {
            cm.add_context(false, 0);
        }
        cm.set_custom_title(2, Some("work".to_string()));

        // Move tab 1 → 3 (rotate): the override on tab 2 shifts to slot 1,
        // with no remap bookkeeping.
        cm.set_current(1);
        cm.move_current_tab_to(3);

        assert_eq!(cm.custom_title(1), Some("work"));
        assert_eq!(cm.custom_title(2), None);

        // Clearing with None removes the override.
        cm.set_custom_title(1, None);
        assert_eq!(cm.custom_title(1), None);
    }

    #[test]
    fn shared_color_picker_tab_identity_survives_reorder_and_rejects_removed_target() {
        let mut cm =
            ContextManager::start_with_capacity(5, VoidListener {}, WindowId::from(0))
                .unwrap();
        for _ in 0..3 {
            cm.add_context(false, 0);
        }
        // Synthetic contexts otherwise share the test stub's route ID.
        for (index, grid) in cm.contexts.iter_mut().enumerate() {
            grid.current_mut().route_id = index + 10;
        }
        let target = cm.tab_color_target(2).unwrap();
        cm.set_current(1);
        cm.move_current_tab_to(3);
        assert!(cm.apply_tab_color(&target, Some([255, 0, 0, 255])));
        assert_eq!(cm.custom_color(1), Some([1., 0., 0., 1.]));
        assert_eq!(cm.custom_color(2), None);
        assert!(cm.apply_tab_color(&target, None));
        assert_eq!(cm.custom_color(1), None);
        cm.contexts.remove(1);
        assert!(!cm.apply_tab_color(&target, Some([0, 255, 0, 255])));
        assert!(cm.contexts.iter().all(|grid| grid.custom_color.is_none()));
    }

    #[test]
    fn test_custom_color_follows_tab_move() {
        let window_id = WindowId::from(0);
        let mut cm =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        for _ in 0..3 {
            cm.add_context(false, 0);
        }
        let red = [1.0, 0.0, 0.0, 1.0];
        cm.set_custom_color(2, Some(red));

        // Move tab 1 → 3 (rotate): the color on tab 2 shifts to slot 1.
        cm.set_current(1);
        cm.move_current_tab_to(3);

        assert_eq!(cm.custom_color(1), Some(red));
        assert_eq!(cm.custom_color(2), None);

        cm.set_custom_color(1, None);
        assert_eq!(cm.custom_color(1), None);
    }

    #[test]
    fn test_switch_to_next() {
        let window_id: WindowId = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        let should_redirect = false;

        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        assert_eq!(context_manager.len(), 5);
        assert_eq!(context_manager.current_index, 0);

        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 1);
        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 2);
        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 3);
        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 4);
        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 0);
        context_manager.switch_to_next();
        assert_eq!(context_manager.current_index, 1);
    }

    #[test]
    fn test_move_current_to_next() {
        let window_id = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        let should_redirect = false;

        context_manager.current_mut().rich_text_id = 1;
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);

        assert_eq!(context_manager.len(), 5);
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 1);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 2);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 3);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 4);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_next();
        assert_eq!(context_manager.current_index, 1);
        assert_eq!(context_manager.current().rich_text_id, 1);
    }

    #[test]
    fn test_move_current_to_prev() {
        let window_id = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        let should_redirect = false;

        context_manager.current_mut().rich_text_id = 1;
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);

        assert_eq!(context_manager.len(), 5);
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 4);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 3);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 2);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 1);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.current().rich_text_id, 1);

        context_manager.move_current_to_prev();
        assert_eq!(context_manager.current_index, 4);
        assert_eq!(context_manager.current().rich_text_id, 1);
    }

    #[test]
    fn test_move_current_tab_to() {
        let window_id = WindowId::from(0);

        let mut context_manager =
            ContextManager::start_with_capacity(5, VoidListener {}, window_id).unwrap();
        let should_redirect = false;

        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);
        context_manager.add_context(should_redirect, 0);

        // Tag every tab with its starting position.
        for i in 0..5 {
            context_manager.set_current(i);
            context_manager.current_mut().rich_text_id = i;
        }

        let order = |cm: &mut ContextManager<VoidListener>| -> Vec<usize> {
            (0..5)
                .map(|i| {
                    cm.set_current(i);
                    cm.current().rich_text_id
                })
                .collect()
        };

        // Multi-slot jump forward: tabs in between shift left by one.
        context_manager.set_current(1);
        context_manager.move_current_tab_to(3);
        assert_eq!(context_manager.current_index, 3);
        assert_eq!(context_manager.current().rich_text_id, 1);
        assert_eq!(order(&mut context_manager), vec![0, 2, 3, 1, 4]);

        // Multi-slot jump backward: tabs in between shift right by one.
        context_manager.set_current(3);
        context_manager.move_current_tab_to(0);
        assert_eq!(context_manager.current_index, 0);
        assert_eq!(context_manager.current().rich_text_id, 1);
        assert_eq!(order(&mut context_manager), vec![1, 0, 2, 3, 4]);

        // No-op cases: same index and out-of-bounds target.
        context_manager.set_current(2);
        context_manager.move_current_tab_to(2);
        assert_eq!(context_manager.current_index, 2);
        context_manager.move_current_tab_to(5);
        assert_eq!(context_manager.current_index, 2);
        assert_eq!(order(&mut context_manager), vec![1, 0, 2, 3, 4]);
    }
}

#[cfg(test)]
mod capsule_contract_tests {
    use super::*;
    use crate::event::VoidListener;

    #[test]
    fn every_fresh_and_cloned_context_owns_a_distinct_capsule() {
        let window_id = WindowId::from(9_991);
        let manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window_id).unwrap();
        let original = manager.current();
        assert_eq!(
            original.environment_capsule.session_id,
            SessionId::new(original.route_id as u64)
        );
        assert_eq!(original.environment_capsule.revision, 1);

        let cloned = manager.create_cloned_context(next_rich_text_id()).unwrap();
        assert_ne!(cloned.route_id, original.route_id);
        assert_ne!(
            cloned.environment_capsule.session_id,
            original.environment_capsule.session_id
        );
        assert_eq!(
            cloned.environment_capsule.session_id,
            SessionId::new(cloned.route_id as u64)
        );
        assert_eq!(cloned.environment_capsule.revision, 1);
    }
}
