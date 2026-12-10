//! First-party, local-only DevOps context discovery.
//!
//! Providers inspect bounded local configuration and shell metadata. They have
//! no network-client dependency and return versioned generic contributions.
mod context;
#[cfg(not(target_arch = "wasm32"))]
pub mod guest;
pub mod kubernetes;
mod locations;
mod model;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod prompt_helper;
#[cfg(not(target_arch = "wasm32"))]
pub mod providers;
#[cfg(not(target_arch = "wasm32"))]
pub mod wsl_git;

use automexia_extension_api::{
    compact_label, compact_middle, join_label_parts, Capability, ContextContribution,
    ContractError, DetailsAction, ExtensionId, ExtensionManifest, Freshness, IconKind,
    SegmentRole, SessionFacts, SessionId, StatusSegment,
};

pub use context::sanitize_label;
#[cfg(not(target_arch = "wasm32"))]
pub use context::{attach_guest_providers, attach_kubernetes_context};
pub use locations::{sync_location_hints, SHELL_SELECTOR_HINTS};
pub use model::{CloudContext, DevOpsSnapshot, KubernetesContext, WslContext};

pub const ID: &str = "automexia.devops";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Automexia DevOps",
    description: "Native local DevOps context discovery.",
    version: VERSION,
    default_enabled: true,
    capabilities: &[Capability::FilesystemRead, Capability::EnvironmentRead],
};

pub trait ContextProvider {
    fn detect(&self, session: &SessionFacts) -> DevOpsSnapshot;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalContextProvider;

impl ContextProvider for LocalContextProvider {
    fn detect(&self, session: &SessionFacts) -> DevOpsSnapshot {
        context::detect(session)
    }
}

pub fn detect(session: &SessionFacts) -> DevOpsSnapshot {
    LocalContextProvider.detect(session)
}

/// The caller's admitted scope chooses whether Git may be read during full discovery.
pub fn detect_with_git(session: &SessionFacts, include_git: bool) -> DevOpsSnapshot {
    context::detect_with_git(session, include_git)
}

/// Restricted local-read scope for the independent Git branch feature.
pub fn detect_git_only(session: &SessionFacts) -> DevOpsSnapshot {
    context::detect_git_only(session)
}

/// The text of the Docker information tag for a configured context.
///
/// The `default` context (and a blank or `docker` one) reads as plain `docker`;
/// any other context shows its name, shortened to `max_chars`. Local and remote
/// sessions share this so the same Docker client never shows two spellings.
pub fn docker_tag_label(context: &str, max_chars: usize) -> String {
    let context = context.trim();
    if context.is_empty()
        || context.eq_ignore_ascii_case("default")
        || context.eq_ignore_ascii_case("docker")
    {
        "docker".to_owned()
    } else {
        compact_label(context, max_chars)
    }
}

const MAX_GIT_CHARS: usize = 24;

/// Marks a branch whose working tree has uncommitted changes.
pub const GIT_CHANGES_MARK: &str = "*";

/// The visible text and the accessible name of the Git branch tag.
///
/// `dirty` is `None` unless the user asked for the changes marker and the check
/// completed, in which case the tag is the plain branch. A dirty tree appends
/// [`GIT_CHANGES_MARK`] without shortening the branch below its usual bound,
/// and the accessible name always says what the marker means, including that a
/// checked tree is clean, so the tag never relies on a symbol alone.
pub fn git_tag_text(branch: &str, dirty: Option<bool>) -> (String, String) {
    let name = compact_middle(branch, MAX_GIT_CHARS);
    match dirty {
        None => (name.clone(), format!("Git branch {name}")),
        Some(false) => (
            name.clone(),
            format!("Git branch {name}, no uncommitted changes"),
        ),
        Some(true) => (
            format!("{name}{GIT_CHANGES_MARK}"),
            format!("Git branch {name}, uncommitted changes"),
        ),
    }
}

/// Longest single part of a cloud or Kubernetes tag label.
///
/// Each part is bounded on its own so a long account or context name cannot
/// crowd out the region or namespace beside it.
pub const TAG_LABEL_PART_CHARS: usize = 22;

/// The text of a cloud information tag: the account, then the region.
///
/// Both parts stay in the label (see [`join_label_parts`]) so the information
/// bar's recipe can show either or both. A provider's `default` account name
/// means nothing is selected and adds width without information, so it is left
/// out whenever a region is available to show. Local and remote sessions share
/// this so the same cloud context never reads two ways. Returns an empty string
/// when there is nothing to show.
pub fn cloud_tag_label(account: &str, region: &str) -> String {
    let account = sanitize_label(account);
    let region = sanitize_label(region);
    let account = if account.eq_ignore_ascii_case("default") && !region.is_empty() {
        ""
    } else {
        account.as_str()
    };
    join_label_parts(&[account, &region], TAG_LABEL_PART_CHARS)
}

/// The text of a Kubernetes information tag: the context, then the namespace.
///
/// The context is shortened in the middle, keeping both ends readable, and
/// both parts are bounded independently. Local and remote sessions share this.
/// Returns an empty string when there is nothing to show.
pub fn kubernetes_tag_label(context: &str, namespace: &str) -> String {
    let context = compact_middle(&sanitize_label(context), TAG_LABEL_PART_CHARS);
    join_label_parts(
        &[&context, &sanitize_label(namespace)],
        TAG_LABEL_PART_CHARS,
    )
}

pub fn contribution(
    snapshot: &DevOpsSnapshot,
    session: &SessionFacts,
    capsule_revision: u64,
    source_revision: u64,
    observed_at_ms: u64,
    freshness: Freshness,
) -> Result<ContextContribution, ContractError> {
    const MAX_CONTEXT_CHARS: usize = 22;
    const MAX_ENV_CHARS: usize = 16;

    let mut segments = Vec::new();
    let mut push = |id: &str,
                    label: String,
                    accessible: String,
                    role: SegmentRole,
                    icon: IconKind,
                    priority: u16,
                    segment_freshness: Freshness|
     -> Result<(), ContractError> {
        let action = DetailsAction::show(format!("devops.{id}"))?;
        segments.push(
            StatusSegment::new(
                id,
                label,
                accessible,
                role,
                icon,
                priority,
                segment_freshness,
            )?
            .observed_at(observed_at_ms)
            .with_details_action(action),
        );
        Ok(())
    };

    if snapshot.production {
        push(
            "production",
            "PRODUCTION".to_string(),
            "Production environment".to_string(),
            SegmentRole::Production,
            IconKind::Production,
            0,
            freshness,
        )?;
    }
    if let Some(wsl) = &snapshot.wsl {
        let label = if wsl.distro.eq_ignore_ascii_case("Ubuntu")
            || wsl.distro.starts_with("Ubuntu-")
        {
            "Ubuntu".to_string()
        } else {
            compact_label(&wsl.distro, 14)
        };
        push(
            "wsl",
            label.clone(),
            format!("WSL distribution {label}"),
            SegmentRole::UbuntuWsl,
            IconKind::Wsl,
            10,
            freshness,
        )?;
    }
    if let Some(branch) = &snapshot.git_branch {
        let (label, description) = git_tag_text(branch, snapshot.git_dirty);
        push(
            "git",
            label,
            description,
            SegmentRole::Git,
            IconKind::Git,
            20,
            freshness,
        )?;
    }
    if let Some(kubernetes) = &snapshot.kubernetes {
        // One badge with the context and namespace as two parts. The tag shows
        // the namespace unless the user chooses to show the context as well, and
        // the accessible name always carries both. The public projection also
        // accepts caller-constructed snapshots, so do not rely solely on
        // kubeconfig's parser to sanitize either field.
        let context = sanitize_label(&kubernetes.context);
        let namespace = if kubernetes.namespace.is_empty() {
            "default".to_owned()
        } else {
            sanitize_label(&kubernetes.namespace)
        };
        if !context.is_empty() && !namespace.is_empty() {
            let value = kubernetes_tag_label(&context, &namespace);
            // A kubeconfig read proves only the configured selection. It cannot
            // prove the namespace still exists in the cluster. Preserve failure
            // and in-flight states and the accessible explanation without
            // decorating the configured namespace displayed in the tag.
            let kubernetes_freshness = if freshness == Freshness::Current {
                Freshness::Stale
            } else {
                freshness
            };
            push(
                "kubernetes",
                value,
                format!(
                    "Configured Kubernetes context {context}, namespace {namespace}; cluster existence unverified"
                ),
                SegmentRole::Kubernetes,
                IconKind::Kubernetes,
                30,
                kubernetes_freshness,
            )?;
        }
    }
    for (index, cloud) in snapshot.clouds.iter().enumerate() {
        // Account first, then region. Both parts stay in the label so a tag
        // can show either or both; the information-bar recipe chooses which.
        let mut value = cloud_tag_label(&cloud.profile, &cloud.region);
        if value.is_empty() {
            value = cloud.provider.to_string();
        }
        let role = cloud_role(cloud.provider);
        let mut description = format!("{} cloud context", sanitize_label(cloud.provider));
        let profile = sanitize_label(&cloud.profile);
        let region = sanitize_label(&cloud.region);
        if !profile.is_empty() {
            description.push_str(&format!(", profile {profile}"));
        }
        if !region.is_empty() {
            description.push_str(&format!(", region {region}"));
        }
        push(
            &format!("cloud-{index}"),
            value.clone(),
            description,
            role,
            IconKind::Cloud,
            40 + u16::try_from(index).unwrap_or(9).min(9),
            freshness,
        )?;
    }
    if let Some(context) = &snapshot.docker {
        let value = docker_tag_label(context, MAX_CONTEXT_CHARS);
        push(
            "docker",
            value.clone(),
            format!("Docker context {value}"),
            SegmentRole::Docker,
            IconKind::Docker,
            60,
            freshness,
        )?;
    }
    if let Some(workspace) = &snapshot.terraform {
        let value = compact_label(workspace, MAX_CONTEXT_CHARS);
        push(
            "terraform",
            value.clone(),
            format!("Terraform workspace {value}"),
            SegmentRole::Terraform,
            IconKind::Terraform,
            70,
            freshness,
        )?;
    }
    if let Some(environment) = &snapshot.environment {
        let value = compact_label(environment, MAX_ENV_CHARS);
        push(
            "environment",
            value.clone(),
            format!("Environment {value}"),
            SegmentRole::Environment,
            IconKind::Environment,
            80,
            freshness,
        )?;
    }
    if let Some(user) = snapshot
        .user
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let value = compact_label(user, MAX_ENV_CHARS);
        push(
            "user",
            value.clone(),
            format!("User {value}"),
            SegmentRole::User,
            IconKind::User,
            90,
            freshness,
        )?;
    }

    Ok(ContextContribution::new(
        ExtensionId::new(ID)?,
        SessionId::new(session.session_id as u64),
        capsule_revision,
        source_revision,
        freshness,
        segments,
    )?
    .generated_at(observed_at_ms))
}

pub fn empty_contribution(session_id: usize) -> ContextContribution {
    ContextContribution::empty(
        ExtensionId::new(ID).expect("built-in extension id is valid"),
        SessionId::new(session_id as u64),
    )
}

pub fn cloud_role(provider: &str) -> SegmentRole {
    match provider.trim().to_ascii_lowercase().as_str() {
        "aws" | "amazon" | "amazon web services" => SegmentRole::Aws,
        "azure" | "microsoft azure" => SegmentRole::Azure,
        "gcp" | "google" | "google cloud" | "google cloud platform" => SegmentRole::Gcp,
        _ => SegmentRole::UnknownCloud,
    }
}

#[cfg(test)]
mod git_tag_tests {
    use super::*;

    #[test]
    fn an_unchecked_tree_shows_the_plain_branch() {
        assert_eq!(
            git_tag_text("main", None),
            ("main".to_string(), "Git branch main".to_string())
        );
    }

    #[test]
    fn a_clean_tree_adds_nothing_visible_but_says_so_to_assistive_technology() {
        assert_eq!(
            git_tag_text("main", Some(false)),
            (
                "main".to_string(),
                "Git branch main, no uncommitted changes".to_string()
            )
        );
    }

    #[test]
    fn a_dirty_tree_appends_the_mark_and_is_named_in_words() {
        let (label, description) = git_tag_text("main", Some(true));
        assert_eq!(label, format!("main{GIT_CHANGES_MARK}"));
        assert_eq!(description, "Git branch main, uncommitted changes");
        assert!(!description.contains(GIT_CHANGES_MARK));
    }

    #[test]
    fn a_long_branch_keeps_its_bound_and_the_mark_survives_shortening() {
        let branch = "feature/a-very-long-branch-name-that-needs-to-be-shortened";
        let (plain, _) = git_tag_text(branch, None);
        let (marked, description) = git_tag_text(branch, Some(true));
        assert_eq!(marked, format!("{plain}{GIT_CHANGES_MARK}"));
        assert!(plain.chars().count() <= 24, "{plain}");
        assert!(marked.ends_with(GIT_CHANGES_MARK));
        assert!(description.starts_with(&format!("Git branch {plain}")));
    }
}

#[cfg(test)]
mod projection_tests {

    #[test]
    fn cloud_tag_carries_account_and_region_and_drops_a_default_account() {
        assert_eq!(
            cloud_tag_label("prod", "eu-west-3"),
            "prod \u{b7} eu-west-3"
        );
        assert_eq!(cloud_tag_label("prod", ""), "prod");
        assert_eq!(cloud_tag_label("", "eu-west-3"), "eu-west-3");
        assert_eq!(cloud_tag_label("", ""), "");
        // `default` means nothing is selected: it only costs width beside a region.
        assert_eq!(cloud_tag_label("default", "eu-west-3"), "eu-west-3");
        assert_eq!(cloud_tag_label("DEFAULT", "eu-west-3"), "eu-west-3");
        // With no region there is nothing else to show, so it stays visible.
        assert_eq!(cloud_tag_label("default", ""), "default");
        // A look-alike is a real account name.
        assert_eq!(
            cloud_tag_label("default-prod", "eu-west-3"),
            "default-prod \u{b7} eu-west-3"
        );
    }

    #[test]
    fn cloud_tag_bounds_each_part_and_cannot_forge_a_separator() {
        let label = cloud_tag_label(&"a".repeat(500), &"r".repeat(500));
        assert_eq!(label.matches(LABEL_PART_SEPARATOR).count(), 1);
        assert!(first_label_part(&label).chars().count() <= TAG_LABEL_PART_CHARS);
        assert!(last_label_part(&label).chars().count() <= TAG_LABEL_PART_CHARS);
        let hostile = cloud_tag_label("evil \u{b7} forged\u{202e}", "real");
        assert_eq!(hostile, "evil forged \u{b7} real");
        assert_eq!(last_label_part(&hostile), "real");
    }

    #[test]
    fn kubernetes_tag_carries_context_and_namespace_with_each_bounded() {
        assert_eq!(
            kubernetes_tag_label("dev-cluster", "demo"),
            "dev-cluster \u{b7} demo"
        );
        assert_eq!(kubernetes_tag_label("dev-cluster", ""), "dev-cluster");
        assert_eq!(kubernetes_tag_label("", "demo"), "demo");
        let label = kubernetes_tag_label(&"c".repeat(500), &"n".repeat(500));
        assert!(first_label_part(&label).chars().count() <= TAG_LABEL_PART_CHARS);
        assert!(last_label_part(&label).chars().count() <= TAG_LABEL_PART_CHARS);
        assert_eq!(label.matches(LABEL_PART_SEPARATOR).count(), 1);
    }

    #[test]
    fn docker_tag_reads_the_same_for_every_spelling_of_the_default_context() {
        for context in [
            "default",
            "DEFAULT",
            " default ",
            "",
            "   ",
            "docker",
            "Docker",
        ] {
            assert_eq!(docker_tag_label(context, 22), "docker", "{context:?}");
        }
        assert_eq!(docker_tag_label("desktop-linux", 22), "desktop-linux");
        assert_eq!(docker_tag_label(" colima ", 22), "colima");
        assert!(docker_tag_label(&"x".repeat(60), 22).chars().count() <= 22);
    }
    use super::*;
    use automexia_extension_api::{
        first_label_part, last_label_part, LABEL_PART_SEPARATOR,
    };

    fn session() -> SessionFacts {
        SessionFacts {
            session_id: 44,
            cwd: None,
            title: "PowerShell".into(),
            distro: None,
            os_name: None,
            os_version: None,
            shell_name: Some("PowerShell".into()),
            shell_user: Some("alice".into()),
            shell_path: Some("pwsh.exe".into()),
            shell_integration: true,
            shell_pid: 10,
            environment: Default::default(),
        }
    }

    #[test]
    fn the_branch_tag_follows_the_changes_state_and_keeps_its_role() {
        let tag = |dirty| {
            let snapshot = DevOpsSnapshot {
                git_branch: Some("main".into()),
                git_dirty: dirty,
                ..DevOpsSnapshot::default()
            };
            let contribution =
                contribution(&snapshot, &session(), 1, 1, 0, Freshness::Current).unwrap();
            let git = contribution
                .segments
                .iter()
                .find(|segment| segment.role == SegmentRole::Git)
                .expect("a branch always has a tag");
            (
                git.label.as_str().to_string(),
                git.accessibility_label.as_str().to_string(),
            )
        };
        assert_eq!(tag(None), git_tag_text("main", None));
        assert_eq!(tag(Some(false)), git_tag_text("main", Some(false)));
        assert_eq!(tag(Some(true)), git_tag_text("main", Some(true)));
        assert_eq!(tag(Some(true)).0, "main*");
        // Without a branch there is nothing to mark, whatever the state says.
        let detached = DevOpsSnapshot {
            git_dirty: Some(true),
            ..DevOpsSnapshot::default()
        };
        let contribution =
            contribution(&detached, &session(), 1, 1, 0, Freshness::Current).unwrap();
        assert!(contribution
            .segments
            .iter()
            .all(|segment| segment.role != SegmentRole::Git));
    }

    #[test]
    fn provider_mapping_is_independent_and_generic() {
        assert_eq!(cloud_role("AWS"), SegmentRole::Aws);
        assert_eq!(cloud_role("azure"), SegmentRole::Azure);
        assert_eq!(cloud_role("Google Cloud"), SegmentRole::Gcp);
        assert_eq!(cloud_role("private-cloud"), SegmentRole::UnknownCloud);
    }

    #[test]
    fn snapshot_projects_all_provider_types_in_stable_priority_order() {
        let snapshot = DevOpsSnapshot {
            kubernetes: Some(KubernetesContext {
                context: "dev-cluster".into(),
                namespace: "demo".into(),
            }),
            docker: Some("default".into()),
            clouds: vec![CloudContext {
                provider: "aws",
                profile: "prod".into(),
                region: "eu-west-3".into(),
            }],
            terraform: Some("staging".into()),
            git_branch: Some("main".into()),
            user: Some("alice".into()),
            environment: Some("staging".into()),
            production: false,
            ..DevOpsSnapshot::default()
        };
        let contribution = contribution(
            &snapshot,
            &session(),
            2,
            7,
            1_700_000_000_000,
            Freshness::Current,
        )
        .unwrap();
        let roles = contribution
            .segments
            .iter()
            .map(|segment| segment.role)
            .collect::<Vec<_>>();
        assert_eq!(
            roles,
            vec![
                SegmentRole::Git,
                SegmentRole::Kubernetes,
                SegmentRole::Aws,
                SegmentRole::Docker,
                SegmentRole::Terraform,
                SegmentRole::Environment,
                SegmentRole::User,
            ]
        );
        let actual = contribution
            .segments
            .iter()
            .map(|segment| {
                (
                    segment.id.as_str(),
                    segment.label.as_str(),
                    segment.accessibility_label.as_str(),
                    segment.role,
                    segment.icon,
                    segment.priority,
                    segment.freshness,
                    segment.observed_at_ms,
                    segment
                        .details_action
                        .as_ref()
                        .map(|action| action.id.as_str()),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                (
                    "git",
                    "main",
                    "Git branch main",
                    SegmentRole::Git,
                    IconKind::Git,
                    20,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.git")
                ),
                (
                    "kubernetes",
                    "dev-cluster \u{b7} demo",
                    "Configured Kubernetes context dev-cluster, namespace demo; cluster existence unverified",
                    SegmentRole::Kubernetes,
                    IconKind::Kubernetes,
                    30,
                    Freshness::Stale,
                    1_700_000_000_000,
                    Some("devops.kubernetes")
                ),
                (
                    "cloud-0",
                    "prod \u{b7} eu-west-3",
                    "aws cloud context, profile prod, region eu-west-3",
                    SegmentRole::Aws,
                    IconKind::Cloud,
                    40,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.cloud-0")
                ),
                (
                    "docker",
                    "docker",
                    "Docker context docker",
                    SegmentRole::Docker,
                    IconKind::Docker,
                    60,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.docker")
                ),
                (
                    "terraform",
                    "staging",
                    "Terraform workspace staging",
                    SegmentRole::Terraform,
                    IconKind::Terraform,
                    70,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.terraform")
                ),
                (
                    "environment",
                    "staging",
                    "Environment staging",
                    SegmentRole::Environment,
                    IconKind::Environment,
                    80,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.environment")
                ),
                (
                    "user",
                    "alice",
                    "User alice",
                    SegmentRole::User,
                    IconKind::User,
                    90,
                    Freshness::Current,
                    1_700_000_000_000,
                    Some("devops.user")
                ),
            ]
        );
    }

    #[test]
    fn kubernetes_badge_bounds_and_sanitizes_accessible_context_from_any_snapshot() {
        let snapshot = DevOpsSnapshot {
            kubernetes: Some(KubernetesContext {
                context: format!("fixture\u{202e}{}", "x".repeat(5000)),
                namespace: "demo\n\u{2069}space".into(),
            }),
            ..DevOpsSnapshot::default()
        };
        let contribution =
            contribution(&snapshot, &session(), 2, 7, 1, Freshness::Current)
                .expect("malformed source labels must remain bounded at publication");
        let badge = contribution
            .segments
            .iter()
            .find(|segment| segment.role == SegmentRole::Kubernetes)
            .expect("sanitized namespace remains visible");
        // Both parts are present and bounded; the hostile context cannot forge a
        // separator, so the namespace is always the last part.
        let label = badge.label.as_str();
        assert_eq!(last_label_part(label), "demospace");
        assert!(first_label_part(label).starts_with("fixture"));
        assert!(first_label_part(label).chars().count() <= 22);
        assert_eq!(label.matches(LABEL_PART_SEPARATOR).count(), 1);
        assert!(badge
            .accessibility_label
            .as_str()
            .contains("context fixture"));
        assert!(badge.accessibility_label.as_str().len() < 512);
        assert!(!badge
            .accessibility_label
            .as_str()
            .chars()
            .any(|ch| ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')));
    }

    #[test]
    fn local_provider_manifest_has_no_network_or_clipboard_authority() {
        assert!(!MANIFEST.capabilities.contains(&Capability::Network));
        assert!(!MANIFEST.capabilities.contains(&Capability::Clipboard));
    }
}
