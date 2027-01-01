use std::collections::BTreeMap;

use automexia_connectivity::connections::{
    parse_direct_openssh_agent_identities, prepare_direct_openssh,
    resolve_connection_plan, review_direct_openssh, review_direct_openssh_m4, AuthState,
    ConnectionObservation, ConnectionProfileV1, ConnectionSource, DestinationSurface,
    DirectOpenSshHostKeyEvidence, DirectOpenSshHostKeyProvenance,
    DirectOpenSshHostTrustEvidence, DirectOpenSshReviewEvidence,
    DirectOpenSshTunnelEvent, DirectOpenSshTunnelLifecycle, DirectOpenSshTunnelState,
    EnvironmentCapsuleTemplate, EnvironmentClassification, EnvironmentKind,
    EnvironmentRisk, HostTrustState, IdentityKind, IdentityReference, OpaqueReference,
    PlanContext, ProviderKind, ResolvedExecutable, SourceKind, ToolState,
    TransportDescriptor, TransportState, TunnelDefinitionV1, CONNECTION_SCHEMA_VERSION,
};
use automexia_extension_api::SessionId;
use automexia_ui_model::connection_hub::{
    project_direct_openssh_preparation, project_direct_openssh_review,
    project_direct_openssh_tunnel_lifecycle, HubLayout, Viewport, DIRECT_ROUTE_SUMMARY,
};

fn digest(byte: char) -> String {
    byte.to_string().repeat(64)
}

fn fixture_profile() -> ConnectionProfileV1 {
    ConnectionProfileV1 {
        schema_version: CONNECTION_SCHEMA_VERSION,
        id: "profile-prod".into(),
        revision: 7,
        display_name: "Production".into(),
        description: String::new(),
        tags: Vec::new(),
        favorite: false,
        environment: EnvironmentClassification {
            kind: EnvironmentKind::Production,
            label: "Production".into(),
            risk: EnvironmentRisk::Production,
        },
        provider: ProviderKind::Ssh,
        transport: TransportDescriptor::OpenSshAlias {
            alias: "private-destination-canary".into(),
            host: None,
            port: None,
            user: None,
            proxy_jump: Vec::new(),
        },
        public_target: "production.example.invalid".into(),
        jump_profile_references: Vec::new(),
        identity: IdentityReference {
            kind: IdentityKind::Agent,
            reference: OpaqueReference::new("identity-private-canary"),
            public_label: "External agent".into(),
            owner: "open-ssh".into(),
        },
        capsule: EnvironmentCapsuleTemplate {
            revision: 3,
            public_environment: Vec::new(),
            context_references: Vec::new(),
            provider_contexts: Vec::new(),
        },
        recipe_references: Vec::new(),
        tunnels: Vec::new(),
        destination_preference: DestinationSurface::PaneTab,
        source: ConnectionSource {
            kind: SourceKind::OpenSshInventory,
            reference: OpaqueReference::new("source-private"),
            revision: "source-8".into(),
        },
        approval_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
        last_used_at_ms: None,
    }
}

fn fixture() -> automexia_connectivity::connections::DirectOpenSshReview {
    let profile = fixture_profile();
    let plan = resolve_connection_plan(
        &profile,
        &[],
        &PlanContext {
            executable_identities: vec![ResolvedExecutable {
                executable_id: "ssh".into(),
                identity_digest: digest('e'),
            }],
            requested_capabilities: vec!["session.launch".into()],
            public_variables: BTreeMap::new(),
        },
    )
    .unwrap();
    let observation = ConnectionObservation {
        schema_version: CONNECTION_SCHEMA_VERSION,
        connection_id: profile.id.clone(),
        generation: 9,
        auth_state: AuthState::Ready {
            evidence_id: "agent-ready".into(),
            expires_at_ms: None,
        },
        observed_at_ms: 1,
        expires_at_ms: None,
        stale_after_ms: 1_000,
        tool_state: ToolState::Ready,
        transport_state: TransportState::Available,
        public_identity_summary: "External agent ready".into(),
        diagnostic_code: None,
        recovery_action: None,
    };
    review_direct_openssh(&profile, &plan, &observation, HostTrustState::Unknown, 2)
        .unwrap()
}

#[test]
fn the_connection_name_is_shown_but_never_printed_or_serialized() {
    // For a host from the ssh config the name is its private alias.
    let mut profile = fixture_profile();
    profile.display_name = "private-name-canary".into();
    let prepared = prepare_direct_openssh(&profile).unwrap();
    let view =
        project_direct_openssh_preparation(&prepared, Viewport::new(900.0, 700.0, 1.0));
    assert_eq!(view.title, "private-name-canary");
    assert!(!format!("{view:?}").contains("private-name-canary"));
    assert!(!serde_json::to_string(&view)
        .unwrap()
        .contains("private-name-canary"));
}

#[test]
fn a_route_says_how_many_jump_hosts_it_has_and_never_which() {
    let summary = |typed: bool, jumps: &[&str]| {
        let mut profile = fixture_profile();
        let proxy_jump = jumps.iter().map(|jump| (*jump).to_owned()).collect();
        if typed {
            profile.source.kind = SourceKind::User;
            profile.public_target = "web.example.invalid".into();
            profile.transport = TransportDescriptor::OpenSshExplicit {
                host: "web.example.invalid".into(),
                port: None,
                user: None,
                proxy_jump,
            };
        } else if let TransportDescriptor::OpenSshAlias {
            proxy_jump: route, ..
        } = &mut profile.transport
        {
            *route = proxy_jump;
        }
        let view = project_direct_openssh_preparation(
            &prepare_direct_openssh(&profile).unwrap(),
            Viewport::new(1_600.0, 900.0, 1.0),
        );
        assert!(!format!("{view:?}").contains("edge"));
        view.sections
            .into_iter()
            .find(|section| section.id == "transport")
            .unwrap()
            .summary
    };
    assert_eq!(summary(true, &[]), DIRECT_ROUTE_SUMMARY);
    assert_eq!(summary(true, &["edge"]), "Through 1 jump host");
    assert_eq!(
        summary(false, &["edge-a", "edge-b"]),
        "Through 2 jump hosts from your ssh config"
    );
}

#[test]
fn pending_preparation_is_redacted_gated_actionable_and_responsive() {
    let prepared = prepare_direct_openssh(&fixture_profile()).unwrap();
    for (viewport, expected_layout) in [
        (Viewport::new(1_600.0, 900.0, 1.0), HubLayout::Wide),
        (Viewport::new(900.0, 700.0, 1.0), HubLayout::Medium),
        (Viewport::new(480.0, 800.0, 1.0), HubLayout::Narrow),
    ] {
        let view = project_direct_openssh_preparation(&prepared, viewport);
        assert_eq!(view.layout, expected_layout);
        assert_eq!(view.sections.len(), 9);
        assert!(view.sections.iter().any(|section| {
            section.id == "identity" && section.summary.contains("verification pending")
        }));
        assert!(view.sections.iter().any(|section| {
            section.id == "host-trust" && section.summary.contains("changed keys blocked")
        }));
        assert_eq!(view.title, prepared.profile().display_name);
        assert!(view.sections.iter().any(|section| {
            section.id == "transport" && section.summary == DIRECT_ROUTE_SUMMARY
        }));
        assert!(view.sections.iter().any(|section| {
            section.id == "argv"
                && section
                    .summary
                    .contains("C copies for user-owned trust recovery")
        }));
        assert!(!view.execution_enabled);
        assert!(view.approval_action_enabled);
        assert_eq!(view.primary_label, "Check & allow once  [A / Enter]");
        for id in [
            "direct-openssh-decision-allow-once",
            "direct-openssh-decision-allow-session",
            "direct-openssh-decision-deny",
        ] {
            assert!(view
                .accessibility_tree
                .iter()
                .any(|node| node.id == id && node.focusable && !node.disabled));
        }
        assert_eq!(
            view.accessibility_tree
                .iter()
                .filter(|node| node.id.starts_with("direct-openssh-decision-"))
                .count(),
            3,
        );
        let rendered = format!("{view:?}");
        assert!(!rendered.contains("private-destination-canary"));
        assert!(!rendered.contains("identity-private-canary"));
    }
}

#[test]
fn m4_projection_keeps_full_host_key_and_public_identity_evidence() {
    let profile = fixture_profile();
    let plan = resolve_connection_plan(
        &profile,
        &[],
        &PlanContext {
            executable_identities: vec![ResolvedExecutable {
                executable_id: "ssh".into(),
                identity_digest: digest('e'),
            }],
            requested_capabilities: vec!["session.launch".into()],
            public_variables: BTreeMap::new(),
        },
    )
    .unwrap();
    let observation = ConnectionObservation {
        schema_version: CONNECTION_SCHEMA_VERSION,
        connection_id: profile.id.clone(),
        generation: 9,
        auth_state: AuthState::Ready {
            evidence_id: "agent-ready".into(),
            expires_at_ms: None,
        },
        observed_at_ms: 1,
        expires_at_ms: None,
        stale_after_ms: 1_000,
        tool_state: ToolState::Ready,
        transport_state: TransportState::Available,
        public_identity_summary: "External agent ready".into(),
        diagnostic_code: None,
        recovery_action: None,
    };
    let previous = "SHA256://////////////////////////////////////////8";
    let presented = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let identities = parse_direct_openssh_agent_identities(
        format!("256 {presented} operator@example (ED25519)\n").as_bytes(),
    )
    .unwrap();
    let reviewed = review_direct_openssh_m4(
        &profile,
        &plan,
        &observation,
        DirectOpenSshReviewEvidence {
            host_trust: DirectOpenSshHostTrustEvidence::Changed {
                previous: DirectOpenSshHostKeyEvidence {
                    key_algorithm: "ssh-rsa".into(),
                    fingerprint_sha256: previous.into(),
                    provenance: DirectOpenSshHostKeyProvenance::UserKnownHosts,
                },
                presented: DirectOpenSshHostKeyEvidence {
                    key_algorithm: "ssh-ed25519".into(),
                    fingerprint_sha256: presented.into(),
                    provenance: DirectOpenSshHostKeyProvenance::OpenSshInteractive,
                },
            },
            public_identities: identities,
        },
        2,
    )
    .unwrap();
    let view =
        project_direct_openssh_review(&reviewed, Viewport::new(1_600.0, 900.0, 1.0));
    let trust = view
        .sections
        .iter()
        .find(|section| section.id == "host-trust")
        .unwrap();
    assert!(trust.summary.contains("ssh-rsa"));
    assert!(trust.summary.contains(previous));
    assert!(trust.summary.contains("ssh-ed25519"));
    assert!(trust.summary.contains(presented));
    assert!(trust.blocking);
    let identity = view
        .sections
        .iter()
        .find(|section| section.id == "identity")
        .unwrap();
    assert!(identity.summary.contains(presented));
    assert!(identity.summary.contains("operator@example"));
    assert!(view
        .accessibility_tree
        .iter()
        .any(|node| node.id == "direct-openssh-trust-copy" && node.focusable));
}

#[test]
fn m3_projection_is_redacted_gated_actionable_and_accessible() {
    let reviewed = fixture();
    for (viewport, expected_layout) in [
        (Viewport::new(1_600.0, 900.0, 1.0), HubLayout::Wide),
        (Viewport::new(900.0, 700.0, 1.0), HubLayout::Medium),
        (Viewport::new(480.0, 800.0, 1.0), HubLayout::Narrow),
    ] {
        let view = project_direct_openssh_review(&reviewed, viewport);
        assert_eq!(view.layout, expected_layout);
        assert_eq!(
            view.sections
                .iter()
                .map(|section| section.id.as_str())
                .collect::<Vec<_>>(),
            [
                "identity",
                "target",
                "transport",
                "executable",
                "host-trust",
                "capabilities",
                "risk",
                "destination",
                "argv",
            ]
        );
        assert!(!view.execution_enabled);
        assert!(view.approval_action_enabled);
        assert_eq!(view.primary_label, "Allow once & connect  [A / Enter]");
        for id in [
            "direct-openssh-decision-allow-once",
            "direct-openssh-decision-allow-session",
            "direct-openssh-decision-deny",
        ] {
            assert!(view
                .accessibility_tree
                .iter()
                .any(|node| node.id == id && node.focusable && !node.disabled));
        }
        assert!(view.sections.iter().any(|section| {
            section.id == "identity" && section.summary.contains("Ready")
        }));
        assert!(view.sections.iter().any(|section| {
            section.id == "executable" && section.summary.contains("ssh")
        }));
        assert!(view.sections.iter().any(|section| {
            section.id == "host-trust"
                && section.summary.contains("changed-key rejection")
        }));
        assert!(view.sections.iter().any(|section| {
            section.id == "capabilities"
                && section
                    .summary
                    .starts_with("session.launch · exact session")
        }));
        assert!(view
            .sections
            .iter()
            .any(|section| { section.id == "risk" && section.summary == "Production" }));
        assert!(view.sections.iter().any(|section| {
            section.id == "argv"
                && section
                    .summary
                    .contains("C copies for user-owned trust recovery")
        }));
        assert_eq!(
            view.accessibility_tree
                .iter()
                .filter(|node| node.id.starts_with("direct-openssh-decision-"))
                .count(),
            3,
        );
        let rendered = format!("{view:?}");
        assert!(!rendered.contains("private-destination-canary"));
        assert!(!rendered.contains("identity-private-canary"));
        assert!(view
            .accessibility_tree
            .iter()
            .any(|node| node.name == "Reviewed OpenSSH argument shape"));
    }
}

#[test]
fn tunnel_review_is_compact_exact_accessible_and_disables_session_grants() {
    let mut profile = fixture_profile();
    profile.source.kind = SourceKind::User;
    profile.transport = TransportDescriptor::OpenSshExplicit {
        host: "production.example.invalid".into(),
        port: None,
        user: None,
        proxy_jump: Vec::new(),
    };
    profile.tunnels = vec![
        TunnelDefinitionV1::local_loopback(
            "database",
            15_432,
            "database.internal",
            5_432,
        ),
        TunnelDefinitionV1::dynamic_loopback("socks", 10_080),
    ];
    let prepared = prepare_direct_openssh(&profile).unwrap();

    for viewport in [
        Viewport::new(1_600.0, 900.0, 1.0),
        Viewport::new(480.0, 800.0, 2.0),
    ] {
        let view = project_direct_openssh_preparation(&prepared, viewport);
        assert_eq!(view.tunnels.len(), 2);
        assert!(!view.allow_session_enabled);
        assert_eq!(view.tunnels[0].semantic_icon, "local-forward");
        assert_eq!(view.tunnels[0].listen_endpoint, "127.0.0.1:15432");
        assert_eq!(
            view.tunnels[0].target_endpoint.as_deref(),
            Some("database.internal:5432")
        );
        assert_eq!(view.tunnels[0].state_label, "Planned");
        assert_eq!(view.tunnels[0].owner_label, "OpenSSH session");
        assert_eq!(view.tunnels[0].confirmation_label, "Strong every use");
        assert!(view.tunnels[0].blocking);
        assert!(view.accessibility_tree.iter().any(|node| {
            node.id == "direct-openssh-tunnel-database"
                && node.description.contains("127.0.0.1:15432")
                && node.description.contains("database.internal:5432")
        }));
        assert!(view.accessibility_tree.iter().any(|node| {
            node.id == "direct-openssh-decision-allow-session"
                && node.disabled
                && !node.focusable
        }));
    }

    let session = SessionId::new(7);
    let mut lifecycle =
        DirectOpenSshTunnelLifecycle::new(session, 2, prepared.tunnel_plan(), 10)
            .unwrap();
    lifecycle
        .apply(DirectOpenSshTunnelEvent::new(
            session,
            2,
            "database",
            DirectOpenSshTunnelState::Starting,
            11,
        ))
        .unwrap();
    lifecycle
        .apply(DirectOpenSshTunnelEvent::new(
            session,
            2,
            "database",
            DirectOpenSshTunnelState::Collision,
            12,
        ))
        .unwrap();
    lifecycle.close_all(13).unwrap();
    let projected = project_direct_openssh_tunnel_lifecycle(&lifecycle);
    assert_eq!(projected[0].state_label, "Listener collision");
    assert!(projected[0].blocking);
    assert_eq!(projected[1].state_label, "Closed");
}
