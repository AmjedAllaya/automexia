"""The reference-image store is pinned, verified by digest, and never trusted."""
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import visual_store

IDENTITY = ['-c', 'user.name=fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgsign=false']


def git(directory: Path, *arguments: str) -> str:
    return subprocess.run(['git', '-C', str(directory), *IDENTITY, *arguments], check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60).stdout.decode().strip()


@unittest.skipUnless(shutil.which('git'), 'Git is required by the store')
class VisualStoreTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.published = self.root / 'published'
        self.published.mkdir()
        git(self.published, 'init', '--quiet', '--initial-branch=main')
        self.receipts = self.root / 'receipts'
        self.receipts.mkdir()
        self.checkout = self.root / 'checkout'
        self.config = self.root / 'store.json'
        self.digest = self.publish(b'first reference')
        self.reference(self.digest)
        self.configure(git(self.published, 'rev-parse', 'HEAD'))

    def publish(self, data: bytes, name: str | None = None) -> str:
        digest = hashlib.sha256(data).hexdigest()
        images = self.published / 'images'
        images.mkdir(exist_ok=True)
        (images / f'{name or digest}.png').write_bytes(data)
        git(self.published, 'add', '--all')
        git(self.published, 'commit', '--quiet', '--message', 'images')
        return digest

    def reference(self, *digests: str) -> None:
        captures = {f'scene-{index}': {'identity': {}, 'image_sha256': digest}
                    for index, digest in enumerate(digests)}
        (self.receipts / 'runner.json').write_text(json.dumps({'schema': 1, 'captures': captures}), encoding='utf8')

    def configure(self, commit: str, repository: str = 'https://example.invalid/store.git') -> None:
        self.config.write_text(json.dumps({'schema': 1, 'repository': repository, 'commit': commit}), encoding='utf8')

    def run_tool(self, command: str, location: Path | None = None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        environment = {visual_store.OVERRIDE: str(location or self.published)}
        with patch.dict(os.environ, environment), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = visual_store.main([command], config=self.config, checkout=self.checkout, receipts=self.receipts)
        return code, out.getvalue(), err.getvalue()

    def test_fetch_downloads_the_pinned_commit_and_verifies_every_reference(self):
        pinned = git(self.published, 'rev-parse', 'HEAD')
        self.publish(b'a later reference')  # The pin, not the branch head, decides.
        for _ in range(2):  # A second run is a verification only.
            code, out, err = self.run_tool('fetch')
            self.assertEqual(code, 0, err)
            self.assertIn('Verified 1 reference images', out)
        self.assertEqual(git(self.checkout, 'rev-parse', 'HEAD'), pinned)
        self.assertEqual(len(list((self.checkout / 'images').glob('*.png'))), 1)

    def test_missing_and_altered_images_fail(self):
        self.reference(self.digest, hashlib.sha256(b'never published').hexdigest())
        code, _, err = self.run_tool('fetch')
        self.assertEqual(code, 1)
        self.assertIn('lacks 1 of 2', err)
        self.reference(self.digest)
        (self.checkout / 'images' / f'{self.digest}.png').write_bytes(b'altered')
        code, _, err = self.run_tool('fetch')
        self.assertEqual(code, 1)
        self.assertIn('corrupt', err)

    def test_an_unreachable_store_or_invalid_configuration_fails(self):
        code, _, err = self.run_tool('fetch', self.root / 'absent')
        self.assertEqual(code, 1)
        self.assertIn(visual_store.OVERRIDE, err)
        for commit, repository in (('main', 'https://example.invalid/store.git'),
                                   ('a' * 40, 'ext::sh -c true'), ('a' * 40, '--upload-pack=x')):
            with self.subTest(commit=commit, repository=repository):
                self.configure(commit, repository)
                code, _, err = self.run_tool('fetch')
                self.assertEqual(code, 1)
                self.assertIn('invalid visual baseline store configuration', err)

    def test_pin_requires_committed_published_and_complete_images(self):
        self.assertEqual(self.run_tool('fetch')[0], 0)
        data = b'a new reference'
        digest = hashlib.sha256(data).hexdigest()
        (self.checkout / 'images' / f'{digest}.png').write_bytes(data)
        self.reference(self.digest, digest)
        before = self.config.read_bytes()
        for expected, step in (('commit the new images', ('add', '--all')),
                               ('commit the new images', ('commit', '--quiet', '--message', 'new')),
                               ('push the baseline store commit', None)):
            code, _, err = self.run_tool('pin')
            self.assertEqual(code, 1)
            self.assertIn(expected, err)
            self.assertEqual(self.config.read_bytes(), before)
            if step:
                git(self.checkout, *step)
        commit = git(self.checkout, 'rev-parse', 'HEAD')
        git(self.published, 'fetch', '--quiet', str(self.checkout), commit)
        git(self.published, 'update-ref', 'refs/heads/next', commit)
        code, out, err = self.run_tool('pin')
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads(self.config.read_text(encoding='utf8'))['commit'], commit)

    def test_the_committed_configuration_is_valid(self):
        self.assertTrue(visual_store.load_config(visual_store.CONFIG)['repository'].endswith('.git'))


if __name__ == '__main__':
    unittest.main()
