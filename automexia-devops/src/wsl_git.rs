//! Passive Git projection for an integrated WSL guest.
//!
//! The walk is platform-neutral: it runs over the small
//! [`ProviderFs`](crate::providers::ProviderFs) seam in guest (POSIX) paths, so
//! the exact decisions run in ordinary Linux tests and benchmarks. Only
//! [`WslFiles`](crate::guest::WslFiles) (Windows) knows how a guest path is
//! reached, and it does that exclusively inside the application's killable,
//! deadline-bound helper, never on a renderer or shared discovery thread.
//!
//! A repository on a Windows drive (`/mnt/c/...`) is read at its host path;
//! everything else goes through the WSL redirector (see `guest::WslFiles`).
//! Worktree and submodule pointers written by Git for Windows (`gitdir:
//! C:/...`) resolve to the same drive path, so a repository shared between
//! Windows and WSL shows its branch from either side.
use crate::providers::{FsEntry, ProviderFs};

const MAX_GIT_BYTES: usize = 4096;
const MAX_ANCESTORS: usize = 64;

/// Resolve Git's worktree or submodule pointer to a guest path, without
/// permitting traversal above the guest's filesystem root.
///
/// `value` is the `gitdir:` target. POSIX paths are used as written (relative
/// ones against `base`, the directory holding the pointer); an absolute Windows
/// drive path maps to its `/mnt/<drive>` spelling. UNC, device and
/// drive-relative forms are refused.
fn git_directory(base: &str, pointer: &str) -> Option<String> {
    let value = pointer
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("gitdir: ")?;
    if value.is_empty()
        || value.len() > MAX_GIT_BYTES
        || value.chars().any(char::is_control)
    {
        return None;
    }
    let absolute = if let Some(mounted) = crate::guest::guest_path_of_drive(value) {
        mounted
    } else if value.starts_with("//") || value.contains(['\\', ':']) {
        return None;
    } else if value.starts_with('/') {
        value.to_owned()
    } else {
        format!("{base}/{value}")
    };
    let mut components = Vec::new();
    for part in absolute.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                components.pop()?;
            }
            _ => components.push(part),
        }
        if components.len() > 128 {
            return None;
        }
    }
    Some(format!("/{}", components.join("/")))
}

/// The Git label of the repository that contains `cwd`: the branch name, or the
/// abbreviated object name of a detached `HEAD`.
///
/// Looks for `.git` in `cwd` and then in each ancestor (at most
/// [`MAX_ANCESTORS`]), as Git does. A directory is the repository; a file is a
/// worktree or submodule pointer. `HEAD` and the pointer are read at most 4 KiB.
/// A link, an unreadable entry or a reftable repository (whose `HEAD` cannot name
/// a branch) yields no label rather than a wrong one. Nothing is executed and no
/// repository content other than `HEAD` is read.
pub fn head_label<F: ProviderFs<Path = String>>(files: &F, cwd: &str) -> Option<String> {
    if !cwd.starts_with('/') {
        return None;
    }
    // The empty string is the root, so every join below yields an absolute path.
    let mut cursor = cwd.trim_end_matches('/').to_owned();
    for _ in 0..MAX_ANCESTORS {
        let dot_git = files.join(&cursor, ".git");
        let directory = match files.entry(&dot_git) {
            FsEntry::Directory => dot_git,
            FsEntry::File => git_directory(
                &cursor,
                &files.read(&dot_git).filter(|text| bounded(text))?,
            )?,
            FsEntry::Missing => {
                cursor = cursor.rsplit_once('/')?.0.to_owned();
                continue;
            }
            FsEntry::Rejected => return None,
        };
        let head = files
            .read(&files.join(&directory, "HEAD"))
            .filter(|text| bounded(text))?;
        return crate::context::git_head_label(&head)
            .map(|label| crate::sanitize_label(&label))
            .filter(|label| !label.is_empty());
    }
    None
}

fn bounded(text: &str) -> bool {
    text.len() <= MAX_GIT_BYTES
}

/// Never call on a renderer or shared discovery thread: WSL filesystem access
/// belongs to the existing deadline-bound application helper.
#[cfg(windows)]
pub fn from_wsl_session(
    session: &automexia_extension_api::SessionFacts,
) -> Option<String> {
    if !crate::kubernetes::is_wsl_session(session) {
        return None;
    }
    let distro = session.distro.as_deref()?;
    let cwd = session.cwd.as_ref()?.to_str()?;
    head_label(&crate::guest::WslFiles::bounded(distro, MAX_GIT_BYTES), cwd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::MAX_CONFIG_BYTES;
    use std::cell::Cell;
    use std::collections::BTreeMap;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    /// An in-memory guest in which a link anywhere above an entry rejects it.
    #[derive(Default)]
    struct Guest {
        entries: BTreeMap<String, (FsEntry, Option<String>)>,
        entry_calls: Cell<usize>,
        read_calls: Cell<usize>,
    }

    impl Guest {
        fn dir(mut self, path: &str) -> Self {
            self.entries.insert(path.into(), (FsEntry::Directory, None));
            self
        }

        fn file(mut self, path: &str, text: &str) -> Self {
            self.entries
                .insert(path.into(), (FsEntry::File, Some(text.into())));
            self
        }

        fn link(mut self, path: &str) -> Self {
            self.entries.insert(path.into(), (FsEntry::Rejected, None));
            self
        }

        fn repo(self, root: &str, head: &str) -> Self {
            self.dir(&format!("{root}/.git"))
                .file(&format!("{root}/.git/HEAD"), head)
        }

        fn classify(&self, path: &str) -> FsEntry {
            let mut prefix = String::new();
            for part in path.split('/').filter(|part| !part.is_empty()) {
                prefix.push('/');
                prefix.push_str(part);
                if prefix != path
                    && matches!(self.entries.get(&prefix), Some((FsEntry::Rejected, _)))
                {
                    return FsEntry::Rejected;
                }
            }
            self.entries
                .get(path)
                .map_or(FsEntry::Missing, |(entry, _)| *entry)
        }
    }

    impl ProviderFs for Guest {
        type Path = String;

        const MAX_BYTES: usize = MAX_CONFIG_BYTES;

        fn join(&self, base: &String, child: &str) -> String {
            format!("{}/{child}", base.trim_end_matches('/'))
        }

        fn entry(&self, path: &String) -> FsEntry {
            self.entry_calls.set(self.entry_calls.get() + 1);
            self.classify(path)
        }

        fn read(&self, path: &String) -> Option<String> {
            self.read_calls.set(self.read_calls.get() + 1);
            if self.classify(path) != FsEntry::File {
                return None;
            }
            self.entries.get(path.as_str())?.1.clone()
        }
    }

    #[test]
    fn branch_of_the_repository_in_or_above_the_working_directory() {
        let files = Guest::default().repo("/home/dev/app", "ref: refs/heads/main\n");
        for cwd in [
            "/home/dev/app",
            "/home/dev/app/",
            "/home/dev/app/src/deep/er",
        ] {
            assert_eq!(head_label(&files, cwd).as_deref(), Some("main"), "{cwd}");
        }
        // A sibling, a parent and the root are not inside the repository.
        for cwd in ["/home/dev", "/home/dev/other", "/", "/tmp"] {
            assert_eq!(head_label(&files, cwd), None, "{cwd}");
        }
        // The nearest repository wins, as in Git.
        let nested = Guest::default()
            .repo("/work", "ref: refs/heads/outer\n")
            .repo("/work/inner", "ref: refs/heads/inner\n");
        assert_eq!(
            head_label(&nested, "/work/inner/src").as_deref(),
            Some("inner")
        );
        assert_eq!(head_label(&nested, "/work/src").as_deref(), Some("outer"));
    }

    #[test]
    fn repositories_on_windows_drives_are_ordinary_guest_paths() {
        let files = Guest::default().repo(
            "/mnt/c/workstation/automexia",
            "ref: refs/heads/feature/tags\n",
        );
        assert_eq!(
            head_label(&files, "/mnt/c/workstation/automexia").as_deref(),
            Some("feature/tags")
        );
        assert_eq!(
            head_label(&files, "/mnt/c/workstation/automexia/apps/x").as_deref(),
            Some("feature/tags")
        );
    }

    #[test]
    fn a_repository_at_the_filesystem_root_is_found() {
        let files = Guest::default().repo("", "ref: refs/heads/rooted\n");
        assert_eq!(head_label(&files, "/").as_deref(), Some("rooted"));
        assert_eq!(head_label(&files, "/etc").as_deref(), Some("rooted"));
    }

    #[test]
    fn detached_and_unnameable_heads() {
        for (head, expected) in [
            (format!("{SHA}\n"), Some("01234567")),
            ("ref: refs/tags/v1\n".to_owned(), None),
            // The reftable backend leaves this stub: it cannot name a branch.
            ("ref: refs/heads/.invalid\n".to_owned(), None),
            ("garbage".to_owned(), None),
            (String::new(), None),
            (
                format!("ref: refs/heads/{}", "x".repeat(MAX_GIT_BYTES)),
                None,
            ),
        ] {
            let files = Guest::default().repo("/r", &head);
            assert_eq!(
                head_label(&files, "/r").as_deref(),
                expected,
                "{:?}",
                head.chars().take(40).collect::<String>()
            );
        }
    }

    #[test]
    fn labels_are_sanitized_and_bounded() {
        let files = Guest::default().repo(
            "/r",
            &format!("ref: refs/heads/a\u{7}b\u{202e}c{}\n", "界".repeat(300)),
        );
        let label = head_label(&files, "/r").unwrap();
        assert!(label.starts_with("abc"));
        assert!(label.chars().count() <= 96);
        assert!(!label.chars().any(char::is_control));
        assert!(!label.contains('\u{202e}'));
    }

    #[test]
    fn links_and_missing_heads_never_yield_a_branch() {
        // A linked repository directory, and a link above the working directory.
        let linked = Guest::default()
            .link("/r/.git")
            .file("/r/.git/HEAD", "ref: refs/heads/through-a-link\n");
        assert_eq!(head_label(&linked, "/r"), None);
        let above = Guest::default()
            .link("/r")
            .repo("/r", "ref: refs/heads/through-a-link\n");
        assert_eq!(head_label(&above, "/r"), None);
        // A linked HEAD is not read, and a repository without HEAD has no label.
        let head_link = Guest::default().dir("/r/.git").link("/r/.git/HEAD");
        assert_eq!(head_label(&head_link, "/r"), None);
        assert_eq!(head_link.read_calls.get(), 1);
        assert_eq!(head_label(&Guest::default().dir("/r/.git"), "/r"), None);
    }

    #[test]
    fn worktree_and_submodule_pointers_resolve_to_their_git_directory() {
        for (pointer, git_dir) in [
            // Git for Linux writes absolute POSIX paths, Git for Windows drive paths.
            (
                "gitdir: /home/dev/main/.git/worktrees/feature\n",
                "/home/dev/main/.git/worktrees/feature",
            ),
            (
                "gitdir: ../main/.git/worktrees/feature\n",
                "/home/dev/main/.git/worktrees/feature",
            ),
            (
                "gitdir: C:/workstation/main/.git/worktrees/feature\n",
                "/mnt/c/workstation/main/.git/worktrees/feature",
            ),
            (
                "gitdir: D:\\src\\main\\.git\\worktrees\\feature\r\n",
                "/mnt/d/src/main/.git/worktrees/feature",
            ),
        ] {
            let files = Guest::default()
                .file("/home/dev/wt/.git", pointer)
                .file(&format!("{git_dir}/HEAD"), "ref: refs/heads/feature\n");
            assert_eq!(
                head_label(&files, "/home/dev/wt/src").as_deref(),
                Some("feature"),
                "{pointer:?}"
            );
        }
    }

    #[test]
    fn a_pointer_to_nowhere_or_somewhere_unsafe_has_no_label() {
        for pointer in [
            "gitdir: //remote/share/.git\n",
            "gitdir: \\\\remote\\share\\.git\n",
            "gitdir: \\\\?\\C:\\repo\\.git\n",
            "gitdir: C:repo\\.git\n",
            "gitdir: /tmp/a:b\n",
            "gitdir: ../../../../outside\n",
            "gitdir: /tmp/\nrepo\n",
            "gitdir: \n",
            "gitdir:/no-space\n",
            "not a pointer\n",
        ] {
            let files = Guest::default()
                .file("/w/.git", pointer)
                .file("/tmp/HEAD", "ref: refs/heads/wrong\n")
                .file("/outside/HEAD", "ref: refs/heads/wrong\n");
            assert_eq!(head_label(&files, "/w"), None, "{pointer:?}");
        }
        // An oversized pointer file is not interpreted.
        let files = Guest::default().file(
            "/w/.git",
            &format!("gitdir: /{}\n", "d".repeat(MAX_GIT_BYTES)),
        );
        assert_eq!(head_label(&files, "/w"), None);
    }

    #[test]
    fn pointer_resolution_is_pure_and_bounded() {
        assert_eq!(
            git_directory("/project/work", "gitdir: ../repo/.git/worktrees/work\n")
                .as_deref(),
            Some("/project/repo/.git/worktrees/work")
        );
        assert_eq!(
            git_directory("/project", "gitdir: /tmp/repo/.git/worktrees/space \n")
                .as_deref(),
            Some("/tmp/repo/.git/worktrees/space ")
        );
        assert_eq!(
            git_directory("/p", "gitdir: C:/Repo/.git/worktrees/x").as_deref(),
            Some("/mnt/c/Repo/.git/worktrees/x")
        );
        let deep = format!("gitdir: /{}", "d/".repeat(129));
        assert_eq!(git_directory("/p", &deep), None);
    }

    #[test]
    fn the_ancestor_walk_and_io_are_bounded() {
        // A working directory deeper than the ancestor limit with no repository:
        // the walk stops, so a pathological path cannot cost unbounded lookups.
        let deep = format!("/{}", "d/".repeat(200));
        let files = Guest::default();
        assert_eq!(head_label(&files, &deep), None);
        assert_eq!(files.entry_calls.get(), MAX_ANCESTORS);
        assert_eq!(files.read_calls.get(), 0);

        // A repository costs one lookup per level plus one HEAD read.
        let files = Guest::default().repo("/a", "ref: refs/heads/main\n");
        assert_eq!(head_label(&files, "/a/b/c").as_deref(), Some("main"));
        assert_eq!(files.entry_calls.get(), 3);
        assert_eq!(files.read_calls.get(), 1);

        // A relative or empty working directory is never searched.
        assert_eq!(head_label(&files, "relative"), None);
        assert_eq!(head_label(&files, ""), None);
        assert_eq!(files.entry_calls.get(), 3);
    }
}
