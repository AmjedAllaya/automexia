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
        expected = {'commit': 'a' * 40, 'version': version, 'tag': tag, 'channel': 'alpha', 'mode': 'release'}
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
                          dict(mode='rehearsal'), dict(mode='publish'), dict(mode='RELEASE')):
            with self.subTest(refused=overrides), self.assertRaises(ValueError):
                alpha.resolve_run(**self.request(**overrides))
        for overrides in (dict(commit=sha), dict(commit=''), dict(channel='alpha'), dict(channel=''),
                          dict(mode='release'), dict(mode=''), dict(version=alpha.current_alpha()[0]),
                          dict(version='')):
            with self.subTest(accepted=overrides):
                self.assertEqual(alpha.resolve_run(**self.request(**overrides))['commit'], sha)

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
                                                      'channel=alpha', 'mode=release'])
        for name, value in (('--actor', 'intruder'), ('--event', 'push'), ('--main', 'b' * 40),
                            ('--mode', 'rehearsal'), ('--version', '9.9.9-alpha'), ('--acknowledgement', 'yes')):
            arguments = list(base)
            arguments[arguments.index(name) + 1] = value
            with self.subTest(argument=name):
                result = subprocess.run(arguments, capture_output=True, text=True, timeout=30)
                self.assertEqual((result.returncode, result.stdout), (1, ''))
                self.assertTrue(result.stderr.startswith('first_alpha: '))
                self.assertNotIn(value, result.stderr)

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
                call + ('outputs', 'bundle', 'value'), '${{ jobs.publish.outputs.bundle }}'),
            'preflight not publishing the tree': drop(('jobs', 'preflight', 'outputs', 'tree')),
            'a bundle name that differs from the upload': setter(
                ('jobs', 'sign-release-bundle', 'outputs', 'bundle'), 'another-bundle'),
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
        self.assertEqual(set(flags), set(expected_env) | {'sha', 'ref', 'main'})
        self.assertIn('git/ref/heads/main', step['run'])
        outputs = workflow['jobs']['preflight']['outputs']
        self.assertEqual({k: v.replace(' ', '') for k, v in outputs.items()},
                         {k: '${{steps.identity.outputs.%s}}' % k
                          for k in ('commit', 'version', 'tree', 'channel', 'mode')})

    def test_the_macos_image_is_named_from_the_resolved_version(self):
        workflow, _ = self._workflow()
        job = workflow['jobs']['package-macos']
        self.assertEqual(job['env']['AUTOMEXIA_VERSION'].replace(' ', ''), '${{needs.preflight.outputs.version}}')
        step = next(s for s in job['steps'] if 'hdiutil create' in s.get('run', ''))
        self.assertIn('automexia-terminal-$AUTOMEXIA_VERSION-universal.dmg', step['run'])


if __name__ == '__main__':
    unittest.main()
