//! Where a project's files are, and how to run Git on them.
//!
//! Usually that is this machine. On Windows an agent may run inside a WSL
//! distribution while its hook runs the Windows program: the folder the agent
//! names is then a Linux path, and this process starts in the matching
//! `\\wsl.localhost\<distribution>\...` folder. Git then has to run inside the
//! distribution, and this process reaches the files through that share.

use std::path::{Path, PathBuf};

use crate::worktree::SystemGit;

/// Variables that would make Git work on another repository than the folder
/// says, for example when an agent was started from inside a Git hook.
const INHERITED: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

/// A folder of a project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    /// A folder this process can give to Git as it is.
    Here(PathBuf),
    /// A folder inside a WSL distribution, reached from the Windows side.
    Wsl {
        distribution: String,
        /// The share the files are read through, for example
        /// `\\wsl.localhost\Ubuntu`.
        share: String,
        /// The folder as Linux names it.
        directory: PathBuf,
    },
}

/// A WSL share and the Linux path below it.
struct Share {
    distribution: String,
    share: String,
    directory: String,
}

fn wsl_share(path: &Path) -> Option<Share> {
    let text = path.to_str()?.replace('/', "\\");
    let rest = text.strip_prefix(r"\\")?;
    let mut parts = rest.splitn(3, '\\');
    let server = parts.next()?;
    let distribution = parts.next()?;
    let known = server.eq_ignore_ascii_case("wsl.localhost")
        || server.eq_ignore_ascii_case("wsl$");
    if !known || distribution.is_empty() {
        return None;
    }
    let below = parts.next().unwrap_or_default().replace('\\', "/");
    Some(Share {
        distribution: distribution.to_owned(),
        share: format!(r"\\{server}\{distribution}"),
        directory: format!("/{}", below.trim_end_matches('/')),
    })
}

impl Share {
    fn place(self, directory: Option<&str>) -> Place {
        Place::Wsl {
            distribution: self.distribution,
            share: self.share,
            directory: PathBuf::from(directory.unwrap_or(&self.directory)),
        }
    }
}

fn is_linux_path(text: &str) -> bool {
    text.starts_with('/') && !text.starts_with("//")
}

impl Place {
    /// The folder an agent's event names, for a hook whose own folder is
    /// `process`. `None` when the two cannot be matched.
    pub fn for_hook(
        reported: Option<&str>,
        process: &Path,
        windows: bool,
    ) -> Option<Self> {
        let reported = reported?;
        if windows && is_linux_path(reported) {
            return match wsl_share(process) {
                Some(share) => Some(share.place(Some(reported))),
                // A Windows drive mounted in WSL (`/mnt/c/...`): the hook
                // already runs in the same folder under its Windows name.
                None => process
                    .is_absolute_windows()
                    .then(|| Self::Here(process.into())),
            };
        }
        let absolute = Path::new(reported).is_absolute()
            || (windows && Path::new(reported).is_absolute_windows());
        absolute.then(|| Self::Here(reported.into()))
    }

    /// The folder a person named on the command line, or the one they are in.
    pub fn for_command(named: Option<&Path>, process: &Path, windows: bool) -> Self {
        if windows {
            let linux = named
                .and_then(Path::to_str)
                .filter(|text| is_linux_path(text));
            if let (Some(linux), Some(share)) = (linux, wsl_share(process)) {
                return share.place(Some(linux));
            }
            let folder = named.map_or_else(|| process.to_owned(), |n| process.join(n));
            if let Some(share) = wsl_share(&folder) {
                return share.place(None);
            }
        }
        Self::Here(named.map_or_else(|| process.to_owned(), |named| process.join(named)))
    }

    /// The folder as Git is to be given it.
    pub fn directory(&self) -> &Path {
        match self {
            Self::Here(directory) | Self::Wsl { directory, .. } => directory,
        }
    }

    /// Where this process finds a path that Git printed.
    pub fn host_path(&self, git_path: &str) -> PathBuf {
        match self {
            Self::Here(_) => PathBuf::from(git_path),
            Self::Wsl { share, .. } => {
                PathBuf::from(format!("{share}{}", git_path.replace('/', r"\")))
            }
        }
    }

    /// Git for this folder, built from `base`, with `environment` set and
    /// inherited repository variables removed.
    pub(super) fn git(
        &self,
        base: &SystemGit,
        environment: &[(&str, &str)],
    ) -> SystemGit {
        match self {
            Self::Here(_) => {
                let cleared = INHERITED
                    .iter()
                    .fold(base.clone(), |git, name| git.without_env(name));
                environment
                    .iter()
                    .fold(cleared, |git, (name, value)| git.with_env(name, value))
            }
            Self::Wsl { distribution, .. } => base
                .clone()
                .with_program("wsl.exe")
                .with_leading_args(wsl_arguments(distribution, environment)),
        }
    }
}

/// What goes before Git's own arguments to run it inside `distribution`.
/// Variables of this process do not cross into WSL, so they are passed to
/// `env`; `--exec` starts it without a shell.
fn wsl_arguments(distribution: &str, environment: &[(&str, &str)]) -> Vec<String> {
    let mut arguments: Vec<String> =
        ["--distribution", distribution, "--cd", "/", "--exec", "env"]
            .map(str::to_owned)
            .to_vec();
    for name in INHERITED {
        arguments.extend(["-u".to_owned(), name.to_owned()]);
    }
    arguments.extend(
        ["GIT_TERMINAL_PROMPT=0", "GIT_OPTIONAL_LOCKS=0", "LC_ALL=C"].map(str::to_owned),
    );
    arguments.extend(
        environment
            .iter()
            .map(|(name, value)| format!("{name}={value}")),
    );
    arguments.push("git".to_owned());
    arguments
}

trait WindowsPath {
    fn is_absolute_windows(&self) -> bool;
}

impl WindowsPath for Path {
    /// A drive path or a share, judged by its text so it can be tested on any
    /// system.
    fn is_absolute_windows(&self) -> bool {
        let Some(text) = self.to_str() else {
            return false;
        };
        let bytes = text.as_bytes();
        let drive = bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/');
        drive || text.starts_with(r"\\")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl(distribution: &str, share: &str, directory: &str) -> Place {
        Place::Wsl {
            distribution: distribution.into(),
            share: share.into(),
            directory: directory.into(),
        }
    }

    const UBUNTU: &str = r"\\wsl.localhost\Ubuntu";

    #[test]
    fn a_hook_uses_the_folder_its_agent_names() {
        let here = Path::new("/somewhere/else");
        assert_eq!(
            Place::for_hook(Some("/work/app"), here, false),
            Some(Place::Here("/work/app".into()))
        );
        assert_eq!(Place::for_hook(Some("app"), here, false), None, "relative");
        assert_eq!(Place::for_hook(None, here, false), None);
        assert_eq!(
            Place::for_hook(Some(r"C:\code\app"), Path::new(r"C:\code\app"), true),
            Some(Place::Here(r"C:\code\app".into()))
        );
    }

    #[test]
    fn an_agent_in_wsl_is_followed_into_its_distribution() {
        for share in [UBUNTU, r"\\wsl$\Ubuntu"] {
            let process = format!(r"{share}\home\sam\app");
            assert_eq!(
                Place::for_hook(Some("/home/sam/app"), Path::new(&process), true),
                Some(wsl("Ubuntu", share, "/home/sam/app"))
            );
        }
        // A Windows drive seen from WSL is the hook's own folder.
        assert_eq!(
            Place::for_hook(Some("/mnt/c/code/app"), Path::new(r"C:\code\app"), true),
            Some(Place::Here(r"C:\code\app".into()))
        );
        assert_eq!(
            Place::for_hook(Some("/home/sam"), Path::new("relative"), true),
            None
        );
        assert_eq!(
            Place::for_hook(Some("/home/sam"), Path::new(r"\\server\share\x"), true),
            Some(Place::Here(r"\\server\share\x".into())),
            "another share is not a distribution"
        );
    }

    #[test]
    fn a_command_works_in_the_current_or_the_named_folder() {
        assert_eq!(
            Place::for_command(None, Path::new("/work/app"), false),
            Place::Here("/work/app".into())
        );
        assert_eq!(
            Place::for_command(Some(Path::new("sub")), Path::new("/work"), false),
            Place::Here(Path::new("/work").join("sub"))
        );
        let inside = format!(r"{UBUNTU}\home\sam\app");
        assert_eq!(
            Place::for_command(None, Path::new(&inside), true),
            wsl("Ubuntu", UBUNTU, "/home/sam/app")
        );
        assert_eq!(
            Place::for_command(Some(Path::new("/srv/other")), Path::new(&inside), true),
            wsl("Ubuntu", UBUNTU, "/srv/other")
        );
    }

    #[test]
    fn a_path_git_prints_in_wsl_is_read_through_the_share() {
        let place = wsl("Ubuntu", UBUNTU, "/home/sam/app");
        assert_eq!(
            place.host_path("/home/sam/app/.git"),
            PathBuf::from(r"\\wsl.localhost\Ubuntu\home\sam\app\.git")
        );
        assert_eq!(place.directory(), Path::new("/home/sam/app"));
    }

    #[test]
    fn git_in_wsl_gets_its_variables_through_env_and_no_shell() {
        let arguments = wsl_arguments("My Distro", &[("GIT_INDEX_FILE", "/r/index")]);
        assert_eq!(
            &arguments[..6],
            ["--distribution", "My Distro", "--cd", "/", "--exec", "env"]
        );
        assert!(arguments.windows(2).any(|pair| pair == ["-u", "GIT_DIR"]));
        assert_eq!(
            &arguments[arguments.len() - 2..],
            ["GIT_INDEX_FILE=/r/index", "git"]
        );
    }
}
