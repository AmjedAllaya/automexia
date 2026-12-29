//! `automexia shell-integration doctor --wsl --startup`: time a WSL launch and
//! explain where a slow one spends its time.
//!
//! A cold WSL launch boots the distribution and, with systemd, waits up to
//! `[boot] initTimeout` for the login session of the user it starts. A warm
//! launch still runs `wsl.exe` and the person's shell startup files. The probe
//! measures each part inside the distribution and returns a bounded report;
//! Windows times the launches themselves. Nothing is changed in either place.
// Only Windows runs the check. Other hosts build and test the report.
#![cfg_attr(not(windows), allow(dead_code, reason = "only Windows starts WSL"))]

use std::fmt::Write as _;
use std::io;
use std::time::Duration;

#[cfg(windows)]
pub use process::run;

/// Sent to `/bin/sh -s` in the distribution.
const PROBE: &[u8] = include_bytes!("startup_probe.sh");
const FORMAT: &str = "amx-wsl-startup-v1";
const REPORT_LIMIT: usize = 4096;
const MAX_UNITS: usize = 5;
const MAX_LINES: usize = 5;
/// The longest duration the probe reports, in milliseconds.
const MAX_MS: u32 = 3_600_000;
/// A boot service must take at least this long to get advice of its own.
const SLOW_UNIT_MS: u32 = 1000;
/// Docker Engine's boot-time services. Docker can start on first use instead.
const DOCKER_UNITS: [&str; 2] = ["docker.service", "containerd.service"];
/// Services that hold boot until a network is "online". WSL sets the network up
/// itself, so the wait rarely has anything to wait for.
const WAIT_ONLINE_UNITS: [&str; 2] = [
    "systemd-networkd-wait-online.service",
    "NetworkManager-wait-online.service",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Bash,
    Zsh,
    Fish,
    Other,
}

impl Shell {
    fn name(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Zsh => "Zsh",
            Self::Fish => "Fish",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShellTime {
    Measured(u32),
    TimedOut,
    Unavailable,
}

/// One slow line of shell startup: where it is and the command it ran.
#[derive(Debug, PartialEq, Eq)]
struct SlowLine {
    ms: u32,
    location: String,
    command: String,
}

/// The guest half of the check, parsed from the probe's bounded output.
#[derive(Debug, PartialEq, Eq)]
pub struct StartupReport {
    distro: String,
    systemd: bool,
    boot_ms: Option<u32>,
    session_ms: Option<u32>,
    init_timeout_ms: u32,
    units: Vec<(u32, String)>,
    path_total: u32,
    path_windows: u32,
    path_miss_ms: Option<u32>,
    appends_windows_path: bool,
    shell: Shell,
    shell_time: ShellTime,
    lines: Vec<SlowLine>,
}

/// The host half: how long `wsl.exe` took to run a command in the distribution.
#[derive(Clone, Copy, Debug)]
pub struct Launch {
    /// Whether the distribution was running before the check, when Windows said.
    pub was_running: Option<bool>,
    pub first: Duration,
    pub second: Duration,
}

fn invalid_report() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "WSL returned an invalid startup report.",
    )
}

fn milliseconds(text: &str) -> io::Result<u32> {
    if text.is_empty()
        || text.len() > 7
        || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid_report());
    }
    text.parse::<u32>()
        .ok()
        .filter(|ms| *ms <= MAX_MS)
        .ok_or_else(invalid_report)
}

fn optional_milliseconds(text: &str) -> io::Result<Option<u32>> {
    if text == "-" {
        Ok(None)
    } else {
        milliseconds(text).map(Some)
    }
}

fn count(text: &str) -> io::Result<u32> {
    if text.is_empty()
        || text.len() > 4
        || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid_report());
    }
    text.parse().map_err(|_| invalid_report())
}

fn valid_unit(name: &str) -> bool {
    const KINDS: [&str; 6] =
        [".service", ".socket", ".mount", ".swap", ".timer", ".path"];
    name.len() <= 128
        && KINDS
            .iter()
            .any(|kind| name.len() > kind.len() && name.ends_with(kind))
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'@' | b'.' | b'_' | b':' | b'-')
        })
}

/// The probe keeps these characters only. Anything else means it was altered.
fn valid_trace_text(text: &str, limit: usize) -> bool {
    !text.is_empty()
        && text.len() <= limit
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'.' | b'_' | b'/' | b'+' | b':' | b'=' | b'@' | b'~' | b'-'
                )
        })
}

/// A command as the probe reports it: one word, or a prefix such as `command`
/// and the word after it. Any other second word would be an argument.
fn valid_command(text: &str) -> bool {
    const PREFIXES: [&str; 5] = ["command", "builtin", "exec", "eval", "sudo"];
    match text.split_once(' ') {
        None => valid_trace_text(text, 32),
        Some((prefix, word)) => PREFIXES.contains(&prefix) && valid_trace_text(word, 32),
    }
}

/// The values of the next line, which must be `key` followed by `values` fields.
fn take<'a>(
    lines: &mut impl Iterator<Item = Vec<&'a str>>,
    key: &str,
    values: usize,
) -> io::Result<Vec<&'a str>> {
    match lines.next() {
        Some(line) if line.len() == values + 1 && line[0] == key => {
            Ok(line[1..].to_vec())
        }
        _ => Err(invalid_report()),
    }
}

/// The single value of the next line, which must be `key` and one field.
fn take_one<'a>(
    lines: &mut impl Iterator<Item = Vec<&'a str>>,
    key: &str,
) -> io::Result<&'a str> {
    take(lines, key, 1).map(|values| values[0])
}

impl StartupReport {
    pub fn from_probe(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > REPORT_LIMIT {
            return Err(invalid_report());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| invalid_report())?;
        let body = text.strip_suffix('\n').ok_or_else(invalid_report)?;
        let mut lines = body
            .split('\n')
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .peekable();
        take(&mut lines, FORMAT, 0)?;
        let distro = take_one(&mut lines, "distro")?.to_owned();
        if !super::valid_distribution_name(&distro) {
            return Err(invalid_report());
        }
        let systemd = match take_one(&mut lines, "systemd")? {
            "yes" => true,
            "no" => false,
            _ => return Err(invalid_report()),
        };
        let boot_ms = optional_milliseconds(take_one(&mut lines, "boot-ms")?)?;
        let session_ms = optional_milliseconds(take_one(&mut lines, "session-ms")?)?;
        let init_timeout_ms = milliseconds(take_one(&mut lines, "init-timeout-ms")?)?;
        if !systemd && (boot_ms.is_some() || session_ms.is_some()) {
            return Err(invalid_report());
        }

        let mut units = Vec::new();
        while lines.peek().is_some_and(|line| line[0] == "unit") {
            let line = take(&mut lines, "unit", 2)?;
            if units.len() == MAX_UNITS || !valid_unit(line[1]) || !systemd {
                return Err(invalid_report());
            }
            units.push((milliseconds(line[0])?, line[1].to_owned()));
        }
        let path = take(&mut lines, "path", 2)?;
        let (path_total, path_windows) = (count(path[0])?, count(path[1])?);
        if path_windows > path_total {
            return Err(invalid_report());
        }
        let path_miss_ms = optional_milliseconds(take_one(&mut lines, "path-miss-ms")?)?;
        let appends_windows_path = match take_one(&mut lines, "append-windows-path")? {
            "yes" => true,
            "no" => false,
            _ => return Err(invalid_report()),
        };
        let shell = match take_one(&mut lines, "shell")? {
            "bash" => Shell::Bash,
            "zsh" => Shell::Zsh,
            "fish" => Shell::Fish,
            "other" => Shell::Other,
            _ => return Err(invalid_report()),
        };
        let shell_time = match take_one(&mut lines, "shell-ms")? {
            "-" => ShellTime::Unavailable,
            "timeout" => ShellTime::TimedOut,
            ms => ShellTime::Measured(milliseconds(ms)?),
        };
        if shell == Shell::Other && shell_time != ShellTime::Unavailable {
            return Err(invalid_report());
        }
        let rest = lines;
        let mut slow = Vec::new();
        let mut end = false;
        for line in rest {
            match line.as_slice() {
                ["line", ms, location, command]
                    if !end
                        && shell == Shell::Bash
                        && matches!(shell_time, ShellTime::Measured(_))
                        && slow.len() < MAX_LINES
                        && valid_trace_text(location, 160)
                        && valid_command(command) =>
                {
                    slow.push(SlowLine {
                        ms: milliseconds(ms)?,
                        location: (*location).to_owned(),
                        command: (*command).to_owned(),
                    });
                }
                ["end"] if !end => end = true,
                _ => return Err(invalid_report()),
            }
        }
        if !end {
            return Err(invalid_report());
        }
        Ok(Self {
            distro,
            systemd,
            boot_ms,
            session_ms,
            init_timeout_ms,
            units,
            path_total,
            path_windows,
            path_miss_ms,
            appends_windows_path,
            shell,
            shell_time,
            lines: slow,
        })
    }

    pub fn distro(&self) -> &str {
        &self.distro
    }

    /// The report a person reads. `keep_warm` is the `[wsl] keep-warm` setting.
    pub fn render(&self, launch: Option<Launch>, keep_warm: bool) -> String {
        let mut out = format!(
            "WSL startup check: {} ({})\n",
            self.distro,
            self.shell.name()
        );
        let mut advice: Vec<String> = Vec::new();

        if let Some(launch) = launch {
            let (first, second) = (duration(launch.first), duration(launch.second));
            let _ = match launch.was_running {
                Some(false) => writeln!(
                    out,
                    "\nLaunch\n  WSL wasn't running, so starting it took {first}. Once it runs, a launch takes {second}."
                ),
                Some(true) => writeln!(
                    out,
                    "\nLaunch\n  WSL was already running. A launch takes {second}."
                ),
                None => writeln!(
                    out,
                    "\nLaunch\n  The first launch took {first} and the next one {second}."
                ),
            };
            if launch.second >= Duration::from_secs(1) {
                advice.push(format!(
                    "Even with WSL running, wsl.exe takes {second} to start a command. That time is spent in Windows before your distribution runs anything."
                ));
            }
        }

        out.push_str("\nsystemd\n");
        if !self.systemd {
            out.push_str("  systemd is off in this distribution, so WSL doesn't wait for services.\n");
        } else {
            let timeout = ms(self.init_timeout_ms);
            let wait = if self.init_timeout_ms == 0 {
                "WSL doesn't wait for your login session (initTimeout is 0).".to_owned()
            } else {
                format!("WSL waits up to {timeout} for your login session before it opens your shell.")
            };
            match (self.boot_ms, self.session_ms) {
                (Some(boot), Some(session)) => {
                    let _ = writeln!(
                        out,
                        "  Boot finished in {}, and your login session was ready after {}. {wait}",
                        ms(boot),
                        ms(session)
                    );
                }
                (Some(boot), None) => {
                    let _ = writeln!(out, "  Boot finished in {}. {wait}", ms(boot));
                }
                (None, _) => out.push_str(
                    "  systemd hasn't finished starting services yet, so boot times aren't available. Run the check again in a minute.\n",
                ),
            }
            if !self.units.is_empty() {
                let units = self
                    .units
                    .iter()
                    .map(|(time, unit)| format!("{unit} {}", ms(*time)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(out, "  Slowest services: {units}.");
            }
            let wait = self.session_ms.or(self.boot_ms).unwrap_or(0);
            if wait >= 2000 {
                advice.push(
                    "A cold start waits for systemd. Disabling services you don't need at every boot, for example with `sudo systemctl disable <service>`, shortens it.".to_owned(),
                );
                advice.extend(slow_unit_advice(&self.units));
            }
            if self.init_timeout_ms > 0
                && self
                    .session_ms
                    .is_some_and(|session| session > self.init_timeout_ms)
            {
                advice.push(format!(
                    "Your login session takes longer than WSL waits for it ({timeout}, set by initTimeout under [boot] in /etc/wsl.conf), so some services may not be ready when your shell opens."
                ));
            }
        }

        let shell = self.shell.name();
        out.push_str("\nShell\n");
        match self.shell_time {
            ShellTime::Measured(time) => {
                let _ = writeln!(out, "  {shell} starts in {}.", ms(time));
                if !self.lines.is_empty() {
                    let lines = self
                        .lines
                        .iter()
                        .map(|line| {
                            format!(
                                "{} {} ({})",
                                line.location,
                                line.command,
                                ms(line.ms)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let _ = writeln!(out, "  Slowest startup lines: {lines}.");
                }
                if time >= 300 {
                    advice.push(format!(
                        "Your shell startup files take {}. Commands that run on every start, such as version-manager setup, are the usual cause{}.",
                        ms(time),
                        if self.lines.is_empty() { "" } else { "; the slowest lines are listed above" }
                    ));
                }
            }
            ShellTime::TimedOut => {
                let _ = writeln!(out, "  {shell} didn't finish starting within 20 s.");
                advice.push(
                    "Your shell startup files may wait for input or a network service. Check them for commands that can block.".to_owned(),
                );
            }
            ShellTime::Unavailable if self.shell == Shell::Other => {
                out.push_str("  The check times Bash, Zsh and Fish startup only.\n");
            }
            ShellTime::Unavailable => {
                out.push_str("  Shell startup couldn't be timed in this distribution.\n");
            }
        }

        out.push_str("\nWindows PATH\n");
        if !self.appends_windows_path {
            out.push_str(
                "  Windows folders aren't added to PATH (appendWindowsPath=false).\n",
            );
        } else {
            let _ = write!(
                out,
                "  {} of {} PATH folders are Windows folders.",
                self.path_windows, self.path_total
            );
            if let Some(miss) = self.path_miss_ms {
                let _ = write!(
                    out,
                    " Looking up a command that isn't installed takes {}.",
                    ms(miss)
                );
                if miss >= 20 && self.path_windows > 0 {
                    advice.push(format!(
                        "Each command that isn't found in Linux is also looked for in the Windows folders, which takes {}. If you don't start Windows programs by name from this distribution, add appendWindowsPath = false under [interop] in /etc/wsl.conf.",
                        ms(miss)
                    ));
                }
            }
            out.push('\n');
        }

        out.push_str("\nKeep-warm\n");
        out.push_str(if keep_warm {
            "  Automexia starts WSL in the background as soon as it opens, and the installed version also when you sign in to Windows. WSL then keeps running after Automexia closes, until you sign out or run `wsl --shutdown`, so `wsl` skips this start. Set keep-warm = false under [wsl] to turn this off.\n"
        } else {
            "  Keep-warm is off (keep-warm = false under [wsl]), so each `wsl` after WSL has stopped waits for this whole start.\n"
        });

        out.push_str("\nWhat would help most\n");
        if advice.is_empty() {
            out.push_str("  Nothing in this check is slowing WSL down.\n");
        } else {
            for item in advice {
                let _ = writeln!(out, "  - {item}");
            }
        }
        out.truncate(out.trim_end().len());
        out
    }
}

/// Advice for the few services that commonly dominate a WSL boot. It only
/// names the change a person can make; Automexia never edits a distribution's
/// services, and a service it doesn't know gets the general advice alone.
fn slow_unit_advice(units: &[(u32, String)]) -> Vec<String> {
    let slow = |names: &[&str]| {
        units
            .iter()
            .find(|(time, unit)| *time >= SLOW_UNIT_MS && names.contains(&unit.as_str()))
    };
    let mut advice = Vec::new();
    if slow(&DOCKER_UNITS).is_some() {
        advice.push(
            "Docker starts at every boot. `sudo systemctl disable docker.service containerd.service` keeps `docker.socket`, which starts Docker the first time a client connects. Containers with a restart policy then start only after Docker does.".to_owned(),
        );
    }
    if let Some((_, unit)) = slow(&WAIT_ONLINE_UNITS) {
        advice.push(format!(
            "{unit} holds boot until a network is online, but WSL sets up the network before your distribution starts. `sudo systemctl disable {unit}` skips that wait."
        ));
    }
    advice
}

fn ms(value: u32) -> String {
    if value < 1000 {
        format!("{value} ms")
    } else {
        format!("{}.{} s", value / 1000, (value % 1000) / 100)
    }
}

fn duration(value: Duration) -> String {
    ms(u32::try_from(value.as_millis())
        .unwrap_or(u32::MAX)
        .min(MAX_MS))
}

#[cfg(windows)]
mod process {
    use super::{Launch, StartupReport, PROBE};
    use crate::automexia::cli_process::{self, Cancellation, Limits};
    use std::io::{self, Seek, Write};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn target(command: &mut Command, distro: Option<&str>) {
        if let Some(distro) = distro {
            command.args(["--distribution", distro]);
        }
    }

    /// Distributions Windows reports as running, or None when it can't say.
    fn running(program: &Path, cancelled: impl Fn() -> bool) -> Option<Vec<String>> {
        let mut command = Command::new(program);
        command.args(["--list", "--running", "--quiet"]);
        let output = cli_process::capture_background(
            command,
            Limits {
                timeout: Duration::from_secs(5),
                stdout: 65536,
                stderr: 4096,
            },
            cancelled,
        )
        .ok()?;
        if !output.status.success() {
            return None;
        }
        let inventory = super::super::decode_inventory(&output.stdout).ok()?;
        Some(
            inventory
                .trim_start_matches('\u{feff}')
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    fn time_launch(
        program: &Path,
        distro: Option<&str>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Duration> {
        let mut command = Command::new(program);
        target(&mut command, distro);
        command.args(["--cd", "/", "--exec", "/bin/true"]);
        let started = Instant::now();
        let output = cli_process::capture_background(
            command,
            Limits {
                timeout: Duration::from_secs(120),
                stdout: 4096,
                stderr: 4096,
            },
            cancelled,
        )?;
        let elapsed = started.elapsed();
        if !output.status.success() {
            return Err(io::Error::other(
                "WSL could not start the distribution. Confirm it is installed.",
            ));
        }
        Ok(elapsed)
    }

    fn probe(
        program: &Path,
        distro: Option<&str>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Vec<u8>> {
        let mut command = Command::new(program);
        target(&mut command, distro);
        command.args(["--cd", "/", "--exec", "/bin/sh", "-s"]);
        let mut input = tempfile::tempfile()?;
        input.write_all(PROBE)?;
        input.rewind()?;
        // Two timed shell starts and one traced one, each bounded at 20 s.
        let output = cli_process::capture_background_with_input_file(
            command,
            input,
            Limits {
                timeout: Duration::from_secs(90),
                stdout: super::REPORT_LIMIT,
                stderr: 16384,
            },
            cancelled,
        )?;
        if !output.status.success() {
            return Err(io::Error::other(
                "WSL could not run the startup check. Confirm the distribution is available.",
            ));
        }
        Ok(output.stdout)
    }

    /// Time a launch of the selected or default distribution and print where
    /// its startup time goes.
    pub fn run(program: Option<PathBuf>, distro: Option<&str>) -> io::Result<()> {
        let program = program.ok_or_else(|| {
            io::Error::other("The Windows WSL launcher is unavailable.")
        })?;
        if distro.is_some_and(|name| !super::super::valid_distribution_name(name)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid WSL distribution name.",
            ));
        }
        let cancellation = Cancellation::install()?;
        let cancelled = || cancellation.cancelled();
        println!(
            "Timing WSL startup. This starts WSL if needed and runs your login shell up to three times."
        );
        let running = running(&program, cancelled);
        let first = time_launch(&program, distro, cancelled)?;
        let second = time_launch(&program, distro, cancelled)?;
        let report = StartupReport::from_probe(&probe(&program, distro, cancelled)?)?;
        if distro.is_some_and(|expected| !report.distro().eq_ignore_ascii_case(expected))
        {
            return Err(super::invalid_report());
        }
        let was_running = running.map(|names| {
            names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(report.distro()))
        });
        // Automexia falls back to defaults, where keep-warm is on, when its
        // configuration cannot be read.
        let keep_warm = rio_backend::config::Config::try_load_settings()
            .ok()
            .is_none_or(|config| config.wsl.keep_warm);
        println!(
            "\n{}",
            report.render(
                Some(Launch {
                    was_running,
                    first,
                    second,
                }),
                keep_warm,
            )
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLD: &str = "amx-wsl-startup-v1\n\
        distro\tUbuntu-24.04\n\
        systemd\tyes\n\
        boot-ms\t7030\n\
        session-ms\t12419\n\
        init-timeout-ms\t10000\n\
        unit\t3267\tdocker.service\n\
        unit\t2269\tcontainerd.service\n\
        path\t26\t17\n\
        path-miss-ms\t64\n\
        append-windows-path\tyes\n\
        shell\tbash\n\
        shell-ms\t921\n\
        line\t323\t~/.bashrc:122\tpyenv\n\
        line\t303\t~/.bashrc:130\tcommand pyenv\n\
        end\n";

    const QUIET: &str = "amx-wsl-startup-v1\n\
        distro\tFixture\n\
        systemd\tno\n\
        boot-ms\t-\n\
        session-ms\t-\n\
        init-timeout-ms\t10000\n\
        path\t6\t0\n\
        path-miss-ms\t0\n\
        append-windows-path\tno\n\
        shell\tzsh\n\
        shell-ms\t84\n\
        end\n";

    #[test]
    fn a_complete_report_is_read_exactly() {
        let report = StartupReport::from_probe(COLD.as_bytes()).unwrap();
        assert_eq!(report.distro(), "Ubuntu-24.04");
        assert!(report.systemd);
        assert_eq!(
            (report.boot_ms, report.session_ms),
            (Some(7030), Some(12419))
        );
        assert_eq!(report.init_timeout_ms, 10000);
        assert_eq!(
            report.units,
            [
                (3267, "docker.service".to_owned()),
                (2269, "containerd.service".to_owned())
            ]
        );
        assert_eq!((report.path_total, report.path_windows), (26, 17));
        assert_eq!(report.path_miss_ms, Some(64));
        assert!(report.appends_windows_path);
        assert_eq!(report.shell, Shell::Bash);
        assert_eq!(report.shell_time, ShellTime::Measured(921));
        assert_eq!(
            report.lines,
            [
                SlowLine {
                    ms: 323,
                    location: "~/.bashrc:122".into(),
                    command: "pyenv".into()
                },
                SlowLine {
                    ms: 303,
                    location: "~/.bashrc:130".into(),
                    command: "command pyenv".into()
                },
            ]
        );

        let quiet = StartupReport::from_probe(QUIET.as_bytes()).unwrap();
        assert!(!quiet.systemd && quiet.units.is_empty() && quiet.lines.is_empty());
        assert_eq!(quiet.shell_time, ShellTime::Measured(84));
    }

    #[test]
    fn altered_or_unbounded_reports_are_rejected() {
        let replace = |from: &str, to: &str| {
            assert!(COLD.contains(from), "{from}");
            COLD.replacen(from, to, 1)
        };
        let unit = "unit\t1\tfixture.service\n";
        let line = "line\t5\t~/.bashrc:1\tfixture\n";
        let cases = [
            COLD.replacen("amx-wsl-startup-v1", "amx-wsl-startup-v2", 1),
            COLD.trim_end().to_owned(),
            replace("end\n", ""),
            replace("end\n", "end\nend\n"),
            replace("distro\tUbuntu-24.04", "distro\t-bad"),
            replace("distro\tUbuntu-24.04", "distro\t"),
            replace("systemd\tyes", "systemd\ttrue"),
            replace("boot-ms\t7030", "boot-ms\t3600001"),
            replace("boot-ms\t7030", "boot-ms\t-1"),
            replace("session-ms\t12419", "session-ms\t12419\textra"),
            replace("unit\t3267\tdocker.service", "unit\t3267\tsda.device"),
            replace("unit\t3267\tdocker.service", "unit\t3267\tdocker service"),
            replace(
                "unit\t3267\tdocker.service",
                "unit\t3267\t\u{1b}[31m.service",
            ),
            replace("unit\t2269\tcontainerd.service\n", &unit.repeat(5)),
            replace("path\t26\t17", "path\t17\t26"),
            replace("path\t26\t17", "path\t26"),
            replace("append-windows-path\tyes", "append-windows-path\ttrue"),
            replace("shell\tbash", "shell\tksh"),
            replace("shell-ms\t921", "shell-ms\tslow"),
            replace(
                "line\t323\t~/.bashrc:122\tpyenv",
                "line\t323\t~/.bashrc:122\tpyenv --secret",
            ),
            replace(
                "line\t323\t~/.bashrc:122\tpyenv",
                "line\t323\t~/.bashrc:122\ta b c",
            ),
            replace(
                "line\t303\t~/.bashrc:130\tcommand pyenv",
                "line\t303\t~/.bashrc:130\tcommand pyenv init",
            ),
            replace(
                "line\t303\t~/.bashrc:130\tcommand pyenv",
                "line\t303\t~/.bashrc:130\tcommand ",
            ),
            replace(
                "line\t323\t~/.bashrc:122\tpyenv",
                "line\t323\t~/.bash rc:122\tpyenv",
            ),
            replace("line\t323\t~/.bashrc:122\tpyenv", "line\t323\t\tpyenv"),
            replace("line\t303\t~/.bashrc:130\tcommand pyenv\n", &line.repeat(5)),
            replace("end\n", "end\nline\t5\t~/.bashrc:1\tfixture\n"),
            replace("shell\tbash", "shell\tzsh"),
            replace("shell\tbash\nshell-ms\t921", "shell\tother\nshell-ms\t921"),
            format!("{COLD}{}", "x".repeat(REPORT_LIMIT)),
        ];
        for case in cases {
            assert!(
                StartupReport::from_probe(case.as_bytes()).is_err(),
                "{case}"
            );
        }
        let systemd_off = QUIET.replacen("boot-ms\t-", "boot-ms\t5", 1);
        assert!(StartupReport::from_probe(systemd_off.as_bytes()).is_err());
        let units_without_systemd = QUIET.replacen(
            "init-timeout-ms\t10000\n",
            "init-timeout-ms\t10000\nunit\t5\ta.service\n",
            1,
        );
        assert!(StartupReport::from_probe(units_without_systemd.as_bytes()).is_err());
    }

    #[test]
    fn a_slow_start_names_each_cause_and_what_helps() {
        let report = StartupReport::from_probe(COLD.as_bytes()).unwrap();
        let text = report.render(
            Some(Launch {
                was_running: Some(false),
                first: Duration::from_millis(14_250),
                second: Duration::from_millis(310),
            }),
            true,
        );
        for expected in [
            "WSL startup check: Ubuntu-24.04 (Bash)",
            "WSL wasn't running, so starting it took 14.2 s. Once it runs, a launch takes 310 ms.",
            "Boot finished in 7.0 s, and your login session was ready after 12.4 s. WSL waits up to 10.0 s for your login session before it opens your shell.",
            "Slowest services: docker.service 3.2 s, containerd.service 2.2 s.",
            "Bash starts in 921 ms.",
            "Slowest startup lines: ~/.bashrc:122 pyenv (323 ms), ~/.bashrc:130 command pyenv (303 ms).",
            "17 of 26 PATH folders are Windows folders. Looking up a command that isn't installed takes 64 ms.",
            "WSL then keeps running after Automexia closes",
            "- A cold start waits for systemd.",
            "- Docker starts at every boot. `sudo systemctl disable docker.service containerd.service` keeps `docker.socket`",
            "takes longer than WSL waits for it (10.0 s, set by initTimeout under [boot] in /etc/wsl.conf)",
            "- Your shell startup files take 921 ms.",
            "add appendWindowsPath = false under [interop] in /etc/wsl.conf",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in\n{text}");
        }
        assert!(!text.contains("Even with WSL running"), "{text}");
        assert!(!text.ends_with('\n'));
    }

    #[test]
    fn a_slow_network_wait_is_named_with_the_unit_that_causes_it() {
        let waiting = COLD.replacen(
            "unit\t3267\tdocker.service\nunit\t2269\tcontainerd.service\n",
            "unit\t21000\tsystemd-networkd-wait-online.service\nunit\t1500\tNetworkManager-wait-online.service\n",
            1,
        );
        let text = StartupReport::from_probe(waiting.as_bytes())
            .unwrap()
            .render(None, true);

        assert!(
            text.contains(
                "- systemd-networkd-wait-online.service holds boot until a network is online"
            ),
            "{text}"
        );
        assert!(
            text.contains("`sudo systemctl disable systemd-networkd-wait-online.service` skips that wait."),
            "{text}"
        );
        assert_eq!(
            text.matches("holds boot until a network is online").count(),
            1,
            "{text}"
        );
        assert!(!text.contains("Docker starts at every boot"), "{text}");
    }

    #[test]
    fn services_that_are_quick_or_unknown_get_only_the_general_advice() {
        let quick = COLD
            .replacen("unit\t3267\tdocker.service", "unit\t999\tdocker.service", 1)
            .replacen(
                "unit\t2269\tcontainerd.service",
                "unit\t400\tcontainerd.service",
                1,
            );
        let unknown = COLD.replacen(
            "unit\t3267\tdocker.service\nunit\t2269\tcontainerd.service\n",
            "unit\t5000\tsnapd.service\n",
            1,
        );

        for probe in [quick, unknown] {
            let text = StartupReport::from_probe(probe.as_bytes())
                .unwrap()
                .render(None, true);
            assert!(text.contains("- A cold start waits for systemd."), "{text}");
            assert!(!text.contains("Docker starts at every boot"), "{text}");
            assert!(
                !text.contains("holds boot until a network is online"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_fast_boot_names_no_service_even_when_one_is_known() {
        let fast_boot = COLD.replacen("boot-ms\t7030", "boot-ms\t900", 1).replacen(
            "session-ms\t12419",
            "session-ms\t1200",
            1,
        );
        let text = StartupReport::from_probe(fast_boot.as_bytes())
            .unwrap()
            .render(None, true);

        assert!(!text.contains("A cold start waits for systemd."), "{text}");
        assert!(!text.contains("Docker starts at every boot"), "{text}");
    }

    #[test]
    fn a_fast_start_reports_nothing_to_fix() {
        let report = StartupReport::from_probe(QUIET.as_bytes()).unwrap();
        let text = report.render(
            Some(Launch {
                was_running: Some(true),
                first: Duration::from_millis(290),
                second: Duration::from_millis(280),
            }),
            false,
        );
        for expected in [
            "WSL startup check: Fixture (Zsh)",
            "WSL was already running. A launch takes 280 ms.",
            "systemd is off in this distribution",
            "Zsh starts in 84 ms.",
            "Windows folders aren't added to PATH (appendWindowsPath=false).",
            "Keep-warm is off (keep-warm = false under [wsl])",
            "Nothing in this check is slowing WSL down.",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in\n{text}");
        }

        let slow_windows = report.render(
            Some(Launch {
                was_running: None,
                first: Duration::from_millis(1400),
                second: Duration::from_millis(1200),
            }),
            false,
        );
        assert!(
            slow_windows.contains("The first launch took 1.4 s and the next one 1.2 s.")
        );
        assert!(slow_windows.contains("Even with WSL running, wsl.exe takes 1.2 s"));
    }

    #[test]
    fn unfinished_boots_and_untimed_shells_say_so() {
        let booting = COLD
            .replacen("boot-ms\t7030", "boot-ms\t-", 1)
            .replacen("session-ms\t12419", "session-ms\t-", 1)
            .replacen("unit\t3267\tdocker.service\nunit\t2269\tcontainerd.service\n", "", 1)
            .replacen("shell-ms\t921\nline\t323\t~/.bashrc:122\tpyenv\nline\t303\t~/.bashrc:130\tcommand pyenv\n", "shell-ms\ttimeout\n", 1);
        let text = StartupReport::from_probe(booting.as_bytes())
            .unwrap()
            .render(None, false);
        assert!(
            text.contains("systemd hasn't finished starting services yet"),
            "{text}"
        );
        assert!(
            text.contains("Bash didn't finish starting within 20 s."),
            "{text}"
        );
        assert!(!text.contains("\nLaunch\n"), "{text}");

        let lines_after_timeout = booting.replacen(
            "shell-ms\ttimeout\n",
            "shell-ms\ttimeout\nline\t5\t~/.bashrc:1\tx\n",
            1,
        );
        assert!(StartupReport::from_probe(lines_after_timeout.as_bytes()).is_err());

        let no_wait = COLD.replacen("init-timeout-ms\t10000", "init-timeout-ms\t0", 1);
        let text = StartupReport::from_probe(no_wait.as_bytes())
            .unwrap()
            .render(None, false);
        assert!(
            text.contains("WSL doesn't wait for your login session (initTimeout is 0)."),
            "{text}"
        );
        assert!(!text.contains("takes longer than WSL waits"), "{text}");
    }

    /// The shipped probe, run by this host's `sh` against fixture files, writes
    /// exactly what the parser accepts, finds the slow startup lines, and never
    /// shows a line's arguments or a value after "=".
    #[cfg(target_os = "linux")]
    #[test]
    fn the_probe_reports_a_fixture_distribution() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let home = tempfile::tempdir().unwrap();
        let drives = home.path().join("drives");
        std::fs::create_dir_all(drives.join("c/Windows")).unwrap();
        std::fs::write(home.path().join(".bash_profile"), ". \"$HOME/.bashrc\"\n")
            .unwrap();
        std::fs::write(
            home.path().join(".bashrc"),
            "FIXTURE_TOKEN=fixture-secret sleep 0.15\nsh -c 'sleep 0.4' fixture-secret\n",
        )
        .unwrap();
        let path = format!(
            "{}:{}:/usr/bin:/bin",
            drives.join("c/Windows").display(),
            drives.join("c").display()
        );
        let bash = ["/usr/bin/bash", "/bin/bash"]
            .into_iter()
            .find(|candidate| std::path::Path::new(candidate).is_file())
            .expect("the Linux test host has Bash");
        for (shell, append) in [("/bin/sh", "false"), (bash, "true")] {
            let conf = home.path().join("wsl.conf");
            let settings = format!(
                "[boot]\nsystemd = true\ninitTimeout = 4000 # shorter\n\n\
                 [interop]\nappendWindowsPath = {append}\n\n\
                 [automount]\nroot = \"{}/\"\n",
                drives.display()
            );
            std::fs::write(&conf, settings).unwrap();
            let probe = std::str::from_utf8(PROBE)
                .unwrap()
                .replace("/etc/wsl.conf", &conf.display().to_string());
            let mut child = Command::new("/bin/sh")
                .arg("-s")
                .env_clear()
                .env("HOME", home.path())
                .env("SHELL", shell)
                .env("PATH", &path)
                .env("WSL_DISTRO_NAME", "Fixture")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(probe.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            assert!(!text.contains("fixture-secret"), "{text}");
            assert!(!text.contains(&*home.path().to_string_lossy()), "{text}");
            let report = StartupReport::from_probe(&output.stdout)
                .unwrap_or_else(|error| panic!("{error}: {text}"));
            assert_eq!(report.distro(), "Fixture");
            assert_eq!(report.init_timeout_ms, 4000);
            assert_eq!((report.path_total, report.path_windows), (4, 2));
            assert_eq!(report.appends_windows_path, append == "true");
            assert!(report.path_miss_ms.is_some(), "{text}");
            if shell == "/bin/sh" {
                assert_eq!(report.shell, Shell::Other);
                assert_eq!(report.shell_time, ShellTime::Unavailable);
                assert!(report.lines.is_empty(), "{text}");
                continue;
            }
            assert_eq!(report.shell, Shell::Bash);
            assert!(
                matches!(report.shell_time, ShellTime::Measured(time) if time >= 500),
                "{text}"
            );
            let line = |location: &str, command: &str| {
                report
                    .lines
                    .iter()
                    .find(|line| line.location == location && line.command == command)
                    .map(|line| line.ms)
            };
            let slowest = report.lines.first().unwrap_or_else(|| panic!("{text}"));
            assert_eq!(
                (slowest.location.as_str(), slowest.command.as_str()),
                ("~/.bashrc:2", "sh"),
                "{text}"
            );
            assert!(slowest.ms >= 350, "{text}");
            // Bash traces "NAME=value command" as one line or as two.
            let first = line("~/.bashrc:1", "sleep")
                .or_else(|| line("~/.bashrc:1", "FIXTURE_TOKEN="));
            assert!(first.is_some_and(|ms| ms >= 100), "{text}");
        }
    }

    #[test]
    fn durations_round_down_to_readable_units() {
        assert_eq!(ms(0), "0 ms");
        assert_eq!(ms(999), "999 ms");
        assert_eq!(ms(1000), "1.0 s");
        assert_eq!(ms(14_299), "14.2 s");
        assert_eq!(duration(Duration::from_secs(u64::MAX)), "3600.0 s");
    }
}
