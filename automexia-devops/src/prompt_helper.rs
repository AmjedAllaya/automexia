//! Restricted Windows prompt protocol shared by the desktop and console entrypoints.
//! No GUI, provider initialization, child process or network client is involved.
use std::io::Write;

use automexia_extension_api::SessionFacts;

#[cfg(windows)]
use crate::kubernetes;
use crate::KubernetesContext;

pub const HELPER_FLAG: &str = "--internal-prompt-context-v2";
pub const MAX_REQUEST: usize = 8192;
pub const MAX_RESPONSE: usize = 4096;

// Only a Windows host has a guest to read; elsewhere the fields are decoded for
// protocol validation and tests, but never consulted.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    session: SessionFacts,
    git: bool,
    kubernetes: bool,
    /// Absent in requests from an older application build: no Docker read.
    #[serde(default)]
    docker: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub kubernetes: Option<KubernetesContext>,
    pub git_branch: Option<String>,
    /// The guest's file-derived Docker context. Explicit shell selectors are
    /// resolved by the caller and keep precedence over this value.
    #[serde(default)]
    pub docker: Option<String>,
}

#[cfg(windows)]
fn discover(request: &Request) -> Context {
    Context {
        git_branch: request
            .git
            .then(|| crate::wsl_git::from_wsl_session(&request.session))
            .flatten(),
        kubernetes: request
            .kubernetes
            .then(|| kubernetes::from_wsl_session(&request.session))
            .flatten(),
        docker: request
            .docker
            .then(|| crate::guest::docker_from_wsl_session(&request.session))
            .flatten(),
    }
}

/// Guest filesystems are reached only on Windows. Other platforms compile the
/// wire protocol so its contract is tested everywhere, but never read a guest.
#[cfg(not(windows))]
fn discover(_request: &Request) -> Context {
    Context::default()
}

fn response(request: &str) -> Option<Vec<u8>> {
    if request.len() > MAX_REQUEST {
        return None;
    }
    let request: Request = serde_json::from_str(request).ok()?;
    let bytes = serde_json::to_vec(&discover(&request)).ok()?;
    (bytes.len() <= MAX_RESPONSE).then_some(bytes)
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
        });
        assert!(
            result.git_branch.is_none()
                && result.kubernetes.is_none()
                && result.docker.is_none()
        );
        assert!(serde_json::from_str::<Context>(
            r#"{"git_branch":null,"kubernetes":null,"extra":1}"#
        )
        .is_err());
    }

    #[test]
    fn request_without_a_docker_scope_is_accepted_and_reads_nothing() {
        // Requests from an application build that predates the Docker scope.
        let request = serde_json::json!({
            "session": session(), "git": false, "kubernetes": false,
        })
        .to_string();
        let bytes = response(&request).expect("older request is served");
        let context: Context = serde_json::from_slice(&bytes).unwrap();
        assert!(context.docker.is_none());
    }

    #[test]
    fn docker_scope_is_part_of_the_strict_wire_contract() {
        let mut request = serde_json::json!({
            "session": session(), "git": false, "kubernetes": false, "docker": true,
        });
        assert!(response(&request.to_string()).is_some());
        request["unknown"] = true.into();
        assert!(response(&request.to_string()).is_none());
        request.as_object_mut().unwrap().remove("unknown");
        request["docker"] = "yes".into();
        assert!(response(&request.to_string()).is_none());
    }

    #[test]
    fn context_round_trips_a_docker_label_and_accepts_a_reply_without_one() {
        let context = Context {
            docker: Some("fixture-context".into()),
            ..Context::default()
        };
        let wire = serde_json::to_string(&context).unwrap();
        let decoded: Context = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded.docker.as_deref(), Some("fixture-context"));
        // A reply from an older helper has no Docker field at all.
        let older: Context =
            serde_json::from_str(r#"{"kubernetes":null,"git_branch":"main"}"#).unwrap();
        assert!(older.docker.is_none());
        assert_eq!(older.git_branch.as_deref(), Some("main"));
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
            docker: Some(label),
        };
        assert!(serde_json::to_vec(&context).unwrap().len() <= MAX_RESPONSE);
    }
}
