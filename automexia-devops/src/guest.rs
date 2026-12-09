//! Bounded provider discovery inside an integrated WSL guest.
//!
//! The selection logic here is platform-neutral: every filesystem access goes
//! through [`GuestFiles`], so the exact decisions run in ordinary Linux tests and
//! benchmarks while only [`WslFiles`] (Windows) knows how a guest path is reached.
//! Production reads happen exclusively inside the application's deadline-bound,
//! killable prompt helper (see `prompt_helper`), never on a renderer, input or
//! shared discovery thread. Nothing here starts WSL, a shell or a provider CLI,
//! contacts a daemon, or follows a link.
//!
//! A guest result only ever supplies the *file-derived default* for a provider.
//! Explicit shell selectors (`DOCKER_CONTEXT`, `DOCKER_HOST`) published by the
//! shell integration keep their precedence and are resolved by the native
//! snapshot code, exactly as for a native session.

use automexia_extension_api::SessionFacts;
use serde::Deserialize;

use crate::{kubernetes, sanitize_label};

/// Upper bound for one guest configuration file. Matches the kubeconfig ceiling:
/// a Docker client file holding many registry credentials is still far smaller.
pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;

/// What a guest path is, without following links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestEntry {
    Missing,
    File,
    Directory,
    /// A link, reparse point, device, foreign path or any unreadable entry.
    Rejected,
}

/// Read-only access to one guest's filesystem by absolute POSIX path.
pub trait GuestFiles {
    /// Classify `absolute` without following any link in any component.
    fn entry(&self, absolute: &str) -> GuestEntry;

    /// Read a regular file of at most `limit` bytes as UTF-8 text. `None` for a
    /// missing, rejected, oversized or non-text file.
    fn read(&self, absolute: &str, limit: usize) -> Option<String>;
}

#[derive(Deserialize)]
struct DockerConfig {
    #[serde(default, rename = "currentContext")]
    current_context: Option<String>,
}

/// The Docker context the guest's client configuration selects.
///
/// Mirrors the native rules for `<home>/.docker`: a parseable `config.json`
/// yields its `currentContext` or `default`; an unparseable, unreadable or
/// absent file still counts as a configured client when the directory exists.
/// A guest without a Docker client directory has no Docker tag. At most two
/// entry checks and one bounded read are issued.
///
/// Only the file-derived default is resolved here. `DOCKER_CONTEXT` and
/// `DOCKER_HOST` are applied by the caller's native snapshot, and `DOCKER_CONFIG`
/// is not published by shell hooks (a custom client directory is therefore not
/// visible to this read).
pub fn docker_context<F: GuestFiles + ?Sized>(
    files: &F,
    session: &SessionFacts,
) -> Option<String> {
    let home = kubernetes::guest_home(session)?;
    let root = format!("{home}/.docker");
    let config = format!("{root}/config.json");
    if files.entry(&config) == GuestEntry::File {
        let parsed = files.read(&config, MAX_CONFIG_BYTES).and_then(|text| {
            serde_json::from_str::<DockerConfig>(
                text.strip_prefix('\u{feff}').unwrap_or(&text),
            )
            .ok()
        });
        if let Some(parsed) = parsed {
            let selected = parsed
                .current_context
                .map(|value| sanitize_label(&value))
                .filter(|value| !value.is_empty());
            return Some(selected.unwrap_or_else(|| "default".to_owned()));
        }
    }
    // A client directory is evidence of a configured client, not of a running
    // daemon. Do not probe sockets or Docker Desktop.
    (files.entry(&root) == GuestEntry::Directory).then(|| "default".to_owned())
}

/// A guest filesystem reached through the Windows 9P redirector.
#[cfg(windows)]
pub struct WslFiles<'a> {
    distro: &'a str,
}

#[cfg(windows)]
impl<'a> WslFiles<'a> {
    pub fn new(distro: &'a str) -> Self {
        Self { distro }
    }
}

#[cfg(windows)]
impl GuestFiles for WslFiles<'_> {
    fn entry(&self, absolute: &str) -> GuestEntry {
        let Some(path) = kubernetes::wsl_path(self.distro, absolute) else {
            return GuestEntry::Rejected;
        };
        match kubernetes::wsl_guest_entry(&path) {
            kubernetes::LocalEntry::Missing => GuestEntry::Missing,
            kubernetes::LocalEntry::Present(metadata) if metadata.is_file() => {
                GuestEntry::File
            }
            kubernetes::LocalEntry::Present(metadata) if metadata.is_dir() => {
                GuestEntry::Directory
            }
            _ => GuestEntry::Rejected,
        }
    }

    fn read(&self, absolute: &str, limit: usize) -> Option<String> {
        kubernetes::read_wsl_guest_text(
            &kubernetes::wsl_path(self.distro, absolute)?,
            limit,
        )
    }
}

/// Docker's file-derived default for one validated integrated WSL session.
///
/// Never call on a renderer or shared discovery thread: guest filesystem access
/// belongs to the existing deadline-bound application helper.
#[cfg(windows)]
pub fn docker_from_wsl_session(session: &SessionFacts) -> Option<String> {
    if !kubernetes::is_wsl_session(session) {
        return None;
    }
    let distro = session.distro.as_deref()?;
    docker_context(&WslFiles::new(distro), session)
        .map(|value| sanitize_label(&value))
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        entries: BTreeMap<String, (GuestEntry, Option<String>)>,
        entry_calls: Cell<usize>,
        read_calls: Cell<usize>,
    }

    impl Fake {
        fn with(mut self, path: &str, entry: GuestEntry, text: Option<&str>) -> Self {
            self.entries
                .insert(path.to_owned(), (entry, text.map(str::to_owned)));
            self
        }

        fn dir(self, path: &str) -> Self {
            self.with(path, GuestEntry::Directory, None)
        }

        fn file(self, path: &str, text: &str) -> Self {
            self.with(path, GuestEntry::File, Some(text))
        }
    }

    impl Fake {
        /// Like the real filesystem, a link anywhere above an entry rejects it.
        fn classify(&self, absolute: &str) -> GuestEntry {
            let mut prefix = String::new();
            for part in absolute.split('/').filter(|part| !part.is_empty()) {
                prefix.push('/');
                prefix.push_str(part);
                if prefix != absolute
                    && matches!(
                        self.entries.get(&prefix),
                        Some((GuestEntry::Rejected, _))
                    )
                {
                    return GuestEntry::Rejected;
                }
            }
            self.entries
                .get(absolute)
                .map_or(GuestEntry::Missing, |(entry, _)| *entry)
        }
    }

    impl GuestFiles for Fake {
        fn entry(&self, absolute: &str) -> GuestEntry {
            self.entry_calls.set(self.entry_calls.get() + 1);
            self.classify(absolute)
        }

        fn read(&self, absolute: &str, limit: usize) -> Option<String> {
            self.read_calls.set(self.read_calls.get() + 1);
            if self.classify(absolute) != GuestEntry::File {
                return None;
            }
            let text = self.entries.get(absolute)?.1.clone()?;
            (text.len() <= limit).then_some(text)
        }
    }

    fn session(environment: &[(&str, &str)], user: Option<&str>) -> SessionFacts {
        SessionFacts {
            session_id: 7,
            cwd: Some("/work".into()),
            title: String::new(),
            distro: Some("Fixture-Distro".into()),
            os_name: None,
            os_version: None,
            shell_name: Some("bash".into()),
            shell_user: user.map(str::to_owned),
            shell_path: None,
            environment: environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            shell_integration: true,
            shell_pid: 1,
        }
    }

    fn home_session() -> SessionFacts {
        session(&[("HOME", "/home/fixture")], Some("fixture"))
    }

    const CONFIG: &str = "/home/fixture/.docker/config.json";
    const ROOT: &str = "/home/fixture/.docker";

    #[test]
    fn current_context_names_the_selection() {
        let files = Fake::default()
            .dir(ROOT)
            .file(CONFIG, r#"{"auths":{},"currentContext":"desktop-linux"}"#);
        assert_eq!(
            docker_context(&files, &home_session()).as_deref(),
            Some("desktop-linux")
        );
    }

    #[test]
    fn a_client_without_a_selection_uses_the_default_context() {
        for text in [
            r#"{"credsStore":"desktop.exe"}"#,
            r#"{"currentContext":""}"#,
            r#"{"currentContext":"   "}"#,
            r#"{"currentContext":null}"#,
            r#"{"currentContext":42}"#,
            "{}",
        ] {
            let files = Fake::default().dir(ROOT).file(CONFIG, text);
            assert_eq!(
                docker_context(&files, &home_session()).as_deref(),
                Some("default"),
                "{text}"
            );
        }
    }

    #[test]
    fn malformed_unreadable_or_oversized_config_still_counts_the_client_directory() {
        let oversized = format!(
            r#"{{"currentContext":"hidden","pad":"{}"}}"#,
            "x".repeat(MAX_CONFIG_BYTES)
        );
        for text in ["", "not json", "[", &oversized] {
            let files = Fake::default().dir(ROOT).file(CONFIG, text);
            assert_eq!(
                docker_context(&files, &home_session()).as_deref(),
                Some("default"),
                "oversized and malformed files never reveal a context"
            );
        }
    }

    #[test]
    fn client_directory_alone_selects_the_default_context() {
        let files = Fake::default().dir(ROOT);
        assert_eq!(
            docker_context(&files, &home_session()).as_deref(),
            Some("default")
        );
    }

    #[test]
    fn a_guest_without_a_docker_client_has_no_tag() {
        let files = Fake::default().dir("/home/fixture");
        assert_eq!(docker_context(&files, &home_session()), None);
        // A regular file where the client directory belongs is not a client.
        let files = Fake::default().file(ROOT, "");
        assert_eq!(docker_context(&files, &home_session()), None);
    }

    #[test]
    fn linked_entries_are_never_followed_or_trusted() {
        let linked_directory = Fake::default()
            .with(ROOT, GuestEntry::Rejected, None)
            .file(CONFIG, r#"{"currentContext":"through-a-link"}"#);
        assert_eq!(docker_context(&linked_directory, &home_session()), None);

        // A linked config cannot be read, but the real directory still proves
        // a configured client exactly as it does natively.
        let linked_file = Fake::default().dir(ROOT).with(
            CONFIG,
            GuestEntry::Rejected,
            Some(r#"{"currentContext":"through-a-link"}"#),
        );
        assert_eq!(
            docker_context(&linked_file, &home_session()).as_deref(),
            Some("default")
        );
        assert_eq!(
            linked_file.read_calls.get(),
            0,
            "a rejected entry is never read"
        );
    }

    #[test]
    fn labels_are_sanitized_and_bounded() {
        let long = "界".repeat(500);
        let files = Fake::default().dir(ROOT).file(
            CONFIG,
            &format!(r#"{{"currentContext":"a\u0007b\u202ec{long}"}}"#),
        );
        let label = docker_context(&files, &home_session()).unwrap();
        assert!(label.starts_with("abc"));
        assert!(label.chars().count() <= 96);
        assert!(!label.chars().any(char::is_control));
        assert!(!label.contains('\u{202e}'));
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_the_selection() {
        let files = Fake::default()
            .dir(ROOT)
            .file(CONFIG, "\u{feff}{\"currentContext\":\"colima\"}");
        assert_eq!(
            docker_context(&files, &home_session()).as_deref(),
            Some("colima")
        );
    }

    #[test]
    fn home_comes_only_from_the_guest_session() {
        // An exported HOME is authoritative and is not mixed with the user name.
        let files = Fake::default().dir("/srv/home/.docker");
        assert_eq!(
            docker_context(&files, &session(&[("HOME", "/srv/home/")], Some("other")))
                .as_deref(),
            Some("default")
        );
        // Explicitly cleared or relative HOME never guesses a conventional path.
        let files = Fake::default().dir("/home/fixture/.docker");
        for home in ["", "relative/home", "~"] {
            assert_eq!(
                docker_context(&files, &session(&[("HOME", home)], Some("fixture"))),
                None,
                "{home:?}"
            );
        }
        // Older hooks that publish no HOME use the validated conventional layout.
        assert_eq!(
            docker_context(&files, &session(&[], Some("fixture"))).as_deref(),
            Some("default")
        );
        let files = Fake::default().dir("/root/.docker");
        assert_eq!(
            docker_context(&files, &session(&[], Some("root"))).as_deref(),
            Some("default")
        );
        for user in [None, Some(""), Some(".."), Some("a/b"), Some("a b")] {
            assert_eq!(
                docker_context(&files, &session(&[], user)),
                None,
                "{user:?}"
            );
        }
    }

    #[test]
    fn io_is_bounded_to_two_entries_and_one_read() {
        let files = Fake::default().dir(ROOT).file(CONFIG, "not json");
        docker_context(&files, &home_session());
        assert!(files.entry_calls.get() <= 2);
        assert!(files.read_calls.get() <= 1);
        let missing = Fake::default();
        docker_context(&missing, &home_session());
        assert!(missing.entry_calls.get() <= 2);
        assert_eq!(missing.read_calls.get(), 0);
    }
}
