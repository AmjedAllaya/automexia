// One saved SSH profile, recipe and workspace, shared by the tests that need a
// connection library to work on.

use automexia_connectivity::connections::*;
use automexia_terminal::automexia::connections::{
    ConnectionLibraryDocument, CONNECTION_LIBRARY_SCHEMA,
};

fn recipe() -> AutomationRecipeV1 {
    AutomationRecipeV1 {
        schema_version: 1,
        id: "bootstrap".into(),
        revision: 1,
        display_name: "Bootstrap".into(),
        description: "Bounded preflight".into(),
        compatible_providers: vec![ProviderKind::Ssh],
        compatible_transports: vec![TransportKind::OpenSsh],
        variables: Vec::new(),
        steps: vec![AutomationStepV1 {
            schema_version: 1,
            id: "agent-check".into(),
            stage: ExecutionStage::Preflight,
            action: AutomationAction::CheckAgentState {
                agent_kind: "openssh-agent".into(),
            },
            depends_on: Vec::new(),
            preconditions: Vec::new(),
            timeout_ms: 1_000,
            failure_policy: FailurePolicy::StopAndKeepDiagnostic,
            retry_policy: RetryPolicy::Never,
            risk: ActionRisk::Observe,
            confirmation_policy: ConfirmationPolicy::ReviewWithRecipe,
            reconnect_policy: ReconnectPolicy::OncePerConnection,
        }],
        approval_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 1,
    }
}

fn profile(recipe: &AutomationRecipeV1) -> ConnectionProfileV1 {
    ConnectionProfileV1 {
        schema_version: 1,
        id: "production-api".into(),
        revision: 2,
        display_name: "Production API".into(),
        description: "Reviewed target".into(),
        tags: vec!["production".into()],
        favorite: true,
        environment: EnvironmentClassification {
            kind: EnvironmentKind::Production,
            label: "Production".into(),
            risk: EnvironmentRisk::Production,
        },
        provider: ProviderKind::Ssh,
        transport: TransportDescriptor::OpenSshAlias {
            alias: "production-api".into(),
            host: None,
            port: None,
            user: None,
            proxy_jump: Vec::new(),
        },
        public_target: "production-api".into(),
        jump_profile_references: Vec::new(),
        identity: IdentityReference {
            kind: IdentityKind::Agent,
            reference: OpaqueReference::new("agent-default"),
            public_label: "OpenSSH agent".into(),
            owner: "openssh".into(),
        },
        capsule: EnvironmentCapsuleTemplate {
            revision: 1,
            public_environment: Vec::new(),
            context_references: Vec::new(),
            provider_contexts: Vec::new(),
        },
        recipe_references: vec![RecipeReference {
            id: recipe.id.clone(),
            revision: recipe.revision,
            fingerprint: fingerprint_recipe(recipe).unwrap(),
        }],
        tunnels: Vec::new(),
        destination_preference: DestinationSurface::Pane,
        source: ConnectionSource {
            kind: SourceKind::User,
            reference: OpaqueReference::new("profile-source"),
            revision: "source-2".into(),
        },
        approval_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
        last_used_at_ms: None,
    }
}

pub fn document() -> ConnectionLibraryDocument {
    let recipe = recipe();
    let profile = profile(&recipe);
    let profile_fingerprint = fingerprint_profile(&profile).unwrap();
    let workspace = WorkspaceIntentV1 {
        schema_version: 1,
        id: "production-ops".into(),
        revision: 3,
        display_name: "Production operations".into(),
        description: "One reviewed production pane".into(),
        environment: profile.environment.clone(),
        windows: vec![WorkspaceWindowIntentV1 {
            id: "main".into(),
            panes: vec![WorkspacePaneIntentV1 {
                id: "api".into(),
                parent_pane_id: None,
                split: None,
            }],
        }],
        connections: vec![WorkspaceConnectionIntentV1 {
            id: "api-shell".into(),
            window_id: "main".into(),
            pane_id: "api".into(),
            profile_id: profile.id.clone(),
            profile_revision: profile.revision,
            profile_fingerprint,
            recipe_fingerprints: profile
                .recipe_references
                .iter()
                .map(|reference| reference.fingerprint.clone())
                .collect(),
            destination_surface: DestinationSurface::Pane,
        }],
        approval_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 3,
    };
    ConnectionLibraryDocument {
        schema_version: CONNECTION_LIBRARY_SCHEMA,
        revision: 7,
        profiles: ConnectionProfileDocumentV1 {
            schema_version: 1,
            revision: 7,
            profiles: vec![profile],
        },
        recipes: AutomationRecipeDocumentV1 {
            schema_version: 1,
            revision: 7,
            recipes: vec![recipe],
        },
        workspaces: WorkspaceDocumentV1 {
            schema_version: 1,
            revision: 7,
            workspaces: vec![workspace],
        },
        preferences: Default::default(),
        credential_sources: Default::default(),
    }
}
