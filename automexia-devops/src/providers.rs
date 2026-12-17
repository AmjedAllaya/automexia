//! Provider selection shared by native and WSL-guest discovery.
//!
//! Every decision about which Docker context, cloud profile or Terraform
//! workspace a session has lives here once, over the small [`ProviderFs`] seam.
//! Native discovery supplies a local-file implementation; a WSL guest supplies one
//! that reaches the distribution through the application's killable helper. The
//! same rules therefore apply to both, and the decisions run in ordinary Linux
//! tests and benchmarks without a guest.
//!
//! Nothing here launches a process, contacts a daemon or provider endpoint, or
//! follows a link; an implementation only classifies and reads bounded files.

use automexia_extension_api::SessionFacts;
use serde::Deserialize;
use serde_json::Value;

use crate::context::shell_selector;
use crate::{sanitize_label, CloudContext};

/// What a path is, without following links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsEntry {
    Missing,
    File,
    Directory,
    /// A link, reparse point, device, foreign path or any unreadable entry.
    Rejected,
}

/// Read-only, link-rejecting access to one filesystem.
pub trait ProviderFs {
    type Path: Clone;

    /// Largest file `read` will return.
    const MAX_BYTES: usize;

    fn join(&self, base: &Self::Path, child: &str) -> Self::Path;

    /// Classify `path` without following any link in any component.
    fn entry(&self, path: &Self::Path) -> FsEntry;

    /// Read a regular file of at most [`Self::MAX_BYTES`] as UTF-8 text. `None`
    /// for a missing, rejected, oversized or non-text file.
    fn read(&self, path: &Self::Path) -> Option<String>;
}

#[derive(Deserialize)]
struct DockerConfig {
    #[serde(default, rename = "currentContext")]
    current_context: Option<String>,
}

/// The Docker context a client directory selects.
///
/// A parseable `config.json` yields its `currentContext` or `default`; an
/// unparseable, unreadable or absent file still counts as a configured client
/// when the directory exists. A client directory is evidence of a configured
/// client, not of a running daemon: no socket or Docker Desktop is probed. At
/// most two entry checks and one bounded read are issued.
pub fn docker_default<F: ProviderFs>(fs: &F, root: &F::Path) -> Option<String> {
    let config = fs.join(root, "config.json");
    if fs.entry(&config) == FsEntry::File {
        let parsed = fs.read(&config).and_then(|text| {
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
    (fs.entry(root) == FsEntry::Directory).then(|| "default".to_owned())
}

/// The AWS CLI profile and region. `config` is the resolved shared config file.
pub fn aws_select<F: ProviderFs>(
    session: &SessionFacts,
    use_process_env: bool,
    config: Option<&F::Path>,
    fs: &F,
) -> Option<CloudContext> {
    let explicit_profile = shell_selector(session, "AWS_PROFILE", use_process_env)
        .or_else(|| shell_selector(session, "AWS_DEFAULT_PROFILE", use_process_env));
    if explicit_profile
        .as_ref()
        .is_some_and(|value| value.trim().is_empty())
    {
        return None;
    }
    if explicit_profile.is_none()
        && config.is_none_or(|path| fs.entry(path) != FsEntry::File)
    {
        return None;
    }

    let profile = explicit_profile.unwrap_or_else(|| "default".to_string());
    let region = shell_selector(session, "AWS_REGION", use_process_env)
        .or_else(|| shell_selector(session, "AWS_DEFAULT_REGION", use_process_env))
        .or_else(|| {
            let section = if profile == "default" {
                "default".to_string()
            } else {
                format!("profile {profile}")
            };
            ini_value_from_text(&fs.read(config?)?, &section, "region")
        })
        .unwrap_or_default();

    Some(CloudContext {
        provider: "AWS",
        profile: sanitize_label(&profile),
        region: sanitize_label(&region),
    })
}

/// The Azure CLI default subscription of the active cloud. `root` is the
/// resolved Azure CLI configuration directory.
pub fn azure_select<F: ProviderFs>(
    session: &SessionFacts,
    use_process_env: bool,
    root: Option<&F::Path>,
    fs: &F,
) -> Option<CloudContext> {
    let root = root?;
    let cloud = shell_selector(session, "AZURE_CLOUD_NAME", use_process_env)
        .or_else(|| {
            ini_value_from_text(&fs.read(&fs.join(root, "config"))?, "cloud", "name")
        })
        .unwrap_or_else(|| "AzureCloud".to_string());
    if cloud.is_empty() || cloud.len() > 512 || cloud.chars().any(char::is_control) {
        return None;
    }
    let text = fs.read(&fs.join(root, "azureProfile.json"))?;
    // Azure CLI writes this public cache as UTF-8 with an optional BOM.
    let value: Value =
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()?;
    let subscriptions = value.get("subscriptions")?.as_array()?;
    let mut defaults = subscriptions.iter().filter(|item| {
        item.get("isDefault").and_then(Value::as_bool) == Some(true)
            && item
                .get("environmentName")
                .and_then(Value::as_str)
                .is_some_and(|name| name.eq_ignore_ascii_case(&cloud))
    });
    let selected = defaults.next()?;
    // Azure CLI has no selected subscription when zero or multiple cached
    // defaults match the active cloud. Never invent one from array order or
    // unrelated SDK/deployment environment variables.
    if defaults.next().is_some() {
        return None;
    }
    let profile = ["displayName", "name", "id"].into_iter().find_map(|key| {
        selected
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
    })?;
    Some(CloudContext {
        provider: "Azure",
        profile: sanitize_label(profile),
        region: String::new(),
    })
}

fn valid_gcloud_configuration(name: &str) -> bool {
    name.len() <= 512
        && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
        })
}

/// The active gcloud configuration's project and region. `root` is the resolved
/// gcloud configuration directory, when one exists for this session.
pub fn gcp_select<F: ProviderFs>(
    session: &SessionFacts,
    use_process_env: bool,
    root: Option<F::Path>,
    fs: &F,
) -> Option<CloudContext> {
    let override_name =
        if let Some(name) = session.environment.get("CLOUDSDK_ACTIVE_CONFIG_NAME") {
            (!name.is_empty()).then(|| name.clone())
        } else if use_process_env {
            match std::env::var("CLOUDSDK_ACTIVE_CONFIG_NAME") {
                Ok(name) => Some(name),
                Err(std::env::VarError::NotPresent) => None,
                Err(std::env::VarError::NotUnicode(_)) => return None,
            }
        } else {
            None
        };
    if root.is_none() && !use_process_env {
        // A guest's explicit project selection is sufficient local evidence;
        // a named configuration still requires its file and cannot be borrowed
        // from the Windows host. NONE explicitly has no configuration file.
        if override_name.as_deref().is_some_and(|name| name != "NONE") {
            return None;
        }
        let project = session
            .environment
            .get("CLOUDSDK_CORE_PROJECT")
            .filter(|value| !value.trim().is_empty())?;
        let region =
            shell_selector(session, "CLOUDSDK_COMPUTE_REGION", false).unwrap_or_default();
        return Some(CloudContext {
            provider: "GCP",
            profile: sanitize_label(project),
            region: sanitize_label(&region),
        });
    }
    let root = root?;
    let active = if let Some(name) = &override_name {
        name.clone()
    } else {
        let path = fs.join(&root, "active_config");
        match fs.read(&path) {
            Some(value) => {
                let name = value.trim();
                if name.is_empty() {
                    "default".to_string()
                } else {
                    name.to_string()
                }
            }
            None if fs.entry(&path) == FsEntry::Missing => "default".to_string(),
            None => return None,
        }
    };
    if active != "NONE" && !valid_gcloud_configuration(&active) {
        return None;
    }
    let content = if active == "NONE" {
        None
    } else {
        fs.read(&fs.join(
            &fs.join(&root, "configurations"),
            &format!("config_{active}"),
        ))
    };
    // An explicitly named configuration must exist. NONE is gcloud's documented
    // no-file configuration and still allows independent property overrides.
    if override_name.is_some() && active != "NONE" && content.is_none() {
        return None;
    }
    let project = shell_selector(session, "CLOUDSDK_CORE_PROJECT", use_process_env)
        .or_else(|| {
            content
                .as_deref()
                .and_then(|text| ini_value_from_text(text, "core", "project"))
        })
        .or_else(|| content.as_ref().map(|_| active.clone()))?;
    if project.trim().is_empty() {
        return None;
    }
    let region = shell_selector(session, "CLOUDSDK_COMPUTE_REGION", use_process_env)
        .or_else(|| {
            content
                .as_deref()
                .and_then(|text| ini_value_from_text(text, "compute", "region"))
        })
        .unwrap_or_default();
    Some(CloudContext {
        provider: "GCP",
        profile: sanitize_label(&project),
        region: sanitize_label(&region),
    })
}

fn valid_terraform_workspace(name: &str) -> bool {
    // Terraform requires a nonempty name unchanged by Go's url.PathEscape.
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~$&+:=@".contains(&byte))
}

/// The selected Terraform workspace. `data_dir` is the resolved `.terraform`
/// data directory of the session's working directory, when it has one.
pub fn terraform_select<F: ProviderFs>(
    session: &SessionFacts,
    use_process_env: bool,
    data_dir: Option<F::Path>,
    fs: &F,
) -> Option<String> {
    if let Some(value) = shell_selector(session, "TF_WORKSPACE", use_process_env) {
        if !value.is_empty() {
            return valid_terraform_workspace(&value).then_some(value);
        }
    }
    let root = data_dir?;
    // A selected initialized data directory is concrete local project evidence.
    // Do not show a Terraform badge in every unrelated working directory.
    if fs.entry(&root) != FsEntry::Directory {
        return None;
    }
    let path = fs.join(&root, "environment");
    match fs.read(&path) {
        Some(value) => {
            let name = value.trim();
            if name.is_empty() {
                Some("default".to_string())
            } else {
                valid_terraform_workspace(name).then(|| name.to_string())
            }
        }
        None if fs.entry(&path) == FsEntry::Missing => Some("default".to_string()),
        None => None,
    }
}

pub(crate) fn ini_value_from_text(
    content: &str,
    wanted_section: &str,
    wanted_key: &str,
) -> Option<String> {
    let mut section = String::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        if section != wanted_section || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == wanted_key {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}
