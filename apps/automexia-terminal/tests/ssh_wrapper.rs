//! The explicit SSH command is independent of the managed connection broker.
use automexia_terminal::{
    automexia::ssh_wrapper::{Integration, Shell},
    cli::{Cli, CliCommand},
};
use clap::Parser;
use std::ffi::OsString;

#[test]
fn explicit_ssh_preserves_all_arguments_after_the_separator() {
    let arguments = ["-p", "2222", "fixture", "printf '%s' '$HOME; spaces'"];
    for name in ["+ssh", "ssh"] {
        let parsed =
            Cli::try_parse_from(["automexia", name, "--"].into_iter().chain(arguments))
                .unwrap();
        let Some(CliCommand::Ssh(command)) = parsed.command else {
            panic!("explicit SSH command was not routed");
        };
        assert_eq!(command.arguments, arguments.map(OsString::from));
        assert_eq!(command.integration, Integration::Auto);
        assert_eq!(command.shell, Shell::Auto);
        assert!(!format!("{command:?}").contains("fixture"));
        assert!(!format!("{command:?}").contains("HOME"));
    }
}

#[test]
fn explicit_ssh_shell_and_mode_are_separate_from_native_options() {
    for shell in ["auto", "bash", "zsh", "fish", "powershell", "pwsh"] {
        for integration in ["auto", "off", "required", "terminal"] {
            let parsed = Cli::try_parse_from([
                "automexia",
                "+ssh",
                "--shell",
                shell,
                "--integration",
                integration,
                "--",
                "-o",
                "RemoteCommand=echo native",
                "fixture",
            ])
            .unwrap();
            let Some(CliCommand::Ssh(command)) = parsed.command else {
                panic!("explicit SSH command was not routed");
            };
            assert_eq!(command.arguments.len(), 3);
            assert_eq!(command.arguments[1], "RemoteCommand=echo native");
        }
    }
}

#[test]
fn explicit_ssh_unknown_wrapper_options_are_not_silently_forwarded() {
    for option in [
        "--exec",
        "--force",
        "--enable-managed",
        "--no-host-key-check",
    ] {
        assert!(
            Cli::try_parse_from(["automexia", "+ssh", option, "--", "fixture"]).is_err()
        );
    }
}

#[test]
fn explicit_ssh_helper_upload_is_a_private_wrapper_option() {
    let parsed = Cli::try_parse_from([
        "automexia",
        "+ssh",
        "--shell",
        "bash",
        "--helper-upload",
        "private helper fixture",
        "--",
        "-p",
        "2222",
        "fixture",
    ])
    .unwrap();
    let Some(CliCommand::Ssh(command)) = parsed.command else {
        panic!("missing SSH command")
    };
    assert!(!format!("{command:?}").contains("private helper fixture"));
    assert_eq!(
        command.helper_upload.unwrap().as_os_str(),
        "private helper fixture"
    );
    assert_eq!(
        command.arguments,
        ["-p", "2222", "fixture"].map(OsString::from)
    );
}

#[test]
fn explicit_ssh_helper_upload_never_downgrades_invalid_requests_to_native() {
    for arguments in [
        vec!["--helper-upload", "private-fixture", "--", "fixture"],
        vec![
            "--shell",
            "bash",
            "--integration",
            "off",
            "--helper-upload",
            "private-fixture",
            "--",
            "fixture",
        ],
        vec![
            "--shell",
            "bash",
            "--helper-upload",
            "private-fixture",
            "--",
            "fixture",
            "native-command",
        ],
    ] {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .arg("+ssh")
            .args(arguments)
            .env("PATH", "")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("private-fixture"));
    }
}

#[test]
fn explicit_ssh_fish_helper_upload_is_rejected_before_any_ssh_or_file_read() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args([
            "+ssh",
            "--shell",
            "fish",
            "--force-tty",
            "--helper-upload",
            "private-missing-helper",
            "--",
            "fixture",
        ])
        .env("PATH", "")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("Fish helper upload is unavailable"));
    assert!(diagnostic.contains("ordinary Fish shell integration"));
    assert!(!diagnostic.contains("private-missing-helper"));
    assert!(!diagnostic.contains("terminal_scope_v1="));
}

#[cfg(unix)]
#[test]
fn explicit_ssh_keeps_non_unicode_native_arguments() {
    use std::os::unix::ffi::OsStringExt;
    let raw = OsString::from_vec(vec![b'a', 0xff, b'z']);
    let parsed = Cli::try_parse_from([
        OsString::from("automexia"),
        OsString::from("+ssh"),
        OsString::from("--integration"),
        OsString::from("off"),
        OsString::from("--"),
        raw.clone(),
    ])
    .unwrap();
    let Some(CliCommand::Ssh(command)) = parsed.command else {
        panic!("explicit SSH command was not routed");
    };
    assert_eq!(command.arguments, [raw]);
}

#[test]
fn explicit_ssh_noninteractive_and_off_preserve_actual_argv_and_exit() {
    let directory = tempfile::tempdir().unwrap();
    let executable = directory
        .path()
        .join(if cfg!(windows) { "ssh.exe" } else { "ssh" });
    let source = std::env::current_exe().unwrap();
    if std::fs::hard_link(&source, &executable).is_err() {
        std::fs::copy(&source, &executable).unwrap();
    }
    let arguments = ["--ignored", "--exact", "ssh_fake_child", "--nocapture"];
    for mode in ["auto", "off"] {
        let record = directory.path().join(format!("{mode}.json"));
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .args(["+ssh", "--shell", "bash", "--integration", mode, "--"])
            .args(arguments)
            .env("PATH", directory.path())
            .env("AMX_SSH_FIXTURE_RECORD", &record)
            .env("AMX_SSH_FIXTURE_EXIT", "37")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(37),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let actual: Vec<String> =
            serde_json::from_slice(&std::fs::read(record).unwrap()).unwrap();
        assert_eq!(actual, arguments);
        assert!(!output.stdout.windows(5).any(|value| value == b"AMXSS"));
    }
}

#[test]
fn explicit_ssh_required_noninteractive_does_not_start_a_native_connection() {
    let directory = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args([
            "+ssh",
            "--shell",
            "bash",
            "--integration",
            "required",
            "--",
            "private-fixture",
        ])
        .env("PATH", directory.path())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("required SSH integration is unavailable"));
    assert!(!diagnostic.contains("private-fixture"));
    assert!(!diagnostic.contains("required tool is missing"));
}

#[test]
#[ignore = "invoked only as the isolated fake system SSH child"]
fn ssh_fake_child() {
    let record = std::env::var_os("AMX_SSH_FIXTURE_RECORD").unwrap();
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    std::fs::write(record, serde_json::to_vec(&arguments).unwrap()).unwrap();
    std::process::exit(
        std::env::var("AMX_SSH_FIXTURE_EXIT")
            .unwrap()
            .parse()
            .unwrap(),
    );
}

#[cfg(unix)]
#[test]
fn explicit_ssh_native_signal_termination_is_preserved() {
    use std::os::unix::{fs::PermissionsExt, process::ExitStatusExt};
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("ssh");
    std::fs::write(&executable, "#!/bin/sh\nkill -TERM $$\n").unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
        .unwrap();
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(["+ssh", "--integration", "off", "--", "fixture"])
        .env("PATH", directory.path())
        .stdin(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(15));
}

/// The options `--forward-env` puts in front of the native arguments.
#[cfg(unix)]
const FORWARDING: &[u8] = b"-o\0SendEnv=COLORTERM\0-o\0SendEnv=TERM_PROGRAM\0-o\0SendEnv=TERM_PROGRAM_VERSION\0";

#[cfg(unix)]
fn enhanced_fake(directory: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let executable = directory.join("ssh");
    std::fs::write(&executable, r#"#!/bin/sh
if [ "$1" = -G ]; then
 case "$AMX_SSH_FIXTURE_CONFIG" in
  failed) exit 42 ;;
  malformed) printf 'unsupported\n'; exit 0 ;;
 esac
 # A real client prints `true` for `-t` and `RequestTTY yes`, `false` for `-T`.
 printf '%s\n' "requesttty ${AMX_SSH_FIXTURE_REQUESTTTY:-auto}"
 # OpenSSH before 8.7 does not print these three options at all.
 if [ "$AMX_SSH_FIXTURE_CONFIG" != legacy ]; then
  printf '%s\n' 'sessiontype default' 'stdinnull no' 'forkafterauthentication no'
 fi
 if [ "$AMX_SSH_FIXTURE_CONFIG" = persistent ]; then
  printf '%s\n' 'controlmaster auto' 'controlpersist yes'
 else
  printf '%s\n' 'controlmaster false'
 fi
 if [ "$AMX_SSH_FIXTURE_CONFIG" = command ]; then printf '%s\n' 'remotecommand fixture'; fi
 printf '%s\n' 'user fixtureuser' 'hostname Fixture.Invalid' "port ${AMX_SSH_FIXTURE_PORT:-22}"
 exit 0
fi
for last; do :; done
case "$last" in
 "sh -c 'infocmp xterm-automexia"*)
  # The terminal definition install: record the arguments and the definition.
  printf '%s\0' "$@" >> "$AMX_SSH_FIXTURE_STAGE"
  /bin/cat > "$AMX_SSH_FIXTURE_STAGE_STDIN"
  exit "${AMX_SSH_FIXTURE_STAGE_EXIT:-0}" ;;
esac
printf '%s\0' "$@" > "$AMX_SSH_FIXTURE_RECORD"
# Ask for the environment: a shell may give itself TERM=dumb when none was passed.
if [ -n "$AMX_SSH_FIXTURE_TERM" ]; then
 if value=$(/usr/bin/printenv TERM); then printf '%s' "$value"; else printf unset; fi > "$AMX_SSH_FIXTURE_TERM"
fi
if [ "$AMX_SSH_FIXTURE_WAIT" = 1 ]; then exec /bin/sleep 30; fi
if [ "$AMX_SSH_FIXTURE_WAIT" = brief ]; then /bin/sleep 1; fi
exit 37
"#).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
        .unwrap();
}

#[cfg(unix)]
#[test]
fn explicit_ssh_force_tty_executes_bounded_adapter_and_closes_local_scope() {
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let record = directory.path().join("argv");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args([
            "+ssh",
            "--shell",
            "bash",
            "--force-tty",
            "--integration",
            "required",
            "--",
            "-p",
            "2222",
            "fixture",
        ])
        .env("PATH", directory.path())
        .env("AMX_SSH_FIXTURE_RECORD", &record)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(37),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let argv = std::fs::read(record).unwrap();
    let fields = argv
        .split(|byte| *byte == 0)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(
        &fields[..6],
        [
            b"-o".as_slice(),
            b"SendEnv=COLORTERM",
            b"-o",
            b"SendEnv=TERM_PROGRAM",
            b"-o",
            b"SendEnv=TERM_PROGRAM_VERSION"
        ]
    );
    assert_eq!(
        &fields[6..10],
        [b"-tt".as_slice(), b"-p", b"2222", b"fixture"]
    );
    assert_eq!(fields.len(), 11);
    assert!(fields[10].starts_with(b"amx_plain()"));
    assert!(fields[10].len() <= automexia_ssh_integration::MAX_BOOTSTRAP_BYTES);
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("terminal_scope_v1=")
            .count(),
        2
    );
}

/// `-t` and `RequestTTY yes` make a real OpenSSH print `requesttty true`; the
/// wrapper must classify that as an ordinary interactive session instead of
/// refusing to connect.
#[cfg(unix)]
#[test]
fn explicit_ssh_accepts_the_requesttty_spelling_a_real_client_prints() {
    for requesttty in ["true", "force", "auto"] {
        let directory = tempfile::tempdir().unwrap();
        enhanced_fake(directory.path());
        let record = directory.path().join("argv");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .args([
                "+ssh",
                "--shell",
                "bash",
                "--force-tty",
                "--integration",
                "required",
                "--",
                "-t",
                "fixture",
            ])
            .env("PATH", directory.path())
            .env("AMX_SSH_FIXTURE_RECORD", &record)
            .env("AMX_SSH_FIXTURE_REQUESTTTY", requesttty)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(37),
            "requesttty {requesttty}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The adapter was injected: the session ran through the enhanced path.
        let argv = std::fs::read(record).unwrap();
        assert!(argv.windows(11).any(|window| window == b"amx_plain()"));
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_upload_failure_preserves_scope_status_and_never_opens_session() {
    use std::os::unix::fs::PermissionsExt;
    for stage_exit in [0, 7] {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("ssh");
        std::fs::write(&executable, r#"#!/bin/sh
printf 'call\n' >> "$AMX_SSH_FIXTURE_RECORD"
if [ "$1" = -G ]; then
 printf '%s\n' 'requesttty auto' 'sessiontype default' 'stdinnull no' 'forkafterauthentication no' 'controlmaster false'
 exit 0
fi
/bin/cat > "$AMX_SSH_FIXTURE_PAYLOAD"
printf 'invalid private receipt\n'
printf 'native upload diagnostic\n' >&2
exit "$AMX_SSH_FIXTURE_EXIT"
"#).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let helper = directory.path().join("helper artifact");
        let data = b"binary\0\xff\r\nfixture";
        std::fs::write(&helper, data).unwrap();
        let record = directory.path().join("calls");
        let received = directory.path().join("received");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .args([
                "+ssh",
                "--shell",
                "bash",
                "--force-tty",
                "--integration",
                "required",
                "--helper-upload",
            ])
            .arg(&helper)
            .args(["--", "fixture"])
            .env("PATH", directory.path())
            .env("AMX_SSH_FIXTURE_RECORD", &record)
            .env("AMX_SSH_FIXTURE_PAYLOAD", &received)
            .env("AMX_SSH_FIXTURE_EXIT", stage_exit.to_string())
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if stage_exit == 0 { 1 } else { stage_exit }),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::fs::read(received).unwrap(), data);
        assert_eq!(std::fs::read_to_string(record).unwrap(), "call\ncall\n");
        assert!(output.stdout.is_empty());
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains("native upload diagnostic"));
        assert!(diagnostic.contains("temporary helper files may remain"));
        assert!(!diagnostic.contains("invalid private receipt"));
        assert_eq!(diagnostic.matches("terminal_scope_v1=").count(), 2);
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_enhanced_cancellation_closes_scope_then_preserves_signal() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        scoped_cancellation("bash", "required", signal);
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_native_cancellation_closes_unknown_scope_then_preserves_signal() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        scoped_cancellation("auto", "auto", signal);
    }
}

#[cfg(unix)]
fn scoped_cancellation(shell: &str, mode: &str, signal: i32) {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let record = directory.path().join("argv");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"));
    command
        .args([
            "+ssh",
            "--shell",
            shell,
            "--force-tty",
            "--integration",
            mode,
            "--",
            "fixture",
        ])
        .env("PATH", directory.path())
        .env("AMX_SSH_FIXTURE_RECORD", &record)
        .env("AMX_SSH_FIXTURE_WAIT", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    // SAFETY: the post-fork callback calls only async-signal-safe setrlimit on
    // the test child; SIGQUIT must not write a potentially large core artifact.
    unsafe {
        command.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::setrlimit(libc::RLIMIT_CORE, &limit) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    let mut process = command.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !record.exists() && std::time::Instant::now() < deadline {
        if process.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if !record.exists() {
        let _ = process.kill();
        let output = process.wait_with_output().unwrap();
        panic!(
            "enhanced child did not start: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // SAFETY: this still-owned Child pins the exact process identity; no reused PID.
    assert_eq!(
        unsafe { libc::kill(process.id() as libc::pid_t, signal) },
        0
    );
    let output = process.wait_with_output().unwrap();
    assert_eq!(output.status.signal(), Some(signal));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("terminal_scope_v1=")
            .count(),
        2
    );
}

#[cfg(unix)]
#[test]
fn explicit_ssh_scope_output_failure_does_not_replace_observed_child_status() {
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let record = directory.path().join("argv");
    let mut process = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args([
            "+ssh",
            "--shell",
            "bash",
            "--force-tty",
            "--integration",
            "required",
            "--",
            "fixture",
        ])
        .env("PATH", directory.path())
        .env("AMX_SSH_FIXTURE_RECORD", &record)
        .env("AMX_SSH_FIXTURE_WAIT", "brief")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !record.exists() && std::time::Instant::now() < deadline {
        if process.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if !record.exists() {
        let _ = process.kill();
        let output = process.wait_with_output().unwrap();
        panic!(
            "enhanced child did not start: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // Begin reached the pipe before the fake child started; close its reader so
    // finish and Drop encounter a real broken output channel after child exit.
    drop(process.stderr.take());
    assert_eq!(process.wait().unwrap().code(), Some(37));
}

#[cfg(unix)]
#[test]
fn explicit_ssh_native_interactive_fallback_preserves_argv_in_unknown_scope() {
    use base64::Engine;
    for (shell, config) in [("auto", "default"), ("bash", "persistent")] {
        let directory = tempfile::tempdir().unwrap();
        enhanced_fake(directory.path());
        let record = directory.path().join("argv");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .args([
                "+ssh",
                "--shell",
                shell,
                "--force-tty",
                "--",
                "-p",
                "2222",
                "fixture",
            ])
            .env("PATH", directory.path())
            .env("AMX_SSH_FIXTURE_RECORD", &record)
            .env("AMX_SSH_FIXTURE_CONFIG", config)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(37));
        // Terminal compatibility goes in front; the native arguments are exact.
        let mut expected = FORWARDING.to_vec();
        expected.extend_from_slice(b"-p\x002222\x00fixture\x00");
        assert_eq!(std::fs::read(record).unwrap(), expected);
        let stderr = String::from_utf8(output.stderr).unwrap();
        let frames: Vec<_> = stderr
            .split("terminal_scope_v1=")
            .skip(1)
            .map(|part| {
                base64::engine::general_purpose::STANDARD
                    .decode(part.split('\x07').next().unwrap())
                    .unwrap()
            })
            .collect();
        assert_eq!(frames.len(), 2);
        assert!(frames[0].ends_with(b"|unknown"));
        assert!(frames[1].starts_with(b"AMXSCOPE1|end|"));
        assert!(output.stdout.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_unclassifiable_config_stops_auto_and_off_remains_exact() {
    for config in ["failed", "malformed"] {
        for mode in ["auto", "off"] {
            let directory = tempfile::tempdir().unwrap();
            enhanced_fake(directory.path());
            let record = directory.path().join("argv");
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
                .args([
                    "+ssh",
                    "--force-tty",
                    "--integration",
                    mode,
                    "--",
                    "fixture",
                ])
                .env("PATH", directory.path())
                .env("AMX_SSH_FIXTURE_RECORD", &record)
                .env("AMX_SSH_FIXTURE_CONFIG", config)
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(!stderr.contains("terminal_scope_v1="));
            if mode == "auto" {
                assert!(!output.status.success());
                assert!(
                    !record.exists(),
                    "uncertain configuration must not start a connection"
                );
                assert!(stderr.contains("unable to determine safe interactive SSH mode"));
            } else {
                assert_eq!(output.status.code(), Some(37));
                assert_eq!(std::fs::read(record).unwrap(), b"fixture\x00");
                assert!(stderr.is_empty());
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_configured_remote_command_remains_unscoped_native() {
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let record = directory.path().join("argv");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(["+ssh", "--force-tty", "--", "fixture"])
        .env("PATH", directory.path())
        .env("AMX_SSH_FIXTURE_RECORD", &record)
        .env("AMX_SSH_FIXTURE_CONFIG", "command")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(37));
    assert_eq!(std::fs::read(record).unwrap(), b"fixture\x00");
    assert!(output.stderr.is_empty());
}

#[cfg(unix)]
#[test]
fn explicit_ssh_classifies_the_effective_configuration_of_openssh_before_8_7() {
    // OpenSSH 8.6 and older (Ubuntu 20.04, Debian 11, RHEL 8, macOS 12) omit
    // SessionType, StdinNull and ForkAfterAuthentication from `ssh -G`.
    // Automatic mode must still connect, with and without an enhanced shell.
    for (shell, enhanced) in [("auto", false), ("bash", true)] {
        let directory = tempfile::tempdir().unwrap();
        enhanced_fake(directory.path());
        let record = directory.path().join("argv");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .args([
                "+ssh",
                "--shell",
                shell,
                "--force-tty",
                "--",
                "-p",
                "2222",
                "fixture",
            ])
            .env("PATH", directory.path())
            .env("AMX_SSH_FIXTURE_RECORD", &record)
            .env("AMX_SSH_FIXTURE_CONFIG", "legacy")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(37), "{shell}: {stderr}");
        assert!(
            !stderr.contains("unable to determine safe interactive SSH mode"),
            "{shell}: {stderr}"
        );
        let argv = std::fs::read(record).unwrap();
        let argv = argv.strip_prefix(FORWARDING).expect("forwarding options");
        if enhanced {
            // The adapter is appended after the exact native arguments.
            assert!(argv.starts_with(b"-tt\x00-p\x002222\x00fixture\x00amx_plain()"));
        } else {
            assert_eq!(argv, b"-p\x002222\x00fixture\x00");
        }
    }
}

#[cfg(unix)]
struct FakeRun {
    code: Option<i32>,
    argv: Vec<u8>,
    term: String,
    stderr: String,
}

/// Run the wrapper against the fake client with `TERM` set as given.
#[cfg(unix)]
fn run_fake(arguments: &[&str], term: Option<&str>, config: &str) -> FakeRun {
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let record = directory.path().join("argv");
    let recorded_term = directory.path().join("term");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"));
    command
        .arg("+ssh")
        .args(arguments)
        .env("PATH", directory.path())
        .env("AMX_SSH_FIXTURE_RECORD", &record)
        .env("AMX_SSH_FIXTURE_TERM", &recorded_term)
        .env("AMX_SSH_FIXTURE_CONFIG", config)
        .stdin(std::process::Stdio::null());
    match term {
        Some(term) => command.env("TERM", term),
        None => command.env_remove("TERM"),
    };
    let output = command.output().unwrap();
    FakeRun {
        code: output.status.code(),
        argv: std::fs::read(record).unwrap_or_default(),
        term: std::fs::read_to_string(recorded_term).unwrap_or_default(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_never_sends_the_private_terminal_name_to_a_remote_host() {
    // Every route that reaches the system client: the automatic native
    // fallback, a command that asks for a terminal, the terminal mode and the
    // enhanced remote shell session.
    for (label, arguments) in [
        ("auto", vec!["--force-tty", "--", "fixture"]),
        ("command", vec!["--force-tty", "--", "-t", "fixture", "vim"]),
        (
            "terminal",
            vec!["--integration", "terminal", "--force-tty", "--", "fixture"],
        ),
        (
            "enhanced",
            vec!["--shell", "bash", "--force-tty", "--", "fixture"],
        ),
    ] {
        for private in ["xterm-automexia", "automexia"] {
            let run = run_fake(&arguments, Some(private), "default");
            assert_eq!(run.code, Some(37), "{label}: {}", run.stderr);
            assert_eq!(run.term, "xterm-256color", "{label} from {private}");
        }
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_leaves_a_terminal_type_it_did_not_choose_alone() {
    for term in [
        Some("tmux-256color"),
        Some("xterm-256color"),
        Some(""),
        None,
    ] {
        let run = run_fake(
            &["--integration", "terminal", "--force-tty", "--", "fixture"],
            term,
            "default",
        );
        assert_eq!(run.code, Some(37), "{}", run.stderr);
        assert_eq!(run.term, term.unwrap_or("unset"));
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_terminal_mode_is_native_ssh_with_compatibility_only() {
    // The configuration probe fails here; terminal mode must neither run it nor
    // refuse to connect, and it adds no remote shell adapter or metadata scope.
    for config in ["failed", "malformed", "command", "persistent"] {
        let run = run_fake(
            &[
                "--integration",
                "terminal",
                "--force-tty",
                "--",
                "-p",
                "2222",
                "fixture",
            ],
            Some("xterm-automexia"),
            config,
        );
        assert_eq!(run.code, Some(37), "{config}: {}", run.stderr);
        let mut expected = FORWARDING.to_vec();
        expected.extend_from_slice(b"-p\x002222\x00fixture\x00");
        assert_eq!(run.argv, expected, "{config}");
        assert!(!run.stderr.contains("terminal_scope_v1="), "{config}");
        assert_eq!(run.term, "xterm-256color", "{config}");
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_forwarding_options_are_only_added_when_a_terminal_can_open() {
    let forwarding = |arguments: &[&str]| {
        let run = run_fake(arguments, Some("xterm-automexia"), "default");
        assert_eq!(run.code, Some(37), "{}", run.stderr);
        // TERM is replaced whenever it would be inherited; only the argument
        // list depends on whether a remote terminal can be requested.
        assert_eq!(run.term, "xterm-256color");
        run.argv.starts_with(FORWARDING)
    };
    let terminal = ["--integration", "terminal", "--force-tty", "--"];
    for (arguments, expected) in [
        (vec!["fixture"], true),
        (vec!["-t", "fixture", "vim"], true),
        (vec!["fixture", "-t", "vim"], true),
        (vec!["-p", "2222", "fixture"], true),
        // No remote terminal: plain commands, tunnels, control operations.
        (vec!["fixture", "uptime"], false),
        (vec!["-t", "-T", "fixture", "vim"], false),
        (vec!["-N", "-L", "8080:localhost:80", "fixture"], false),
        (vec!["-W", "target:22", "fixture"], false),
        (vec!["-O", "check", "fixture"], false),
    ] {
        let arguments: Vec<&str> = terminal
            .iter()
            .copied()
            .chain(arguments.iter().copied())
            .collect();
        assert_eq!(forwarding(&arguments), expected, "{arguments:?}");
    }
}

#[cfg(unix)]
#[test]
fn explicit_ssh_native_passthrough_stays_exact_unless_compatibility_is_requested() {
    let exact = |arguments: &[&str]| {
        let run = run_fake(arguments, Some("xterm-automexia"), "default");
        assert_eq!(run.code, Some(37), "{}", run.stderr);
        run
    };
    // Off keeps both the argument list and the environment as they were.
    let off = exact(&[
        "--integration",
        "off",
        "--force-tty",
        "--",
        "-p",
        "2222",
        "fixture",
    ]);
    assert_eq!(off.argv, b"-p\x002222\x00fixture\x00");
    assert_eq!(off.term, "xterm-automexia");
    assert!(off.stderr.is_empty(), "{}", off.stderr);
    // Switching forwarding off keeps them in the other modes too.
    for integration in ["auto", "terminal"] {
        let run = exact(&[
            "--integration",
            integration,
            "--forward-env=false",
            "--force-tty",
            "--",
            "-p",
            "2222",
            "fixture",
        ]);
        assert_eq!(run.argv, b"-p\x002222\x00fixture\x00", "{integration}");
        assert_eq!(run.term, "xterm-automexia", "{integration}");
        // Terminal mode is native SSH; automatic mode keeps its metadata scope.
        assert_eq!(
            run.stderr.contains("terminal_scope_v1="),
            integration == "auto",
            "{integration}"
        );
    }
    // An explicit request applies the compatibility to an otherwise native run.
    for flag in ["--forward-env", "--forward-env=true"] {
        let run = exact(&["--integration", "off", flag, "--force-tty", "--", "fixture"]);
        let mut expected = FORWARDING.to_vec();
        expected.extend_from_slice(b"fixture\0");
        assert_eq!(run.argv, expected, "{flag}");
        assert_eq!(run.term, "xterm-256color", "{flag}");
    }
}

#[test]
fn explicit_ssh_terminal_options_reject_unknown_values_and_helper_upload_combinations() {
    for rejected in [
        vec!["+ssh", "--forward-env=maybe", "--", "fixture"],
        vec!["+ssh", "--forward-env", "false", "--", "fixture"],
        vec!["+ssh", "--integration", "compat", "--", "fixture"],
    ] {
        assert!(Cli::try_parse_from(["automexia"].into_iter().chain(rejected)).is_err());
    }
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args([
            "+ssh",
            "--shell",
            "bash",
            "--integration",
            "terminal",
            "--helper-upload",
            "private-fixture",
            "--",
            "fixture",
        ])
        .env("PATH", "")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("private-fixture"));
}

/// The definition the product ships; the install must send exactly these bytes.
const TERMINFO_SOURCE: &str = include_str!("../../../packaging/linux/automexia.terminfo");

#[cfg(unix)]
struct InstallRun {
    code: Option<i32>,
    /// The arguments of the install connection, when one was made.
    stage: Option<Vec<String>>,
    /// What the install connection received on standard input.
    definition: Option<String>,
    argv: Vec<u8>,
    term: String,
    stderr: String,
}

#[cfg(unix)]
struct Setup<'a> {
    arguments: &'a [&'a str],
    home: &'a std::path::Path,
    term: Option<&'a str>,
    environment: &'a [(&'a str, &'a str)],
}

/// Run the wrapper against the fake client with the product directory `home`.
#[cfg(unix)]
fn run_install(setup: Setup<'_>) -> InstallRun {
    let directory = tempfile::tempdir().unwrap();
    enhanced_fake(directory.path());
    let path = |name: &str| directory.path().join(name);
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_automexia"));
    command
        .arg("+ssh")
        .args(setup.arguments)
        .env("PATH", directory.path())
        .env("AUTOMEXIA_CONFIG_HOME", setup.home)
        .env_remove("AUTOMEXIA_SSH_TERMINFO")
        .env("AMX_SSH_FIXTURE_RECORD", path("argv"))
        .env("AMX_SSH_FIXTURE_TERM", path("term"))
        .env("AMX_SSH_FIXTURE_STAGE", path("stage"))
        .env("AMX_SSH_FIXTURE_STAGE_STDIN", path("definition"))
        .stdin(std::process::Stdio::null());
    for (name, value) in setup.environment {
        command.env(name, value);
    }
    match setup.term {
        Some(term) => command.env("TERM", term),
        None => command.env_remove("TERM"),
    };
    let output = command.output().unwrap();
    InstallRun {
        code: output.status.code(),
        stage: std::fs::read(path("stage")).ok().map(|bytes| {
            bytes
                .split(|byte| *byte == 0)
                .filter(|value| !value.is_empty())
                .map(|value| String::from_utf8_lossy(value).into_owned())
                .collect()
        }),
        definition: std::fs::read_to_string(path("definition")).ok(),
        argv: std::fs::read(path("argv")).unwrap_or_default(),
        term: std::fs::read_to_string(path("term")).unwrap_or_default(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[cfg(unix)]
fn cache_text(home: &std::path::Path) -> String {
    std::fs::read_to_string(home.join("state").join("ssh-terminfo-cache"))
        .unwrap_or_default()
}

#[cfg(unix)]
const OPT_IN: &[&str] = &[
    "--integration",
    "terminal",
    "--force-tty",
    "--terminfo",
    "--",
    "fixture",
];

#[cfg(unix)]
#[test]
fn explicit_ssh_terminfo_install_sends_the_private_terminal_name_and_remembers_the_host()
{
    let home = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| {
        run_install(Setup {
            arguments,
            home: home.path(),
            term: Some("xterm-automexia"),
            environment: &[],
        })
    };
    let first = run(OPT_IN);
    assert_eq!(first.code, Some(37), "{}", first.stderr);
    let stage = first.stage.expect("one install connection");
    // The hardened staging connection: no terminal, forwarding or multiplexing,
    // with the user's own destination and the definition script last.
    for required in [
        "-T",
        "-a",
        "-x",
        "ClearAllForwardings=yes",
        "ControlMaster=no",
    ] {
        assert!(
            stage.iter().any(|argument| argument == required),
            "{required}"
        );
    }
    assert_eq!(stage[stage.len() - 2], "fixture");
    assert!(stage
        .last()
        .unwrap()
        .starts_with("sh -c 'infocmp xterm-automexia"));
    assert_eq!(first.definition.as_deref(), Some(TERMINFO_SOURCE));
    // The host knows the terminal now, so it is sent unchanged.
    assert_eq!(first.term, "xterm-automexia");
    assert!(first.stderr.contains(
        "installing the Automexia terminal definition on fixtureuser@fixture.invalid"
    ));
    assert!(first
        .stderr
        .contains("ready on fixtureuser@fixture.invalid"));
    let cache = cache_text(home.path());
    assert!(cache
        .lines()
        .next()
        .unwrap()
        .starts_with("automexia-ssh-terminfo-cache 1 "));
    assert!(
        cache
            .lines()
            .any(|line| line.ends_with("\tinstalled\tfixtureuser@fixture.invalid")),
        "{cache}"
    );

    // The second connection does not install again and still sends it unchanged.
    let second = run(OPT_IN);
    assert_eq!(second.code, Some(37));
    assert_eq!(second.stage, None);
    assert_eq!(second.term, "xterm-automexia");
    assert!(!second.stderr.contains("installing"));

    // A host that answers on another port is a different destination.
    let other = run_install(Setup {
        arguments: OPT_IN,
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[("AMX_SSH_FIXTURE_PORT", "2222")],
    });
    assert!(other.stage.is_some());
    assert!(cache_text(home.path()).contains("fixtureuser@fixture.invalid:2222"));
}

#[cfg(unix)]
#[test]
fn explicit_ssh_terminfo_install_failures_fall_back_and_only_a_refusal_is_remembered() {
    let run = |home: &std::path::Path, exit: &str| {
        run_install(Setup {
            arguments: OPT_IN,
            home,
            term: Some("xterm-automexia"),
            environment: &[("AMX_SSH_FIXTURE_STAGE_EXIT", exit)],
        })
    };
    // The host refused (no tic, no sh): xterm-256color, remembered for a day.
    let home = tempfile::tempdir().unwrap();
    let refused = run(home.path(), "3");
    assert_eq!(refused.code, Some(37), "{}", refused.stderr);
    assert_eq!(refused.term, "xterm-256color");
    assert!(refused
        .stderr
        .contains("cannot take the terminal definition"));
    assert!(
        cache_text(home.path()).contains("\tunsupported\tfixtureuser@fixture.invalid")
    );
    let again = run(home.path(), "0");
    assert_eq!(
        again.stage, None,
        "an unsupported host is not retried at once"
    );
    assert_eq!(again.term, "xterm-256color");

    // ssh itself failed (255): nothing is remembered, so it is tried again.
    let home = tempfile::tempdir().unwrap();
    let failed = run(home.path(), "255");
    assert_eq!(failed.code, Some(37), "the connection still starts");
    assert_eq!(failed.term, "xterm-256color");
    assert!(failed
        .stderr
        .contains("could not install the terminal definition"));
    assert_eq!(cache_text(home.path()), "");
    assert!(run(home.path(), "0").stage.is_some());

    // A product directory that cannot hold the record only repeats the check.
    let missing = home.path().join("absent");
    let unrecorded = run(&missing, "0");
    assert_eq!(unrecorded.term, "xterm-automexia");
    assert!(run(&missing, "0").stage.is_some());
    assert!(!missing.exists());
}

#[cfg(unix)]
#[test]
fn explicit_ssh_terminfo_install_is_opt_in_and_skipped_when_it_cannot_help() {
    let home = tempfile::tempdir().unwrap();
    let skipped =
        |arguments: &[&str], term: Option<&str>, environment: &[(&str, &str)]| {
            let run = run_install(Setup {
                arguments,
                home: home.path(),
                term,
                environment,
            });
            assert_eq!(run.stage, None, "{arguments:?} {term:?} {environment:?}");
            assert_eq!(run.code, Some(37), "{}", run.stderr);
            run
        };
    // Off unless requested; the replacement still applies.
    let off = skipped(
        &["--integration", "terminal", "--force-tty", "--", "fixture"],
        Some("xterm-automexia"),
        &[],
    );
    assert_eq!(off.term, "xterm-256color");
    // The environment turns it on and the flag overrides the environment.
    let by_environment = run_install(Setup {
        arguments: &["--integration", "terminal", "--force-tty", "--", "fixture"],
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[("AUTOMEXIA_SSH_TERMINFO", "1")],
    });
    assert!(by_environment.stage.is_some());
    assert_eq!(by_environment.term, "xterm-automexia");
    let home_off = tempfile::tempdir().unwrap();
    let overridden = run_install(Setup {
        arguments: &[
            "--integration",
            "terminal",
            "--force-tty",
            "--terminfo=false",
            "--",
            "fixture",
        ],
        home: home_off.path(),
        term: Some("xterm-automexia"),
        environment: &[("AUTOMEXIA_SSH_TERMINFO", "1")],
    });
    assert_eq!(overridden.stage, None);
    assert_eq!(overridden.term, "xterm-256color");

    let fresh = tempfile::tempdir().unwrap();
    let skipped = |arguments: &[&str], term: Option<&str>| {
        let run = run_install(Setup {
            arguments,
            home: fresh.path(),
            term,
            environment: &[],
        });
        assert_eq!(run.stage, None, "{arguments:?} {term:?}");
        run
    };
    // A terminal type the user chose is never replaced, so nothing to install.
    skipped(OPT_IN, Some("tmux-256color"));
    skipped(OPT_IN, None);
    // Not a plain login, or compatibility is off.
    skipped(
        &[
            "--integration",
            "terminal",
            "--force-tty",
            "--terminfo",
            "--",
            "fixture",
            "uptime",
        ],
        Some("xterm-automexia"),
    );
    skipped(
        &[
            "--integration",
            "terminal",
            "--force-tty",
            "--terminfo",
            "--",
            "-N",
            "fixture",
        ],
        Some("xterm-automexia"),
    );
    skipped(
        &[
            "--integration",
            "terminal",
            "--force-tty",
            "--terminfo",
            "--forward-env=false",
            "--",
            "fixture",
        ],
        Some("xterm-automexia"),
    );
    skipped(
        &[
            "--integration",
            "off",
            "--force-tty",
            "--terminfo",
            "--",
            "fixture",
        ],
        Some("xterm-automexia"),
    );
    // No terminal to attach: the caller's streams are not terminals.
    skipped(
        &["--integration", "terminal", "--terminfo", "--", "fixture"],
        Some("xterm-automexia"),
    );
    assert_eq!(cache_text(fresh.path()), "");
}

#[cfg(unix)]
#[test]
fn explicit_ssh_terminfo_install_reads_the_configuration_before_connecting() {
    let home = tempfile::tempdir().unwrap();
    let with_config = |config: &str| {
        run_install(Setup {
            arguments: OPT_IN,
            home: home.path(),
            term: Some("xterm-automexia"),
            environment: &[("AMX_SSH_FIXTURE_CONFIG", config)],
        })
    };
    // An unreadable configuration skips the install but never the connection.
    let unreadable = with_config("failed");
    assert_eq!(unreadable.stage, None);
    assert_eq!(unreadable.code, Some(37), "{}", unreadable.stderr);
    assert_eq!(unreadable.term, "xterm-256color");
    assert!(unreadable
        .stderr
        .contains("SSH configuration could not be read"));
    // A configured RemoteCommand is cleared for the install connection only.
    let remote_command = with_config("command");
    let stage = remote_command.stage.expect("install connection");
    assert_eq!(&stage[..2], ["-o", "RemoteCommand=none"]);
    assert_eq!(remote_command.term, "xterm-automexia");
}

#[cfg(unix)]
#[test]
fn explicit_ssh_terminfo_install_also_serves_the_enhanced_remote_shell_session() {
    let home = tempfile::tempdir().unwrap();
    let run = run_install(Setup {
        arguments: &[
            "--shell",
            "bash",
            "--force-tty",
            "--integration",
            "required",
            "--terminfo",
            "--",
            "fixture",
        ],
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[],
    });
    assert_eq!(run.code, Some(37), "{}", run.stderr);
    assert!(run.stage.is_some());
    assert_eq!(run.term, "xterm-automexia");
    // The adapter session itself is unchanged.
    assert!(run.argv.windows(2).any(|pair| pair == b"-t"));
    // Without the install the same route falls back to the portable type.
    let plain = run_install(Setup {
        arguments: &[
            "--shell",
            "bash",
            "--force-tty",
            "--integration",
            "required",
            "--",
            "fixture",
        ],
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[],
    });
    assert_eq!(plain.stage, None);
    assert_eq!(plain.term, "xterm-256color");
}

#[cfg(unix)]
#[test]
fn explicit_ssh_cache_command_lists_and_forgets_destinations_without_connecting() {
    let home = tempfile::tempdir().unwrap();
    let installed = run_install(Setup {
        arguments: OPT_IN,
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[],
    });
    assert!(installed.stage.is_some());
    let cache = |arguments: &[&str]| {
        let directory = tempfile::tempdir().unwrap();
        // No client is reachable: the command must never start one.
        std::process::Command::new(env!("CARGO_BIN_EXE_automexia"))
            .arg("+ssh-cache")
            .args(arguments)
            .env("PATH", directory.path())
            .env("AUTOMEXIA_CONFIG_HOME", home.path())
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let listed = cache(&[]);
    assert_eq!(listed.status.code(), Some(0));
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(
        text.starts_with("fixtureuser@fixture.invalid  installed  "),
        "{text}"
    );
    assert_eq!(cache(&["fixture.invalid"]).status.code(), Some(0));
    assert_eq!(cache(&["other.invalid"]).status.code(), Some(1));
    assert_eq!(
        cache(&["--remove", "fixtureuser@fixture.invalid"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        cache_text(home.path()).lines().count(),
        1,
        "only the header remains"
    );
    assert_eq!(
        cache(&["--remove", "fixtureuser@fixture.invalid"])
            .status
            .code(),
        Some(1)
    );
    // Forgotten, so the next opted-in connection installs again.
    let again = run_install(Setup {
        arguments: OPT_IN,
        home: home.path(),
        term: Some("xterm-automexia"),
        environment: &[],
    });
    assert!(again.stage.is_some());
    assert_eq!(cache(&["--clear"]).status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&cache(&[]).stdout),
        "No remembered destinations.\n"
    );
    // Conflicting actions are rejected by the parser.
    assert!(!cache(&["--clear", "--prune"]).status.success());
}
