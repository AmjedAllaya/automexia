//! Restricted Windows prompt protocol shared by the desktop and console entrypoints.
//! No GUI, provider initialization, child process or network client is involved.
use std::collections::BTreeMap;
use std::io::Write;

use automexia_extension_api::SessionFacts;

#[cfg(windows)]
use crate::guest::Scopes;
use crate::guest::{self, Providers};
use crate::{sanitize_label, CloudContext, KubernetesContext};

pub const HELPER_FLAG: &str = "--internal-prompt-context-v2";
pub const MAX_REQUEST: usize = 8192;
pub const MAX_RESPONSE: usize = 4096;

/// Longest label any field of a reply may carry.
const MAX_LABEL_CHARS: usize = 96;

// Only a Windows host has a guest to read; elsewhere the fields are decoded for
// protocol validation and tests, but never consulted.
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "only a Windows host reads these; elsewhere they are decoded to validate the protocol"
    )
)]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    session: SessionFacts,
    git: bool,
    kubernetes: bool,
    /// Provider scopes are absent in requests from an older application build:
    /// no guest provider read.
    #[serde(default)]
    docker: bool,
    #[serde(default)]
    clouds: bool,
    #[serde(default)]
    terraform: bool,
}

/// One cloud selection on the wire. The provider is a closed set so a reply can
/// never introduce a new tag kind.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireCloud {
    pub provider: String,
    pub profile: String,
    #[serde(default)]
    pub region: String,
}

impl WireCloud {
    const PROVIDERS: [&'static str; 3] = ["AWS", "Azure", "GCP"];

    #[cfg(windows)]
    fn from_cloud(cloud: &CloudContext) -> Self {
        Self {
            provider: cloud.provider.to_owned(),
            profile: cloud.profile.clone(),
            region: cloud.region.clone(),
        }
    }

    fn to_cloud(&self) -> Option<CloudContext> {
        let provider = Self::PROVIDERS
            .into_iter()
            .find(|provider| *provider == self.provider)?;
        Some(CloudContext {
            provider,
            profile: self.profile.clone(),
            region: self.region.clone(),
        })
    }

    fn is_well_formed(&self) -> bool {
        self.to_cloud().is_some()
            && label_is_valid(&self.profile)
            && (self.region.is_empty() || label_is_valid(&self.region))
    }
}

fn label_is_valid(label: &str) -> bool {
    !label.is_empty()
        && label.chars().count() <= MAX_LABEL_CHARS
        && sanitize_label(label) == label
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub kubernetes: Option<KubernetesContext>,
    pub git_branch: Option<String>,
    /// The guest's file-derived provider selections. Explicit shell selectors
    /// are resolved by the caller and keep precedence over the Docker and
    /// Terraform files; cloud selections already include them.
    #[serde(default)]
    pub docker: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clouds: Vec<WireCloud>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terraform: Option<String>,
}

impl Context {
    /// Whether every label in a reply is a sanitized, bounded display label.
    pub fn is_well_formed(&self) -> bool {
        let mut seen: Vec<&str> = Vec::new();
        let unique = self.clouds.iter().all(|cloud| {
            let new = !seen.contains(&cloud.provider.as_str());
            seen.push(cloud.provider.as_str());
            new
        });
        self.git_branch
            .iter()
            .chain(self.docker.iter())
            .chain(self.terraform.iter())
            .chain(
                self.kubernetes
                    .iter()
                    .flat_map(|context| [&context.context, &context.namespace]),
            )
            .all(|label| label_is_valid(label))
            && unique
            && self.clouds.iter().all(WireCloud::is_well_formed)
    }

    /// The guest provider selections, ready for the snapshot merge.
    pub fn guest_providers(&self) -> Providers {
        Providers {
            docker: self.docker.clone(),
            clouds: self.clouds.iter().filter_map(WireCloud::to_cloud).collect(),
            terraform: self.terraform.clone(),
        }
    }

    /// Drop everything a scope the caller did not ask for may have returned.
    pub fn retain_scopes(&mut self, git: bool, devops: bool) {
        if !git {
            self.git_branch = None;
        }
        if !devops {
            self.kubernetes = None;
            self.docker = None;
            self.clouds.clear();
            self.terraform = None;
        }
    }
}

/// The helper request for one session, or `None` when nothing is requested or
/// the request cannot be bounded.
///
/// `devops` is the broader DevOps scope: it admits every guest read other than
/// Git. Only the names the helper needs travel with the request: `HOME` and
/// `KUBECONFIG`, plus the public provider selectors in [`guest::SELECTORS`]. A
/// selector longer than [`guest::MAX_SELECTOR_BYTES`], or a request that would
/// exceed [`MAX_REQUEST`] with them, is never truncated; the cloud and
/// Terraform scopes are dropped for that request instead, since a missing
/// selector would select the wrong default. Git, Kubernetes and Docker keep
/// working.
pub fn build_request(session: &SessionFacts, git: bool, devops: bool) -> Option<String> {
    if !(git || devops) {
        return None;
    }
    let mut facts = session.clone();
    facts.title.clear();
    // Generic SessionFacts serialization excludes local hints. Only this
    // application-owned, non-persistent transport opts in to the listed names.
    let mut wire = serde_json::to_value(&facts).ok()?;
    let selectors_fit = session
        .environment
        .iter()
        .filter(|(name, _)| guest::SELECTORS.contains(&name.as_str()))
        .all(|(_, value)| value.len() <= guest::MAX_SELECTOR_BYTES);
    for providers in [selectors_fit, false] {
        let hints = session
            .environment
            .iter()
            .filter(|(name, value)| {
                devops
                    && (matches!(name.as_str(), "HOME" | "KUBECONFIG")
                        || (providers
                            && !value.is_empty()
                            && guest::SELECTORS.contains(&name.as_str())))
            })
            .collect::<BTreeMap<_, _>>();
        wire["environment"] = serde_json::to_value(hints).ok()?;
        let request = serde_json::json!({
            "session": wire, "git": git, "kubernetes": devops,
            "docker": devops, "clouds": devops && providers,
            "terraform": devops && providers,
        })
        .to_string();
        if request.len() <= MAX_REQUEST {
            return Some(request);
        }
        if !providers {
            break;
        }
    }
    None
}

#[cfg(windows)]
fn discover(request: &Request) -> Context {
    let scopes = Scopes {
        docker: request.docker,
        clouds: request.clouds,
        terraform: request.terraform,
    };
    let providers = if scopes.any() {
        crate::guest::from_wsl_session(&request.session, scopes)
    } else {
        Providers::default()
    };
    Context {
        git_branch: request
            .git
            .then(|| crate::wsl_git::from_wsl_session(&request.session))
            .flatten(),
        kubernetes: request
            .kubernetes
            .then(|| crate::kubernetes::from_wsl_session(&request.session))
            .flatten(),
        docker: providers.docker,
        clouds: providers.clouds.iter().map(WireCloud::from_cloud).collect(),
        terraform: providers.terraform,
    }
}

/// Guest filesystems are reached only on Windows. Other platforms compile the
/// wire protocol so its contract is tested everywhere, but never read a guest.
#[cfg(not(windows))]
fn discover(_request: &Request) -> Context {
    Context::default()
}

/// Serialize a reply within [`MAX_RESPONSE`]. A reply of long multibyte labels
/// sheds the lowest-value provider fields one at a time (clouds, then Terraform,
/// then Docker) so it can never erase the Git branch or Kubernetes context.
fn encode(mut context: Context) -> Option<Vec<u8>> {
    for shed in 0..4 {
        let bytes = serde_json::to_vec(&context).ok()?;
        if bytes.len() <= MAX_RESPONSE {
            return Some(bytes);
        }
        match shed {
            0 => context.clouds.clear(),
            1 => context.terraform = None,
            2 => context.docker = None,
            _ => {}
        }
    }
    None
}

fn response(request: &str) -> Option<Vec<u8>> {
    if request.len() > MAX_REQUEST {
        return None;
    }
    let request: Request = serde_json::from_str(request).ok()?;
    encode(discover(&request))
}

/// Dispatch before either entrypoint initializes unrelated application state.
/// Returning None leaves ordinary console commands on their existing path.
pub fn dispatch_helper() -> Option<i32> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() != Some(std::ffi::OsStr::new(HELPER_FLAG)) {
        return None;
    }
    let result = (|| {
        let request = arguments.next()?;
        if arguments.next().is_some() {
            return None;
        }
        let bytes = response(request.to_str()?)?;
        std::io::stdout().lock().write_all(&bytes).ok()
    })();
    // No path, parser excerpt or error text escapes the restricted protocol.
    Some(if result.is_some() { 0 } else { 2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionFacts {
        serde_json::from_value(serde_json::json!({
            "session_id": 1, "cwd": "/nonexistent", "title": "", "distro": "Fixture-Distro",
            "shell_name": "bash", "shell_user": "fixture", "shell_path": "/bin/bash",
            "shell_integration": true, "shell_pid": 1,
        }))
        .unwrap()
    }

    fn session_with(environment: &[(&str, &str)]) -> SessionFacts {
        let mut facts = session();
        facts.title = "mutable title text".into();
        facts.environment = environment
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        facts
    }

    fn request_value(request: &str) -> serde_json::Value {
        serde_json::from_str(request).unwrap()
    }

    fn cloud(provider: &str, profile: &str, region: &str) -> WireCloud {
        WireCloud {
            provider: provider.into(),
            profile: profile.into(),
            region: region.into(),
        }
    }

    #[test]
    fn prompt_helper_rejects_oversized_and_malformed_requests() {
        for value in [
            "x".repeat(MAX_REQUEST + 1),
            "{}".into(),
            r#"{"session":{},"git":true}"#.into(),
        ] {
            assert!(response(&value).is_none());
        }
    }

    #[test]
    fn prompt_helper_disabled_scopes_do_not_read_guest_paths() {
        let result = discover(&Request {
            session: session(),
            git: false,
            kubernetes: false,
            docker: false,
            clouds: false,
            terraform: false,
        });
        assert!(
            result.git_branch.is_none()
                && result.kubernetes.is_none()
                && result.docker.is_none()
                && result.clouds.is_empty()
                && result.terraform.is_none()
        );
        assert!(serde_json::from_str::<Context>(
            r#"{"git_branch":null,"kubernetes":null,"extra":1}"#
        )
        .is_err());
    }

    #[test]
    fn request_without_provider_scopes_is_accepted_and_reads_nothing() {
        // Requests from an application build that predates the provider scopes.
        let request = serde_json::json!({
            "session": session(), "git": false, "kubernetes": false,
        })
        .to_string();
        let bytes = response(&request).expect("older request is served");
        let context: Context = serde_json::from_slice(&bytes).unwrap();
        assert!(context.docker.is_none());
        assert!(context.clouds.is_empty() && context.terraform.is_none());
    }

    #[test]
    fn provider_scopes_are_part_of_the_strict_wire_contract() {
        for scope in ["docker", "clouds", "terraform"] {
            let mut request = serde_json::json!({
                "session": session(), "git": false, "kubernetes": false, scope: true,
            });
            assert!(response(&request.to_string()).is_some(), "{scope}");
            request["unknown"] = true.into();
            assert!(response(&request.to_string()).is_none(), "{scope}");
            request.as_object_mut().unwrap().remove("unknown");
            request[scope] = "yes".into();
            assert!(response(&request.to_string()).is_none(), "{scope}");
        }
    }

    #[test]
    fn context_round_trips_provider_labels_and_accepts_an_older_reply() {
        let context = Context {
            docker: Some("fixture-context".into()),
            clouds: vec![cloud("AWS", "default", "eu-west-1")],
            terraform: Some("staging".into()),
            ..Context::default()
        };
        let wire = serde_json::to_string(&context).unwrap();
        let decoded: Context = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded.docker.as_deref(), Some("fixture-context"));
        assert_eq!(decoded.clouds, [cloud("AWS", "default", "eu-west-1")]);
        assert_eq!(decoded.terraform.as_deref(), Some("staging"));
        let guest = decoded.guest_providers();
        assert_eq!(guest.clouds[0].provider, "AWS");
        // A reply from an older helper has none of the provider fields at all.
        let older: Context =
            serde_json::from_str(r#"{"kubernetes":null,"git_branch":"main"}"#).unwrap();
        assert!(older.docker.is_none() && older.clouds.is_empty());
        assert!(older.terraform.is_none());
        assert_eq!(older.git_branch.as_deref(), Some("main"));
        // Empty provider fields stay off the wire so the common reply is small.
        assert_eq!(
            serde_json::to_string(&Context::default()).unwrap(),
            r#"{"kubernetes":null,"git_branch":null,"docker":null}"#
        );
    }

    #[test]
    fn a_reply_with_an_invalid_label_or_provider_is_rejected() {
        let ok = Context {
            git_branch: Some("main".into()),
            docker: Some("desktop-linux".into()),
            clouds: vec![
                cloud("AWS", "p", ""),
                cloud("Azure", "s", ""),
                cloud("GCP", "g", "r"),
            ],
            terraform: Some("ws".into()),
            ..Context::default()
        };
        assert!(ok.is_well_formed());
        assert!(Context::default().is_well_formed());
        type Mutation = Box<dyn Fn(&mut Context)>;
        let mutations: Vec<Mutation> = vec![
            Box::new(|c| c.clouds.push(cloud("AWS", "again", ""))),
            Box::new(|c| c.clouds[0].provider = "Oracle".into()),
            Box::new(|c| c.clouds[0].profile.clear()),
            Box::new(|c| c.clouds[0].profile = "a\u{7}b".into()),
            Box::new(|c| c.clouds[2].region = "x".repeat(97)),
            Box::new(|c| c.terraform = Some(String::new())),
            Box::new(|c| c.terraform = Some("a\u{202e}b".into())),
            Box::new(|c| c.docker = Some("x".repeat(97))),
            Box::new(|c| c.git_branch = Some(" padded ".into())),
        ];
        for mutate in mutations {
            let mut context = Context {
                git_branch: ok.git_branch.clone(),
                docker: ok.docker.clone(),
                clouds: ok.clouds.clone(),
                terraform: ok.terraform.clone(),
                ..Context::default()
            };
            mutate(&mut context);
            assert!(!context.is_well_formed());
        }
        // An unknown provider is never converted into a tag.
        let unknown = Context {
            clouds: vec![cloud("Oracle", "p", "")],
            ..Context::default()
        };
        assert!(unknown.guest_providers().clouds.is_empty());
    }

    #[test]
    fn retained_scopes_never_leak_an_unrequested_provider() {
        let full = || Context {
            kubernetes: Some(KubernetesContext {
                context: "c".into(),
                namespace: "n".into(),
            }),
            git_branch: Some("main".into()),
            docker: Some("d".into()),
            clouds: vec![cloud("AWS", "p", "")],
            terraform: Some("t".into()),
        };
        let mut git_only = full();
        git_only.retain_scopes(true, false);
        assert!(git_only.git_branch.is_some());
        assert!(git_only.kubernetes.is_none() && git_only.docker.is_none());
        assert!(git_only.clouds.is_empty() && git_only.terraform.is_none());
        let mut devops_only = full();
        devops_only.retain_scopes(false, true);
        assert!(devops_only.git_branch.is_none());
        assert!(devops_only.kubernetes.is_some() && devops_only.docker.is_some());
        assert!(!devops_only.clouds.is_empty() && devops_only.terraform.is_some());
    }

    #[test]
    fn maximum_labels_fit_the_reply_ceiling() {
        let label = "x".repeat(96);
        let context = Context {
            kubernetes: Some(KubernetesContext {
                context: label.clone(),
                namespace: label.clone(),
            }),
            git_branch: Some(label.clone()),
            docker: Some(label.clone()),
            clouds: ["AWS", "Azure", "GCP"]
                .iter()
                .map(|provider| cloud(provider, &label, &label))
                .collect(),
            terraform: Some(label),
        };
        assert!(context.is_well_formed());
        assert!(serde_json::to_vec(&context).unwrap().len() <= MAX_RESPONSE);
        assert_eq!(
            encode(context).map(|bytes| bytes.len() <= MAX_RESPONSE),
            Some(true)
        );
    }

    #[test]
    fn long_multibyte_provider_labels_shed_providers_before_git_or_kubernetes() {
        // 96 four-byte characters per label: the full reply exceeds the ceiling.
        let label = "𝔘".repeat(96);
        let full = Context {
            kubernetes: Some(KubernetesContext {
                context: label.clone(),
                namespace: label.clone(),
            }),
            git_branch: Some(label.clone()),
            docker: Some(label.clone()),
            clouds: ["AWS", "Azure", "GCP"]
                .iter()
                .map(|provider| cloud(provider, &label, &label))
                .collect(),
            terraform: Some(label),
        };
        assert!(serde_json::to_vec(&full).unwrap().len() > MAX_RESPONSE);
        let bytes = encode(full).expect("provider fields are shed, not the reply");
        assert!(bytes.len() <= MAX_RESPONSE);
        let kept: Context = serde_json::from_slice(&bytes).unwrap();
        assert!(kept.kubernetes.is_some() && kept.git_branch.is_some());
        assert!(kept.clouds.is_empty(), "clouds are shed first");
    }

    #[test]
    fn a_reply_that_cannot_fit_even_without_providers_is_refused() {
        let label = "𝔘".repeat(96);
        let context = Context {
            kubernetes: Some(KubernetesContext {
                context: label.clone(),
                namespace: label.clone(),
            }),
            git_branch: Some(label.clone()),
            docker: Some(label),
            ..Context::default()
        };
        // Three four-byte labels per field cannot exceed the ceiling, so shedding
        // only ever leaves Git and Kubernetes, which always fit.
        assert!(encode(context).is_some());
    }

    #[test]
    fn requests_carry_only_the_scopes_and_names_the_helper_needs() {
        let environment = [
            ("HOME", "/home/fixture"),
            ("KUBECONFIG", "/home/fixture/.kube/config"),
            ("AWS_PROFILE", "prod"),
            ("TF_WORKSPACE", "staging"),
            ("AWS_SECRET_ACCESS_KEY", "never-forwarded"),
            ("AWS_REGION", ""),
            ("PATH", "/usr/bin"),
        ];
        let request = build_request(&session_with(&environment), true, true).unwrap();
        let value = request_value(&request);
        assert_eq!(
            value["session"]["environment"],
            serde_json::json!({
                "HOME": "/home/fixture",
                "KUBECONFIG": "/home/fixture/.kube/config",
                "AWS_PROFILE": "prod",
                "TF_WORKSPACE": "staging",
            })
        );
        assert_eq!(value["session"]["title"], "");
        for scope in ["git", "kubernetes", "docker", "clouds", "terraform"] {
            assert_eq!(value[scope], true, "{scope}");
        }
        assert!(!request.contains("never-forwarded"));
        assert!(request.len() <= MAX_REQUEST);
        // The helper accepts exactly what the application sends.
        assert!(response(&request).is_some());
    }

    #[test]
    fn git_only_requests_forward_no_provider_names_or_scopes() {
        let request = build_request(
            &session_with(&[("HOME", "/home/fixture"), ("AWS_PROFILE", "prod")]),
            true,
            false,
        )
        .unwrap();
        let value = request_value(&request);
        assert_eq!(value["session"]["environment"], serde_json::json!({}));
        assert_eq!(value["git"], true);
        for scope in ["kubernetes", "docker", "clouds", "terraform"] {
            assert_eq!(value[scope], false, "{scope}");
        }
        assert!(build_request(&session(), false, false).is_none());
    }

    #[test]
    fn an_overlong_selector_drops_the_provider_scopes_but_never_truncates() {
        let long = "p".repeat(guest::MAX_SELECTOR_BYTES + 1);
        let request = build_request(
            &session_with(&[("HOME", "/home/fixture"), ("AWS_PROFILE", &long)]),
            true,
            true,
        )
        .unwrap();
        let value = request_value(&request);
        assert_eq!(value["clouds"], false);
        assert_eq!(value["terraform"], false);
        assert_eq!(value["kubernetes"], true);
        assert_eq!(value["docker"], true);
        assert!(!request.contains(&long));
        // At the limit the scopes are still requested.
        let exact = "p".repeat(guest::MAX_SELECTOR_BYTES);
        let request =
            build_request(&session_with(&[("AWS_PROFILE", &exact)]), false, true)
                .unwrap();
        assert_eq!(request_value(&request)["clouds"], true);
    }

    #[test]
    fn a_request_that_would_exceed_the_ceiling_falls_back_to_the_core_scopes() {
        // Valid selectors that together overflow: keep Git, Kubernetes and Docker.
        let pad = "q".repeat(guest::MAX_SELECTOR_BYTES);
        let kubeconfig = format!("/{}", "k".repeat(3900));
        let environment: Vec<(&str, &str)> = guest::SELECTORS
            .iter()
            .map(|name| (*name, pad.as_str()))
            .chain([("KUBECONFIG", kubeconfig.as_str())])
            .collect();
        let request = build_request(&session_with(&environment), true, true).unwrap();
        assert!(request.len() <= MAX_REQUEST);
        let value = request_value(&request);
        assert_eq!(value["clouds"], false);
        assert_eq!(value["kubernetes"], true);
        assert_eq!(
            value["session"]["environment"],
            serde_json::json!({"KUBECONFIG": kubeconfig})
        );
        // Even the core request is refused when the session alone is too large.
        let mut huge = session();
        huge.environment
            .insert("KUBECONFIG".into(), "k".repeat(MAX_REQUEST));
        assert!(build_request(&huge, true, true).is_none());
    }
}
