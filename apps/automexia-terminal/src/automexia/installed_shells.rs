//! The shells and WSL distributions already on this computer, offered as ready
//! profiles. Nothing is started and nothing is written: detection reads files,
//! environment variables and, on Windows, the registry. Call it from a
//! background worker only, because a folder on `PATH` may be on a slow drive.

use rio_backend::config::profiles::{NamedProfile, ProfilePlatform};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Folders of `PATH` that are searched.
const MAX_PATH_FOLDERS: usize = 256;
/// WSL distributions that are offered.
const MAX_DISTRIBUTIONS: usize = 16;
/// The most of `/etc/shells` that is read.
#[cfg(unix)]
const MAX_SHELLS_FILE: u64 = 16 * 1024;
/// Distributions that run a product and are not for a person to work in.
const SERVICE_DISTRIBUTIONS: [&str; 4] = [
    "docker-desktop",
    "docker-desktop-data",
    "rancher-desktop",
    "rancher-desktop-data",
];
/// Interactive shells offered on Linux, macOS and other Unix systems, with the
/// name each one is listed under.
const UNIX_SHELLS: [(&str, &str); 7] = [
    ("bash", "Bash"),
    ("zsh", "Zsh"),
    ("fish", "Fish"),
    ("nu", "Nushell"),
    ("pwsh", "PowerShell"),
    ("elvish", "Elvish"),
    ("xonsh", "Xonsh"),
];

/// What detection is allowed to read.
pub(crate) struct Host<'a> {
    pub platform: ProfilePlatform,
    pub variable: &'a dyn Fn(&str) -> Option<OsString>,
    /// The folders of `PATH`, already split.
    pub path: Vec<PathBuf>,
    /// The contents of `/etc/shells`, or nothing.
    pub shells_file: String,
    /// Names Windows registered for WSL, in no particular order.
    pub distributions: Vec<String>,
    /// Folders Git for Windows recorded as its own.
    pub git_folders: Vec<PathBuf>,
}

/// Every ready profile for this computer.
pub(crate) fn detect() -> Vec<NamedProfile> {
    let variable = |name: &str| std::env::var_os(name);
    profiles(&Host {
        platform: ProfilePlatform::current(),
        path: std::env::var_os("PATH")
            .map(|value| std::env::split_paths(&value).collect())
            .unwrap_or_default(),
        shells_file: shells_file(),
        distributions: registered_distributions(),
        git_folders: recorded_git_folders(),
        variable: &variable,
    })
}

#[cfg(unix)]
fn shells_file() -> String {
    use std::io::Read;
    let mut text = String::new();
    let read = std::fs::File::open("/etc/shells")
        .and_then(|file| file.take(MAX_SHELLS_FILE).read_to_string(&mut text));
    if read.is_err() {
        text.clear();
    }
    text
}

#[cfg(not(unix))]
fn shells_file() -> String {
    String::new()
}

/// Whether `path` names a program that can be started.
fn is_program(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
    }
    // The Store's aliases cannot be opened like files, so the entry itself is
    // what says that the program is there.
    #[cfg(not(unix))]
    {
        std::fs::symlink_metadata(path).is_ok_and(|found| !found.is_dir())
    }
}

impl Host<'_> {
    fn folder(&self, variable: &str, below: &[&str]) -> Option<PathBuf> {
        let mut folder = PathBuf::from((self.variable)(variable)?);
        if folder.as_os_str().is_empty() {
            return None;
        }
        folder.extend(below);
        Some(folder)
    }

    fn on_path(&self, file: &str) -> Option<PathBuf> {
        self.path
            .iter()
            .take(MAX_PATH_FOLDERS)
            // A relative entry would name whatever the current folder holds.
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(file))
            .find(|candidate| is_program(candidate))
    }
}

fn first(candidates: impl IntoIterator<Item = Option<PathBuf>>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .flatten()
        .find(|candidate| is_program(candidate))
}

fn profile(
    id: &str,
    name: &str,
    program: &str,
    args: &[&str],
    platform: ProfilePlatform,
) -> Option<NamedProfile> {
    let mut profile = NamedProfile::new(id.to_owned(), name.to_owned());
    profile.program = Some(program.to_owned());
    profile.args = args.iter().map(|arg| (*arg).to_owned()).collect();
    profile.platform = platform;
    profile.validate().ok().map(|()| profile)
}

pub(crate) fn profiles(host: &Host<'_>) -> Vec<NamedProfile> {
    if host.platform == ProfilePlatform::Windows {
        windows(host)
    } else {
        unix(host)
    }
}

fn windows(host: &Host<'_>) -> Vec<NamedProfile> {
    let platform = ProfilePlatform::Windows;
    let powershell_7 = first([
        host.folder("ProgramFiles", &["PowerShell", "7", "pwsh.exe"]),
        host.on_path("pwsh.exe"),
        host.folder("LOCALAPPDATA", &["Microsoft", "WindowsApps", "pwsh.exe"]),
    ]);
    let windows_powershell = first([host.folder(
        "SystemRoot",
        &["System32", "WindowsPowerShell", "v1.0", "powershell.exe"],
    )]);
    let command_prompt = first([host.folder("SystemRoot", &["System32", "cmd.exe"])]);
    let nushell = first([
        host.on_path("nu.exe"),
        host.folder("LOCALAPPDATA", &["Programs", "nu", "bin", "nu.exe"]),
        host.folder("ProgramFiles", &["nu", "bin", "nu.exe"]),
    ]);

    let mut found: Vec<NamedProfile> = [
        ("shell-pwsh", "PowerShell 7", powershell_7, &[][..]),
        (
            "shell-powershell",
            "Windows PowerShell",
            windows_powershell,
            &[][..],
        ),
        ("shell-cmd", "Command Prompt", command_prompt, &[][..]),
        (
            "shell-git-bash",
            "Git Bash",
            git_bash(host),
            &["--login", "-i"][..],
        ),
        ("shell-nu", "Nushell", nushell, &[][..]),
    ]
    .into_iter()
    .filter_map(|(id, name, program, args)| {
        profile(id, name, program?.to_str()?, args, platform)
    })
    .collect();
    found.extend(distributions(&host.distributions));
    found
}

/// Git for Windows' Bash. `System32\bash.exe` starts WSL instead, so only
/// folders that belong to Git are searched.
fn git_bash(host: &Host<'_>) -> Option<PathBuf> {
    let bash = |folder: PathBuf| folder.join("bin").join("bash.exe");
    let beside_git = host
        .on_path("git.exe")
        .and_then(|git| git.parent()?.parent().map(Path::to_path_buf));
    first(
        host.git_folders
            .iter()
            .cloned()
            .chain(beside_git)
            .chain(host.folder("ProgramFiles", &["Git"]))
            .chain(host.folder("LOCALAPPDATA", &["Programs", "Git"]))
            .map(|folder| Some(bash(folder))),
    )
}

/// One profile for each distribution a person works in, starting in its home.
fn distributions(names: &[String]) -> Vec<NamedProfile> {
    let mut names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| crate::automexia::wsl_resources::valid_distribution_name(name))
        .filter(|name| {
            !SERVICE_DISTRIBUTIONS
                .iter()
                .any(|service| service.eq_ignore_ascii_case(name))
        })
        .collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let mut taken = BTreeSet::new();
    names
        .into_iter()
        .take(MAX_DISTRIBUTIONS)
        .filter_map(|name| {
            let id = unused_id(&mut taken, "wsl", name);
            profile(
                &id,
                &format!("{name} (WSL)"),
                "wsl.exe",
                &["--distribution", name, "--cd", "~"],
                ProfilePlatform::Windows,
            )
        })
        .collect()
}

/// A profile identifier made from `name`, which may hold characters an
/// identifier cannot.
fn unused_id(taken: &mut BTreeSet<String>, prefix: &str, name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    let mut id = format!("{prefix}-{stem}");
    let mut number = 1;
    while !taken.insert(id.clone()) {
        number += 1;
        id = format!("{prefix}-{stem}-{number}");
    }
    id
}

fn unix(host: &Host<'_>) -> Vec<NamedProfile> {
    let platform = host.platform;
    // Terminals on macOS start login shells, which read the files that set up
    // PATH there.
    let args: &[&str] = if platform == ProfilePlatform::Macos {
        &["--login"]
    } else {
        &[]
    };
    let listed: Vec<&Path> = host
        .shells_file
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(Path::new)
        .collect();
    UNIX_SHELLS
        .into_iter()
        .filter_map(|(file, name)| {
            let program = host.on_path(file).or_else(|| {
                first(
                    listed
                        .iter()
                        .filter(|path| {
                            path.file_name().is_some_and(|found| found == file)
                        })
                        .map(|path| Some(path.to_path_buf())),
                )
            })?;
            let args = match file {
                "bash" | "zsh" | "fish" => args,
                _ => &[],
            };
            profile(
                &format!("shell-{file}"),
                name,
                program.to_str()?,
                args,
                platform,
            )
        })
        .collect()
}

#[cfg(windows)]
fn registry_text(
    hive: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    name: &str,
) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let wide = |value: &str| value.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, name) = (wide(key), wide(name));
    let mut value = [0u16; 512];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: a predefined hive, NUL-terminated names and a live aligned buffer
    // whose capacity in bytes is passed with it.
    let result = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let length = value.iter().position(|unit| *unit == 0)?;
    String::from_utf16(&value[..length]).ok()
}

/// The distributions Windows registered for this user. Reading the registry
/// starts nothing, unlike `wsl.exe`, which offers to install WSL where it is
/// missing.
#[cfg(windows)]
fn registered_distributions() -> Vec<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let path: Vec<u16> = LXSS.encode_utf16().chain(Some(0)).collect();
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: a predefined hive, a NUL-terminated name and a live out pointer.
    let opened =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) };
    if opened != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut names = Vec::new();
    // Windows keeps one subkey for each distribution.
    for index in 0..(MAX_DISTRIBUTIONS as u32 * 4) {
        let mut subkey = [0u16; 256];
        let mut length = subkey.len() as u32;
        // SAFETY: the key is open, and the buffer's capacity is passed with it.
        let result = unsafe {
            RegEnumKeyExW(
                key,
                index,
                subkey.as_mut_ptr(),
                &mut length,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if result != ERROR_SUCCESS {
            break;
        }
        let Ok(subkey) = String::from_utf16(&subkey[..length as usize]) else {
            continue;
        };
        if let Some(name) = registry_text(
            HKEY_CURRENT_USER,
            &format!("{LXSS}\\{subkey}"),
            "DistributionName",
        ) {
            names.push(name);
        }
    }
    // SAFETY: opened above and not used again.
    unsafe { RegCloseKey(key) };
    names
}

#[cfg(windows)]
fn recorded_git_folders() -> Vec<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|hive| registry_text(hive, r"SOFTWARE\GitForWindows", "InstallPath"))
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
fn registered_distributions() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
fn recorded_git_folders() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A program file that detection accepts on this system.
    fn program(root: &Path, parts: &[&str]) -> PathBuf {
        let mut path = root.to_path_buf();
        path.extend(parts);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        path
    }

    fn detected(
        platform: ProfilePlatform,
        variables: &BTreeMap<&str, PathBuf>,
        path: Vec<PathBuf>,
        shells_file: String,
        distributions: &[&str],
        git_folders: Vec<PathBuf>,
    ) -> Vec<NamedProfile> {
        let variable = |name: &str| {
            variables
                .get(name)
                .map(|value| value.clone().into_os_string())
        };
        profiles(&Host {
            platform,
            variable: &variable,
            path,
            shells_file,
            distributions: distributions
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            git_folders,
        })
    }

    fn ids(profiles: &[NamedProfile]) -> Vec<&str> {
        profiles.iter().map(|profile| profile.id.as_str()).collect()
    }

    #[test]
    fn a_computer_with_nothing_optional_offers_only_what_it_has() {
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("Windows");
        program(&system, &["System32", "cmd.exe"]);
        let variables = BTreeMap::from([("SystemRoot", system)]);
        let found = detected(
            ProfilePlatform::Windows,
            &variables,
            Vec::new(),
            String::new(),
            &[],
            Vec::new(),
        );
        assert_eq!(ids(&found), ["shell-cmd"]);
        assert!(detected(
            ProfilePlatform::Linux,
            &BTreeMap::new(),
            Vec::new(),
            "# nothing\n/bin/does-not-exist\n".into(),
            &[],
            Vec::new(),
        )
        .is_empty());
    }

    #[test]
    fn windows_offers_each_installed_shell_with_its_own_program_and_arguments() {
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("Windows");
        let files = root.path().join("Program Files");
        let local = root.path().join("Local");
        let tools = root.path().join("tools");
        let git = root.path().join("Git");
        let pwsh = program(&files, &["PowerShell", "7", "pwsh.exe"]);
        program(
            &system,
            &["System32", "WindowsPowerShell", "v1.0", "powershell.exe"],
        );
        program(&system, &["System32", "cmd.exe"]);
        // WSL's own launcher is not Git Bash.
        program(&system, &["System32", "bash.exe"]);
        let bash = program(&git, &["bin", "bash.exe"]);
        program(&git, &["cmd", "git.exe"]);
        let nu = program(&tools, &["nu.exe"]);
        let variables = BTreeMap::from([
            ("SystemRoot", system.clone()),
            ("ProgramFiles", files),
            ("LOCALAPPDATA", local),
        ]);
        let found = detected(
            ProfilePlatform::Windows,
            &variables,
            vec![system.join("System32"), git.join("cmd"), tools],
            String::new(),
            &[],
            Vec::new(),
        );
        assert_eq!(
            ids(&found),
            [
                "shell-pwsh",
                "shell-powershell",
                "shell-cmd",
                "shell-git-bash",
                "shell-nu"
            ]
        );
        assert_eq!(found[0].program.as_deref(), pwsh.to_str());
        assert!(found[0].args.is_empty());
        assert_eq!(found[3].program.as_deref(), bash.to_str());
        assert_eq!(found[3].args, ["--login", "-i"]);
        assert_eq!(found[4].program.as_deref(), nu.to_str());
        assert!(found
            .iter()
            .all(|profile| profile.platform == ProfilePlatform::Windows));
    }

    #[test]
    fn git_bash_is_found_where_git_recorded_it() {
        let root = tempfile::tempdir().unwrap();
        let git = root.path().join("elsewhere");
        let bash = program(&git, &["bin", "bash.exe"]);
        let found = detected(
            ProfilePlatform::Windows,
            &BTreeMap::new(),
            Vec::new(),
            String::new(),
            &[],
            vec![git],
        );
        assert_eq!(ids(&found), ["shell-git-bash"]);
        assert_eq!(found[0].program.as_deref(), bash.to_str());
    }

    #[test]
    fn each_wsl_distribution_gets_a_profile_that_starts_in_its_home() {
        let found = detected(
            ProfilePlatform::Windows,
            &BTreeMap::new(),
            Vec::new(),
            String::new(),
            &[
                "Ubuntu-22.04",
                "docker-desktop",
                "Debian",
                "debian",
                "docker-desktop-data",
                "--exec",
                "Ubuntu_22.04",
                "Ubuntu-22-04",
            ],
            Vec::new(),
        );
        assert_eq!(
            ids(&found),
            [
                "wsl-debian",
                "wsl-ubuntu-22-04",
                "wsl-ubuntu-22-04-2",
                "wsl-ubuntu_22-04"
            ]
        );
        assert_eq!(found[0].name, "Debian (WSL)");
        assert_eq!(found[0].program.as_deref(), Some("wsl.exe"));
        assert_eq!(found[0].args, ["--distribution", "Debian", "--cd", "~"]);
        let many: Vec<String> = (0..40).map(|n| format!("distro{n}")).collect();
        assert_eq!(distributions(&many).len(), MAX_DISTRIBUTIONS);
    }

    #[test]
    fn unix_prefers_path_then_the_listed_shells_and_skips_non_interactive_ones() {
        let root = tempfile::tempdir().unwrap();
        let path_bash = program(root.path(), &["path", "bash"]);
        let listed_bash = program(root.path(), &["bin", "bash"]);
        let listed_zsh = program(root.path(), &["bin", "zsh"]);
        let sh = program(root.path(), &["bin", "sh"]);
        let shells = format!(
            "# /etc/shells\n{}\n{}\n{}\nrelative/fish\n",
            sh.display(),
            listed_bash.display(),
            listed_zsh.display()
        );
        for (platform, login) in [
            (ProfilePlatform::Linux, &[][..]),
            (ProfilePlatform::Macos, &["--login"][..]),
        ] {
            let found = detected(
                platform,
                &BTreeMap::new(),
                vec![PathBuf::from("relative"), root.path().join("path")],
                shells.clone(),
                &[],
                Vec::new(),
            );
            assert_eq!(ids(&found), ["shell-bash", "shell-zsh"]);
            assert_eq!(found[0].program.as_deref(), path_bash.to_str());
            assert_eq!(found[1].program.as_deref(), listed_zsh.to_str());
            assert_eq!(found[0].args, login);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_run_is_not_offered() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("fish"), b"notes").unwrap();
        assert!(detected(
            ProfilePlatform::Linux,
            &BTreeMap::new(),
            vec![root.path().to_path_buf()],
            String::new(),
            &[],
            Vec::new(),
        )
        .is_empty());
    }
}
