//! Keep a recently used WSL distribution running while Automexia is open.
//!
//! WSL stops a distribution seconds after its last process exits, so the next
//! `wsl` boots it again, with its init system, services and mounts. After a
//! person uses WSL in Automexia, one hidden `wsl.exe --exec cat` keeps that
//! distribution, and the WSL VM it shares, running until Automexia exits, the
//! `[wsl] keep-warm` setting is turned off, or WSL itself is shut down. A use
//! within the last two weeks warms the same distribution when Automexia starts.
//!
//! Only the use record is persisted: a format line, a time and a distribution
//! name in Automexia's private state directory. All work runs on one bounded
//! worker, never on input, PTY, resize, render or startup paths.
// Only Windows launches WSL. Other hosts build the record and the anchor
// lifecycle for tests.
#![cfg_attr(not(windows), allow(dead_code))]

use super::valid_distribution_name;
use crate::automexia::private_fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
pub use service::{finish_shutdown, note_used, request_shutdown, set_enabled, start};

const RECORD_FORMAT: &str = "automexia-wsl-keep-warm-v1";
const RECORD_FILE: &str = "wsl-keep-warm-v1";
const RECORD_LIMIT: usize = 192;
/// A use this recent warms the distribution when Automexia starts.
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

/// `cat` never receives a byte. The pipe closes at release or when Automexia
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
    if format != RECORD_FORMAT
        || lines.next().is_some()
        || seconds.is_empty()
        || seconds.len() > 20
        || !seconds.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let recorded = UNIX_EPOCH.checked_add(Duration::from_secs(seconds.parse().ok()?))?;
    let recent = match now.duration_since(recorded) {
        Ok(age) => age <= RECENT,
        Err(ahead) => ahead.duration() <= CLOCK_SKEW,
    };
    match name {
        _ if !recent => None,
        "" => Some(Target::Default),
        name => valid_distribution_name(name).then(|| Target::Named(name.to_owned())),
    }
}

fn record_location(root: &Path) -> (PathBuf, PathBuf) {
    let state = root.join("state");
    let record = state.join(RECORD_FILE);
    (state, record)
}

/// False when the record could not be replaced; the previous one, if any, stays.
fn write_record(root: &Path, target: &Target) -> bool {
    let Some(bytes) = encode_record(target, SystemTime::now()) else {
        return false;
    };
    let (state, record) = record_location(root);
    private_fs::inspect_directory(root).is_ok()
        && private_fs::ensure_private_child_directory(&state).is_ok()
        && private_fs::atomic_write_private(
            &state,
            &record,
            &bytes,
            RECORD_LIMIT,
            ".wsl-keep-warm-",
        )
        .is_ok()
}

fn read_recent(root: &Path) -> Option<Target> {
    let (state, record) = record_location(root);
    private_fs::inspect_directory(&state).ok()?;
    let bytes = private_fs::read_bounded_regular(&record, RECORD_LIMIT).ok()??;
    recent_target(&bytes, SystemTime::now())
}

/// The distribution Automexia warms when it starts, from a recent recorded use.
pub fn recorded(root: &Path) -> Option<Target> {
    read_recent(root)
}

/// The worker and anchor owner. Only the launcher and the process-wide entry
/// points are Windows-specific, so the lifecycle is also tested on other hosts.
#[cfg(any(windows, test))]
mod service {
    use super::{read_recent, write_record, Target};
    use crate::automexia::cli_process::{retry_retirement, Lease};
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    };
    use std::time::{Duration, Instant};

    /// Repeated use of the same distribution rewrites its record at most hourly.
    const REFRESH: Duration = Duration::from_secs(60 * 60);

    type Launcher = Box<dyn Fn(&Target) -> io::Result<Lease> + Send + Sync>;

    struct Shared {
        root: PathBuf,
        launch: Launcher,
        prewarm_delay: Duration,
        enabled: AtomicBool,
        stopping: AtomicBool,
        prewarm: AtomicBool,
        /// The latest use. A full worker queue already holds a wake that reads it.
        used: Mutex<Option<Target>>,
        anchor: Mutex<Anchor>,
    }

    impl Shared {
        fn new(
            root: PathBuf,
            enabled: bool,
            launch: Launcher,
            prewarm_delay: Duration,
        ) -> Self {
            Self {
                root,
                launch,
                prewarm_delay,
                enabled: AtomicBool::new(enabled),
                stopping: AtomicBool::new(false),
                prewarm: AtomicBool::new(true),
                used: Mutex::new(None),
                anchor: Mutex::new(Anchor::default()),
            }
        }

        fn use_pending(&self) -> bool {
            self.used.lock().is_ok_and(|used| used.is_some())
        }

        fn active(&self) -> bool {
            self.enabled.load(Ordering::Acquire) && !self.stopping.load(Ordering::Acquire)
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
        if shared.prewarm.load(Ordering::Acquire)
            && shared.active()
            && !shared.use_pending()
        {
            let deadline = Instant::now() + shared.prewarm_delay;
            while Instant::now() < deadline && shared.active() && !shared.use_pending() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let Ok(mut anchor) = shared.anchor.lock() else {
            return;
        };
        let used = shared.used.lock().ok().and_then(|mut used| used.take());
        if !shared.active() {
            // Nothing is recorded while keep-warm is off.
            anchor.release();
            return;
        }
        let target = match used {
            Some(target) => {
                shared.prewarm.store(false, Ordering::Release);
                anchor.record(&shared.root, &target);
                target
            }
            None if shared.prewarm.swap(false, Ordering::AcqRel) => {
                match read_recent(&shared.root) {
                    Some(target) => target,
                    None => return,
                }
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
    mod process {
        use super::super::{anchor_arguments, Target};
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

        fn launch_wsl(program: Option<&Path>, target: &Target) -> io::Result<Lease> {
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
                    PREWARM_DELAY,
                ));
                let owner = Arc::clone(&shared);
                Service {
                    worker: BoundedWorker::new("wsl-keep-warm", 1, move |()| run(&owner)),
                    shared,
                }
            });
            if enabled {
                wake(service);
            }
        }

        /// Cheap enough to call on every loop turn; it wakes the worker only
        /// when the setting changes.
        pub fn set_enabled(enabled: bool) {
            if let Some(service) = SERVICE.get() {
                if service.shared.enabled.swap(enabled, Ordering::AcqRel) != enabled {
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
            wake(service);
        }

        pub fn request_shutdown() {
            if let Some(service) = SERVICE.get() {
                service.shared.stopping.store(true, Ordering::Release);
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
        use super::*;
        use std::process::Command;
        use std::sync::Arc;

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

        fn shared_at(
            root: &Path,
            enabled: bool,
            program: Program,
            launched: &Arc<Mutex<Vec<Target>>>,
        ) -> Shared {
            let log = Arc::clone(launched);
            Shared::new(
                root.to_owned(),
                enabled,
                Box::new(move |target: &Target| {
                    log.lock().unwrap().push(target.clone());
                    Lease::spawn(command(program))
                }),
                Duration::ZERO,
            )
        }

        fn fixture(
            program: Program,
        ) -> (tempfile::TempDir, Arc<Mutex<Vec<Target>>>, Shared) {
            let root = tempfile::tempdir().unwrap();
            let launched = Arc::new(Mutex::new(Vec::new()));
            let shared = shared_at(root.path(), true, program, &launched);
            (root, launched, shared)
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
        fn use_keeps_one_distribution_warm_and_warms_it_at_the_next_start() {
            let (root, launched, shared) = fixture(Program::WaitsForEof);
            // No recent use: starting launches nothing.
            run(&shared);
            assert!(idle(&shared));

            let named = Target::Named("Fixture-1.0".into());
            use_wsl(&shared, named.clone());
            use_wsl(&shared, named.clone());
            assert_eq!(warm(&shared), Some(named.clone()));
            assert_eq!(
                launched.lock().unwrap().as_slice(),
                std::slice::from_ref(&named)
            );
            assert_eq!(read_recent(root.path()), Some(named.clone()));

            // Another distribution replaces the anchor instead of adding one.
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));
            assert_eq!(launched.lock().unwrap().len(), 2);
            assert_eq!(read_recent(root.path()), Some(Target::Default));
            stop(&shared);

            let next_launches = Arc::new(Mutex::new(Vec::new()));
            let next = shared_at(root.path(), true, Program::WaitsForEof, &next_launches);
            run(&next);
            assert_eq!(warm(&next), Some(Target::Default));
            assert_eq!(*next_launches.lock().unwrap(), [Target::Default]);
            stop(&next);
        }

        #[test]
        fn turning_keep_warm_off_stops_the_anchor_and_records_nothing() {
            let (root, launched, shared) = fixture(Program::WaitsForEof);
            use_wsl(&shared, Target::Default);
            assert_eq!(warm(&shared), Some(Target::Default));

            shared.enabled.store(false, Ordering::Release);
            run(&shared);
            assert!(idle(&shared));
            std::fs::remove_file(
                root.path().join("state").join(super::super::RECORD_FILE),
            )
            .unwrap();
            use_wsl(&shared, Target::Named("Fixture".into()));
            assert!(idle(&shared));
            assert_eq!(read_recent(root.path()), None);
            assert_eq!(launched.lock().unwrap().len(), 1);

            // A disabled start neither reads the record nor launches.
            let disabled = shared_at(root.path(), false, Program::WaitsForEof, &launched);
            run(&disabled);
            assert_eq!(launched.lock().unwrap().len(), 1);
            assert!(disabled.prewarm.load(Ordering::Acquire));
        }

        #[test]
        fn an_exited_anchor_restarts_only_on_the_next_use() {
            let (_root, launched, shared) = fixture(Program::ExitsAtOnce);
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
            assert_eq!(launched.lock().unwrap().len(), 1);
            use_wsl(&shared, Target::Default);
            assert_eq!(launched.lock().unwrap().len(), 2);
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
    fn the_record_is_private_state_outside_configuration() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read_recent(root.path()), None);
        let named = Target::Named("Fixture".into());
        assert!(write_record(root.path(), &named));
        assert_eq!(read_recent(root.path()), Some(named));
        let (state, record) = record_location(root.path());
        assert_eq!(record, root.path().join("state").join(RECORD_FILE));
        private_fs::inspect_private_file(&record).unwrap();
        std::fs::write(&record, vec![b'x'; RECORD_LIMIT + 1]).unwrap();
        assert_eq!(read_recent(root.path()), None);
        assert!(!write_record(&state.join("missing"), &Target::Default));
    }
}
