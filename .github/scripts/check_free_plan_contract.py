#!/usr/bin/env python3
"""Validate the invariants of the GitHub-Free/private production CI contract."""
from __future__ import annotations
from pathlib import Path
import json
import re
import sys
import tomllib

root = Path('.github')
wf = root / 'workflows'
errors: list[str] = []

# Rustup's environment selector takes precedence over checkout and runner
# defaults. Validate the selected compiler, not merely an installation command.
compiler_pin = None
minimum = None
try:
    pin_path = Path('rust-toolchain.toml')
    if pin_path.is_symlink() or not pin_path.is_file():
        raise ValueError
    with pin_path.open('rb') as pin_file:
        pin_bytes = pin_file.read(16 * 1024 + 1)
    if len(pin_bytes) > 16 * 1024:
        raise ValueError
    toolchain = tomllib.loads(pin_bytes.decode('utf-8')).get('toolchain')
    if not isinstance(toolchain, dict):
        raise ValueError
    channel = toolchain.get('channel')
    if not isinstance(channel, str) or not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', channel):
        raise ValueError
    compiler_pin = channel
except (OSError, ValueError):
    errors.append('compiler authority must be a regular bounded rust-toolchain.toml with an exact version')
if Path('rust-toolchain').exists() or Path('rust-toolchain').is_symlink():
    errors.append('compiler authority must not be shadowed by legacy rust-toolchain')

try:
    manifest_path = Path('Cargo.toml')
    if manifest_path.is_symlink() or not manifest_path.is_file():
        raise ValueError
    with manifest_path.open('rb') as manifest_file:
        manifest_bytes = manifest_file.read(256 * 1024 + 1)
    if len(manifest_bytes) > 256 * 1024:
        raise ValueError
    minimum = tomllib.loads(manifest_bytes.decode('utf-8'))['workspace']['package']['rust-version']
    if not isinstance(minimum, str) or not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', minimum):
        raise ValueError
except (OSError, ValueError, KeyError, TypeError):
    minimum = None
    errors.append('MSRV authority must be a regular bounded Cargo.toml with an exact version')

compiler_workflows = ('ci.yml', 'linux-early-access.yml', 'release.yml', 'nightly.yml', 'accessibility-native.yml', 'first-alpha.yml', 'windows-package-review.yml', 'windows-editor-native.yml', 'performance-trend.yml', 'real-agent-sessions.yml')
for workflow_name in compiler_workflows:
    workflow_text = (wf / workflow_name).read_text(encoding='utf-8')
    selectors = re.findall(r'(?m)^[ \t]*RUSTUP_TOOLCHAIN:[^\n]*$', workflow_text)
    expected_selectors = [f"  RUSTUP_TOOLCHAIN: '{compiler_pin}'"]
    # The explicit MSRV and dated nightly lanes have separately verified pins.
    # The semantic toolchain checker also verifies their exact step placement.
    if workflow_name == 'ci.yml':
        expected_selectors.append(f"          RUSTUP_TOOLCHAIN: '{minimum}'")
    elif workflow_name == 'nightly.yml':
        expected_selectors.extend(['      RUSTUP_TOOLCHAIN: nightly-2026-08-25'] * 3)
    if compiler_pin is None or selectors != expected_selectors:
        errors.append(f'{workflow_name} compiler selection must match the repository pin exactly once at workflow scope')
    if 'AUTOMEXIA_RUST_TOOLCHAIN' in workflow_text or 'rustup default' in workflow_text:
        errors.append(f'{workflow_name} compiler selection must use RUSTUP_TOOLCHAIN without changing runner defaults')

compiler_cache_initializer = r'''printf 'SCCACHE_GHA_VERSION=automexia-rust-%s-v2\n' "$RUSTUP_TOOLCHAIN" >> "$GITHUB_ENV"'''
# Every Linux job of CI that restores the compiler cache initializes the same
# generation itself, because a job cannot read another job's environment file.
compiler_cache_jobs = {
    'ci.yml': ('quality', 'native-ui', 'visual-baseline'),
    'linux-early-access.yml': ('quality',),
}
for workflow_name, cache_jobs in compiler_cache_jobs.items():
    cache_text = (wf / workflow_name).read_text(encoding='utf-8')
    # A job-level env expression cannot refer to env. Initialize the runner
    # environment before the cache action reads it, without clobbering the file.
    cache_lines = [line for line in cache_text.splitlines() if 'SCCACHE_GHA_VERSION' in line]
    ordered = bool(cache_jobs)
    for cache_job in cache_jobs:
        job_match = re.search(
            rf'(?ms)^  {re.escape(cache_job)}:\n(?P<body>.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)', cache_text
        )
        body = job_match.group('body') if job_match else ''
        setup = body.find(compiler_cache_initializer)
        startup = body.find('- name: Install checksum-verified compiler cache')
        ordered = ordered and 0 <= setup < startup
    if cache_lines != ['          ' + compiler_cache_initializer] * len(cache_jobs) or not ordered:
        errors.append(f'{workflow_name} compiler cache must initialize its selected-toolchain generation before startup')

EXPECTED_WORKFLOWS = {
    'accessibility-native.yml',
    'ci.yml',
    'dependency-watch.yml',
    'f5-openssh-assurance.yml',
    'linux-early-access.yml',
    'main-policy.yml',
    'nightly.yml',
    'release-train.yml',
    'release-freeze.yml',
    'release.yml',
    'train-pr-gate.yml',
    'runner-capacity-retry.yml',
    'first-alpha.yml',
    's1-assurance.yml',
    's2-assurance.yml',
    'windows-package-review.yml',
    'windows-editor-native.yml',
    'performance-trend.yml',
    'real-agent-sessions.yml',
    'install-channels.yml',
}
actual_workflows = {p.name for p in wf.iterdir() if p.is_file() and p.suffix in {'.yml', '.yaml'}}
if actual_workflows != EXPECTED_WORKFLOWS:
    errors.append(
        'workflow inventory drift: expected ' + repr(sorted(EXPECTED_WORKFLOWS)) +
        ', found ' + repr(sorted(actual_workflows))
    )

for forbidden in ('codeql.yml', 'codeql.yaml', 'release-drafter.yml', 'release-drafter.yaml', 'workflow-security.yml', 'workflow-security.yaml'):
    if (wf / forbidden).exists():
        errors.append(f'forbidden/stale workflow exists: .github/workflows/{forbidden}')

all_text = '\n'.join(p.read_text(encoding='utf-8') for p in sorted([*wf.glob('*.yml'), *wf.glob('*.yaml')]))
for needle, reason in [
    ('actions/attest@', 'private GitHub artifact attestations are paid-only'),
    ('actions/dependency-review-action@', 'private dependency review is paid-only'),
]:
    if needle in all_text:
        errors.append(f'{reason}: found {needle!r}')
# The one reviewed exception is the release train's smoke test of its GitHub App, whose
# private key may live only in the release-prepare environment; its own block below
# holds that use to a single job, a single environment name and a single secret.
REVIEWED_ENVIRONMENT_WORKFLOW = 'release-train.yml'
environment_text = '\n'.join(
    p.read_text(encoding='utf-8')
    for p in sorted([*wf.glob('*.yml'), *wf.glob('*.yaml')])
    if p.name != REVIEWED_ENVIRONMENT_WORKFLOW
)
if re.search(r'^\s*environment\s*:', environment_text, re.MULTILINE):
    errors.append('private GitHub environments are unavailable on the Free/private edition')

release = (wf/'release.yml').read_text(encoding='utf-8')
stable_selector = re.search(
    r'(?ms)^  authorize:\n.*?^    if: >-\n(?P<condition>.*?)^    runs-on:', release
)
if stable_selector is None or (
    "!startsWith(github.event.pull_request.head.ref, 'release/linux/') &&"
    not in stable_selector.group('condition')
):
    errors.append('stable release must exclude Linux Early Access before authorization')
required_release_fragments = [
    'types:', '- closed', "startsWith(github.event.pull_request.head.ref, 'release/')",
    'github.event.pull_request.head.repo.full_name == github.repository',
    "github.event.pull_request.merged == true", 'contents: write',
    'stable-release-${{ github.repository }}',
]
for fragment in required_release_fragments:
    if fragment not in release:
        errors.append(f'release workflow is missing required fragment: {fragment}')


if 'run-name: "Release gate · PR #' not in release:
    errors.append('release workflow must declare a deterministic human-readable run-name')
if re.search(r'^    name:.*\$\{\{\s*matrix\.', release, re.MULTILINE):
    errors.append('release job display names must not expose raw matrix expressions in skipped runs')
if not re.search(
    r"release-final-gate:\n(?:.*\n){0,18}?\s*- authorize\n(?:.*\n){0,18}?\s*if: \$\{\{ always\(\) && needs\.authorize\.result == 'success' \}\}",
    release,
    re.MULTILINE,
):
    errors.append('release-final-gate must depend on authorize and skip non-release PRs cleanly')

if release.count('contents: write') != 1:
    errors.append(f'release workflow must contain exactly one contents: write grant; found {release.count("contents: write")}')

if not re.search(r'^  publish:\n(?:.*\n){0,15}?    - reproducibility-linux$', release, re.MULTILINE):
    errors.append('release publication preparation must directly depend on reproducibility-linux')

linux_early_access = (wf/'linux-early-access.yml').read_text(encoding='utf-8')
if "      false && (github.event_name == 'workflow_dispatch' ||" not in linux_early_access:
    errors.append('retired external Linux publisher must remain disabled')
for fragment in (
    'workflow_dispatch:',
    "needs.authorize.outputs.publish == 'false'",
    "needs.authorize.outputs.publish == 'true'",
    'REHEARSAL-NOT-A-PUBLIC-RELEASE.txt',
    "startsWith(github.event.pull_request.head.ref, 'release/linux/')",
    'github.event.pull_request.head.repo.full_name == github.repository',
    'tools/ci/public_distribution.py check-policy',
    'tools/ci/public_distribution.py authorize-release',
    'permission-contents: write',
    'permission-administration: read',
    'repositories: automexia-releases',
    '--stage draft',
    '--stage published',
    'X-GitHub-Api-Version: 2026-03-10',
    'tools/ci/public_distribution.py verify-repository',
    'Protect main',
    'Protect release tags',
    'gh release verify "$tag"',
    'gh release verify-asset "$tag" "$asset"',
):
    if fragment not in linux_early_access:
        errors.append(f'Linux Early Access workflow is missing free-plan fragment: {fragment}')

ci = (wf/'ci.yml').read_text(encoding='utf-8')
expected_ci_triggers = """on:
  pull_request:
    branches: [main]
  push:
    branches: [main]
  workflow_dispatch:
"""
if ci.count(expected_ci_triggers) != 1:
    errors.append(
        'CI must remain the single automatic free hosted push/PR pipeline with '
        'an explicit manual dispatch option'
    )
if re.search(r'^\s*schedule:\s*$', ci, re.MULTILINE):
    errors.append('ordinary free hosted CI must not add a scheduled trigger')
for fragment in (
    'tools/ci/github_free_assurance.py check-policy',
    'tools/ci/validate_repository.py',
    "python3 -m unittest discover -s tools/ci -p 'test_*.py'",
    'PyYAML==6.0.3',
    'semgrep==1.175.0',
    "SHELLCHECK_VERSION: '0.11.0'",
    "SHELLCHECK_SHA256: 'b7af85e41cc99489dcc21d66c6d5f3685138f06d34651e6d34b42ec6d54fe6f6'",
    '"$RUNNER_TEMP/actionlint" -color -shellcheck "$RUNNER_TEMP/shellcheck"',
    'semgrep scan --config tools/ci/semgrep-rules.yml',
    'cargo-vet@0.10.2',
    'cargo vet --locked',
    "GITLEAKS_VERSION: '8.30.1'",
    "GITLEAKS_SHA256: '551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb'",
    'gitleaks_${GITLEAKS_VERSION}_linux_x64.tar.gz',
    'Scan introduced commits and working tree for secrets',
    'log_opts="${BASE_SHA}..${HEAD_SHA}"',
    'gitleaks git --redact --no-banner --timeout=900 --max-target-megabytes=16 --config .gitleaks.toml --log-opts="$log_opts"',
    'gitleaks dir --redact --no-banner --timeout=900 --max-target-megabytes=16 --config .gitleaks.toml .',
):
    if fragment not in ci:
        errors.append(f'CI is missing required GitHub-Free hosted assurance fragment: {fragment}')
if '--log-opts=--all' in ci:
    errors.append('ordinary CI must not rescan unresolved legacy history; use the explicit local history-audit command')
dependency_job = re.search(
    r'(?ms)^  dependency-security:\n(?P<body>.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)',
    ci,
)
if dependency_job is None or 'fetch-depth: 0' not in dependency_job.group('body'):
    errors.append('dependency-security must fetch complete history for its validated introduced-commit range')
# The ordinary Linux CI is three parallel jobs that share one resource envelope:
# quality compiles and tests the workspace, native-ui drives the built
# application under X11 and Wayland, and visual-baseline compares the reviewed
# raster baseline. Each one measures its own runner and restores its own cache.
linux_ci_jobs = {
    'quality': 'quality',
    'native-ui': 'native UI',
    'visual-baseline': 'visual baseline',
}
quality_body = None
for job_id, job_label in linux_ci_jobs.items():
    job_match = re.search(rf'(?ms)^  {re.escape(job_id)}:\n(?P<body>.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)', ci)
    if job_match is None or 'fetch-depth: 0' in job_match.group('body'):
        errors.append(f'{job_label} must keep the economical shallow checkout')
    if job_match is None:
        continue
    job_body = job_match.group('body')
    if job_id == 'quality':
        quality_body = job_body
    required_resource_environment = {
        'CARGO_PROFILE_DEV_DEBUG': "      CARGO_PROFILE_DEV_DEBUG: '0'",
        'CARGO_PROFILE_TEST_DEBUG': "      CARGO_PROFILE_TEST_DEBUG: '0'",
        'RUSTC_WRAPPER': '      RUSTC_WRAPPER: sccache',
        'SCCACHE_GHA_ENABLED': "      SCCACHE_GHA_ENABLED: 'true'",
    }
    for name, expected_assignment in required_resource_environment.items():
        assignments = re.findall(
            rf'(?m)^[ \t]*{re.escape(name)}:[^\n]*$',
            job_body,
        )
        if assignments != [expected_assignment]:
            errors.append(
                f'{job_label} resource envelope must keep exactly one job-level '
                f'{name} assignment'
            )
    # Build and test parallelism come from the runner that executes the job. A
    # fixed value would either starve the 2-CPU private runner or waste the
    # 4-CPU public one, so neither name may be assigned in the workflow; the
    # sizing helper owns the formula and its tests pin the small envelope.
    for name in ('CARGO_BUILD_JOBS', 'NEXTEST_TEST_THREADS'):
        if re.search(rf'(?m)^[ \t]*{name}:', job_body):
            errors.append(
                f'{job_label} resource envelope must size '
                f'{name} from the runner, not assign it in the workflow'
            )
    sizing_step = (
        '      - name: Size build and test parallelism from the runner\n'
        '        env:\n'
        '          # Optional repository variables that replace the measured values.\n'
        '          AUTOMEXIA_CI_BUILD_JOBS: ${{ vars.AUTOMEXIA_CI_BUILD_JOBS }}\n'
        '          AUTOMEXIA_CI_TEST_THREADS: ${{ vars.AUTOMEXIA_CI_TEST_THREADS }}\n'
        '        run: python tools/ci/runner_resources.py --github-env "$GITHUB_ENV"\n'
    )
    sizing_position = job_body.find(sizing_step)
    first_rust_use = job_body.find('- name: Install pinned Rust toolchain')
    if (
        job_body.count(sizing_step) != 1
        or job_body.count('tools/ci/runner_resources.py') != 1
        or not 0 <= sizing_position < first_rust_use
    ):
        errors.append(
            f'{job_label} resource envelope must size build and test parallelism '
            'once, before any Rust command'
        )
    compiler_cache_contract = {
        'reviewed compiler-cache Action': (
            'mozilla-actions/sccache-action@'
            'fc920bf0ec8de6ee65d409111f7ec508035751ba'
        ),
        'pinned compiler-cache release': 'version: v0.16.0',
        'compiler-cache step identity': 'id: sccache',
        'compiler-cache statistics': 'run: sccache --show-stats',
        'shared versioned Cargo source cache': (
            "cargo-sources-v1-${{ runner.os }}-${{ hashFiles('Cargo.lock') }}"
        ),
    }
    for label, token in compiler_cache_contract.items():
        if job_body.count(token) != 1:
            errors.append(f'{job_label} compiler cache must keep exactly one {label}')
    if re.search(r'(?m)^\s+target(?:/.*)?\s*$', job_body):
        errors.append(f'{job_label} compiler cache must not retain target build artifacts')
if quality_body is None:
    errors.append('quality job is missing')
else:
    clippy_position = quality_body.find(
        'run: cargo clippy --workspace --all-targets --all-features --locked -- -D warnings'
    )
    clean_position = quality_body.find('run: cargo clean')
    nextest_position = quality_body.find(
        'run: cargo nextest run --workspace --all-features --locked --profile ci'
    )
    cache_action_position = quality_body.find(
        'mozilla-actions/sccache-action@fc920bf0ec8de6ee65d409111f7ec508035751ba'
    )
    cache_stats_position = quality_body.find('run: sccache --show-stats')
    clean_commands = re.findall(
        r'(?m)^[ \t]*run:[ \t]*cargo clean[ \t]*$',
        quality_body,
    )
    if not (
        clippy_position >= 0
        and cache_action_position >= 0
        and cache_action_position < clippy_position
        and clean_commands == ['        run: cargo clean']
        and clean_position > clippy_position
        and nextest_position > clean_position
        and cache_stats_position > nextest_position
    ):
        errors.append(
            'quality resource envelope must reclaim Clippy artifacts before '
            'the all-feature Nextest build'
        )

# `cargo xtask test image-rendering` intentionally invokes Sugarloaf as a
# stand-alone package. Resolver v2 must not borrow display-backend features from
# the earlier workspace-wide build, so the test-only window dependency owns the
# Linux features needed by that real command.
sugarloaf_manifest_path = Path('sugarloaf/Cargo.toml')
try:
    sugarloaf_manifest = tomllib.loads(
        sugarloaf_manifest_path.read_text(encoding='utf-8')
    )
except (OSError, tomllib.TOMLDecodeError) as error:
    errors.append(f'image-rendering Linux platform contract is unreadable: {error}')
else:
    rio_window_dev = sugarloaf_manifest.get('dev-dependencies', {}).get('rio-window')
    required_linux_backends = {'x11', 'wayland'}
    configured_features = (
        set(rio_window_dev.get('features', []))
        if isinstance(rio_window_dev, dict)
        else set()
    )
    if not (
        isinstance(rio_window_dev, dict)
        and rio_window_dev.get('workspace') is True
        and required_linux_backends.issubset(configured_features)
    ):
        errors.append(
            'image-rendering Linux platform contract requires Sugarloaf\'s '
            'workspace rio-window dev-dependency with x11 and wayland features'
        )

# The same command later invokes rio-backend on its own. Its default feature
# graph enables the optional rio-window bridge, so each native backend must be
# forwarded to that dependency instead of only to rio-vt.
rio_backend_manifest_path = Path('rio-backend/Cargo.toml')
try:
    rio_backend_manifest = tomllib.loads(
        rio_backend_manifest_path.read_text(encoding='utf-8')
    )
except (OSError, tomllib.TOMLDecodeError) as error:
    errors.append(f'image-rendering rio-backend contract is unreadable: {error}')
else:
    backend_features = rio_backend_manifest.get('features', {})
    required_defaults = {'rio-window', 'x11', 'wayland'}
    configured_defaults = set(backend_features.get('default', []))
    required_forwarding = {
        'x11': {'rio-vt/x11', 'rio-window?/x11'},
        'wayland': {'rio-vt/wayland', 'rio-window?/wayland'},
    }
    if not required_defaults.issubset(configured_defaults):
        errors.append(
            'image-rendering rio-backend contract requires default rio-window, '
            'x11, and wayland features'
        )
    for backend, required_edges in required_forwarding.items():
        configured_edges = set(backend_features.get(backend, []))
        if not required_edges.issubset(configured_edges):
            errors.append(
                'image-rendering rio-backend contract requires '
                f'{backend} to forward into rio-vt and optional rio-window'
            )
# Ordinary PR CI stays on Linux apart from three standard-hosted native jobs:
# release-only Windows coverage, because the recorded non-regression baseline is
# MSVC, and one native compile check each for Windows and macOS, because only a
# native compiler sees the code behind cfg(windows) or cfg(target_os = "macos")
# and the dependencies scoped to those platforms.
HOSTED_NATIVE_JOBS = {
    'release-candidate-coverage': 'windows-2025',
    'windows-compile': 'windows-2025',
    'macos-compile': 'macos-26',
}
ci_jobs = {
    match.group('name'): match.group('body')
    for match in re.finditer(
        r'(?ms)^  (?P<name>[A-Za-z0-9_-]+):\n(?P<body>.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)',
        ci,
    )
}
for job_name, body in ci_jobs.items():
    runner = re.search(r'^    runs-on:\s*((?:windows|macos)-[^\s#]+)', body, re.MULTILINE)
    if runner and HOSTED_NATIVE_JOBS.get(job_name) != runner.group(1):
        errors.append(
            'only release-candidate-coverage, windows-compile and macos-compile may use a standard '
            'hosted Windows or macOS runner, each on its recorded runner; '
            f'{job_name} uses {runner.group(1)}'
        )

# The compile checks are the only pull-request proof that platform-specific code
# and platform-scoped dependencies build. Keep each native, unconditional and bounded.
for compile_job, check_name, runner_label, runner_boundary in (
    ('windows-compile', 'Windows compile check', 'windows-2025', 'the standard hosted Windows runner'),
    ('macos-compile', 'macOS compile check', 'macos-26', 'the standard hosted macOS runner'),
):
    compile_body = ci_jobs.get(compile_job, '')
    for required, boundary in (
        (f'    name: {check_name}\n', 'the required check name'),
        (f'    runs-on: {runner_label}\n', runner_boundary),
        ('    timeout-minutes: 75\n', 'its 75-minute timeout'),
        ('      contents: read\n', 'read-only permissions'),
        ('          persist-credentials: false\n', 'disabled credential persistence'),
        ('cargo check --workspace --all-targets --locked\n', 'a locked native workspace compile'),
    ):
        if required not in compile_body:
            errors.append(f'ci.yml {compile_job} is missing {boundary}')
    if re.search(r'(?m)^    (?:if|needs|continue-on-error):', compile_body):
        errors.append(
            f'ci.yml {compile_job} must run unconditionally, independently of other jobs, '
            'and must not ignore failure'
        )

# The pull request policy is the only automated enforcement of the contribution
# contract (title, sign-off, changelog, documentation, tests and protected-path
# review). It needs read access to pull-request reviews and nothing else.
pr_policy = ci_jobs.get('pr-policy', '')
for required, boundary in (
    ('    name: Pull request policy\n', 'the required check name'),
    ("    if: ${{ github.event_name == 'pull_request' }}\n", 'its pull-request-only trigger'),
    ('    runs-on: ubuntu-24.04\n', 'the GitHub-Free Ubuntu runner'),
    ('    timeout-minutes: 10\n', 'its 10-minute timeout'),
    ('      contents: read\n      pull-requests: read\n', 'read-only contents and pull-request permissions'),
    ('          fetch-depth: 0\n', 'full history for the base comparison'),
    ('          persist-credentials: false\n', 'disabled credential persistence'),
    ('--format-approvals', 'exact-head approval collection'),
    ('git show "$BASE_SHA:tools/ci/check_attribution.py"', 'the attribution check from the base commit'),
    ('          python3 "$tool"\n', 'the attribution check run'),
    ("PROTECTED_REVIEW_MODE: ${{ vars.AUTOMEXIA_PROTECTED_PATH_REVIEW || 'report' }}", 'its review-mode repository variable'),
    ("PROTECTED_MIN_APPROVALS: ${{ vars.AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS || '2' }}", 'its approval-count repository variable'),
):
    if required not in pr_policy:
        errors.append(f'ci.yml pr-policy is missing {boundary}')
if re.search(r'(?m)^    (?:needs|continue-on-error):', pr_policy):
    errors.append('ci.yml pr-policy must run independently of other jobs and must not ignore failure')

# A group named for the commit keeps a newer merge from cancelling the run that
# retests an older one; a newer push to a pull request still replaces its run.
if ("concurrency:\n  group: ci-${{ github.event.pull_request.number || github.sha }}\n"
        "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n") not in ci:
    errors.append('ci.yml must give every commit on main its own run that a newer merge cannot cancel')

nightly = (wf/'nightly.yml').read_text(encoding='utf-8')
if re.search(r'^\s*schedule:\s*$', nightly, re.MULTILINE):
    errors.append('deep/nightly assurance must be manual-only on the Free/private edition')

# The Free/private edition allows exactly three scheduled workflows, each reviewed
# and bounded below: a weekly, read-only performance trend that stops after an
# hour, a daily compile-free dependency audit that keeps one tracking issue, and the
# weekly release train, which for now only decides and reports.
# Every other workflow stays manual, event-driven or release-driven.
SCHEDULED_WORKFLOW = 'performance-trend.yml'
SCHEDULED_WORKFLOWS = ('dependency-watch.yml', SCHEDULED_WORKFLOW, 'release-train.yml')
for scheduled_path in sorted(wf.iterdir()):
    if (scheduled_path.suffix in {'.yml', '.yaml'} and scheduled_path.name not in SCHEDULED_WORKFLOWS
            and re.search(r'(?m)^\s*schedule:\s*$', scheduled_path.read_text(encoding='utf-8'))):
        errors.append(
            f'{scheduled_path.name} must not run on a schedule; only '
            + ' and '.join(SCHEDULED_WORKFLOWS) + ' may'
        )

scheduled = (wf/SCHEDULED_WORKFLOW).read_text(encoding='utf-8')
scheduled_live = '\n'.join(line for line in scheduled.splitlines() if not line.lstrip().startswith('#'))
scheduled_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', scheduled_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', scheduled_triggers.group('body')) if scheduled_triggers else ())
        != {'schedule', 'workflow_dispatch'}):
    errors.append('the scheduled performance trend must run only on its schedule and on manual dispatch')
scheduled_crons = re.findall(r"(?m)^\s*-\s*cron:\s*'([^']*)'\s*$", scheduled_live)
if (scheduled_live.count('cron:') != 1 or len(scheduled_crons) != 1
        or not re.fullmatch(r'[0-9]{1,2} [0-9]{1,2} \* \* [0-6]', scheduled_crons[0])):
    errors.append(
        'the scheduled performance trend must run at most weekly: exactly one cron '
        'with a fixed minute, hour and weekday'
    )
scheduled_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', scheduled_live)
if (re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', scheduled_jobs.group('body') if scheduled_jobs else '')
        != ['performance-trend']):
    errors.append('the scheduled performance trend must contain exactly one job')
for required, boundary in (
    ('concurrency:\n  group: performance-trend\n  cancel-in-progress: false\n', 'a single in-flight run'),
    ("    if: github.event_name == 'workflow_dispatch' || (vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != 'off'"
     " && format('{0}x', vars.AUTOMEXIA_SCHEDULED_PERFORMANCE) != '0x')\n",
     'its manual-dispatch exception and repository-variable pause switch'),
    ('    runs-on: ubuntu-24.04\n', 'the GitHub-Free Ubuntu runner'),
    ('    timeout-minutes: 60\n', 'its 60-minute hard timeout'),
    ('        persist-credentials: false\n', 'disabled credential persistence'),
    ("steps.history.outputs.state == 'fetched'", 'the guard that keeps an unread history from replacing the kept one'),
    ("steps.history.outputs.state == 'failed'", 'the failure when the recorded history could not be read'),
    ('python tools/ci/perf_trend.py run ', 'the same-run speedup rules'),
    ('python tools/ci/perf_trend.py assess ', 'the comparison with the recorded history'),
):
    if required not in scheduled_live:
        errors.append(f'the scheduled performance trend is missing {boundary}')
if not re.search(r'(?m)^permissions:\n  contents: read\n  actions: read(?: #[^\n]*)?\n(?!  )', scheduled_live):
    errors.append('the scheduled performance trend is missing read-only contents and actions permissions')
if re.search(
    r'(?m)^\s*(?:continue-on-error|environment):|\bsecrets\.|\bself-hosted\b'
    r'|\b(?:contents|actions|id-token|packages|pull-requests|issues|checks|statuses):\s*write',
    scheduled_live,
):
    errors.append('the scheduled performance trend must stay read-only, hosted and unable to ignore failures')

# The dependency watch: a daily RustSec audit that compiles nothing, so a yanked
# crate or new advisory is reported before it fails every open pull request.
watch = (wf/'dependency-watch.yml').read_text(encoding='utf-8')
watch_crons = re.findall(r"(?m)^\s*-\s*cron:\s*'([^']+)'\s*$", watch)
if len(watch_crons) != 1 or not re.fullmatch(r'[0-9]{1,2} [0-9]{1,2} \* \* \*', watch_crons[0]):
    errors.append('dependency watch must be scheduled exactly once a day')
for required, boundary in (
    ('  workflow_dispatch:\n', 'manual dispatch'),
    ('  pull_request:\n    branches: [main]\n    paths:\n      - .github/workflows/dependency-watch.yml\n',
     'a pull-request trigger limited to its own file'),
    ("    if: ${{ vars.AUTOMEXIA_DEPENDENCY_WATCH != 'off' }}\n", 'its repository-variable off switch'),
    ('    runs-on: ubuntu-24.04\n', 'the GitHub-Free Ubuntu runner'),
    ('    timeout-minutes: 15\n', 'its 15-minute timeout'),
    ('          persist-credentials: false\n', 'disabled credential persistence'),
    ('cargo-audit audit --deny warnings', 'the same warnings-denied RustSec audit that ci.yml runs'),
    ("if: ${{ github.event_name != 'pull_request' }}", 'issue changes skipped for pull requests'),
):
    if required not in watch:
        errors.append(f'dependency watch is missing {boundary}')
watch_live = '\n'.join(line for line in watch.splitlines() if not line.lstrip().startswith('#'))
if watch_live.count('issues: write') != 1 or re.search(
    r'\bcontents:\s*write\b|\bsecrets\.|^\s*(?:continue-on-error|environment):', watch_live, re.MULTILINE
):
    errors.append('dependency watch may only write its tracking issue and must not ignore failures or use secrets')
if re.search(r'\bcargo\s+(?:build|check|test|clippy|run|install|doc|bench)\b|\brustup\b|\bRUSTUP_TOOLCHAIN\b', watch_live):
    errors.append('dependency watch must stay compile-free')

# The release train: a Thursday preview and a Friday plan that decide and report, a
# Thursday start of the deep assurance workflow, a smoke test of its GitHub App, a prepare job that turns the owner's go-ahead into one bot-owned
# branch and one pull request, a Saturday rehearsal of that pull request whose outcome goes
# into one comment on the week's train issue, two jobs that try the settings of the previous
# release and of the rehearsed one against each other on each platform, and a report job that
# keeps the week's go/no-go report there. Later steps add cron lines and jobs, each in the same change as the reviewed
# values below, so the contract always describes the file.
RELEASE_TRAIN_CRONS = ('41 14 * * 4', '37 18 * * 4', '41 14 * * 5', '43 5 * * 6')
RELEASE_TRAIN_JOBS = ['plan', 'smoke', 'deep-assurance', 'prepare', 'decide-rehearse', 'rehearse',
                      'upgrade-inputs', 'upgrade', 'record', 'report']
train = (wf/'release-train.yml').read_text(encoding='utf-8')
train_live = '\n'.join(line for line in train.splitlines() if not line.lstrip().startswith('#'))
train_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', train_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', train_triggers.group('body')) if train_triggers else ())
        != {'schedule', 'workflow_dispatch', 'pull_request'}):
    errors.append('the release train must run only on its schedule, on manual dispatch and for changes to its own files')
train_crons = tuple(re.findall(r"(?m)^\s*-\s*cron:\s*'([^']*)'\s*$", train_live))
if train_live.count('cron:') != len(RELEASE_TRAIN_CRONS) or train_crons != RELEASE_TRAIN_CRONS:
    errors.append('the release train must run on exactly its reviewed cron lines: ' + ', '.join(RELEASE_TRAIN_CRONS))
train_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', train_live)
if (re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', train_jobs.group('body') if train_jobs else '')
        != RELEASE_TRAIN_JOBS):
    errors.append('the release train must contain exactly the ' + ', '.join(RELEASE_TRAIN_JOBS) + ' jobs, in that order')
train_off_switch = (
    "    if: ${{ (github.event_name != 'schedule' || ((github.event.schedule == '41 14 * * 4'"
    " || github.event.schedule == '41 14 * * 5')"
    " && (vars.AUTOMEXIA_RELEASE_TRAIN == 'plan-only' || vars.AUTOMEXIA_RELEASE_TRAIN == 'on')))"
    " && (github.event_name != 'pull_request'"
    " || github.event.pull_request.head.repo.full_name == github.repository)"
    " && (github.event_name != 'workflow_dispatch' || inputs.mode == 'plan' || inputs.mode == 'prepare') }}\n"
)
train_prepare_condition = (
    "    if: ${{ needs.plan.outputs.decision == 'prepare' && ((github.event_name == 'schedule'"
    " && github.event.schedule == '41 14 * * 5'"
    " && vars.AUTOMEXIA_RELEASE_TRAIN == 'on') || (github.event_name == 'workflow_dispatch'"
    " && inputs.mode == 'prepare' && inputs.now == '')) }}\n"
)
train_rehearsal_condition = (
    "    if: ${{ github.ref == 'refs/heads/main' && ((github.event_name == 'schedule'"
    " && github.event.schedule == '43 5 * * 6' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on')"
    " || (github.event_name == 'workflow_dispatch' && inputs.mode == 'rehearse')) }}\n"
)
# The whole job that starts the deep assurance, so that its one write can only ever start
# that workflow on the default branch.
train_deep_job = (
    '    name: Start the weekly deep assurance\n'
    "    if: ${{ github.event_name == 'schedule' && github.event.schedule == '37 18 * * 4'"
    " && vars.AUTOMEXIA_RELEASE_TRAIN == 'on' && vars.AUTOMEXIA_TRAIN_DEEP != 'off' }}\n"
    '    runs-on: ubuntu-24.04\n'
    '    timeout-minutes: 5\n'
    '    permissions:\n'
    '      actions: write\n'
    '    steps:\n'
    '      - name: Start Deep assurance on the default branch\n'
    '        shell: bash\n'
    '        env:\n'
    '          GH_TOKEN: ${{ github.token }}\n'
    '          BRANCH: ${{ github.event.repository.default_branch }}\n'
    '        run: |\n'
    '          set -euo pipefail\n'
    '          gh api --method POST "repos/$GITHUB_REPOSITORY/actions/workflows/nightly.yml/dispatches" \\\n'
    "            -f \"ref=$BRANCH\" -f 'inputs[scope]=all'\n"
    '          echo "Started Deep assurance (nightly.yml, scope all) on the default branch." >> "$GITHUB_STEP_SUMMARY"\n\n'
)
train_upgrade_matrix = (
    '    strategy:\n      fail-fast: false\n      matrix:\n        include:\n'
    '          - platform: linux-x64\n            runner: ubuntu-24.04\n'
    '          - platform: windows-x64\n            runner: windows-2025\n'
    '          - platform: macos\n            runner: macos-26\n'
    '    runs-on: ${{ matrix.runner }}\n'
)
train_report_condition = (
    "    if: ${{ always() && github.event_name != 'pull_request'"
    " && (needs.plan.result == 'success' || needs.decide-rehearse.result == 'success') }}\n"
)
train_report_write = (
    "          WRITE: ${{ (github.event_name == 'workflow_dispatch' && inputs.now == '')"
    " || (github.event_name == 'schedule' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on') }}\n"
)
# The whole job that builds the candidate, so nothing can be added to it: no secret, no
# other mode, no other commit, no other permission.
train_rehearse_job = (
    '    name: Rehearsal\n'
    '    needs: decide-rehearse\n'
    "    if: ${{ needs.decide-rehearse.outputs.decision == 'rehearse' }}\n"
    '    uses: ./.github/workflows/first-alpha.yml\n'
    '    permissions:\n      contents: read\n      actions: read\n'
    '    with:\n'
    '      version: ${{ needs.decide-rehearse.outputs.version }}\n'
    '      commit: ${{ needs.decide-rehearse.outputs.head }}\n'
    '      mode: rehearsal\n'
    '      acknowledgement: unsigned-first-alpha\n\n'
)
for required, boundary, *count in (
    ('  pull_request:\n    branches: [main]\n    paths:\n      - .github/workflows/release-train.yml\n'
     '      - tools/ci/release_train.py\npermissions:\n', 'a pull-request trigger limited to its own files'),
    ('concurrency:\n  group: release-train-${{ (github.event.schedule == \'43 5 * * 6\' || inputs.mode == \'rehearse\')'
     " && 'rehearsal' || 'plan' }}\n  cancel-in-progress: false\n",
     'one in-flight run per kind that never cancels, so a rehearsal does not hold up a plan'),
    (train_off_switch, 'its fail-safe repository-variable off switch that also skips fork pull requests'),
    (train_prepare_condition, 'a prepare job that never runs for a pull request or a simulated clock and, on a schedule, only when the variable is on'),
    (train_rehearsal_condition, 'a rehearsal that runs only from main, on its Saturday cron when the variable is on or on dispatch'),
    ('    needs: [decide-rehearse, rehearse]\n',
     'the record and upgrade input jobs depending on the decision and the rehearsal', 2),
    ('    name: Upgrade check inputs\n    needs: [decide-rehearse, rehearse]\n'
     "    if: ${{ needs.decide-rehearse.outputs.decision == 'rehearse' }}\n",
     'upgrade inputs prepared only after a rehearsal that succeeded'),
    ('    needs: [decide-rehearse, upgrade-inputs]\n', 'the platform checks waiting for the verified packages'),
    (train_upgrade_matrix, 'the upgrade check on its three standard hosted runners, none cancelling another'),
    ('    permissions:\n      contents: read\n      actions: read\n    steps:\n',
     'the two read permissions of the upgrade jobs', 2),
    ('python3 code/tools/ci/config_roundtrip.py "${args[@]}"',
     'both releases verified by the tool from the code checkout'),
    ('python code/tools/ci/config_roundtrip.py run ', 'the platform check run by the tool from the code checkout'),
    ("          MODE: ${{ vars.AUTOMEXIA_UPGRADE_GATE == 'block' && 'block' || 'warn' }}\n",
     'an upgrade check that only warns until the owner sets it to block'),
    ("    if: ${{ always() && needs.decide-rehearse.result == 'success' }}\n",
     'a record that runs after every outcome of a decided rehearsal'),
    ('python3 code/tools/ci/train_rehearsal.py "${args[@]}" | tee -a "$GITHUB_STEP_SUMMARY"',
     'the rehearsal decision written to the job summary'),
    ('python3 code/tools/ci/train_rehearsal.py record ', 'the outcome recorded by the tool from the code checkout'),
    ('          RESULT: ${{ needs.rehearse.result }}\n', 'the record told how the rehearsal ended'),
    ('    permissions:\n      contents: read\n      checks: read\n      pull-requests: read\n    steps:\n',
     'the rehearsal decision\'s three read-only permissions'),
    ('    permissions:\n      contents: read\n      actions: read\n      issues: write\n    steps:\n',
     'the record job\'s two read permissions and its one issue write'),
    ('    needs: plan\n', 'the prepare job depending on the plan'),
    ('permissions:\n  contents: read\nconcurrency:', 'read-only workflow permissions'),
    ('    permissions:\n      contents: read\n      actions: read\n      checks: read\n      issues: read\n'
     '      pull-requests: read\n    steps:\n', 'the plan job\'s five read-only permissions'),
    ('    permissions:\n      contents: read\n    steps:\n', 'the smoke and prepare jobs\' single read-only permission', 2),
    (train_report_condition, 'a report that runs after the preview, the plan or the rehearsal and never for a pull request'),
    (train_report_write, 'a train issue written only by the schedule with the variable on or by a dispatch without a simulated clock'),
    ('    needs: [plan, prepare, decide-rehearse, rehearse, record, upgrade]\n',
     'the report waiting for every job that feeds it'),
    ('          AUTOMEXIA_UPGRADE_GATE: ${{ vars.AUTOMEXIA_UPGRADE_GATE }}\n',
     'the report told whether the upgrade check blocks'),
    ('          if [ "$WRITE" != true ]; then\n            args+=(--dry-run)\n          fi\n',
     'a dry run of the report whenever it may not write'),
    ('python3 code/tools/ci/release_train.py collect ', 'the report\'s own collection of the facts'),
    ('python3 code/tools/ci/train_report.py "${args[@]}" | tee -a "$GITHUB_STEP_SUMMARY"',
     'the report built by the tool from the code checkout into the job summary'),
    ('    permissions:\n      contents: read\n      actions: read\n      checks: read\n      issues: write\n'
     '      pull-requests: read\n    steps:\n', 'the report job\'s four read permissions and its one issue write'),
    ('python3 "$tool" collect ', 'the collection of the repository facts'),
    ('python3 "$tool" "${args[@]}" | tee -a "$GITHUB_STEP_SUMMARY"', 'the decision written to the job summary'),
    ('          permission-administration: read\n', 'the smoke token limited to the Administration read permission'),
    ('          permission-contents: write\n          permission-pull-requests: write\n          permission-issues: write\n',
     'the prepare token limited to Contents, Pull requests and Issues write'),
    ('          owner: ${{ github.repository_owner }}\n          repositories: ${{ github.event.repository.name }}\n',
     'a token limited to this repository', 2),
    ('python3 code/tools/ci/train_prepare.py publish', 'the preparation run from the code checkout'),
    ('          ref: ${{ needs.plan.outputs.head }}\n', 'the preparation built from the commit the plan was made from'),
):
    if train_live.count(required) != (count[0] if count else 1):
        errors.append(f'the release train is missing {boundary}')
if (train_live.count('    runs-on: ubuntu-24.04\n') != 8 or train_live.count('    runs-on: ') != 9
        or train_live.count('    timeout-minutes: 10\n') != 5 or train_live.count('    timeout-minutes: 15\n') != 2
        or train_live.count('    timeout-minutes: 20\n') != 1 or train_live.count('    timeout-minutes: 5\n') != 1):
    errors.append('the release train jobs must run on the GitHub-Free Ubuntu runner, and the upgrade check on its '
                  'three standard hosted runners, with their reviewed timeouts')
if train_live.count('persist-credentials: false') != train_live.count('uses: actions/checkout@'):
    errors.append('the release train must disable credential persistence on every checkout')
if re.search(r'(?m)^\s*(?:continue-on-error|workflow_run|pull_request_target)\b|\bself-hosted\b|secrets:\s*inherit',
             train_live):
    errors.append('the release train must stay hosted, unable to ignore failures and free of privileged triggers')
train_split = re.split(r'(?m)^  (plan|smoke|deep-assurance|prepare|decide-rehearse|rehearse|upgrade-inputs|upgrade|record'
                       r'|report):\n',
                       train_live.split('\njobs:\n', 1)[-1])
train_job_texts = dict(zip(train_split[1::2], train_split[2::2]))
if set(train_job_texts) != set(RELEASE_TRAIN_JOBS):
    errors.append('the release train jobs could not be read')
else:
    write_grants = {name: re.findall(r'(?m)^\s*([a-z-]+):\s*write\b', text) for name, text in train_job_texts.items()}
    if (write_grants['plan'] or write_grants['smoke'] or write_grants['decide-rehearse'] or write_grants['rehearse']
            or write_grants['upgrade-inputs'] or write_grants['upgrade'] or write_grants['deep-assurance'] != ['actions']
            or write_grants['prepare'] != ['permission-contents', 'permission-pull-requests', 'permission-issues']
            or write_grants['record'] != ['issues'] or write_grants['report'] != ['issues']):
        errors.append('only the release train prepare job may write through its three App token permissions, '
                      'and only its record and report jobs may write issues')
    if re.findall(r'(?m)^\s*permission-(?!administration: read|contents: write|pull-requests: write|issues: write)',
                  train_live):
        errors.append('the release train may request no App permission beyond Administration read and the three prepare writes')
    if train_job_texts['deep-assurance'] != train_deep_job:
        errors.append('the release train deep assurance job may only start the deep assurance workflow, on its cron, '
                      'when the train is on and the owner has not turned it off')
    if train_job_texts['rehearse'] != train_rehearse_job:
        errors.append('the release train rehearsal job may only call the first-alpha rehearsal of the decided commit')
    for name, text in train_job_texts.items():
        if name not in ('record', 'report', 'deep-assurance') and re.search(r'(?m)^\s*permissions:\s*\n(?:\s+[a-z-]+: (?:read)\n)*\s+[a-z-]+: (?:write|admin)', text):
            errors.append(f'the release train {name} job may not widen its GITHUB_TOKEN permissions')
    for name in ('plan', 'deep-assurance', 'decide-rehearse', 'rehearse', 'upgrade-inputs', 'upgrade', 'record',
                 'report'):
        if re.search(r'(?m)^\s*environment\s*:|\bsecrets\b', train_job_texts[name]):
            errors.append(f'the release train {name} job may not use an environment or a secret')
    for name in ('smoke', 'prepare'):
        text = train_job_texts[name]
        if (len(re.findall(r'(?m)^    environment: release-prepare$', text)) != 1
                or len(re.findall(r'(?m)^\s*environment\s*:', text)) != 1
                or re.findall(r'\bsecrets\.([A-Za-z0-9_]+)', text) != ['AUTOMEXIA_RELEASE_APP_PRIVATE_KEY']):
            errors.append(
                f'only the release train smoke and prepare jobs may use the release-prepare environment and its one App '
                f'private key secret, once each ({name})'
            )

# The release freeze check: metadata only, from the base commit's tool, with read access alone,
# so a pull request cannot change the check that judges it and the check cannot change anything.
freeze_workflow = (wf/'release-freeze.yml').read_text(encoding='utf-8')
freeze_live = '\n'.join(line for line in freeze_workflow.splitlines() if not line.lstrip().startswith('#'))
freeze_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', freeze_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', freeze_triggers.group('body')) if freeze_triggers else ())
        != {'pull_request'}):
    errors.append('the release freeze check must run only for pull requests')
freeze_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', freeze_live)
if re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', freeze_jobs.group('body') if freeze_jobs else '') != ['freeze']:
    errors.append('the release freeze check must contain exactly the freeze job')
for required, boundary in (
    ('on:\n  pull_request:\n    branches: [main]\n'
     '    types: [opened, synchronize, reopened, labeled, unlabeled, ready_for_review]\npermissions:\n  contents: read\n',
     'a pull-request trigger on main for the changes that move a freeze and read-only permissions'),
    ('concurrency:\n  group: release-freeze-${{ github.event.pull_request.number }}\n  cancel-in-progress: true\n',
     'a concurrency group per pull request'),
    ('    name: Release freeze\n    if: ${{ vars.AUTOMEXIA_FREEZE_MODE != \'off\' }}\n    runs-on: ubuntu-24.04\n'
     '    timeout-minutes: 5\n    permissions:\n      contents: read\n      issues: read\n      pull-requests: read\n'
     '    steps:\n', 'its off switch, hosted runner, timeout and three read permissions'),
    ('          ref: ${{ github.event.pull_request.base.sha }}\n          path: trusted\n'
     '          persist-credentials: false\n', 'the tool from the base commit without persisted credentials'),
    ('          python3 "$tool" --event "$GITHUB_EVENT_PATH" ', 'the check reading the event file, not shell text'),
    ('          tool=trusted/tools/ci/train_freeze.py\n', 'the check run from the base commit'),
):
    if freeze_live.count(required) != 1:
        errors.append(f'the release freeze check is missing {boundary}')
if freeze_live.count('uses: actions/checkout@') != 1:
    errors.append('the release freeze check may check out only the base commit')
if re.search(r'(?m)^\s*(?:continue-on-error|environment|secrets):|\bsecrets\.|\bself-hosted\b|:\s*write\b'
             r'|pull_request_target|workflow_run|github\.event\.pull_request\.head|github\.head_ref',
             freeze_live):
    errors.append('the release freeze check must stay read-only, secret-free and never read the pull request\'s code')

# The release pull request gate: judges only train/ pull requests from this repository, from a
# trusted checkout of the base branch, with read access alone, so a pull request cannot change
# the check that judges it and the gate cannot change anything.
gate_workflow = (wf/'train-pr-gate.yml').read_text(encoding='utf-8')
gate_live = '\n'.join(line for line in gate_workflow.splitlines() if not line.lstrip().startswith('#'))
gate_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', gate_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', gate_triggers.group('body')) if gate_triggers else ())
        != {'pull_request'}):
    errors.append('the train pull request gate must run only for pull requests')
gate_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', gate_live)
if re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', gate_jobs.group('body') if gate_jobs else '') != ['gate', 'notes']:
    errors.append('the train pull request gate must contain exactly the gate and notes jobs')
gate_condition = (
    "    if: ${{ github.event.pull_request.head.repo.full_name == github.repository"
    " && startsWith(github.head_ref, 'train/') }}\n"
)
for required, boundary, *count in (
    ('on:\n  pull_request:\n    branches: [main]\npermissions:\n  contents: read\n', 'a pull-request trigger on main and read-only permissions'),
    ('concurrency:\n  group: train-pr-gate-${{ github.event.pull_request.number }}\n  cancel-in-progress: true\n',
     'a concurrency group per pull request'),
    ('          ref: ${{ github.event.pull_request.base.sha }}\n          path: trusted\n', 'a trusted checkout of the base commit in both jobs', 2),
    ('          ref: ${{ github.event.pull_request.head.sha }}\n          path: pr\n', 'the pull request checked out as data in both jobs', 2),
    ('python3 trusted/tools/ci/train_gate.py --root pr ', 'the gate run from the trusted checkout'),
    ('python3 trusted/tools/ci/release_notes.py --root pr check --version "${HEAD_REF#train/}"',
     'the strict notes check run from the trusted checkout'),
):
    if gate_live.count(required) != (count[0] if count else 1):
        errors.append(f'the train pull request gate is missing {boundary}')
if gate_live.count(gate_condition) != 2:
    errors.append('both train pull request gate jobs must skip other branches and fork pull requests')
if gate_live.count('    runs-on: ubuntu-24.04\n') != 2 or gate_live.count('    timeout-minutes: 10\n') != 2:
    errors.append('the train pull request gate jobs must run on the GitHub-Free Ubuntu runner with a 10-minute timeout')
if gate_live.count('persist-credentials: false') != gate_live.count('uses: actions/checkout@'):
    errors.append('the train pull request gate must disable credential persistence on every checkout')
if re.search(r'python3\s+pr/|\bcd\s+pr\b', gate_live):
    errors.append('the train pull request gate may not run code from the pull request')
if re.search(r'(?m)^\s*(?:continue-on-error|workflow_run|pull_request_target|environment)\b|\bself-hosted\b|\bsecrets\.|\b[a-z-]+:\s*write\b',
             gate_live):
    errors.append('the train pull request gate must be hosted, read-only, secret-free and unable to ignore failures')

# Main policy: the full CI run of a main commit can wait a long time for hosted
# runners. This second automatic workflow runs the cheap Python policy suite for
# every main commit on Linux only, so a bad merge is reported early. It compiles
# nothing.
main_policy = (wf/'main-policy.yml').read_text(encoding='utf-8')
main_policy_live = '\n'.join(line for line in main_policy.splitlines() if not line.lstrip().startswith('#'))
main_policy_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', main_policy_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', main_policy_triggers.group('body')) if main_policy_triggers else ())
        != {'push', 'workflow_dispatch', 'pull_request'}):
    errors.append('main policy must run only on pushes to main, manual dispatch and changes to its own file')
main_policy_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', main_policy_live)
if (re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', main_policy_jobs.group('body') if main_policy_jobs else '')
        != ['policy']):
    errors.append('main policy must contain exactly one job')
for required, boundary in (
    ('  push:\n    branches: [main]\n', 'its push trigger limited to main'),
    ('  pull_request:\n    branches: [main]\n    paths:\n      - .github/workflows/main-policy.yml\n',
     'a pull-request trigger limited to its own file'),
    ("concurrency:\n  group: main-policy-${{ github.event.pull_request.number || github.sha }}\n"
     "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n",
     'a concurrency group per commit that never cancels a main run'),
    ("    if: ${{ vars.AUTOMEXIA_MAIN_POLICY != 'off' }}\n", 'its repository-variable off switch'),
    ('    runs-on: ubuntu-24.04\n', 'the GitHub-Free Ubuntu runner'),
    ('    timeout-minutes: 15\n', 'its 15-minute timeout'),
    ('          persist-credentials: false\n', 'disabled credential persistence'),
    ('python3 .github/scripts/check_action_pins.py', 'the Action pin check'),
    ('python3 .github/scripts/check_free_plan_contract.py', 'the free-plan contract check'),
    ('python tools/ci/github_free_assurance.py check-policy', 'the assurance policy check'),
    ('python3 tools/ci/validate_repository.py', 'the repository validator'),
    ("python3 -m unittest discover -s tools/ci -p 'test_*.py'", 'the complete Python contract suite'),
):
    if required not in main_policy_live:
        errors.append(f'main policy is missing {boundary}')
if re.search(
    r'^\s*(?:continue-on-error|environment):|\bsecrets\.|\bself-hosted\b'
    r'|\b(?:contents|actions|id-token|packages|pull-requests|issues|checks|statuses):\s*write',
    main_policy_live,
    re.MULTILINE,
):
    errors.append('main policy must stay read-only, hosted and unable to ignore failures')
if re.search(r'\bcargo\b|\brustup\b|\bRUSTUP_TOOLCHAIN\b', main_policy_live):
    errors.append('main policy must stay compile-free')

# Runner capacity retry: a hosted macOS job that never receives a runner ends
# cancelled with no steps. A running workflow cannot re-run itself, so this small
# companion reacts to the finished CI run. It must stay a narrow, compile-free
# caller of the Actions API that never checks out or executes pull request code,
# so the one reviewed dangerous-trigger exception below remains safe.
capacity_retry = (wf/'runner-capacity-retry.yml').read_text(encoding='utf-8')
capacity_retry_live = re.sub(
    r' # zizmor: ignore\[[a-z-]+\][^\n]*', '',
    '\n'.join(line for line in capacity_retry.splitlines() if not line.lstrip().startswith('#')),
)
capacity_retry_triggers = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', capacity_retry_live)
if (set(re.findall(r'(?m)^  ([a-z_]+):\s*$', capacity_retry_triggers.group('body')) if capacity_retry_triggers else ())
        != {'workflow_run', 'workflow_dispatch'}):
    errors.append('runner capacity retry must run only after a CI, first-alpha or release train run and by manual dispatch')
capacity_retry_jobs = re.search(r'(?ms)^jobs:\n(?P<body>.*?)(?=^\S|\Z)', capacity_retry_live)
if (re.findall(r'(?m)^  ([A-Za-z0-9_-]+):\s*$', capacity_retry_jobs.group('body') if capacity_retry_jobs else '')
        != ['retry']):
    errors.append('runner capacity retry must contain exactly one job')
for required, boundary in (
    ('  workflow_run:\n    workflows: [CI, First alpha release, Release train]\n    types: [completed]\n',
     'a trigger limited to completed CI, first-alpha release and release train runs'),
    ('permissions: {}\n', 'an empty workflow-level permission set'),
    ('    permissions:\n      actions: write\n      checks: read\n      contents: read\n',
     'exactly the Actions write, checks read and contents read job permissions'),
    ("    if: ${{ vars.AUTOMEXIA_CI_CAPACITY_RETRY != 'off' && (github.event_name == 'workflow_dispatch' "
     "|| github.event.workflow_run.conclusion == 'failure' || github.event.workflow_run.conclusion == 'cancelled') }}\n",
     'its repository-variable off switch and failed-or-cancelled gate'),
    ('concurrency:\n  group: runner-capacity-retry-${{ github.event.workflow_run.id || inputs.run_id }}\n'
     '  cancel-in-progress: false\n', 'a concurrency group per inspected run that never cancels one'),
    ('    runs-on: ubuntu-24.04\n', 'the GitHub-Free Ubuntu runner'),
    ('    timeout-minutes: 10\n', 'its 10-minute timeout'),
    ('          persist-credentials: false\n', 'disabled credential persistence'),
    ("          APPLY: ${{ github.event_name == 'workflow_run' || inputs.apply }}\n",
     'automatic re-runs after CI and report-only manual dispatch by default'),
    ('python3 tools/ci/retry_unacquired_jobs.py "${arguments[@]}"', 'the reviewed decision script'),
):
    if required not in capacity_retry_live:
        errors.append(f'runner capacity retry is missing {boundary}')
if (
    capacity_retry.count('# zizmor: ignore[dangerous-triggers]') != 1
    or re.search(r'zizmor: ignore\[(?!dangerous-triggers\])', capacity_retry)
):
    errors.append('runner capacity retry may carry only its single reviewed dangerous-triggers exception')
if re.search(
    r'^\s*(?:ref|repository|path):|workflow_run\.head_|workflow_run\.pull_requests|pull_request\.head'
    r'|actions/download-artifact|actions/cache|\bsecrets\.|^\s*(?:continue-on-error|environment):|\bself-hosted\b'
    r'|\b(?:contents|id-token|packages|pull-requests|issues|statuses|deployments):\s*write',
    capacity_retry_live,
    re.MULTILINE,
):
    errors.append(
        'runner capacity retry must not check out or consume pull request code, artifacts or secrets, '
        'and must stay hosted and unable to ignore failures'
    )
if re.search(r'\bcargo\b|\brustup\b|\bRUSTUP_TOOLCHAIN\b', capacity_retry_live):
    errors.append('runner capacity retry must stay compile-free')
if not re.search(r'(?m)^name: CI$', ci):
    errors.append('runner capacity retry reacts to the CI workflow by name, so ci.yml must keep the name CI')
if not re.search(r'(?m)^name: First alpha release$', (wf/'first-alpha.yml').read_text(encoding='utf-8')):
    errors.append(
        'runner capacity retry reacts to the first-alpha build by name, '
        'so first-alpha.yml must keep the name First alpha release'
    )
if not re.search(r'(?m)^name: Release train$', (wf/'release-train.yml').read_text(encoding='utf-8')):
    errors.append(
        'runner capacity retry reacts to the release train by name, '
        'so release-train.yml must keep the name Release train'
    )

native_accessibility = (wf/'accessibility-native.yml').read_text(encoding='utf-8')
trigger = re.search(r'(?ms)^on:\n(?P<body>.*?)(?=^\S|\Z)', native_accessibility)
expected_trigger = ('workflow_call:\n    inputs:\n      ref:\n'
                    "        description: Commit to test; empty means the commit this run started from\n"
                    "        type: string\n        required: false\n        default: ''\n  workflow_dispatch:")
if not trigger or trigger.group('body').strip() != expected_trigger:
    errors.append('native accessibility assurance must remain manual or release-reusable only')
# Another Mac job may use the same matrix. It cannot stand in for missing AX
# runners, commands or bounds in the job that actually owns native AX evidence.
native_ax = re.search(r'(?ms)^  macos-ax:\n(?P<body>.*?)(?=^  [A-Za-z0-9_-]+:\n|\Z)', native_accessibility)
native_ax_body = native_ax.group('body') if native_ax else ''
for required in (
    '  contents: read', '    timeout-minutes: 15',
    '        runner: [macos-26, macos-26-intel]',
    '          persist-credentials: false',
    'cargo test -p accesskit_macos --lib --locked',
    'cargo run -p accesskit_macos --example native-accessibility-smoke --locked',
    'python tools/ci/check_accessibility_contract.py',
):
    owner = native_accessibility if required in (
        '  contents: read', '          persist-credentials: false',
    ) else native_ax_body
    if required not in owner:
        errors.append('native accessibility assurance missing required boundary: ' + required.strip())
if re.search(r'(?m)^\s*(?:continue-on-error|secrets|environment):|\b(?:contents|id-token|packages):\s*write|\bsecrets\.', native_accessibility):
    errors.append('native accessibility assurance must not bypass failures or use publishing credentials')
checkouts = re.findall(r'(?ms)^      - uses: actions/checkout@[^\n]+\n(.*?)(?=^      - |^\S|\Z)', native_accessibility)
if not checkouts or any(re.findall(r'(?m)^          persist-credentials: *([^\n]+)', checkout) != ['false']
                        for checkout in checkouts):
    errors.append('native accessibility assurance requires disabled credential persistence for every checkout')
if any(re.findall(r'(?m)^          ref: *([^\n]+)', checkout) != ['${{ inputs.ref || github.sha }}']
       for checkout in checkouts):
    errors.append('native accessibility assurance must test the commit its caller names')

contract = json.loads((root/'repository-protection.json').read_text(encoding='utf-8'))
if contract.get('mode') != 'github-free-private':
    errors.append('repository-protection.json mode must be github-free-private')
if contract.get('release', {}).get('trigger') != 'merged internal release/X.Y.Z pull request into main':
    errors.append('repository-protection.json release trigger contract drifted')

if errors:
    print('\n'.join(f'ERROR: {e}' for e in errors), file=sys.stderr)
    raise SystemExit(1)
print('GitHub-Free/private CI contract passed.')
