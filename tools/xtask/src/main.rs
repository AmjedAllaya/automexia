mod chrome_contract;
mod completion;
mod keybindings;
mod launch_copies;
mod launch_profile;
#[cfg(test)]
mod portable_package_tests;
mod renderer_benchmarks;
mod visual_diff;
mod windows_package;

use windows_package::package_powershell_editor_files;
use windows_package::package_windows_arm64;

use process_wrap::std::CommandWrap;
#[cfg(windows)]
use process_wrap::std::JobObject;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type TaskResult<T = ()> = Result<T, String>;

const RIO_BASE_SHA: &str = "7d595af583f6ef1ea6036a66b367ba1e5a84d4a2";
const GIB: u64 = 1024 * 1024 * 1024;
const VERIFICATION_TARGET_PREFIX: &str = "automexia-verification-v1-";
const ACTIVE_CACHE_MARKER: &str = ".automexia-active";
const ISOLATED_TARGET_LOG_LABEL: &str = "<isolated-verification-target>";
const PERSISTENT_DEBUG_BINARY_LOG_LABEL: &str = "<persistent-debug-binary>";
const RUNTIME_TARGET_NAME: &str = "automexia-runtime";
const DEFAULT_VERIFY_MIN_FREE_GIB: u64 = 12;
const DEFAULT_BUILD_MIN_FREE_GIB: u64 = 4;
const DEFAULT_TARGET_WARN_GIB: u64 = 12;
const WORKSPACE_TEST_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const SUMMARIZED_CARGO_STDOUT_LIMIT: usize = 16 * 1024 * 1024;
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(25);
const WORKSPACE_CHECK_ARGS: &[&str] = &[
    "check",
    "--workspace",
    "--all-targets",
    "--all-features",
    "--locked",
];
const WORKSPACE_CLIPPY_ARGS: &[&str] = &[
    "clippy",
    "--workspace",
    "--all-targets",
    "--all-features",
    "--locked",
    "--",
    "-D",
    "warnings",
];
const WORKSPACE_TEST_ARGS: &[&str] =
    &["test", "--workspace", "--all-features", "--locked"];
const LOCAL_CI_CARGO_PHASES: [&[&str]; 2] = [WORKSPACE_CLIPPY_ARGS, WORKSPACE_TEST_ARGS];

#[derive(Debug)]
struct ProductIdentity {
    version: String,
    package_name: String,
    frontend_path: String,
    product_name: String,
    executable: String,
    application_id: String,
    url_scheme: String,
    wm_class: String,
    term_program: String,
    config_home_environment: String,
    log_level_environment: String,
    shell_integration_environment: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LaunchMode {
    Verified,
    Incremental,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LaunchPhase {
    Ready,
    Build,
    Smoke,
    Launch,
}

impl LaunchPhase {
    fn description(self) -> &'static str {
        match self {
            Self::Ready => "complete verification gate",
            Self::Build => "incremental application build",
            Self::Smoke => "executable identity smoke test",
            Self::Launch => "Automexia process launch",
        }
    }
}

fn main() {
    if let Err(error) = dispatch(env::args().skip(1).collect()) {
        eprintln!("xtask: {error}");
        std::process::exit(1);
    }
}

fn dispatch(args: Vec<String>) -> TaskResult {
    match args.as_slice() {
        [command] if matches!(command.as_str(), "help" | "--help" | "-h") => {
            println!("{}", usage());
            Ok(())
        }
        [command] if command == "dev" => dev(&[]),
        [command, separator, app_args @ ..] if command == "dev" && separator == "--" => {
            dev(app_args)
        }
        [command] if command == "ready" => ready(),
        [command] if command == "run" => run_app(&[]),
        [command, separator, app_args @ ..] if command == "run" && separator == "--" => {
            run_app(app_args)
        }
        [command] if command == "doctor" => doctor(),
        [command, completion_args @ ..] if command == "completion" => {
            completion::dispatch(completion_args)
        }
        [command] if command == "storage" => storage_report(),
        [command, cache_args @ ..] if command == "cache" => cache(cache_args),
        [command, visual_diff_args @ ..] if command == "visual-diff" => {
            visual_diff::dispatch(visual_diff_args)
        }
        [command] if command == "check" => check(),
        [command] if command == "ci" => ci(),
        [command, scope]
            if command == "assurance" && assurance_scope_supported(scope) =>
        {
            assurance(scope)
        }
        [command, flag] if command == "qa" && flag == "--full" => qa(false),
        [command, first, second]
            if command == "qa" && first == "--full" && second == "--bundle" =>
        {
            qa(true)
        }
        [command, scope] if command == "verify" && scope == "architecture" => {
            verify_architecture()
        }
        [command, scope] if command == "verify" && scope == "identity" => {
            verify_identity()
        }
        [command, scope] if command == "verify" && scope == "provenance" => {
            verify_provenance()
        }
        [command, scope] if command == "verify" && scope == "keybindings" => {
            keybindings::verify()
        }
        [command, scope] if command == "test" && scope == "keybindings" => {
            keybindings::test()
        }
        [command, scope, generate_args @ ..]
            if command == "generate" && scope == "keybindings" =>
        {
            keybindings::generate(generate_args)
        }
        [command, scope] if command == "verify" && scope == "all" => verify_all(),
        [command, scope] if command == "test" && scope == "ssh-integration" => {
            test_ssh_integration()
        }
        [command, scope] if command == "test" && scope == "conformance" => {
            test_conformance()
        }
        [command, scope] if command == "test" && scope == "resize-stress" => {
            test_resize_stress(false)
        }
        [command, scope] if command == "test" && scope == "image-rendering" => {
            test_image_rendering(false)
        }
        [command, scope, flag]
            if command == "test"
                && scope == "image-rendering"
                && flag == "--native-gui" =>
        {
            test_image_rendering(true)
        }
        [command, scope] if command == "test" && scope == "image-decoder-fuzz" => {
            test_image_decoder_fuzz(120)
        }
        [command, scope, flag, seconds]
            if command == "test"
                && scope == "image-decoder-fuzz"
                && flag == "--seconds" =>
        {
            test_image_decoder_fuzz(parse_fuzz_seconds(seconds)?)
        }
        [command, scope] if command == "test" && scope == "session-clone" => {
            test_session_clone(None)
        }
        [command, scope, flag]
            if command == "test"
                && scope == "session-clone"
                && flag == "--native-windows" =>
        {
            test_session_clone(Some("windows"))
        }
        [command, scope, flag]
            if command == "test"
                && scope == "session-clone"
                && flag == "--native-wsl" =>
        {
            test_session_clone(Some("wsl"))
        }
        [command, scope, flag]
            if command == "test"
                && scope == "resize-stress"
                && flag == "--native-gui" =>
        {
            test_resize_stress(true)
        }
        [command, flag] if command == "package" && flag == "--check" => package_check(),
        [command, flag, target] if command == "package" && flag == "--target" => {
            package_target(target)
        }
        [command, flag, version] if command == "release" && flag == "--version" => {
            release(version)
        }
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage: cargo xtask <dev [-- APP_ARGS...]|ready|run [-- APP_ARGS...]|doctor|completion COMMAND [OPTIONS]|storage|cache <status [--warn-gib N]|gc [--scope automatic|tools|worktrees|all] [--grace-hours N] [--apply]>|visual-diff --expected PATH --actual PATH --config PATH --diff PATH --report PATH [--expected-metadata PATH --actual-metadata PATH]|visual-diff --validate-metadata PATH --image PATH|visual-diff --compare-receipts --expected-metadata PATH --actual-metadata PATH --actual PATH --report PATH|check|ci|assurance <check-policy|install-tools|initialize-vet|install-hook|audit-history-secrets|pre-push|release-local|deep-source>|qa --full [--bundle]|verify architecture|verify identity|verify provenance|verify keybindings|verify all|generate keybindings <--version 1.3.1|--check>|test keybindings|test conformance|test ssh-integration|test resize-stress [--native-gui]|test image-rendering [--native-gui]|test image-decoder-fuzz [--seconds N]|test session-clone [--native-windows|--native-wsl]|package --check|package --target TARGET|release --version VERSION>".into()
}

fn cache(arguments: &[String]) -> TaskResult {
    let program = python_program().ok_or("Python 3 is required for cache management")?;
    println!("+ {program} tools/ci/dev_cache.py {}", arguments.join(" "));
    let mut command = Command::new(program);
    command
        .arg("tools/ci/dev_cache.py")
        .args(arguments)
        .current_dir(root());
    run_command(command, "Automexia development-cache manager")
}

fn automatic_cache_gc() -> TaskResult {
    cache(&[
        "gc".into(),
        "--scope".into(),
        "automatic".into(),
        "--apply".into(),
    ])
}

fn assurance_scope_supported(scope: &str) -> bool {
    matches!(
        scope,
        "check-policy"
            | "install-tools"
            | "initialize-vet"
            | "install-hook"
            | "audit-history-secrets"
            | "pre-push"
            | "release-local"
            | "deep-source"
    )
}

fn assurance_owns_readiness(scope: &str) -> bool {
    matches!(scope, "pre-push" | "release-local" | "deep-source")
}

fn assurance(scope: &str) -> TaskResult {
    let readiness_owned_here = assurance_owns_readiness(scope);
    if readiness_owned_here {
        // `cargo xtask assurance` is already running from target/debug/xtask.
        // Starting the `cargo ready` alias here would try to rebuild and replace
        // that executable on Windows. Keep readiness owned by this process and
        // pass only a narrow completion receipt to the policy runner.
        ready()?;
    }
    let program =
        python_program().ok_or("Python 3 is required for GitHub-Free local assurance")?;
    println!("+ {program} tools/ci/github_free_assurance.py {scope}");
    let mut command = Command::new(program);
    command
        .args(["tools/ci/github_free_assurance.py", scope])
        .current_dir(root());
    if readiness_owned_here {
        command.env("AUTOMEXIA_ASSURANCE_READY_DONE", "1");
    }
    run_command(command, "GitHub-Free local assurance policy")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn wsl_windows_drive(path: &Path, running_under_wsl: bool) -> Option<char> {
    if !running_under_wsl {
        return None;
    }
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mounted = normalized.strip_prefix("/mnt/")?;
    let mut characters = mounted.chars();
    let drive = characters.next()?;
    if !drive.is_ascii_alphabetic() || characters.next().is_some_and(|next| next != '/') {
        return None;
    }
    Some(drive.to_ascii_uppercase())
}

#[cfg(target_os = "linux")]
fn running_under_wsl() -> bool {
    env::var_os("WSL_DISTRO_NAME").is_some()
        || env::var_os("WSL_INTEROP").is_some()
        || fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|release| release.to_ascii_lowercase().contains("microsoft"))
}

#[cfg(not(target_os = "linux"))]
fn running_under_wsl() -> bool {
    false
}

fn workspace_io_issue() -> Option<String> {
    let is_wsl = running_under_wsl();
    let source_drive = wsl_windows_drive(&root(), is_wsl);
    let target = cargo_target_dir();
    let target_drive = wsl_windows_drive(&target, is_wsl);
    if source_drive.is_none() && target_drive.is_none() {
        return None;
    }

    let mut locations = Vec::new();
    if let Some(drive) = source_drive {
        locations.push(format!("source on /mnt/{}", drive.to_ascii_lowercase()));
    }
    if let Some(drive) = target_drive {
        locations.push(format!(
            "Cargo target on /mnt/{}",
            drive.to_ascii_lowercase()
        ));
    }
    Some(locations.join(" and "))
}

fn report_workspace_io_health() {
    if let Some(issue) = workspace_io_issue() {
        println!("workspace I/O      advisory/slow ({issue})");
        println!(
            "WSL workflow        keep Windows/MSVC builds in this Windows checkout; clone the same branch below ~/src/automexia-terminal for Linux Cargo work"
        );
    } else if running_under_wsl() {
        println!("workspace I/O      WSL-native/ok");
    } else {
        println!("workspace I/O      host-native/ok");
    }
}

fn require_native_wsl_workspace(purpose: &str) -> TaskResult {
    let Some(issue) = workspace_io_issue() else {
        return Ok(());
    };
    if environment_truthy("AUTOMEXIA_ALLOW_SLOW_WSL_MOUNT") {
        println!(
            "workspace I/O      override/slow ({issue}; AUTOMEXIA_ALLOW_SLOW_WSL_MOUNT is set)"
        );
        return Ok(());
    }
    Err(format!(
        "{purpose} is I/O-heavy, but {issue}. Linux Cargo builds under /mnt/c or /mnt/d are substantially slower. Keep this checkout for Windows/MSVC commands in PowerShell and clone the same Git branch under ~/src/automexia-terminal for WSL/Linux commands. Set AUTOMEXIA_ALLOW_SLOW_WSL_MOUNT=1 only for a deliberate one-off diagnostic"
    ))
}

fn command_available(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn command_on_path(program: &str) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path).any(|directory| {
        #[cfg(target_os = "windows")]
        {
            let path_ext = env::var_os("PATHEXT")
                .unwrap_or_else(|| std::ffi::OsString::from(".COM;.EXE;.BAT;.CMD"));
            path_ext.to_string_lossy().split(';').any(|extension| {
                directory.join(format!("{program}{extension}")).is_file()
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(directory.join(program)).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        }
    })
}

fn cargo_subcommand_available(subcommand: &str) -> bool {
    Command::new("cargo")
        .args([subcommand, "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn python_program() -> Option<&'static str> {
    if command_available("python3") {
        Some("python3")
    } else if command_available("python") {
        Some("python")
    } else {
        None
    }
}

fn python_yaml_available(program: &str) -> bool {
    Command::new(program)
        .args(["-c", "import yaml"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "windows")]
#[derive(Debug, Eq, PartialEq)]
struct WindowsShellHealth {
    host_version: Option<String>,
    psreadline_version: Option<String>,
}

#[cfg(target_os = "windows")]
fn parse_windows_shell_health(output: &str) -> WindowsShellHealth {
    let value = |prefix: &str| {
        output
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix(prefix))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    WindowsShellHealth {
        host_version: value("host="),
        psreadline_version: value("psreadline="),
    }
}

#[cfg(target_os = "windows")]
fn windows_shell_history_is_legacy(health: &WindowsShellHealth) -> bool {
    health
        .host_version
        .as_deref()
        .is_some_and(|version| version.starts_with("5.1."))
        && health
            .psreadline_version
            .as_deref()
            .is_some_and(|version| version == "2.0" || version.starts_with("2.0."))
}

#[cfg(target_os = "windows")]
fn report_windows_shell_health() {
    let output = Command::new("powershell")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"Write-Output ('host=' + $PSVersionTable.PSVersion.ToString()); $module = Get-Module PSReadLine -ListAvailable | Sort-Object Version -Descending | Select-Object -First 1; if ($null -ne $module) { Write-Output ('psreadline=' + $module.Version.ToString()) }"#,
        ])
        .output();

    match output {
        Ok(output) if output.status.success() => {
            let health =
                parse_windows_shell_health(&String::from_utf8_lossy(&output.stdout));
            println!(
                "PowerShell host    {}",
                health.host_version.as_deref().unwrap_or("unknown")
            );
            println!(
                "PSReadLine         {}",
                health.psreadline_version.as_deref().unwrap_or("not found")
            );
            if windows_shell_history_is_legacy(&health) {
                println!(
                    "shell history      advisory: Windows PowerShell 5.1 + PSReadLine 2.0 can add about 1 s to Up/Ctrl+R; prefer PowerShell 7 or a supported current stable PSReadLine"
                );
            }
        }
        Ok(output) => println!("PowerShell health  unavailable (exit {})", output.status),
        Err(error) => println!("PowerShell health  unavailable ({error})"),
    }

    println!(
        "PowerShell 7       {}",
        if command_available("pwsh") {
            "available"
        } else {
            "optional/missing"
        }
    );
}

fn doctor() -> TaskResult {
    #[cfg(target_os = "windows")]
    let required = ["cargo", "rustc", "rustfmt", "git", "cargo-deny"];
    #[cfg(target_os = "linux")]
    let required = [
        "cargo",
        "rustc",
        "rustfmt",
        "git",
        "cargo-deny",
        "bash",
        "zsh",
        "shellcheck",
        "glslangValidator",
    ];
    #[cfg(all(not(target_os = "windows"), not(target_os = "linux")))]
    let required = [
        "cargo",
        "rustc",
        "rustfmt",
        "git",
        "cargo-deny",
        "bash",
        "zsh",
        "shellcheck",
    ];
    let qa_required = [("cargo-nextest", cargo_subcommand_available("nextest"))];
    let optional = [
        ("cargo-insta", cargo_subcommand_available("insta")),
        ("cargo-fuzz", cargo_subcommand_available("fuzz")),
        ("cargo-llvm-cov", cargo_subcommand_available("llvm-cov")),
        ("cargo-packager", cargo_subcommand_available("packager")),
        ("dotnet (ARM MSI)", command_available("dotnet")),
        ("nfpm", command_on_path("nfpm")),
        ("scdoc", command_on_path("scdoc")),
        ("gzip", command_on_path("gzip")),
        ("tic", command_on_path("tic")),
    ];
    let mut missing = Vec::new();
    let mut missing_qa = Vec::new();
    for program in required {
        let available = command_available(program);
        println!("{program:<18} {}", if available { "ok" } else { "missing" });
        if !available {
            missing.push(program);
        }
    }
    for (program, available) in qa_required {
        println!(
            "{program:<18} {}",
            if available {
                "qa-required/ok"
            } else {
                "qa-required/missing"
            }
        );
        if !available {
            missing_qa.push(program);
        }
    }
    for (program, available) in optional {
        println!(
            "{program:<18} {}",
            if available {
                "optional/ok"
            } else {
                "optional/missing"
            }
        );
    }
    if missing_qa.contains(&"cargo-nextest") {
        println!(
            "QA install         cargo install cargo-nextest --version 0.9.137 --locked"
        );
    }
    let python = python_program();
    println!(
        "{:<18} {}",
        "python3",
        if python.is_some() { "ok" } else { "missing" }
    );
    if python.is_none() {
        missing.push("python3");
    }
    let yaml_available = python.is_some_and(python_yaml_available);
    println!(
        "{:<18} {}",
        "Python PyYAML",
        if yaml_available { "ok" } else { "missing" }
    );
    if !yaml_available {
        missing.push("Python PyYAML");
    }
    #[cfg(target_os = "windows")]
    report_windows_shell_health();
    completion::report_health()?;
    #[cfg(target_os = "windows")]
    println!("platform           Windows: Visual Studio Build Tools, cargo-packager (x64), and the .NET SDK for repository-pinned WiX 5 (ARM64) are required for MSI builds");
    #[cfg(target_os = "macos")]
    println!("platform           macOS: Xcode CLI tools and Apple signing credentials are required for releases");
    #[cfg(target_os = "linux")]
    println!("platform           Linux: install glslang-tools plus X11, Wayland, fontconfig, and audio development packages");
    report_workspace_io_health();
    if let Err(error) = storage_health_summary() {
        println!("storage            unavailable ({error})");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("missing required tools: {}", missing.join(", ")))
    }
}

fn storage_report() -> TaskResult {
    let target = canonical_target_dir()?;
    let used = directory_size(&target)?;
    let available = fs2::available_space(&target).map_err(|error| {
        format!(
            "could not query free space for {}: {error}",
            target.display()
        )
    })?;
    let total = fs2::total_space(&target).map_err(|error| {
        format!(
            "could not query filesystem size for {}: {error}",
            target.display()
        )
    })?;
    let warn_bytes =
        configured_gib("AUTOMEXIA_TARGET_WARN_GIB", DEFAULT_TARGET_WARN_GIB)? * GIB;

    println!("Automexia build storage");
    println!("target             {}", target.display());
    println!("target used        {}", format_bytes(used));
    println!("filesystem free    {}", format_bytes(available));
    println!("filesystem total   {}", format_bytes(total));
    println!("warning threshold  {}", format_bytes(warn_bytes));
    // Launch copies outside the target are not part of `target used`, and
    // `cargo clean` never removes them; the next launch reclaims what stopped.
    match launch_copies::locate(&target, RUNTIME_TARGET_NAME).and_then(|launch| {
        let size = directory_size(&launch.path)?;
        Ok((launch, size))
    }) {
        Ok((launch, size))
            if launch.placement != launch_copies::Placement::CargoTarget =>
        {
            println!(
                "launch copies      {} ({})",
                format_bytes(size),
                launch.path.display()
            );
        }
        Ok(_) => {}
        Err(error) => println!("launch copies      unavailable ({error})"),
    }

    let mut children = Vec::new();
    for entry in fs::read_dir(&target)
        .map_err(|error| format!("could not read {}: {error}", target.display()))?
    {
        let entry = entry.map_err(|error| format!("target entry failed: {error}"))?;
        let size = if entry
            .file_type()
            .map_err(|error| {
                format!("could not inspect {}: {error}", entry.path().display())
            })?
            .is_dir()
        {
            directory_size(&entry.path())?
        } else {
            entry
                .metadata()
                .map_err(|error| {
                    format!("could not inspect {}: {error}", entry.path().display())
                })?
                .len()
        };
        children.push((entry.file_name(), size));
    }
    children.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    for (name, size) in children.into_iter().take(12) {
        println!("  {:<22} {}", name.to_string_lossy(), format_bytes(size));
    }

    if used >= warn_bytes {
        println!(
            "WARNING: the persistent target exceeds its storage threshold; close Automexia and run `cargo purge`"
        );
    } else {
        println!("PASS: persistent build storage is below its warning threshold");
    }
    Ok(())
}

fn storage_health_summary() -> TaskResult {
    let target = canonical_target_dir()?;
    let used = directory_size(&target)?;
    let available = fs2::available_space(&target).map_err(|error| {
        format!(
            "could not query free space for {}: {error}",
            target.display()
        )
    })?;
    let warn =
        configured_gib("AUTOMEXIA_TARGET_WARN_GIB", DEFAULT_TARGET_WARN_GIB)? * GIB;
    println!("{}", storage_health_line(used, available));
    if used >= warn {
        println!(
            "storage warning    persistent target exceeds {}; close Automexia and run `cargo purge`",
            format_bytes(warn)
        );
    }
    Ok(())
}

fn directory_size(path: &Path) -> TaskResult<u64> {
    if !path.exists() {
        return Ok(0);
    }
    require(
        !path_is_reparse_point(path)?,
        &format!(
            "refusing to traverse symlink/reparse-point directory {}",
            path.display()
        ),
    )?;

    let mut total = 0u64;
    let mut pending = vec![path.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)
            .map_err(|error| format!("could not read {}: {error}", directory.display()))?
        {
            let entry =
                entry.map_err(|error| format!("directory entry failed: {error}"))?;
            let metadata = fs::symlink_metadata(entry.path()).map_err(|error| {
                format!("could not inspect {}: {error}", entry.path().display())
            })?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Ok(total)
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.2} GiB", bytes as f64 / GIB as f64)
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024 * 1024) as f64)
    } else if bytes >= 1024 {
        format!("{:.2} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn storage_health_line(used: u64, available: u64) -> String {
    format!(
        "storage            {} used, {} free (persistent Cargo target)",
        format_bytes(used),
        format_bytes(available)
    )
}

fn configured_gib(variable: &str, default: u64) -> TaskResult<u64> {
    match env::var(variable) {
        Ok(value) => value.parse::<u64>().map_err(|_| {
            format!("{variable} must be a non-negative integer number of GiB")
        }),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(format!("could not read {variable}: {error}")),
    }
}

fn ensure_free_space(path: &Path, required_gib: u64, purpose: &str) -> TaskResult {
    fs::create_dir_all(path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    let available = fs2::available_space(path).map_err(|error| {
        format!("could not query free space for {}: {error}", path.display())
    })?;
    let required = required_gib.saturating_mul(GIB);
    require(
        available >= required,
        &format!(
            "{purpose} requires at least {}; only {} is free on the target filesystem. Close Automexia and run `cargo purge`, free disk space, or select a larger CARGO_TARGET_DIR",
            format_bytes(required),
            format_bytes(available)
        ),
    )?;
    println!(
        "storage preflight  {} free for {purpose} (minimum {})",
        format_bytes(available),
        format_bytes(required)
    );
    Ok(())
}

struct VerificationTarget {
    parent: PathBuf,
    path: PathBuf,
    keep: bool,
    finished: bool,
}

impl VerificationTarget {
    fn prepare() -> TaskResult<Self> {
        require_native_wsl_workspace("the exhaustive verification gate")?;
        let parent = canonical_target_dir()?;
        ensure_free_space(
            &parent,
            configured_gib("AUTOMEXIA_VERIFY_MIN_FREE_GIB", DEFAULT_VERIFY_MIN_FREE_GIB)?,
            "the exhaustive isolated verification gate",
        )?;
        let generation = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
            .as_nanos();
        let name = verification_target_name(std::process::id(), generation);
        let path = verified_target_child(&parent, &name)?;
        fs::create_dir(&path).map_err(|error| {
            format!(
                "could not create verification target {}: {error}",
                path.display()
            )
        })?;
        fs::write(
            path.join(ACTIVE_CACHE_MARKER),
            std::process::id().to_string(),
        )
        .map_err(|error| format!("could not create verification cache lease: {error}"))?;
        let keep = environment_truthy("AUTOMEXIA_KEEP_VERIFY_TARGET");
        println!("verification target {ISOLATED_TARGET_LOG_LABEL}");
        println!("incremental         disabled for verification artifacts");
        Ok(Self {
            parent,
            path,
            keep,
            finished: false,
        })
    }

    fn finish(&mut self) -> TaskResult {
        let used = directory_size(&self.path)?;
        if self.keep {
            fs::remove_file(self.path.join(ACTIVE_CACHE_MARKER)).map_err(|error| {
                format!("could not release verification cache marker: {error}")
            })?;
            let name = self
                .path
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or(ISOLATED_TARGET_LOG_LABEL);
            println!(
                "verification target retained under the persistent Cargo target as {name} ({}) because AUTOMEXIA_KEEP_VERIFY_TARGET is set",
                format_bytes(used)
            );
            self.finished = true;
            return Ok(());
        }
        remove_verification_target(&self.parent, &self.path)?;
        println!(
            "PASS: removed isolated verification artifacts ({})",
            format_bytes(used)
        );
        self.finished = true;
        Ok(())
    }
}

impl Drop for VerificationTarget {
    fn drop(&mut self) {
        if !self.finished && !self.keep {
            let _ = remove_verification_target(&self.parent, &self.path);
        }
    }
}

fn remove_verification_target(parent: &Path, path: &Path) -> TaskResult {
    require(
        path.parent() == Some(parent)
            && path.file_name().is_some_and(is_verification_target_name),
        "refusing to remove a directory that is not a generated verification target",
    )?;
    if !path.exists() {
        return Ok(());
    }
    require(
        !path_is_reparse_point(path)?,
        "refusing to remove a symlink/reparse-point verification directory",
    )?;
    fs::remove_dir_all(path)
        .map_err(|error| format!("could not remove {}: {error}", path.display()))
}

fn verification_target_name(process_id: u32, generation: u128) -> String {
    format!("{VERIFICATION_TARGET_PREFIX}{process_id}-{generation}")
}

fn is_verification_target_name(name: &OsStr) -> bool {
    let Some(suffix) = name
        .to_str()
        .and_then(|name| name.strip_prefix(VERIFICATION_TARGET_PREFIX))
    else {
        return false;
    };
    let Some((process_id, generation)) = suffix.split_once('-') else {
        return false;
    };
    !process_id.is_empty()
        && !generation.is_empty()
        && process_id.bytes().all(|byte| byte.is_ascii_digit())
        && generation.bytes().all(|byte| byte.is_ascii_digit())
}

fn environment_truthy(variable: &str) -> bool {
    env::var(variable).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn with_verification_target<F>(task: F) -> TaskResult
where
    F: FnOnce(&Path) -> TaskResult,
{
    let mut target = VerificationTarget::prepare()?;
    let task_result = task(&target.path);
    let cleanup_result = target.finish();
    match (task_result, cleanup_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(task_error), Ok(())) => Err(task_error),
        (Ok(()), Err(cleanup_error)) => Err(cleanup_error),
        (Err(task_error), Err(cleanup_error)) => Err(format!(
            "{task_error}; verification cleanup also failed: {cleanup_error}"
        )),
    }
}

fn ready() -> TaskResult {
    println!(
        "Automexia local readiness: isolated policy/tests, persistent app build, and smoke"
    );
    complete_ci_gate()?;
    build_debug_app()?;
    smoke_debug_app()?;
    smoke_google_command()?;
    println!("PASS: Automexia is locally ready to run and submit");
    Ok(())
}

fn dev(app_args: &[String]) -> TaskResult {
    execute_launch_plan(LaunchMode::Verified, app_args)
}

fn run_app(app_args: &[String]) -> TaskResult {
    execute_launch_plan(LaunchMode::Incremental, app_args)
}

fn launch_plan(mode: LaunchMode) -> &'static [LaunchPhase] {
    match mode {
        LaunchMode::Verified => &[LaunchPhase::Ready, LaunchPhase::Launch],
        LaunchMode::Incremental => {
            &[LaunchPhase::Build, LaunchPhase::Smoke, LaunchPhase::Launch]
        }
    }
}

fn execute_launch_plan(mode: LaunchMode, app_args: &[String]) -> TaskResult {
    let plan = launch_plan(mode);
    println!(
        "Automexia {} launch workflow: {} phases; the window opens only after every preceding phase passes",
        match mode {
            LaunchMode::Verified => "verified",
            LaunchMode::Incremental => "incremental",
        },
        plan.len()
    );
    for (index, phase) in plan.iter().enumerate() {
        println!(
            "==> launch phase {}/{}: {}",
            index + 1,
            plan.len(),
            phase.description()
        );
        match phase {
            LaunchPhase::Ready => ready()?,
            LaunchPhase::Build => build_debug_app()?,
            LaunchPhase::Smoke => smoke_debug_app()?,
            LaunchPhase::Launch => launch_debug_app(app_args)?,
        }
    }
    Ok(())
}

fn build_debug_app() -> TaskResult {
    require_native_wsl_workspace("the persistent Automexia application build")?;
    let identity = product_identity()?;
    ensure_free_space(
        &cargo_target_dir(),
        configured_gib("AUTOMEXIA_BUILD_MIN_FREE_GIB", DEFAULT_BUILD_MIN_FREE_GIB)?,
        "the persistent Automexia application build",
    )?;
    launch_profile::build(&identity.package_name, &identity.executable)?;
    if cfg!(windows) {
        prepare_windows_runtime(
            debug_binary(&identity)
                .parent()
                .ok_or("debug binary has no parent directory")?,
            std::env::consts::ARCH,
        )?;
    }
    Ok(())
}

fn prepare_windows_runtime(destination: &Path, architecture: &str) -> TaskResult {
    let python = python_program()
        .ok_or("Python 3 is required to prepare the pinned Windows PTY runtime")?;
    let mut command = Command::new(python);
    command.current_dir(root());
    command.args([
        "tools/ci/windows_conpty_runtime.py",
        "prepare",
        "--architecture",
        architecture,
        "--destination",
    ]);
    command.arg(destination);
    if env::var("CARGO_NET_OFFLINE").is_ok_and(|value| value == "true" || value == "1") {
        command.arg("--offline");
    }
    run_command(command, "prepare pinned Windows PTY runtime")?;
    let mut editor = Command::new(
        python_program().ok_or("Python 3 is required to prepare the Windows editor")?,
    );
    editor
        .current_dir(root())
        .args([
            "tools/ci/windows_powershell_editor.py",
            "prepare",
            "--destination",
        ])
        .arg(destination);
    if env::var("CARGO_NET_OFFLINE").is_ok_and(|value| value == "true" || value == "1") {
        editor.arg("--offline");
    }
    run_command(editor, "prepare pinned Windows PowerShell editor")
}

fn debug_binary(identity: &ProductIdentity) -> PathBuf {
    let binary = if cfg!(windows) {
        format!("{}.exe", identity.executable)
    } else {
        identity.executable.clone()
    };
    cargo_target_dir().join("debug").join(binary)
}

fn release_binary_in(target_dir: &Path, target: &str, executable: &str) -> PathBuf {
    let binary = if target.contains("windows") {
        format!("{executable}.exe")
    } else {
        executable.to_owned()
    };
    target_dir.join(target).join("release").join(binary)
}

fn cargo_target_dir() -> PathBuf {
    // Cargo resolves a relative CARGO_TARGET_DIR from the invocation working
    // directory, which is inherited by every nested command we spawn.
    let invocation_directory = env::current_dir().unwrap_or_else(|_| root());
    resolve_target_dir(
        &invocation_directory,
        env::var_os("CARGO_TARGET_DIR").as_deref(),
    )
}

fn resolve_target_dir(
    invocation_directory: &Path,
    configured: Option<&OsStr>,
) -> PathBuf {
    match configured.map(PathBuf::from) {
        Some(path) if path.is_absolute() => path,
        Some(path) => invocation_directory.join(path),
        None => root().join("target"),
    }
}

fn canonical_target_dir() -> TaskResult<PathBuf> {
    let target = cargo_target_dir();
    fs::create_dir_all(&target)
        .map_err(|error| format!("could not create {}: {error}", target.display()))?;
    target
        .canonicalize()
        .map(normalize_canonical_path)
        .map_err(|error| format!("could not resolve {}: {error}", target.display()))
}

#[cfg(target_os = "windows")]
fn normalize_canonical_path(path: PathBuf) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    // std::fs::canonicalize returns a verbatim path on Windows. Rust accepts
    // it, but MSVC link.exe can misparse object paths below a verbatim
    // CARGO_TARGET_DIR and report LNK1181 for a phantom `.obj` input.
    const VERBATIM: &[u16] = &[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    const VERBATIM_UNC: &[u16] = &[
        b'\\' as u16,
        b'\\' as u16,
        b'?' as u16,
        b'\\' as u16,
        b'U' as u16,
        b'N' as u16,
        b'C' as u16,
        b'\\' as u16,
    ];
    let wide = path.as_os_str().encode_wide().collect::<Vec<_>>();
    if wide.starts_with(VERBATIM_UNC) {
        let mut normalized = vec![b'\\' as u16, b'\\' as u16];
        normalized.extend_from_slice(&wide[VERBATIM_UNC.len()..]);
        PathBuf::from(OsString::from_wide(&normalized))
    } else if wide.starts_with(VERBATIM) {
        PathBuf::from(OsString::from_wide(&wide[VERBATIM.len()..]))
    } else {
        path
    }
}

#[cfg(not(target_os = "windows"))]
fn normalize_canonical_path(path: PathBuf) -> PathBuf {
    path
}

fn verified_target_child(parent: &Path, name: &str) -> TaskResult<PathBuf> {
    require(
        Path::new(name).components().count() == 1,
        "target child name must be exactly one path component",
    )?;
    let child = parent.join(name);
    require(
        child.parent() == Some(parent) && child.file_name() == Some(OsStr::new(name)),
        "target child escaped its intended parent",
    )?;
    Ok(child)
}

fn path_is_reparse_point(path: &Path) -> TaskResult<bool> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
    if metadata.file_type().is_symlink() {
        return Ok(true);
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        Ok(metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }

    #[cfg(not(target_os = "windows"))]
    Ok(false)
}

fn stage_runtime_binary(
    identity: &ProductIdentity,
    build_binary: &Path,
) -> TaskResult<PathBuf> {
    let target = canonical_target_dir()?;
    // Earlier versions kept the copies in this child of the target, where a
    // running copy made `cargo clean` fail with "Access is denied".
    let legacy = verified_target_child(&target, RUNTIME_TARGET_NAME)?;
    let launch = launch_copies::locate(&target, RUNTIME_TARGET_NAME)?;
    launch_copies::prepare_directory(&launch)?;
    let runtime = launch.path.clone();

    if cfg!(windows) {
        prepare_windows_runtime(&runtime, std::env::consts::ARCH)?;
    }
    let reclaimed = launch_copies::reclaim_stale_copies(&runtime, &identity.executable)?;
    let swept =
        launch_copies::sweep_legacy_directory(&legacy, &runtime, &identity.executable)?;
    for line in
        launch_copies::report_lines(&launch, &reclaimed, swept.as_ref(), cfg!(windows))
    {
        println!("{line}");
    }

    let generation = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
        .as_millis();
    let filename = generation_binary_name(
        &identity.executable,
        std::process::id(),
        generation,
        cfg!(target_os = "windows"),
    );
    let staged = runtime.join(filename);
    fs::copy(build_binary, &staged).map_err(|error| {
        format!(
            "could not stage {} as {}: {error}",
            build_binary.display(),
            staged.display()
        )
    })?;
    Ok(staged)
}

fn generation_binary_name(
    executable: &str,
    process_id: u32,
    generation: u128,
    windows: bool,
) -> String {
    format!(
        "{executable}-{process_id}-{generation}{}",
        if windows { ".exe" } else { "" }
    )
}

fn smoke_debug_app() -> TaskResult {
    let identity = product_identity()?;
    let binary = debug_binary(&identity);
    require(
        binary.is_file(),
        "debug executable is missing from the persistent Cargo target",
    )?;
    println!("+ {PERSISTENT_DEBUG_BINARY_LOG_LABEL} --version");
    let output = Command::new(&binary)
        .arg("--version")
        .output()
        .map_err(|error| {
            format!("could not run the persistent debug executable: {error}")
        })?;
    require(
        output.status.success(),
        &format!(
            "{} --version exited with {}",
            identity.executable, output.status
        ),
    )?;
    let reported = String::from_utf8_lossy(&output.stdout);
    let expected = format!("{} {}", identity.executable, identity.version);
    require(
        reported.trim() == expected,
        &format!(
            "{} --version reported {:?}; expected {expected:?}",
            identity.executable,
            reported.trim()
        ),
    )?;
    println!("PASS: debug executable reports {expected}");
    Ok(())
}

fn smoke_google_command() -> TaskResult {
    let program =
        python_program().ok_or("Python 3 is required for native command smoke")?;
    let binary = debug_binary(&product_identity()?);
    let mut command = Command::new(program);
    command.current_dir(root()).args([
        OsStr::new("tools/ci/check_google_command_native.py"),
        OsStr::new("--binary"),
        binary.as_os_str(),
    ]);
    run_command(command, "native Google command smoke (offline preview)")
}

fn launch_debug_app(app_args: &[String]) -> TaskResult {
    let identity = product_identity()?;
    let build_binary = debug_binary(&identity);
    require(
        build_binary.is_file(),
        &format!("debug executable is missing: {}", build_binary.display()),
    )?;
    let binary = stage_runtime_binary(&identity, &build_binary)?;
    println!(
        "+ {}{}",
        binary.display(),
        if app_args.is_empty() {
            String::new()
        } else {
            format!(" {}", app_args.join(" "))
        }
    );
    let child = Command::new(&binary)
        .args(app_args)
        // Development launches use the repository-owned scripts in the child
        // session only. Normal launch must never write a PowerShell profile or
        // invoke an installation script as a side effect.
        .env(
            "AUTOMEXIA_SHELL_INTEGRATION_ROOT",
            root().join("shell-integration"),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            let _ = fs::remove_file(&binary);
            format!("could not launch {}: {error}", binary.display())
        })?;
    println!(
        "PASS: launched {} as process {} from {}; Cargo's build output remains unlocked",
        identity.executable,
        child.id(),
        display_relative_or_absolute(&binary)
    );
    Ok(())
}

fn check() -> TaskResult {
    with_verification_target(check_in)
}

fn check_in(target: &Path) -> TaskResult {
    pre_compile_checks()?;
    run_cargo_in(target, WORKSPACE_CHECK_ARGS)
}

fn pre_compile_checks() -> TaskResult {
    verify_all()?;
    run("cargo", &["fmt", "--all", "--", "--check"])?;
    run_quiet("cargo", &["metadata", "--locked", "--format-version", "1"])
}

fn verify_all() -> TaskResult {
    #[cfg(target_os = "linux")]
    test_ssh_integration()?;
    verify_identity()?;
    verify_provenance()?;
    verify_architecture()?;
    keybindings::verify()?;
    verify_phase_zero_assurance()?;
    package_check()
}

fn verify_phase_zero_assurance() -> TaskResult {
    let nextest = read(&root().join(".config/nextest.toml"))?;
    require(
        nextest.contains("required = \"0.9.137\"")
            && nextest.contains("flaky-result = \"fail\"")
            && nextest.contains("[profile.ci.junit]")
            && nextest.contains("[test-groups.native-pty]"),
        "Phase 0 Nextest version, flaky-result, JUnit, or resource-group policy is missing",
    )?;

    let qa = read(&root().join("tools/ci/qa.py"))?;
    let qa_process = read(&root().join("tools/ci/qa_process.py"))?;
    require(
        qa.contains("MAX_LOG_BYTES = 2 * 1024 * 1024")
            && qa.contains("MAX_BUNDLE_BYTES = 64 * 1024 * 1024")
            && qa.contains("dirty_fingerprint_sha256")
            && qa.contains("environment_dumped\": False")
            && qa.contains("{\".etl\", \".png\", \".info\"}")
            && qa.contains("timeout_seconds")
            && qa.contains("qa_process.run(")
            && qa_process.contains("terminate_pinned_group(process.pid)")
            && qa_process.contains("os.killpg(pid, signal.SIGKILL)")
            && qa_process.contains("pinned_exit_status(pid) is None")
            && qa_process.contains("_darwin_only_pinned_member(pid)")
            && qa_process.contains("AssignProcessToJobObject")
            && root().join("tools/ci/test_qa_process.py").is_file()
            && qa.contains("collect_host_manifest()")
            && qa.contains("AUTOMEXIA_NATIVE_RESOURCE_REPORT")
            && qa.contains("JUnit report exceeds the 8 MiB artifact ceiling")
            && qa.contains("def run_benchmark_matrix(")
            && qa.contains("shutil.rmtree(benchmark_target)")
            && root().join("tools/ci/test_qa.py").is_file(),
        "Phase 0 QA evidence lacks bounds, deadlines, host identity, self-tests, or private-artifact safety",
    )?;

    let cache = read(&root().join("tools/ci/dev_cache.py"))?;
    let assurance = read(&root().join("tools/ci/github_free_assurance.py"))?;
    let cargo_config = read(&root().join(".cargo/config.toml"))?;
    let workspace_manifest = read(&root().join("Cargo.toml"))?;
    require(
        cache.contains("SCOPES = (\"automatic\", \"tools\", \"worktrees\", \"all\")")
            && cache.contains("DEFAULT_GRACE_HOURS = 72")
            && cache.contains("def cache_lease(")
            && cache.contains("def process_is_active(")
            && cache.contains("refusing to remove a path outside the cache contract")
            && cache.contains("if candidate.current or candidate.leased or candidate.current_toolset")
            && assurance.contains("TOOL_CACHE_CONTRACT = \"shared-content-addressed-v1\"")
            && assurance.contains("def toolset_is_valid(")
            && assurance.contains("def quarantine_invalid_toolset(")
            && assurance.contains("# cargo xtask assurance pre-push")
            && assurance.contains("\"exit 0\\n\"")
            && cargo_config.contains("build-dir = \"{workspace-root}/target/build\"")
            && cargo_config.contains("auto-clean-frequency = \"1 day\"")
            && workspace_manifest.contains("[profile.debugging]")
            && workspace_manifest.contains("debug = \"line-tables-only\"")
            && root().join("tools/ci/test_dev_cache.py").is_file(),
        "Development cache ownership, integrity, cleanup, non-blocking push, or debug-profile policy is missing",
    )?;

    let ci = read(&root().join(".github/workflows/ci.yml"))?;
    let release_workflow = read(&root().join(".github/workflows/release.yml"))?;
    let nightly_workflow = read(&root().join(".github/workflows/nightly.yml"))?;
    let s2_workflow = read(&root().join(".github/workflows/s2-assurance.yml"))?;
    require(
        ci.contains("cargo-nextest@0.9.137")
            && ci.contains(
                "cargo nextest run --workspace --all-features --locked --profile ci",
            )
            && ci.contains("cargo test --workspace --all-features --doc --locked")
            && ci.contains("loom_channel_readiness")
            && ci.contains("--test loom_channel_registration")
            && qa.contains("\"loom_channel_registration\"")
            && ci.contains("RUSTFLAGS: --cfg loom --check-cfg=cfg(loom)")
            && ci.contains("python3 -m unittest discover -s tools/ci -p 'test_*.py'")
            && qa.contains("python-contract-mutations")
            && ci.contains("glslang-tools")
            && release_workflow.contains("glslang-tools")
            && nightly_workflow.contains("glslang-tools"),
        "CI/release workflows do not preserve Linux shader prerequisites, QA self-tests, pinned Nextest/JUnit, Cargo doctests, and Loom coverage",
    )?;

    let repository_validator = read(&root().join("tools/ci/validate_repository.py"))?;
    require(
        qa.contains("feature-test-reinforcement-mutations")
            && ci.contains("python tools/ci/check_feature_test_reinforcement.py")
            && ci.contains("python3 -m unittest discover -s tools/ci -p 'test_*.py'")
            && repository_validator.contains("validate_feature_test_reinforcement")
            && root()
                .join("tests/assurance/feature-test-reinforcement-v1.json")
                .is_file()
            && root()
                .join("tools/ci/check_feature_test_reinforcement.py")
                .is_file()
            && root()
                .join("tools/ci/test_feature_test_reinforcement.py")
                .is_file(),
        "Feature test reinforcement is not enforced by repository, QA, and hosted CI gates",
    )?;

    let performance_assurance = read(&root().join("tools/ci/performance_assurance.py"))?;
    let performance_tests = read(&root().join("tools/ci/test_performance_assurance.py"))?;
    let performance_policy =
        read(&root().join("tests/assurance/performance-ratchet-policy-v1.json"))?;
    let performance_baseline =
        read(&root().join("tests/fixtures/performance/s2-baseline-v1.json"))?;
    let visual_diff = read(&root().join("tools/xtask/src/visual_diff.rs"))?;
    let visual_policy = read(&root().join("tests/assurance/visual-diff-policy-v1.json"))?;
    require(
        performance_assurance.contains("EXPECTED_THRESHOLDS")
            && performance_assurance.contains("EXPECTED_POLICY_SHA256")
            && performance_assurance.contains("def collect_native_resource(")
            && performance_assurance.contains("def validate_candidate_context(")
            && performance_assurance.contains("def validate_active_baseline_context(")
            && performance_assurance.contains("def _discover_criterion_results(")
            && performance_assurance.contains("def merge_candidate_evidence(")
            && performance_assurance.contains("def build_baseline(")
            && performance_assurance.contains("require_clean_source(")
            && performance_assurance.contains("validate-baseline")
            && performance_assurance.contains("--require-active")
            && performance_tests.contains("test_latency_and_memory_thresholds_fail_above_exact_limits")
            && performance_tests.contains("test_reviewed_baseline_builder_requires_exact_complete_daily_evidence")
            && performance_tests.contains("test_candidate_is_fresh_and_bound_to_the_exact_source_commit")
            && performance_tests.contains("test_criterion_requires_bounded_repeated_samples_and_narrow_confidence")
            && performance_policy.contains("\"latency_percent\": 5.0")
            && performance_policy.contains("\"memory_percent\": 10.0")
            && performance_policy.contains("\"minimum_consecutive_days\": 30")
            && performance_baseline.contains("\"status\": \"collecting\"")
            && qa.contains("performance-assurance-mutations")
            && qa.contains("run_dir / \"benchmark-target\"")
            && ci.contains("python3 -m unittest discover -s tools/ci -p 'test_*.py'")
            && nightly_workflow.contains("performance-controlled-windows")
            && nightly_workflow.contains("retention-days: 90")
            && nightly_workflow.contains("--operator")
            && nightly_workflow.contains("--expected-commit")
            && release_workflow.contains("Enforce the active S2 latency and memory ratchet")
            && release_workflow.contains("--operator")
            && release_workflow.contains("--expected-commit")
            && release_workflow.contains("--require-active")
            && s2_workflow.contains("name: S2 controlled activation")
            && s2_workflow.contains("validate-baseline")
            && s2_workflow.contains("--expected-source-commit")
            && s2_workflow.contains("retention-days: 90")
            && visual_diff.contains("MAX_PIXELS: u64 = 40_000_000")
            && visual_diff.contains("MAX_MASKS: usize = 32")
            && visual_policy.contains("\"max_channel_delta\": 0")
            && visual_policy.contains("\"max_changed_pixel_ratio\": 0.0")
            && visual_policy.contains("\"masks\": []")
            && visual_diff.contains("repository_policy_rejects_one_changed_channel_in_one_pixel"),
        "S1/S2 visual, benchmark, source binding, baseline review, waiver, nightly, activation, or fail-closed release assurance drifted",
    )?;

    let free_plan_contract =
        read(&root().join(".github/scripts/check_free_plan_contract.py"))?;
    require(
        !root().join(".github/workflows/codeql.yml").exists()
            && free_plan_contract.contains("EXPECTED_WORKFLOWS")
            && free_plan_contract.contains("private GitHub environments are unavailable")
            && free_plan_contract.contains("forbidden/stale workflow exists")
            && ci.contains("check_free_plan_contract.py")
            && ci.contains("SHELLCHECK_VERSION: '0.11.0'")
            && ci.contains(
                "\"$RUNNER_TEMP/actionlint\" -color -shellcheck \"$RUNNER_TEMP/shellcheck\"",
            )
            && ci.contains("zizmor"),
        "GitHub-Free/private static-analysis policy must reject paid-only CodeQL and environment workflows while retaining pinned actionlint, ShellCheck, and offline zizmor checks",
    )?;
    require(
        nightly_workflow.contains("cargo +nightly-2026-08-25 fuzz run")
            && nightly_workflow.contains("--component rust-src")
            && nightly_workflow.contains("sanitizer:")
            && nightly_workflow.contains("- address")
            && nightly_workflow.contains("- thread")
            && nightly_workflow.contains("MIRIFLAGS: -Zmiri-disable-isolation")
            && nightly_workflow.contains("timeout-minutes: 30")
            && nightly_workflow.contains("--locked simd_utf8::tests")
            && nightly_workflow.contains("--locked simd_base64::tests")
            && nightly_workflow.contains("--locked performer::parser::tests")
            && nightly_workflow.contains("test_temp_file_transmission_medium")
            && nightly_workflow.contains("--target x86_64-unknown-linux-gnu")
            && nightly_workflow.contains("go install github.com/goreleaser/nfpm/v2/cmd/nfpm@v2.43.4")
            && nightly_workflow.contains("$(go env GOPATH)/bin")
            && release_workflow.contains("go install github.com/goreleaser/nfpm/v2/cmd/nfpm@v2.43.4")
            && release_workflow.contains("$(go env GOPATH)/bin"),
        "Nightly/release workflows must use the pinned nightly GNU-target libFuzzer, install sanitizer std sources, enforce the bounded Miri suite and timeout, preserve both sanitizer configurations, and expose the pinned Go-based nFPM tool",
    )?;
    require(
        nightly_workflow.contains(
            "cargo +nightly-2026-08-25 test -p automexia-extension-runtime --lib --locked -Zbuild-std --target x86_64-unknown-linux-gnu -- --skip loom_models",
        ),
        "ASan/TSan must exercise bounded extension worker lifecycle tests without running Loom's scheduler model",
    )?;
    let pty_manifest = read(&root().join("teletypewriter/Cargo.toml"))?;
    require(
        nightly_workflow.contains(
            "cargo bench -p automexia-terminal -p rio-vt -p corcovado -p teletypewriter -p automexia-connectivity -p automexia-command-productivity -p automexia-devops-ssh -p automexia-keybindings --no-run --locked",
        )
            && qa.contains("\"benchmark-image\": 7200")
            && qa.contains("\"benchmark-image\"")
            && qa.contains("\"image_preview\"")
            && root()
                .join("apps/automexia-terminal/benches/image_preview.rs")
                .is_file()
            && qa.contains("\"benchmark-pty\": 7200")
            && qa.contains("\"benchmark-pty\"")
            && qa.contains("\"teletypewriter\"")
            && qa.contains("\"pty_io\"")
            && qa.contains("\"benchmark-ssh-inventory\": 7200")
            && qa.contains("\"benchmark-ssh-inventory\"")
            && qa.contains("\"automexia-devops-ssh\"")
            && qa.contains("\"openssh_inventory\"")
            && qa.contains("\"benchmark-quick-actions\": 7200")
            && qa.contains("\"benchmark-quick-actions\"")
            && qa.contains("\"automexia-command-productivity\"")
            && qa.contains("\"quick_actions\"")
            && root()
                .join("automexia-command-productivity/benches/quick_actions.rs")
                .is_file()
            && qa.contains("\"benchmark-quick-action-store\": 7200")
            && qa.contains("\"benchmark-quick-action-store\"")
            && qa.contains("\"quick_action_store\"")
            && root()
                .join("apps/automexia-terminal/benches/quick_action_store.rs")
                .is_file()
            && qa.contains("\"benchmark-keybindings\": 7200")
            && qa.contains("\"benchmark-keybindings\"")
            && qa.contains("\"automexia-keybindings\"")
            && qa.contains("\"registry\"")
            && root()
                .join("automexia-keybindings/benches/registry.rs")
                .is_file()
            && pty_manifest.contains("name = \"pty_io\"")
            && root().join("teletypewriter/benches/pty_io.rs").is_file(),
        "Every declared controlled benchmark must compile nightly and execute with a bounded controlled-QA timeout",
    )?;

    let simd_utf8 = read(&root().join("rio-vt/src/simd_utf8.rs"))?;
    let simd_base64 = read(&root().join("rio-vt/src/simd_base64.rs"))?;
    let parser = read(&root().join("rio-vt/src/performer/parser/mod.rs"))?;
    require(
        simd_utf8.contains("cfg(any(target_arch = \"wasm32\", miri))")
            && simd_base64.contains("cfg(any(target_arch = \"wasm32\", miri))")
            && parser.contains("cfg(any(target_arch = \"wasm32\", miri))")
            && simd_utf8.contains("cfg(all(not(target_arch = \"wasm32\"), not(miri)))")
            && simd_base64.contains("cfg(all(not(target_arch = \"wasm32\"), not(miri)))")
            && parser.contains("cfg(all(not(target_arch = \"wasm32\"), not(miri)))"),
        "Miri must use scalar UTF-8, base64, and parser transcode paths instead of unsupported native simdutf FFI",
    )?;
    for source in [
        "rio-window/src/platform_impl/macos/app.rs",
        "rio-window/src/platform_impl/macos/app_delegate.rs",
        "rio-window/src/platform_impl/macos/view.rs",
        "rio-window/src/platform_impl/macos/window.rs",
        "rio-window/src/platform_impl/macos/window_delegate.rs",
    ] {
        let contents = read(&root().join(source))?;
        require(
            contents.contains("define_class!")
                && contents.contains("#[unsafe(super(")
                && !contents.contains("declare_class!")
                && !contents.contains("DeclaredClass"),
            &format!("{source} does not use the objc2 0.6 class-definition contract"),
        )?;
    }

    let app_manifest = read(&root().join("apps/automexia-terminal/Cargo.toml"))?;
    let channel_manifest = read(&root().join("corcovado/Cargo.toml"))?;
    require(
        app_manifest.contains("insta = { workspace = true }")
            && app_manifest.contains("proptest = { workspace = true }")
            && channel_manifest.contains("loom = { workspace = true }")
            && root()
                .join("apps/automexia-terminal/proptest-regressions/layout/compute_tests.txt")
                .is_file()
            && root()
                .join("corcovado/tests/loom_channel_readiness.rs")
                .is_file()
            && root()
                .join("corcovado/tests/loom_channel_registration.rs")
                .is_file(),
        "Phase 0 property/snapshot/model dependencies or persisted regressions are missing",
    )?;

    let appverifier = read(&root().join("tests/integration/appverifier-windows.ps1"))?;
    require(
        appverifier.contains("IsInRole")
            && appverifier.contains("refusing to overwrite maintainer-owned state")
            && appverifier.contains("finally")
            && appverifier.contains("-disable '*'")
            && appverifier.contains("-delete settings")
            && appverifier.contains("automexia.exe")
            && appverifier.contains("'/faults'")
            && appverifier.contains("MaximumVerifierLogBytes")
            && appverifier.contains("AUTOMEXIA_S1_BASICS_START")
            && appverifier.contains("AUTOMEXIA_S1_LOW_RESOURCE_START"),
        "Application Verifier wrapper lacks preflight refusal, exact target, bounded Basics/low-resource phases, failure detection, or guaranteed cleanup",
    )?;
    let visual_hooks =
        read(&root().join("apps/automexia-terminal/src/automexia/visual_test_hooks.rs"))?;
    let runtime = read(&root().join("apps/automexia-terminal/src/automexia/runtime.rs"))?;
    let s1_validator = read(&root().join("tools/ci/s1_assurance.py"))?;
    let s1_policy = read(&root().join("tests/assurance/s1-assurance-policy-v1.json"))?;
    let s1_workflow = read(&root().join(".github/workflows/s1-assurance.yml"))?;
    require(
        app_manifest.contains("visual-test-hooks = [\"native-gui-test-hooks\"]")
            && visual_hooks.contains("s1-standard-v1")
            && visual_hooks.contains("animations_enabled")
            && runtime.contains("visual_test_snapshot")
            && s1_validator.contains("require_complete")
            && s1_validator.contains("current_source_commit")
            && s1_policy.contains("accessibility-linux-wayland-orca")
            && s1_workflow.contains("--require-complete")
            && s1_workflow.contains("--expected-commit $env:GITHUB_SHA"),
        "S1 assurance lacks deterministic visual fixtures or a complete commit-bound native/visual/resource/accessibility release contract",
    )?;
    let wpr = read(&root().join("tests/integration/wpr-windows.ps1"))?;
    require(
        wpr.contains("IsInRole")
            && wpr.contains("finally")
            && wpr.contains("-cancel")
            && wpr.contains("MaximumTraceBytes")
            && wpr.contains("DeleteTraceAfterManifest")
            && wpr.contains("automexia.exe"),
        "WPR wrapper lacks elevation/exact-target checks, trace bounds, or guaranteed cancellation",
    )?;
    let native_resize =
        read(&root().join("tests/integration/resize-stress-windows.ps1"))?;
    let native_window_locator =
        read(&root().join("tests/integration/windows-native-window-locator.cs"))?;
    require(
        native_resize.contains("BitBlt(")
            && native_resize.contains("ClientToScreen")
            && native_resize.contains("SetThreadDpiAwarenessContext")
            && native_resize.contains("SetCaptureTopmost")
            && native_resize.contains("CaptureClientRegionStats")
            && native_resize.contains("overlay_rect")
            && native_resize.contains("MeanLuminance -ge 20")
            && native_resize.contains("[switch]$UseCpuRenderer")
            && native_resize.contains("VisibleApplicationWindows")
            && native_resize.contains("[string]$FrameCapture")
            && native_resize.contains("[string]$TypographyCapture")
            && native_resize.contains("typography_frame = [ordered]@{")
            && native_resize.contains("font_size - 18.0")
            && native_resize.contains("line_height - 1.22")
            && native_resize.contains("$frameDeadline = [DateTime]::UtcNow.AddSeconds(5)")
            && native_resize.contains("DistinctColorBuckets -ge 8")
            && native_resize.contains("did not settle within 5 seconds")
            && native_resize.contains("settle_milliseconds = $frameStopwatch.ElapsedMilliseconds")
            && native_resize.contains("painted_frame = [ordered]@{")
            && native_window_locator.contains("EnumWindows")
            && native_window_locator.contains("IsWindowVisible")
            && native_window_locator.contains("Winit Thread Event Target")
            && native_window_locator.contains("title.Length > 0")
            && native_window_locator.contains("rect.Right - rect.Left >= 100"),
        "Windows resize stress lacks reliable application-HWND discovery, GPU/CPU preview pixel fidelity, strict bounded painted-frame settling, or explicit private artifact control",
    )?;
    require(
        root().join("docs/ACCESSIBILITY.md").is_file()
            && root()
                .join("docs/adr/0013-renderer-independent-accessibility-model.md")
                .is_file(),
        "Phase 0 accessibility baseline or v0.5 model ADR is missing",
    )?;

    println!("PASS: Phase 0 assurance tooling and evidence contracts are present");
    Ok(())
}

fn ci() -> TaskResult {
    complete_ci_gate()
}

fn qa(bundle: bool) -> TaskResult {
    automatic_cache_gc()?;
    require_native_wsl_workspace("the Phase 0 QA evidence gate")?;
    let program =
        python_program().ok_or("Python 3 is required for the QA evidence runner")?;
    let mut command = Command::new(program);
    command
        .arg("tools/ci/qa.py")
        .arg("--full")
        .current_dir(root());
    if bundle {
        command.arg("--bundle");
    }
    let result = run_command(command, "Phase 0 QA evidence runner");
    if result.is_ok() {
        automatic_cache_gc()?;
    }
    result
}

fn complete_ci_gate() -> TaskResult {
    automatic_cache_gc()?;
    doctor()?;
    run_python("tools/ci/validate_repository.py")?;
    validate_shell_integrations()?;
    run_python("tools/ci/test_cmd_prompt.py")?;
    run_python("tools/ci/test_windows_conpty_runtime.py")?;
    run_python("tools/ci/test_package_contents.py")?;
    run_python("tools/ci/test_windows_installer_branding.py")?;
    run_python("tools/ci/test_windows_runtime_dependencies.py")?;
    run_python("tools/ci/test_release_runtime.py")?;
    run_python("tools/ci/test_release_identity.py")?;
    run_python("tools/ci/test_release_manifest.py")?;
    with_verification_target(ci_in)?;
    run_command(
        cargo_deny_command(),
        "cargo deny --locked --color never check --hide-inclusion-graph",
    )?;
    automatic_cache_gc()
}

fn cargo_deny_command() -> Command {
    let mut command = Command::new("cargo");
    command
        .args([
            "deny",
            "--locked",
            "--color",
            "never",
            "check",
            "--hide-inclusion-graph",
        ])
        .current_dir(root());
    #[cfg(target_os = "windows")]
    if env::var_os("GIT_CONFIG_COUNT").is_none() {
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.sslBackend")
            .env("GIT_CONFIG_VALUE_0", "schannel");
    }
    command
}

#[cfg(target_os = "windows")]
fn validate_shell_integrations() -> TaskResult {
    run(
        "powershell.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "tools/ci/test_powershell.ps1",
        ],
    )
}

#[cfg(not(target_os = "windows"))]
fn validate_shell_integrations() -> TaskResult {
    run("bash", &["tools/ci/test_shell_sources.sh"])
}

fn ci_in(target: &Path) -> TaskResult {
    println!("==> verification phase 1/3: policy, metadata, and formatting checks");
    pre_compile_checks()?;
    println!("==> verification phase 2/3: warning-denied all-target Clippy");
    run_cargo_in(target, LOCAL_CI_CARGO_PHASES[0])?;
    println!(
        "==> verification phase 3/3: workspace tests (a cold isolated target can compile for several minutes)"
    );
    run_cargo_summarized_in(
        target,
        LOCAL_CI_CARGO_PHASES[1],
        "workspace unit, integration, and documentation tests passed",
    )
}

fn test_conformance() -> TaskResult {
    run(
        "cargo",
        &[
            "test",
            "-p",
            "automexia-terminal",
            "-p",
            "rio-vt",
            "-p",
            "rio-backend",
            "-p",
            "rio-window",
            "-p",
            "rio-fonts",
            "-p",
            "sugarloaf",
            "-p",
            "teletypewriter",
            "--locked",
        ],
    )
}

fn parse_fuzz_seconds(value: &str) -> TaskResult<u64> {
    let seconds = value
        .parse::<u64>()
        .map_err(|_| "--seconds must be an integer from 1 through 86400")?;
    if !(1..=86_400).contains(&seconds) {
        return Err("--seconds must be an integer from 1 through 86400".into());
    }
    Ok(seconds)
}

fn test_image_rendering(native_gui: bool) -> TaskResult {
    run("cargo", &["test", "-p", "automexia-image", "--locked"])?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "sugarloaf",
            "--lib",
            "--locked",
            "image_overlay_tests",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "sugarloaf",
            "--lib",
            "--locked",
            "texture_budget_tests",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "automexia-terminal",
            "--bin",
            "automexia",
            "--locked",
            "image_preview",
            "--",
            "--test-threads=1",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "rio-vt",
            "--lib",
            "--features",
            "graphics",
            "--locked",
        ],
    )?;
    run(
        "cargo",
        &["test", "-p", "rio-backend", "--lib", "--locked", "graphics"],
    )?;
    run(
        "cargo",
        &[
            "check",
            "-p",
            "automexia-terminal",
            "--bench",
            "image_preview",
            "--locked",
        ],
    )?;

    if native_gui {
        test_resize_stress(true)?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn image_decoder_fuzz_wsl_script(seconds: u64) -> String {
    format!(
        concat!(
            "set -euo pipefail; ",
            "command -v rustup >/dev/null 2>&1 || ",
            "{{ echo 'rustup is required inside WSL' >&2; exit 2; }}; ",
            "source_root=$1; ",
            "test -d \"$source_root\" || ",
            "{{ echo 'the translated Automexia source root is unavailable' >&2; exit 2; }}; ",
            "command -v tar >/dev/null 2>&1 || ",
            "{{ echo 'tar is required inside WSL' >&2; exit 2; }}; ",
            "rustup toolchain install nightly --profile minimal; ",
            "if ! cargo +nightly fuzz --version >/dev/null 2>&1; then ",
            "cargo install cargo-fuzz --version 0.13.1 --locked; ",
            "fi; ",
            "fuzz_workspace=$(mktemp -d /tmp/automexia-image-fuzz.XXXXXX); ",
            "trap 'rm -rf -- \"$fuzz_workspace\"' EXIT INT TERM; ",
            "mkdir -p \"$fuzz_workspace/source\" \"$fuzz_workspace/target\" \"$fuzz_workspace/corpus\"; ",
            "tar -C \"$source_root\" --exclude='./.git' --exclude='./target' ",
            "--exclude='./fuzz/target' --exclude='./fuzz/corpus' ",
            "--exclude='./fuzz/artifacts' -cf - . | ",
            "tar -C \"$fuzz_workspace/source\" -xf -; ",
            "cd \"$fuzz_workspace/source\"; ",
            "CARGO_BUILD_BUILD_DIR=\"$fuzz_workspace/target/build\" ",
            "CARGO_TARGET_DIR=\"$fuzz_workspace/target\" cargo +nightly fuzz run ",
            "image_decoder \"$fuzz_workspace/corpus\" -- ",
            "-max_total_time={} -rss_limit_mb=768 -timeout=15"
        ),
        seconds
    )
}

#[cfg(target_os = "windows")]
fn test_image_decoder_fuzz(seconds: u64) -> TaskResult {
    // cargo-fuzz/libFuzzer is officially supported on Unix-like hosts, not
    // native Windows. Route Windows contributors through WSL instead of
    // relying on an unsupported clang_rt.asan_dynamic DLL search.
    let output = Command::new("wsl.exe")
        .args(["--exec", "wslpath", "-a", "-u"])
        .arg(root())
        .output()
        .map_err(|error| {
            format!(
                "could not start WSL for the decoder fuzz campaign: {error}. Install WSL and a Linux distribution"
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "WSL could not translate the repository path ({}). Install or repair a default WSL distribution",
            output.status
        ));
    }
    let wsl_root = String::from_utf8(output.stdout)
        .map_err(|_| "wslpath returned a non-UTF-8 repository path")?;
    let wsl_root = wsl_root.trim();
    if wsl_root.is_empty() {
        return Err("wslpath returned an empty repository path".into());
    }

    let script = image_decoder_fuzz_wsl_script(seconds);
    let mut command = Command::new("wsl.exe");
    command
        .arg("--cd")
        .arg(wsl_root)
        .args(["--exec", "bash", "-lc"])
        .arg(script)
        .arg("automexia-image-fuzz")
        .arg(wsl_root);
    run_command(
        command,
        "nightly image-decoder fuzz campaign through supported WSL libFuzzer",
    )
}

#[cfg(not(target_os = "windows"))]
fn test_image_decoder_fuzz(seconds: u64) -> TaskResult {
    let mut rustup = Command::new("rustup");
    rustup.args(["toolchain", "install", "nightly", "--profile", "minimal"]);
    run_command(rustup, "install/update the nightly fuzz toolchain")?;

    let fuzz_available = Command::new("cargo")
        .args(["+nightly", "fuzz", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !fuzz_available {
        let mut install = Command::new("cargo");
        install.args(["install", "cargo-fuzz", "--version", "0.13.1", "--locked"]);
        run_command(install, "install pinned cargo-fuzz 0.13.1")?;
    }

    let workspace = tempfile::Builder::new()
        .prefix("automexia-image-fuzz-")
        .tempdir()
        .map_err(|error| {
            format!("could not create disposable image-fuzz workspace: {error}")
        })?;
    let target = workspace.path().join("target");
    let corpus = workspace.path().join("corpus");
    fs::create_dir_all(&target)
        .map_err(|error| format!("could not create disposable fuzz target: {error}"))?;
    fs::create_dir_all(&corpus)
        .map_err(|error| format!("could not create disposable fuzz corpus: {error}"))?;
    let mut fuzz = cargo_command(&target, &["+nightly", "fuzz", "run", "image_decoder"]);
    fuzz.arg(&corpus).args([
        "--",
        &format!("-max_total_time={seconds}"),
        "-rss_limit_mb=768",
        "-timeout=15",
    ]);
    run_command(fuzz, "nightly image-decoder fuzz campaign")
}

fn run_resize_regressions(
    mut run_suite: impl FnMut(&[&str]) -> TaskResult,
) -> TaskResult {
    run_suite(&[
        "test",
        "-p",
        "rio-vt",
        "--lib",
        "--locked",
        "resize_stress",
        "--",
        "--nocapture",
    ])?;
    // Integration tests are separate binaries: the library name filter cannot
    // exercise a live shell or the captured repaint that originally escaped it.
    run_suite(&[
        "test",
        "-p",
        "rio-vt",
        "--locked",
        "--test",
        "resize_repaint",
        "--test",
        "live_resize",
        "--test",
        "pane_editor_resize",
        "--",
        "--nocapture",
    ])
}

fn test_resize_stress(native_gui: bool) -> TaskResult {
    run_resize_regressions(|args| run("cargo", args))?;

    if !native_gui {
        return Ok(());
    }

    if !cfg!(target_os = "windows") {
        return Err(
            "test resize-stress --native-gui is currently supported on Windows".into(),
        );
    }

    run(
        "cargo",
        &[
            "build",
            "-p",
            "automexia-terminal",
            "--locked",
            "--features",
            "visual-test-hooks,wgpu",
        ],
    )?;
    let identity = product_identity()?;
    let binary = debug_binary(&identity);
    prepare_windows_runtime(
        binary.parent().ok_or("native GUI binary has no parent")?,
        std::env::consts::ARCH,
    )?;
    let binary = binary.to_str().ok_or_else(|| {
        format!(
            "native GUI test binary path is not UTF-8: {}",
            binary.display()
        )
    })?;
    let report_directory = tempfile::Builder::new()
        .prefix("automexia-native-image-")
        .tempdir()
        .map_err(|error| {
            format!("could not create disposable native image evidence: {error}")
        })?;
    let requested_report = env::var_os("AUTOMEXIA_NATIVE_RESOURCE_REPORT");
    if requested_report
        .as_ref()
        .is_some_and(|report| report.is_empty())
    {
        return Err("AUTOMEXIA_NATIVE_RESOURCE_REPORT cannot be empty".into());
    }
    let requested_report_path = requested_report.as_ref().map(PathBuf::from);
    let modal_capture_directory = requested_report_path
        .as_ref()
        .and_then(|report| report.parent())
        .map(|parent| parent.join("modal-captures"));
    let typography_capture_directory = requested_report_path
        .as_ref()
        .and_then(|report| report.parent())
        .map(|parent| parent.join("typography-captures"));
    let result_capture_directory = requested_report_path
        .as_ref()
        .and_then(|report| report.parent())
        .map(|parent| parent.join("result-captures"));
    if let Some(directory) = typography_capture_directory.as_ref() {
        fs::create_dir_all(directory).map_err(|error| {
            format!(
                "could not create native typography capture directory {}: {error}",
                directory.display()
            )
        })?;
    }
    if let Some(directory) = result_capture_directory.as_ref() {
        fs::create_dir_all(directory).map_err(|error| {
            format!(
                "could not create native command-result capture directory {}: {error}",
                directory.display()
            )
        })?;
    }
    let wgpu_typography_capture = typography_capture_directory
        .as_ref()
        .map(|directory| directory.join("workspace-wgpu.png"));
    let cpu_typography_capture = typography_capture_directory
        .as_ref()
        .map(|directory| directory.join("workspace-cpu.png"));
    let wgpu_result_capture = result_capture_directory
        .as_ref()
        .map(|directory| directory.join("command-result-wgpu.png"));
    let cpu_result_capture = result_capture_directory
        .as_ref()
        .map(|directory| directory.join("command-result-cpu.png"));
    let wgpu_report = requested_report_path
        .clone()
        .unwrap_or_else(|| report_directory.path().join("wgpu.json"));
    let cpu_report = report_directory.path().join("cpu.json");
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "tests/integration/resize-stress-windows.ps1",
            "-Binary",
            binary,
        ])
        .arg("-ResourceReport")
        .arg(&wgpu_report)
        .current_dir(root());
    if let Some(capture_directory) = modal_capture_directory.as_ref() {
        command.arg("-ModalCaptureDirectory").arg(capture_directory);
    }
    if let Some(capture) = wgpu_typography_capture.as_ref() {
        command.arg("-TypographyCapture").arg(capture);
    }
    if let Some(capture) = wgpu_result_capture.as_ref() {
        command.arg("-ResultCapture").arg(capture);
    }
    run_command(command, "native Windows WGPU GUI resize stress")?;

    // The CPU fallback has a separate compositor and pass ordering. Run the
    // same real-window/pixel-fidelity contract there as well so a present but
    // card-obscured preview cannot regress unnoticed.
    let mut cpu_command = Command::new("powershell.exe");
    cpu_command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "tests/integration/resize-stress-windows.ps1",
            "-Binary",
            binary,
            "-UseCpuRenderer",
        ])
        .arg("-ResourceReport")
        .arg(&cpu_report)
        .current_dir(root());
    if let Some(capture_directory) = modal_capture_directory.as_ref() {
        cpu_command
            .arg("-ModalCaptureDirectory")
            .arg(capture_directory);
    }
    if let Some(capture) = cpu_typography_capture.as_ref() {
        cpu_command.arg("-TypographyCapture").arg(capture);
    }
    if let Some(capture) = cpu_result_capture.as_ref() {
        cpu_command.arg("-ResultCapture").arg(capture);
    }
    run_command(cpu_command, "native Windows CPU GUI resize stress")?;
    for cpu in [false, true] {
        let mut recovery = Command::new("powershell.exe");
        recovery.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "tests/integration/resize-stress-windows.ps1",
            "-Binary",
            binary,
            "-SessionRecoveryOnly",
        ]);
        if cpu {
            recovery.arg("-UseCpuRenderer");
        }
        recovery.current_dir(root());
        run_command(recovery, "native workspace crash recovery")?;
    }

    verify_native_image_backend_equivalence(&wgpu_report, &cpu_report)?;
    // Exercise the actual settings controls against retained ordinary/table
    // output in isolated fresh sessions on both compositor implementations.
    for (scenario, switch) in [
        ("theme-gallery", "-ThemeGalleryOnly"),
        ("named-profiles", "-NamedProfilesOnly"),
        ("tag-shapes", "-TagShapesOnly"),
        ("output-colors", "-OutputColorsOnly"),
        ("command-input-colors", "-CommandInputColorsOnly"),
        ("clear-shortcut", "-ClearShortcutOnly"),
    ] {
        for renderer in ["wgpu", "cpu"] {
            let report = report_directory
                .path()
                .join(format!("{scenario}-{renderer}.json"));
            let mut command = Command::new("powershell.exe");
            command
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-File",
                    "tests/integration/resize-stress-windows.ps1",
                    "-Binary",
                    binary,
                    switch,
                ])
                .arg("-ResourceReport")
                .arg(&report)
                .current_dir(root());
            if renderer == "cpu" {
                command.arg("-UseCpuRenderer");
            }
            if let Some(directory) = result_capture_directory.as_ref() {
                command
                    .arg("-ResultCapture")
                    .arg(directory.join(format!("{scenario}-{renderer}.png")));
                if matches!(
                    scenario,
                    "tag-shapes" | "command-input-colors" | "clear-shortcut"
                ) {
                    command
                        .arg("-ModalCaptureDirectory")
                        .arg(directory.join(format!("{scenario}-{renderer}")));
                }
            }
            if matches!(scenario, "command-input-colors" | "clear-shortcut") {
                if let Some(distro) = env::var_os("AUTOMEXIA_NATIVE_WSL_DISTRO") {
                    command.arg("-CommandInputWslDistro").arg(distro);
                }
            }
            run_command(command, &format!("native {scenario} {renderer}"))?;
        }
    }
    Ok(())
}

fn verify_native_image_backend_equivalence(wgpu: &Path, cpu: &Path) -> TaskResult {
    fn report(path: &Path) -> Result<serde_json::Value, String> {
        let bytes = fs::read(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("could not parse {}: {error}", path.display()))
    }
    fn metric(value: &serde_json::Value, name: &str) -> Result<f64, String> {
        value
            .pointer(&format!("/image_preview_pixels/{name}"))
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| format!("native image report is missing numeric {name}"))
    }

    let wgpu = report(wgpu)?;
    let cpu = report(cpu)?;
    for name in ["width", "height", "sample_count"] {
        require(
            metric(&wgpu, name)? == metric(&cpu, name)?,
            &format!("WGPU and CPU preview {name} differ"),
        )?;
    }
    let mean_delta =
        (metric(&wgpu, "mean_luminance")? - metric(&cpu, "mean_luminance")?).abs();
    let spread_delta =
        (metric(&wgpu, "luminance_spread")? - metric(&cpu, "luminance_spread")?).abs();
    let bright_delta =
        (metric(&wgpu, "bright_ratio")? - metric(&cpu, "bright_ratio")?).abs();
    require(
        mean_delta <= 24.0 && spread_delta <= 40.0 && bright_delta <= 0.15,
        &format!(
            "WGPU/CPU preview pixels diverged: mean={mean_delta:.2}, spread={spread_delta:.2}, bright-ratio={bright_delta:.3}"
        ),
    )?;
    println!(
        "PASS: WGPU/CPU preview pixels agree within controlled tolerance (mean {mean_delta:.2}, spread {spread_delta:.2}, bright ratio {bright_delta:.3})"
    );
    Ok(())
}

fn test_session_clone(native: Option<&str>) -> TaskResult {
    run(
        "cargo",
        &[
            "test",
            "-p",
            "automexia-terminal",
            "--locked",
            "context::launch::tests",
            "--",
            "--nocapture",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "automexia-terminal",
            "--locked",
            "clone_",
            "--",
            "--nocapture",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "-p",
            "teletypewriter",
            "--locked",
            "command_line_tests",
            "--",
            "--nocapture",
        ],
    )?;

    let Some(native) = native else {
        return Ok(());
    };
    if !cfg!(target_os = "windows") {
        return Err(format!(
            "test session-clone --native-{native} is currently supported on Windows"
        ));
    }

    run(
        "cargo",
        &[
            "build",
            "-p",
            "automexia-terminal",
            "--locked",
            "--features",
            "visual-test-hooks,wgpu",
        ],
    )?;
    let identity = product_identity()?;
    let binary = debug_binary(&identity);
    let binary = binary.to_str().ok_or_else(|| {
        format!(
            "native GUI test binary path is not UTF-8: {}",
            binary.display()
        )
    })?;
    let script = match native {
        "windows" => "tests/integration/resize-stress-windows.ps1",
        "wsl" => "tests/integration/session-clone-wsl-windows.ps1",
        _ => return Err(format!("unsupported native clone suite: {native}")),
    };
    run(
        "powershell.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            script,
            "-Binary",
            binary,
        ],
    )
}

fn run(program: &str, args: &[&str]) -> TaskResult {
    println!("+ {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|error| format!("could not start {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

fn run_quiet(program: &str, args: &[&str]) -> TaskResult {
    println!("+ {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(root())
        .stdout(Stdio::null())
        .status()
        .map_err(|error| format!("could not start {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

fn cargo_command(target: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(args)
        .current_dir(root())
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_BUILD_BUILD_DIR", target.join("build"))
        .env("CARGO_INCREMENTAL", "0");
    command
}

fn run_cargo_in(target: &Path, args: &[&str]) -> TaskResult {
    println!("{}", isolated_cargo_invocation(args));
    let status = cargo_command(target, args)
        .status()
        .map_err(|error| format!("could not start cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo exited with {status}"))
    }
}

fn run_cargo_summarized_in(
    target: &Path,
    args: &[&str],
    success_message: &str,
) -> TaskResult {
    println!("{}", isolated_cargo_invocation(args));
    let mut command = cargo_command(target, args);
    // Cargo writes compiler/build-script progress and diagnostics to stderr.
    // Keep that stream attached to the contributor's terminal so a cold native
    // dependency build never looks frozen. Test-harness stdout is captured up
    // to a strict ceiling and summarized only after the owned process group
    // exits.
    command.stderr(Stdio::inherit());
    let output = match run_bounded_capture(
        command,
        WORKSPACE_TEST_TIMEOUT,
        SUMMARIZED_CARGO_STDOUT_LIMIT,
    ) {
        Ok(output) => output,
        Err(failure) => {
            if !failure.stdout.is_empty() {
                print!("{}", String::from_utf8_lossy(&failure.stdout));
            }
            return Err(failure.message);
        }
    };
    if output.status.success() {
        println!("PASS: {success_message}");
        return Ok(());
    }

    // Successful test output is intentionally summarized, but failures retain
    // the complete harness and compiler diagnostics needed for investigation.
    print!("{}", String::from_utf8_lossy(&output.stdout));
    Err(format!("cargo exited with {}", output.status))
}

#[derive(Debug)]
struct BoundedCommandOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
}

#[derive(Debug)]
struct BoundedCommandFailure {
    message: String,
    stdout: Vec<u8>,
}

fn read_bounded_output(
    mut reader: impl Read,
    limit: usize,
    overflow: Arc<AtomicBool>,
) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::with_capacity(limit.min(64 * 1024));
    let mut buffer = [0_u8; 8192];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(output);
        }
        if overflow.load(Ordering::Acquire) {
            continue;
        }
        if output.len().saturating_add(read) > limit {
            let remaining = limit.saturating_sub(output.len());
            output.extend_from_slice(&buffer[..remaining]);
            overflow.store(true, Ordering::Release);
            continue;
        }
        output.extend_from_slice(&buffer[..read]);
    }
}

fn run_bounded_capture(
    mut command: Command,
    deadline: Duration,
    stdout_limit: usize,
) -> Result<BoundedCommandOutput, BoundedCommandFailure> {
    if deadline.is_zero() || stdout_limit == 0 {
        return Err(BoundedCommandFailure {
            message: "bounded command requires a positive deadline and output ceiling"
                .into(),
            stdout: Vec::new(),
        });
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut command = CommandWrap::from(command);
    #[cfg(unix)]
    command.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(JobObject);
    let mut child = command.spawn().map_err(|error| BoundedCommandFailure {
        message: format!("could not start bounded command: {error}"),
        stdout: Vec::new(),
    })?;
    let stdout = child.stdout().take().ok_or_else(|| BoundedCommandFailure {
        message: "bounded command stdout pipe is unavailable".to_owned(),
        stdout: Vec::new(),
    })?;
    let overflow = Arc::new(AtomicBool::new(false));
    let reader_overflow = Arc::clone(&overflow);
    let reader =
        thread::spawn(move || read_bounded_output(stdout, stdout_limit, reader_overflow));
    let started = Instant::now();

    let status = loop {
        if overflow.load(Ordering::Acquire) {
            let _ = child.kill();
            return Err(bounded_failure_after_cleanup(
                format!(
                    "bounded command output exceeded its {stdout_limit}-byte ceiling and was terminated"
                ),
                reader,
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // The leader may exit while a descendant still owns stdout.
                // Close the complete process group/Job Object before joining
                // the reader so a stale helper cannot block readiness forever.
                let _ = child.start_kill();
                break status;
            }
            Ok(None) if started.elapsed() < deadline => {
                thread::sleep(PROCESS_POLL_INTERVAL)
            }
            Ok(None) => {
                let _ = child.kill();
                return Err(bounded_failure_after_cleanup(
                    format!(
                        "bounded command exceeded its {}-second deadline and was terminated",
                        deadline.as_secs()
                    ),
                    reader,
                ));
            }
            Err(error) => {
                let _ = child.kill();
                return Err(bounded_failure_after_cleanup(
                    format!("could not poll bounded command: {error}"),
                    reader,
                ));
            }
        }
    };
    let stdout = reader
        .join()
        .map_err(|_| BoundedCommandFailure {
            message: "bounded command stdout reader panicked".to_owned(),
            stdout: Vec::new(),
        })?
        .map_err(|error| BoundedCommandFailure {
            message: format!("could not read bounded command stdout: {error}"),
            stdout: Vec::new(),
        })?;
    Ok(BoundedCommandOutput { status, stdout })
}

fn bounded_failure_after_cleanup(
    message: String,
    reader: thread::JoinHandle<std::io::Result<Vec<u8>>>,
) -> BoundedCommandFailure {
    match reader.join() {
        Ok(Ok(stdout)) => BoundedCommandFailure { message, stdout },
        Ok(Err(error)) => BoundedCommandFailure {
            message: format!("{message}; could not read bounded command stdout: {error}"),
            stdout: Vec::new(),
        },
        Err(_) => BoundedCommandFailure {
            message: format!("{message}; bounded command stdout reader panicked"),
            stdout: Vec::new(),
        },
    }
}

fn isolated_cargo_invocation(args: &[&str]) -> String {
    format!(
        "+ CARGO_INCREMENTAL=0 CARGO_TARGET_DIR={ISOLATED_TARGET_LOG_LABEL} CARGO_BUILD_BUILD_DIR={ISOLATED_TARGET_LOG_LABEL}/build cargo {}",
        args.join(" ")
    )
}

fn metadata() -> TaskResult<Value> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root())
        .output()
        .map_err(|error| format!("could not start cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("invalid cargo metadata JSON: {error}"))
}

fn product_identity() -> TaskResult<ProductIdentity> {
    let manifest_text = read(&root().join("Cargo.toml"))?;
    let manifest: toml::Value = toml::from_str(&manifest_text)
        .map_err(|error| format!("invalid workspace Cargo.toml: {error}"))?;
    let workspace = manifest
        .get("workspace")
        .ok_or("Cargo.toml is missing [workspace]")?;
    let version = workspace
        .get("package")
        .and_then(|value| value.get("version"))
        .and_then(toml::Value::as_str)
        .ok_or("Cargo.toml is missing workspace.package.version")?
        .to_owned();
    let product = workspace
        .get("metadata")
        .and_then(|value| value.get("automexia"))
        .ok_or("Cargo.toml is missing workspace.metadata.automexia")?;
    let field = |name: &str| -> TaskResult<String> {
        product
            .get(name)
            .and_then(toml::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("workspace.metadata.automexia.{name} is missing"))
    };
    Ok(ProductIdentity {
        version,
        package_name: field("package-name")?,
        frontend_path: field("frontend-path")?,
        product_name: field("product-name")?,
        executable: field("executable")?,
        application_id: field("application-id")?,
        url_scheme: field("url-scheme")?,
        wm_class: field("wm-class")?,
        term_program: field("term-program")?,
        config_home_environment: field("config-home-environment")?,
        log_level_environment: field("log-level-environment")?,
        shell_integration_environment: field("shell-integration-environment")?,
    })
}

const POWERSHELL_TEST_OUTPUT_REDACTION_MARKERS: &[&str] = &[
    "$integrationScript = Join-Path $PSScriptRoot 'test_shell_integration.ps1'",
    "$integrationLifecycle = & powershell.exe -NoLogo -NoProfile -NonInteractive",
    "-File $integrationScript 2>&1 | Out-String",
    "if ($LASTEXITCODE -ne 0)",
    "captured child process",
    "SetUserVar=automexia_shell_user=",
    "SetUserVar=automexia_shell_path=",
    "$integrationLifecycle = $null",
];

const POWERSHELL_IDENTITY_FIXTURE_MARKERS: &[&str] = &[
    "$fixtureUser = 'alice'",
    "$fixtureShellPath = 'C:\\AutomexiaFixtures\\cmd.exe'",
    "GetBytes($fixtureUser)",
    "GetBytes($fixtureShellPath)",
];

// This runtime assertion must compare the launch token with the actual host
// identity, not merely a self-consistent identity supplied by the code under
// test. Exempt only this exact, function-local probe: it emits no identity or
// hash, writes no fixture, and reports failures with a fixed message. Any body
// change requires reviewing that boundary again rather than broadening it.
const POWERSHELL_EPHEMERAL_IDENTITY_PROBE: &str = r#"function global:Test-AutomexiaCmdIdentity {
param([Parameter(ValueFromRemainingArguments = $true)][object[]]$NativeArgs)
$referenceHash = [Security.Cryptography.SHA256]::Create()
try {
$identity = [Environment]::UserName + [char]0 + 'Test-AutomexiaCmdIdentity'
$expected = ([BitConverter]::ToString($referenceHash.ComputeHash([Text.Encoding]::UTF8.GetBytes($identity)))).Replace('-', '').Substring(0, 32).ToLowerInvariant()
} finally { $referenceHash.Dispose() }
if ($env:AUTOMEXIA_CMD_REFERENCE -ne $expected -or
[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:AUTOMEXIA_CMD_REFERENCE_BASE64)) -ne $expected -or
[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:AUTOMEXIA_CMD_PATH_BASE64)) -ne 'Test-AutomexiaCmdIdentity') {
throw 'Nested CMD identity reference does not match its launch identity'
}
$global:LASTEXITCODE = 7
}"#;

fn powershell_test_output_is_redacted(source: &str) -> bool {
    POWERSHELL_TEST_OUTPUT_REDACTION_MARKERS
        .iter()
        .all(|marker| source.contains(marker))
}

fn powershell_identity_fixture_is_fictional(source: &str) -> bool {
    let mut lines = source.lines().map(|line| line.trim_matches([' ', '\t']));
    let mut saw_probe = false;
    while let Some(line) = lines.next() {
        if line == "function global:Test-AutomexiaCmdIdentity {" {
            if saw_probe {
                return false;
            }
            saw_probe = true;
            for expected in POWERSHELL_EPHEMERAL_IDENTITY_PROBE.lines().skip(1) {
                if lines.next() != Some(expected) {
                    return false;
                }
            }
        } else if line.contains("[Environment]::UserName")
            || line.contains("GetBytes($env:ComSpec)")
        {
            return false;
        }
    }

    POWERSHELL_IDENTITY_FIXTURE_MARKERS
        .iter()
        .all(|marker| source.contains(marker))
        && source.matches("GetBytes($fixtureUser)").count() >= 2
        && source.matches("GetBytes($fixtureShellPath)").count() >= 2
}

fn verify_benchmark_dependency(dependency: &serde_json::Value) -> TaskResult {
    require(
        dependency["name"].as_str() != Some("criterion")
            || dependency["kind"].as_str() == Some("dev"),
        "Model Criterion dependency must remain development-only",
    )
}

fn verify_devops_test_dependency(dependency: &serde_json::Value) -> TaskResult {
    require(
        !matches!(dependency["name"].as_str(), Some("criterion" | "tempfile"))
            || dependency["kind"].as_str() == Some("dev"),
        "DevOps fixture and benchmark dependencies must remain development-only",
    )
}

fn verify_devops_platform_dependency(dependency: &serde_json::Value) -> TaskResult {
    let (target, features): (&str, &[&str]) = match dependency["name"].as_str() {
        Some("libc") => ("cfg(unix)", &[]),
        Some("windows-sys") => ("cfg(windows)", &["Win32_Storage_FileSystem"]),
        _ => return Ok(()),
    };
    require(
        dependency["kind"].is_null()
            && dependency["target"].as_str() == Some(target)
            && dependency["rename"].is_null()
            && dependency["optional"].as_bool() == Some(false)
            && dependency["features"].as_array().is_some_and(|actual| {
                actual.len() == features.len()
                    && actual
                        .iter()
                        .zip(features)
                        .all(|(item, expected)| item.as_str() == Some(*expected))
            }),
        "DevOps local-file platform dependencies must remain target-local and minimal",
    )
}

const EXTENSION_WORKER_CONTRACTS: &[&str] = &[
    "sync_channel",
    "try_send",
    "MAX_WORKER_OWNERS: usize = 64",
    "struct RegistrationLease",
    "job.handle.join()",
    "job.completion.finish()",
    "pub fn request_shutdown",
    "pub fn shutdown_timeout",
    "pub fn shutdown_status",
    "WorkerShutdownStatus::CleanupFailed",
    "pub trait WakeRoute",
    "pub struct CoalescingSlot",
    "pub fn try_submit_then",
    "registration_ready",
    "pub fn plan_rebind",
];

fn verify_extension_worker_contract(source: &str) -> TaskResult {
    require(
        EXTENSION_WORKER_CONTRACTS.iter().all(|contract| source.contains(*contract))
            && !source.contains("handle.is_finished()"),
        "private extension runtime lacks bounded admission, actual join acknowledgement, registration lifetime, explicit retirement status, or existing shared primitives",
    )?;
    require(
        source.find("job.handle.join()") < source.find("job.completion.finish()"),
        "extension worker completion must follow the actual native join",
    )
}

fn verify_wsl_clone_contract(launch: &str) -> TaskResult {
    require(
        launch.contains("CloneLaunchError::incomplete_wsl")
            && launch.contains("incomplete_nested_wsl_never_silently_opens_powershell")
            && launch.contains("valid_directory_text")
            && !launch.contains("terminal_title")
            && !launch.contains("visible_text"),
        "WSL session cloning may infer launch identity from presentation text or silently fall back",
    )
}

fn verify_architecture() -> TaskResult {
    run_python("tools/ci/check_ssh_boundaries.py")?;
    run_python("tools/ci/check_prompt_discovery.py")?;
    run_python("tools/ci/test_prompt_discovery.py")?;
    run_python_args("tools/ci/github_free_assurance.py", &["check-policy"])?;
    run_python("tools/ci/test_github_free_assurance.py")?;
    run_python("tools/ci/check_feature_ownership.py")?;
    run_python("tools/ci/test_feature_ownership.py")?;
    run_python("tools/ci/check_command_productivity.py")?;
    run_python("tools/ci/check_command_productivity_cp1.py")?;
    run_python("tools/ci/check_command_productivity_cp22.py")?;
    run_python("tools/ci/check_command_productivity_cp30.py")?;
    run_python("tools/ci/check_command_productivity_cp31.py")?;
    run_python("tools/ci/check_command_productivity_cp32.py")?;
    run_python("tools/ci/check_command_productivity_cp33.py")?;
    run_python("tools/ci/check_provider_quick_actions_cp4.py")?;
    run_python("tools/ci/check_session_launch_d0.py")?;
    run_python("tools/ci/check_session_recovery.py")?;
    run_python("tools/ci/test_session_recovery.py")?;
    run_python("tools/ci/check_accessibility_contract.py")?;
    run_python("tools/ci/test_accessibility_contract.py")?;
    run_python("tools/ci/check_runtime_trust.py")?;
    run_python("tools/ci/check_ecosystem_d7_cp6.py")?;
    run_python("tools/ci/check_ghostty_compatibility.py")?;
    let identity = product_identity()?;
    let metadata = metadata()?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata omitted packages")?;
    renderer_benchmarks::verify(packages)?;
    let frontend = packages
        .iter()
        .find(|package| package["name"].as_str() == Some(identity.package_name.as_str()))
        .ok_or("Automexia frontend package is missing")?;
    let manifest = frontend["manifest_path"]
        .as_str()
        .ok_or("frontend manifest path is missing")?
        .replace('\\', "/");
    require(
        manifest.ends_with(&format!("{}/Cargo.toml", identity.frontend_path)),
        "frontend package is outside apps/automexia-terminal",
    )?;

    let private_crates: [(&str, &[&str]); 19] = [
        ("automexia-terminal-protocol", &[]),
        (
            "automexia-ssh-integration",
            &[
                "automexia-text",
                "automexia-connectivity",
                "automexia-terminal-protocol",
                "base64",
                "proptest",
            ],
        ),
        (
            "automexia-keybindings",
            &["criterion", "proptest", "serde", "serde_json", "sha2"],
        ),
        (
            "automexia-extension-api",
            &[
                "automexia-text",
                "criterion",
                "serde",
                "serde_json",
                "unicode-segmentation",
            ],
        ),
        (
            "automexia-extension-runtime",
            &["automexia-extension-api", "loom"],
        ),
        (
            "automexia-connectivity",
            &[
                "automexia-text",
                "automexia-extension-api",
                "base64",
                "blake3",
                "criterion",
                "proptest",
                "serde",
                "serde_json",
            ],
        ),
        (
            "automexia-command-productivity",
            &[
                "automexia-text",
                "automexia-connectivity",
                "automexia-extension-api",
                "blake3",
                "criterion",
                "proptest",
                "serde",
                "serde_json",
                "toml",
                "unicode-segmentation",
            ],
        ),
        (
            "automexia-devops",
            &[
                "automexia-text",
                "automexia-extension-api",
                "dirs",
                "libc",
                "serde",
                "serde_json",
                "serde-saphyr",
                "criterion",
                "proptest",
                "tempfile",
                "windows-sys",
            ],
        ),
        (
            "automexia-devops-ssh",
            &[
                "automexia-text",
                "automexia-extension-api",
                "glob",
                "libc",
                "notify",
                "serde",
                "serde_json",
                "tempfile",
                "windows-sys",
                "criterion",
                "proptest",
            ],
        ),
        (
            "automexia-devops-aws",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "configparser",
                "criterion",
                "serde",
                "serde_json",
            ],
        ),
        (
            "automexia-devops-azure",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "criterion",
                "serde",
                "serde_json",
            ],
        ),
        (
            "automexia-devops-gcp",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "configparser",
                "criterion",
                "serde",
                "serde_json",
            ],
        ),
        (
            "automexia-devops-kubernetes",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "criterion",
                "libc",
                "serde",
                "serde-saphyr",
                "serde_json",
                "sha2",
                "tempfile",
            ],
        ),
        (
            "automexia-devops-openshift",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-devops-kubernetes",
                "automexia-extension-api",
                "serde",
                "serde_json",
            ],
        ),
        (
            "automexia-devops-teleport",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "criterion",
                "serde",
                "serde_json",
                "sha2",
                "time",
                "url",
            ],
        ),
        (
            "automexia-ecosystem",
            &[
                "automexia-text",
                "criterion",
                "proptest",
                "serde",
                "serde_json",
                "sha2",
                "unicode-normalization",
            ],
        ),
        (
            "automexia-ecosystem-runtime",
            &[
                "automexia-text",
                "automexia-command-productivity",
                "automexia-ecosystem",
                "base64",
                "criterion",
                "ed25519-dalek",
                "proptest",
                "serde",
                "serde_json",
                "sha2",
                "tempfile",
                "unicode-normalization",
                "wasmtime",
                "wat",
                "windows-sys",
                "wit-parser",
                "zip",
            ],
        ),
        ("automexia-image", &["image", "libc", "tempfile"]),
        (
            "automexia-ui-model",
            &[
                "automexia-text",
                "accesskit",
                "loom",
                "proptest",
                "automexia-command-productivity",
                "automexia-connectivity",
                "automexia-extension-api",
                "criterion",
                "serde",
                "serde_json",
                "unicode-segmentation",
            ],
        ),
    ];
    for (name, allowed_dependencies) in private_crates {
        let package = packages
            .iter()
            .find(|package| package["name"].as_str() == Some(name))
            .ok_or_else(|| format!("private Phase 1 package {name} is missing"))?;
        require(
            package["publish"].as_array().is_some_and(Vec::is_empty),
            &format!("{name} must remain publish = false"),
        )?;
        if name == "automexia-terminal-protocol" {
            verify_terminal_protocol_package(package)?;
        }
        for dependency in package["dependencies"]
            .as_array()
            .ok_or_else(|| format!("{name} dependencies are missing"))?
        {
            let dependency_name = dependency["name"]
                .as_str()
                .ok_or_else(|| format!("{name} has an unnamed dependency"))?;
            if name == "automexia-ssh-integration" {
                verify_ssh_planning_dependency(dependency)?;
            }
            if matches!(name, "automexia-extension-api" | "automexia-ui-model") {
                verify_benchmark_dependency(dependency)?;
            }
            if name == "automexia-devops" {
                verify_devops_test_dependency(dependency)?;
                verify_devops_platform_dependency(dependency)?;
            }
            require(
                allowed_dependencies.contains(&dependency_name),
                &format!(
                    "{name} has forbidden dependency {dependency_name}; allowed: {allowed_dependencies:?}"
                ),
            )?;
        }
    }

    for manifest in ["rio-backend/Cargo.toml", "sugarloaf/Cargo.toml"] {
        let source = read(&root().join(manifest))?;
        require(
            source.contains("crate-type = [\"rlib\"]")
                && !source.contains("crate-type = [\"cdylib\", \"rlib\"]"),
            &format!(
                "{manifest} must remain rlib-only; duplicate cdylib outputs race in benchmark builds"
            ),
        )?;
    }

    let app = root().join(&identity.frontend_path);
    for path in files_under(&app.join("src/renderer"))? {
        if path.extension().and_then(OsStr::to_str) != Some("rs") {
            continue;
        }
        let renderer = read(&path)?;
        for forbidden in ["std::process::Command", "TcpStream", "UdpSocket", "reqwest"] {
            require(
                !renderer.contains(forbidden),
                &format!(
                    "{} performs extension I/O through {forbidden}",
                    display_relative(&path)
                ),
            )?;
        }
    }
    let runtime = read(&app.join("src/automexia/runtime.rs"))?;
    let extension_runtime = read(&root().join("automexia-extension-runtime/src/lib.rs"))?;
    verify_extension_worker_contract(&extension_runtime)?;
    require(
        runtime.contains("MAX_SESSION_TITLE_BYTES")
            && runtime.contains("shutdown_background_services")
            && runtime.contains("CacheKey")
            && runtime.contains("capsule_revision")
            && runtime.contains("CancellationToken")
            && runtime.contains("Freshness::Error")
            && runtime.contains("preserving last truthful snapshot"),
        "application extension adapter lacks bounds, joined shutdown, capsule-key isolation, cancellation, or last-known-good ownership",
    )?;
    let renderable = read(&app.join("src/context/renderable.rs"))?;
    let renderer = read(&app.join("src/renderer/mod.rs"))?;
    for field in [
        "current_directory",
        "terminal_title",
        "shell_distro",
        "shell_os_version",
        "shell_name",
        "shell_user",
        "shell_path",
        "shell_environment",
        "shell_integration",
        "shell_prompt_active",
    ] {
        require(
            renderable.contains(&format!("pub {field}:"))
                && snapshots_renderable_field(&renderer, field),
            &format!("shell/prompt readiness metadata {field} is not snapshotted"),
        )?;
    }
    let launch = read(&app.join("src/context/launch.rs"))?;
    let context = read(&app.join("src/context/mod.rs"))?;
    require(
        launch.contains("pub struct SessionLaunchDescriptor")
            && launch.contains("pub fn fresh_clone")
            && context.contains("pub launch_descriptor: SessionLaunchDescriptor")
            && context.contains("pub fn clone_split")
            && context.contains("ContextManager::create_context"),
        "session cloning does not pass through an immutable launch descriptor and fresh context",
    )?;
    verify_wsl_clone_contract(&launch)?;
    require(
        context.contains("report_clone_error")
            && context.contains("RioEvent::ReportToAssistant")
            && context.contains("return false"),
        "session clone failures do not preserve layout and report a user-visible error",
    )?;
    let bindings = read(&app.join("src/bindings/mod.rs"))?;
    let palette = read(&app.join("src/renderer/command_palette.rs"))?;
    require(
        !bindings.contains("fn clone_split_key_bindings")
            && bindings.contains("fn platform_defaults_preserve_shell_history_and_eof_input")
            && bindings.contains("fn explicit_clone_bindings_survive_default_and_reset_changes")
            && bindings.contains("fn pane_creation_defaults_are_directional_and_leave_shell_controls_alone")
            && pane_shortcut_defaults_present(&bindings)
            && palette.contains("Clone Active Session Right")
            && palette.contains("Clone Active Session Down")
            && palette.contains("shortcut: SHORTCUT_CLONE_RIGHT")
            && palette.contains("shortcut: SHORTCUT_CLONE_DOWN"),
        "shell-owned defaults, explicit clone overrides, and fresh-split discovery are not preserved",
    )?;
    let layout_source = read(&app.join("src/layout/mod.rs"))?;
    require(
        bindings.contains(
            "Key::Named(ArrowLeft), ModifiersState::ALT; Action::SelectPaneLeft",
        ) && bindings.contains(
            "Key::Named(PageDown), ModifiersState::ALT; Action::SelectNextLocalTab",
        ) && bindings.contains(
            "Key::Named(ArrowLeft), ModifiersState::SUPER | ModifiersState::ALT; Action::SelectPaneLeft",
        ) && bindings.contains(
            "\"]\", ModifiersState::SUPER | ModifiersState::ALT; Action::SelectNextLocalTab",
        ) && palette.contains("Focus Pane Left")
            && palette.contains("Next Tab in Selected Pane")
            && layout_source.contains("directional_pane_neighbor")
            && layout_source.contains("outside_beam")
            && layout_source.contains("adjacent_local_tab_index"),
        "pane geometry and pane-local tab navigation are missing cross-platform bindings, discoverability, or deterministic selection",
    )?;
    let context_renderer = read(&app.join("src/renderer/devops_status.rs"))?;
    let renderer_root = read(&app.join("src/renderer/mod.rs"))?;
    let api_model = read(&root().join("automexia-extension-api/src/lib.rs"))?;
    let ui_model = read(&root().join("automexia-ui-model/src/lib.rs"))?;
    require(
        context_renderer.contains("automexia_ui_model::project_status")
            && context_renderer.contains("automexia_ui_model::context_tag_colors")
            && context_renderer.contains("crate::automexia::presentation::tag_anchor")
            && !context_renderer.contains("DevOpsSnapshot")
            && !context_renderer.contains("CloudContext")
            && !context_renderer.contains("builtins::devops")
            && !renderer_root.contains("builtins::devops"),
        "renderer depends on a provider implementation instead of generic status segments",
    )?;
    require(
        api_model.contains("pub enum SegmentRole")
            && api_model.contains("pub struct StatusSegment")
            && api_model.contains("pub struct ContextContribution")
            && api_model.contains("pub struct DetailsAction")
            && api_model.contains("observed_at_ms")
            && ui_model.contains("pub fn project_status")
            && ui_model.contains("pub fn layout_segments")
            && ui_model.contains("pub fn hit_test")
            && ui_model.contains("pub fn details_action_at")
            && ui_model.contains("pub fn segment_color")
            && ui_model.contains("pub fn segment_tag_color")
            && ui_model.contains("pub fn segment_tag_background")
            && ui_model.contains("pub fn segment_tag_surface")
            && ui_model.contains("pub fn context_tag_colors")
            && ui_model.contains("CONTEXT_TAG_BACKGROUND_ALPHA")
            && ui_model.contains("unicode_segmentation"),
        "generic UI model lacks semantic roles, bounded timestamps/actions, responsive layout, hit testing, accessibility, contrast, or grapheme handling",
    )?;
    for contract in [
        "ExtensionId",
        "SessionId",
        "OperationId",
        "ExecutableId",
        "LaunchRequest",
        "EnvironmentCapsule",
        "ContextContribution",
        "StatusSegment",
        "Freshness",
        "CapabilityRequest",
        "CapabilityDecision",
        "SecretReference",
        "PublicDiagnostic",
    ] {
        require(
            api_model.contains(&format!("pub struct {contract}"))
                || api_model.contains(&format!("pub enum {contract}"))
                || api_model.contains(&format!("string_identifier!({contract},")),
            &format!("extension API is missing versioned contract {contract}"),
        )?;
    }
    require(
        api_model.contains("deny_unknown_fields")
            && api_model.contains("try_from = \"LaunchRequestWire\"")
            && api_model.contains("MAX_SECRET_REFERENCES")
            && api_model.contains("UnsupportedVersion")
            && api_model.contains("SecretReference([REDACTED])")
            && launch.contains("pub fn launch_contract")
            && context.contains("pub environment_capsule: EnvironmentCapsule")
            && context.contains("independent session clones must never share an environment capsule"),
        "Phase 1 contracts lack schema rejection, secret redaction, launch adaptation, or per-session capsule ownership",
    )?;

    let launch_broker = read(&app.join("src/context/launch_broker.rs"))?;
    let external_tool_runner = read(&app.join("src/context/external_tool_runner.rs"))?;
    require(
        context.matches("pub mod launch_broker;").count() == 1
            && context
                .matches("pub mod external_tool_runner;")
                .count()
                == 1
            && !context.contains("#[cfg(test)]\npub mod launch_broker;")
            && !context.contains("#[cfg(test)]\npub mod external_tool_runner;")
            && launch_broker
                .contains("pub const MANAGED_SESSION_LAUNCH_ENABLED: bool = false")
            && launch_broker
                .contains("const _: () = assert!(!MANAGED_SESSION_LAUNCH_ENABLED)")
            && launch_broker.contains("Capability::SessionLaunch")
            && launch_broker.contains("Capability::ProcessSpawn")
            && launch_broker.contains("SessionLaunchDescriptor::new")
            && launch_broker.contains("GetFileInformationByHandle")
            && launch_broker.contains("metadata.dev()")
            && launch_broker.contains("metadata.ino()")
            && launch_broker.contains("OptionConfusedDestination")
            && launch_broker.contains("ExtensionEnvironmentAccess")
            && launch_broker.contains("StaleOperationLease")
            && launch_broker.contains("DecisionExpired")
            && launch_broker.contains("ReplayedOperation")
            && launch_broker.contains("NonceExhausted")
            && launch_broker.contains("pub fn register_session")
            && launch_broker.contains("pub fn rebind_session")
            && launch_broker.contains("safe_default_working_directory")
            && !launch_broker.contains("revoked_sessions")
            && launch_broker
                .contains("production_broker_is_a_hard_denial_before_resolution")
            && launch_broker.contains(
                "executable_replacement_is_detected_even_when_size_is_unchanged",
            )
            && launch_broker
                .contains("accepted_destination_remains_one_literal_native_argument")
            && launch_broker.contains("configured_executable_override_is_fail_closed")
            && launch_broker
                .contains("decisions_are_expiring_and_bound_to_registered_capsule_scope")
            && launch_broker
                .contains("one_ten_and_fifty_session_cycles_release_all_bounded_state")
            && launch_broker.contains(
                "linked_candidate_path_stays_fail_closed_and_redacted_without_attestation",
            )
            && !launch_broker.contains(".spawn()")
            && !launch_broker.contains("create_pty")
            && external_tool_runner
                .contains("pub const MAX_CONCURRENT_EXTERNAL_TOOLS: usize = 50")
            && external_tool_runner
                .contains("pub const MAX_RUNNER_AUDIT_RECORDS: usize = 256")
            && external_tool_runner
                .contains("VerifiedExtension::linked_unverified_candidate()")
            && external_tool_runner.contains("RunnerErrorCode::SafeDefaultUnavailable")
            && external_tool_runner.contains("pub fn mark_published")
            && external_tool_runner.contains("pub fn shutdown_now")
            && !external_tool_runner.contains("create_exact_pty")
            && !external_tool_runner.contains("std::process::Command")
            && context.matches("teletypewriter::create_exact_pty(").count() == 2
            && context.contains("pub fn publish_managed_context")
            && context.contains("runner.mark_published(lease, route_id)")
            && api_model.contains("SessionLaunch")
            && api_model.contains("session.launch")
            && api_model.contains("impl CapabilityRequest")
            && api_model.contains(r#"try_from = "CapabilityRequestWire""#)
            && api_model.contains("impl CapabilityDecision")
            && api_model.contains(r#"try_from = "CapabilityDecisionWire""#)
            && api_model.contains("expires_at_ms")
            && api_model.contains("capsule_revision"),
        "non-activated D3 launch path lost its production hard-deny gate, app-owned bounded runner, exact ContextManager PTY seam, route/session publication order, native identity/argv validation, or typed contracts",
    )?;

    let island_renderer = read(&app.join("src/renderer/island.rs"))?;
    let pane_layout = read(&app.join("src/layout/mod.rs"))?;
    let responsive_chrome = read(&app.join("src/renderer/responsive.rs"))?;
    let renderer_utils = read(&app.join("src/renderer/utils.rs"))?;
    let screen = read(&app.join("src/screen/mod.rs"))?;
    let selection_source = read(&root().join("rio-vt/src/selection.rs"))?;
    let selection_benchmark = read(&root().join("rio-vt/benches/vt_input.rs"))?;
    let native_selection_stress =
        read(&root().join("tests/integration/resize-stress-windows.ps1"))?;
    require(
        screen.contains("fn should_copy_selection_on_ctrl_c")
            && screen.contains("fn has_nonempty_selection")
            && screen.contains("SecondaryClickClipboardAction::CopySelectionAndClear")
            && screen.contains(
                "ctrl_c_copies_only_a_nonempty_selection_and_otherwise_remains_interrupt",
            )
            && screen.contains(
                "secondary_click_copies_and_clears_selection_or_pastes_clipboard_exclusively",
            )
            && bindings.contains(
                "MouseButton::Right,  ~BindingMode::VI;         Action::Paste;",
            )
            && bindings.contains(
                "default_mouse_clipboard_bindings_preserve_primary_selection_ownership",
            ),
        "selection-aware Ctrl+C or safe secondary-click clipboard ownership regressed",
    )?;
    require(
        bindings.contains("SelectionMotion::Left")
            && bindings.contains("SelectionMotion::WordRight")
            && bindings.contains(
                "keyboard_selection_defaults_are_local_collision_free_and_mode_safe",
            )
            && screen.contains("Act::ExtendSelection(motion)")
            && screen.contains("consumed_win32_key_releases")
            && screen.contains("pub fn extend_selection")
            && screen.contains("fn keyboard_selection_origin")
            && screen.contains("fn should_clear_selection_before_input")
            && screen.contains(
                "keyboard_selection_ignores_an_empty_mouse_anchor_and_starts_at_the_cursor",
            )
            && screen.contains(
                "forwarded_input_exits_selection_but_search_and_empty_input_do_not",
            )
            && selection_source.contains("pub enum SelectionMotion")
            && selection_source.contains("pub fn selection_motion_target")
            && selection_source.contains("every_keyboard_motion_stays_inside_the_grid")
            && selection_source
                .contains("malformed_keyboard_anchors_are_clamped_before_every_motion")
            && selection_source.contains(
                "keyboard_word_extension_preserves_decomposed_unicode_and_soft_wrapped_text",
            )
            && selection_source
                .contains("keyboard_cell_extension_never_stops_inside_a_wide_grapheme")
            && selection_benchmark.contains("keyboard_selection_word_motion_4k")
            && selection_benchmark
                .contains("keyboard_selection_word_motion_120k_scrollback")
            && native_selection_stress.contains("AMX_SELECTION_PROBE_74129")
            && native_selection_stress.contains("bare arrow exits keyboard selection")
            && native_selection_stress.contains("keyboard-selection-input-exit")
            && native_selection_stress.contains(".selection_text")
            && native_selection_stress.contains(".selection_rendered"),
        "keyboard selection lost shortcut, dispatch, ConPTY, VT, benchmark, or native-stress ownership",
    )?;

    require(
        !island_renderer.contains("UTILITY_ACTIONS")
            && !island_renderer.contains("UtilityActionGeometry")
            && !island_renderer.contains("ChromeAction::Search")
            && !island_renderer.contains("ChromeAction::SplitRight")
            && !island_renderer.contains("ChromeAction::SplitDown")
            && !island_renderer.contains("ChromeAction::NextPane")
            && island_renderer
                .contains("space_below_window_header_has_no_workspace_action_hit_targets")
            && island_renderer.contains("draw_pane_local_tab_rails")
            && island_renderer.contains("local_tab_hit_testing_is_pane_scoped_at_hidpi")
            && pane_layout.contains("pub fn pane_tab_rail_rect")
            && pane_layout.contains("pub fn pane_terminal_rect")
            && responsive_chrome.contains("pub fn content_top(self) -> f32")
            && !responsive_chrome.contains("show_secondary_rail")
            && !renderer_utils.contains("show_secondary_rail")
            && context_renderer.contains("pub fn refresh_session_context")
            && !context_renderer.contains("pub fn render_context_bar"),
        "pane-local tabs are not isolated from window chrome or removed global actions still leak into chrome",
    )?;
    require(
        !screen.contains("ChromeAction::Search =>")
            && !screen.contains("ChromeAction::SplitRight =>")
            && !screen.contains("ChromeAction::SplitDown =>")
            && !screen.contains("ChromeAction::NextPane =>")
            && screen.contains("Act::SearchForward =>")
            && screen.contains("Act::SplitRight =>")
            && screen.contains("Act::SplitDown =>")
            && screen.contains("PaletteAction::SearchForward =>")
            && screen.contains("PaletteAction::SplitRight =>")
            && screen.contains("PaletteAction::SplitDown =>"),
        "removed workspace buttons leaked back into screen routing or their commands became unreachable",
    )?;
    let session_footer = read(&app.join("src/renderer/session_footer.rs"))?;
    let router = read(&app.join("src/router/mod.rs"))?;
    require(
        !session_footer.contains("SessionFooterAction")
            && !session_footer.contains("draw_action_surface")
            && !session_footer.contains("draw_search_icon")
            && !session_footer.contains("draw_live_icon")
            && session_footer.contains("Some(SessionFooterHit { route_id })")
            && session_footer.contains("footer_is_a_passive_status_surface_without_action_regions")
            && session_footer.contains("footer_preserves_vertical_chrome_origin_and_absorbs_outer_horizontal_margins")
            && session_footer.contains("adjacent_split_footers_tile_the_split_seam_without_a_gap")
            && !session_footer.contains("FOOTER_INSET_X")
            && !session_footer.contains("FOOTER_INSET_Y")
            && session_footer.contains("\"UTF-8\"")
            && session_footer.contains("line_ending_for_shell")
            && session_footer.contains("current_clock_reading")
            && session_footer.contains("footer_clock")
            && session_footer.contains("native_footer_clock_wakes_at_the_next_local_minute_without_busy_polling")
            && session_footer.contains("native_hidden_footer_or_clock_performs_no_clock_read_and_schedules_no_wake")
            && router.contains("route.window.screen.context_manager.update_titles();")
            && router.contains("route.request_redraw();")
            && !screen.contains("session_footer_action_hovered")
            && !screen.contains("SessionFooterAction"),
        "pane footer must remain passive, useful, and live without visible or hidden action controls",
    )?;
    let powershell_view =
        read(&root().join("shell-integration/powershell/automexia.format.ps1xml"))?;
    let powershell_test = read(&root().join("tools/ci/test_powershell.ps1"))?;
    let powershell_integration =
        read(&root().join("tools/ci/test_shell_integration.ps1"))?;
    require(
        powershell_test_output_is_redacted(&powershell_test),
        "PowerShell integration assurance can publish live shell identity bytes into CI logs",
    )?;
    require(
        powershell_identity_fixture_is_fictional(&powershell_integration),
        "PowerShell integration assurance can derive a persistent fixture from live shell identity",
    )?;
    require(
        powershell_view.contains("<Label>Mode</Label>")
            && powershell_view.contains("<Label>Last Modified</Label>")
            && powershell_view.contains("<Label>Size</Label>")
            && powershell_view.contains("<Label>Name</Label>")
            && !powershell_view.contains("<Label>Icon</Label>")
            && powershell_view.contains("$glyph $displayName")
            && powershell_view.contains("ReparsePoint")
            && powershell_view.contains("ConvertFromUtf32")
            && powershell_view.contains("0xF0250")
            && powershell_view.contains("0xF107F")
            && powershell_view.contains("0xF0C82")
            && powershell_view.contains("0xF19F6")
            && powershell_view.contains("255;92;122")
            && powershell_view.contains("PSVersionTable.PSVersion.Major -ge 7")
            && powershell_view.contains("[Console]::IsOutputRedirected")
            && powershell_view.contains("WindowSize.Width -ge 96")
            && powershell_view.contains("38;5;${legacyColor}"),
        "PowerShell filesystem view does not keep composite folder badges and width-safe colors beside native object names",
    )?;
    let posix_folder_filter =
        read(&root().join("shell-integration/posix/automexia-eza-filter.pl"))?;
    require(
        posix_folder_filter.contains("generic_folder")
            && posix_folder_filter.contains("0xF0250")
            && posix_folder_filter.contains("0xF107F")
            && posix_folder_filter.contains("0xF19F6")
            && posix_folder_filter.contains("0xF0870"),
        "POSIX eza compatibility path does not provide composite folder badges",
    )?;
    let cmd_integration = read(&root().join("shell-integration/cmd/automexia.cmd"))?;
    let cmd_listing = read(&root().join("shell-integration/cmd/automexia-ls.ps1"))?;
    require(
        cmd_integration.is_ascii()
            && cmd_integration.contains("SetUserVar=automexia_shell_name=Q01E")
            && cmd_integration.contains("set \"AUTOMEXIA_CMD_IDENTITY=")
            && cmd_integration.contains("PROMPT=%AUTOMEXIA_CMD_IDENTITY%")
            && cmd_integration.contains("AUTOMEXIA_CMD_PROMPT_GLYPH")
            && cmd_integration.contains("]7;file:///$P")
            && cmd_integration.contains("]133;A")
            && cmd_integration.contains("]133;P;k=c")
            && cmd_integration.contains("]133;B")
            && cmd_integration.contains("doskey ls=call")
            && !cmd_integration.contains("doskey dir=")
            && cmd_listing.contains("Update-FormatData -PrependPath")
            && cmd_listing.contains("Get-ChildItem @parameters | Format-Table"),
        "CMD integration does not preserve shell identity, semantic prompts, native DIR, and icon-aware ls",
    )?;
    let vt_handler = read(&root().join("rio-vt/src/performer/handler.rs"))?;
    let vt_parser = read(&root().join("rio-vt/src/performer/parser/mod.rs"))?;
    require(
        vt_handler.contains(r#""TN" | "name" => Some("automexia".to_string())"#)
            && vt_handler.contains("MAX_XTGETTCAP_REQUEST_LEN")
            && vt_handler.contains("MAX_APC_SEQUENCE_LEN")
            && vt_handler.contains("MAX_RETAINED_SYNC_BUFFER_CAPACITY")
            && vt_handler.contains("MAX_RETAINED_APC_BUFFER_CAPACITY")
            && vt_handler.contains(
                "control_string_buffers_allocate_lazily_and_release_large_high_water",
            )
            && vt_handler.contains("warn_control_string_discard")
            && vt_handler.contains("further reports are exponentially rate-limited")
            && !vt_handler.contains("[unhandled osc_dispatch]")
            && vt_parser.contains("MAX_OSC_RAW_LEN")
            && vt_parser.contains("MAX_RETAINED_OSC_HEAP_CAPACITY")
            && vt_parser.contains("osc_overflowed")
            && vt_parser.contains("warn_oversized_osc")
            && vt_parser.contains("oversized_osc_is_dropped_and_next_sequence_recovers")
            && vt_parser.contains("osc_buffer_is_bounded_and_releases_attack_high_water")
            && vt_parser.contains("cancelled_osc_is_not_dispatched_and_next_sequence_recovers")
            && vt_handler.contains("cancelled_xtgettcap_is_not_dispatched_and_next_request_recovers")
            && vt_handler.contains("cancelled_apc_is_not_dispatched_and_next_request_recovers"),
        "PTY control-string identity, hard bounds, or discard/recovery contracts are missing",
    )?;
    let application = read(&app.join("src/application.rs"))?;
    let confirm_quit = read(&app.join("src/renderer/confirm_quit.rs"))?;
    let chrome_theme = read(&app.join("src/renderer/ui_theme.rs"))?;
    let modal_renderer = read(&root().join("sugarloaf/src/renderer/mod.rs"))?;
    let modal_sugarloaf = read(&root().join("sugarloaf/src/sugarloaf.rs"))?;
    let modal_text = read(&root().join("sugarloaf/src/text.rs"))?;
    for relative in [
        "settings_view.rs",
        "settings_theme_gallery.rs",
        "settings_font_picker.rs",
        "renderer/command_palette.rs",
        "renderer/command_palette/shortcut_editor.rs",
        "renderer/confirm_quit.rs",
        "renderer/connection_hub.rs",
        "renderer/connection_hub/profiles.rs",
        "renderer/connection_hub/credentials.rs",
        "renderer/assistant.rs",
        "renderer/compatibility_inspector.rs",
    ] {
        require(
            chrome_contract::live_terminal_exterior(&read(
                &app.join("src").join(relative),
            )?),
            &format!(
                "{relative} must retain the live terminal outside opaque modal cards"
            ),
        )?;
    }
    require(
        palette.contains("sugarloaf.begin_modal_layer()")
            && palette.contains("sugarloaf.end_modal_layer()")
            && !palette.contains("text_mut().clear()")
            && chrome_contract::shared_modal_tokens(&palette, &confirm_quit, &chrome_theme)
            && confirm_quit.contains("ConfirmQuitAction")
            && confirm_quit.contains("hit_test_requires_an_active_explicit_button")
            && confirm_quit.contains("layout_stays_inside_extreme_viewports")
            && renderer_root.contains("if self.confirm_quit.is_active()")
            && application.contains("confirm_quit.hit_test(")
            && screen.contains(r#""confirm-quit" =>"#)
            && screen.contains(r#""dismiss-modal" =>"#)
            && screen.contains(r#""confirm_quit_active": window.confirm_quit_active"#)
            && modal_renderer.contains("fn finish_composition_phases(")
            && modal_renderer.contains(
                "modal_primitives_are_physically_appended_after_base_primitives",
            )
            && modal_renderer.contains("pub fn render_modal")
            && modal_sugarloaf.contains("load: wgpu::LoadOp::Load")
            && modal_sugarloaf.contains("self.renderer.render_modal")
            && modal_text.contains("modal_instance_buffers"),
        "palette and close confirmation lack exclusive input, opaque responsive surfaces, topmost cross-backend composition, or native observability",
    )?;
    require(
        application.contains("enum RuntimeConfigReload")
            && application.contains("RuntimeConfigReload::KeepLastGood")
            && application.contains("prepare_runtime_config_reload")
            && application.contains("prepared_font_library")
            && application.contains("prepare_runtime_font_reload")
            && application.contains("missing_font_reload_is_rejected_before_live_state_mutation")
            && application.contains("replace_quake_hotkeys")
            && !application.contains(
                "Err(error) => (rio_backend::config::Config::default(), Some(error))",
            ),
        "runtime configuration reload can replace last-known-good state after a load failure",
    )?;
    let global_hotkey = read(&app.join("src/global_hotkey.rs"))?;
    require(
        global_hotkey.contains("replace_registered_hotkeys")
            && global_hotkey.contains("parse_quake_hotkeys")
            && global_hotkey.contains("partial_hotkey_addition_is_rolled_back_before_removal")
            && global_hotkey.contains("failed_hotkey_removal_rolls_back_new_registration"),
        "runtime global-hotkey reload lacks validation, transactional replacement, or rollback tests",
    )?;
    let image_model = read(&root().join("automexia-image/src/lib.rs"))?;
    let image_preview = read(&app.join("src/image_preview.rs"))?;
    let image_renderer = read(&root().join("sugarloaf/src/renderer/mod.rs"))?;
    let image_sugarloaf = read(&root().join("sugarloaf/src/sugarloaf.rs"))?;
    let xtask_source = read(&root().join("tools/xtask/src/main.rs"))?;
    let ci_workflow = read(&root().join(".github/workflows/ci.yml"))?;
    let mouse = read(&app.join("src/mouse/mod.rs"))?;
    let native_resize =
        read(&root().join("tests/integration/resize-stress-windows.ps1"))?;
    require(
        image_model.contains("pub fn image_path_tokens_in_line")
            && image_model.contains("row_tokenizer_supports_icons_quotes_unicode_and_multiple_images")
            && image_preview.contains("Duration::from_millis(100)")
            && image_preview.contains("pub fn dismiss_hover")
            && image_preview.contains("pub fn is_pinned")
            && screen.contains("pub fn activate_image_preview_at_pointer")
            && screen.contains("fn navigate_image_preview")
            && screen.contains("NamedKey::ArrowDown")
            && screen.contains("NamedKey::Escape")
            && application.contains("image_preview_click_latched")
            && mouse.contains("pub image_preview_click_latched: bool")
            && native_resize.contains("native image hover click and arrow browsing")
            && native_resize.contains("Plain hover did not decode")
            && native_resize.contains("Click-to-pin and Right Arrow")
            && image_model.contains("every_enabled_raster_codec_decodes_with_exact_rgba_accounting")
            && image_model.contains("deterministic_malformed_and_mutated_input_storm_preserves_all_bounds")
            && image_model.contains("repeated_decode_and_cache_hits_do_not_retain_file_handles_or_write_sidecars")
            && image_model.contains("cache_accounting_remains_bounded_under_replacement_storms")
            && image_preview.contains("native_image_resource_stats")
            && image_preview.contains("thumbnail_cache_entries")
            && image_sugarloaf.contains("pub struct NativeImageResourceStats")
            && image_renderer.contains("native_image_texture_usage")
            && image_renderer.contains("saturating_sub(old.bytes)")
            && native_resize.contains("ImagePreviewLifecycleCycles")
            && native_resize.contains("Test-AutomexiaImageResources")
            && native_resize.contains("image_preview_lifecycle = [ordered]@{")
            && native_resize.contains("CompositingMode.SourceCopy")
            && native_resize.contains("image_preview_pixels = [ordered]@{")
            && xtask_source.contains("verify_native_image_backend_equivalence")
            && ci_workflow.contains("cargo xtask test image-rendering")
            && usage().contains("test image-rendering [--native-gui]"),
        "local image quick look must preserve bounded discovery/decode, exact CPU/GPU lifecycle accounting, repeated leak checks, native pixels, and one required contributor gate",
    )?;
    require(
        native_resize.contains("[string]$ModalCaptureDirectory")
            && native_resize.contains("topmost command palette composition")
            && native_resize.contains("topmost close confirmation composition")
            && native_resize.contains("exclusive modal ownership")
            && native_resize.contains("modal_composition = [ordered]@{")
            && native_resize.contains("SetCaptureTopmost($window, $true)"),
        "native Windows stress does not verify exclusive palette/quit ownership and real composited modal frames",
    )?;
    let control_string_fuzz =
        read(&root().join("fuzz/fuzz_targets/control_string_bounds.rs"))?;
    let nightly = read(&root().join(".github/workflows/nightly.yml"))?;
    require(
        control_string_fuzz.contains("retained_limit + 257")
            && control_string_fuzz.contains("Automexia recovered")
            && nightly.contains("control_string_bounds"),
        "hostile control-string fuzz coverage is missing from the nightly matrix",
    )?;
    let image_decoder_fuzz = read(&root().join("fuzz/fuzz_targets/image_decoder.rs"))?;
    require(
        image_decoder_fuzz.contains("decode_bounded_bytes")
            && image_decoder_fuzz.contains("image_path_tokens_in_line")
            && image_decoder_fuzz.contains("path_token_at_line")
            && read(&root().join("automexia-image/src/lib.rs"))?
                .contains("bytes.len() as u64 > MAX_FILE_BYTES")
            && nightly.contains("image_decoder")
            && nightly.contains("rustup toolchain install nightly-2026-08-25 --profile minimal")
            && nightly.contains("cargo +nightly-2026-08-25 fuzz run")
            && nightly.contains("-rss_limit_mb=768 -timeout=15")
            && nightly.contains("cargo +nightly-2026-08-25 test -p automexia-image --lib")
            && xtask_source.contains("mktemp -d /tmp/automexia-image-fuzz.XXXXXX")
            && xtask_source.contains("fuzz_workspace/corpus")
            && xtask_source.contains("source_root=$1")
            && xtask_source.contains(r#"tar -C \"$source_root\""#)
            && xtask_source.contains(r#"cd \"$fuzz_workspace/source\""#)
            && xtask_source.contains("tempfile::Builder::new()")
            && xtask_source.contains("workspace.path().join(\"corpus\")")
            && usage().contains("test image-decoder-fuzz [--seconds N]"),
        "bounded image decoder/token fuzzing must use explicit nightly, sanitizer/RSS/time limits, disposable build/corpus storage, and a supported local runner",
    )?;
    let wsl_development = read(&root().join("docs/WSL-DEVELOPMENT.md"))?;
    require(
        xtask_source.contains("fn wsl_windows_drive")
            && xtask_source.contains("fn report_workspace_io_health")
            && xtask_source.contains("fn require_native_wsl_workspace")
            && xtask_source.contains("AUTOMEXIA_ALLOW_SLOW_WSL_MOUNT")
            && xtask_source.contains("require_native_wsl_workspace(\"the exhaustive verification gate\")")
            && xtask_source.contains("require_native_wsl_workspace(\"the persistent Automexia application build\")")
            && xtask_source.contains("require_native_wsl_workspace(\"the Phase 0 QA evidence gate\")")
            && wsl_development.contains("## Supported dual-native layout")
            && wsl_development.contains("## Workflow safeguards")
            && wsl_development.contains("## Windows-triggered fuzzing"),
        "WSL-native workspace detection, heavy-workflow preflight, or contributor guidance is incomplete",
    )?;

    let devops_manifest = read(&root().join("automexia-devops/src/lib.rs"))?;
    let devops_capabilities = devops_manifest
        .split("pub const MANIFEST")
        .nth(1)
        .and_then(|manifest| manifest.split("};").next())
        .ok_or("DevOps manifest block is missing")?;
    require(
        !app.join("src/automexia/builtins/devops/context.rs")
            .exists()
            && !app.join("src/automexia/builtins/devops/model.rs").exists()
            && !app
                .join("src/automexia/builtins/devops/semantics.rs")
                .exists(),
        "extracted DevOps implementation files still exist inside the frontend",
    )?;
    for capability in ["Capability::FilesystemRead", "Capability::EnvironmentRead"] {
        require(
            devops_capabilities.contains(capability),
            &format!("DevOps manifest is missing {capability}"),
        )?;
    }
    for excessive in [
        "Capability::TerminalOutputRead",
        "Capability::UiOverlay",
        "Capability::SessionLaunch",
        "Capability::ProcessSpawn",
        "Capability::Network",
        "Capability::Clipboard",
    ] {
        require(
            !devops_capabilities.contains(excessive),
            &format!("DevOps manifest declares excessive privilege {excessive}"),
        )?;
    }
    verify_devops_passive_manifest(&devops_manifest)?;
    verify_core_output_semantics(
        &read(&app.join("src/automexia/mod.rs"))?,
        &read(&app.join("src/automexia/output_semantics.rs"))?,
        &read(&app.join("src/grid_emit.rs"))?,
        &read(&app.join("src/renderer/inline_tables.rs"))?,
        &read(&app.join("src/renderer/mod.rs"))?,
    )?;

    let ssh_root = root().join("extensions/devops-ssh");
    let ssh_manifest = read(&ssh_root.join("src/lib.rs"))?;
    let ssh_capabilities = ssh_manifest
        .split("pub const MANIFEST")
        .nth(1)
        .and_then(|manifest| manifest.split("};").next())
        .ok_or("OpenSSH inventory manifest block is missing")?;
    require(
        ssh_capabilities.contains("default_enabled: false")
            && ssh_capabilities.contains("Capability::FilesystemRead"),
        "OpenSSH inventory must remain nonactivated with exact filesystem-read authority",
    )?;
    for excessive in [
        "Capability::EnvironmentRead",
        "Capability::TerminalOutputRead",
        "Capability::UiOverlay",
        "Capability::SessionLaunch",
        "Capability::ProcessSpawn",
        "Capability::Network",
        "Capability::Clipboard",
    ] {
        require(
            !ssh_capabilities.contains(excessive),
            &format!("OpenSSH inventory declares excessive privilege {excessive}"),
        )?;
    }
    let ssh_source = [
        read(&ssh_root.join("src/inventory.rs"))?,
        read(&ssh_root.join("src/model.rs"))?,
        read(&ssh_root.join("src/persistence.rs"))?,
        read(&ssh_root.join("src/refresh.rs"))?,
        read(&ssh_root.join("src/secure_fs.rs"))?,
    ]
    .join("\n");
    for invariant in [
        "MAX_SOURCE_FILE_BYTES: usize = 1024 * 1024",
        "MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024",
        "MAX_SOURCE_FILES: usize = 128",
        "MAX_INCLUDE_DEPTH: usize = 8",
        "MAX_ALIASES: usize = 10_000",
        "MAX_VALUE_BYTES: usize = 4 * 1024",
        "PROTECTED_DACL_SECURITY_INFORMATION",
        "if directory { 0o700 } else { 0o600 }",
        "RecursiveMode::NonRecursive",
        "last_good",
        "scan_inventory_cancellable",
        "WatchPlan::from_scan",
        "FILE_FLAG_OPEN_REPARSE_POINT",
    ] {
        require(
            ssh_source.contains(invariant),
            &format!("OpenSSH inventory lost required D4 invariant {invariant}"),
        )?;
    }
    for forbidden in [
        "std::process::Command",
        "Command::new",
        "TcpStream",
        "UdpSocket",
        "reqwest",
        "ssh -G",
    ] {
        require(
            !ssh_source.contains(forbidden),
            &format!(
                "OpenSSH inventory crossed its non-executing boundary with {forbidden}"
            ),
        )?;
    }
    require(
        read(&root().join("fuzz/Cargo.toml"))?.contains("openssh_inventory")
            && read(&root().join(".github/workflows/nightly.yml"))?
                .contains("openssh_inventory")
            && read(&root().join("tools/ci/qa.py"))?.contains("benchmark-ssh-inventory")
            && ssh_root.join("benches/openssh_inventory.rs").is_file(),
        "OpenSSH inventory fuzz or benchmark assurance is missing",
    )?;

    let connection_model = [
        read(&root().join("automexia-connectivity/src/connections/automation.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/documents.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/model.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/planner.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/state.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/validation.rs"))?,
        read(&root().join("automexia-connectivity/src/connections/workspace.rs"))?,
    ]
    .join("\n");
    let connection_hub = read(&root().join("automexia-ui-model/src/connection_hub.rs"))?;
    for invariant in [
        "pub struct ConnectionDefinition",
        "pub struct ConnectionObservation",
        "pub struct ConnectionIntent",
        "pub struct ConnectionReview",
        "pub struct ConnectionReceipt",
        "pub struct ConnectionProfileV1",
        "pub struct AutomationRecipeV1",
        "pub struct AutomationStepV1",
        "pub struct TunnelDefinitionV1",
        "pub struct ResolvedConnectionPlan",
        "MAX_STEPS_PER_RECIPE: usize = 64",
        "MAX_TUNNELS_PER_PROFILE: usize = 32",
        "execution_enabled: false",
        "AuthorityKind::Process",
        "AuthorityKind::Network",
        "AuthorityKind::Credential",
        "AuthorityKind::Pty",
        "AuthorityKind::Listener",
    ] {
        require(
            connection_model.contains(invariant),
            &format!("F2 connection model lost required invariant {invariant}"),
        )?;
    }
    for invariant in [
        "pub enum HubLayout",
        "pub enum HubContentState",
        "background_inert: true",
        "focus_trapped: true",
        "execution_enabled: false",
        "pty_resize_requested: false",
        "project_connection_review",
        "project_recipe_planner",
    ] {
        require(
            connection_hub.contains(invariant),
            &format!("F2 Hub model lost required invariant {invariant}"),
        )?;
    }
    let f2_source = format!("{connection_model}\n{connection_hub}");
    for forbidden in [
        "std::process",
        "Command::new",
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "std::fs",
        "tokio::process",
        "tokio::net",
        "reqwest",
        "unsafe {",
    ] {
        require(
            !f2_source.contains(forbidden),
            &format!("F2 connection model crossed its disabled authority boundary with {forbidden}"),
        )?;
    }
    require(
        read(&root().join("fuzz/Cargo.toml"))?.contains("connection_planning")
            && read(&root().join(".github/workflows/nightly.yml"))?
                .contains("connection_planning")
            && read(&root().join("tools/ci/qa.py"))?
                .contains("benchmark-connection-planning")
            && root()
                .join("automexia-connectivity/benches/connection_planning.rs")
                .is_file(),
        "F2 connection planning fuzz or benchmark assurance is missing",
    )?;
    for engine in ["rio-vt", "teletypewriter", "sugarloaf", "rio-window"] {
        let package = packages
            .iter()
            .find(|package| package["name"] == engine)
            .ok_or_else(|| format!("engine package {engine} is missing"))?;
        let depends_on_frontend =
            package["dependencies"]
                .as_array()
                .is_some_and(|dependencies| {
                    dependencies.iter().any(|dependency| {
                        dependency["name"].as_str()
                            == Some(identity.package_name.as_str())
                    })
                });
        require(
            !depends_on_frontend,
            &format!("{engine} depends on the Automexia frontend"),
        )?;
    }
    println!("PASS: dependency graph and render/PTY/extension boundaries verified");
    Ok(())
}

fn pane_shortcut_defaults_present(bindings: &str) -> bool {
    // Windows and Unix own separate platform tables. Both must retain all four
    // approved chords and all three terminal-mode exclusions.
    [
        r#""j", ModifiersState::ALT, ~BindingMode::ALT_SCREEN, ~BindingMode::SEARCH, ~BindingMode::VI; Action::CloneSplitRight"#,
        r#""d", ModifiersState::ALT, ~BindingMode::ALT_SCREEN, ~BindingMode::SEARCH, ~BindingMode::VI; Action::CloneSplitDown"#,
        r#""j", ModifiersState::ALT | ModifiersState::SHIFT, ~BindingMode::ALT_SCREEN, ~BindingMode::SEARCH, ~BindingMode::VI; Action::SplitRight"#,
        r#""d", ModifiersState::ALT | ModifiersState::SHIFT, ~BindingMode::ALT_SCREEN, ~BindingMode::SEARCH, ~BindingMode::VI; Action::SplitDown"#,
    ]
    .iter()
    .all(|fragment| bindings.matches(fragment).count() == 2)
        && ["+", "=", "-", "_"].iter().all(|key| {
            !bindings.contains(&format!(r#""{key}", ModifiersState::ALT | ModifiersState::SHIFT,"#))
        })
        && ["e", "r"].iter().all(|key| {
            !bindings.contains(&format!(r#""{key}", ModifiersState::ALT,"#))
                && !bindings.contains(&format!(r#""{key}", ModifiersState::ALT | ModifiersState::SHIFT,"#))
        })
}

/// Recognize both direct assignment and allocation-preserving `clone_from`
/// snapshots. Whitespace is deliberately ignored so rustfmt layout changes do
/// not weaken or spuriously break this architecture invariant.
fn snapshots_renderable_field(renderer: &str, field: &str) -> bool {
    let normalized = renderer.replace("\r\n", "\n");
    let renderer = normalized.as_str();
    let production = renderer
        .split("\n#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or(renderer);
    let compact: String = production
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let destination = format!("renderable_content.{field}");
    if compact.contains(&format!("{destination}="))
        || compact.contains(&format!("{destination}.clone_from("))
        || compact.contains(&format!(
            "sync_optional_metadata(&mutcontext.{destination},"
        ))
        || compact.contains(&format!("sync_optional_metadata(&mut{destination},"))
    {
        return true;
    }

    // Follow the actual shared snapshot owner, never a dead helper or test copy.
    if !compact
        .contains("sync_session_metadata(&mutcontext.renderable_content,&*terminal);")
    {
        return false;
    }
    let Some((_, helper)) = production.split_once("fn sync_session_metadata<") else {
        return false;
    };
    let Some((helper, _)) = helper.split_once("\n}\n") else {
        return false;
    };
    let helper: String = helper.chars().filter(|c| !c.is_whitespace()).collect();
    let observation = "letadmission=content.session_metadata.observe(terminal);";
    let guard = "ifmatches!(admission,session_metadata::Admission::Retain){return;}";
    let binding = "letmetadata=|name:&str|admission.value(terminal,name);";
    let Some(observation_end) = helper.find(observation).map(|i| i + observation.len())
    else {
        return false;
    };
    let Some(guard_end) = helper.find(guard).map(|i| i + guard.len()) else {
        return false;
    };
    let Some(binding_end) = helper.find(binding).map(|i| i + binding.len()) else {
        return false;
    };
    if guard_end <= observation_end || binding_end <= guard_end {
        return false;
    }
    let helper = helper.replace(",)", ")");
    let write = match field {
        "current_directory" | "terminal_title" => {
            // Admission must bound hostile OSC metadata before any owned copy,
            // and clear an oversized old value even when readiness is retained.
            let fragments: &[&str] = if field == "current_directory" {
                &[
                    "letlimit=automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES;",
                    "letoversized_cwd=terminal.current_directory.as_ref().is_some_and(|path|path.as_os_str().len()>limit);",
                    "ifoversized_cwd{content.current_directory=None;}",
                    observation,
                    guard,
                    binding,
                    "letbounded_cwd=terminal.current_directory.as_ref().filter(|path|path.as_os_str().len()<=limit);",
                    "if(oversized_cwd||!retain_seed||bounded_cwd.is_some())&&content.current_directory.as_ref()!=bounded_cwd{content.current_directory=bounded_cwd.cloned();}",
                ]
            } else {
                &[
                    "letlimit=automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES;",
                    "letoversized_title=terminal.title.len()>limit;",
                    "ifoversized_title{content.terminal_title.clear();}",
                    observation,
                    guard,
                    binding,
                    "letbounded_title=if!oversized_title{terminal.title.as_str()}else{\"\"};",
                    "if(oversized_title||!retain_seed||!terminal.title.trim().is_empty())&&content.terminal_title!=bounded_title{content.terminal_title.clear();content.terminal_title.push_str(bounded_title);}",
                ]
            };
            let mut remainder = helper.as_str();
            for fragment in fragments {
                let Some((_, rest)) = remainder.split_once(fragment) else {
                    return false;
                };
                remainder = rest;
            }
            return true;
        }
        "shell_integration" => {
            "content.shell_integration=live_shell_integration;".to_owned()
        }
        "shell_environment" => {
            "automexia_devops::sync_location_hints(&mutcontent.shell_environment,"
                .to_owned()
        }
        "shell_distro" | "shell_os_version" | "shell_name" | "shell_user"
        | "shell_path" => {
            let key = match field {
                "shell_distro" => "automexia_distro",
                "shell_os_version" => "automexia_os_version",
                "shell_name" => "automexia_shell_name",
                "shell_user" => "automexia_shell_user",
                _ => "automexia_shell_path",
            };
            format!("sync_optional_metadata(&mutcontent.{field},metadata(\"{key}\"))")
        }
        _ => return false,
    };
    let binding_end = helper
        .find(binding)
        .map(|i| i + binding.len())
        .unwrap_or(usize::MAX);
    if field == "shell_environment"
        && !helper.contains("|name|metadata(name).map(String::as_str)")
    {
        return false;
    }
    if field == "shell_integration"
        && !helper.contains("letlive_shell_integration=metadata(\"automexia_shell\").is_some_and(|value|value==\"1\");")
    {
        return false;
    }
    helper
        .find(&write)
        .is_some_and(|index| index >= binding_end)
}

fn verify_devops_passive_manifest(source: &str) -> TaskResult {
    let block = source
        .split("pub const MANIFEST")
        .nth(1)
        .and_then(|manifest| manifest.split("};").next())
        .ok_or("DevOps manifest block is missing")?;
    let compact: String = block.chars().filter(|c| !c.is_whitespace()).collect();
    let declared = compact
        .split_once("capabilities:&[")
        .and_then(|(_, remainder)| remainder.split_once(']'))
        .map(|(capabilities, _)| capabilities.split(',').collect::<Vec<_>>())
        .ok_or("DevOps manifest capability list is missing")?;
    require(
        declared == ["Capability::FilesystemRead", "Capability::EnvironmentRead"],
        "DevOps passive manifest must declare only filesystem and environment read",
    )?;
    require(
        !source.contains("mod semantics;") && !source.contains("classify_row_text"),
        "generic output classification must remain core-owned",
    )
}

fn verify_core_output_semantics(
    core_mod: &str,
    classifier: &str,
    grid: &str,
    inline_table: &str,
    renderer: &str,
) -> TaskResult {
    let compact_classifier: String =
        classifier.chars().filter(|c| !c.is_whitespace()).collect();
    let compact_renderer: String =
        renderer.chars().filter(|c| !c.is_whitespace()).collect();
    require(
        core_mod.contains("pub mod output_semantics;")
            && classifier.contains("pub fn classify_row_text(")
            && classifier.contains("pub fn classify_row(")
            && classifier.contains("mod kubernetes_tables;")
            && classifier.contains("pub use kubernetes_tables::RowClassifier;")
            && classifier.contains("mod operational;")
            && classifier.contains("pub use operational::operational_progress;")
            && compact_classifier.contains("presentation.kubernetes_highlighting")
            && compact_classifier.contains("presentation.output_highlighting")
            && grid.contains("crate::automexia::output_semantics::appearance_for(")
            && grid.contains("crate::automexia::output_semantics::classify_row(scratch)")
            && grid.contains("crate::automexia::output_semantics::RowClassifier::default()")
            && grid.contains("let Some(operational) = operational_progress(scratch)")
            && grid.contains("classifier.classify_after_operational_check(scratch)")
            && inline_table.contains("crate::automexia::output_semantics::RowClassifier::default()")
            && inline_table.contains("classifier.classify(&surface.table.source()[ri])")
            && compact_renderer.contains(
                "highlight:self.presentation.output_highlighting.then_some(self.presentation.highlight)",
            )
            && compact_renderer.contains(
                "kubernetes_highlight:self.presentation.kubernetes_highlighting.then_some(self.presentation.kubernetes)",
            )
            && compact_renderer.contains(
                "background:self.presentation.command_output_highlighting.then_some(self.presentation.command_output)",
            )
            && !grid.contains("automexia_devops::classify_row_text")
            && !inline_table.contains("automexia_devops::classify_row_text"),
        "output domains and independent presentation gates must remain core-owned",
    )
}

fn verify_identity() -> TaskResult {
    let root = root();
    let identity = product_identity()?;
    let required = vec![
        ("Cargo.toml", format!("version = \"{}\"", identity.version)),
        ("Cargo.toml", identity.application_id.clone()),
        ("README.md", identity.product_name.clone()),
        (
            "packaging/linux/automexia-terminal.desktop",
            format!("Exec={}", identity.executable),
        ),
        (
            "packaging/linux/automexia-terminal.desktop",
            format!("StartupWMClass={}", identity.wm_class),
        ),
        (
            "packaging/linux/automexia-terminal.desktop",
            format!("x-scheme-handler/{}", identity.url_scheme),
        ),
        (
            "apps/automexia-terminal/Cargo.toml",
            identity.application_id.clone(),
        ),
        (
            "packaging/macos/Info.plist",
            identity.application_id.clone(),
        ),
        (
            "packaging/macos/Info.plist",
            "<string>@AUTOMEXIA_VERSION@</string>".to_owned(),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("TERM_PROGRAM: &str = \"{}\"", identity.term_program),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("PRODUCT_NAME: &str = \"{}\"", identity.product_name),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("EXECUTABLE_NAME: &str = \"{}\"", identity.executable),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("APPLICATION_ID: &str = \"{}\"", identity.application_id),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("WM_CLASS: &str = \"{}\"", identity.wm_class),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("DESKTOP_ENTRY: &str = \"{}\"", identity.package_name),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!("URL_SCHEME: &str = \"{}\"", identity.url_scheme),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!(
                "CONFIG_HOME_ENV: &str = \"{}\"",
                identity.config_home_environment
            ),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!(
                "LOG_LEVEL_ENV: &str = \"{}\"",
                identity.log_level_environment
            ),
        ),
        (
            "rio-backend/src/config/product.rs",
            format!(
                "SHELL_INTEGRATION_ENV: &str = \"{}\"",
                identity.shell_integration_environment
            ),
        ),
        (
            "rio-vt/src/performer/handler.rs",
            r#""TN" | "name" => Some("automexia".to_string())"#.to_owned(),
        ),
        (
            "rio-vt/src/error/mod.rs",
            "Error initializing Automexia Terminal".to_owned(),
        ),
        (
            "rio-window/src/platform_impl/windows/event_loop.rs",
            "Close Automexia Terminal?".to_owned(),
        ),
        (
            "apps/automexia-terminal/src/renderer/confirm_quit.rs",
            "Close Automexia?".to_owned(),
        ),
        (
            "packaging/windows/automexia.wxs",
            "AutomexiaContextMenuComponents".to_owned(),
        ),
    ];
    for (path, needle) in required {
        let content = read(&root.join(path))?;
        require(
            content.contains(&needle),
            &format!("{path} is missing canonical identity {needle:?}"),
        )?;
    }

    for path in [
        "rio-vt/src/error/mod.rs",
        "rio-window/src/platform_impl/windows/event_loop.rs",
        "rio-window/src/platform_impl/macos/app_delegate.rs",
    ] {
        let content = read(&root.join(path))?;
        for stale in ["Rio terminal", "Rio will proceed", "Close Rio", "Quit Rio"] {
            require(
                !content.contains(stale),
                &format!("{path} retains user-facing inherited identity {stale:?}"),
            )?;
        }
    }

    let scopes = [
        root.join("apps/automexia-terminal"),
        root.join("packaging"),
        root.join("shell-integration"),
        root.join("sugarloaf"),
        root.join("teletypewriter"),
        root.join("misc"),
    ];
    let forbidden = [
        "\"Rio Terminal",
        "\"Rio Settings",
        "Rio: Runtime Error",
        "rioterm.com",
        "rio://",
        "com.rioterm",
        "frontends/rioterm",
        "target/release/rio",
        "RIO_VULKAN_",
        "TERM=rio",
        "xterm-rio",
    ];
    let forbidden_product_phrases = [
        "inside a Rio window",
        "Run inside a Rio window",
        "Rio's terminal app",
        "NULL restores Rio's default theme",
    ];
    let mut failures = Vec::new();
    for scope in scopes {
        for path in files_under(&scope)? {
            if !is_text_file(&path) {
                continue;
            }
            let content = read(&path)?;
            for token in forbidden {
                if content.contains(token) {
                    failures.push(format!(
                        "{} contains forbidden user-facing token {token:?}",
                        display_relative(&path)
                    ));
                }
            }
            for phrase in forbidden_product_phrases {
                if content.contains(phrase) {
                    failures.push(format!(
                        "{} contains forbidden user-facing Rio product phrase {phrase:?}",
                        display_relative(&path)
                    ));
                }
            }
        }
    }
    if failures.is_empty() {
        println!("PASS: canonical Automexia product identity verified");
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

fn verify_provenance() -> TaskResult {
    let root = root();
    let license = read(&root.join("LICENSE"))?;
    require(
        license.contains("Copyright (c) 2022-present Raphael Amorim"),
        "LICENSE lost the upstream Rio copyright notice",
    )?;
    require(
        license.contains("Copyright (c) 2026-present Automexia Contributors"),
        "LICENSE is missing Automexia's separate copyright line",
    )?;
    let notice = read(&root.join("NOTICE.md"))?;
    require(
        notice.contains(RIO_BASE_SHA),
        "NOTICE.md has the wrong fork SHA",
    )?;
    require(
        notice.contains("https://github.com/raphamorim/rio"),
        "NOTICE.md is missing the upstream repository",
    )?;
    require(
        notice.contains("THIRD_PARTY_NOTICES.md")
            && root.join("THIRD_PARTY_NOTICES.md").is_file(),
        "NOTICE.md is missing the vendored-component license index",
    )?;
    run_python("tools/ci/check_vendored_licenses.py")?;

    let metadata = metadata()?;
    for package in metadata["packages"]
        .as_array()
        .ok_or("cargo metadata omitted packages")?
    {
        let publish = package.get("publish");
        require(
            publish.is_some_and(|value| value.as_array().is_some_and(Vec::is_empty)),
            &format!(
                "workspace crate {} is publishable; desktop artifacts are the only v0.4 release surface",
                package["name"].as_str().unwrap_or("unknown")
            ),
        )?;
    }
    println!("PASS: MIT attribution, fork provenance, and private crates verified");
    Ok(())
}

fn package_check() -> TaskResult {
    let root = root();
    let identity = product_identity()?;
    for required in [
        "apps/automexia-terminal/Cargo.toml",
        "apps/automexia-terminal/build.rs",
        ".config/dotnet-tools.json",
        "packaging/windows/automexia.wxs",
        "packaging/windows/automexia-arm64.wxs",
        "packaging/macos/Info.plist",
        "packaging/linux/automexia-terminal.desktop",
        "packaging/linux/io.github.AmjedAllaya.AutomexiaTerminal.metainfo.xml",
        "packaging/linux/nfpm.yaml",
        "packaging/linux/copyright",
        "packaging/linux/changelog.Debian",
        "packaging/linux/automexia.terminfo",
        "assets/brand/ASSET-MANIFEST.toml",
    ] {
        require(
            root.join(required).is_file(),
            &format!("missing {required}"),
        )?;
    }
    let manifest_text = read(&root.join("assets/brand/ASSET-MANIFEST.toml"))?;
    let manifest: toml::Value = toml::from_str(&manifest_text)
        .map_err(|error| format!("invalid brand asset manifest: {error}"))?;
    let release_ready = manifest
        .get("release")
        .and_then(|value| value.get("ready"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    let release = manifest
        .get("release")
        .and_then(toml::Value::as_table)
        .ok_or("brand manifest is missing [release]")?;
    let frontend_manifest_text =
        read(&root.join(&identity.frontend_path).join("Cargo.toml"))?;
    let frontend_manifest: toml::Value = toml::from_str(&frontend_manifest_text)
        .map_err(|error| format!("invalid frontend Cargo.toml: {error}"))?;
    let packager = frontend_manifest
        .get("package")
        .and_then(|value| value.get("metadata"))
        .and_then(|value| value.get("packager"))
        .ok_or("frontend Cargo.toml is missing package.metadata.packager")?;
    require(
        packager.get("product-name").and_then(toml::Value::as_str)
            == Some(identity.product_name.as_str()),
        "cargo-packager product name is not canonical",
    )?;
    require(
        packager.get("identifier").and_then(toml::Value::as_str)
            == Some(identity.application_id.as_str()),
        "cargo-packager application ID is not canonical",
    )?;
    require(
        packager
            .get("wix")
            .and_then(|value| value.get("component-group-refs"))
            .and_then(toml::Value::as_array)
            .is_some_and(|refs| {
                refs.iter()
                    .any(|value| value.as_str() == Some("AutomexiaContextMenuComponents"))
            }),
        "cargo-packager does not include the Automexia WiX context-menu fragment",
    )?;
    let dotnet_tools = read(&root.join(".config/dotnet-tools.json"))?;
    let arm64_wix = read(&root.join("packaging/windows/automexia-arm64.wxs"))?;
    require(
        dotnet_tools.contains(r#""wix""#)
            && dotnet_tools.contains(r#""version": "5.0.2""#)
            && arm64_wix.contains("ProgramFiles6432Folder")
            && arm64_wix.contains("Bitness=\"always64\"")
            && arm64_wix.contains("AutomexiaExecutable")
            && arm64_wix.contains("Software\\Classes\\automexia")
            && arm64_wix.contains("A4783F75-5705-4F89-B0BF-A74562D6601D"),
        "ARM64 MSI must use the pinned WiX 5 tool, 64-bit directories/components, stable upgrade identity, executable, context menu, and URL protocol",
    )?;
    let windows_resources = read(&root.join("apps/automexia-terminal/build.rs"))?;
    require(
        windows_resources.contains("automexia-terminal.ico")
            && windows_resources.contains("Automexia Terminal")
            && windows_resources.contains("automexia.exe"),
        "Windows executable resources do not use the canonical Automexia identity",
    )?;
    let window_adapter =
        read(&root.join("apps/automexia-terminal/src/router/window.rs"))?;
    require(
        window_adapter.contains("Icon::from_resource(1, None)")
            && window_adapter.contains("automexia-terminal-256.png"),
        "platform window adapters do not load the Automexia application icon",
    )?;
    let terminfo = read(&root.join("packaging/linux/automexia.terminfo"))?;
    require(
        terminfo.contains("automexia|")
            && terminfo.contains("xterm-automexia|")
            && terminfo.contains(r"Sync=\E[?2026%?%p1%{1}%-%tl%eh%;"),
        "terminfo must define both Automexia names and advertise synchronized updates",
    )?;
    let linux_package = read(&root.join("packaging/linux/nfpm.yaml"))?;
    let linux_smoke = read(&root.join("tools/ci/test_linux_package.sh"))?;
    let linux_copyright = read(&root.join("packaging/linux/copyright"))?;
    let debian_changelog = read(&root.join("packaging/linux/changelog.Debian"))?;
    require(
        linux_package.contains("AmjedAllaya@users.noreply.github.com")
            && linux_package.contains("AUTOMEXIA_CHANGELOG")
            && linux_package.contains("automexia.1.gz")
            && linux_package.contains("/usr/share/doc/automexia-terminal/copyright")
            && linux_package.contains("mode: 0644")
            && linux_package.contains("libfontconfig1")
            && linux_copyright.contains("https://github.com/raphamorim/rio")
            && linux_copyright.contains("Permission is hereby granted")
            && debian_changelog.contains(&format!("({}-1)", identity.version.replace('-', "~"))),
        "Linux packages must contain valid maintainer/description metadata, compressed docs, explicit non-executable modes, runtime dependencies, and attributed copyright",
    )?;
    require(
        linux_smoke.contains("package_dir=$(realpath \"$package_dir\")"),
        "Linux package smoke must normalize the package directory before passing local artifacts to apt",
    )?;
    require(
        linux_smoke.contains("rpm -qpl \"$rpm\" | grep -Fx '/usr/bin/automexia' >/dev/null")
            && !linux_smoke.contains("rpm2cpio \"$rpm\" | cpio"),
        "Linux RPM smoke must query the package manifest directly instead of relying on a fragile cpio pipeline",
    )?;
    for size in [16, 32, 48, 64, 128, 256, 512] {
        require(
            linux_package.contains(&format!(
                "/usr/share/icons/hicolor/{size}x{size}/apps/automexia-terminal.png"
            )),
            &format!("Linux package is missing the {size}px application icon"),
        )?;
    }
    if release_ready {
        require(
            release.get("placeholder").and_then(toml::Value::as_bool) == Some(false),
            "release-ready brand manifest still declares placeholder assets",
        )?;
        require(
            release
                .get("rights_verified")
                .and_then(toml::Value::as_bool)
                == Some(true),
            "release-ready brand manifest has no verified redistribution rights",
        )?;
        for field in ["approved_by", "approved_at"] {
            require(
                release
                    .get(field)
                    .and_then(toml::Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty()),
                &format!("release-ready brand manifest is missing {field}"),
            )?;
        }
        let assets = manifest
            .get("asset")
            .and_then(toml::Value::as_array)
            .ok_or("brand manifest has no asset entries")?;
        let required_kinds = [
            "editable-logo-svg",
            "standalone-app-mark-svg",
            "light-dark-monochrome-variants",
            "master-png-1024",
            "windows-ico-16-through-256",
            "macos-icns-16-through-1024",
            "linux-png-16-32-48-64-128-256-512",
            "redistribution-rights-proof",
        ];
        for kind in required_kinds {
            let asset = assets
                .iter()
                .find(|asset| {
                    asset.get("kind").and_then(toml::Value::as_str) == Some(kind)
                })
                .ok_or_else(|| {
                    format!("release-ready brand manifest is missing {kind}")
                })?;
            require(
                asset.get("status").and_then(toml::Value::as_str) == Some("final"),
                &format!("brand asset {kind} is not final"),
            )?;
            let path = asset
                .get("path")
                .and_then(toml::Value::as_str)
                .filter(|path| path.starts_with("assets/brand/"))
                .ok_or_else(|| format!("brand asset {kind} has an invalid path"))?;
            require(
                root.join(path).exists(),
                &format!("brand asset {kind} does not exist at {path}"),
            )?;
        }
        println!("PASS: package metadata and final brand manifest verified");
    } else {
        require(
            release.get("placeholder").and_then(toml::Value::as_bool).is_some(),
            "non-release brand manifest must explicitly declare whether assets are placeholders",
        )?;
        for path in [
            "assets/brand/automexia-terminal-source-512.png",
            "assets/brand/automexia-terminal-1024.png",
            "assets/brand/automexia-terminal.ico",
            "assets/brand/automexia-terminal.icns",
        ] {
            require(
                root.join(path).is_file(),
                &format!("non-release packaging asset is missing: {path}"),
            )?;
        }
        for size in [16, 32, 48, 64, 128, 256, 512] {
            let path = format!("assets/brand/png/automexia-terminal-{size}.png");
            require(
                root.join(&path).is_file(),
                &format!("non-release Linux icon is missing: {path}"),
            )?;
        }
        println!("PASS: package metadata and supplied raster assets verified (stable release remains blocked on final brand approval)");
    }
    Ok(())
}

fn package_runtime_binaries(binary: &Path, target: &str) -> [PathBuf; 4] {
    let suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    [
        binary.to_path_buf(),
        binary.with_file_name(format!("amx{suffix}")),
        binary.with_file_name(format!("automexia-suggestion-helper{suffix}")),
        binary.with_file_name(format!("automexia-ssh-helper{suffix}")),
    ]
}

fn package_conpty_runtime_files(binary: &Path) -> TaskResult<[PathBuf; 3]> {
    let directory = binary.parent().ok_or("release binary has no parent")?;
    Ok([
        directory.join("conpty.dll"),
        directory.join("x64/OpenConsole.exe"),
        directory.join("arm64/OpenConsole.exe"),
    ])
}

fn require_package_runtime_binaries(binaries: &[PathBuf]) -> TaskResult {
    for binary in binaries {
        require(
            binary.is_file(),
            &format!("release runtime binary is missing: {}", binary.display()),
        )?;
    }
    Ok(())
}

fn check_windows_runtime_dependencies(binary: &Path, target: &str) -> TaskResult {
    let python = python_program()
        .ok_or("Python 3 is required to inspect Windows runtime dependencies")?;
    let mut command = Command::new(python);
    command.current_dir(root());
    command.arg("tools/ci/windows_runtime_dependencies.py");
    command.args(package_runtime_binaries(binary, target));
    command.args(package_conpty_runtime_files(binary)?);
    run_command(command, "check Windows runtime dependencies")
}

fn package_target(target: &str) -> TaskResult {
    package_check()?;
    let identity = product_identity()?;
    let skip_build = env::var_os("AUTOMEXIA_PACKAGE_SKIP_BUILD").is_some();
    if !skip_build {
        run(
            "cargo",
            &[
                "build",
                "--release",
                "--locked",
                "--bins",
                "-p",
                &identity.package_name,
                "--target",
                target,
            ],
        )?;
    }

    let binary = release_binary_in(&cargo_target_dir(), target, &identity.executable);
    require_package_runtime_binaries(&package_runtime_binaries(&binary, target))?;
    let output = root().join("target/package").join(target);
    fs::create_dir_all(&output)
        .map_err(|error| format!("could not create {}: {error}", output.display()))?;

    if target.contains("windows") {
        require(
            cfg!(windows),
            "Windows packages must be produced on Windows",
        )?;
        let runtime_root = binary.parent().ok_or("release binary has no parent")?;
        prepare_windows_runtime(runtime_root, target)?;
        check_windows_runtime_dependencies(&binary, target)?;
        if target == "aarch64-pc-windows-msvc" {
            package_windows_arm64(&identity, &binary, &output, target)?;
        } else {
            package_native_desktop(&identity, &binary, &output, target, "wix")?;
        }
        let python =
            python_program().ok_or("Python 3 is required to inspect MSI branding")?;
        let mut branding = Command::new(python);
        branding
            .arg("tools/ci/windows_installer_branding.py")
            .arg(&output)
            .current_dir(root());
        run_command(branding, "check compiled MSI branding")?;
        portable_archive(&identity, target, &binary, &output, "zip")?;
    } else if target.contains("apple-darwin") {
        require(
            cfg!(target_os = "macos"),
            "macOS packages must be produced on macOS",
        )?;
        package_native_desktop(&identity, &binary, &output, target, "app,dmg")?;
    } else if target.contains("linux") {
        require(
            cfg!(target_os = "linux"),
            "Linux packages must be produced on Linux",
        )?;
        package_linux(&identity, target, &binary, &output)?;
    } else {
        return Err(format!("unsupported package target: {target}"));
    }
    println!("PASS: packages staged in {}", output.display());
    Ok(())
}

fn package_native_desktop(
    identity: &ProductIdentity,
    binary: &Path,
    output: &Path,
    target: &str,
    formats: &str,
) -> TaskResult {
    let binaries = binary.parent().ok_or("release binary has no parent")?;
    let python = python_program().ok_or("Python 3 is required for native packaging")?;
    let mut command = Command::new(python);
    command
        .arg("tools/ci/release_identity.py")
        .arg("package")
        .arg(&identity.version)
        .arg("--binaries")
        .arg(normalize_canonical_path(binaries.to_path_buf()))
        .arg("--output")
        .arg(normalize_canonical_path(output.to_path_buf()))
        .args(["--target", target, "--formats", formats])
        .current_dir(root());
    run_command(command, "native desktop packaging")
}

fn windows_installer_version(version: &str) -> Result<&str, String> {
    // The release grammar is `X.Y.Z` or `X.Y.Z-alpha`; the installer carries the
    // numeric part, so no release has to be listed here. The field checks below
    // reject anything else, including `X.Y.Z-beta` and a doubled suffix.
    let numeric = version.strip_suffix("-alpha").unwrap_or(version);
    let fields = numeric.split('.').collect::<Vec<_>>();
    if fields.len() != 3
        || fields.iter().any(|field| {
            field.is_empty()
                || field.len() > 5
                || (field.len() > 1 && field.starts_with('0'))
                || !field.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return Err("release version is not representable by Windows Installer".into());
    }
    for (field, maximum) in fields.iter().zip([255u32, 255, 65535]) {
        if field.parse::<u32>().map_or(true, |value| value > maximum) {
            return Err("release version exceeds Windows Installer limits".into());
        }
    }
    Ok(numeric)
}

fn portable_archive(
    identity: &ProductIdentity,
    target: &str,
    binary: &Path,
    output: &Path,
    extension: &str,
) -> TaskResult {
    let binaries = package_runtime_binaries(binary, target);
    // Validate the entire input set before replacing any previous staging.
    require_package_runtime_binaries(&binaries)?;
    let conpty = if target.contains("windows") {
        let mut files = package_conpty_runtime_files(binary)?.to_vec();
        files.extend(package_powershell_editor_files(binary)?);
        require_package_runtime_binaries(&files)?;
        Some(files)
    } else {
        None
    };
    let staging = output.join("portable");
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|error| format!("could not reset {}: {error}", staging.display()))?;
    }
    fs::create_dir_all(&staging)
        .map_err(|error| format!("could not create {}: {error}", staging.display()))?;
    for runtime in binaries {
        let name = runtime
            .file_name()
            .ok_or("release binary has no filename")?;
        fs::copy(&runtime, staging.join(name))
            .map_err(|error| format!("could not stage {}: {error}", runtime.display()))?;
    }
    if let Some(conpty) = conpty {
        let directory = binary.parent().ok_or("release binary has no parent")?;
        for source in conpty {
            let relative = source
                .strip_prefix(directory)
                .map_err(|_| "ConPTY asset escaped its release directory")?;
            let destination = staging.join(relative);
            fs::create_dir_all(destination.parent().ok_or("ConPTY asset has no parent")?)
                .map_err(|_| "could not create ConPTY package directory")?;
            fs::copy(source, destination)
                .map_err(|_| "could not copy verified ConPTY package asset")?;
        }
    }
    for document in [
        "LICENSE",
        "NOTICE.md",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
    ] {
        fs::copy(root().join(document), staging.join(document))
            .map_err(|error| format!("could not stage {document}: {error}"))?;
    }
    copy_bounded_resource_tree(
        &root().join("shell-integration"),
        &staging.join("shell-integration"),
        128,
        32 * 1024 * 1024,
    )?;
    let archive = output.join(format!(
        "{}-{}-{target}.{extension}",
        identity.package_name, identity.version
    ));
    run_python_args(
        "tools/ci/reproducible_archive.py",
        &[
            "--source",
            staging
                .to_str()
                .ok_or("archive staging path is not UTF-8")?,
            "--output",
            archive.to_str().ok_or("archive output path is not UTF-8")?,
            "--format",
            extension,
        ],
    )
}

fn copy_bounded_resource_tree(
    source: &Path,
    destination: &Path,
    maximum_files: usize,
    maximum_bytes: u64,
) -> TaskResult {
    require(
        source.is_dir() && !path_is_reparse_point(source)?,
        &format!(
            "portable resource root must be a real directory: {}",
            source.display()
        ),
    )?;
    fs::create_dir_all(destination).map_err(|error| {
        format!("could not create {}: {error}", destination.display())
    })?;

    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut pending = vec![(source.to_path_buf(), destination.to_path_buf())];
    while let Some((source_directory, destination_directory)) = pending.pop() {
        let mut entries = fs::read_dir(&source_directory)
            .map_err(|error| {
                format!("could not read {}: {error}", source_directory.display())
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("resource directory entry failed: {error}"))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let source_path = entry.path();
            require(
                !path_is_reparse_point(&source_path)?,
                &format!(
                    "portable resources refuse symlinks/reparse points: {}",
                    source_path.display()
                ),
            )?;
            let destination_path = destination_directory.join(entry.file_name());
            let metadata = fs::symlink_metadata(&source_path).map_err(|error| {
                format!("could not inspect {}: {error}", source_path.display())
            })?;
            if metadata.is_dir() {
                fs::create_dir_all(&destination_path).map_err(|error| {
                    format!("could not create {}: {error}", destination_path.display())
                })?;
                pending.push((source_path, destination_path));
            } else if metadata.is_file() {
                files = files.saturating_add(1);
                bytes = bytes.saturating_add(metadata.len());
                require(
                    files <= maximum_files && bytes <= maximum_bytes,
                    "portable shell resources exceed their file-count or byte ceiling",
                )?;
                fs::copy(&source_path, &destination_path).map_err(|error| {
                    format!(
                        "could not stage portable resource {}: {error}",
                        source_path.display()
                    )
                })?;
            } else {
                return Err(format!(
                    "portable resource is not a regular file or directory: {}",
                    source_path.display()
                ));
            }
        }
    }
    require(files > 0, "portable shell resource tree is empty")
}

fn package_linux(
    identity: &ProductIdentity,
    target: &str,
    binary: &Path,
    output: &Path,
) -> TaskResult {
    for tool in ["scdoc", "gzip", "tic", "nfpm"] {
        require(
            command_on_path(tool),
            &format!("Linux packaging requires `{tool}` on PATH"),
        )?;
    }
    let rendered_manpage = output.join("automexia.1");
    let source = File::open(root().join("packaging/linux/automexia.1.scd"))
        .map_err(|error| format!("could not open manpage source: {error}"))?;
    let rendered = File::create(&rendered_manpage).map_err(|error| {
        format!("could not create {}: {error}", rendered_manpage.display())
    })?;
    let mut scdoc = Command::new("scdoc");
    scdoc
        .stdin(Stdio::from(source))
        .stdout(Stdio::from(rendered))
        .current_dir(root());
    run_command(scdoc, "scdoc")?;

    let manpage = output.join("automexia.1.gz");
    gzip_file(&rendered_manpage, &manpage, "compressed manpage")?;
    let changelog = output.join("changelog.gz");
    gzip_file(
        &root().join("CHANGELOG.md"),
        &changelog,
        "compressed changelog",
    )?;

    let debian_changelog = output.join("changelog.Debian.gz");
    gzip_file(
        &root().join("packaging/linux/changelog.Debian"),
        &debian_changelog,
        "compressed Debian changelog",
    )?;

    let terminfo = output.join("terminfo");
    fs::create_dir_all(&terminfo)
        .map_err(|error| format!("could not create {}: {error}", terminfo.display()))?;
    let mut tic = Command::new("tic");
    tic.args(["-x", "-o"])
        .arg(&terminfo)
        .arg("packaging/linux/automexia.terminfo")
        .current_dir(root());
    run_command(tic, "terminfo compiler")?;

    let arch = if target.starts_with("x86_64-") {
        "amd64"
    } else if target.starts_with("aarch64-") {
        "arm64"
    } else {
        return Err(format!("unsupported Linux package architecture: {target}"));
    };
    for format in ["deb", "rpm"] {
        let mut nfpm = Command::new("nfpm");
        nfpm.args([
            "package",
            "--config",
            "packaging/linux/nfpm.yaml",
            "--packager",
            format,
            "--target",
        ])
        .arg(output.join(format!(
            "automexia-terminal-{}-{target}.{format}",
            identity.version
        )))
        .env("NFPM_ARCH", arch)
        .env("AUTOMEXIA_VERSION", &identity.version)
        .env("AUTOMEXIA_BINARY", binary)
        .env("AUTOMEXIA_CLI_BINARY", binary.with_file_name("amx"))
        .env(
            "AUTOMEXIA_SUGGESTION_HELPER_BINARY",
            binary.with_file_name("automexia-suggestion-helper"),
        )
        .env(
            "AUTOMEXIA_SSH_HELPER_BINARY",
            binary.with_file_name("automexia-ssh-helper"),
        )
        .env("AUTOMEXIA_MANPAGE", &manpage)
        .env("AUTOMEXIA_CHANGELOG", &changelog)
        .env("AUTOMEXIA_DEBIAN_CHANGELOG", &debian_changelog)
        .env("AUTOMEXIA_TERMINFO_ROOT", &terminfo)
        .current_dir(root());
        run_command(nfpm, &format!("nFPM {format}"))?;
    }
    portable_archive(identity, target, binary, output, "tar.gz")
}

fn gzip_file(source: &Path, destination: &Path, label: &str) -> TaskResult {
    let input = File::open(source)
        .map_err(|error| format!("could not open {}: {error}", source.display()))?;
    let output = File::create(destination).map_err(|error| {
        format!("could not create {}: {error}", destination.display())
    })?;
    let mut gzip = Command::new("gzip");
    gzip.args(["-n", "-9", "-c"])
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(output));
    run_command(gzip, label)
}

fn run_command(mut command: Command, label: &str) -> TaskResult {
    println!("+ {label}");
    let status = command
        .status()
        .map_err(|error| format!("could not start {label}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{label} exited with {status}"))
    }
}

fn windows_signing_requirements(
    backend: &str,
) -> Result<&'static [&'static str], String> {
    const AZURE_ARTIFACT_SIGNING: &[&str] = &[
        "AZURE_CLIENT_ID",
        "AZURE_TENANT_ID",
        "AZURE_SUBSCRIPTION_ID",
        "AZURE_ARTIFACT_SIGNING_ENDPOINT",
        "AZURE_ARTIFACT_SIGNING_ACCOUNT",
        "AZURE_ARTIFACT_SIGNING_PROFILE",
    ];
    const PFX: &[&str] = &[
        "AUTOMEXIA_WINDOWS_CERTIFICATE",
        "AUTOMEXIA_WINDOWS_CERTIFICATE_PASSWORD",
    ];

    match backend {
        "azure-artifact-signing" => Ok(AZURE_ARTIFACT_SIGNING),
        "pfx" => Ok(PFX),
        other => Err(format!(
            "unsupported AUTOMEXIA_WINDOWS_SIGNING_BACKEND {other:?}; use azure-artifact-signing or pfx"
        )),
    }
}

fn release(version: &str) -> TaskResult {
    let identity = product_identity()?;
    require(
        version == identity.version,
        &format!("release version must match workspace {}", identity.version),
    )?;
    if assemble_changelog(version)? {
        return Err(
            "CHANGELOG.md was assembled and consumed fragments; review and commit those release-preparation changes before tagging"
                .into(),
        );
    }
    package_check()?;
    let brand = read(&root().join("assets/brand/ASSET-MANIFEST.toml"))?;
    let brand: toml::Value = toml::from_str(&brand)
        .map_err(|error| format!("invalid brand asset manifest: {error}"))?;
    require(
        brand
            .get("release")
            .and_then(|value| value.get("ready"))
            .and_then(toml::Value::as_bool)
            == Some(true),
        "stable release is blocked until the final brand asset manifest is approved",
    )?;
    let security = read(&root().join("SECURITY.md"))?;
    require(
        !security.contains("CONDUCT_CONTACT_REQUIRED"),
        "stable release is blocked until a private conduct contact is configured",
    )?;
    for variable in [
        "AUTOMEXIA_WINDOWS_SIGNING_BACKEND",
        "AUTOMEXIA_WINDOWS_PUBLISHER_SUBJECT",
        "APPLE_CERTIFICATE",
        "APPLE_CERTIFICATE_PASSWORD",
        "APPLE_ID",
        "APPLE_PASSWORD",
        "APPLE_TEAM_ID",
        "APPLE_SIGNING_IDENTITY",
    ] {
        require(
            env::var_os(variable).is_some(),
            &format!("stable release credential {variable} is unavailable"),
        )?;
    }
    let backend = env::var("AUTOMEXIA_WINDOWS_SIGNING_BACKEND")
        .expect("the common release credential check requires the backend");
    for variable in windows_signing_requirements(&backend)? {
        require(
            env::var_os(variable).is_some_and(|value| !value.is_empty()),
            &format!("Windows signing setting {variable} is unavailable"),
        )?;
    }
    ci()?;
    println!("PASS: release {version} preconditions verified; publication is CI-only");
    Ok(())
}

fn assemble_changelog(version: &str) -> TaskResult<bool> {
    const CATEGORIES: [&str; 6] = [
        "Added",
        "Changed",
        "Fixed",
        "Security",
        "Deprecated",
        "Removed",
    ];
    let directory = root().join("changes");
    let mut fragments = fs::read_dir(&directory)
        .map_err(|error| format!("could not read {}: {error}", directory.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().and_then(OsStr::to_str) == Some("md")
                && path.file_name().and_then(OsStr::to_str) != Some("README.md")
        })
        .collect::<Vec<_>>();
    fragments.sort();

    let changelog_path = root().join("CHANGELOG.md");
    let changelog = read(&changelog_path)?;
    let version_heading = format!("## [{version}]");
    if fragments.is_empty() {
        require(
            changelog.contains(&version_heading),
            "release has neither changelog fragments nor an assembled version section",
        )?;
        return Ok(false);
    }
    require(
        !changelog.contains(&version_heading),
        "release version is already assembled but unconsumed fragments remain",
    )?;

    let marker = "## [Unreleased]\n";
    let marker_index = changelog
        .find(marker)
        .ok_or("CHANGELOG.md is missing the Unreleased heading")?;
    let after_marker = marker_index + marker.len();
    let next_section = changelog[after_marker..]
        .find("\n## [")
        .map(|offset| after_marker + offset)
        .unwrap_or(changelog.len());
    require(
        changelog[after_marker..next_section].trim().is_empty(),
        "move Unreleased changelog text into reviewed fragments before assembly",
    )?;

    let mut grouped: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for path in &fragments {
        let content = read(path)?;
        let mut lines = content.lines();
        let heading = lines.next().unwrap_or_default().trim();
        let category = CATEGORIES
            .iter()
            .copied()
            .find(|category| *category == heading)
            .ok_or_else(|| {
                format!(
                    "{} has invalid changelog category {heading:?}",
                    display_relative(path)
                )
            })?;
        let body = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
        require(
            body.starts_with("- "),
            &format!(
                "{} must contain Markdown bullet entries",
                display_relative(path)
            ),
        )?;
        grouped.entry(category).or_default().push(body);
    }
    let date = env::var("AUTOMEXIA_RELEASE_DATE").unwrap_or_else(|_| {
        Command::new("git")
            .args(["show", "-s", "--format=%cs", "HEAD"])
            .current_dir(root())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "DATE-REQUIRED".to_owned())
    });
    require(
        date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-',
        "AUTOMEXIA_RELEASE_DATE must use YYYY-MM-DD",
    )?;

    let mut release_notes = format!("\n## [{version}] - {date}\n");
    for category in CATEGORIES {
        let Some(entries) = grouped.get(category) else {
            continue;
        };
        release_notes.push_str(&format!("\n### {category}\n\n"));
        release_notes.push_str(&entries.join("\n"));
        release_notes.push('\n');
    }
    let assembled = format!(
        "{}{}{}{}",
        &changelog[..after_marker],
        release_notes,
        if changelog[next_section..].starts_with('\n') {
            ""
        } else {
            "\n"
        },
        &changelog[next_section..]
    );
    fs::write(&changelog_path, assembled).map_err(|error| {
        format!("could not write {}: {error}", changelog_path.display())
    })?;
    for path in fragments {
        fs::remove_file(&path)
            .map_err(|error| format!("could not consume {}: {error}", path.display()))?;
    }
    println!(
        "PASS: assembled {version} changelog; commit before creating the release tag"
    );
    Ok(true)
}

fn run_python(script: &str) -> TaskResult {
    run_python_args(script, &[])
}

fn run_python_args(script: &str, args: &[&str]) -> TaskResult {
    let program =
        python_program().ok_or("Python 3 is required for repository policy checks")?;
    let mut command = Vec::with_capacity(args.len() + 1);
    command.push(script);
    command.extend_from_slice(args);
    run(program, &command)
}

fn files_under(root: &Path) -> TaskResult<Vec<PathBuf>> {
    if !root.exists() {
        return Err(format!("required directory is missing: {}", root.display()));
    }
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)
            .map_err(|error| format!("could not read {}: {error}", directory.display()))?
        {
            let entry =
                entry.map_err(|error| format!("directory entry failed: {error}"))?;
            let kind = entry.file_type().map_err(|error| {
                format!("could not inspect {}: {error}", entry.path().display())
            })?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

fn is_text_file(path: &Path) -> bool {
    let extensions: BTreeSet<&str> = [
        "rs", "toml", "md", "yml", "yaml", "json", "xml", "plist", "desktop", "wxs",
        "ps1", "sh", "zsh", "bash", "terminfo",
    ]
    .into_iter()
    .collect();
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extensions.contains(extension))
}

fn read(path: &Path) -> TaskResult<String> {
    fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))
}

fn require(condition: bool, message: &str) -> TaskResult {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn display_relative(path: &Path) -> String {
    display_relative_or_absolute(path)
}

fn display_relative_or_absolute(path: &Path) -> String {
    path.strip_prefix(root())
        .unwrap_or(path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn pane_shortcut_contract_rejects_missing_chords_modes_and_retired_aliases() {
        let source = super::read(
            &super::root().join("apps/automexia-terminal/src/bindings/mod.rs"),
        )
        .unwrap();
        assert!(super::pane_shortcut_defaults_present(&source));
        for (key, modifiers, action) in [
            (r#""j""#, "ModifiersState::ALT", "CloneSplitRight"),
            (r#""d""#, "ModifiersState::ALT", "CloneSplitDown"),
            (
                r#""j""#,
                "ModifiersState::ALT | ModifiersState::SHIFT",
                "SplitRight",
            ),
            (
                r#""d""#,
                "ModifiersState::ALT | ModifiersState::SHIFT",
                "SplitDown",
            ),
        ] {
            let fragment = format!(
                r#"{key}, {modifiers}, ~BindingMode::ALT_SCREEN, ~BindingMode::SEARCH, ~BindingMode::VI; Action::{action}"#
            );
            for replacement in [
                String::new(),
                fragment.replace("~BindingMode::ALT_SCREEN, ", ""),
            ] {
                assert!(!super::pane_shortcut_defaults_present(&source.replacen(
                    &fragment,
                    &replacement,
                    1
                )));
                let (prefix, suffix) = source.rsplit_once(&fragment).unwrap();
                assert!(!super::pane_shortcut_defaults_present(&format!(
                    "{prefix}{replacement}{suffix}"
                )));
            }
        }
        for key in ["+", "=", "-", "_", "e", "r"] {
            let restored = format!(
                r#"{source}
                "{key}", ModifiersState::ALT | ModifiersState::SHIFT, ~BindingMode::SEARCH; Action::SplitRight;"#
            );
            assert!(!super::pane_shortcut_defaults_present(&restored));
        }
    }

    use super::*;

    #[test]
    fn command_surface_is_stable() {
        assert!(usage().contains("dev [-- APP_ARGS...]"));
        assert!(usage().contains("ready"));
        assert!(usage().contains("assurance <check-policy|install-tools|initialize-vet|install-hook|audit-history-secrets|pre-push|release-local|deep-source>"));
        assert!(usage().contains("run [-- APP_ARGS...]"));
        assert!(usage().contains("storage"));
        assert!(usage().contains("cache <status"));
        assert!(usage().contains("gc [--scope automatic|tools|worktrees|all]"));
        assert!(usage().contains("verify architecture"));
        assert!(usage().contains("test conformance"));
        assert!(usage().contains("test resize-stress [--native-gui]"));
        assert!(usage().contains("test image-rendering [--native-gui]"));
        assert!(usage().contains("test image-decoder-fuzz [--seconds N]"));
        assert!(usage().contains("test session-clone [--native-windows|--native-wsl]"));
        assert!(usage().contains("release --version"));
        assert!(usage().contains("verify all"));
    }

    #[test]
    fn resize_stress_runs_native_regressions_without_the_gui_flag() {
        let mut calls = Vec::new();
        run_resize_regressions(|args| {
            calls.push(args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>());
            Ok(())
        })
        .unwrap();
        // Literal argument vectors reject filters, ignored-native substitutions,
        // reordered suites and accidental library-only coverage.
        assert_eq!(
            calls,
            [
                vec![
                    "test",
                    "-p",
                    "rio-vt",
                    "--lib",
                    "--locked",
                    "resize_stress",
                    "--",
                    "--nocapture"
                ],
                vec![
                    "test",
                    "-p",
                    "rio-vt",
                    "--locked",
                    "--test",
                    "resize_repaint",
                    "--test",
                    "live_resize",
                    "--test",
                    "pane_editor_resize",
                    "--",
                    "--nocapture"
                ],
            ]
        );
        for fail_at in 1..=2 {
            let mut called = 0;
            let result = run_resize_regressions(|_| {
                called += 1;
                if called == fail_at {
                    Err("fixture failure".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(result, Err("fixture failure".into()));
            assert_eq!(called, fail_at, "a failed stage stops the ladder");
        }
    }

    #[test]
    fn assurance_readiness_scopes_are_explicit() {
        let readiness_scopes = ["pre-push", "release-local", "deep-source"];
        let non_readiness_scopes = [
            "check-policy",
            "install-tools",
            "initialize-vet",
            "install-hook",
            "audit-history-secrets",
        ];
        for scope in readiness_scopes {
            assert!(assurance_scope_supported(scope));
            assert!(assurance_owns_readiness(scope));
        }
        for scope in non_readiness_scopes {
            assert!(assurance_scope_supported(scope));
            assert!(!assurance_owns_readiness(scope));
        }
        assert!(!assurance_scope_supported("unknown"));
    }

    #[test]
    fn local_workspace_gate_covers_every_feature_like_hosted_ci() {
        assert_eq!(
            WORKSPACE_CHECK_ARGS,
            &[
                "check",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--locked",
            ]
        );
        assert_eq!(
            WORKSPACE_CLIPPY_ARGS,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--locked",
                "--",
                "-D",
                "warnings",
            ]
        );
        assert_eq!(
            WORKSPACE_TEST_ARGS,
            &["test", "--workspace", "--all-features", "--locked"]
        );
        assert_eq!(
            LOCAL_CI_CARGO_PHASES,
            [WORKSPACE_CLIPPY_ARGS, WORKSPACE_TEST_ARGS]
        );
        assert!(!LOCAL_CI_CARGO_PHASES.contains(&WORKSPACE_CHECK_ARGS));
    }

    #[test]
    fn path_probe_finds_tools_without_invoking_a_version_flag() {
        assert!(command_on_path("cargo"));
        assert!(!command_on_path("automexia-tool-that-cannot-exist-7f8332"));
    }

    #[test]
    fn fuzz_campaign_duration_is_strictly_bounded() {
        assert_eq!(parse_fuzz_seconds("1").unwrap(), 1);
        assert_eq!(parse_fuzz_seconds("86400").unwrap(), 86_400);
        assert!(parse_fuzz_seconds("0").is_err());
        assert!(parse_fuzz_seconds("86401").is_err());
        assert!(parse_fuzz_seconds("forever").is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_fuzz_script_is_nightly_bounded_and_fully_disposable() {
        let script = image_decoder_fuzz_wsl_script(37);
        assert!(script.contains("cargo +nightly fuzz run image_decoder"));
        assert!(script.contains("-max_total_time=37"));
        assert!(script.contains("-rss_limit_mb=768 -timeout=15"));
        assert!(script.contains("mktemp -d /tmp/automexia-image-fuzz.XXXXXX"));
        assert!(script.contains("$fuzz_workspace/target"));
        assert!(script.contains("CARGO_BUILD_BUILD_DIR=\"$fuzz_workspace/target/build\""));
        assert!(script.contains("$fuzz_workspace/corpus"));
        assert!(script.contains("source_root=$1"));
        assert!(script.starts_with("set -euo pipefail;"));
        assert!(script.contains("tar -C \"$source_root\""));
        assert!(script.contains("--exclude='./fuzz/corpus'"));
        assert!(script.contains("--exclude='./fuzz/artifacts'"));
        assert!(script.contains("--exclude='./target'"));
        assert!(script.contains("cd \"$fuzz_workspace/source\""));
        assert!(script.contains("trap 'rm -rf -- \"$fuzz_workspace\"'"));
        assert!(!script.contains("CARGO_TARGET_DIR=\"$fuzz_workspace\" cargo"));
    }

    #[test]
    fn wsl_windows_drive_detection_rejects_cross_filesystem_build_roots() {
        assert_eq!(
            wsl_windows_drive(Path::new("/mnt/d/project"), true),
            Some('D')
        );
        assert_eq!(wsl_windows_drive(Path::new("/mnt/c"), true), Some('C'));
        assert_eq!(
            wsl_windows_drive(Path::new("/home/user/project"), true),
            None
        );
        assert_eq!(
            wsl_windows_drive(Path::new("/mnt/wslg/project"), true),
            None
        );
        assert_eq!(wsl_windows_drive(Path::new("/mnt/d/project"), false), None);
    }

    #[test]
    fn extension_worker_retirement_contract_rejects_missing_or_reordered_proof() {
        let source =
            read(&root().join("automexia-extension-runtime/src/lib.rs")).unwrap();
        verify_extension_worker_contract(&source).unwrap();
        for &contract in EXTENSION_WORKER_CONTRACTS {
            let altered = source.replace(contract, "removed worker contract");
            assert!(
                verify_extension_worker_contract(&altered).is_err(),
                "missing {contract}"
            );
        }
        let reversed = source
            .replace("job.handle.join()", "ORDER_PLACEHOLDER")
            .replace("job.completion.finish()", "job.handle.join()")
            .replace("ORDER_PLACEHOLDER", "job.completion.finish()");
        assert!(verify_extension_worker_contract(&reversed).is_err());
        assert!(
            verify_extension_worker_contract(&(source + "handle.is_finished()")).is_err()
        );
    }

    #[test]
    fn architecture_contract_self_verifies() {
        verify_architecture().unwrap();
    }

    #[test]
    fn wsl_clone_contract_uses_typed_failures_and_rejects_presentation_identity() {
        let source =
            read(&root().join("apps/automexia-terminal/src/context/launch.rs")).unwrap();
        verify_wsl_clone_contract(&source).unwrap();
        for marker in [
            "CloneLaunchError::incomplete_wsl",
            "incomplete_nested_wsl_never_silently_opens_powershell",
            "valid_directory_text",
        ] {
            assert!(verify_wsl_clone_contract(&source.replace(marker, "")).is_err());
        }
        for forbidden in ["terminal_title", "visible_text"] {
            assert!(verify_wsl_clone_contract(&(source.clone() + forbidden)).is_err());
        }
    }

    #[test]
    fn devops_fixture_dependencies_cannot_gain_runtime_or_build_authority() {
        for name in ["criterion", "tempfile"] {
            for kind in [
                serde_json::Value::Null,
                serde_json::json!("build"),
                serde_json::json!("normal"),
            ] {
                let mut dependency = serde_json::json!({"name": name, "kind": kind, "rename": "fixture", "target": "cfg(unix)"});
                assert!(verify_devops_test_dependency(&dependency).is_err());
                dependency["kind"] = serde_json::json!("dev");
                assert!(verify_devops_test_dependency(&dependency).is_ok());
                dependency.as_object_mut().unwrap().remove("kind");
                assert!(verify_devops_test_dependency(&dependency).is_err());
            }
        }
        assert!(verify_devops_test_dependency(
            &serde_json::json!({"name": "serde-saphyr", "kind": null})
        )
        .is_ok());
    }

    #[test]
    fn devops_file_platform_dependencies_stay_target_local_and_minimal() {
        let workspace = metadata().unwrap();
        let package = workspace["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["name"].as_str() == Some("automexia-devops"))
            .unwrap();
        for name in ["libc", "windows-sys"] {
            let matching = package["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|dependency| dependency["name"].as_str() == Some(name))
                .collect::<Vec<_>>();
            assert_eq!(matching.len(), 1, "{name} must have one narrow declaration");
            verify_devops_platform_dependency(matching[0]).unwrap();
        }
        for (name, target, features) in [
            ("libc", "cfg(unix)", serde_json::json!([])),
            (
                "windows-sys",
                "cfg(windows)",
                serde_json::json!(["Win32_Storage_FileSystem"]),
            ),
        ] {
            let mut dependency = serde_json::json!({
                "name": name,
                "kind": null,
                "target": target,
                "rename": null,
                "optional": false,
                "features": features,
            });
            assert!(verify_devops_platform_dependency(&dependency).is_ok());
            for (field, replacement) in [
                ("kind", serde_json::json!("build")),
                ("target", serde_json::json!("cfg(any(unix, windows))")),
                ("rename", serde_json::json!("alias")),
                ("optional", serde_json::json!(true)),
                (
                    "features",
                    serde_json::json!(["Win32_NetworkManagement_NetManagement"]),
                ),
            ] {
                let original = dependency[field].clone();
                dependency[field] = replacement;
                assert!(verify_devops_platform_dependency(&dependency).is_err());
                dependency[field] = original;
            }
        }
        assert!(verify_devops_platform_dependency(
            &serde_json::json!({"name": "serde-saphyr"})
        )
        .is_ok());
    }

    #[test]
    fn model_benchmark_dependency_rejects_runtime_build_and_renamed_mutations() {
        for kind in [
            serde_json::Value::Null,
            serde_json::json!("build"),
            serde_json::json!("normal"),
            serde_json::json!("DEV"),
        ] {
            for renamed in [serde_json::Value::Null, serde_json::json!("metrics")] {
                let mut dependency = serde_json::json!({
                    "name": "criterion", "kind": kind, "rename": renamed,
                    "target": "cfg(unix)"
                });
                assert!(verify_benchmark_dependency(&dependency).is_err());
                dependency["kind"] = serde_json::json!("dev");
                assert!(verify_benchmark_dependency(&dependency).is_ok());
                dependency.as_object_mut().unwrap().remove("kind");
                assert!(verify_benchmark_dependency(&dependency).is_err());
            }
        }
        assert!(verify_benchmark_dependency(
            &serde_json::json!({"name": "serde", "kind": null})
        )
        .is_ok());
    }

    #[test]
    fn powershell_test_output_redaction_markers_are_independently_required() {
        let source = read(&root().join("tools/ci/test_powershell.ps1")).unwrap();
        assert!(powershell_test_output_is_redacted(&source));
        for marker in POWERSHELL_TEST_OUTPUT_REDACTION_MARKERS {
            let weakened = source.replacen(marker, "", 1);
            assert!(
                !powershell_test_output_is_redacted(&weakened),
                "removing {marker:?} must fail the redaction contract"
            );
        }
    }

    #[test]
    fn powershell_identity_fixture_cannot_use_live_values() {
        let source = read(&root().join("tools/ci/test_shell_integration.ps1")).unwrap();
        assert!(powershell_identity_fixture_is_fictional(&source));
        for marker in POWERSHELL_IDENTITY_FIXTURE_MARKERS {
            let weakened = source.replacen(marker, "", 1);
            assert!(
                !powershell_identity_fixture_is_fictional(&weakened),
                "removing {marker:?} must fail the fictional-fixture contract"
            );
        }
        assert!(!powershell_identity_fixture_is_fictional(
            &source.replace("$fixtureUser", "[Environment]::UserName")
        ));
        assert!(!powershell_identity_fixture_is_fictional(&source.replace(
            "GetBytes($fixtureShellPath)",
            "GetBytes($env:ComSpec)"
        )));
    }

    #[test]
    fn powershell_identity_fixture_only_allows_the_exact_ephemeral_probe() {
        let source = read(&root().join("tools/ci/test_shell_integration.ps1")).unwrap();
        let reindented_crlf = source
            .lines()
            .map(|line| format!("\t{}\r\n", line.trim_start()))
            .collect::<String>();
        assert!(powershell_identity_fixture_is_fictional(&reindented_crlf));

        for mutation in [
            source.replace("$identity = [Environment]", "$script:identity = [Environment]"),
            source.replace("$identity = [Environment]", "$global:identity = [Environment]"),
            source.replace(
                "$referenceHash.Dispose()",
                "$referenceHash.Dispose(); Write-Output $identity",
            ),
            source.replace(
                "$referenceHash.Dispose()",
                "$referenceHash.Dispose(); [IO.File]::WriteAllText('identity.txt', $identity)",
            ),
            source.replace(
                "$referenceHash.Dispose()",
                "$referenceHash.Dispose(); $identity",
            ),
            source.replace(
                "throw 'Nested CMD identity reference does not match its launch identity'",
                "throw $expected",
            ),
            source.replace(
                "[Environment]::UserName + [char]0",
                "[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:AUTOMEXIA_CMD_USER_BASE64)) + [char]0",
            ),
            format!("{source}\n$leak = [Environment]::UserName\n"),
            format!("$leak = [Environment]::UserName\n{source}"),
            format!("{source}\n{POWERSHELL_EPHEMERAL_IDENTITY_PROBE}\n"),
        ] {
            assert!(
                !powershell_identity_fixture_is_fictional(&mutation),
                "identity probe changes must preserve the exact in-memory-only contract"
            );
        }
    }

    #[test]
    fn phase_zero_assurance_contract_self_verifies() {
        verify_phase_zero_assurance().unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_shell_health_parses_versions_and_flags_only_legacy_history_stack() {
        let legacy = parse_windows_shell_health(
            "noise\r\nhost=5.1.26100.7019\r\npsreadline=2.0.0\r\n",
        );
        assert_eq!(legacy.host_version.as_deref(), Some("5.1.26100.7019"));
        assert_eq!(legacy.psreadline_version.as_deref(), Some("2.0.0"));
        assert!(windows_shell_history_is_legacy(&legacy));

        let current = parse_windows_shell_health("host=7.5.3\npsreadline=2.3.6\n");
        assert!(!windows_shell_history_is_legacy(&current));
        let missing = parse_windows_shell_health("host=5.1.26100.7019\n");
        assert!(!windows_shell_history_is_legacy(&missing));
    }

    #[test]
    fn launch_plans_never_persist_shell_integration() {
        assert_eq!(
            launch_plan(LaunchMode::Verified),
            &[LaunchPhase::Ready, LaunchPhase::Launch]
        );
        assert_eq!(
            launch_plan(LaunchMode::Incremental),
            &[LaunchPhase::Build, LaunchPhase::Smoke, LaunchPhase::Launch,]
        );
        for mode in [LaunchMode::Verified, LaunchMode::Incremental] {
            let phases = launch_plan(mode);
            assert_eq!(phases.last(), Some(&LaunchPhase::Launch));
            assert!(!format!("{phases:?}").contains("InstallShellIntegration"));
        }
    }

    #[test]
    fn canonical_identity_matches_release_contract() {
        let identity = product_identity().unwrap();
        assert_eq!(identity.product_name, "Automexia Terminal");
        assert_eq!(
            identity.application_id,
            "io.github.AmjedAllaya.AutomexiaTerminal"
        );
        assert_eq!(RIO_BASE_SHA.len(), 40);
    }

    #[test]
    fn alpha_releases_use_numeric_windows_installer_metadata() {
        // Published alphas keep the numbers they shipped with; later alphas follow
        // the same grammar without a list of releases.
        for (version, numeric) in [
            ("0.0.1-alpha", "0.0.1"),
            ("0.0.2-alpha", "0.0.2"),
            ("0.0.3-alpha", "0.0.3"),
            ("0.0.4-alpha", "0.0.4"),
            ("0.0.5-alpha", "0.0.5"),
            ("0.0.6-alpha", "0.0.6"),
            ("0.0.7-alpha", "0.0.7"),
            ("0.0.100-alpha", "0.0.100"),
            ("0.1.0-alpha", "0.1.0"),
            ("255.255.65535-alpha", "255.255.65535"),
            ("1.2.3", "1.2.3"),
            ("255.255.65535", "255.255.65535"),
        ] {
            assert_eq!(
                windows_installer_version(version).unwrap(),
                numeric,
                "{version}"
            );
        }
        for invalid in [
            "0.0.1_alpha",
            "0.0.7-beta",
            "00.0.7-alpha",
            "0.0.7-alpha-alpha",
            "0.0.7-ALPHA",
            "0.0.7-alpha\n",
            "-alpha",
            "",
            "01.2.3",
            "1.2.3\n",
            "1.2.3-beta",
            "256.0.1",
            "256.0.1-alpha",
            "1.1.65536",
            "0.0.65536-alpha",
        ] {
            assert!(windows_installer_version(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn release_signing_backends_are_explicit_and_least_privilege() {
        let azure = windows_signing_requirements("azure-artifact-signing").unwrap();
        assert_eq!(azure.len(), 6);
        assert!(azure.contains(&"AZURE_CLIENT_ID"));
        assert!(azure.contains(&"AZURE_ARTIFACT_SIGNING_PROFILE"));
        assert!(!azure.contains(&"AUTOMEXIA_WINDOWS_CERTIFICATE"));

        let pfx = windows_signing_requirements("pfx").unwrap();
        assert_eq!(pfx.len(), 2);
        assert!(pfx.contains(&"AUTOMEXIA_WINDOWS_CERTIFICATE"));
        assert!(pfx.contains(&"AUTOMEXIA_WINDOWS_CERTIFICATE_PASSWORD"));
        assert!(!pfx.contains(&"AZURE_CLIENT_ID"));

        let error = windows_signing_requirements("unsigned").unwrap_err();
        assert!(error.contains("unsupported AUTOMEXIA_WINDOWS_SIGNING_BACKEND"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn dependency_advisory_fetch_uses_the_windows_trust_store() {
        if env::var_os("GIT_CONFIG_COUNT").is_some() {
            return;
        }
        let command = cargo_deny_command();
        let environment = command
            .get_envs()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            environment.get(OsStr::new("GIT_CONFIG_COUNT")),
            Some(&OsStr::new("1"))
        );
        assert_eq!(
            environment.get(OsStr::new("GIT_CONFIG_KEY_0")),
            Some(&OsStr::new("http.sslBackend"))
        );
        assert_eq!(
            environment.get(OsStr::new("GIT_CONFIG_VALUE_0")),
            Some(&OsStr::new("schannel"))
        );
    }

    #[test]
    fn metadata_snapshot_check_accepts_assignments_and_reused_allocations() {
        assert!(snapshots_renderable_field(
            "renderable_content.shell_integration = terminal.enabled;",
            "shell_integration"
        ));
        assert!(snapshots_renderable_field(
            "context\n    .renderable_content\n    .current_directory\n    .clone_from(&terminal.current_directory);",
            "current_directory"
        ));
        assert!(!snapshots_renderable_field(
            "let current_directory = terminal.current_directory.clone();",
            "current_directory"
        ));
    }

    #[test]
    fn metadata_snapshot_check_tracks_called_guarded_session_owner() {
        let renderer =
            include_str!("../../../apps/automexia-terminal/src/renderer/mod.rs");
        for field in [
            "current_directory",
            "terminal_title",
            "shell_distro",
            "shell_os_version",
            "shell_name",
            "shell_user",
            "shell_path",
            "shell_environment",
            "shell_integration",
            "shell_prompt_active",
        ] {
            assert!(
                snapshots_renderable_field(renderer, field),
                "missing {field}"
            );
            let crlf = renderer.replace("\r\n", "\n").replace('\n', "\r\n");
            assert!(
                snapshots_renderable_field(&crlf, field),
                "CRLF snapshot missing {field}"
            );
        }
    }

    #[test]
    fn metadata_snapshot_check_rejects_disconnected_or_unguarded_owner() {
        let renderer =
            include_str!("../../../apps/automexia-terminal/src/renderer/mod.rs");
        assert!(snapshots_renderable_field(renderer, "current_directory"));
        for broken in [
            renderer.replace(
                "sync_session_metadata(&mut context.renderable_content, &*terminal);",
                "/* disconnected metadata owner */",
            ),
            renderer.replace("fn sync_session_metadata<", "fn unused_session_metadata<"),
            renderer.replace(
                "content.session_metadata.observe(terminal)",
                "session_metadata::Admission::Legacy",
            ),
            renderer.replace(
                "matches!(admission, session_metadata::Admission::Retain)",
                "false",
            ),
            renderer.replace(
                "admission.value(terminal, name)",
                "terminal.user_vars.get(name)",
            ),
        ] {
            assert!(
                broken != renderer,
                "mutation must change its intended source"
            );
            assert!(!snapshots_renderable_field(&broken, "current_directory"));
        }
    }

    #[test]
    fn metadata_snapshot_check_rejects_unbounded_or_retained_osc_values() {
        let renderer =
            include_str!("../../../apps/automexia-terminal/src/renderer/mod.rs");
        for (field, source, replacement) in [
            (
                "current_directory",
                "MAX_DISCOVERY_TEXT_BYTES",
                "usize::MAX",
            ),
            (
                "current_directory",
                "path.as_os_str().len() <= limit",
                "true",
            ),
            (
                "current_directory",
                "bounded_cwd.cloned()",
                "terminal.current_directory.clone()",
            ),
            (
                "current_directory",
                "if oversized_cwd {\n        content.current_directory = None;\n    }",
                "if false {\n        content.current_directory = None;\n    }",
            ),
            ("terminal_title", "MAX_DISCOVERY_TEXT_BYTES", "usize::MAX"),
            ("terminal_title", "if !oversized_title {", "if true {"),
            (
                "terminal_title",
                "content.terminal_title.push_str(bounded_title)",
                "content.terminal_title.push_str(&terminal.title)",
            ),
            (
                "terminal_title",
                "if oversized_title {\n        content.terminal_title.clear();\n    }",
                "if false {\n        content.terminal_title.clear();\n    }",
            ),
        ] {
            let broken = renderer.replace(source, replacement);
            assert_ne!(
                broken, renderer,
                "mutation must change its source: {source}"
            );
            assert!(
                !snapshots_renderable_field(&broken, field),
                "unbounded or retained {field}: {source}"
            );
        }
    }

    #[test]
    fn devops_passive_manifest_and_core_output_owner_reject_privilege_drift() {
        let devops = read(&root().join("automexia-devops/src/lib.rs")).unwrap();
        verify_devops_passive_manifest(&devops).unwrap();
        for capability in [
            "TerminalOutputRead",
            "UiOverlay",
            "ProcessSpawn",
            "Network",
            "Clipboard",
            "SessionLaunch",
        ] {
            let broken = devops.replace(
                "Capability::EnvironmentRead],",
                &format!("Capability::EnvironmentRead, Capability::{capability}],"),
            );
            assert_ne!(broken, devops);
            assert!(verify_devops_passive_manifest(&broken).is_err());
        }
        for (source, replacement) in [
            ("Capability::FilesystemRead", "Capability::Clipboard"),
            ("Capability::EnvironmentRead", "Capability::Clipboard"),
            ("mod model;", "mod semantics;\nmod model;"),
        ] {
            let broken = devops.replace(source, replacement);
            assert_ne!(broken, devops);
            assert!(verify_devops_passive_manifest(&broken).is_err());
        }

        let app = root().join("apps/automexia-terminal/src");
        let sources = [
            read(&app.join("automexia/mod.rs")).unwrap(),
            read(&app.join("automexia/output_semantics.rs")).unwrap(),
            read(&app.join("grid_emit.rs")).unwrap(),
            read(&app.join("renderer/inline_tables.rs")).unwrap(),
            read(&app.join("renderer/mod.rs")).unwrap(),
        ];
        verify_core_output_semantics(
            &sources[0],
            &sources[1],
            &sources[2],
            &sources[3],
            &sources[4],
        )
        .unwrap();
        for (owner, source, replacement) in [
            (
                0,
                "pub mod output_semantics;",
                "pub mod migrated_semantics;",
            ),
            (1, "pub fn classify_row_text(", "fn classify_row_text("),
            (1, "pub fn classify_row(", "fn classify_row("),
            (1, "mod kubernetes_tables;", "mod detached_tables;"),
            (
                1,
                "pub use kubernetes_tables::RowClassifier;",
                "pub use unrelated_tables::RowClassifier;",
            ),
            (
                1,
                "pub use operational::operational_progress;",
                "pub use unrelated_output::operational_progress;",
            ),
            (1, "kubernetes_highlighting", "unconditional_kubernetes"),
            (1, "output_highlighting", "unconditional_output"),
            (
                2,
                "crate::automexia::output_semantics::appearance_for(",
                "unconditional_appearance(",
            ),
            (
                2,
                "crate::automexia::output_semantics::classify_row(scratch)",
                "automexia_devops::classify_row_text(scratch)",
            ),
            (
                3,
                "crate::automexia::output_semantics::RowClassifier::default()",
                "automexia_devops::RowClassifier::default()",
            ),
            (
                2,
                "crate::automexia::output_semantics::RowClassifier::default()",
                "automexia_devops::RowClassifier::default()",
            ),
            (
                2,
                "let Some(operational) = operational_progress(scratch)",
                "let Some(operational) = unrelated_output::operational_progress(scratch)",
            ),
            (
                2,
                "classifier.classify_after_operational_check(scratch)",
                "unrelated_classifier(scratch)",
            ),
            (
                3,
                "classifier.classify(&surface.table.source()[ri])",
                "unrelated_classifier(&surface.table.source()[ri])",
            ),
            (4, "output_highlighting", "disabled_highlighting"),
            (
                4,
                "kubernetes_highlighting",
                "disabled_kubernetes_highlighting",
            ),
            (
                4,
                "command_output_highlighting",
                "disabled_command_output_highlighting",
            ),
        ] {
            let mut broken = sources.clone();
            broken[owner] = broken[owner].replace(source, replacement);
            assert_ne!(broken[owner], sources[owner]);
            assert!(
                verify_core_output_semantics(
                    &broken[0], &broken[1], &broken[2], &broken[3], &broken[4]
                )
                .is_err(),
                "core output owner mutation was accepted: {source}"
            );
        }
    }

    #[test]
    fn metadata_snapshot_check_rejects_unbound_environment_and_activation() {
        let renderer =
            include_str!("../../../apps/automexia-terminal/src/renderer/mod.rs");
        for (field, source, replacement) in [
            (
                "shell_environment",
                "|name| metadata(name).map(String::as_str)",
                "|name| terminal.user_vars.get(name).map(String::as_str)",
            ),
            (
                "shell_integration",
                "metadata(\"automexia_shell\")",
                "terminal.user_vars.get(\"automexia_shell\")",
            ),
            (
                "shell_user",
                "metadata(\"automexia_shell_user\")",
                "terminal.user_vars.get(\"automexia_shell_user\")",
            ),
        ] {
            let broken = renderer.replace(source, replacement);
            assert!(
                broken != renderer,
                "mutation must change its intended source"
            );
            assert!(
                !snapshots_renderable_field(&broken, field),
                "unbound {field}"
            );
        }
    }

    #[test]
    fn debug_binary_respects_relative_and_absolute_cargo_target_dirs() {
        let invocation_directory = Path::new("repo/subdirectory");
        assert_eq!(
            resolve_target_dir(invocation_directory, None),
            root().join("target")
        );
        assert_eq!(
            resolve_target_dir(invocation_directory, Some(OsStr::new("target/isolated"))),
            invocation_directory.join("target/isolated")
        );

        let absolute = root().join("target").join("isolated-absolute");
        assert_eq!(
            resolve_target_dir(invocation_directory, Some(absolute.as_os_str())),
            absolute
        );
    }

    #[test]
    fn release_binary_uses_the_effective_cargo_target_directory() {
        let target_dir = Path::new("D:/isolated-cargo-target");
        assert_eq!(
            release_binary_in(target_dir, "x86_64-pc-windows-msvc", "automexia"),
            target_dir
                .join("x86_64-pc-windows-msvc")
                .join("release")
                .join("automexia.exe")
        );
        assert_eq!(
            release_binary_in(target_dir, "x86_64-unknown-linux-gnu", "automexia"),
            target_dir
                .join("x86_64-unknown-linux-gnu")
                .join("release")
                .join("automexia")
        );
    }

    #[test]
    fn verification_target_is_an_exact_direct_child() {
        let parent = root().join("target");
        let name = verification_target_name(42, 1234);
        assert_eq!(
            verified_target_child(&parent, &name).unwrap(),
            parent.join(&name)
        );
        assert!(is_verification_target_name(OsStr::new(&name)));
        assert!(!is_verification_target_name(OsStr::new(
            "automexia-verification-v1"
        )));
        assert!(!is_verification_target_name(OsStr::new(
            "automexia-verification-v1-active-run"
        )));
        assert!(verified_target_child(&parent, "../outside").is_err());
        assert!(verified_target_child(&parent, "nested/child").is_err());
    }

    #[test]
    fn retained_verification_target_releases_its_activity_marker() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join(verification_target_name(42, 1234));
        fs::create_dir(&path).unwrap();
        fs::write(path.join(ACTIVE_CACHE_MARKER), b"42").unwrap();
        fs::write(path.join("artifact"), b"generated").unwrap();
        let mut target = VerificationTarget {
            parent: temporary.path().to_path_buf(),
            path: path.clone(),
            keep: true,
            finished: false,
        };

        target.finish().unwrap();

        assert!(path.is_dir());
        assert!(!path.join(ACTIVE_CACHE_MARKER).exists());
        assert!(target.finished);
    }

    #[test]
    fn runtime_binary_names_are_unique_and_platform_correct() {
        assert_eq!(
            generation_binary_name("automexia", 42, 1234, true),
            "automexia-42-1234.exe"
        );
        assert_eq!(
            generation_binary_name("automexia", 42, 1234, false),
            "automexia-42-1234"
        );
    }

    #[test]
    fn storage_units_are_human_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(format_bytes(GIB), "1.00 GiB");
    }

    #[test]
    fn summarized_command_returns_bounded_success_output() {
        let mut command =
            Command::new(env::current_exe().expect("current test executable"));
        command
            .args([
                "--exact",
                "tests::bounded_runner_child",
                "--ignored",
                "--nocapture",
            ])
            .env("AUTOMEXIA_XTASK_TEST_CHILD_MODE", "success");

        let output = run_bounded_capture(command, Duration::from_secs(5), 4096)
            .expect("fixture child should finish before the deadline");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("bounded-child-success"));
    }

    #[test]
    fn summarized_command_rejects_zero_bounds_before_spawn() {
        let deadline_error = run_bounded_capture(
            Command::new(env::current_exe().expect("current test executable")),
            Duration::ZERO,
            1,
        )
        .expect_err("a zero deadline must fail before starting the child");
        assert!(deadline_error.message.contains("positive"));
        assert!(deadline_error.stdout.is_empty());

        let output_error = run_bounded_capture(
            Command::new(env::current_exe().expect("current test executable")),
            Duration::from_secs(1),
            0,
        )
        .expect_err("a zero output ceiling must fail before starting the child");
        assert!(output_error.message.contains("positive"));
        assert!(output_error.stdout.is_empty());
    }

    #[test]
    fn summarized_command_deadline_terminates_the_owned_child() {
        let mut command =
            Command::new(env::current_exe().expect("current test executable"));
        command
            .args([
                "--exact",
                "tests::bounded_runner_child",
                "--ignored",
                "--nocapture",
            ])
            .env("AUTOMEXIA_XTASK_TEST_CHILD_MODE", "wait");
        let started = Instant::now();

        let error = run_bounded_capture(command, Duration::from_millis(100), 4096)
            .expect_err("waiting fixture must be terminated at the deadline");
        assert!(error.message.contains("deadline"));
        assert!(String::from_utf8_lossy(&error.stdout).contains("bounded-child-waiting"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn summarized_command_output_limit_fails_closed() {
        let mut command =
            Command::new(env::current_exe().expect("current test executable"));
        command
            .args([
                "--exact",
                "tests::bounded_runner_child",
                "--ignored",
                "--nocapture",
            ])
            .env("AUTOMEXIA_XTASK_TEST_CHILD_MODE", "overflow");

        let error = run_bounded_capture(command, Duration::from_secs(5), 512)
            .expect_err("oversized captured output must terminate the child");
        assert!(error.message.contains("output"));
        assert!(error.message.contains("ceiling"));
        assert_eq!(error.stdout.len(), 512);
        assert!(String::from_utf8_lossy(&error.stdout).contains("bounded-child-overflow"));
    }

    #[test]
    #[ignore = "spawned only by bounded process ownership tests"]
    fn bounded_runner_child() {
        match env::var("AUTOMEXIA_XTASK_TEST_CHILD_MODE").as_deref() {
            Ok("success") => println!("bounded-child-success"),
            Ok("overflow") => println!("bounded-child-overflow\n{}", "x".repeat(4096)),
            Ok("wait") => {
                println!("bounded-child-waiting");
                use std::io::Write as _;
                std::io::stdout()
                    .flush()
                    .expect("deadline fixture marker must be visible");
                thread::sleep(Duration::from_secs(30));
            }
            _ => panic!("bounded child mode is required"),
        }
    }

    #[test]
    fn isolated_cargo_command_owns_intermediate_build_directory() {
        for target in [
            Path::new("fixture-first-target"),
            Path::new("fixture second target"),
        ] {
            let command = cargo_command(target, &["check", "--workspace"]);
            let intermediate = command.get_envs().find_map(|(name, value)| {
                (name == "CARGO_BUILD_BUILD_DIR").then_some(value).flatten()
            });
            let expected = target.join("build");
            assert_eq!(intermediate, Some(expected.as_os_str()));
        }
    }

    #[test]
    fn successful_readiness_diagnostics_use_logical_target_labels() {
        let invocation = isolated_cargo_invocation(&["check", "--workspace"]);
        assert_eq!(
            invocation,
            "+ CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<isolated-verification-target> CARGO_BUILD_BUILD_DIR=<isolated-verification-target>/build cargo check --workspace"
        );
        assert!(!invocation.contains(r"C:\Users\alice\private-checkout"));
        assert_eq!(
            storage_health_line(GIB, 2 * GIB),
            "storage            1.00 GiB used, 2.00 GiB free (persistent Cargo target)"
        );
        assert!(!storage_health_line(GIB, 2 * GIB).contains(['\\', '/']));
        assert_eq!(
            PERSISTENT_DEBUG_BINARY_LOG_LABEL,
            "<persistent-debug-binary>"
        );
        assert!(!PERSISTENT_DEBUG_BINARY_LOG_LABEL.contains(['\\', '/']));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn canonical_windows_paths_are_linker_compatible() {
        assert_eq!(
            normalize_canonical_path(PathBuf::from(r"\\?\D:\workspace\target")),
            PathBuf::from(r"D:\workspace\target")
        );
        assert_eq!(
            normalize_canonical_path(PathBuf::from(r"\\?\UNC\server\share\target")),
            PathBuf::from(r"\\server\share\target")
        );
    }
}

fn test_ssh_integration() -> TaskResult {
    run_python_args(
        "tools/ci/check_ssh_library.py",
        &["--shell-only", "--require-bash"],
    )
}

// Normal and target-specific declarations are all present in Cargo metadata.
// Keep this check in the canonical architecture owner, not the SSH library.
fn verify_ssh_planning_dependency(dependency: &serde_json::Value) -> TaskResult {
    let name = dependency["name"].as_str().unwrap_or("");
    let kind = dependency["kind"].as_str();
    let accepted = matches!(
        (name, kind),
        (
            "automexia-connectivity"
                | "automexia-terminal-protocol"
                | "automexia-text"
                | "base64",
            None
        ) | ("proptest", Some("dev"))
    );
    require(
        accepted
            && dependency["target"].is_null()
            && dependency["rename"].is_null()
            && dependency["optional"].as_bool() == Some(false),
        "SSH planning dependency changed kind, target, identity, or authority",
    )
}

fn verify_terminal_protocol_package(package: &serde_json::Value) -> TaskResult {
    require(
        package["dependencies"].as_array().is_some_and(Vec::is_empty)
            && package["features"]
                .as_object()
                .is_some_and(serde_json::Map::is_empty)
            && package["targets"].as_array().is_some_and(|targets| {
                targets
                    .iter()
                    .filter(|target| target["kind"] == serde_json::json!(["lib"]))
                    .count()
                    == 1
                    && targets.iter().all(|target| {
                        target["kind"] == serde_json::json!(["lib"])
                            || target["kind"] == serde_json::json!(["test"])
                    })
            }),
        "terminal protocol acquired dependencies, features, or executable/build authority",
    )
}

#[cfg(test)]
mod ssh_planning_dependency_tests {
    use super::*;
    fn dependency(name: &str, kind: Option<&str>) -> serde_json::Value {
        serde_json::json!({"name":name,"kind":kind,"target":null,"rename":null,"optional":false})
    }
    #[test]
    fn reviewed_normal_and_test_dependencies_are_accepted() {
        for (name, kind) in [
            ("base64", None),
            ("automexia-connectivity", None),
            ("automexia-terminal-protocol", None),
            ("proptest", Some("dev")),
        ] {
            assert!(verify_ssh_planning_dependency(&dependency(name, kind)).is_ok());
        }
    }
    #[test]
    fn runtime_test_tool_and_build_dependencies_are_rejected() {
        assert!(verify_ssh_planning_dependency(&dependency("proptest", None)).is_err());
        assert!(
            verify_ssh_planning_dependency(&dependency("base64", Some("build"))).is_err()
        );
        assert!(verify_ssh_planning_dependency(&dependency("reqwest", None)).is_err());
    }
    #[test]
    fn platform_condition_does_not_hide_dependency_authority() {
        let mut value = dependency("base64", None);
        value["target"] = "cfg(windows)".into();
        assert!(verify_ssh_planning_dependency(&value).is_err());
    }
    #[test]
    fn renames_and_optional_flags_are_rejected() {
        let mut value = dependency("base64", None);
        value["rename"] = "opaque".into();
        assert!(verify_ssh_planning_dependency(&value).is_err());
        value["rename"] = serde_json::Value::Null;
        value["optional"] = true.into();
        assert!(verify_ssh_planning_dependency(&value).is_err());
    }

    fn protocol_package() -> serde_json::Value {
        serde_json::json!({"dependencies":[],"features":{},"targets":[{"kind":["lib"]},{"kind":["test"]}]})
    }
    #[test]
    fn protocol_dependency_free_metadata_is_accepted() {
        assert!(verify_terminal_protocol_package(&protocol_package()).is_ok());
    }
    #[test]
    fn protocol_rejects_every_dependency_kind_and_target_condition() {
        for kind in [None, Some("dev"), Some("build")] {
            for target in [serde_json::Value::Null, "cfg(windows)".into()] {
                let mut package = protocol_package();
                let mut value = dependency("base64", kind);
                value["target"] = target;
                package["dependencies"] = serde_json::json!([value]);
                assert!(verify_terminal_protocol_package(&package).is_err());
            }
        }
    }
    #[test]
    fn protocol_rejects_features_executables_build_scripts_and_missing_metadata() {
        for kind in ["bin", "custom-build", "proc-macro", "example", "bench"] {
            let mut package = protocol_package();
            package["targets"] = serde_json::json!([{"kind":[kind]}]);
            assert!(verify_terminal_protocol_package(&package).is_err());
        }
        let mut package = protocol_package();
        package["features"] = serde_json::json!({"runtime":[]});
        assert!(verify_terminal_protocol_package(&package).is_err());
        let mut package = protocol_package();
        package["targets"] = serde_json::json!([]);
        assert!(verify_terminal_protocol_package(&package).is_err());
        assert!(verify_terminal_protocol_package(&serde_json::json!({})).is_err());
    }
}
