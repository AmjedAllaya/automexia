"""Mutations of actual source boundaries; native behavior is a separate test."""
import unittest

import check_prompt_discovery as policy


class PromptDiscoveryTests(unittest.TestCase):
    def test_current_boundaries(self):
        policy.validate(policy.sources())

    def test_loss_of_limits_cancellation_ownership_and_caller_is_rejected(self):
        for owner, before, after in [
            ("helper", "std::env::current_exe()", 'Some("unreviewed")'),
            ("helper", "cancellation.is_cancelled()", "false"),
            ("helper", "cancellation.is_cancelled()", "/* cancellation.is_cancelled() */ false"),
            ("helper", "start.elapsed() >= deadline", "false"),
            ("helper", "stop_and_reap(&mut child)", "drop(child)"),
            ("helper", "child.try_wait()", "None"),
            ("helper", "PeekNamedPipe", "blocking_read"),
            ("protocol", "const MAX_REQUEST: usize = 8192;", "const MAX_REQUEST: usize = 81920;"),
            ("protocol", "const MAX_RESPONSE: usize = 4096;", "const MAX_RESPONSE: usize = 40960;"),
            ("helper", "Duration::from_millis(1500)", "Duration::from_millis(15000)"),
            ("helper", "Duration::from_millis(10)", "Duration::from_millis(100)"),
            ("runtime", "super::prompt_discovery::refresh(", "missing_refresh("),
            ("runtime", "session.environment.hash(&mut hasher)", "session.title.hash(&mut hasher)"),
            ("context", "let kubernetes = if view.wsl.is_some()", "let kubernetes = if false"),
            ("parser", "max_depth: 32", "max_depth: 320"),
            ("parser", "max_depth: 32,", "/* max_depth: 32, */ max_depth: 320,"),
            ("parser", "max_events: 20_000", "max_events: 200_000"),
            ("parser", "max_documents: 1", "max_documents: 10"),
            ("parser", "const MAX_CONTEXTS: usize = 256;", "const MAX_CONTEXTS: usize = 2560;"),
            ("git", "const MAX_GIT_BYTES: usize = 4096;", "const MAX_GIT_BYTES: usize = 40960;"),
            ("git", "const MAX_ANCESTORS: usize = 64;", "const MAX_ANCESTORS: usize = 640;"),
            ("git", "WslFiles::bounded(distro, MAX_GIT_BYTES)", "WslFiles::new(distro)"),
            ("git", "FsEntry::Rejected => return None", "FsEntry::Rejected => continue"),
            ("git", "crate::guest::guest_path_of_drive(", "unmapped_drive("),
            ("git", "crate::kubernetes::is_wsl_session(session)", "true"),
            ("protocol", "            .git\n", "            .kubernetes\n"),
            ("helper", "metadata.file_attributes() & 0x400 == 0", "true"),
            ("guest", "pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;", "pub const MAX_CONFIG_BYTES: usize = 10240 * 1024;"),
            ("guest", "kubernetes::wsl_guest_entry(", "unrestricted_entry("),
            ("guest", "kubernetes::read_wsl_guest_text(", "unrestricted_read("),
            ("guest", "kubernetes::local_entry(&host)", "unchecked_entry(&host)"),
            ("guest", "kubernetes::read_local_text(&host, self.limit)", "unchecked_read(&host)"),
            ("guest", "drive_path(absolute).map(", "unmapped_path(absolute).map("),
            ("parser", "open_local_file(path)?", "unchecked_open(path)?"),
            ("parser", "limit as u64 + 1", "u64::MAX"),
            ("guest", "kubernetes::guest_home(session)", "host_home(session)"),
            ("guest", "kubernetes::is_wsl_session(session)", "true"),
            ("parser", "metadata.len() > limit as u64", "false"),
            ("parser", "0x0020_0000", "0"),
            ("parser", "wsl_guest_entry(path)", "unchecked_entry(path)"),
            ("protocol", "docker: request.docker", "docker: true"),
            ("protocol", "clouds: request.clouds", "clouds: true"),
            ("protocol", "terraform: request.terraform", "terraform: true"),
            ("protocol", "scopes.any()", "true"),
            ("protocol", "crate::guest::from_wsl_session(", "unscoped_providers("),
            ("protocol", "request.len() <= MAX_REQUEST", "true"),
            ("protocol", "guest::MAX_SELECTOR_BYTES", "usize::MAX"),
            ("protocol", "guest::SELECTORS.contains(", "unlisted_selector("),
            ("helper", "build_request(session, include_git, include_kubernetes)", "unbounded_request(session)"),
            ("helper", "retain_scopes(include_git, include_kubernetes)", "keep_all()"),
            ("helper", "result.is_well_formed()", "true"),
            ("guest", "pub const MAX_SELECTOR_BYTES: usize = 512;", "pub const MAX_SELECTOR_BYTES: usize = 5120;"),
            ("guest", "providers::docker_default(", "private_docker("),
            ("guest", "providers::aws_select(", "private_aws("),
            ("guest", "providers::azure_select(", "private_azure("),
            ("guest", "providers::gcp_select(", "private_gcp("),
            ("guest", "providers::terraform_select(", "private_terraform("),
            ("runtime", "devops::attach_guest_providers(", "unscoped_providers("),
        ]:
            with self.subTest(owner=owner, mutation=before):
                sources = policy.sources()
                self.assertIn(before, sources[owner])
                sources[owner] = sources[owner].replace(before, after)
                with self.assertRaises(ValueError):
                    policy.validate(sources)

    def test_provider_launch_logging_and_host_fallback_are_rejected(self):
        for owner, injection in [
            ("helper", 'Command::new("kubectl");'),
            ("helper", 'tracing::debug!("request");'),
            ("parser", "std::process::Command::new(program);"),
            ("git", "std::process::Command::new(program);"),
            ("protocol", "std::process::Command::new(program);"),
            ("guest", "std::process::Command::new(program);"),
            ("providers", "std::process::Command::new(program);"),
            ("protocol", 'println!("request");'),
            ("context", "kubernetes_context(host_home, true);"),
        ]:
            sources = policy.sources()
            sources[owner] = injection + sources[owner]
            with self.assertRaises(ValueError):
                policy.validate(sources)

    def test_helper_must_dispatch_before_startup(self):
        sources = policy.sources()
        sources["main"] = sources["main"].replace("prompt_discovery::dispatch_helper()", "removed_dispatch()") + "\nprompt_discovery::dispatch_helper()"
        with self.assertRaises(ValueError):
            policy.validate(sources)

    def test_console_must_dispatch_without_desktop_forwarding(self):
        sources = policy.sources()
        sources["console"] = sources["console"].replace("prompt_helper::dispatch_helper()", "removed_dispatch()") + "\nprompt_helper::dispatch_helper()"
        with self.assertRaises(ValueError):
            policy.validate(sources)

    def test_latency_and_progress_guards_cannot_be_removed(self):
        for owner, before, after in [
            ("runtime", "same_devops_context(&capsule.session, session)", "capsule.session == *session"),
            ("runtime", "self.devops_snapshot(session_id).is_some()", "false"),
            ("runtime", "!self.accepts_refresh(request)", "false"),
            ("runtime", "request.scope.any()", "true"),
            ("runtime", "self.discovery_scope() == request.scope", "true"),
            ("runtime", "let scope = runtime.discovery_scope();", "let scope = DiscoveryScope::default();"),
            ("runtime", "devops::detect_with_git(&request.session, request.scope.git)", "devops::detect(&request.session)"),
            ("runtime", "devops::detect_git_only(&request.session)", "devops::detect(&request.session)"),
            ("runtime", "if request.scope.devops", "if true"),
            ("runtime", "&& self.context_revision == request.context_revision", ""),
            ("runtime", "&& !request.cancellation.is_cancelled()", ""),
            ("runtime", "&& self.accepts(", "&& removed_acceptance("),
            ("runtime", "fn accepts_refresh(", "fn unchecked_refresh("),
            ("runtime", "publish_devops_progress(&request, &snapshot);", ""),
            ("renderer", "self.request_in_flight = self.refresh_pending", "self.request_in_flight = false"),
            ("renderer", "runtime::same_devops_context(previous, session)", "previous == session"),
        ]:
            with self.subTest(owner=owner, mutation=before):
                sources = policy.sources()
                self.assertIn(before, sources[owner])
                sources[owner] = sources[owner].replace(before, after)
                with self.assertRaises(ValueError):
                    policy.validate(sources)

    def test_progress_guard_must_precede_snapshot_publication(self):
        sources = policy.sources()
        prefix, progress = sources["runtime"].split("fn put_devops_progress(", 1)
        guard, publish = "!self.accepts_refresh(request)", "self.put_devops_snapshot("
        self.assertIn(guard, progress)
        self.assertIn(publish, progress)
        progress = progress.replace(guard, "ORDER_PLACEHOLDER", 1).replace(publish, guard, 1).replace("ORDER_PLACEHOLDER", publish, 1)
        sources["runtime"] = prefix + "fn put_devops_progress(" + progress
        with self.assertRaises(ValueError):
            policy.validate(sources)


if __name__ == "__main__":
    unittest.main()
