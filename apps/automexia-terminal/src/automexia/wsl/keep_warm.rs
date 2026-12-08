//! Keep WSL running so `wsl` opens without waiting for a distribution to boot.
//!
//! WSL stops a distribution seconds after its last process exits. The next
//! `wsl` boots it again, and WSL waits for its init system to finish and then
//! for the person's login session before any shell can start. While `[wsl]
//! keep-warm` is on, one hidden `wsl.exe --exec cat` keeps a distribution, and
//! the WSL VM it shares, running:
//!
//! - in Automexia, a few seconds after it opens, for the distribution used in
//!   Automexia in the last two weeks or else WSL's default one. A later use
//!   switches to the distribution used.
//! - from Windows sign-in, through the installer's sign-in entry, for people
//!   who opened Automexia with keep-warm on in the last two weeks. See
//!   [`sign_in`].
//!
//! Two small records are persisted in Automexia's private state directory: the
//! last WSL use (a format line, a time and a distribution name) and the last
//! time Automexia opened with keep-warm on. In Automexia, all work runs on one
//! bounded worker, never on input, PTY, resize, render or startup paths.
// Only Windows launches WSL. Other hosts build the records and the anchor
// lifecycle for tests.
#![cfg_attr(not(windows), allow(dead_code))]

use super::valid_distribution_name;
use crate::automexia::private_fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
mod sign_in;

#[cfg(windows)]
pub use service::{finish_shutdown, note_used, request_shutdown, set_enabled, start};
#[cfg(windows)]
pub use sign_in::dispatch as dispatch_sign_in;

/// The argument the installer's sign-in entry passes to `automexia.exe`.
pub const WARM_UP_FLAG: &str = "--automexia-wsl-warm-up";

const RECORD_FORMAT: &str = "automexia-wsl-keep-warm-v1";
const RECORD_FILE: &str = "wsl-keep-warm-v1";
const RECORD_LIMIT: usize = 192;
const OPENED_FORMAT: &str = "automexia-wsl-opened-v1";
const OPENED_FILE: &str = "wsl-opened-v1";
const OPENED_LIMIT: usize = 64;
/// A use this recent picks the distribution to warm, and an open this recent
/// lets the sign-in warm-up run.
const RECENT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// A record from a clock that was later set back still counts this long.
const CLOCK_SKEW: Duration = Duration::from_secs(24 * 60 * 60);

/// The distribution a WSL launch used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// WSL's default distribution, resolved by `wsl.exe` at launch.
    Default,
    Named(String),
}

impl Target {
    /// Classify a `wsl.exe` launch from its parsed distribution and arguments.
    /// A launch that selects a distribution by ID, or by a name Automexia would
    /// not pass back to `wsl.exe`, is not recorded.
    pub fn from_launch(arguments: &[String], distribution: Option<&str>) -> Option<Self> {
        let by_id = arguments.iter().any(|argument| {
            let argument = argument.to_ascii_lowercase();
            argument == "--distribution-id" || argument.starts_with("--distribution-id=")
        });
        match distribution {
            _ if by_id => None,
            None => Some(Self::Default),
            Some(name) => {
                valid_distribution_name(name).then(|| Self::Named(name.to_owned()))
            }
        }
    }
}

/// `cat` never receives a byte. The pipe closes at release or when its owner
/// exits for any reason, which ends it. `--cd /` keeps the anchor's working
/// directory off Windows drives, where it could hold a folder open.
fn anchor_arguments(target: &Target) -> Vec<&str> {
    let mut arguments = Vec::with_capacity(6);
    if let Target::Named(name) = target {
        arguments.extend(["--distribution", name.as_str()]);
    }
    arguments.extend(["--cd", "/", "--exec", "cat"]);
    arguments
}

/// Whether a recorded Unix time in seconds is recent. None when the text is
/// not a plain decimal time.
fn recorded_recently(seconds: &str, now: SystemTime) -> Option<bool> {
    if seconds.is_empty()
        || seconds.len() > 20
        || !seconds.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let recorded = UNIX_EPOCH.checked_add(Duration::from_secs(seconds.parse().ok()?))?;
    Some(match now.duration_since(recorded) {
        Ok(age) => age <= RECENT,
        Err(ahead) => ahead.duration() <= CLOCK_SKEW,
    })
}

fn encode_record(target: &Target, at: SystemTime) -> Option<Vec<u8>> {
    let seconds = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let name = match target {
        Target::Default => "",
        Target::Named(name) => name.as_str(),
    };
    Some(format!("{RECORD_FORMAT}\n{seconds}\n{name}\n").into_bytes())
}

/// The recorded distribution, when the record is well formed and recent.
fn recent_target(bytes: &[u8], now: SystemTime) -> Option<Target> {
    if bytes.len() > RECORD_LIMIT {
        return None;
    }
    let body = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let mut lines = body.split('\n');
    let (format, seconds, name) = (lines.next()?, lines.next()?, lines.next()?);
    if format != RECORD_FORMAT || lines.next().is_some() {
        return None;
    }
    let recent = recorded_recently(seconds, now)?;
    match name {
        _ if !recent => None,
        "" => Some(Target::Default),
        name => valid_distribution_name(name).then(|| Target::Named(name.to_owned())),
    }
}

fn encode_opened(at: SystemTime) -> Option<Vec<u8>> {
    let seconds = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{OPENED_FORMAT}\n{seconds}\n").into_bytes())
}

/// The time in an open record, when the record is well formed.
fn opened_seconds(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > OPENED_LIMIT {
        return None;
    }
    let body = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let (format, seconds) = body.split_once('\n')?;
    (format == OPENED_FORMAT).then_some(seconds)
}

/// Whether the record says Automexia opened with keep-warm on recently.
fn opened_recently(bytes: &[u8], now: SystemTime) -> bool {
    opened_seconds(bytes).and_then(|seconds| recorded_recently(seconds, now))
        == Some(true)
}

fn state_location(root: &Path, file: &str) -> (PathBuf, PathBuf) {
    let state = root.join("state");
    let path = state.join(file);
    (state, path)
}

/// False when the file could not be replaced; the previous one, if any, stays.
fn write_state(
    root: &Path,
    file: &str,
    bytes: &[u8],
    limit: usize,
    prefix: &str,
) -> bool {
    let (state, path) = state_location(root, file);
    private_fs::inspect_directory(root).is_ok()
        && private_fs::ensure_private_child_directory(&state).is_ok()
        && private_fs::atomic_write_private(&state, &path, bytes, limit, prefix).is_ok()
}

fn read_state(root: &Path, file: &str, limit: usize) -> Option<Vec<u8>> {
    let (state, path) = state_location(root, file);
    private_fs::inspect_directory(&state).ok()?;
    private_fs::read_bounded_regular(&path, limit)
        .ok()
        .flatten()
}

fn write_record(root: &Path, target: &Target) -> bool {
    encode_record(target, SystemTime::now()).is_some_and(|bytes| {
        write_state(root, RECORD_FILE, &bytes, RECORD_LIMIT, ".wsl-keep-warm-")
    })
}

fn read_recent(root: &Path) -> Option<Target> {
    recent_target(
        &read_state(root, RECORD_FILE, RECORD_LIMIT)?,
        SystemTime::now(),
    )
}

fn write_opened(root: &Path) -> bool {
    encode_opened(SystemTime::now()).is_some_and(|bytes| {
        write_state(root, OPENED_FILE, &bytes, OPENED_LIMIT, ".wsl-opened-")
    })
}

fn read_opened(root: &Path) -> bool {
    read_state(root, OPENED_FILE, OPENED_LIMIT)
        .is_some_and(|bytes| opened_recently(&bytes, SystemTime::now()))
}

/// The distribution to warm: the one used in Automexia in the last two weeks,
/// or else WSL's default distribution.
fn warm_target(root: &Path) -> Target {
    read_recent(root).unwrap_or(Target::Default)
}

/// What the sign-in warm-up keeps warm: nothing unless keep-warm is on and the
/// person opened Automexia with keep-warm on in the last two weeks.
fn sign_in_target(root: &Path, keep_warm: bool) -> Option<Target> {
    (keep_warm && read_opened(root)).then(|| warm_target(root))
}

/// The worker and anchor owner. Only the launcher and the process-wide entry
/// points are Windows-specific, so the lifecycle is also tested on other hosts.
#[cfg(any(windows, test))]
mod service {
    use super::{warm_target, write_opened, write_record, Target};
    use crate::automexia::cli_process::{retry_retirement, Lease};
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex,
    };
    use std::time::{Duration, Instant};

    /// Repeated use of the same distribution rewrites its record at most hourly.
    const REFRESH: Duration = Duration::from_secs(60 * 60);

    type Launcher = Box<dyn Fn(&Target) -> io::Result<Lease> + Send + Sync>;

    struct Shared {
        root: PathBuf,
        launch: Launcher,
        /// Ends a sign-in warm-up of this Windows session.
        stop_sign_in: Box<dyn Fn() + Send + Sync>,
        prewarm_delay: Duration,
        enabled: AtomicBool,
        stopping: AtomicBool,
        prewarm: AtomicBool,
        /// This process has recorded that Automexia opened with keep-warm on.
        opened: AtomicBool,
        /// The latest use. A full worker queue already holds a wake that reads it.
        used: Mutex<Option<Target>>,
        /// Ends the start delay early for a use, shutdown or a settings change.
        changed: Condvar,
        anchor: Mutex<Anchor>,
    }

    impl Shared {
        fn new(
            root: PathBuf,
            enabled: bool,
            launch: Launcher,
            stop_sign_in: Box<dyn Fn() + Send + Sync>,
            prewarm_delay: Duration,
        ) -> Self {
            Self {
                root,
                launch,
                stop_sign_in,
                prewarm_delay,
                enabled: AtomicBool::new(enabled),
                stopping: AtomicBool::new(false),
                prewarm: AtomicBool::new(true),
                opened: AtomicBool::new(false),
                used: Mutex::new(None),
                changed: Condvar::new(),
                anchor: Mutex::new(Anchor::default()),
            }
        }

        fn active(&self) -> bool {
            self.enabled.load(Ordering::Acquire) && !self.stopping.load(Ordering::Acquire)
        }

        /// Wake a worker waiting out the start delay after a state change.
        /// Taking the lock orders this after the change, so no wake is lost.
        fn notify(&self) {
            drop(self.used.lock());
            self.changed.notify_all();
        }
    }

    /// The only owner of the anchor process.
    #[derive(Default)]
    struct Anchor {
        lease: Option<(Target, Lease)>,
        /// An unconfirmed retirement keeps its exact owner and blocks replacement.
        retiring: Option<io::Error>,
        recorded: Option<(Target, Instant)>,
    }

    impl Anchor {
        fn ensure(&mut self, target: Target, launch: &Launcher) {
            if self.lease.as_ref().is_some_and(|(current, lease)| {
                *current == target && matches!(lease.running(), Ok(true))
            }) {
                return;
            }
            // One anchor at a time: another distribution replaces it.
            if !self.release() {
                return;
            }
            match launch(&target) {
                Ok(lease) => self.lease = Some((target, lease)),
                Err(_) => tracing::debug!("WSL keep-warm did not start"),
            }
        }

        /// True once no owned anchor process remains unconfirmed.
        fn release(&mut self) -> bool {
            if let Some(error) = &self.retiring {
                if !matches!(retry_retirement(error), Ok(true)) {
                    return false;
                }
                self.retiring = None;
            }
            if let Some((_, lease)) = self.lease.take() {
                if let Err(error) = lease.release() {
                    self.retiring = Some(error);
                    return false;
                }
            }
            true
        }

        fn record(&mut self, root: &Path, target: &Target) {
            if self.recorded.as_ref().is_some_and(|(recorded, at)| {
                recorded == target && at.elapsed() < REFRESH
            }) {
                return;
            }
            if !write_record(root, target) {
                tracing::debug!("WSL keep-warm could not save its use record");
            }
            // Failed writes are rate-limited like successful ones.
            self.recorded = Some((target.clone(), Instant::now()));
        }
    }

    fn run(shared: &Shared) {
        if shared.prewarm.load(Ordering::Acquire) && shared.active() {
            // Leave the first frames and the first shell of a launch to
            // Automexia. A use, shutdown or settings change ends the wait;
            // nothing polls.
            if let Ok(used) = shared.used.lock() {
                let _ = shared.changed.wait_timeout_while(
                    used,
                    shared.prewarm_delay,
                    |used| used.is_none() && shared.active(),
                );
            }
        }
        let Ok(mut anchor) = shared.anchor.lock() else {
            return;
        };
        let used = shared.used.lock().ok().and_then(|mut used| used.take());
        if shared.stopping.load(Ordering::Acquire) {
            anchor.release();
            return;
        }
        if !shared.enabled.load(Ordering::Acquire) {
            // Nothing is recorded while keep-warm is off, and a sign-in
            // warm-up stops keeping WSL running too.
            anchor.release();
            (shared.stop_sign_in)();
            return;
        }
        if !shared.opened.swap(true, Ordering::AcqRel) && !write_opened(&shared.root) {
            tracing::debug!("WSL keep-warm could not save when Automexia opened");
        }
        let target = match used {
            Some(target) => {
                shared.prewarm.store(false, Ordering::Release);
                anchor.record(&shared.root, &target);
                target
            }
            None if shared.prewarm.swap(false, Ordering::AcqRel) => {
                warm_target(&shared.root)
            }
            // An anchor that exited, for example after `wsl --shutdown`,
            // restarts only on the next use.
            None => return,
        };
        anchor.ensure(target, &shared.launch);
    }

    #[cfg(windows)]
    pub use process::{finish_shutdown, note_used, request_shutdown, set_enabled, start};

    #[cfg(windows)]
    pub(super) mod process {
        use super::super::{anchor_arguments, sign_in, Target};
        use super::{run, Shared};
        use crate::automexia::cli_process::Lease;
        use automexia_extension_runtime::BoundedWorker;
        use std::io;
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use std::sync::{atomic::Ordering, Arc, OnceLock};
        use std::time::Duration;

        /// Leave the first frames and the first shell of a launch to Automexia.
        const PREWARM_DELAY: Duration = Duration::from_secs(3);

        pub(in crate::automexia::wsl::keep_warm) fn launch_wsl(
            program: Option<&Path>,
            target: &Target,
        ) -> io::Result<Lease> {
            let program = program.ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "the WSL launcher is unavailable")
            })?;
            // Without a registered distribution, `wsl.exe` explains or offers
            // installation instead of starting Linux. Keep-warm never prompts.
            if !default_distribution_registered() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "WSL has no registered distribution",
                ));
            }
            let mut command = Command::new(program);
            command.args(anchor_arguments(target));
            Lease::spawn(command)
        }

        fn default_distribution_registered() -> bool {
            use windows_sys::Win32::Foundation::ERROR_SUCCESS;
            use windows_sys::Win32::System::Registry::{
                RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ,
            };
            let wide =
                |value: &str| value.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
            let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Lxss");
            let name = wide("DefaultDistribution");
            let mut value = [0u16; 64];
            let mut bytes = std::mem::size_of_val(&value) as u32;
            // SAFETY: predefined read-only hive, NUL-terminated constant names,
            // and a live aligned buffer whose byte capacity is passed to
            // RegGetValueW.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    value.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            // One character and its terminator; the identifier itself is unused.
            result == ERROR_SUCCESS && bytes >= 4
        }

        struct Service {
            worker: BoundedWorker<()>,
            shared: Arc<Shared>,
        }

        static SERVICE: OnceLock<Service> = OnceLock::new();

        fn wake(service: &Service) {
            // A full queue already holds a wake that reads the latest state.
            let _ = service.worker.try_submit(());
        }

        /// Start once per process with the configuration root and the system
        /// `wsl.exe`. Every other call is a no-op until then, so tests and
        /// command-line tools that never start the service never launch WSL.
        pub fn start(root: PathBuf, program: Option<PathBuf>, enabled: bool) {
            let service = SERVICE.get_or_init(|| {
                let shared = Arc::new(Shared::new(
                    root,
                    enabled,
                    Box::new(move |target: &Target| {
                        launch_wsl(program.as_deref(), target)
                    }),
                    Box::new(sign_in::stop),
                    PREWARM_DELAY,
                ));
                let owner = Arc::clone(&shared);
                Service {
                    worker: BoundedWorker::new("wsl-keep-warm", 1, move |()| run(&owner)),
                    shared,
                }
            });
            // Off, the worker still ends a sign-in warm-up of this session.
            wake(service);
        }

        /// Cheap enough to call on every loop turn; it wakes the worker only
        /// when the setting changes.
        pub fn set_enabled(enabled: bool) {
            if let Some(service) = SERVICE.get() {
                if service.shared.enabled.swap(enabled, Ordering::AcqRel) != enabled {
                    if enabled {
                        // Turning keep-warm on warms WSL as opening Automexia does.
                        service.shared.prewarm.store(true, Ordering::Release);
                    }
                    service.shared.notify();
                    wake(service);
                }
            }
        }

        pub fn note_used(target: Target) {
            let Some(service) = SERVICE.get() else {
                return;
            };
            if !service.shared.active() {
                return;
            }
            if let Ok(mut used) = service.shared.used.lock() {
                *used = Some(target);
            }
            service.shared.changed.notify_all();
            wake(service);
        }

        pub fn request_shutdown() {
            if let Some(service) = SERVICE.get() {
                service.shared.stopping.store(true, Ordering::Release);
                service.shared.notify();
                service.worker.request_shutdown();
            }
        }

        /// Wait for a running step, then retire the anchor within its bounded
        /// cleanup. A step that is still running keeps its anchor; the pipe it
        /// reads closes when this process exits, which ends it.
        pub fn finish_shutdown() -> bool {
            let Some(service) = SERVICE.get() else {
                return true;
            };
            let joined = service.worker.shutdown_timeout(Duration::from_secs(2));
            let released = service
                .shared
                .anchor
                .try_lock()
                .is_ok_and(|mut anchor| anchor.release());
            joined && released
        }

        #[cfg(test)]
        #[test]
        fn calls_before_start_never_launch_wsl() {
            // Tests never start the process-wide service.
            set_enabled(true);
            note_used(Target::Default);
            request_shutdown();
            assert!(finish_shutdown());
            assert!(SERVICE.get().is_none());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::{read_opened, read_recent};
        use super::*;
        use std::process::Command;
        use std::sync::{atomic::AtomicUsize, Arc};

        /// Programs that read stdin until EOF, like the `cat` anchor inside WSL,
        /// or that exit at once, as the anchor does after `wsl --shutdown`.
        #[derive(Clone, Copy)]
        enum Program {
            WaitsForEof,
            ExitsAtOnce,
        }

        fn command(program: Program) -> Command {
            let name = match program {
                Program::WaitsForEof => "sort",
                Program::ExitsAtOnce => "whoami",
            };
            if cfg!(windows) {
                // Never a same-named tool found earlier on PATH.
                Command::new(
                    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                        .join("System32")
                        .join(format!("{name}.exe")),
                )
            } else {
                Command::new(name)
            }
        }

        /// What the worker launched, and how often it ended a sign-in warm-up.
        #[derive(Clone, Default)]
        struct Log {
            launched: Arc<Mutex<Vec<Target>>>,
            sign_in_stops: Arc<AtomicUsize>,
        }

        impl Log {
            fn launched(&self) -> Vec<Target> {
                self.launched.lock().unwrap().clone()
            }

            fn sign_in_stops(&self) -> usize {
                self.sign_in_stops.load(Ordering::Acquire)
            }
        }

        fn shared_with_delay(
            root: &Path,
            enabled: bool,
            program: Program,
            log: &Log,
            delay: Duration,
        ) -> Shared {
            let launched = Arc::clone(&log.launched);
            let stops = Arc::clone(&log.sign_in_stops);
            Shared::new(
                root.to_owned(),
                enabled,
                Box::new(move |target: &Target| {
                    launched.lock().unwrap().push(target.clone());
                    Lease::spawn(command(program))
                }),
                Box::new(move || {
                    stops.fetch_add(1, Ordering::AcqRel);
                }),
                delay,
            )
        }

        fn shared_at(root: &Path, enabled: bool, program: Program, log: &Log) -> Shared {
            shared_with_delay(root, enabled, program, log, Duration::ZERO)
        }

        fn fixture(program: Program) -> (tempfile::TempDir, Log, Shared) {
            let root = tempfile::tempdir().unwrap();
            let log = Log::default();
            let shared = shared_at(root.path(), true, program, &log);
            (root, log, shared)
        }

        fn warm(shared: &Shared) -> Option<Target> {
            let anchor = shared.anchor.lock().unwrap();
            anchor
                .lease
                .as_ref()
                .filter(|(_, lease)| lease.running().unwrap())
                .map(|(target, _)| target.clone())
        }

        fn idle(shared: &Shared) -> bool {
            shared.anchor.lock().unwrap().lease.is_none()
        }

        fn use_wsl(shared: &Shared, target: Target) {
            *shared.used.lock().unwrap() = Some(target);
            run(shared);
        }

        fn stop(shared: &Shared) {
            shared.stopping.store(true, Ordering::Release);
            run(shared);
            assert!(idle(shared));
        }

        #[test]
        fn opening_warms_the_default_distribution_then_follows_use() {
            let (root, log, shared) = fixture(Program::WaitsForEof);
            // A first start, with no use on record, warms WSL's default
            // distribution and records that Automexia opened.
            assert!(!read_opened(root.path()));
            run(&shared);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(log.launched(), [Target::Default]);
            assert!(read_opened(root.path()));

            let named = Target::Named("Fixture-1.0".into());
            use_wsl(&shared, named.clone());
            use_wsl(&shared, named.clone());
            assert_eq!(warm(&shared), Some(named.clone()));
            // Another distribution replaces the anchor instead of adding one.
            assert_eq!(log.launched(), [Target::Default, named.clone()]);
            assert_eq!(read_recent(root.path()), Some(named.clone()));

            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(read_recent(root.path()), Some(Target::Default));
            use_wsl(&shared, named.clone());
            assert_eq!(log.launched().len(), 4);
            stop(&shared);
            assert_eq!(log.sign_in_stops(), 0);

            // The next start warms the distribution used last.
            let next_log = Log::default();
            let next = shared_at(root.path(), true, Program::WaitsForEof, &next_log);
            run(&next);
            assert_eq!(warm(&next), Some(named.clone()));
            assert_eq!(next_log.launched(), [named]);
            stop(&next);
        }

        #[test]
        fn turning_keep_warm_off_stops_every_warm_up_and_records_nothing() {
            let (root, log, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));

            shared.enabled.store(false, Ordering::Release);
            run(&shared);
            assert!(idle(&shared));
            assert_eq!(log.sign_in_stops(), 1);
            std::fs::remove_file(
                root.path().join("state").join(super::super::RECORD_FILE),
            )
            .unwrap();
            use_wsl(&shared, Target::Named("Fixture".into()));
            assert!(idle(&shared));
            assert_eq!(read_recent(root.path()), None);
            assert_eq!(log.launched().len(), 1);

            // A start with keep-warm off records and launches nothing, and
            // still ends a sign-in warm-up.
            let fresh = tempfile::tempdir().unwrap();
            let disabled_log = Log::default();
            let disabled =
                shared_at(fresh.path(), false, Program::WaitsForEof, &disabled_log);
            run(&disabled);
            assert!(disabled_log.launched().is_empty());
            assert_eq!(disabled_log.sign_in_stops(), 1);
            assert!(!read_opened(fresh.path()));
            assert!(disabled.prewarm.load(Ordering::Acquire));

            // Turning it on warms WSL as opening Automexia does.
            disabled.enabled.store(true, Ordering::Release);
            run(&disabled);
            assert_eq!(warm(&disabled), Some(Target::Default));
            assert!(read_opened(fresh.path()));
            stop(&disabled);
        }

        #[test]
        fn the_start_delay_ends_at_once_for_a_use_or_shutdown() {
            let root = tempfile::tempdir().unwrap();
            let log = Log::default();
            let long = Duration::from_secs(600);
            let shared = Arc::new(shared_with_delay(
                root.path(),
                true,
                Program::WaitsForEof,
                &log,
                long,
            ));
            let worker = {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || run(&shared))
            };
            let named = Target::Named("Fixture".into());
            let started = Instant::now();
            *shared.used.lock().unwrap() = Some(named.clone());
            shared.changed.notify_all();
            worker.join().unwrap();
            assert!(started.elapsed() < long / 2);
            assert_eq!(log.launched(), [named]);
            stop(&shared);

            let waiting = Arc::new(shared_with_delay(
                root.path(),
                true,
                Program::WaitsForEof,
                &log,
                long,
            ));
            let worker = {
                let waiting = Arc::clone(&waiting);
                std::thread::spawn(move || run(&waiting))
            };
            let started = Instant::now();
            waiting.stopping.store(true, Ordering::Release);
            waiting.notify();
            worker.join().unwrap();
            assert!(started.elapsed() < long / 2);
            assert!(idle(&waiting));
            assert_eq!(log.launched().len(), 1);
        }

        #[test]
        fn an_exited_anchor_restarts_only_on_the_next_use() {
            let (_root, log, shared) = fixture(Program::ExitsAtOnce);
            use_wsl(&shared, Target::Default);
            let deadline = Instant::now() + Duration::from_secs(10);
            while shared
                .anchor
                .lock()
                .unwrap()
                .lease
                .as_ref()
                .is_some_and(|(_, lease)| lease.running().unwrap())
            {
                assert!(Instant::now() < deadline, "fixture did not exit");
                std::thread::sleep(Duration::from_millis(10));
            }
            run(&shared);
            assert_eq!(log.launched().len(), 1);
            use_wsl(&shared, Target::Default);
            assert_eq!(log.launched().len(), 2);
            stop(&shared);
        }

        #[test]
        fn a_failed_launch_leaves_no_anchor_and_retries_on_the_next_use() {
            let root = tempfile::tempdir().unwrap();
            let attempts = Arc::new(Mutex::new(0));
            let counter = Arc::clone(&attempts);
            let shared = Shared::new(
                root.path().to_owned(),
                true,
                Box::new(move |_: &Target| -> io::Result<Lease> {
                    *counter.lock().unwrap() += 1;
                    Err(io::Error::new(io::ErrorKind::NotFound, "fixture"))
                }),
                Box::new(|| {}),
                Duration::ZERO,
            );
            use_wsl(&shared, Target::Default);
            use_wsl(&shared, Target::Default);
            assert!(idle(&shared));
            assert_eq!(*attempts.lock().unwrap(), 2);
            // The use is still recorded for the next start.
            assert_eq!(read_recent(root.path()), Some(Target::Default));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn launches_select_the_default_or_a_valid_named_distribution() {
        assert_eq!(Target::from_launch(&[], None), Some(Target::Default));
        assert_eq!(
            Target::from_launch(&arguments(&["-d", "Fixture-1.0"]), Some("Fixture-1.0")),
            Some(Target::Named("Fixture-1.0".into()))
        );
        let long = "x".repeat(97);
        for name in ["", "-flag", "two words", "semi;colon", long.as_str()] {
            assert_eq!(Target::from_launch(&[], Some(name)), None, "{name}");
        }
        for selector in [
            &["--distribution-id", "{0}"][..],
            &["--Distribution-ID={0}"][..],
        ] {
            assert_eq!(Target::from_launch(&arguments(selector), None), None);
        }
    }

    #[test]
    fn anchor_is_one_exact_argument_vector_without_a_shell() {
        assert_eq!(
            anchor_arguments(&Target::Default),
            ["--cd", "/", "--exec", "cat"]
        );
        assert_eq!(
            anchor_arguments(&Target::Named("Fixture".into())),
            ["--distribution", "Fixture", "--cd", "/", "--exec", "cat"]
        );
    }

    #[test]
    fn records_are_versioned_bounded_and_expire() {
        let now = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let named = Target::Named("Fixture".into());
        for target in [Target::Default, named.clone()] {
            let record = encode_record(&target, now).unwrap();
            assert_eq!(recent_target(&record, now), Some(target.clone()));
            assert_eq!(recent_target(&record, now + RECENT), Some(target.clone()));
            assert_eq!(
                recent_target(&record, now + RECENT + Duration::from_secs(1)),
                None
            );
            assert_eq!(
                recent_target(&record, now - CLOCK_SKEW),
                Some(target.clone())
            );
            assert_eq!(
                recent_target(&record, now - CLOCK_SKEW - Duration::from_secs(1)),
                None
            );
        }
        assert_eq!(
            encode_record(&named, now).unwrap(),
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture\n"
        );
        for malformed in [
            &b"automexia-wsl-keep-warm-v2\n2000000000\nFixture\n"[..],
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture",
            b"automexia-wsl-keep-warm-v1\n2000000000\nFixture\nextra\n",
            b"automexia-wsl-keep-warm-v1\r\n2000000000\r\nFixture\r\n",
            b"automexia-wsl-keep-warm-v1\n+2000000000\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n99999999999999999999\nFixture\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\nbad name\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\n\xff\n",
        ] {
            assert_eq!(recent_target(malformed, now), None, "{malformed:?}");
        }
        let mut oversized = encode_record(&named, now).unwrap();
        oversized.resize(RECORD_LIMIT + 1, b'\n');
        assert_eq!(recent_target(&oversized, now), None);
    }

    #[test]
    fn open_records_are_versioned_bounded_and_expire() {
        let now = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let record = encode_opened(now).unwrap();
        assert_eq!(record, b"automexia-wsl-opened-v1\n2000000000\n");
        assert!(opened_recently(&record, now));
        assert!(opened_recently(&record, now + RECENT));
        assert!(!opened_recently(
            &record,
            now + RECENT + Duration::from_secs(1)
        ));
        assert!(opened_recently(&record, now - CLOCK_SKEW));
        assert!(!opened_recently(
            &record,
            now - CLOCK_SKEW - Duration::from_secs(1)
        ));
        for malformed in [
            &b"automexia-wsl-opened-v2\n2000000000\n"[..],
            b"automexia-wsl-opened-v1\n2000000000",
            b"automexia-wsl-opened-v1\n2000000000\nextra\n",
            b"automexia-wsl-opened-v1\r\n2000000000\r\n",
            b"automexia-wsl-opened-v1\n-2000000000\n",
            b"automexia-wsl-opened-v1\n\n",
            b"automexia-wsl-keep-warm-v1\n2000000000\n\n",
        ] {
            assert!(!opened_recently(malformed, now), "{malformed:?}");
        }
        let mut oversized = record;
        oversized.resize(OPENED_LIMIT + 1, b'\n');
        assert!(!opened_recently(&oversized, now));
    }

    #[test]
    fn the_records_are_private_state_outside_configuration() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read_recent(root.path()), None);
        let named = Target::Named("Fixture".into());
        assert!(write_record(root.path(), &named));
        assert_eq!(read_recent(root.path()), Some(named));
        let (state, record) = state_location(root.path(), RECORD_FILE);
        assert_eq!(record, root.path().join("state").join(RECORD_FILE));
        private_fs::inspect_private_file(&record).unwrap();
        std::fs::write(&record, vec![b'x'; RECORD_LIMIT + 1]).unwrap();
        assert_eq!(read_recent(root.path()), None);
        assert!(!write_record(&state.join("missing"), &Target::Default));

        assert!(!read_opened(root.path()));
        assert!(write_opened(root.path()));
        assert!(read_opened(root.path()));
        let (_, opened) = state_location(root.path(), OPENED_FILE);
        assert_eq!(opened, root.path().join("state").join(OPENED_FILE));
        private_fs::inspect_private_file(&opened).unwrap();
        assert!(!write_opened(&state.join("missing")));
    }

    #[test]
    fn sign_in_warms_only_after_a_recent_open_with_keep_warm_on() {
        let root = tempfile::tempdir().unwrap();
        // Never opened: another Windows user, or Automexia not run yet.
        assert_eq!(sign_in_target(root.path(), true), None);

        assert!(write_opened(root.path()));
        assert_eq!(sign_in_target(root.path(), true), Some(Target::Default));
        assert_eq!(sign_in_target(root.path(), false), None);
        let named = Target::Named("Fixture".into());
        assert!(write_record(root.path(), &named));
        assert_eq!(sign_in_target(root.path(), true), Some(named));

        // Automexia not opened for more than two weeks.
        let stale =
            encode_opened(SystemTime::now() - RECENT - Duration::from_secs(60)).unwrap();
        let (_, opened) = state_location(root.path(), OPENED_FILE);
        std::fs::write(&opened, stale).unwrap();
        assert_eq!(sign_in_target(root.path(), true), None);
    }
}
