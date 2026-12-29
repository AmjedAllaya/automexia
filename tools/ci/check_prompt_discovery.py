"""Source-boundary guards supplement (never replace) native prompt regressions."""
from pathlib import Path
import re
from check_command_productivity import rust_code_without_comments_and_literals
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
OWNERS = {
    "helper": "apps/automexia-terminal/src/automexia/prompt_discovery.rs",
    "protocol": "automexia-devops/src/prompt_helper.rs",
    "console": "apps/automexia-terminal/src/bin/amx.rs",
    "main": "apps/automexia-terminal/src/main.rs",
    "runtime": "apps/automexia-terminal/src/automexia/runtime.rs",
    "parser": "automexia-devops/src/kubernetes.rs",
    "context": "automexia-devops/src/context.rs",
    "git": "automexia-devops/src/wsl_git.rs",
    "guest": "automexia-devops/src/guest.rs",
    "providers": "automexia-devops/src/providers.rs",
    "renderer": "apps/automexia-terminal/src/renderer/devops_status.rs",
}


def validate(sources: dict[str, str]) -> None:
    sources = {name: rust_code_without_comments_and_literals(source) for name, source in sources.items()}
    helper = sources["helper"].split("#[cfg(test)]", 1)[0]
    required = ["std::env::current_exe()", "Command::new(executable)", "cancellation.is_cancelled()",
                "start.elapsed() >= deadline", "stop_and_reap(&mut child)", "child.try_wait()",
                "MAX_RESPONSE", "PeekNamedPipe", "Stdio::null()"]
    required.extend([
        "const DEADLINE: Duration = Duration::from_millis(1500);",
        "const POLL: Duration = Duration::from_millis(10);",
    ])
    if any(token not in helper for token in required):
        raise ValueError("prompt helper lifecycle boundary changed")
    if re.findall(r"Command::new\s*\(\s*([^)]*?)\s*\)", helper) != ["executable"] or any(token in helper for token in ['println!', 'eprintln!', 'tracing::']):
        raise ValueError("prompt helper gained unreviewed launch or diagnostic authority")
    if any(token not in helper for token in ["helper_executable(&std::env::current_exe().ok()?)",
                                             "metadata.is_file()", "metadata.file_attributes() & 0x400 == 0"]):
        raise ValueError("prompt helper lost package-owned entrypoint selection")
    if any(token not in helper for token in ["build_request(session, include_git, include_kubernetes)",
                                             "retain_scopes(include_git, include_kubernetes)",
                                             "result.is_well_formed()"]):
        raise ValueError("prompt helper lost its bounded request builder or reply validation")
    protocol = sources["protocol"].split("#[cfg(test)]", 1)[0]
    if any(token not in protocol for token in ["pub const MAX_REQUEST: usize = 8192;",
                                               "pub const MAX_RESPONSE: usize = 4096;",
                                               "request.len() > MAX_REQUEST", "request.len() <= MAX_REQUEST",
                                               "bytes.len() <= MAX_RESPONSE", "guest::MAX_SELECTOR_BYTES",
                                               "guest::SELECTORS.contains("]):
        raise ValueError("prompt helper protocol limits changed")
    if any(token in protocol for token in ("println!", "eprintln!", "tracing::")):
        raise ValueError("prompt helper protocol gained unreviewed diagnostics")
    console = sources["console"]
    if console.index("prompt_helper::dispatch_helper()") > console.index("Command::new(executable)"):
        raise ValueError("console prompt helper forwards to the desktop")
    main = sources["main"]
    if main.index("prompt_discovery::dispatch_helper()") > main.index("panic::attach_handler()"):
        raise ValueError("prompt helper initializes application state")
    if "super::prompt_discovery::refresh(" not in sources["runtime"] or "session.environment.hash(&mut hasher)" not in sources["runtime"]:
        raise ValueError("prompt discovery lost its live caller or session identity")
    runtime = sources["runtime"].split("#[cfg(test)]", 1)[0]
    if "session.title.hash(&mut hasher)" in runtime or "same_devops_context(&capsule.session, session)" not in runtime:
        raise ValueError("mutable titles can restart passive discovery")
    if runtime.index("publish_devops_progress(&request, &snapshot)") > runtime.index("super::prompt_discovery::refresh("):
        raise ValueError("guest reads block initial context publication")
    progress = runtime.split("fn put_devops_progress(", 1)[1].split("fn publish_devops_failure", 1)[0]
    if any(token not in progress for token in ["!self.accepts_refresh(request)", "self.devops_snapshot(session_id).is_some()", "Freshness::Refreshing"]):
        raise ValueError("intermediate context lost stale-result or anti-flicker guards")
    if "fn accepts_refresh(" not in runtime:
        raise ValueError("context refresh lost its shared acceptance owner")
    acceptance = runtime.split("fn accepts_refresh(", 1)[1].split("fn register_refresh(", 1)[0]
    required_acceptance = ["request.scope.any()", "self.discovery_scope() == request.scope", "&& self.context_revision == request.context_revision", "&& !request.cancellation.is_cancelled()", "&& self.accepts(", "request.session.session_id", "request.operation_id", "request.capsule_revision"]
    if any(token not in acceptance for token in required_acceptance):
        raise ValueError("context refresh lost feature, revision, cancellation or session ownership")
    if any(token not in runtime for token in [
        "let scope = runtime.discovery_scope();",
        "devops::detect_with_git(&request.session, request.scope.git)",
        "devops::detect_git_only(&request.session)",
        "if request.scope.devops",
    ]):
        raise ValueError("Git-only discovery lost its scoped worker boundary")
    if progress.index("!self.accepts_refresh(request)") >= progress.index("self.put_devops_snapshot("):
        raise ValueError("context progress publication must follow request acceptance")
    renderer = sources["renderer"].split("#[cfg(test)]\nmod tests", 1)[0]
    if "self.request_in_flight = self.refresh_pending" not in renderer or "runtime::same_devops_context(previous, session)" not in renderer:
        raise ValueError("renderer discards progress or restarts title-only discovery")
    context = sources["context"].split("#[cfg(all(test", 1)[0]
    if "let kubernetes = if view.wsl.is_some()" not in context or "kubernetes_context(host_home" in context:
        raise ValueError("guest context can select the host cluster")
    for name in ["parser", "context", "git", "protocol", "guest", "providers"]:
        production = sources[name].split("#[cfg(test)]", 1)[0].split("#[cfg(all(test", 1)[0]
        if any(token in production for token in ["std::process", "Command::new", "std::net", ".spawn("]):
            raise ValueError("passive extension gained launch or network authority")
    git = sources["git"].split("#[cfg(test)]", 1)[0]
    for token in ["const MAX_GIT_BYTES: usize = 4096;", "const MAX_ANCESTORS: usize = 64;",
                  "crate::kubernetes::is_wsl_session(session)", "WslFiles::bounded(distro, MAX_GIT_BYTES)",
                  "FsEntry::Rejected => return None", "crate::guest::guest_path_of_drive("]:
        if token not in git:
            raise ValueError("WSL Git discovery lost its bounded guest filesystem boundary")
    compact_helper = re.sub(r"\s+", "", protocol)
    if any(token not in compact_helper for token in ["request.git.then(", "request.kubernetes.then(", "crate::wsl_git::from_wsl_session(",
                                                     "docker:request.docker", "clouds:request.clouds", "terraform:request.terraform",
                                                     "scopes.any()", "crate::guest::from_wsl_session("]):
        raise ValueError("WSL prompt discovery lost independent feature scopes")
    guest = sources["guest"].split("#[cfg(test)]", 1)[0]
    for token in ["pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;", "kubernetes::wsl_path(",
                  "kubernetes::wsl_guest_entry(", "kubernetes::read_wsl_guest_text(",
                  "kubernetes::local_entry(&host)", "kubernetes::read_local_text(&host, self.limit)",
                  "drive_path(absolute).map(", "pub const MAX_SELECTOR_BYTES: usize = 512;", "providers::docker_default(", "providers::aws_select(",
                  "providers::azure_select(", "providers::gcp_select(", "providers::terraform_select(",
                  "kubernetes::guest_home(session)", "kubernetes::is_wsl_session(session)"]:
        if token not in guest:
            raise ValueError("WSL guest provider discovery lost its bounded guest filesystem boundary")
    parser_source = sources["parser"]
    reader = parser_source.split("fn read_wsl_guest_text(", 1)[1].split("pub fn from_wsl_session(", 1)[0] if "fn read_wsl_guest_text(" in parser_source else ""
    if any(token not in reader for token in ["wsl_guest_entry(path)", "metadata.len() > limit as u64",
                                             "reparse_point(&metadata)", "0x0020_0000", "limit + 1"]):
        raise ValueError("WSL guest text reader lost its link, handle or size checks")
    local_reader = parser_source.split("fn read_local_text(", 1)[1].split("\n}\n", 1)[0] if "fn read_local_text(" in parser_source else ""
    if any(token not in local_reader for token in ["open_local_file(path)?", "len() > limit as u64", "limit as u64 + 1"]):
        raise ValueError("host-routed WSL drive reader lost its link or size checks")
    if "devops::attach_guest_providers(" not in runtime.split("if request.scope.devops {", 1)[-1].split("snapshot\n", 1)[0]:
        raise ValueError("guest provider discovery escaped the DevOps scope")
    parser = sources["parser"]
    for token in ["pub const MAX_BYTES: usize = 1024 * 1024;", "pub const MAX_FILES: usize = 16;",
                  "const MAX_CONTEXTS: usize = 256;", "max_depth: 32,", "max_documents: 1,",
                  "max_events: 20_000,", "max_merge_keys: 0,", "MergeKeyPolicy::Error"]:
        if token not in parser:
            raise ValueError("passive parser resource boundary changed")


def sources() -> dict[str, str]:
    return {name: (ROOT / relative).read_text(encoding="utf-8") for name, relative in OWNERS.items()}


if __name__ == "__main__":
    validate(sources())
    print("PASS: prompt discovery source boundaries")
