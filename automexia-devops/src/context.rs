use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use std::env;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use super::guest::Providers as GuestProviders;
use super::model::DevOpsSnapshot;
#[cfg(not(target_arch = "wasm32"))]
use super::model::{CloudContext, KubernetesContext, WslContext};
#[cfg(not(target_arch = "wasm32"))]
use super::providers::{self, FsEntry, ProviderFs};
use automexia_extension_api::SessionFacts;

const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_LABEL_CHARS: usize = 96;

pub fn detect(session: &SessionFacts) -> DevOpsSnapshot {
    detect_with_git(session, true)
}

pub fn detect_with_git(session: &SessionFacts, include_git: bool) -> DevOpsSnapshot {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (session, include_git);
        return DevOpsSnapshot::default();
    }

    #[cfg(not(target_arch = "wasm32"))]
    detect_native(session, include_git)
}

/// Git-only scope never reads kubeconfig, cloud/provider, or project metadata.
pub fn detect_git_only(session: &SessionFacts) -> DevOpsSnapshot {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = session;
        return DevOpsSnapshot::default();
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let view = session_view(session, None);
        DevOpsSnapshot {
            git_branch: view
                .wsl
                .is_none()
                .then(|| git_branch(view.cwd.as_deref()))
                .flatten()
                .map(|value| sanitize_label(&value)),
            ..DevOpsSnapshot::default()
        }
    }
}

/// Attach isolated guest discovery using the same domain classification owner.
#[cfg(not(target_arch = "wasm32"))]
pub fn attach_kubernetes_context(
    snapshot: &mut DevOpsSnapshot,
    context: Option<KubernetesContext>,
) {
    snapshot.production |= context.as_ref().is_some_and(|context| {
        looks_production(&context.context) || looks_production(&context.namespace)
    });
    snapshot.kubernetes = context;
}

/// Attach the guest's file-derived provider selections.
///
/// Native discovery already applied every explicit shell selector for the
/// session, exactly as for a native one; the guest result only fills the gap
/// beneath them:
///
/// - Docker and Terraform: an exported `DOCKER_CONTEXT`, the `DOCKER_HOST`
///   presence bit or `TF_WORKSPACE` (or any other value the snapshot already
///   holds) keeps its precedence over the guest file.
/// - Clouds: the guest selection already includes the same explicit selectors,
///   so it supplies a provider the snapshot lacks and enriches (for example,
///   adds the configured region to) an entry that names the same profile. An
///   entry naming a different profile came from a different authority and is
///   never replaced.
#[cfg(not(target_arch = "wasm32"))]
pub fn attach_guest_providers(
    snapshot: &mut DevOpsSnapshot,
    session: &SessionFacts,
    guest: GuestProviders,
) {
    attach_guest_docker(snapshot, session, guest.docker);
    for cloud in guest.clouds {
        attach_guest_cloud(snapshot, cloud);
    }
    if snapshot.terraform.is_none() {
        if let Some(label) = guest
            .terraform
            .map(|value| sanitize_label(&value))
            .filter(|value| !value.is_empty())
        {
            snapshot.production |= looks_production(&label);
            snapshot.terraform = Some(label);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn attach_guest_docker(
    snapshot: &mut DevOpsSnapshot,
    session: &SessionFacts,
    guest: Option<String>,
) {
    let Some(label) = guest
        .map(|value| sanitize_label(&value))
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    // With no home and no process environment this resolves explicit selectors only.
    if docker_context(session, None, None, false).is_some() {
        return;
    }
    snapshot.production |= looks_production(&label);
    snapshot.docker = Some(label);
}

#[cfg(not(target_arch = "wasm32"))]
fn cloud_rank(provider: &str) -> usize {
    ["AWS", "Azure", "GCP"]
        .iter()
        .position(|known| *known == provider)
        .unwrap_or(usize::MAX)
}

#[cfg(not(target_arch = "wasm32"))]
fn attach_guest_cloud(snapshot: &mut DevOpsSnapshot, cloud: CloudContext) {
    let cloud = CloudContext {
        provider: cloud.provider,
        profile: sanitize_label(&cloud.profile),
        region: sanitize_label(&cloud.region),
    };
    if cloud.profile.is_empty() {
        return;
    }
    snapshot.production |=
        looks_production(&cloud.profile) || looks_production(&cloud.region);
    match snapshot
        .clouds
        .iter()
        .position(|existing| existing.provider == cloud.provider)
    {
        Some(index) if snapshot.clouds[index].profile == cloud.profile => {
            snapshot.clouds[index] = cloud;
        }
        Some(_) => {}
        None => {
            // Keep the conventional AWS, Azure, GCP order for entries this
            // function adds; a leading project-defined selection stays first.
            let at = snapshot
                .clouds
                .iter()
                .position(|existing| {
                    cloud_rank(existing.provider) > cloud_rank(cloud.provider)
                })
                .unwrap_or(snapshot.clouds.len());
            snapshot.clouds.insert(at, cloud);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
struct SessionView {
    cwd: Option<PathBuf>,
    home: Option<PathBuf>,
    wsl: Option<WslContext>,

    /// The Automexia process environment belongs to the host process. Once a
    /// nested WSL shell is active it is not the Linux child's environment, so
    /// WSL discovery intentionally relies on local config files instead.
    use_process_env: bool,
}

#[cfg(not(target_arch = "wasm32"))]
fn detect_native(session: &SessionFacts, include_git: bool) -> DevOpsSnapshot {
    let host_home = dirs::home_dir();
    let view = session_view(session, host_home.as_deref());
    let cwd = view.cwd.as_deref();
    let home = view.home.as_deref();
    let project_context = project_automexia_context(cwd);
    let legacy_context = legacy_automexia_context(home, view.use_process_env);

    // Passive status discovery reads only bounded public local files and
    // session metadata. It never invokes WSL, a shell, or a provider CLI.
    let kubernetes = if view.wsl.is_some()
        || (cfg!(target_os = "windows") && crate::kubernetes::is_wsl_candidate(session))
    {
        // The application isolates guest-backed reads in a bounded helper.
        // Never substitute the host cluster while that result is unavailable.
        None
    } else {
        kubernetes_context(session, home).or_else(|| {
            project_context
                .as_ref()
                .and_then(kubernetes_from_automexia_json)
                .or_else(|| {
                    legacy_context
                        .as_ref()
                        .and_then(kubernetes_from_automexia_json)
                })
        })
    };

    let docker = docker_context(session, home, cwd, view.use_process_env)
        .or_else(|| {
            project_context
                .as_ref()
                .and_then(docker_from_automexia_json)
        })
        .or_else(|| legacy_context.as_ref().and_then(docker_from_automexia_json));

    let clouds = cloud_contexts(
        session,
        home,
        cwd,
        project_context.as_ref(),
        legacy_context.as_ref(),
        view.use_process_env,
    );

    let terraform = terraform_workspace(session, cwd, view.use_process_env)
        .or_else(|| {
            project_context
                .as_ref()
                .and_then(terraform_from_automexia_json)
        })
        .or_else(|| {
            legacy_context
                .as_ref()
                .and_then(terraform_from_automexia_json)
        });

    let git_branch = (include_git && view.wsl.is_none())
        .then(|| {
            git_branch(cwd)
                .or_else(|| project_context.as_ref().and_then(git_from_automexia_json))
                .or_else(|| legacy_context.as_ref().and_then(git_from_automexia_json))
        })
        .flatten();

    let user = session
        .shell_integration
        .then(|| session.shell_user.clone())
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| view.wsl.as_ref().map(|context| context.user.clone()))
        .or_else(|| {
            view.use_process_env
                .then(|| env::var("USERNAME").ok().or_else(|| env::var("USER").ok()))
                .flatten()
        })
        .map(|value| sanitize_label(&value));

    let environment = inherited_environment(session, view.use_process_env)
        .or_else(|| {
            project_context
                .as_ref()
                .and_then(environment_from_automexia_json)
        })
        .or_else(|| {
            legacy_context
                .as_ref()
                .and_then(environment_from_automexia_json)
        });

    let project = project_context
        .as_ref()
        .and_then(project_from_automexia_json)
        .or_else(|| {
            legacy_context
                .as_ref()
                .and_then(project_from_automexia_json)
        });

    let production = kubernetes
        .iter()
        .flat_map(|context| [&context.context, &context.namespace])
        .chain(docker.iter())
        .chain(terraform.iter())
        .chain(environment.iter())
        .chain(project.iter())
        .chain(
            clouds
                .iter()
                .flat_map(|cloud| [&cloud.profile, &cloud.region]),
        )
        .any(|value| looks_production(value));

    DevOpsSnapshot {
        wsl: view.wsl,
        kubernetes,
        docker: docker.map(|value| sanitize_label(&value)),
        clouds,
        terraform: terraform.map(|value| sanitize_label(&value)),
        git_branch: git_branch.map(|value| sanitize_label(&value)),
        // Local discovery reads files only; the changes marker is attached by an
        // application-owned, opt-in adapter.
        git_dirty: None,
        environment: environment.map(|value| sanitize_label(&value)),
        user,
        production,
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn session_view(session: &SessionFacts, host_home: Option<&Path>) -> SessionView {
    #[cfg(target_os = "windows")]
    {
        if let Some(view) = windows_wsl_session_view(session) {
            return view;
        }
        if crate::kubernetes::is_wsl_candidate(session) {
            // Partial guest identity cannot authorize host home/provider reads.
            return SessionView {
                cwd: None,
                home: None,
                wsl: None,
                use_process_env: false,
            };
        }
    }
    let home = native_session_home(session, host_home);
    // Inherited provider variables belong to the application's initial user.
    // A published different/cleared home must not borrow that user's context.
    let use_process_env = !session.environment.contains_key("HOME")
        || (home.is_some() && home.as_deref() == host_home);
    SessionView {
        cwd: session
            .cwd
            .clone()
            .filter(|path| crate::kubernetes::bounded_local_path(path)),
        home,
        wsl: None,
        use_process_env,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_session_home(
    session: &SessionFacts,
    host_home: Option<&Path>,
) -> Option<PathBuf> {
    #[cfg(windows)]
    if crate::kubernetes::windows_location_hints(session) {
        let value = |name: &str| {
            session
                .environment
                .get(name)
                .filter(|value| !value.is_empty())
        };
        // The Windows user home is separate from kubectl's first-existing-config
        // search. An unset exported HOME is normal in PowerShell.
        let home = value("USERPROFILE")
            .cloned()
            .or_else(|| {
                value("HOMEDRIVE")
                    .zip(value("HOMEPATH"))
                    .map(|(drive, path)| format!("{drive}{path}"))
            })
            .or_else(|| value("HOME").cloned());
        return home
            .map(PathBuf::from)
            .filter(|path| crate::kubernetes::bounded_local_path(path));
    }
    session
        .environment
        .get("HOME")
        .map(PathBuf::from)
        .or_else(|| host_home.map(Path::to_path_buf))
        .filter(|path| crate::kubernetes::bounded_local_path(path))
}

#[cfg(target_os = "windows")]
fn windows_wsl_session_view(session: &SessionFacts) -> Option<SessionView> {
    if !session.shell_integration {
        return None;
    }
    // `WSL_DISTRO_NAME` is published by the Bash/Zsh integration. Requiring it
    // avoids treating Git Bash or another POSIX-looking Windows shell as WSL.
    let distro = session
        .distro
        .as_ref()
        .filter(|value| !value.trim().is_empty())?;
    if session.shell_name.as_deref().is_some_and(|shell| {
        shell.eq_ignore_ascii_case("PowerShell")
            || shell.eq_ignore_ascii_case("CMD")
            || shell.eq_ignore_ascii_case("Command Prompt")
    }) {
        return None;
    }
    let user = sanitize_label(
        session
            .shell_user
            .as_deref()
            .filter(|value| !value.trim().is_empty())?,
    );
    let linux_cwd = session.cwd.as_ref()?.to_string_lossy().into_owned();
    if !linux_cwd.starts_with('/') {
        return None;
    }

    // Do not touch WSL UNC provider paths from discovery. Even a direct UNC
    // lookup can inherit unbounded provider/filesystem latency and stall the
    // single bounded extension worker. Shell-published distro/version metadata
    // provides the visible OS identity, /mnt/<drive> paths map directly to the
    // host filesystem for project discovery. Git reads belong to the isolated
    // guest helper even on mounted drives. Unmapped guest locations and
    // unavailable provider context never fall back to the host's identity.
    let distro_label = session
        .os_version
        .as_ref()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            session
                .distro
                .as_ref()
                .filter(|value| !value.trim().is_empty())
        })
        .cloned()
        .unwrap_or_else(|| distro.clone());

    let cwd = windows_path_from_wsl_mount(&linux_cwd);

    Some(SessionView {
        cwd,
        home: None,
        wsl: Some(WslContext {
            distro: distro_label,
            user,
        }),
        use_process_env: false,
    })
}

#[cfg(target_os = "windows")]
fn windows_path_from_wsl_mount(linux_path: &str) -> Option<PathBuf> {
    crate::guest::drive_path(linux_path).map(PathBuf::from)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn shell_selector(
    session: &SessionFacts,
    name: &str,
    use_process_env: bool,
) -> Option<String> {
    match session.environment.get(name) {
        // A complete frame publishes empty values to clear a previous shell.
        // Empty suppresses the Automexia process value for this key but lets
        // the next selector alias or local config file supply its own value.
        Some(value) => (!value.is_empty()).then(|| value.clone()),
        None => use_process_env.then(|| env::var(name).ok()).flatten(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn inherited_environment(
    session: &SessionFacts,
    use_process_env: bool,
) -> Option<String> {
    ["AUTOMEXIA_ENV", "ENVIRONMENT", "APP_ENV", "NODE_ENV"]
        .into_iter()
        .find_map(|name| {
            shell_selector(session, name, use_process_env)
                .filter(|value| !value.trim().is_empty())
        })
}

#[cfg(not(target_arch = "wasm32"))]
fn kubernetes_context(
    session: &SessionFacts,
    home: Option<&Path>,
) -> Option<KubernetesContext> {
    let paths = crate::kubernetes::local_paths(session, home);
    crate::kubernetes::from_files(&paths)
}

// Provider overrides follow the shell's working directory, never the GUI's
// launch directory. Reuse the local-only path authority shared with kubeconfig.
#[cfg(not(target_arch = "wasm32"))]
fn provider_path(path: PathBuf, cwd: Option<&Path>) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let resolved = if path.is_absolute() {
        path
    } else {
        // Reject Windows drive-relative and rooted-but-drive-less paths: their
        // meaning depends on hidden process state instead of the session cwd.
        if path.has_root()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::Prefix(_)))
        {
            return None;
        }
        cwd?.join(path)
    };
    crate::kubernetes::bounded_local_path(&resolved).then_some(resolved)
}

#[cfg(not(target_arch = "wasm32"))]
fn docker_config_root(
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<PathBuf> {
    let path = use_process_env
        .then(|| env::var_os("DOCKER_CONFIG"))
        .flatten()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".docker")))?;
    provider_path(path, cwd)
}

#[cfg(not(target_arch = "wasm32"))]
fn docker_context(
    session: &SessionFacts,
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<String> {
    if let Some(value) = shell_selector(session, "DOCKER_CONTEXT", use_process_env) {
        if !value.trim().is_empty() {
            return Some(value);
        }
    }
    // Only a presence bit crosses shell metadata. The endpoint itself is not
    // retained or displayed and cannot grant network authority.
    let endpoint_selected = session
        .environment
        .get("DOCKER_HOST_PRESENT")
        .map(|value| value == "1")
        .unwrap_or_else(|| {
            use_process_env
                && env::var_os("DOCKER_HOST").is_some_and(|value| !value.is_empty())
        });
    if endpoint_selected {
        return Some("default".to_string());
    }

    let root = docker_config_root(home, cwd, use_process_env)?;
    providers::docker_default(&LocalFs, &root)
}

#[cfg(not(target_arch = "wasm32"))]
fn cloud_contexts(
    session: &SessionFacts,
    home: Option<&Path>,
    cwd: Option<&Path>,
    project_context: Option<&Value>,
    legacy_context: Option<&Value>,
    use_process_env: bool,
) -> Vec<CloudContext> {
    let mut contexts: Vec<CloudContext> = [
        aws_context(session, home, cwd, use_process_env),
        azure_context(session, home, cwd, use_process_env),
        gcp_context(session, home, cwd, use_process_env),
    ]
    .into_iter()
    .flatten()
    .collect();

    if let Some(selected) = project_context
        .and_then(cloud_from_automexia_json)
        .or_else(|| legacy_context.and_then(cloud_from_automexia_json))
    {
        contexts.retain(|candidate| candidate.provider != selected.provider);
        contexts.insert(0, selected);
    }
    contexts
}

#[cfg(not(target_arch = "wasm32"))]
fn aws_config_path(
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<PathBuf> {
    let path = use_process_env
        .then(|| env::var_os("AWS_CONFIG_FILE"))
        .flatten()
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".aws").join("config")))?;
    provider_path(path, cwd)
}

#[cfg(not(target_arch = "wasm32"))]
fn aws_context(
    session: &SessionFacts,
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<CloudContext> {
    let path = aws_config_path(home, cwd, use_process_env);
    providers::aws_select(session, use_process_env, path.as_ref(), &LocalFs)
}

#[cfg(not(target_arch = "wasm32"))]
fn azure_config_root(
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<PathBuf> {
    let path = use_process_env
        .then(|| env::var_os("AZURE_CONFIG_DIR"))
        .flatten()
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".azure")))?;
    provider_path(path, cwd)
}

#[cfg(not(target_arch = "wasm32"))]
fn azure_context(
    session: &SessionFacts,
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<CloudContext> {
    let root = azure_config_root(home, cwd, use_process_env);
    providers::azure_select(session, use_process_env, root.as_ref(), &LocalFs)
}

#[cfg(not(target_arch = "wasm32"))]
fn gcloud_config_root(
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<PathBuf> {
    if use_process_env {
        if let Some(root) = env::var_os("CLOUDSDK_CONFIG") {
            return provider_path(PathBuf::from(root), cwd);
        }
        #[cfg(target_os = "windows")]
        if let Some(appdata) = env::var_os("APPDATA") {
            if appdata.is_empty() {
                return None;
            }
            return provider_path(PathBuf::from(appdata).join("gcloud"), cwd);
        }
    }
    provider_path(home?.join(".config").join("gcloud"), cwd)
}

#[cfg(not(target_arch = "wasm32"))]
fn gcp_context(
    session: &SessionFacts,
    home: Option<&Path>,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<CloudContext> {
    let root = gcloud_config_root(home, cwd, use_process_env);
    providers::gcp_select(session, use_process_env, root, &LocalFs)
}

#[cfg(not(target_arch = "wasm32"))]
fn terraform_workspace(
    session: &SessionFacts,
    cwd: Option<&Path>,
    use_process_env: bool,
) -> Option<String> {
    let selected = use_process_env
        .then(|| env::var_os("TF_DATA_DIR"))
        .flatten()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| cwd.map(|cwd| cwd.join(".terraform")));
    let root = selected.and_then(|selected| provider_path(selected, cwd));
    providers::terraform_select(session, use_process_env, root, &LocalFs)
}

#[cfg(not(target_arch = "wasm32"))]
fn git_branch(cwd: Option<&Path>) -> Option<String> {
    let mut cursor = cwd?.to_path_buf();
    loop {
        let dot_git = cursor.join(".git");
        let head_path = match crate::kubernetes::local_entry(&dot_git) {
            crate::kubernetes::LocalEntry::Present(metadata) if metadata.is_dir() => {
                dot_git.join("HEAD")
            }
            crate::kubernetes::LocalEntry::Present(metadata) if metadata.is_file() => {
                let pointer = read_small_text(&dot_git)?;
                let value = pointer.trim().strip_prefix("gitdir:")?.trim();
                git_dir_pointer(&cursor, value, cfg!(windows)).join("HEAD")
            }
            crate::kubernetes::LocalEntry::Missing => {
                if !cursor.pop() {
                    return None;
                }
                continue;
            }
            _ => return None,
        };

        return git_head_label(&read_small_text(&head_path)?);
    }
}

/// Where a `.git` file's `gitdir:` pointer leads; a relative pointer is
/// relative to `base`, the directory holding the file.
///
/// Git run inside WSL writes an absolute `/mnt/<drive>/...` pointer for a
/// worktree or submodule on a Windows drive, which is `<drive>:\...` to the host.
/// With `mounted_drives` set (a Windows host) that spelling is translated, so
/// one repository shows its branch from both sides instead of resolving to a
/// path that does not exist.
#[cfg(not(target_arch = "wasm32"))]
fn git_dir_pointer(base: &Path, value: &str, mounted_drives: bool) -> PathBuf {
    if mounted_drives {
        if let Some(host) = crate::guest::drive_path(value) {
            return PathBuf::from(host);
        }
    }
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// The display label of a `HEAD` file: the branch name, or the abbreviated object
/// name of a detached `HEAD`. Anything else (a symbolic ref outside
/// `refs/heads`, garbage, or the `.invalid` stub that the reftable ref backend
/// leaves in `HEAD`, which cannot name a branch without reading the reftable
/// itself) has no label rather than a misleading one.
pub(crate) fn git_head_label(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        let branch = reference.trim_start().strip_prefix("refs/heads/")?;
        return (!branch.is_empty() && branch != ".invalid").then(|| branch.to_owned());
    }
    // SHA-1 and SHA-256 object names are the only detached forms.
    (matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| head[..8].to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn project_automexia_context(cwd: Option<&Path>) -> Option<Value> {
    let mut cursor = cwd?.to_path_buf();
    loop {
        let candidate = cursor.join(".automexia-context.json");
        match crate::kubernetes::local_entry(&candidate) {
            crate::kubernetes::LocalEntry::Present(metadata) if metadata.is_file() => {
                return read_json(&candidate);
            }
            crate::kubernetes::LocalEntry::Missing => {}
            _ => return None,
        }
        if !cursor.pop() {
            return None;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn legacy_automexia_context(home: Option<&Path>, use_process_env: bool) -> Option<Value> {
    let root = use_process_env
        .then(|| {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("APPDATA").map(PathBuf::from))
        })
        .flatten()
        .or_else(|| home.map(|home| home.join(".config")))?;
    read_json(&root.join("automexia").join("context.json"))
}

#[cfg(not(target_arch = "wasm32"))]
fn kubernetes_from_automexia_json(value: &Value) -> Option<KubernetesContext> {
    let nested = value
        .get("kubernetes")
        .or_else(|| value.get("kube"))
        .unwrap_or(value);
    let context = json_string(
        nested,
        &["kubernetesContext", "kubernetes_context", "context"],
    )?;
    let namespace =
        json_string(nested, &["namespace"]).unwrap_or_else(|| "default".to_string());
    Some(KubernetesContext {
        context: sanitize_label(&context),
        namespace: sanitize_label(&namespace),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn docker_from_automexia_json(value: &Value) -> Option<String> {
    let nested = value.get("docker").unwrap_or(value);
    json_string(nested, &["dockerContext", "docker_context", "context"])
}

#[cfg(not(target_arch = "wasm32"))]
fn terraform_from_automexia_json(value: &Value) -> Option<String> {
    let nested = value.get("terraform").unwrap_or(value);
    json_string(
        nested,
        &["terraformWorkspace", "terraform_workspace", "workspace"],
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn git_from_automexia_json(value: &Value) -> Option<String> {
    let nested = value.get("git").unwrap_or(value);
    json_string(nested, &["branch", "gitBranch", "git_branch"])
}

#[cfg(not(target_arch = "wasm32"))]
fn environment_from_automexia_json(value: &Value) -> Option<String> {
    json_string(value, &["environment", "env"])
}

#[cfg(not(target_arch = "wasm32"))]
fn project_from_automexia_json(value: &Value) -> Option<String> {
    json_string(value, &["project", "projectName", "project_name"])
}

#[cfg(not(target_arch = "wasm32"))]
fn cloud_from_automexia_json(value: &Value) -> Option<CloudContext> {
    let nested = value.get("cloud").unwrap_or(value);
    let provider_raw =
        json_string(nested, &["cloudProvider", "cloud_provider", "provider"])?;
    let profile = json_string(
        nested,
        &["cloudProfile", "cloud_profile", "profile", "account"],
    )
    .unwrap_or_default();
    let region = json_string(nested, &["cloudRegion", "cloud_region", "region"])
        .unwrap_or_default();
    if provider_raw.is_empty() && profile.is_empty() {
        return None;
    }
    let provider = match provider_raw.to_ascii_lowercase().as_str() {
        "aws" => "AWS",
        "azure" => "Azure",
        "gcp" | "google" => "GCP",
        _ => "Cloud",
    };
    Some(CloudContext {
        provider,
        profile: sanitize_label(&profile),
        region: sanitize_label(&region),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn json_string(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(result) = value.get(*key).and_then(Value::as_str) {
            if !result.trim().is_empty() {
                return Some(result.to_string());
            }
        }
        if let Some(result) = value
            .get("snapshot")
            .and_then(|snapshot| snapshot.get(*key))
            .and_then(Value::as_str)
        {
            if !result.trim().is_empty() {
                return Some(result.to_string());
            }
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn read_json(path: &Path) -> Option<Value> {
    let text = read_small_text(path)?;
    serde_json::from_str(&text).ok()
}

/// Local-file implementation of the provider seam: every entry check rejects
/// links, reparse points and non-local volumes, and reads are bounded.
#[cfg(not(target_arch = "wasm32"))]
struct LocalFs;

#[cfg(not(target_arch = "wasm32"))]
impl ProviderFs for LocalFs {
    type Path = PathBuf;
    const MAX_BYTES: usize = MAX_CONFIG_BYTES as usize;

    fn join(&self, base: &PathBuf, child: &str) -> PathBuf {
        base.join(child)
    }

    fn entry(&self, path: &PathBuf) -> FsEntry {
        match crate::kubernetes::local_entry(path) {
            crate::kubernetes::LocalEntry::Missing => FsEntry::Missing,
            crate::kubernetes::LocalEntry::Present(metadata) if metadata.is_file() => {
                FsEntry::File
            }
            crate::kubernetes::LocalEntry::Present(metadata) if metadata.is_dir() => {
                FsEntry::Directory
            }
            _ => FsEntry::Rejected,
        }
    }

    fn read(&self, path: &PathBuf) -> Option<String> {
        read_small_text(path)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_small_text(path: &Path) -> Option<String> {
    let file = crate::kubernetes::open_local_file(path)?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CONFIG_BYTES {
        return None;
    }

    let mut reader = file.take(MAX_CONFIG_BYTES + 1);
    let mut text = String::with_capacity(metadata.len() as usize);
    reader.read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_CONFIG_BYTES).then_some(text)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn sanitize_label(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(MAX_LABEL_CHARS));
    let mut count = 0usize;
    for character in input.chars() {
        if count >= MAX_LABEL_CHARS {
            break;
        }
        if character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            continue;
        }
        out.push(character);
        count += 1;
    }
    out.trim().to_string()
}

#[cfg(not(target_arch = "wasm32"))]
fn looks_production(value: &str) -> bool {
    value
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|token| {
            matches!(
                token.to_ascii_lowercase().as_str(),
                "prod" | "production" | "live"
            )
        })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::kubernetes::namespace_for_context as kube_namespace_for_context;

    fn session() -> SessionFacts {
        SessionFacts {
            session_id: 1,
            cwd: None,
            title: String::new(),
            distro: None,
            os_name: None,
            os_version: None,
            shell_name: Some("bash".into()),
            shell_user: Some("example".into()),
            shell_path: None,
            environment: Default::default(),
            shell_integration: true,
            shell_pid: 1,
        }
    }

    #[test]
    fn provider_paths_require_bounded_local_session_authority() {
        let temporary = tempfile::tempdir().unwrap();
        let cwd = temporary.path();
        assert_eq!(
            provider_path("relative".into(), Some(cwd)),
            Some(cwd.join("relative"))
        );
        assert_eq!(provider_path("relative".into(), None), None);
        for value in ["", "bad\npath", &"x".repeat(4097)] {
            assert_eq!(provider_path(value.into(), Some(cwd)), None);
        }
        #[cfg(windows)]
        for value in [
            r"\\fixture.invalid\share\config",
            r"\\?\UNC\fixture.invalid\share\config",
            r"\\.\pipe\fixture",
            r"C:relative",
            r"\rooted",
        ] {
            assert_eq!(provider_path(value.into(), Some(cwd)), None);
        }
        #[cfg(not(windows))]
        assert_eq!(
            provider_path("//fixture.invalid/config".into(), Some(cwd)),
            None
        );
    }

    #[test]
    fn git_pointers_resolve_to_host_spellings() {
        let base = Path::new("project");
        // Relative pointers are relative to the directory that holds the file.
        assert_eq!(
            git_dir_pointer(base, "../real-git", true),
            Path::new("project").join("../real-git")
        );
        assert_eq!(
            git_dir_pointer(base, "../real-git", false),
            Path::new("project").join("../real-git")
        );
        // WSL writes /mnt/<drive> pointers for a repository on a Windows drive;
        // a Windows host reads them at the drive path.
        assert_eq!(
            git_dir_pointer(base, "/mnt/c/work/main/.git/worktrees/wt", true),
            PathBuf::from("C:\\work\\main\\.git\\worktrees\\wt")
        );
        // Anything else absolute (and every pointer where drives are not mounted
        // under /mnt) is used as written.
        assert_eq!(
            git_dir_pointer(base, "/mnt/c/work/main/.git", false),
            PathBuf::from("/mnt/c/work/main/.git")
        );
        for unmapped in ["/home/dev/main/.git", "/mnt/wsl/x", "/mnt/c/../x"] {
            assert_eq!(
                git_dir_pointer(base, unmapped, true),
                PathBuf::from(unmapped)
            );
        }
    }

    #[test]
    fn git_pointer_does_not_follow_a_linked_directory() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let real_git_dir = root.path().join("real-git");
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&real_git_dir).unwrap();
        std::fs::write(real_git_dir.join("HEAD"), "ref: refs/heads/fixture\n").unwrap();
        let linked_git_dir = root.path().join("linked-git");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real_git_dir, &linked_git_dir).unwrap();
        #[cfg(windows)]
        crate::kubernetes::junction_for_test(&real_git_dir, &linked_git_dir).unwrap();
        std::fs::write(
            project.join(".git"),
            format!("gitdir: {}\n", linked_git_dir.display()),
        )
        .unwrap();

        assert_eq!(git_branch(Some(&project)), None);
        std::fs::write(project.join(".git"), "gitdir: ../real-git\n").unwrap();
        assert_eq!(git_branch(Some(&project)).as_deref(), Some("fixture"));
    }

    #[test]
    fn passive_directory_badges_do_not_follow_a_linked_parent() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let project = root.path().join("project");
        let real = root.path().join("real");
        for directory in [&home, &project, &real] {
            std::fs::create_dir(directory).unwrap();
        }
        let docker_link = home.join(".docker");
        let terraform_link = project.join(".terraform");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, &docker_link).unwrap();
            std::os::unix::fs::symlink(&real, &terraform_link).unwrap();
        }
        #[cfg(windows)]
        {
            crate::kubernetes::junction_for_test(&real, &docker_link).unwrap();
            crate::kubernetes::junction_for_test(&real, &terraform_link).unwrap();
        }
        let facts = session();
        assert_eq!(docker_context(&facts, Some(&home), None, false), None);
        assert_eq!(terraform_workspace(&facts, Some(&project), false), None);
    }

    #[test]
    fn kube_namespace_is_independent_of_yaml_mapping_order() {
        // Both forms are valid kubeconfig; hand-written files often put name first.
        for document in [
            "contexts:\n- context:\n    namespace: sandbox\n  name: fixture\n",
            "contexts:\n- name: fixture\n  context:\n    namespace: sandbox\n",
            "contexts: [{name: fixture, context: {namespace: sandbox}}]\n",
            r#"{"contexts":[{"name":"fixture","context":{"namespace":"sandbox"}}]}"#,
        ] {
            assert_eq!(
                kube_namespace_for_context(document, "fixture").as_deref(),
                Some("sandbox"),
            );
        }
    }

    #[test]
    fn kube_namespace_never_borrows_fields_from_another_section() {
        let document = "contexts:\n- context: {}\n  name: fixture\nusers:\n- name: fixture\n  user:\n    namespace: not-a-context\n";
        assert_eq!(
            kube_namespace_for_context(document, "fixture").as_deref(),
            Some("default"),
        );
        assert_eq!(kube_namespace_for_context(document, "absent"), None);
    }

    #[test]
    fn kube_namespace_decodes_quoted_labels_without_yaml_comments() {
        let document = "contexts:\n- context:\n    namespace: \"sandbox\" # local selection\n  name: 'fixture'\n";
        assert_eq!(
            kube_namespace_for_context(document, "fixture").as_deref(),
            Some("sandbox"),
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wsl_view_uses_explicit_metadata_instead_of_mutable_title_text() {
        let session = SessionFacts {
            session_id: 1,
            cwd: Some(PathBuf::from("/mnt/d/work tree")),
            title: "misleading native title D:/ignored".to_string(),
            distro: Some("Ubuntu-24.04".to_string()),
            os_name: None,
            os_version: Some("24.04".to_string()),
            shell_name: Some("bash".to_string()),
            shell_user: Some("alice".to_string()),
            shell_path: Some("/usr/bin/bash".to_string()),
            shell_integration: true,
            shell_pid: 42,
            environment: Default::default(),
        };
        let view = windows_wsl_session_view(&session).expect("explicit WSL view");
        assert_eq!(view.cwd.as_deref(), Some(Path::new(r"D:\work tree")));
        assert_eq!(view.wsl.expect("WSL identity").user, "alice");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn native_powershell_drive_title_is_not_wsl() {
        let title = "alice@devbox: D:/projects/automexia";
        let session = SessionFacts {
            session_id: 1,
            cwd: Some(PathBuf::from(r"D:\projects\automexia")),
            title: title.to_string(),
            // A nested WSL process may have left these terminal-scoped user
            // variables behind. The native drive title must still win.
            distro: Some("Ubuntu-24.04".to_string()),
            os_name: None,
            os_version: Some("24.04".to_string()),
            shell_name: Some("PowerShell".to_string()),
            shell_user: Some("alice".to_string()),
            shell_path: Some(
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_string(),
            ),
            shell_integration: true,
            shell_pid: 42,
            environment: Default::default(),
        };
        assert!(windows_wsl_session_view(&session).is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn native_command_prompt_never_inherits_a_stale_wsl_badge() {
        let session = SessionFacts {
            session_id: 1,
            cwd: Some(PathBuf::from(r"D:\projects\automexia")),
            title: "CMD - D:/fixture/automexia".to_string(),
            distro: Some("Ubuntu-24.04".to_string()),
            os_name: None,
            os_version: Some("24.04".to_string()),
            shell_name: Some("CMD".to_string()),
            shell_user: Some("alice".to_string()),
            shell_path: Some(r"C:\Windows\System32\cmd.exe".to_string()),
            shell_integration: true,
            shell_pid: 42,
            environment: Default::default(),
        };
        assert!(windows_wsl_session_view(&session).is_none());
    }

    #[test]
    fn passive_status_discovery_has_no_process_shell_or_provider_launch_authority() {
        let source = include_str!("context.rs")
            .split("#[cfg(all(test")
            .next()
            .expect("production source prefix");
        for forbidden in [
            "std::process",
            "Command::new",
            ".spawn(",
            "WSL_CONTEXT_PROBE_SCRIPT",
            "wsl_live_contexts",
            "--exec\", \"sh\", \"-c",
        ] {
            assert!(
                !source.contains(forbidden),
                "passive status discovery regained launch authority: {forbidden}"
            );
        }
    }
    #[test]
    fn existing_docker_config_root_implies_default_context() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let home = std::env::temp_dir().join(format!(
            "automexia-devops-docker-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(home.join(".docker")).unwrap();
        assert_eq!(
            docker_context(&session(), Some(&home), None, false).as_deref(),
            Some("default")
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn head_labels_name_branches_and_abbreviated_commits_only() {
        let sha1 = "0123456789abcdef0123456789abcdef01234567";
        let sha256 = format!("{sha1}{}", "89abcdef".repeat(3));
        for (head, expected) in [
            ("ref: refs/heads/main\n", Some("main")),
            (
                "ref: refs/heads/feature/login-form",
                Some("feature/login-form"),
            ),
            ("ref:refs/heads/no-space", Some("no-space")),
            (&format!("{sha1}\n"), Some("01234567")),
            (sha256.as_str(), Some("01234567")),
            ("ref: refs/heads/", None),
            ("ref: refs/heads/.invalid", None),
            ("ref: refs/tags/v1.0", None),
            ("ref: refs/remotes/origin/main", None),
            ("ref: HEAD", None),
            ("", None),
            ("not a head", None),
            ("0123", None),
            (&format!("{sha1}0"), None),
            (&format!("z{}", &sha1[1..]), None),
        ] {
            assert_eq!(git_head_label(head).as_deref(), expected, "{head:?}");
        }
    }

    #[test]
    fn guest_docker_default_fills_only_the_gap_beneath_explicit_selectors() {
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_docker(&mut snapshot, &session(), Some("desktop-linux".into()));
        assert_eq!(snapshot.docker.as_deref(), Some("desktop-linux"));
        assert!(!snapshot.production);

        // Docker's own precedence: an exported context or endpoint beats the file.
        for (name, value) in [
            ("DOCKER_CONTEXT", "shell-choice"),
            ("DOCKER_HOST_PRESENT", "1"),
        ] {
            let mut facts = session();
            facts.environment.insert(name.into(), value.into());
            let mut snapshot = DevOpsSnapshot {
                docker: docker_context(&facts, None, None, false),
                ..DevOpsSnapshot::default()
            };
            let before = snapshot.docker.clone();
            attach_guest_docker(&mut snapshot, &facts, Some("desktop-linux".into()));
            assert_eq!(snapshot.docker, before, "{name}");
        }

        // An explicitly cleared selector falls through to the guest file.
        let mut cleared = session();
        cleared
            .environment
            .insert("DOCKER_CONTEXT".into(), String::new());
        cleared
            .environment
            .insert("DOCKER_HOST_PRESENT".into(), "0".into());
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_docker(&mut snapshot, &cleared, Some("default".into()));
        assert_eq!(snapshot.docker.as_deref(), Some("default"));
    }

    #[test]
    fn guest_docker_absence_or_invalid_label_leaves_the_snapshot_untouched() {
        let mut snapshot = DevOpsSnapshot {
            docker: Some("from-project-file".into()),
            ..DevOpsSnapshot::default()
        };
        for guest in [None, Some(String::new()), Some("\u{7}\u{202e} ".into())] {
            attach_guest_docker(&mut snapshot, &session(), guest);
            assert_eq!(snapshot.docker.as_deref(), Some("from-project-file"));
        }
    }

    #[test]
    fn guest_docker_context_names_can_mark_production_and_are_sanitized() {
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_docker(&mut snapshot, &session(), Some("ssh-prod\u{7}-eu".into()));
        assert_eq!(snapshot.docker.as_deref(), Some("ssh-prod-eu"));
        assert!(snapshot.production);
    }

    fn guest_cloud(provider: &'static str, profile: &str, region: &str) -> CloudContext {
        CloudContext {
            provider,
            profile: profile.into(),
            region: region.into(),
        }
    }

    fn summary(snapshot: &DevOpsSnapshot) -> Vec<(&'static str, &str, &str)> {
        snapshot
            .clouds
            .iter()
            .map(|cloud| {
                (
                    cloud.provider,
                    cloud.profile.as_str(),
                    cloud.region.as_str(),
                )
            })
            .collect()
    }

    #[test]
    fn guest_clouds_supply_missing_providers_in_the_conventional_order() {
        let mut snapshot = DevOpsSnapshot {
            clouds: vec![guest_cloud("GCP", "explicit", "")],
            ..DevOpsSnapshot::default()
        };
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                clouds: vec![
                    guest_cloud("AWS", "default", "eu-west-1"),
                    guest_cloud("Azure", "fixture-subscription", ""),
                ],
                ..GuestProviders::default()
            },
        );
        assert_eq!(
            summary(&snapshot),
            [
                ("AWS", "default", "eu-west-1"),
                ("Azure", "fixture-subscription", ""),
                ("GCP", "explicit", ""),
            ]
        );
    }

    #[test]
    fn guest_cloud_enriches_the_same_profile_but_never_replaces_another() {
        let mut snapshot = DevOpsSnapshot {
            clouds: vec![
                guest_cloud("AWS", "prod", ""),
                guest_cloud("GCP", "chosen", ""),
            ],
            ..DevOpsSnapshot::default()
        };
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                clouds: vec![
                    guest_cloud("AWS", "prod", "us-east-2"),
                    // A different profile came from a different authority.
                    guest_cloud("GCP", "from-a-file", "europe-west1"),
                ],
                ..GuestProviders::default()
            },
        );
        assert_eq!(
            summary(&snapshot),
            [("AWS", "prod", "us-east-2"), ("GCP", "chosen", "")]
        );
    }

    #[test]
    fn guest_clouds_are_sanitized_and_can_mark_production() {
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                clouds: vec![
                    guest_cloud("AWS", "\u{7}\u{202e}", ""),
                    guest_cloud("Azure", "sub-prod\u{7}", ""),
                ],
                ..GuestProviders::default()
            },
        );
        assert_eq!(summary(&snapshot), [("Azure", "sub-prod", "")]);
        assert!(snapshot.production);
    }

    #[test]
    fn guest_terraform_fills_only_the_gap_beneath_an_existing_workspace() {
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                terraform: Some("staging".into()),
                ..GuestProviders::default()
            },
        );
        assert_eq!(snapshot.terraform.as_deref(), Some("staging"));
        assert!(!snapshot.production);
        // TF_WORKSPACE (already applied natively) beats the guest file.
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                terraform: Some("other".into()),
                ..GuestProviders::default()
            },
        );
        assert_eq!(snapshot.terraform.as_deref(), Some("staging"));
        let mut snapshot = DevOpsSnapshot::default();
        attach_guest_providers(
            &mut snapshot,
            &session(),
            GuestProviders {
                terraform: Some("live\u{7}".into()),
                ..GuestProviders::default()
            },
        );
        assert_eq!(snapshot.terraform.as_deref(), Some("live"));
        assert!(snapshot.production);
        let mut untouched = DevOpsSnapshot::default();
        attach_guest_providers(
            &mut untouched,
            &session(),
            GuestProviders {
                terraform: Some("\u{7}".into()),
                ..GuestProviders::default()
            },
        );
        assert_eq!(untouched, DevOpsSnapshot::default());
    }

    #[test]
    fn production_detection_uses_real_tokens() {
        assert!(looks_production("prod"));
        assert!(looks_production("cluster/prod-eu"));
        assert!(looks_production("payments_production"));
        assert!(looks_production("live.westeurope"));
        assert!(!looks_production("product-catalog"));
        assert!(!looks_production("productive"));
        assert!(!looks_production("staging"));
    }

    #[test]
    fn shell_selectors_switch_and_clear_without_host_provider_fallback() {
        let mut facts = session();
        facts
            .environment
            .insert("DOCKER_CONTEXT".into(), "team-one".into());
        assert_eq!(
            docker_context(&facts, None, None, false).as_deref(),
            Some("team-one")
        );
        facts
            .environment
            .insert("DOCKER_CONTEXT".into(), String::new());
        facts
            .environment
            .insert("DOCKER_HOST_PRESENT".into(), "1".into());
        assert_eq!(
            docker_context(&facts, None, None, false).as_deref(),
            Some("default")
        );
        facts
            .environment
            .insert("DOCKER_HOST_PRESENT".into(), "0".into());
        assert_eq!(docker_context(&facts, None, None, false), None);

        facts
            .environment
            .insert("AWS_PROFILE".into(), String::new());
        facts
            .environment
            .insert("AWS_DEFAULT_PROFILE".into(), "review".into());
        facts.environment.insert("AWS_REGION".into(), String::new());
        facts
            .environment
            .insert("AWS_DEFAULT_REGION".into(), "eu-west-1".into());
        let aws = aws_context(&facts, None, None, false).unwrap();
        assert_eq!(
            (aws.profile.as_str(), aws.region.as_str()),
            ("review", "eu-west-1")
        );
        facts
            .environment
            .insert("AWS_DEFAULT_PROFILE".into(), String::new());
        assert!(aws_context(&facts, None, None, false).is_none());

        facts
            .environment
            .insert("TF_WORKSPACE".into(), "sandbox".into());
        assert_eq!(
            terraform_workspace(&facts, None, false).as_deref(),
            Some("sandbox")
        );
        facts
            .environment
            .insert("TF_WORKSPACE".into(), String::new());
        assert_eq!(terraform_workspace(&facts, None, false), None);

        facts
            .environment
            .insert("AUTOMEXIA_ENV".into(), "development".into());
        assert_eq!(
            inherited_environment(&facts, false).as_deref(),
            Some("development")
        );
        facts
            .environment
            .insert("AUTOMEXIA_ENV".into(), String::new());
        facts
            .environment
            .insert("NODE_ENV".into(), "production".into());
        assert_eq!(
            inherited_environment(&facts, false).as_deref(),
            Some("production")
        );
        facts.environment.insert("NODE_ENV".into(), String::new());
        assert_eq!(inherited_environment(&facts, false), None);
    }

    #[test]
    fn explicit_guest_gcp_project_needs_no_host_config_but_azure_needs_a_profile() {
        let mut facts = session();
        facts
            .environment
            .insert("CLOUDSDK_CORE_PROJECT".into(), "fixture-project".into());
        facts
            .environment
            .insert("CLOUDSDK_COMPUTE_REGION".into(), "europe-west1".into());
        let gcp = gcp_context(&facts, None, None, false).unwrap();
        assert_eq!(
            (gcp.profile.as_str(), gcp.region.as_str()),
            ("fixture-project", "europe-west1")
        );
        facts
            .environment
            .insert("CLOUDSDK_ACTIVE_CONFIG_NAME".into(), "named".into());
        assert!(gcp_context(&facts, None, None, false).is_none());
        facts
            .environment
            .insert("CLOUDSDK_ACTIVE_CONFIG_NAME".into(), "NONE".into());
        assert!(gcp_context(&facts, None, None, false).is_some());
        facts
            .environment
            .insert("AZURE_CLOUD_NAME".into(), "AzureCloud".into());
        assert!(azure_context(&facts, None, None, false).is_none());
        facts
            .environment
            .insert("CLOUDSDK_CORE_PROJECT".into(), String::new());
        assert!(gcp_context(&facts, None, None, false).is_none());
    }

    #[test]
    fn project_metadata_without_cloud_keeps_legacy_cloud_selection() {
        let project: Value = serde_json::json!({"environment": "review"});
        let legacy: Value = serde_json::json!({"cloud": {"provider": "azure", "profile": "fixture-subscription"}});
        let clouds =
            cloud_contexts(&session(), None, None, Some(&project), Some(&legacy), false);
        assert_eq!(clouds.len(), 1);
        assert_eq!(clouds[0].provider, "Azure");
        assert_eq!(clouds[0].profile, "fixture-subscription");
    }

    #[test]
    fn nested_project_context_fields_are_supported() {
        let value: Value = serde_json::from_str(
            r#"{
                "project":"payments",
                "environment":"staging",
                "git":{"branch":"main"},
                "kubernetes":{"context":"aks-staging","namespace":"payments"},
                "docker":{"context":"desktop-linux"},
                "cloud":{"provider":"azure","profile":"Development Subscription","region":"westeurope"},
                "terraform":{"workspace":"staging"}
            }"#,
        )
        .unwrap();
        assert_eq!(
            docker_from_automexia_json(&value).as_deref(),
            Some("desktop-linux")
        );
        assert_eq!(
            terraform_from_automexia_json(&value).as_deref(),
            Some("staging")
        );
        assert_eq!(git_from_automexia_json(&value).as_deref(), Some("main"));
        assert_eq!(
            project_from_automexia_json(&value).as_deref(),
            Some("payments")
        );
        assert_eq!(
            environment_from_automexia_json(&value).as_deref(),
            Some("staging")
        );
        assert_eq!(
            kubernetes_from_automexia_json(&value).unwrap().namespace,
            "payments"
        );
        assert_eq!(cloud_from_automexia_json(&value).unwrap().provider, "Azure");
    }

    #[test]
    fn label_sanitizer_strips_controls_and_limits_length() {
        assert_eq!(sanitize_label("  dev\nops\t  "), "devops");
        assert_eq!(sanitize_label("safe\u{202e}label\u{2069}"), "safelabel");
        let long = "x".repeat(MAX_LABEL_CHARS + 20);
        assert_eq!(sanitize_label(&long).chars().count(), MAX_LABEL_CHARS);
    }
}
