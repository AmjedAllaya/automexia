#!/usr/bin/env python3
"""Owner-authorized first alpha: bounded identity, brand and publication checks.

This contract does not relax stable_release.py or claim native OS signing.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import struct
import tomllib

from release_identity import cargo_version, is_alpha, release_tag

ROOT = Path(__file__).resolve().parents[2]
REQUIRED_GATES = frozenset({
    'preflight', 'release-quality', 'native-platform-qa', 'verify-windows-final',
    'verify-macos-final', 'verify-linux-final', 'reproducibility-linux',
    'reproducibility-desktop',
})
DISPATCH_INPUTS = frozenset({'acknowledgement', 'version', 'mode'})
CALL_INPUTS = frozenset({'version', 'commit', 'channel', 'mode', 'acknowledgement'})
CALL_REQUIRED_INPUTS = frozenset({'version', 'commit', 'acknowledgement'})
CALL_OUTPUTS = frozenset({'version', 'commit', 'tree', 'bundle'})
SIGNING_SECRET = 'AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY'
BUILD_CONCURRENCY_PREFIX = 'first-alpha-build-'
EVIDENCE_JOB_ID = 'rehearsal-evidence'
UNTRUSTED_EXPRESSION = re.compile(r'\$\{\{\s*(inputs\b|github\.event\b|github\.head_ref\b|github\.actor\b)')
TARGETS = frozenset({
    'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc',
    'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu',
    'x86_64-apple-darwin', 'aarch64-apple-darwin',
})


def current_alpha(root: Path = ROOT) -> tuple[str, str]:
    """The alpha this checkout authorizes: the workspace version and its tag.

    The workspace version is the only hand-typed version, so a new weekly alpha
    needs no change here.
    """
    version = cargo_version(root)
    if not is_alpha(version):
        raise ValueError('the workspace version is not an alpha')
    return version, release_tag(version)


def __getattr__(name: str) -> str:
    # ALPHA_VERSION and ALPHA_TAG are derived on use, so importing this module
    # never reads the workspace manifest and a checkout without one still imports.
    if name == 'ALPHA_VERSION':
        return current_alpha()[0]
    if name == 'ALPHA_TAG':
        return current_alpha()[1]
    raise AttributeError(f'module {__name__!r} has no attribute {name!r}')


def validate_identity(version: str, tag: str, commit: str, root: Path = ROOT) -> None:
    if (version, tag) != current_alpha(root):
        raise ValueError('this workflow is restricted to the currently authorized alpha')
    if re.fullmatch(r'[0-9a-f]{40}', commit) is None:
        raise ValueError('a full immutable source commit is required')


def authorize(expected: str, actual: str, ref: str, acknowledgement: str, root: Path = ROOT) -> None:
    validate_identity(*current_alpha(root), expected, root)
    if actual != expected or ref != 'refs/heads/main':
        raise ValueError('publication must use the exact current main revision')
    if acknowledgement != 'unsigned-first-alpha':
        raise ValueError('explicit unsigned-first-alpha acknowledgement required')


# Events that may start a build. `schedule` is the unattended train; a manual run
# is the owner's. A reusable-workflow call reports its caller's event, so a build
# called from either of those is accepted and one called from anything else is not.
SCHEDULED_EVENTS = frozenset({'schedule'})
MANUAL_EVENTS = frozenset({'workflow_dispatch'})
CHANNELS = frozenset({'alpha'})
MODES = frozenset({'release', 'rehearsal'})
# A rehearsal is the same pipeline with a different sink. Everything that tells it
# apart from a release is named here once: the manifest channel, the bundle artifact
# and the marker file inside it.
CHANNEL_BY_MODE = {'release': 'first-alpha', 'rehearsal': 'rehearsal'}
RELEASE_BUNDLE = 'release-signed-bundle'
REHEARSAL_BUNDLE_PREFIX = 'rehearsal-bundle-'
REHEARSAL_MARKER = 'REHEARSAL-NOT-A-PUBLIC-RELEASE.txt'
REHEARSAL_EVIDENCE_JOB = 'Record rehearsal evidence'


def authorize_event(event: str, actor: str, owner: str) -> None:
    """Fail closed: only the schedule and the repository owner's manual run may build.

    Messages are fixed text. A value from the event is never echoed, so it cannot
    smuggle a workflow command into the log.
    """
    if event in SCHEDULED_EVENTS:
        return
    if event in MANUAL_EVENTS:
        if not owner or not actor or actor.casefold() != owner.casefold():
            raise ValueError('a manual first-alpha run must be started by the repository owner')
        return
    raise ValueError('this event may not start a first-alpha build')


def bundle_name(mode: str, version: str) -> str:
    """The artifact that holds the signed bundle. A rehearsal never shares a release's name."""
    if mode == 'release':
        return RELEASE_BUNDLE
    if mode == 'rehearsal':
        return REHEARSAL_BUNDLE_PREFIX + version
    raise ValueError('unknown build mode')


def train_ref(root: Path = ROOT) -> str:
    """The one branch a rehearsal of this checkout's version may run from besides main."""
    return f'refs/heads/train/{current_alpha(root)[0]}'


def authorize_rehearsal(sha: str, ref: str, main: str, train: str, acknowledgement: str,
                        root: Path = ROOT) -> None:
    """A rehearsal builds the tip of main or of this version's train branch, nothing else.

    `main` and `train` are the tips the caller read from the remote; an empty `train`
    means the branch does not exist. Unlike a release, a rehearsal does not need to be
    main, so the next version can be proven on its branch before anything merges.
    """
    validate_identity(*current_alpha(root), sha, root)
    for tip in (main, train):
        if tip and re.fullmatch(r'[0-9a-f]{40}', tip) is None:
            raise ValueError('a remote branch tip is not a full commit hash')
    if ref == 'refs/heads/main':
        tip = main
    elif ref == train_ref(root):
        tip = train
    else:
        raise ValueError('a rehearsal runs from main or from the train branch of this version')
    if not tip or sha != tip:
        raise ValueError('a rehearsal must build the current tip of its branch')
    if acknowledgement != 'unsigned-first-alpha':
        raise ValueError('explicit unsigned-first-alpha acknowledgement required')


def authorize_candidate_rehearsal(commit: str, sha: str, ref: str, main: str, train: str, acknowledgement: str,
                                  root: Path = ROOT) -> None:
    """A rehearsal of the version's train branch tip, called from the tip of main.

    The weekly train rehearses a release pull request that has not merged, from a
    scheduled run, which can only start on the default branch. The caller therefore runs
    from the tip of main (`sha`, `ref`, `main`) while `commit` is the tip of the train
    branch named by the version at `commit` (`train`, which the caller read from the
    remote for `train_ref(root)`). `root` is a checkout of `commit`, so the version this
    run builds is read from the commit it builds, never from main.
    """
    for value in (commit, sha, main, train):
        if re.fullmatch(r'[0-9a-f]{40}', value or '') is None:
            raise ValueError('a candidate rehearsal needs full commit hashes for the candidate, the caller, main and the train branch')
    if ref != 'refs/heads/main' or sha != main:
        raise ValueError('a candidate rehearsal is called from the current tip of main')
    if commit != train:
        raise ValueError('a candidate rehearsal builds the current tip of the version train branch')
    validate_identity(*current_alpha(root), commit, root)
    if acknowledgement != 'unsigned-first-alpha':
        raise ValueError('explicit unsigned-first-alpha acknowledgement required')


def resolve_run(*, event: str, actor: str, owner: str, ref: str, sha: str, main: str,
                version: str = '', commit: str = '', channel: str = '', mode: str = '',
                acknowledgement: str, train: str = '', root: Path = ROOT) -> dict[str, str]:
    """Authorize one build request and return the identity every later job builds.

    Empty `version`, `commit`, `channel` and `mode` mean the defaults: the workspace
    version, the triggering commit, the alpha channel and release mode. A given value
    must match; it is never trusted to select something else. The one exception is a
    rehearsal of the tip of the version's train branch called from the tip of main, whose
    `root` is a checkout of that candidate commit (see `authorize_candidate_rehearsal`).
    """
    authorize_event(event, actor, owner)
    mode = mode or 'release'
    if mode not in MODES:
        raise ValueError('this workflow builds in release or rehearsal mode only')
    if (channel or 'alpha') not in CHANNELS:
        raise ValueError('this workflow builds the alpha channel only')
    if re.fullmatch(r'[0-9a-f]{40}', sha) is None:
        raise ValueError('the triggering commit is not a full commit hash')
    candidate = commit not in ('', sha)
    if candidate and mode != 'rehearsal':
        raise ValueError('a build covers exactly the triggering commit')
    current, tag = current_alpha(root)
    if version not in ('', current):
        raise ValueError('the requested version is not the workspace version of this commit')
    if mode == 'release':
        authorize(sha, main, ref, acknowledgement, root)
    elif candidate:
        authorize_candidate_rehearsal(commit, sha, ref, main, train, acknowledgement, root)
    else:
        authorize_rehearsal(sha, ref, main, train, acknowledgement, root)
    return {'commit': commit if candidate else sha, 'version': current, 'tag': tag, 'channel': 'alpha', 'mode': mode,
            'bundle': bundle_name(mode, current)}


def validate_results(results: dict) -> None:
    for name in REQUIRED_GATES:
        if not isinstance(results.get(name), dict) or results[name].get('result') != 'success':
            raise ValueError(f'required alpha gate did not pass: {name}')


def signing_disclosure() -> dict:
    return {'windows': 'unsigned', 'macos': 'ad-hoc; not notarized',
            'linux': 'unsigned packages', 'checksum_manifest': 'minisign'}


def verify_disclosure(manifest: dict, mode: str = 'release') -> None:
    """Check a manifest's identity and disclosures for the mode it claims to be built in.

    The default is release mode, so the owner's publisher refuses a rehearsal manifest
    without being told to; only the rehearsal's own checks ask for the other channel.
    """
    validate_identity(manifest.get('version'), manifest.get('tag'), str(manifest.get('source_commit') or ''))
    if mode not in CHANNEL_BY_MODE:
        raise ValueError('unknown build mode')
    if manifest.get('channel') != CHANNEL_BY_MODE[mode] or manifest.get('os_signing') != signing_disclosure():
        raise ValueError('alpha signing disclosure is missing or misleading')
    if not isinstance(manifest.get('branding'), dict) or manifest['branding'].get('stable_approval') is not False:
        raise ValueError('alpha must not claim stable branding approval')


def _bytes(path: Path, maximum: int = 8 * 1024 * 1024) -> bytes:
    if path.is_symlink() or not path.is_file() or path.stat().st_size > maximum:
        raise ValueError('release input must be a bounded regular file')
    data = path.read_bytes()
    if len(data) > maximum:
        raise ValueError('release input exceeded its byte limit')
    return data


def verify_brand(root: Path) -> dict:
    base = root / 'assets/brand'
    manifest = tomllib.loads(_bytes(base / 'ASSET-MANIFEST.toml', 64 * 1024).decode('utf-8'))
    source = _bytes(base / 'automexia-terminal-source-512.png')
    if hashlib.sha256(source).hexdigest() != manifest['source']['sha256']:
        raise ValueError('brand source digest mismatch')
    approval = manifest.get('first_alpha', {})
    current_alpha(root)  # the checkout must name an alpha for this approval to apply
    if approval.get('channel') != 'alpha' or approval.get('owner_authorized') is not True:
        raise ValueError('first-alpha brand authorization is missing')
    if approval.get('source_sha256') != manifest['source']['sha256']:
        raise ValueError('brand approval does not bind the source image')
    records = []
    for size in (16, 32, 48, 64, 128, 256, 512, 1024):
        path = base / 'png' / f'automexia-terminal-{size}.png'
        data = _bytes(path)
        if len(data) < 24 or data[:8] != b'\x89PNG\r\n\x1a\n' or data[12:16] != b'IHDR':
            raise ValueError('invalid platform PNG')
        if struct.unpack('>II', data[16:24]) != (size, size):
            raise ValueError('platform PNG dimensions do not match its name')
        records.append({'file': path.relative_to(root).as_posix(), 'sha256': hashlib.sha256(data).hexdigest()})
    ico = _bytes(base / 'automexia-terminal.ico')
    if len(ico) < 6 or ico[:4] != b'\0\0\1\0':
        raise ValueError('invalid Windows icon container')
    count = struct.unpack('<H', ico[4:6])[0]
    if not 1 <= count <= 64 or len(ico) < 6 + count * 16:
        raise ValueError('invalid Windows icon entries')
    sizes = set()
    for index in range(count):
        entry = ico[6 + index * 16:22 + index * 16]
        width, height = entry[0] or 256, entry[1] or 256
        length, offset = struct.unpack('<II', entry[8:16])
        if width != height or offset < 6 + count * 16 or not length or offset + length > len(ico):
            raise ValueError('invalid Windows icon bounds')
        sizes.add(width)
    if not {16, 32, 48, 256}.issubset(sizes):
        raise ValueError('Windows icon lacks required sizes')
    icns = _bytes(base / 'automexia-terminal.icns')
    if len(icns) < 8 or icns[:4] != b'icns' or struct.unpack('>I', icns[4:8])[0] != len(icns):
        raise ValueError('invalid macOS icon container')
    offset = 8
    while offset < len(icns):
        if offset + 8 > len(icns):
            raise ValueError('truncated macOS icon entry')
        length = struct.unpack('>I', icns[offset + 4:offset + 8])[0]
        if length < 8 or offset + length > len(icns):
            raise ValueError('invalid macOS icon bounds')
        offset += length
    for name, data in [('automexia-terminal.ico', ico), ('automexia-terminal.icns', icns)]:
        records.append({'file': 'assets/brand/' + name, 'sha256': hashlib.sha256(data).hexdigest()})
    return {'source_sha256': manifest['source']['sha256'], 'assets': records,
            'owner_authorized_alpha': True, 'stable_approval': False}


def validate_workflow(workflow: dict) -> None:
    jobs = workflow.get('jobs', {})
    if set(jobs.get('final-gate', {}).get('needs', [])) != REQUIRED_GATES:
        raise ValueError('alpha final gate must require every native and quality gate')
    targets = {item.get('target') for item in jobs['build']['strategy']['matrix']['include']}
    if targets != TARGETS:
        raise ValueError('alpha must build all six native targets')
    if 'publish-release' in jobs or workflow.get('permissions') != {'contents': 'read'}:
        raise ValueError('alpha CI prepares verified bundles; publication belongs to the owner CLI')
    if jobs['native-platform-qa'].get('uses') != './.github/workflows/accessibility-native.yml':
        raise ValueError('native QA must retain its existing owner')
    if jobs['native-platform-qa'].get('with') != {'ref': '${{ needs.preflight.outputs.commit }}'}:
        raise ValueError('native QA must test the commit this run builds')
    for job, command, condition in (
        ('verify-linux-final', 'tools/ci/test_packaged_shells.py', None),
        ('verify-linux-final', 'tools/ci/test_linux_distros.py', None),
        ('verify-macos-final', 'tools/ci/test_packaged_shells.py', None),
        ('verify-windows-final', 'tests/integration/windows-package-review.ps1', "matrix.arch == 'x86_64'"),
    ):
        steps = [step for step in jobs[job]['steps'] if command in step.get('run', '')]
        if len(steps) != 1 or steps[0].get('if') != condition or steps[0].get('continue-on-error', False):
            raise ValueError('alpha must exercise the shipped shell and settings resources')
    for name, dependencies in {
        'publish': {'preflight', 'package-windows', 'package-macos', 'package-linux', 'final-gate', 'reproducibility-linux'},
        'sign-release-bundle': {'publish', 'preflight'},
    }.items():
        if set(jobs[name].get('needs', [])) != dependencies:
            raise ValueError('publication/signing dependency chain drifted')
    for name, job in jobs.items():
        allowed = {'contents': 'read', 'actions': 'read'} if name == EVIDENCE_JOB_ID else {'contents': 'read'}
        if job.get('permissions', {'contents': 'read'}) != allowed:
            raise ValueError('alpha CI must never hold repository write or administration permissions')
    validate_callable_interface(workflow)
    validate_rehearsal_mode(workflow)


def _expression(value: object) -> str:
    return str(value).replace(' ', '')


def validate_callable_interface(workflow: dict) -> None:
    """The workflow is the one build pipeline for an owner dispatch and for the weekly caller.

    Both entry points start the same jobs. The run's event decides who may start it, inside
    the tested resolve action, so no trigger, job condition or literal can bypass that check.
    """
    triggers = workflow.get('on', workflow.get(True))
    if not isinstance(triggers, dict) or set(triggers) != {'workflow_dispatch', 'workflow_call'}:
        raise ValueError('the build is started by an owner dispatch or by a caller, never by another event')
    dispatch, call = triggers['workflow_dispatch'] or {}, triggers['workflow_call'] or {}
    dispatch_inputs, call_inputs = dispatch.get('inputs') or {}, call.get('inputs') or {}
    if set(dispatch_inputs) != DISPATCH_INPUTS or not dispatch_inputs['acknowledgement'].get('required'):
        raise ValueError('an owner dispatch takes the acknowledgement, a version and a mode')
    if any(dispatch_inputs[name].get('required') for name in DISPATCH_INPUTS - {'acknowledgement'}):
        raise ValueError('an owner dispatch defaults to the workspace version in release mode')
    if set(call_inputs) != CALL_INPUTS or any(
            bool(call_inputs[name].get('required')) != (name in CALL_REQUIRED_INPUTS) for name in CALL_INPUTS):
        raise ValueError('a caller states the version, commit and acknowledgement; channel and mode default')
    if any(spec.get('type') != 'string' for spec in (*dispatch_inputs.values(), *call_inputs.values())):
        raise ValueError('every build input is a string that the resolve action validates')
    secrets = call.get('secrets') or {}
    if set(secrets) != {SIGNING_SECRET} or secrets[SIGNING_SECRET].get('required'):
        raise ValueError('a caller passes only the optional signing key, by name')
    jobs = workflow['jobs']
    outputs = call.get('outputs') or {}
    if set(outputs) != CALL_OUTPUTS:
        raise ValueError('a caller receives the version, commit, tree and signed bundle name')
    for name in CALL_OUTPUTS:
        if _expression(outputs[name].get('value')) != '${{jobs.preflight.outputs.%s}}' % name:
            raise ValueError('a caller output must come from the authorized preflight identity')
        if name not in jobs['preflight'].get('outputs', {}):
            raise ValueError('preflight must publish the identity a caller receives')
    group = _expression((workflow.get('concurrency') or {}).get('group'))
    if (not group.startswith(BUILD_CONCURRENCY_PREFIX) or 'inputs.mode' not in group
            or 'inputs.version' not in group or (workflow.get('concurrency') or {}).get('cancel-in-progress')):
        raise ValueError('builds queue per mode and version under their own group and are never cancelled')
    for name, job in jobs.items():
        if 'github.actor' in str(job.get('if', '')):
            raise ValueError('who may start a build is decided by the resolve action, not a job condition')
        if str(job.get('secrets', '')).strip() == 'inherit':
            raise ValueError('a build never inherits the caller secrets')
    preflight = jobs['preflight']
    resolving = [step for step in preflight['steps'] if 'first_alpha.py resolve' in step.get('run', '')]
    if len(resolving) != 1:
        raise ValueError('preflight must authorize the run through the resolve action')
    if any('${{' in step.get('run', '') for step in preflight['steps']):
        raise ValueError('preflight passes every input through the environment, never into the shell text')
    for job in jobs.values():
        for step in job.get('steps', []):
            if UNTRUSTED_EXPRESSION.search(step.get('run', '')):
                raise ValueError('a request value or the actor must reach a script through the environment')


def _is_mode_condition(condition: object, mode: str) -> bool:
    return _expression(condition) == "${{needs.preflight.outputs.mode=='%s'}}" % mode


def validate_rehearsal_mode(workflow: dict) -> None:
    """A rehearsal shares every job with a release and differs only in key and destination."""
    jobs = workflow['jobs']
    signing = jobs['sign-release-bundle']
    if 'outputs' in signing:
        raise ValueError('the bundle name comes from preflight, so release and rehearsal cannot disagree')
    release_steps, rehearsal_steps = [], []
    for step in signing['steps']:
        text = json.dumps(step)
        reads_secret = 'secrets.' in text or 'vars.' in text or 'RELEASE_MINISIGN' in text
        if reads_secret:
            release_steps.append(step)
        if 'minisign -G' in step.get('run', ''):
            rehearsal_steps.append(step)
    if len(release_steps) != 1 or not _is_mode_condition(release_steps[0].get('if'), 'release'):
        raise ValueError('the release signing key may be read only by a step that runs in release mode')
    if len(rehearsal_steps) != 1 or not _is_mode_condition(rehearsal_steps[0].get('if'), 'rehearsal'):
        raise ValueError('a rehearsal signs with a key it generates, in a step that runs in rehearsal mode only')
    throwaway = rehearsal_steps[0]
    run = throwaway.get('run', '')
    if (json.dumps(throwaway).count('secrets.') or 'vars.' in json.dumps(throwaway) or 'RELEASE_MINISIGN' in run
            or 'rm -f "$key"' not in run or 'trap cleanup EXIT' not in run or 'bundle/rehearsal.minisign.key' in run):
        raise ValueError('the throwaway key must be generated outside the bundle and removed, with no release secret')
    uploads = [step for step in signing['steps'] if str(step.get('uses', '')).startswith('actions/upload-artifact@')]
    if len(uploads) != 1 or _expression(uploads[0]['with'].get('name')) != '${{needs.preflight.outputs.bundle}}':
        raise ValueError('the signed bundle is uploaded under the name preflight chose for this mode')
    paths = str(uploads[0]['with'].get('path', ''))
    if REHEARSAL_MARKER not in paths or 'bundle/rehearsal.minisign.pub' not in paths:
        raise ValueError('the rehearsal marker and public key must travel with the bundle')
    publish = jobs['publish']
    manifest_steps = [step for step in publish['steps'] if 'first_alpha.py manifest' in step.get('run', '')]
    if (len(manifest_steps) != 1 or '--mode "$BUILD_MODE"' not in manifest_steps[0]['run']
            or _expression(manifest_steps[0].get('env', {}).get('BUILD_MODE')) != '${{needs.preflight.outputs.mode}}'
            or REHEARSAL_MARKER not in manifest_steps[0]['run']):
        raise ValueError('the manifest channel and rehearsal marker follow the build mode')
    evidence = jobs.get(EVIDENCE_JOB_ID)
    if not isinstance(evidence, dict) or evidence.get('name') != REHEARSAL_EVIDENCE_JOB:
        raise ValueError('a rehearsal must record its evidence in a job of the expected name')
    condition = _expression(evidence.get('if'))
    if 'always()' not in condition or "needs.preflight.outputs.mode=='rehearsal'" not in condition:
        raise ValueError('the evidence job runs for every rehearsal, whatever failed, and never for a release')
    if set(evidence.get('needs', [])) != set(jobs) - {EVIDENCE_JOB_ID}:
        raise ValueError('the evidence job must wait for every other job')
    uploads = [step for step in evidence['steps'] if str(step.get('uses', '')).startswith('actions/upload-artifact@')]
    if (len(uploads) != 1 or uploads[0]['with'].get('retention-days') != 7
            or _expression(uploads[0]['with'].get('name')) != 'rehearsal-evidence-${{needs.preflight.outputs.version}}'):
        raise ValueError('rehearsal evidence is retained for seven days under a rehearsal name')
    if 'secrets.' in json.dumps(evidence):
        raise ValueError('the evidence job must not read secrets')
    resolving = [step for step in jobs['preflight']['steps'] if 'first_alpha.py resolve' in step.get('run', '')]
    if '--train "$train_commit"' not in resolving[0]['run'] or 'git ls-remote' not in resolving[0]['run']:
        raise ValueError('a rehearsal reads the train branch tip from the remote in preflight')
    if '--root "$source"' not in resolving[0]['run'] or 'git worktree add --detach' not in resolving[0]['run']:
        raise ValueError('a candidate rehearsal reads its version from the candidate checkout, not from main')


def validate_workflow_text(text: str) -> None:
    """Rules that need the file as written, because a parsed workflow cannot show a literal."""
    if re.search(r'\b\d+\.\d+\.\d+-alpha\b', text):
        raise ValueError('the workflow must not name a release version; it receives the version')
    names = set(re.findall(r'\bsecrets\.([A-Za-z0-9_]+)', text))
    if names - {SIGNING_SECRET}:
        raise ValueError('the workflow may read only the signing key from secrets')


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['brand', 'authorize', 'resolve', 'train-ref', 'gate', 'manifest',
                                           'verify-manifest', 'check-workflow'])
    parser.add_argument('--commit')
    parser.add_argument('--main')
    parser.add_argument('--ref')
    parser.add_argument('--acknowledgement')
    for name in ('event', 'actor', 'owner', 'sha', 'version', 'channel', 'mode', 'train'):
        parser.add_argument('--' + name, default='')
    parser.add_argument('--file', type=Path)
    parser.add_argument('--root', type=Path, default=ROOT,
                        help='a checkout of the commit to build, for train-ref and resolve (default: this checkout)')
    args = parser.parse_args()
    if args.action == 'brand':
        print(json.dumps(verify_brand(ROOT), sort_keys=True))
    elif args.action == 'authorize':
        authorize(args.commit, args.main, args.ref, args.acknowledgement)
    elif args.action == 'resolve':
        try:
            resolved = resolve_run(event=args.event, actor=args.actor, owner=args.owner, ref=args.ref or '',
                                   sha=args.sha, main=args.main or '', version=args.version,
                                   commit=args.commit or '', channel=args.channel, mode=args.mode,
                                   acknowledgement=args.acknowledgement or '', train=args.train, root=args.root)
        except ValueError as error:
            parser.exit(1, f'first_alpha: {error}\n')
        for key, value in resolved.items():
            print(f'{key}={value}')
    elif args.action == 'train-ref':
        print(train_ref(args.root))
    elif args.action == 'gate':
        if args.file is None:
            parser.error('--file required')
        validate_results(json.loads(_bytes(args.file, 256 * 1024)))
    elif args.action == 'check-workflow':
        import yaml
        text = _bytes(ROOT / '.github/workflows/first-alpha.yml').decode('utf-8')
        validate_workflow(yaml.safe_load(text))
        validate_workflow_text(text)
    else:
        if args.file is None:
            parser.error('--file required')
        manifest = json.loads(_bytes(args.file, 4 * 1024 * 1024))
        validate_identity(manifest['version'], manifest['tag'], manifest['source_commit'])
        mode = args.mode or 'release'
        if mode not in CHANNEL_BY_MODE:
            parser.error('unknown build mode')
        if args.action == 'verify-manifest':
            verify_disclosure(manifest, mode)
            return
        manifest['channel'] = CHANNEL_BY_MODE[mode]
        manifest['os_signing'] = signing_disclosure()
        manifest['branding'] = verify_brand(ROOT)
        manifest['certification'] = 'Native CI and package tests; not stable or long-duration certification'
        args.file.write_text(json.dumps(manifest, indent=2, sort_keys=True) + '\n', encoding='utf-8')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, KeyError, TypeError) as error:
        raise SystemExit(f'First-alpha validation failed: {error}') from error
