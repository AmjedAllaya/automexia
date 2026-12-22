"""First-alpha trust boundaries; stable release requirements remain independent."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

import first_alpha as alpha
import release_identity as identity

ROOT = Path(__file__).resolve().parents[2]


class FirstAlphaTests(unittest.TestCase):
    def test_exact_owner_authorized_identity_only(self):
        version, tag = alpha.current_alpha()
        self.assertEqual(version, identity.cargo_version(ROOT))
        self.assertEqual(tag, identity.release_tag(version))
        alpha.validate_identity(version, tag, 'a' * 40)
        numeric = identity.native_version(version)
        major, minor, patch = (int(part) for part in numeric.split('.'))
        # Every other release, past or future, is refused until Cargo.toml names it.
        others = [f'{major}.{minor}.{patch + 1}-alpha', f'{major}.{minor + 1}.0-alpha',
                  numeric, '1.0.0', '0.0.1-alpha', '0.0.2-alpha']
        if patch:
            others.append(f'{major}.{minor}.{patch - 1}-alpha')
        for other in others:
            with self.subTest(version=other):
                with self.assertRaises(ValueError):
                    alpha.validate_identity(other, identity.release_tag(other), 'a' * 40)
        for version_, tag_, commit in [(version, 'v9.9.9-alpha', 'a' * 40), ('0.0.1-alpha', tag, 'a' * 40),
                                       (version, tag, 'main'), (version, tag, 'A' * 40), (version, tag, 'a' * 39)]:
            with self.subTest(version=version_, tag=tag_, commit=commit):
                with self.assertRaises(ValueError):
                    alpha.validate_identity(version_, tag_, commit)

    def test_constants_follow_the_workspace_manifest_and_a_new_alpha_needs_no_edit(self):
        self.assertEqual((alpha.ALPHA_VERSION, alpha.ALPHA_TAG), alpha.current_alpha())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for version, tag in (('0.0.7-alpha', 'v0.0.7-alpha'), ('0.0.1-alpha', '0.0.1_alpha'),
                                 ('0.1.0-alpha', 'v0.1.0-alpha')):
                (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
                with self.subTest(version=version):
                    self.assertEqual(alpha.current_alpha(root), (version, tag))
            for version in ('0.0.7', '0.0.7-beta', '00.0.7-alpha'):
                (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
                with self.subTest(version=version), self.assertRaises(ValueError):
                    alpha.current_alpha(root)

    def request(self, **overrides):
        sha = 'a' * 40
        values = dict(event='workflow_dispatch', actor='AmjedAllaya', owner='amjedallaya', ref='refs/heads/main',
                      sha=sha, main=sha, acknowledgement='unsigned-first-alpha')
        values.update(overrides)
        return values

    def test_only_the_schedule_and_the_owner_may_start_a_build(self):
        version, tag = alpha.current_alpha()
        expected = {'commit': 'a' * 40, 'version': version, 'tag': tag, 'channel': 'alpha', 'mode': 'release',
                    'bundle': 'release-signed-bundle'}
        accepted = [dict(), dict(actor='amjedallaya'), dict(actor='AMJEDALLAYA'),
                    dict(event='schedule', actor='github-actions[bot]'), dict(event='schedule', actor=''),
                    dict(event='schedule', actor='someone-else')]
        for overrides in accepted:
            with self.subTest(accepted=overrides):
                self.assertEqual(alpha.resolve_run(**self.request(**overrides)), expected)
        refused = [dict(actor='someone-else'), dict(actor=''), dict(owner=''), dict(actor='amjedallaya-2'),
                   dict(actor='', owner=''), dict(event='push'), dict(event='pull_request'),
                   dict(event='pull_request_target'), dict(event='workflow_run'), dict(event='repository_dispatch'),
                   dict(event='issue_comment'), dict(event='release'), dict(event='workflow_call'),
                   dict(event=''), dict(event='SCHEDULE'), dict(event='schedule\n'), dict(event='workflow_dispatch '),
                   dict(event='schedule;workflow_dispatch')]
        for overrides in refused:
            with self.subTest(refused=overrides), self.assertRaises(ValueError):
                alpha.resolve_run(**self.request(**overrides))

    def test_a_build_is_authorized_only_for_the_exact_current_main_commit(self):
        sha = 'a' * 40
        for overrides in (dict(main='b' * 40), dict(main=''), dict(ref='refs/heads/feature'),
                          dict(ref='refs/tags/v1'), dict(ref=''), dict(acknowledgement=''),
                          dict(acknowledgement='unsigned-first-alpha '), dict(sha='A' * 40), dict(sha='a' * 39),
                          dict(sha='', main=''), dict(commit='b' * 40), dict(commit='main'),
                          dict(commit=sha + '\n'), dict(channel='stable'), dict(channel='ALPHA'),
                          dict(mode='publish'), dict(mode='RELEASE'), dict(mode='Rehearsal'),
                          dict(mode='rehearsal ')):
            with self.subTest(refused=overrides), self.assertRaises(ValueError):
                alpha.resolve_run(**self.request(**overrides))
        for overrides in (dict(commit=sha), dict(commit=''), dict(channel='alpha'), dict(channel=''),
                          dict(mode='release'), dict(mode=''), dict(version=alpha.current_alpha()[0]),
                          dict(version='')):
            with self.subTest(accepted=overrides):
                self.assertEqual(alpha.resolve_run(**self.request(**overrides))['commit'], sha)

    def test_a_rehearsal_builds_only_the_tip_of_main_or_of_the_version_train_branch(self):
        version, tag = alpha.current_alpha()
        train_ref = f'refs/heads/train/{version}'
        sha, other = 'a' * 40, 'b' * 40
        expected = {'commit': sha, 'version': version, 'tag': tag, 'channel': 'alpha', 'mode': 'rehearsal',
                    'bundle': f'rehearsal-bundle-{version}'}
        accepted = [dict(), dict(ref=train_ref, main=other, train=sha), dict(ref=train_ref, train=sha),
                    dict(train=other), dict(event='schedule', actor='anyone'), dict(commit=sha),
                    dict(version=version), dict(channel='alpha')]
        for overrides in accepted:
            with self.subTest(accepted=overrides):
                self.assertEqual(alpha.resolve_run(**self.request(mode='rehearsal', **overrides)), expected)
        refused = [dict(main=other), dict(main=''), dict(ref='refs/heads/feature'), dict(ref='refs/tags/v1'),
                   dict(ref=''), dict(ref='refs/heads/train/0.0.1-alpha', train=sha),
                   dict(ref='refs/heads/train/', train=sha), dict(ref=train_ref + '/x', train=sha),
                   dict(ref=train_ref + '\n', train=sha), dict(ref='refs/heads/train', train=sha),
                   dict(ref=train_ref, train=other), dict(ref=train_ref, train=''),
                   dict(ref=train_ref, main=sha, train=other), dict(ref='refs/heads/main', main=other, train=sha),
                   dict(main='A' * 40), dict(ref=train_ref, train='a' * 39), dict(acknowledgement=''),
                   dict(actor='someone-else'), dict(event='push'), dict(sha='a' * 39, main='a' * 39),
                   dict(commit=other), dict(channel='stable'), dict(version='0.0.1-alpha')]
        for overrides in refused:
            with self.subTest(refused=overrides), self.assertRaises(ValueError):
                alpha.resolve_run(**self.request(mode='rehearsal', **overrides))

    def test_a_rehearsal_may_build_the_train_branch_tip_called_from_the_tip_of_main_and_nothing_else(self):
        candidate, caller, other = 'c' * 40, 'a' * 40, 'b' * 40
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.0.9-alpha"\n')
            request = dict(self.request(mode='rehearsal', sha=caller, main=caller, commit=candidate, train=candidate),
                           root=root)
            expected = {'commit': candidate, 'version': '0.0.9-alpha', 'tag': 'v0.0.9-alpha', 'channel': 'alpha',
                        'mode': 'rehearsal', 'bundle': 'rehearsal-bundle-0.0.9-alpha'}
            for overrides in (dict(), dict(event='schedule', actor='github-actions[bot]'), dict(actor='amjedallaya'),
                              dict(version='0.0.9-alpha'), dict(channel='alpha')):
                with self.subTest(accepted=overrides):
                    self.assertEqual(alpha.resolve_run(**{**request, **overrides}), expected)
            refused = [dict(train=''), dict(train=other), dict(train=caller), dict(commit=other),
                       dict(main=other), dict(sha=other), dict(ref='refs/heads/train/0.0.9-alpha'),
                       dict(ref='refs/heads/feature'), dict(ref=''), dict(mode='release'), dict(mode=''),
                       dict(commit='C' * 40, train='C' * 40), dict(commit='c' * 39, train='c' * 39),
                       dict(commit=candidate + '\n', train=candidate + '\n'), dict(acknowledgement=''),
                       dict(actor='someone-else'), dict(event='push'), dict(event='pull_request'),
                       dict(version='0.0.1-alpha'), dict(version='0.0.9'), dict(channel='stable'),
                       dict(sha='a' * 39, main='a' * 39)]
            for overrides in refused:
                with self.subTest(refused=overrides), self.assertRaises(ValueError):
                    alpha.resolve_run(**{**request, **overrides})
            # The version is the candidate's own: a candidate that is not an alpha cannot be rehearsed.
            for version in ('0.0.9', '0.0.9-beta'):
                (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
                with self.subTest(candidate_version=version), self.assertRaises(ValueError):
                    alpha.resolve_run(**request)
            # Naming the caller's own commit is the ordinary rehearsal again, whatever the root holds.
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.0.9-alpha"\n')
            ordinary = {**request, 'commit': caller}
            self.assertEqual(alpha.resolve_run(**ordinary)['commit'], caller)

    def test_only_a_rehearsal_may_leave_main_and_a_release_never_does(self):
        version = alpha.current_alpha()[0]
        sha = 'a' * 40
        request = self.request(ref=f'refs/heads/train/{version}', main='b' * 40, train=sha)
        with self.assertRaises(ValueError):
            alpha.resolve_run(**request)
        with self.assertRaises(ValueError):
            alpha.resolve_run(**{**request, 'mode': 'release'})
        self.assertEqual(alpha.resolve_run(**{**request, 'mode': 'rehearsal'})['mode'], 'rehearsal')

    def test_the_train_branch_belongs_to_the_checkouts_own_version(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.0.9-alpha"\n')
            sha = 'a' * 40
            self.assertEqual(alpha.train_ref(root), 'refs/heads/train/0.0.9-alpha')
            ok = self.request(mode='rehearsal', root=root, ref='refs/heads/train/0.0.9-alpha', main='b' * 40,
                              train=sha)
            self.assertEqual(alpha.resolve_run(**ok)['bundle'], 'rehearsal-bundle-0.0.9-alpha')
            for ref in ('refs/heads/train/0.0.8-alpha', 'refs/heads/train/0.0.10-alpha', 'refs/heads/train/0.0.9'):
                with self.subTest(ref=ref), self.assertRaises(ValueError):
                    alpha.resolve_run(**{**ok, 'ref': ref})

    def test_a_rehearsal_cannot_be_mistaken_for_a_release(self):
        version = alpha.current_alpha()[0]
        self.assertEqual(alpha.bundle_name('release', version), 'release-signed-bundle')
        self.assertEqual(alpha.bundle_name('rehearsal', version), f'rehearsal-bundle-{version}')
        self.assertNotEqual(alpha.bundle_name('release', version), alpha.bundle_name('rehearsal', version))
        self.assertNotEqual(alpha.CHANNEL_BY_MODE['release'], alpha.CHANNEL_BY_MODE['rehearsal'])
        for mode in ('', 'publish', 'RELEASE', 'rehearsal '):
            with self.subTest(mode=mode), self.assertRaises(ValueError):
                alpha.bundle_name(mode, version)

    def test_a_manifest_is_accepted_only_in_the_mode_its_channel_names(self):
        version, tag = alpha.current_alpha()
        manifest = {'version': version, 'tag': tag, 'source_commit': 'a' * 40, 'channel': 'first-alpha',
                    'os_signing': alpha.signing_disclosure(), 'branding': {'stable_approval': False}}
        alpha.verify_disclosure(manifest)  # the default is release, as the owner's publisher calls it
        alpha.verify_disclosure(manifest, 'release')
        rehearsal = {**manifest, 'channel': 'rehearsal'}
        alpha.verify_disclosure(rehearsal, 'rehearsal')
        for case, candidate, mode in (('a rehearsal manifest by default', rehearsal, 'release'),
                                      ('a release manifest as a rehearsal', manifest, 'rehearsal'),
                                      ('an unknown channel', {**manifest, 'channel': 'stable'}, 'release'),
                                      ('no channel', {k: v for k, v in manifest.items() if k != 'channel'}, 'rehearsal'),
                                      ('an unknown mode', manifest, 'publish')):
            with self.subTest(case=case), self.assertRaises(ValueError):
                alpha.verify_disclosure(candidate, mode)
        with self.assertRaises(ValueError):
            alpha.verify_disclosure(rehearsal)

    def test_the_requested_version_must_be_the_workspace_version_of_the_checkout(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.0.9-alpha"\n')
            self.assertEqual(alpha.resolve_run(**self.request(root=root))['version'], '0.0.9-alpha')
            self.assertEqual(alpha.resolve_run(**self.request(root=root, version='0.0.9-alpha'))['tag'],
                             'v0.0.9-alpha')
            for version in ('0.0.8-alpha', '0.0.10-alpha', '0.0.9', '0.0.9-beta', ' 0.0.9-alpha', '1.0.0'):
                with self.subTest(version=version), self.assertRaises(ValueError):
                    alpha.resolve_run(**self.request(root=root, version=version))
            for text in ('[workspace.package]\nversion = "0.0.9"\n', '[workspace.package]\nversion = "x"\n', ''):
                (root / 'Cargo.toml').write_text(text)
                with self.subTest(workspace=text), self.assertRaises(ValueError):
                    alpha.resolve_run(**self.request(root=root))

    def test_errors_never_echo_a_request_value_into_the_log(self):
        hostile = '::add-mask::secret\n::error::forged'
        for field in ('event', 'actor', 'ref', 'version', 'commit', 'channel', 'mode', 'acknowledgement', 'main'):
            with self.subTest(field=field):
                try:
                    alpha.resolve_run(**self.request(**{field: hostile}))
                except ValueError as error:
                    self.assertNotIn('::', str(error))
                    self.assertNotIn('secret', str(error))
                else:
                    self.fail(f'{field} accepted a hostile value')

    def test_the_command_line_prints_only_validated_values_and_fails_closed(self):
        import subprocess
        import sys
        sha = 'a' * 40
        base = [sys.executable, str(ROOT / 'tools/ci/first_alpha.py'), 'resolve', '--event', 'workflow_dispatch',
                '--actor', 'Owner', '--owner', 'owner', '--ref', 'refs/heads/main', '--sha', sha, '--main', sha,
                '--acknowledgement', 'unsigned-first-alpha', '--version', '', '--commit', '', '--channel', '',
                '--mode', '']
        result = subprocess.run(base, capture_output=True, text=True, timeout=30)
        version, tag = alpha.current_alpha()
        self.assertEqual((result.returncode, result.stderr), (0, ''))
        self.assertEqual(result.stdout.splitlines(), [f'commit={sha}', f'version={version}', f'tag={tag}',
                                                      'channel=alpha', 'mode=release',
                                                      'bundle=release-signed-bundle'])
        for name, value in (('--actor', 'intruder'), ('--event', 'push'), ('--main', 'b' * 40),
                            ('--mode', 'publish'), ('--version', '9.9.9-alpha'), ('--acknowledgement', 'yes')):
            arguments = list(base)
            arguments[arguments.index(name) + 1] = value
            with self.subTest(argument=name):
                result = subprocess.run(arguments, capture_output=True, text=True, timeout=30)
                self.assertEqual((result.returncode, result.stdout), (1, ''))
                self.assertTrue(result.stderr.startswith('first_alpha: '))
                self.assertNotIn(value, result.stderr)

    def test_the_command_line_reads_the_version_of_the_checkout_it_is_given(self):
        import subprocess
        import sys
        caller, candidate = 'a' * 40, 'c' * 40
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.0.9-alpha"\n')
            tool = str(ROOT / 'tools/ci/first_alpha.py')
            result = subprocess.run([sys.executable, tool, 'train-ref', '--root', str(root)],
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual((result.returncode, result.stdout.strip(), result.stderr),
                             (0, 'refs/heads/train/0.0.9-alpha', ''))
            arguments = [sys.executable, tool, 'resolve', '--event', 'schedule', '--actor', '', '--owner', 'owner',
                         '--ref', 'refs/heads/main', '--sha', caller, '--main', caller, '--train', candidate,
                         '--commit', candidate, '--version', '0.0.9-alpha', '--channel', '', '--mode', 'rehearsal',
                         '--acknowledgement', 'unsigned-first-alpha', '--root', str(root)]
            result = subprocess.run(arguments, capture_output=True, text=True, timeout=30)
            self.assertEqual((result.returncode, result.stderr), (0, ''))
            self.assertEqual(result.stdout.splitlines()[:2], [f'commit={candidate}', 'version=0.0.9-alpha'])
            wrong = [*arguments[:-1], str(ROOT)]
            result = subprocess.run(wrong, capture_output=True, text=True, timeout=30)
            self.assertEqual((result.returncode, result.stdout), (1, ''))

    def test_publication_requires_exact_main_and_explicit_acknowledgement(self):
        alpha.authorize('a'*40, 'a'*40, 'refs/heads/main', 'unsigned-first-alpha')
        for expected, actual, ref, approval in [
            ('a'*40, 'b'*40, 'refs/heads/main', 'unsigned-first-alpha'),
            ('a'*40, 'a'*40, 'refs/heads/feature', 'unsigned-first-alpha'),
            ('a'*40, 'a'*40, 'refs/heads/main', ''),
        ]:
            with self.assertRaises(ValueError):
                alpha.authorize(expected, actual, ref, approval)

    def test_all_required_jobs_must_pass_never_skip(self):
        results = {key: {'result': 'success'} for key in alpha.REQUIRED_GATES}
        alpha.validate_results(results)
        for key in alpha.REQUIRED_GATES:
            for state in ['skipped', 'failure', 'cancelled', '', None]:
                invalid = copy.deepcopy(results)
                invalid[key]['result'] = state
                with self.assertRaises(ValueError):
                    alpha.validate_results(invalid)
            invalid = copy.deepcopy(results)
            del invalid[key]
            with self.assertRaises(ValueError):
                alpha.validate_results(invalid)

    def test_brand_files_are_verified_not_just_approved(self):
        report = alpha.verify_brand(ROOT)
        self.assertGreaterEqual(len(report['assets']), 10)
        self.assertFalse(report['stable_approval'])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with self.assertRaises((ValueError, OSError)):
                alpha.verify_brand(root)

    def brand_fixture(self, directory, version='0.0.9-alpha'):
        import shutil
        root = Path(directory)
        shutil.copytree(ROOT / 'assets/brand', root / 'assets/brand')
        (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
        return root

    def test_one_owner_approval_covers_every_alpha_of_the_approved_artwork(self):
        with tempfile.TemporaryDirectory() as directory:
            for version in ('0.0.9-alpha', '0.1.0-alpha', '1.0.0-alpha'):
                root = self.brand_fixture(directory, version) if version == '0.0.9-alpha' else Path(directory)
                (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
                with self.subTest(version=version):
                    report = alpha.verify_brand(root)
                    self.assertTrue(report['owner_authorized_alpha'])
                    self.assertFalse(report['stable_approval'])

    def test_brand_approval_needs_the_channel_the_owner_and_the_exact_image(self):
        manifest = (ROOT / 'assets/brand/ASSET-MANIFEST.toml').read_text(encoding='utf-8')
        self.assertIn('channel = "alpha"', manifest)
        digest = manifest.split('[first_alpha]')[1].split('source_sha256 = "')[1].split('"')[0]
        cases = {
            'no channel': manifest.replace('channel = "alpha"\n', ''),
            'another channel': manifest.replace('channel = "alpha"', 'channel = "stable"'),
            'revoked': manifest.replace('owner_authorized = true', 'owner_authorized = false'),
            'owner flag missing': manifest.replace('owner_authorized = true\n', ''),
            'a different image': manifest.replace(f'source_sha256 = "{digest}"', 'source_sha256 = "' + '0' * 64 + '"'),
            'one version only': manifest.replace('channel = "alpha"', 'version = "0.0.9-alpha"'),
        }
        for name, text in cases.items():
            with self.subTest(case=name), tempfile.TemporaryDirectory() as directory:
                root = self.brand_fixture(directory)
                (root / 'assets/brand/ASSET-MANIFEST.toml').write_text(text, encoding='utf-8')
                with self.assertRaises(ValueError):
                    alpha.verify_brand(root)

    def test_brand_approval_never_applies_to_a_stable_release(self):
        for version in ('0.0.9', '1.0.0'):
            with self.subTest(version=version), tempfile.TemporaryDirectory() as directory:
                with self.assertRaises(ValueError):
                    alpha.verify_brand(self.brand_fixture(directory, version))

    def test_brand_source_mismatch_rejected(self):
        import shutil
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            shutil.copytree(ROOT / 'assets/brand', root / 'assets/brand')
            (root / 'assets/brand/automexia-terminal-source-512.png').write_bytes(b'wrong')
            with self.assertRaises(ValueError):
                alpha.verify_brand(root)

    def test_signing_disclosure_cannot_claim_os_trust(self):
        report = alpha.signing_disclosure()
        self.assertEqual(report['windows'], 'unsigned')
        self.assertEqual(report['macos'], 'ad-hoc; not notarized')
        self.assertEqual(report['checksum_manifest'], 'minisign')

    def test_publisher_rejects_missing_or_forged_signing_disclosure(self):
        manifest = {'version': alpha.ALPHA_VERSION, 'tag': alpha.ALPHA_TAG,
                    'source_commit': 'a'*40, 'channel': 'first-alpha',
                    'os_signing': alpha.signing_disclosure(),
                    'branding': {'stable_approval': False}}
        alpha.verify_disclosure(manifest)
        for key in ('windows', 'macos', 'checksum_manifest'):
            bad = copy.deepcopy(manifest)
            bad['os_signing'][key] = 'trusted'
            with self.assertRaises(ValueError):
                alpha.verify_disclosure(bad)
        del manifest['branding']
        with self.assertRaises(ValueError):
            alpha.verify_disclosure(manifest)

    def test_ci_has_no_publication_or_administration_credentials(self):
        import yaml
        workflow = yaml.safe_load((ROOT / '.github/workflows/first-alpha.yml').read_text())
        self.assertNotIn('publish-release', workflow['jobs'])
        self.assertEqual(workflow['permissions'], {'contents': 'read'})
        preflight = next(step['run'] for step in workflow['jobs']['preflight']['steps'] if 'run' in step)
        self.assertIn('first_alpha.py resolve', preflight)
        self.assertNotIn('/immutable-releases', preflight)

    def test_release_quality_installs_required_unicode_fonts(self):
        import yaml
        for name in ('first-alpha.yml', 'release.yml'):
            workflow = yaml.safe_load((ROOT / '.github/workflows' / name).read_text())
            steps = workflow['jobs']['release-quality']['steps']
            setup = next(step['run'] for step in steps if step.get('name') == 'Install native Linux build dependencies')
            for package in ('fonts-noto-cjk', 'fonts-noto-color-emoji', 'fonts-noto-core'):
                with self.subTest(workflow=name, package=package):
                    self.assertIn(package, setup)

    def test_all_universal_verifiers_put_the_input_before_the_architecture_list(self):
        import shlex
        for name in ("first-alpha.yml", "release.yml", "nightly.yml"):
            text = (ROOT / ".github/workflows" / name).read_text(encoding="utf-8")
            invocations = [shlex.split(line.strip()) for line in text.splitlines()
                           if line.strip().startswith("lipo ") and "-verify_arch" in line]
            self.assertTrue(invocations, name)
            for argv in invocations:
                with self.subTest(workflow=name, invocation=argv):
                    self.assertEqual(argv[2:], ["-verify_arch", "x86_64", "arm64"])
                    self.assertFalse(argv[1].startswith("-"))

    def test_workflow_preserves_native_final_and_reproducibility_gates(self):
        import yaml
        workflow = yaml.safe_load((ROOT / '.github/workflows/first-alpha.yml').read_text())
        alpha.validate_workflow(workflow)
        for key in alpha.REQUIRED_GATES:
            invalid = copy.deepcopy(workflow)
            invalid['jobs']['final-gate']['needs'].remove(key)
            with self.assertRaises(ValueError):
                alpha.validate_workflow(invalid)
        invalid = copy.deepcopy(workflow)
        invalid['jobs']['build']['permissions'] = {'contents': 'write'}
        with self.assertRaises(ValueError):
            alpha.validate_workflow(invalid)

    def test_packaged_shell_and_settings_checks_cannot_be_removed_or_skipped(self):
        import yaml
        workflow = yaml.safe_load((ROOT / '.github/workflows/first-alpha.yml').read_text())
        for job, command in (
            ('verify-linux-final', 'tools/ci/test_packaged_shells.py'),
            ('verify-linux-final', 'tools/ci/test_linux_distros.py'),
            ('verify-macos-final', 'tools/ci/test_packaged_shells.py'),
            ('verify-windows-final', 'tests/integration/windows-package-review.ps1'),
        ):
            for mutation in ('remove', 'skip', 'ignore_failure'):
                with self.subTest(job=job, mutation=mutation):
                    invalid = copy.deepcopy(workflow)
                    steps = invalid['jobs'][job]['steps']
                    step = next(step for step in steps if command in step.get('run', ''))
                    if mutation == 'remove':
                        steps.remove(step)
                    elif mutation == 'skip':
                        step['if'] = 'false'
                    else:
                        step['continue-on-error'] = True
                    with self.assertRaises(ValueError):
                        alpha.validate_workflow(invalid)


    def _workflow(self):
        import yaml
        text = (ROOT / '.github/workflows/first-alpha.yml').read_text(encoding='utf-8')
        return yaml.safe_load(text), text

    def test_the_workflow_is_callable_and_still_dispatchable_by_the_owner(self):
        workflow, text = self._workflow()
        alpha.validate_workflow(workflow)
        alpha.validate_workflow_text(text)
        triggers = workflow['on']
        self.assertEqual(set(triggers), {'workflow_dispatch', 'workflow_call'})
        self.assertEqual(set(triggers['workflow_call']['inputs']), set(alpha.CALL_INPUTS))
        self.assertEqual(set(triggers['workflow_call']['outputs']), set(alpha.CALL_OUTPUTS))
        self.assertEqual(set(triggers['workflow_call']['secrets']), {alpha.SIGNING_SECRET})
        self.assertEqual(set(triggers['workflow_dispatch']['inputs']), set(alpha.DISPATCH_INPUTS))
        self.assertEqual(workflow['name'], 'First alpha release')

    def test_the_interface_rejects_every_drift_a_caller_could_trip_over(self):
        workflow, _ = self._workflow()

        def drop(path):
            def mutate(copy_):
                node = copy_
                for key in path[:-1]:
                    node = node[key]
                del node[path[-1]]
            return mutate

        def setter(path, value):
            def mutate(copy_):
                node = copy_
                for key in path[:-1]:
                    node = node[key]
                node[path[-1]] = value
            return mutate

        call = ('on', 'workflow_call')
        mutations = {
            'no callable trigger': drop(('on', 'workflow_call')),
            'no owner dispatch': drop(('on', 'workflow_dispatch')),
            'a schedule on the build itself': setter(('on', 'schedule'), [{'cron': '0 3 * * 0'}]),
            'a push trigger': setter(('on', 'push'), {'branches': ['main']}),
            'a pull request trigger': setter(('on', 'pull_request'), {}),
            'no commit input': drop(call + ('inputs', 'commit')),
            'optional commit': setter(call + ('inputs', 'commit', 'required'), False),
            'optional version': setter(call + ('inputs', 'version', 'required'), False),
            'optional acknowledgement': setter(call + ('inputs', 'acknowledgement', 'required'), False),
            'required mode': setter(call + ('inputs', 'mode', 'required'), True),
            'a boolean input': setter(call + ('inputs', 'mode', 'type'), 'boolean'),
            'an extra input': setter(call + ('inputs', 'publish'), {'type': 'string'}),
            'a required signing secret': setter(call + ('secrets', alpha.SIGNING_SECRET, 'required'), True),
            'an extra secret': setter(call + ('secrets', 'AUTOMEXIA_TOKEN'), {'required': False}),
            'no secrets': drop(call + ('secrets',)),
            'no tree output': drop(call + ('outputs', 'tree')),
            'no bundle output': drop(call + ('outputs', 'bundle')),
            'an extra output': setter(call + ('outputs', 'release_url'), {'value': 'x'}),
            'a commit output from the wrong job': setter(
                call + ('outputs', 'commit', 'value'), '${{ jobs.build.outputs.commit }}'),
            'a version output that is a literal': setter(call + ('outputs', 'version', 'value'), 'fixed'),
            'a bundle output from the wrong job': setter(
                call + ('outputs', 'bundle', 'value'), '${{ jobs.sign-release-bundle.outputs.bundle }}'),
            'preflight not publishing the tree': drop(('jobs', 'preflight', 'outputs', 'tree')),
            'a bundle name that preflight did not choose': setter(
                ('jobs', 'sign-release-bundle', 'outputs'), {'bundle': 'release-signed-bundle'}),
            'a bundle output that is a literal': setter(call + ('outputs', 'bundle', 'value'), 'release-signed-bundle'),
            'preflight not publishing the bundle name': drop(('jobs', 'preflight', 'outputs', 'bundle')),
            'the old shared concurrency group': setter(('concurrency', 'group'), 'first-alpha-${{ github.repository }}'),
            'a group that ignores the mode': setter(
                ('concurrency', 'group'), 'first-alpha-build-${{ github.repository }}-${{ inputs.version }}'),
            'a group that ignores the version': setter(
                ('concurrency', 'group'), 'first-alpha-build-${{ github.repository }}-${{ inputs.mode }}'),
            'cancelling a running build': setter(('concurrency', 'cancel-in-progress'), True),
            'an actor guard on preflight': setter(
                ('jobs', 'preflight', 'if'), "github.actor == github.repository_owner"),
            'an actor guard on a build job': setter(
                ('jobs', 'build', 'if'), "github.actor == 'someone'"),
            'inherited secrets': setter(('jobs', 'native-platform-qa', 'secrets'), 'inherit'),
            'native QA not told which commit to test': drop(('jobs', 'native-platform-qa', 'with')),
            'native QA testing the triggering commit': setter(
                ('jobs', 'native-platform-qa', 'with'), {'ref': '${{ github.sha }}'}),
        }
        for label, mutate in mutations.items():
            with self.subTest(drift=label):
                invalid = copy.deepcopy(workflow)
                mutate(invalid)
                with self.assertRaises(ValueError):
                    alpha.validate_workflow(invalid)

    def test_no_release_version_literal_may_return_to_the_workflow(self):
        _, text = self._workflow()
        alpha.validate_workflow_text(text)
        current = alpha.current_alpha()[0]
        for label, literal in (('the current version', current), ('an older alpha', '0.0.1-alpha'),
                               ('a future alpha', '12.34.56-alpha')):
            with self.subTest(literal=label):
                with self.assertRaises(ValueError):
                    alpha.validate_workflow_text(text + '\n# ' + literal + '\n')
                with self.assertRaises(ValueError):
                    alpha.validate_workflow_text(text.replace(
                        'hdiutil create', 'x=' + literal + ' hdiutil create', 1))
        # Prose that merely mentions the word, and tool versions, are not release versions.
        alpha.validate_workflow_text(text + '\n# an alpha release uses 1.96.1 and 2.35\n')

    def test_only_the_signing_key_may_be_read_from_secrets(self):
        _, text = self._workflow()
        with self.assertRaises(ValueError):
            alpha.validate_workflow_text(text + '\n# ${{ secrets.GITHUB_TOKEN }}\n')
        with self.assertRaises(ValueError):
            alpha.validate_workflow_text(text + '\n# ${{ secrets.AUTOMEXIA_OTHER }}\n')

    def test_request_values_reach_the_script_through_the_environment_only(self):
        workflow, _ = self._workflow()
        for name, expression in (('inputs', '${{ inputs.version }}'), ('event', '${{ github.event.inputs.mode }}'),
                                 ('actor', '${{ github.actor }}'), ('ref', '${{ github.head_ref }}')):
            for job in ('preflight', 'build'):
                with self.subTest(value=name, job=job):
                    invalid = copy.deepcopy(workflow)
                    step = next(s for s in invalid['jobs'][job]['steps'] if 'run' in s)
                    step['run'] += '\necho ' + expression
                    with self.assertRaises(ValueError):
                        alpha.validate_workflow(invalid)

    def test_preflight_wires_each_authorization_fact_from_the_right_context(self):
        import re
        workflow, _ = self._workflow()
        step = next(s for s in workflow['jobs']['preflight']['steps'] if 'first_alpha.py resolve' in s.get('run', ''))
        command = step['run'].split('first_alpha.py resolve', 1)[1].split('>', 1)[0].replace('\\\n', ' ')
        flags = dict(re.findall(r'--(\w+) "\$(\w+)"', command))
        # The event, actor and owner come from the run's own context; every request value from an input.
        expected_env = {
            'event': 'github.event_name', 'actor': 'github.actor', 'owner': 'github.repository_owner',
            'version': 'inputs.version', 'commit': 'inputs.commit', 'channel': 'inputs.channel',
            'mode': 'inputs.mode', 'acknowledgement': 'inputs.acknowledgement',
        }
        for flag, context in expected_env.items():
            with self.subTest(flag=flag):
                self.assertIn(flag, flags)
                self.assertEqual(step['env'][flags[flag]].replace(' ', ''), '${{%s}}' % context)
        # The commit and ref the run starts from are the runner's own variables, and main is read live.
        self.assertEqual(flags['sha'], 'GITHUB_SHA')
        self.assertEqual(flags['ref'], 'GITHUB_REF')
        self.assertEqual(flags['main'], 'main_commit')
        self.assertEqual(flags['train'], 'train_commit')
        self.assertEqual(flags['root'], 'source')
        self.assertEqual(set(flags), set(expected_env) | {'sha', 'ref', 'main', 'train', 'root'})
        self.assertIn('git/ref/heads/main', step['run'])
        outputs = workflow['jobs']['preflight']['outputs']
        self.assertEqual({k: v.replace(' ', '') for k, v in outputs.items()},
                         {k: '${{steps.identity.outputs.%s}}' % k
                          for k in ('commit', 'version', 'tree', 'channel', 'mode', 'bundle')})

    def test_a_rehearsal_differs_from_a_release_only_in_key_destination_and_record(self):
        workflow, text = self._workflow()
        alpha.validate_workflow(workflow)
        jobs = workflow['jobs']
        signing = jobs['sign-release-bundle']
        release_step = next(s for s in signing['steps'] if 'secrets.' in json.dumps(s))
        rehearsal_step = next(s for s in signing['steps'] if 'minisign -G' in s.get('run', ''))
        upload = next(s for s in signing['steps'] if str(s.get('uses', '')).startswith('actions/upload-artifact@'))
        self.assertEqual(release_step['if'].replace(' ', ''), "${{needs.preflight.outputs.mode=='release'}}")
        self.assertEqual(rehearsal_step['if'].replace(' ', ''), "${{needs.preflight.outputs.mode=='rehearsal'}}")
        self.assertEqual(upload['with']['name'].replace(' ', ''), '${{needs.preflight.outputs.bundle}}')
        self.assertNotIn('secrets.', json.dumps(rehearsal_step))
        evidence = jobs['rehearsal-evidence']
        self.assertEqual(evidence['name'], 'Record rehearsal evidence')
        self.assertEqual(set(evidence['needs']), set(jobs) - {'rehearsal-evidence'})
        self.assertEqual(evidence['permissions'], {'contents': 'read', 'actions': 'read'})
        for name, job in jobs.items():
            if name != 'rehearsal-evidence':
                self.assertEqual(job.get('permissions', {'contents': 'read'}), {'contents': 'read'}, name)
        self.assertEqual(alpha.REHEARSAL_EVIDENCE_JOB, evidence['name'])

    def test_every_rehearsal_drift_is_rejected(self):
        workflow, _ = self._workflow()

        def step(job, marker):
            return next(s for s in workflow_copy['jobs'][job]['steps'] if marker in json.dumps(s))

        mutations = {
            'a release key step that also runs in a rehearsal': lambda: step('sign-release-bundle', 'secrets.').pop('if'),
            'a release key step for rehearsal mode': lambda: step('sign-release-bundle', 'secrets.').update(
                {'if': "${{ needs.preflight.outputs.mode == 'rehearsal' }}"}),
            'a throwaway key step that also runs in a release': lambda: step('sign-release-bundle', 'minisign -G').pop('if'),
            'a throwaway key step for release mode': lambda: step('sign-release-bundle', 'minisign -G').update(
                {'if': "${{ needs.preflight.outputs.mode == 'release' }}"}),
            'a throwaway step that reads a secret': lambda: step('sign-release-bundle', 'minisign -G')['env'].update(
                {'KEY': '${{ secrets.AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY }}'}),
            'a throwaway step that reads the release key variable': lambda: step(
                'sign-release-bundle', 'minisign -G')['env'].update({'KEY': '${{ vars.X }}'}),
            'a throwaway key that is never removed': lambda: step('sign-release-bundle', 'minisign -G').update(
                {'run': step('sign-release-bundle', 'minisign -G')['run'].replace('rm -f "$key"', 'true')}),
            'a throwaway key written into the bundle': lambda: step('sign-release-bundle', 'minisign -G').update(
                {'run': step('sign-release-bundle', 'minisign -G')['run'] + '\ncp x bundle/rehearsal.minisign.key'}),
            'no throwaway key step': lambda: workflow_copy['jobs']['sign-release-bundle']['steps'].remove(
                step('sign-release-bundle', 'minisign -G')),
            'a bundle uploaded under the release name': lambda: step(
                'sign-release-bundle', 'upload-artifact')['with'].update({'name': 'release-signed-bundle'}),
            'a bundle upload without the rehearsal marker': lambda: step(
                'sign-release-bundle', 'upload-artifact')['with'].update(
                {'path': step('sign-release-bundle', 'upload-artifact')['with']['path'].replace(
                    'bundle/REHEARSAL-NOT-A-PUBLIC-RELEASE.txt', '')}),
            'a manifest that ignores the mode': lambda: step('publish', 'first_alpha.py manifest').update(
                {'run': step('publish', 'first_alpha.py manifest')['run'].replace(' --mode "$BUILD_MODE"', '')}),
            'a mode taken from the wrong place': lambda: step('publish', 'first_alpha.py manifest')['env'].update(
                {'BUILD_MODE': 'release'}),
            'no marker written for a rehearsal': lambda: step('publish', 'first_alpha.py manifest').update(
                {'run': step('publish', 'first_alpha.py manifest')['run'].replace(
                    'REHEARSAL-NOT-A-PUBLIC-RELEASE.txt', 'x.txt')}),
            'no evidence job': lambda: workflow_copy['jobs'].pop('rehearsal-evidence'),
            'a renamed evidence job': lambda: workflow_copy['jobs']['rehearsal-evidence'].update({'name': 'Evidence'}),
            'an evidence job that skips after a failure': lambda: workflow_copy['jobs']['rehearsal-evidence'].update(
                {'if': "${{ needs.preflight.outputs.mode == 'rehearsal' }}"}),
            'an evidence job that also runs for a release': lambda: workflow_copy['jobs']['rehearsal-evidence'].update(
                {'if': '${{ always() }}'}),
            'an evidence job that skips a gate': lambda: workflow_copy['jobs']['rehearsal-evidence']['needs'].remove(
                'final-gate'),
            'an evidence job that forgets the build': lambda: workflow_copy['jobs']['rehearsal-evidence']['needs'].remove(
                'build'),
            'an evidence job with write access': lambda: workflow_copy['jobs']['rehearsal-evidence'].update(
                {'permissions': {'contents': 'read', 'actions': 'write'}}),
            'an evidence job without its read access': lambda: workflow_copy['jobs']['rehearsal-evidence'].pop(
                'permissions'),
            'an evidence job with contents write': lambda: workflow_copy['jobs']['rehearsal-evidence'].update(
                {'permissions': {'contents': 'write', 'actions': 'read'}}),
            'a build job that borrows the evidence permission': lambda: workflow_copy['jobs']['build'].update(
                {'permissions': {'contents': 'read', 'actions': 'read'}}),
            'evidence kept thirty days': lambda: step('rehearsal-evidence', 'upload-artifact')['with'].update(
                {'retention-days': 30}),
            'evidence under the release bundle name': lambda: step('rehearsal-evidence', 'upload-artifact')['with'].update(
                {'name': 'release-signed-bundle'}),
            'an evidence job that reads a secret': lambda: step('rehearsal-evidence', 'Write the rehearsal').update(
                {'env': {'X': '${{ secrets.AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY }}'}}),
            'a preflight that never reads the train branch': lambda: step('preflight', 'first_alpha.py resolve').update(
                {'run': step('preflight', 'first_alpha.py resolve')['run'].replace('git ls-remote', 'git rev-parse')}),
            'a preflight that drops the train tip': lambda: step('preflight', 'first_alpha.py resolve').update(
                {'run': step('preflight', 'first_alpha.py resolve')['run'].replace(' --train "$train_commit"', '')}),
            'a preflight that reads a candidate version from main': lambda: step('preflight', 'first_alpha.py resolve').update(
                {'run': step('preflight', 'first_alpha.py resolve')['run'].replace(' --root "$source"', '')}),
            'a preflight that never checks out the candidate': lambda: step('preflight', 'first_alpha.py resolve').update(
                {'run': step('preflight', 'first_alpha.py resolve')['run'].replace('git worktree add --detach', 'git worktree list')}),
        }
        for label, mutate in mutations.items():
            with self.subTest(drift=label):
                workflow_copy = copy.deepcopy(workflow)
                mutate()
                with self.assertRaises(ValueError):
                    alpha.validate_workflow(workflow_copy)

    def test_the_macos_image_is_named_from_the_resolved_version(self):
        workflow, _ = self._workflow()
        job = workflow['jobs']['package-macos']
        self.assertEqual(job['env']['AUTOMEXIA_VERSION'].replace(' ', ''), '${{needs.preflight.outputs.version}}')
        step = next(s for s in job['steps'] if 'hdiutil create' in s.get('run', ''))
        self.assertIn('automexia-terminal-$AUTOMEXIA_VERSION-universal.dmg', step['run'])


if __name__ == '__main__':
    unittest.main()
