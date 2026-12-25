use super::api::ExtensionManifest;

#[cfg(not(target_arch = "wasm32"))]
pub mod agent_workspace;
pub mod aws;
pub mod azure;
#[cfg(not(target_arch = "wasm32"))]
pub mod chats;
#[cfg(not(target_arch = "wasm32"))]
pub mod connector;
pub mod devops;
pub mod gcp;
#[cfg(not(target_arch = "wasm32"))]
pub mod git_screen;
pub mod kubernetes;
pub mod openshift;
#[cfg(not(target_arch = "wasm32"))]
pub mod review;
pub mod teleport;

/// Trusted first-party catalog compiled into the application.
///
/// Keeping registration here prevents the marketplace UI/model from depending
/// on concrete extension implementations. A future package registry can replace
/// this static slice without changing renderer or terminal-engine contracts.
#[cfg(not(target_arch = "wasm32"))]
pub const MANIFESTS: &[ExtensionManifest] = &[
    aws::MANIFEST,
    azure::MANIFEST,
    gcp::MANIFEST,
    kubernetes::MANIFEST,
    openshift::MANIFEST,
    teleport::MANIFEST,
    devops::MANIFEST,
    agent_workspace::MANIFEST,
    git_screen::MANIFEST,
    review::MANIFEST,
    chats::MANIFEST,
    connector::MANIFEST,
];
#[cfg(target_arch = "wasm32")]
pub const MANIFESTS: &[ExtensionManifest] = &[];

/// Whether the person's configuration turns `manifest` on although they never
/// used its switch in the extension list. Only an extension that was enabled by
/// a setting before it had a switch answers `true`, so an existing
/// configuration keeps working and the list shows what is really running.
/// It may read the configuration, so call it from a worker, not a pane or the
/// renderer.
#[cfg(not(target_arch = "wasm32"))]
pub fn enabled_by_configuration(manifest: &ExtensionManifest) -> bool {
    manifest.id == agent_workspace::ID && agent_workspace::enabled_by_configuration()
}
#[cfg(target_arch = "wasm32")]
pub fn enabled_by_configuration(_manifest: &ExtensionManifest) -> bool {
    false
}

/// Tell the extension called `id` that its switch in the extension list just
/// changed, so panes created from now on follow it.
#[cfg(not(target_arch = "wasm32"))]
pub fn activation_changed(id: &str) {
    if id == agent_workspace::ID {
        agent_workspace::refresh();
    }
}
#[cfg(target_arch = "wasm32")]
pub fn activation_changed(_id: &str) {}

/// First-party extensions that offer a hosting point (pane environment or a
/// top-level command). The host validates and applies what they offer; see
/// [`super::extension_host`].
#[cfg(not(target_arch = "wasm32"))]
pub fn registrations() -> Vec<super::extension_host::Registration> {
    vec![
        agent_workspace::registration(),
        git_screen::registration(),
        review::registration(),
        chats::registration(),
        connector::registration(),
    ]
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn the_agent_workspace_is_listed_like_the_other_extensions_and_starts_off() {
        let manifest = MANIFESTS
            .iter()
            .find(|manifest| manifest.id == automexia_agent_workspace::ID)
            .expect("the agent workspace manifest is in the catalog");
        assert!(
            !manifest.default_enabled,
            "an extension is off until chosen"
        );
        assert_eq!(
            manifest.capabilities,
            &[
                automexia_extension_api::Capability::FilesystemRead,
                automexia_extension_api::Capability::ProcessSpawn,
            ]
        );
        assert_eq!(
            MANIFESTS
                .iter()
                .filter(|candidate| candidate.id == manifest.id)
                .count(),
            1,
            "listed once"
        );
    }

    #[test]
    fn only_the_agent_workspace_can_be_enabled_by_configuration() {
        for manifest in MANIFESTS
            .iter()
            .filter(|manifest| manifest.id != automexia_agent_workspace::ID)
        {
            assert!(
                !enabled_by_configuration(manifest),
                "{} has no configuration switch",
                manifest.id
            );
        }
    }

    #[test]
    fn the_git_screen_is_listed_once_and_runs_only_when_typed() {
        let listed: Vec<_> = MANIFESTS
            .iter()
            .filter(|manifest| manifest.id == automexia_git_screen::ID)
            .collect();
        assert_eq!(listed.len(), 1, "the Git screen is listed once");
        let manifest = listed[0];
        assert!(manifest.default_enabled);
        assert_eq!(
            manifest.capabilities,
            &[
                automexia_extension_api::Capability::FilesystemRead,
                automexia_extension_api::Capability::ProcessSpawn,
            ]
        );
    }

    #[test]
    fn aws_is_independently_registered_and_disabled() {
        let manifests = std::hint::black_box(MANIFESTS);
        let aws = manifests
            .iter()
            .find(|manifest| manifest.id == automexia_devops_aws::ID)
            .expect("AWS manifest is registered");
        assert!(!aws.default_enabled);
        assert_eq!(
            aws.capabilities,
            &[
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }

    #[test]
    fn azure_is_independently_registered_and_disabled() {
        let manifests = std::hint::black_box(MANIFESTS);
        let azure = manifests
            .iter()
            .find(|manifest| manifest.id == automexia_devops_azure::ID)
            .expect("Azure manifest is registered");
        assert!(!azure.default_enabled);
        assert_eq!(
            azure.capabilities,
            &[
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }

    #[test]
    fn gcp_is_independently_registered_and_disabled() {
        let manifests = std::hint::black_box(MANIFESTS);
        let gcp = manifests
            .iter()
            .find(|manifest| manifest.id == automexia_devops_gcp::ID)
            .expect("Google Cloud manifest is registered");
        assert!(!gcp.default_enabled);
        assert_eq!(
            gcp.capabilities,
            &[
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }
    #[test]
    fn kubernetes_is_independently_registered_and_disabled() {
        let manifest = MANIFESTS
            .iter()
            .find(|manifest| manifest.id == automexia_devops_kubernetes::ID)
            .expect("Kubernetes manifest is registered");
        assert!(!manifest.default_enabled);
        assert_eq!(
            manifest.capabilities,
            &[
                automexia_extension_api::Capability::FilesystemRead,
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }

    #[test]
    fn openshift_is_independently_registered_and_disabled() {
        let manifest = MANIFESTS
            .iter()
            .find(|manifest| manifest.id == automexia_devops_openshift::ID)
            .expect("OpenShift manifest is registered");
        assert!(!manifest.default_enabled);
        assert_eq!(
            manifest.capabilities,
            &[
                automexia_extension_api::Capability::FilesystemRead,
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }

    #[test]
    fn teleport_is_independently_registered_and_disabled() {
        let manifest = MANIFESTS
            .iter()
            .find(|manifest| manifest.id == automexia_devops_teleport::ID)
            .expect("Teleport manifest is registered");
        assert!(!manifest.default_enabled);
        assert_eq!(
            manifest.capabilities,
            &[
                automexia_extension_api::Capability::ProcessSpawn,
                automexia_extension_api::Capability::Network,
            ]
        );
    }
}
