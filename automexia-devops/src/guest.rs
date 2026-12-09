//! Bounded provider discovery inside an integrated WSL guest.
//!
//! The decisions are the same ones native discovery makes: they live once in
//! [`crate::providers`], over the small [`ProviderFs`] seam. This module only
//! knows where a guest keeps its configuration, so the exact rules run in
//! ordinary Linux tests and benchmarks while only [`WslFiles`] (Windows) knows
//! how a guest path is reached. Production reads happen exclusively inside the
//! application's deadline-bound, killable prompt helper (see `prompt_helper`),
//! never on a renderer, input or shared discovery thread. Nothing here starts
//! WSL, a shell or a provider CLI, contacts a daemon or endpoint, or follows a
//! link.
//!
//! A guest result is the provider's selection *with the guest's files*: explicit
//! shell selectors the integration published (`AWS_PROFILE`, `TF_WORKSPACE`, ...)
//! keep their precedence over the files, exactly as for a native session, and
//! the native snapshot merges the result without overriding a different
//! explicit selection (see `attach_guest_providers`).

use automexia_extension_api::SessionFacts;

use crate::providers::{self, ProviderFs};
use crate::{kubernetes, CloudContext};

pub use crate::providers::FsEntry;

/// Upper bound for one guest configuration file. Matches the kubeconfig ceiling:
/// a Docker client file holding many registry credentials is still far smaller.
pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;

/// Longest selector value forwarded to the helper. A longer one is never
/// truncated (that would select the wrong profile); the provider scopes are
/// simply not requested for that session.
pub const MAX_SELECTOR_BYTES: usize = 512;

/// Public provider selectors the helper request carries besides `HOME` and
/// `KUBECONFIG`. They are names and workspaces, never credentials or endpoints.
pub const SELECTORS: &[&str] = &[
    "AWS_PROFILE",
    "AWS_DEFAULT_PROFILE",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AZURE_CLOUD_NAME",
    "CLOUDSDK_ACTIVE_CONFIG_NAME",
    "CLOUDSDK_CORE_PROJECT",
    "CLOUDSDK_COMPUTE_REGION",
    "TF_WORKSPACE",
];

/// Which guest providers one request asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scopes {
    pub docker: bool,
    pub clouds: bool,
    pub terraform: bool,
}

impl Scopes {
    pub fn any(self) -> bool {
        self.docker || self.clouds || self.terraform
    }
}

/// What a guest's files select for each provider.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Providers {
    pub docker: Option<String>,
    pub clouds: Vec<CloudContext>,
    pub terraform: Option<String>,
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
pub fn docker_context<F: ProviderFs<Path = String>>(
    files: &F,
    session: &SessionFacts,
) -> Option<String> {
    let home = kubernetes::guest_home(session)?;
    providers::docker_default(files, &format!("{home}/.docker"))
}

/// The AWS, Azure and GCP selections of the guest, in that order.
///
/// Conventional locations under the guest home: `.aws/config`, `.azure` and
/// `.config/gcloud`. Custom locations (`AWS_CONFIG_FILE`, `AZURE_CONFIG_DIR`,
/// `CLOUDSDK_CONFIG`) are not published by shell hooks and so are not visible.
/// Without a resolvable home only explicit selectors can select a provider.
pub fn cloud_contexts<F: ProviderFs<Path = String>>(
    files: &F,
    session: &SessionFacts,
) -> Vec<CloudContext> {
    let home = kubernetes::guest_home(session);
    let aws = home.as_ref().map(|home| format!("{home}/.aws/config"));
    let azure = home.as_ref().map(|home| format!("{home}/.azure"));
    let gcloud = home.as_ref().map(|home| format!("{home}/.config/gcloud"));
    [
        providers::aws_select(session, false, aws.as_ref(), files),
        providers::azure_select(session, false, azure.as_ref(), files),
        providers::gcp_select(session, false, gcloud, files),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The Terraform workspace of the session's working directory.
///
/// `TF_WORKSPACE` wins; otherwise the initialized `.terraform` data directory of
/// the working directory itself (never an ancestor) supplies it, so unrelated
/// directories show no Terraform tag.
pub fn terraform_workspace<F: ProviderFs<Path = String>>(
    files: &F,
    session: &SessionFacts,
) -> Option<String> {
    let cwd = session.cwd.as_ref()?.to_str()?;
    let data_dir = cwd
        .starts_with('/')
        .then(|| format!("{}/.terraform", cwd.trim_end_matches('/')));
    providers::terraform_select(session, false, data_dir, files)
}

/// Every provider selection the requested scopes ask for.
pub fn providers_from<F: ProviderFs<Path = String>>(
    files: &F,
    session: &SessionFacts,
    scopes: Scopes,
) -> Providers {
    Providers {
        docker: scopes
            .docker
            .then(|| docker_context(files, session))
            .flatten(),
        clouds: if scopes.clouds {
            cloud_contexts(files, session)
        } else {
            Vec::new()
        },
        terraform: scopes
            .terraform
            .then(|| terraform_workspace(files, session))
            .flatten(),
    }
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
impl ProviderFs for WslFiles<'_> {
    type Path = String;

    const MAX_BYTES: usize = MAX_CONFIG_BYTES;

    fn join(&self, base: &String, child: &str) -> String {
        format!("{}/{child}", base.trim_end_matches('/'))
    }

    fn entry(&self, absolute: &String) -> FsEntry {
        let Some(path) = kubernetes::wsl_path(self.distro, absolute) else {
            return FsEntry::Rejected;
        };
        match kubernetes::wsl_guest_entry(&path) {
            kubernetes::LocalEntry::Missing => FsEntry::Missing,
            kubernetes::LocalEntry::Present(metadata) if metadata.is_file() => {
                FsEntry::File
            }
            kubernetes::LocalEntry::Present(metadata) if metadata.is_dir() => {
                FsEntry::Directory
            }
            _ => FsEntry::Rejected,
        }
    }

    fn read(&self, absolute: &String) -> Option<String> {
        kubernetes::read_wsl_guest_text(
            &kubernetes::wsl_path(self.distro, absolute)?,
            Self::MAX_BYTES,
        )
    }
}

/// The file-derived provider defaults of one validated integrated WSL session.
///
/// Never call on a renderer or shared discovery thread: guest filesystem access
/// belongs to the existing deadline-bound application helper.
#[cfg(windows)]
pub fn from_wsl_session(session: &SessionFacts, scopes: Scopes) -> Providers {
    if !kubernetes::is_wsl_session(session) {
        return Providers::default();
    }
    let Some(distro) = session.distro.as_deref() else {
        return Providers::default();
    };
    providers_from(&WslFiles::new(distro), session, scopes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        entries: BTreeMap<String, (FsEntry, Option<String>)>,
        entry_calls: Cell<usize>,
        read_calls: Cell<usize>,
    }

    impl Fake {
        fn with(mut self, path: &str, entry: FsEntry, text: Option<&str>) -> Self {
            self.entries
                .insert(path.to_owned(), (entry, text.map(str::to_owned)));
            self
        }

        fn dir(self, path: &str) -> Self {
            self.with(path, FsEntry::Directory, None)
        }

        fn file(self, path: &str, text: &str) -> Self {
            self.with(path, FsEntry::File, Some(text))
        }
    }

    impl Fake {
        /// Like the real filesystem, a link anywhere above an entry rejects it.
        fn classify(&self, absolute: &str) -> FsEntry {
            let mut prefix = String::new();
            for part in absolute.split('/').filter(|part| !part.is_empty()) {
                prefix.push('/');
                prefix.push_str(part);
                if prefix != absolute
                    && matches!(self.entries.get(&prefix), Some((FsEntry::Rejected, _)))
                {
                    return FsEntry::Rejected;
                }
            }
            self.entries
                .get(absolute)
                .map_or(FsEntry::Missing, |(entry, _)| *entry)
        }
    }

    impl ProviderFs for Fake {
        type Path = String;

        const MAX_BYTES: usize = MAX_CONFIG_BYTES;

        fn join(&self, base: &String, child: &str) -> String {
            format!("{base}/{child}")
        }

        fn entry(&self, absolute: &String) -> FsEntry {
            self.entry_calls.set(self.entry_calls.get() + 1);
            self.classify(absolute)
        }

        fn read(&self, absolute: &String) -> Option<String> {
            self.read_calls.set(self.read_calls.get() + 1);
            if self.classify(absolute) != FsEntry::File {
                return None;
            }
            let text = self.entries.get(absolute.as_str())?.1.clone()?;
            (text.len() <= Self::MAX_BYTES).then_some(text)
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
            .with(ROOT, FsEntry::Rejected, None)
            .file(CONFIG, r#"{"currentContext":"through-a-link"}"#);
        assert_eq!(docker_context(&linked_directory, &home_session()), None);

        // A linked config cannot be read, but the real directory still proves
        // a configured client exactly as it does natively.
        let linked_file = Fake::default().dir(ROOT).with(
            CONFIG,
            FsEntry::Rejected,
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

    const HOME: &str = "/home/fixture";

    fn labels(clouds: &[CloudContext]) -> Vec<(&'static str, String, String)> {
        clouds
            .iter()
            .map(|cloud| (cloud.provider, cloud.profile.clone(), cloud.region.clone()))
            .collect()
    }

    fn all() -> Scopes {
        Scopes {
            docker: true,
            clouds: true,
            terraform: true,
        }
    }

    #[test]
    fn aws_default_profile_and_region_come_from_the_guest_config() {
        let files = Fake::default().dir("/home/fixture/.aws").file(
            "/home/fixture/.aws/config",
            "[default]\nregion = eu-west-1\n\n[profile prod]\nregion = us-east-2\n",
        );
        assert_eq!(
            labels(&cloud_contexts(&files, &home_session())),
            [("AWS", "default".to_owned(), "eu-west-1".to_owned())]
        );
        let selected =
            session(&[("HOME", HOME), ("AWS_PROFILE", "prod")], Some("fixture"));
        assert_eq!(
            labels(&cloud_contexts(&files, &selected)),
            [("AWS", "prod".to_owned(), "us-east-2".to_owned())]
        );
        let region = session(
            &[
                ("HOME", HOME),
                ("AWS_PROFILE", "prod"),
                ("AWS_REGION", "ap-south-1"),
            ],
            Some("fixture"),
        );
        assert_eq!(
            labels(&cloud_contexts(&files, &region)),
            [("AWS", "prod".to_owned(), "ap-south-1".to_owned())]
        );
    }

    #[test]
    fn aws_needs_a_config_file_or_an_explicit_profile() {
        let files = Fake::default().dir("/home/fixture/.aws");
        assert!(cloud_contexts(&files, &home_session()).is_empty());
        // A linked config is never read or trusted.
        let linked = Fake::default().with(
            "/home/fixture/.aws/config",
            FsEntry::Rejected,
            Some("[default]\nregion = eu-west-1\n"),
        );
        assert!(cloud_contexts(&linked, &home_session()).is_empty());
        let config = "/home/fixture/.aws/config".to_owned();
        let before = linked.read_calls.get();
        assert!(
            providers::aws_select(&home_session(), false, Some(&config), &linked)
                .is_none()
        );
        assert_eq!(
            linked.read_calls.get(),
            before,
            "a rejected entry is never read"
        );
        // An explicit profile is enough even without any file.
        let explicit = session(&[("HOME", HOME), ("AWS_PROFILE", "dev")], None);
        assert_eq!(
            labels(&cloud_contexts(&Fake::default(), &explicit)),
            [("AWS", "dev".to_owned(), String::new())]
        );
    }

    #[test]
    fn azure_default_subscription_comes_from_the_guest_profile() {
        let profile = "\u{feff}{\"subscriptions\":[\
            {\"id\":\"1\",\"name\":\"other\",\"isDefault\":false,\"environmentName\":\"AzureCloud\"},\
            {\"id\":\"2\",\"name\":\"fixture-sub\",\"isDefault\":true,\"environmentName\":\"AzureCloud\"}]}";
        let files = Fake::default()
            .dir("/home/fixture/.azure")
            .file("/home/fixture/.azure/azureProfile.json", profile);
        assert_eq!(
            labels(&cloud_contexts(&files, &home_session())),
            [("Azure", "fixture-sub".to_owned(), String::new())]
        );
        // The active cloud comes from the CLI configuration and must match.
        let gov = files.file(
            "/home/fixture/.azure/config",
            "[cloud]\nname = AzureUSGovernment\n",
        );
        assert!(cloud_contexts(&gov, &home_session()).is_empty());
    }

    #[test]
    fn gcp_active_configuration_supplies_project_and_region() {
        let files = Fake::default()
            .dir("/home/fixture/.config/gcloud")
            .file("/home/fixture/.config/gcloud/active_config", "staging\n")
            .file(
                "/home/fixture/.config/gcloud/configurations/config_staging",
                "[core]\nproject = fixture-project\n[compute]\nregion = europe-west1\n",
            );
        assert_eq!(
            labels(&cloud_contexts(&files, &home_session())),
            [(
                "GCP",
                "fixture-project".to_owned(),
                "europe-west1".to_owned()
            )]
        );
        // A property override beats the file, like the gcloud CLI.
        let overridden = session(
            &[("HOME", HOME), ("CLOUDSDK_CORE_PROJECT", "explicit")],
            Some("fixture"),
        );
        assert_eq!(
            labels(&cloud_contexts(&files, &overridden)),
            [("GCP", "explicit".to_owned(), "europe-west1".to_owned())]
        );
    }

    #[test]
    fn gcp_without_files_needs_an_explicit_project_and_never_invents_one() {
        assert!(cloud_contexts(&Fake::default(), &home_session()).is_empty());
        let explicit = session(
            &[("HOME", HOME), ("CLOUDSDK_CORE_PROJECT", "explicit")],
            Some("fixture"),
        );
        assert_eq!(
            labels(&cloud_contexts(&Fake::default(), &explicit)),
            [("GCP", "explicit".to_owned(), String::new())]
        );
        // A named configuration that does not exist selects nothing.
        let missing = session(
            &[("HOME", HOME), ("CLOUDSDK_ACTIVE_CONFIG_NAME", "gone")],
            Some("fixture"),
        );
        assert!(cloud_contexts(&Fake::default(), &missing).is_empty());
        // Without a home, the explicit project alone still selects GCP.
        let no_home = session(&[("CLOUDSDK_CORE_PROJECT", "explicit")], None);
        assert_eq!(
            labels(&cloud_contexts(&Fake::default(), &no_home)),
            [("GCP", "explicit".to_owned(), String::new())]
        );
    }

    #[test]
    fn clouds_keep_a_stable_provider_order() {
        let files = Fake::default()
            .file("/home/fixture/.config/gcloud/active_config", "default")
            .file(
                "/home/fixture/.config/gcloud/configurations/config_default",
                "[core]\nproject = g\n",
            )
            .file(
                "/home/fixture/.azure/azureProfile.json",
                r#"{"subscriptions":[{"name":"a","isDefault":true,"environmentName":"AzureCloud"}]}"#,
            )
            .file("/home/fixture/.aws/config", "[default]\nregion = r\n");
        let providers: Vec<_> = cloud_contexts(&files, &home_session())
            .iter()
            .map(|cloud| cloud.provider)
            .collect();
        assert_eq!(providers, ["AWS", "Azure", "GCP"]);
    }

    #[test]
    fn terraform_workspace_comes_from_the_working_directory_data_dir() {
        let files = Fake::default()
            .dir("/work/.terraform")
            .file("/work/.terraform/environment", "staging\n");
        assert_eq!(
            terraform_workspace(&files, &home_session()).as_deref(),
            Some("staging")
        );
        let initialized = Fake::default().dir("/work/.terraform");
        assert_eq!(
            terraform_workspace(&initialized, &home_session()).as_deref(),
            Some("default")
        );
        // Only the working directory itself counts; no ancestor search, and an
        // uninitialized directory has no Terraform tag at all.
        let ancestor = Fake::default().dir("/.terraform");
        assert_eq!(terraform_workspace(&ancestor, &home_session()), None);
        assert_eq!(terraform_workspace(&Fake::default(), &home_session()), None);
        // TF_WORKSPACE wins over the file, and an invalid name selects nothing.
        let explicit = session(&[("TF_WORKSPACE", "chosen")], None);
        assert_eq!(
            terraform_workspace(&files, &explicit).as_deref(),
            Some("chosen")
        );
        let invalid = session(&[("TF_WORKSPACE", "bad/name")], None);
        assert_eq!(terraform_workspace(&files, &invalid), None);
    }

    #[test]
    fn terraform_requires_a_safe_absolute_guest_working_directory() {
        let files = Fake::default()
            .dir("/.terraform")
            .file("/.terraform/environment", "root-ws")
            .dir("/work/.terraform")
            .file("/work/.terraform/environment", "w");
        for (cwd, expected) in [
            ("/", Some("root-ws")),
            ("/work/", Some("w")),
            ("relative/dir", None),
            ("", None),
        ] {
            let mut facts = home_session();
            facts.cwd = Some(cwd.into());
            assert_eq!(
                terraform_workspace(&files, &facts).as_deref(),
                expected,
                "{cwd:?}"
            );
        }
        let mut facts = home_session();
        facts.cwd = None;
        assert_eq!(terraform_workspace(&files, &facts), None);
    }

    #[test]
    fn unrequested_scopes_read_nothing() {
        let files = Fake::default().dir(ROOT).dir("/work/.terraform");
        let none = providers_from(&files, &home_session(), Scopes::default());
        assert_eq!(none, Providers::default());
        assert_eq!((files.entry_calls.get(), files.read_calls.get()), (0, 0));

        let docker = providers_from(
            &files,
            &home_session(),
            Scopes {
                docker: true,
                ..Scopes::default()
            },
        );
        assert_eq!(docker.docker.as_deref(), Some("default"));
        assert!(docker.clouds.is_empty() && docker.terraform.is_none());
        assert!(!Scopes::default().any() && all().any());
    }

    #[test]
    fn a_fully_configured_guest_stays_within_a_small_io_budget() {
        let files = Fake::default()
            .dir(ROOT)
            .file(CONFIG, r#"{"currentContext":"colima"}"#)
            .file("/home/fixture/.aws/config", "[default]\nregion = r\n")
            .file(
                "/home/fixture/.azure/azureProfile.json",
                r#"{"subscriptions":[{"name":"a","isDefault":true,"environmentName":"AzureCloud"}]}"#,
            )
            .file("/home/fixture/.config/gcloud/active_config", "default")
            .file(
                "/home/fixture/.config/gcloud/configurations/config_default",
                "[core]\nproject = g\n",
            )
            .dir("/work/.terraform")
            .file("/work/.terraform/environment", "w");
        let result = providers_from(&files, &home_session(), all());
        assert_eq!(result.docker.as_deref(), Some("colima"));
        assert_eq!(result.clouds.len(), 3);
        assert_eq!(result.terraform.as_deref(), Some("w"));
        assert!(files.entry_calls.get() <= 6, "{}", files.entry_calls.get());
        assert!(files.read_calls.get() <= 8, "{}", files.read_calls.get());

        // A bare guest costs a handful of failed lookups and no reads at all.
        let bare = Fake::default();
        assert_eq!(
            providers_from(&bare, &home_session(), all()),
            Providers::default()
        );
        assert!(bare.entry_calls.get() <= 8, "{}", bare.entry_calls.get());
        assert!(bare.read_calls.get() <= 6, "{}", bare.read_calls.get());
    }

    #[test]
    fn selector_names_are_public_and_credential_free() {
        for name in SELECTORS {
            let upper = name.to_ascii_uppercase();
            assert_eq!(*name, upper);
            for secret in ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "HOST"] {
                assert!(!upper.contains(secret), "{name}");
            }
        }
        assert!(SELECTORS.len() <= 12);
    }
}
