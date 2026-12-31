//! Trust boundary for optional shell integration.
//!
//! Normal terminal startup only exposes a validated, package-owned resource
//! directory to child shells. Persistent profile changes are an explicit CLI
//! operation and are never performed by the GUI launch path.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const ROOT_ENV: &str = "AUTOMEXIA_SHELL_INTEGRATION_ROOT";
#[cfg(windows)]
pub const POWERSHELL_MODULE_ENV: &str = "AUTOMEXIA_POWERSHELL_MODULE_ROOT";
#[cfg(windows)]
pub const POWERSHELL_DEFAULT_PATH_ENV: &str = "AUTOMEXIA_POWERSHELL_DEFAULT_MODULE_PATH";
const CLI_ENV: &str = "AUTOMEXIA_CLI";
/// Read by the shell integration scripts: `1` keeps the person's own prompt.
pub const KEEP_PROMPT_ENV: &str = "AUTOMEXIA_KEEP_PROMPT";

/// Tell a new session's shell integration whether to keep the person's own
/// prompt. The default adds nothing, unless an outer session already set the
/// variable and this one has to turn it off.
pub fn apply_prompt_preference(
    environment: &mut Vec<(String, String)>,
    keep: bool,
    inherited: bool,
) {
    if keep || inherited {
        environment.retain(|(name, _)| !name.eq_ignore_ascii_case(KEEP_PROMPT_ENV));
        let value = if keep { "1" } else { "0" };
        environment.push((KEEP_PROMPT_ENV.to_owned(), value.to_owned()));
    }
}

fn session_wslenv(existing: &str) -> String {
    const OWNED: [&str; 5] = [
        "AUTOMEXIA_CLI/up",
        "TERM_PROGRAM/u",
        "AUTOMEXIA_SHELL_INTEGRATION/u",
        "COLORTERM/u",
        "AUTOMEXIA_KEEP_PROMPT/u",
    ];
    let mut entries: Vec<_> = existing
        .split(':')
        .filter(|part| {
            !part.is_empty()
                && !OWNED.iter().any(|owned| {
                    part.split('/').next().is_some_and(|name| {
                        owned.split('/').next().is_some_and(|owned_name| {
                            name.eq_ignore_ascii_case(owned_name)
                        })
                    })
                })
        })
        .collect();
    entries.extend(OWNED);
    entries.join(":")
}

fn cmd_alias_safe(target: &str) -> bool {
    !target.is_empty()
        && target.len() <= 4096
        && !target.chars().any(|c| {
            c.is_control() || matches!(c, '%' | '!' | '"' | '&' | '|' | '<' | '>' | '^')
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistentOperation {
    Install,
    Uninstall,
}

#[cfg(windows)]
fn powershell_source(root: &Path) -> Option<PathBuf> {
    [
        root.join("powershell").join("automexia.ps1"),
        root.join("automexia.ps1"),
    ]
    .into_iter()
    .find(|path| regular_file(path))
}

#[cfg(windows)]
fn cmd_source(root: &Path) -> Option<PathBuf> {
    [
        root.join("cmd").join("automexia.cmd"),
        root.join("automexia.cmd"),
    ]
    .into_iter()
    .find(|path| regular_file(path))
}

fn regular_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
}

fn usable_root(path: &Path) -> bool {
    path.is_absolute()
        && path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        && {
            #[cfg(windows)]
            {
                powershell_source(path).is_some() && cmd_source(path).is_some()
            }
            #[cfg(not(windows))]
            {
                regular_file(&path.join("install-unix.sh"))
                    && regular_file(&path.join("bash").join("automexia.bash"))
                    && (!cfg!(any(target_os = "linux", target_os = "macos"))
                        || [
                            "bash/session.bash",
                            "bash/login-session.bash",
                            "zsh/automexia.zsh",
                            "zsh/session/.zshenv",
                            "fish/automexia.fish",
                        ]
                        .iter()
                        .all(|file| regular_file(&path.join(file))))
            }
        }
}

fn installed_candidates(executable: &Path) -> Vec<PathBuf> {
    let Some(binary_directory) = executable.parent() else {
        return Vec::new();
    };
    let mut candidates = vec![
        binary_directory.join("shell-integration"),
        binary_directory.join("resources").join("shell-integration"),
    ];
    if let Some(contents) = binary_directory.parent() {
        candidates.push(contents.join("Resources").join("shell-integration"));
        candidates.push(contents.join("resources").join("shell-integration"));
        // DEB/RPM resources belong to the executable's installation prefix.
        // Do not consult PATH or arbitrary user-controlled resource locations.
        #[cfg(target_os = "linux")]
        candidates.push(contents.join("share/automexia/shell-integration"));
    }
    candidates
}

fn canonical_usable_root(path: PathBuf) -> Option<PathBuf> {
    // std::fs::canonicalize returns a \\?\C:\... verbatim path on
    // Windows. PowerShell can classify that spelling like a UNC path and,
    // under RemoteSigned, reject an otherwise local unsigned development
    // integration script. Keep the canonical trust check, but expose the most
    // compatible lossless spelling to the child shell. The dunce crate
    // deliberately retains verbatim paths that cannot be represented safely
    // as DOS paths.
    #[cfg(windows)]
    let canonical = dunce::canonicalize(path).ok()?;
    #[cfg(not(windows))]
    let canonical = path.canonicalize().ok()?;
    usable_root(&canonical).then_some(canonical)
}

/// Locate integration resources without searching user-writable PATH entries.
///
/// Release builds only accept resources adjacent to the running executable.
/// Debug builds additionally accept the explicit root supplied by cargo
/// automexia and the checked-out repository for source-tree development.
pub fn discover_root() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(root) = env::var_os(ROOT_ENV).map(PathBuf::from) {
        if let Some(root) = canonical_usable_root(root) {
            return Some(root);
        }
    }

    if let Ok(executable) = env::current_exe() {
        for candidate in installed_candidates(&executable) {
            if let Some(root) = canonical_usable_root(candidate) {
                return Some(root);
            }
        }
    }

    #[cfg(debug_assertions)]
    {
        let source_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("shell-integration");
        if let Some(root) = canonical_usable_root(source_root) {
            return Some(root);
        }
    }

    None
}

/// Configure the child-session boundary. This function performs no file write
/// and starts no process.
pub fn prepare_session_environment() -> Option<PathBuf> {
    let root = discover_root();
    #[cfg(windows)]
    {
        let module_root = env::current_exe().ok().and_then(|executable| {
            let module_root = executable.parent()?.join("powershell-modules");
            let module = module_root.join("PSReadLine/2.4.5");
            // Match the package-owned resource trust boundary. No PATH lookup,
            // module scan, package download or user-profile write occurs here.
            for path in [&module_root, &module_root.join("PSReadLine"), &module] {
                use std::os::windows::fs::MetadataExt;
                let metadata = path.symlink_metadata().ok()?;
                if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
                    return None;
                }
            }
            ["PSReadLine.psd1", "Microsoft.PowerShell.PSReadLine.dll"]
                .iter()
                .all(|file| regular_file(&module.join(file)))
                .then_some(module_root)
        });
        match module_root {
            Some(path) => {
                super::powershell_policy::initialize();
                env::set_var(POWERSHELL_MODULE_ENV, path);
                // Resolve default locations once, before serving input/tabs.
                // A redirected Documents folder remains a path, not a scan.
                let mut paths = Vec::new();
                if let Some(documents) = dirs::document_dir() {
                    paths.push(documents.join("WindowsPowerShell/Modules"));
                }
                if let Some(program_files) = env::var_os("ProgramFiles") {
                    paths.push(
                        PathBuf::from(program_files).join("WindowsPowerShell/Modules"),
                    );
                }
                if let Some(system_root) = env::var_os("SystemRoot") {
                    paths.push(
                        PathBuf::from(system_root)
                            .join("System32/WindowsPowerShell/v1.0/Modules"),
                    );
                }
                match env::join_paths(paths) {
                    Ok(paths) => env::set_var(POWERSHELL_DEFAULT_PATH_ENV, paths),
                    Err(_) => env::remove_var(POWERSHELL_DEFAULT_PATH_ENV),
                }
            }
            None => {
                env::remove_var(POWERSHELL_MODULE_ENV);
                env::remove_var(POWERSHELL_DEFAULT_PATH_ENV);
            }
        }
    }
    // This is the running application, never a PATH search or config-supplied executable.
    match env::current_exe().ok().filter(|path| path.is_absolute()) {
        Some(executable) => {
            env::set_var(CLI_ENV, &executable);
            if executable.to_str().is_some_and(cmd_alias_safe) {
                env::set_var("AUTOMEXIA_CLI_CMD", &executable);
            } else {
                env::remove_var("AUTOMEXIA_CLI_CMD");
            }
        }
        None => {
            env::remove_var(CLI_ENV);
            env::remove_var("AUTOMEXIA_CLI_CMD");
        }
    }
    if cfg!(windows) {
        env::set_var(
            "WSLENV",
            session_wslenv(&env::var("WSLENV").unwrap_or_default()),
        );
    }
    match &root {
        Some(path) => env::set_var(ROOT_ENV, path),
        None => env::remove_var(ROOT_ENV),
    }

    #[cfg(windows)]
    prepare_cmd_identity_environment();

    root
}

#[cfg(windows)]
fn prepare_cmd_identity_environment() {
    use base64::Engine as _;

    let user = env::var("USERNAME").unwrap_or_else(|_| "unknown".to_string());
    let executable = env::var("ComSpec")
        .or_else(|_| env::var("COMSPEC"))
        .unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".to_string());
    let engine = base64::engine::general_purpose::STANDARD;
    env::set_var("AUTOMEXIA_CMD_USER_BASE64", engine.encode(user.as_bytes()));
    env::set_var(
        "AUTOMEXIA_CMD_PATH_BASE64",
        engine.encode(executable.as_bytes()),
    );
    let reference = cmd_identity_reference(&user, &executable);
    env::set_var("AUTOMEXIA_CMD_REFERENCE_V1", "1");
    env::set_var("AUTOMEXIA_CMD_REFERENCE_BASE64", engine.encode(&reference));
    env::set_var("AUTOMEXIA_CMD_REFERENCE", reference);
}

/// Stable per-identity key: repeated CMD launches reuse the terminal's existing
/// bounded user-variable entries. This is a correlation key, not authentication.
#[cfg(any(windows, test))]
fn cmd_identity_reference(user: &str, executable: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(user.as_bytes());
    digest.update([0]);
    digest.update(executable.as_bytes());
    digest
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn session_available() -> bool {
    env::var_os(ROOT_ENV)
        .map(PathBuf::from)
        .is_some_and(|path| usable_root(&path))
}

pub fn status() -> String {
    let session = discover_root()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "unavailable".to_string());
    let persistent = persistent_state_path()
        .filter(|path| regular_file(path))
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "not installed".to_string());
    format!("session resources: {session}\npersistent state: {persistent}")
}

fn persistent_state_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|root| {
            root.join("Automexia")
                .join("shell-integration")
                .join("install-state.json")
        })
    }
    #[cfg(not(windows))]
    {
        let root = env::var_os("AUTOMEXIA_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .map(|root| root.join("automexia"))
            })
            .or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|root| root.join(".config").join("automexia"))
            });
        root.map(|root| root.join("shell-integration.state"))
    }
}

/// Run the compatibility installer only after an explicit CLI request. The
/// host's execution policy is honored; Automexia never requests a bypass.
pub fn run_persistent(
    operation: PersistentOperation,
    quiet: bool,
    force: bool,
) -> Result<(), String> {
    let root = discover_root().ok_or_else(|| {
        "shell-integration resources are unavailable; reinstall Automexia from a complete package"
            .to_string()
    })?;

    #[cfg(windows)]
    let mut command = {
        let script = match operation {
            PersistentOperation::Install => root.join("install-windows.ps1"),
            PersistentOperation::Uninstall => root.join("uninstall-windows.ps1"),
        };
        if !regular_file(&script) {
            return Err(format!(
                "required installer is missing: {}",
                script.display()
            ));
        }
        let mut command = Command::new("powershell.exe");
        command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"]);
        command.arg(script);
        if quiet {
            command.arg("-Quiet");
        }
        if force && operation == PersistentOperation::Install {
            command.arg("-Force");
        }
        command
    };

    #[cfg(not(windows))]
    let mut command = {
        let script = match operation {
            PersistentOperation::Install => root.join("install-unix.sh"),
            PersistentOperation::Uninstall => root.join("uninstall-unix.sh"),
        };
        if !regular_file(&script) {
            return Err(format!(
                "required installer is missing: {}",
                script.display()
            ));
        }
        let mut command = Command::new("sh");
        command.arg(script);
        if quiet {
            command.arg("--quiet");
        }
        if force && operation == PersistentOperation::Install {
            command.arg("--force");
        }
        command
    };

    let status = command.status().map_err(|error| {
        format!("could not start the explicit shell installer: {error}")
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "shell-integration {:?} exited with {status}; the host execution policy and endpoint protection were left unchanged",
            operation
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_kept_prompt_is_announced_only_when_it_changes_something() {
        let apply = |environment: &[(&str, &str)], keep, inherited| {
            let mut environment: Vec<(String, String)> = environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            apply_prompt_preference(&mut environment, keep, inherited);
            environment
                .into_iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
        };
        assert!(apply(&[], false, false).is_empty());
        assert_eq!(apply(&[], true, false), ["AUTOMEXIA_KEEP_PROMPT=1"]);
        // A window opened from a session that kept its prompt.
        assert_eq!(apply(&[], false, true), ["AUTOMEXIA_KEEP_PROMPT=0"]);
        assert_eq!(
            apply(&[("automexia_keep_prompt", "0"), ("A", "b")], true, true),
            ["A=b", "AUTOMEXIA_KEEP_PROMPT=1"]
        );
    }

    #[test]
    fn google_command_wslenv_path_translation_is_unique_and_one_way() {
        assert_eq!(
            session_wslenv("KEEP/u:AUTOMEXIA_CLI/l:OTHER/p:AUTOMEXIA_CLI"),
            "KEEP/u:OTHER/p:AUTOMEXIA_CLI/up:TERM_PROGRAM/u:AUTOMEXIA_SHELL_INTEGRATION/u:COLORTERM/u:AUTOMEXIA_KEEP_PROMPT/u"
        );
        assert_eq!(session_wslenv(&session_wslenv("")), session_wslenv(""));
        assert!(cmd_alias_safe("bin/Automexia Terminal/automexia.exe"));
        for path in [
            "",
            "bin/!expand!/automexia.exe",
            "bin/%expand%/automexia.exe",
            "bin/a&b/automexia.exe",
            "bin/\n/automexia.exe",
        ] {
            assert!(!cmd_alias_safe(path));
        }
    }

    #[test]
    fn wsl_identity_replaces_conflicting_direction_and_translation_flags() {
        let value = session_wslenv(
            "TERM_PROGRAM/w:term_program/p:COLORTERM/l:AUTOMEXIA_SHELL_INTEGRATION/w:KEEP/up",
        );
        assert_eq!(
            value,
            "KEEP/up:AUTOMEXIA_CLI/up:TERM_PROGRAM/u:AUTOMEXIA_SHELL_INTEGRATION/u:COLORTERM/u:AUTOMEXIA_KEEP_PROMPT/u"
        );
    }

    #[test]
    fn cmd_reference_identity_key_is_stable_bounded_and_unambiguous() {
        assert_eq!(
            cmd_identity_reference("fixture", r"C:\AutomexiaFixtures\cmd.exe"),
            "2ad960f9a395ec3806e6b513486f6e20"
        );
        assert_ne!(
            cmd_identity_reference("ab", "c"),
            cmd_identity_reference("a", "bc")
        );
        let reference =
            cmd_identity_reference(&"\u{00e9}\u{754c}".repeat(100), &"p".repeat(4096));
        assert_eq!(reference.len(), 32);
        assert!(reference
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
    }

    fn make_root(root: &Path) {
        #[cfg(windows)]
        {
            fs::create_dir_all(root.join("powershell")).unwrap();
            fs::create_dir_all(root.join("cmd")).unwrap();
            fs::write(root.join("powershell").join("automexia.ps1"), b"# test").unwrap();
            fs::write(root.join("cmd").join("automexia.cmd"), b"@echo off").unwrap();
        }
        #[cfg(not(windows))]
        {
            fs::create_dir_all(root.join("bash")).unwrap();
            fs::write(root.join("install-unix.sh"), b"#!/bin/sh").unwrap();
            fs::write(root.join("bash").join("automexia.bash"), b"# test").unwrap();
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            for file in [
                "bash/session.bash",
                "bash/login-session.bash",
                "zsh/automexia.zsh",
                "zsh/session/.zshenv",
                "fish/automexia.fish",
            ] {
                let file = root.join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, b"# test").unwrap();
            }
        }
    }

    #[test]
    fn adjacent_resource_layout_is_bounded_and_detectable() {
        let temporary = tempfile::tempdir().unwrap();
        let executable = temporary.path().join("bin").join("automexia");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"binary").unwrap();
        let root = executable
            .parent()
            .unwrap()
            .join("resources")
            .join("shell-integration");
        make_root(&root);

        let candidates = installed_candidates(&executable);
        assert!(candidates.contains(&root));
        assert!(usable_root(&root));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn native_linux_package_resources_are_discovered_without_environment_overrides() {
        let temporary = tempfile::tempdir().unwrap();
        let executable = temporary.path().join("usr/bin/automexia");
        let root = temporary
            .path()
            .join("usr/share/automexia/shell-integration");
        make_root(&root);
        let discovered = installed_candidates(&executable)
            .into_iter()
            .find_map(canonical_usable_root);
        assert_eq!(discovered, Some(fs::canonicalize(&root).unwrap()));
        fs::remove_file(root.join("zsh/session/.zshenv")).unwrap();
        assert!(installed_candidates(&executable)
            .into_iter()
            .find_map(canonical_usable_root)
            .is_none());
    }

    #[test]
    fn incomplete_or_relative_roots_are_rejected() {
        let temporary = tempfile::tempdir().unwrap();
        assert!(!usable_root(Path::new("shell-integration")));
        assert!(!usable_root(temporary.path()));
    }

    #[test]
    fn status_has_stable_machine_diagnostic_labels() {
        let output = status();
        assert!(output.contains("session resources:"));
        assert!(output.contains("persistent state:"));
    }

    #[cfg(windows)]
    #[test]
    fn local_resource_root_is_powershell_compatible_after_validation() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("shell-integration [local]");
        make_root(&root);

        let canonical = canonical_usable_root(root).expect("valid local resources");
        assert!(canonical.is_absolute());
        assert!(!canonical.to_string_lossy().starts_with(r"\\?\"));
        assert!(usable_root(&canonical));
    }
}
