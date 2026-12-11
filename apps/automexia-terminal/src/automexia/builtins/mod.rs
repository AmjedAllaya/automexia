use super::api::ExtensionManifest;

#[cfg(not(target_arch = "wasm32"))]
pub mod agent_workspace;
pub mod aws;
pub mod azure;
pub mod devops;
pub mod gcp;
pub mod kubernetes;
pub mod openshift;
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
];
#[cfg(target_arch = "wasm32")]
pub const MANIFESTS: &[ExtensionManifest] = &[];

/// First-party extensions that offer a hosting point (pane environment or a
/// top-level command). The host validates and applies what they offer; see
/// [`super::extension_host`].
#[cfg(not(target_arch = "wasm32"))]
pub fn registrations() -> Vec<super::extension_host::Registration> {
    vec![agent_workspace::registration()]
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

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
