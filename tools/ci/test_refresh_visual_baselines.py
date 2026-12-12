"""Reference refreshes stay explicit, complete, deduplicated and all-or-nothing."""
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

import refresh_visual_baselines as refresh
import visual_quality as visual

WINDOWS = {'platform': 'windows', 'os_version': '10.0.1', 'architecture': 'x86_64', 'display_server': 'controlled',
           'gpu': 'software', 'driver': 'cpu-v1', 'shell': 'fixture', 'shell_version': '1', 'locale': 'fixed-fixture'}
MACOS = dict(WINDOWS, platform='macos', os_version='25.0.0')
HEADER = b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x50\x00\x00\x00\x18\x08\x02\x00\x00\x00'
CHANGED = 'terminal-aurora-night-100'


def fixture_png(seed: str) -> bytes:
    return HEADER + seed.encode() * 8  # Structure only: the owner never decodes without an optimizer.


def write_candidates(root: Path, environment=WINDOWS, commit='a' * 40, changed=(), dirty=False) -> Path:
    captures = root / 'captures'  # Same layout as the retained multi-path artifact.
    captures.mkdir(parents=True)
    for scenario, variant in sorted(visual.expected_inventory()):
        name = scenario if variant == 'correct' else f'{scenario}--{variant}'
        image = fixture_png(name + ('!' if scenario in changed else ''))
        identity = {'scenario': scenario, 'fixture': 'visual-quality-v1', 'evidence_kind': 'controlled-raster',
                    'renderer': 'cpu', 'width': 80, 'height': 24, 'scale_milli': 1000, 'font_size_milli': 16000,
                    'theme': 'aurora-night', 'font_hashes': ['a' * 64], **environment}
        identity['configuration_sha256'] = visual.configuration_digest(identity)
        metadata = {'schema': 1, 'source_commit': commit, 'source_dirty': dirty, 'identity': identity,
                    'image_sha256': hashlib.sha256(image).hexdigest(), 'frame_generation': 1,
                    'geometry': [{'id': 'viewport', 'rect_milli': [0, 0, 80000, 24000]}]}
        (captures / f'{name}.png').write_bytes(image)
        (captures / f'{name}.json').write_text(json.dumps(metadata), encoding='utf8')
        (captures / f'{name}.capture.json').write_text('{}', encoding='utf8')  # Raw facts are never receipts.
    return root


class RefreshVisualBaselinesTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.template = tempfile.TemporaryDirectory()
        cls.windows = write_candidates(Path(cls.template.name) / 'windows')
        cls.scenes = {scenario for scenario, variant in visual.expected_inventory() if variant == 'correct'}

    @classmethod
    def tearDownClass(cls):
        cls.template.cleanup()

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.baselines = self.root / 'baselines'
        self.baselines.mkdir()

    def candidates(self, name='windows', **options) -> Path:
        if options:
            return write_candidates(self.root / name, **options)
        return Path(shutil.copytree(self.windows, self.root / name))

    def run_tool(self, *arguments) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = refresh.main([*arguments, '--baselines', str(self.baselines)])
        return code, out.getvalue(), err.getvalue()

    def snapshot(self) -> dict[str, bytes]:
        return {str(path.relative_to(self.baselines)): path.read_bytes()
                for path in sorted(self.baselines.rglob('*')) if path.is_file()}

    def test_refresh_writes_an_inventory_the_ci_reader_and_store_accept(self):
        code, out, err = self.run_tool(f'windows-2022={self.candidates()}')
        self.assertEqual((code, err), (0, ''), out)
        captures = visual.load_receipts(self.baselines / 'windows-2022.json', self.scenes)
        self.assertEqual(set(captures), self.scenes)
        for metadata in captures.values():
            self.assertFalse(metadata['source_dirty'])
            visual.read_baseline_image(self.baselines / 'images', metadata)
        self.assertEqual(len(list((self.baselines / 'images').glob('*.png'))), len(self.scenes))
        self.assertNotIn(str(self.root), out)

    def test_a_second_run_changes_nothing_and_identical_pixels_share_one_file(self):
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        first = self.snapshot()
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates("again")}')[0], 0)
        self.assertEqual(self.snapshot(), first)
        intel = self.candidates('intel', environment=MACOS)
        arm = self.candidates('arm', environment=dict(MACOS, architecture='aarch64'))
        self.assertEqual(self.run_tool(f'macos-26-intel={intel}', f'macos-26={arm}')[0], 0)
        # Both Macs and Windows rendered the same pixels, so only the receipts differ.
        self.assertEqual({path for path in self.snapshot() if path.startswith('images')},
                         {path for path in first if path.startswith('images')})
        self.assertEqual({path for path in self.snapshot() if path.endswith('.json')},
                         {'windows-2022.json', 'macos-26.json', 'macos-26-intel.json'})

    def test_only_changed_scenes_add_images_and_unchanged_receipts_are_retained(self):
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        before = self.snapshot()
        newer = self.candidates('newer', commit='b' * 40, changed={CHANGED})
        code, out, _ = self.run_tool(f'windows-2022={newer}', '--prune')
        self.assertEqual(code, 0, out)
        captures = json.loads((self.baselines / 'windows-2022.json').read_text(encoding='utf8'))['captures']
        self.assertEqual(captures[CHANGED]['source_commit'], 'b' * 40)
        self.assertEqual({metadata['source_commit'] for name, metadata in captures.items() if name != CHANGED}, {'a' * 40})
        added = set(self.snapshot()) - set(before)
        removed = set(before) - set(self.snapshot())
        self.assertEqual((len(added), len(removed)), (1, 1), 'one image replaced, nothing duplicated')
        self.assertTrue(all(path.startswith('images') for path in added | removed))

    def test_runners_that_are_not_named_keep_their_references(self):
        self.assertEqual(self.run_tool(f'macos-26={self.candidates("mac", environment=MACOS)}')[0], 0)
        mac = (self.baselines / 'macos-26.json').read_bytes()
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        self.assertEqual((self.baselines / 'macos-26.json').read_bytes(), mac)

    def test_any_invalid_set_writes_nothing_for_any_runner(self):
        def dirty(path): self.rewrite(path / 'captures' / f'{CHANGED}.json', source_dirty=True)
        def stale(path): (path / 'captures' / f'{CHANGED}.png').write_bytes(b'not the captured image')
        def missing(path):
            for suffix in ('.json', '.png'):
                (path / 'captures' / f'{CHANGED}{suffix}').unlink()
        def extra(path):
            for suffix in ('.json', '.png'):
                shutil.copy(path / 'captures' / f'{CHANGED}{suffix}', path / 'captures' / f'unexpected{suffix}')
        def mixed(path): self.rewrite(path / 'captures' / f'{CHANGED}.json', source_commit='c' * 40)
        def digest(path):
            file = path / 'captures' / f'{CHANGED}.json'
            metadata = json.loads(file.read_text(encoding='utf8'))
            metadata['identity']['theme'] = 'forged'
            file.write_text(json.dumps(metadata), encoding='utf8')
        def renamed(path): (path / 'captures' / f'{CHANGED}.json').rename(path / 'captures' / 'other-name.json')
        def duplicate(path):
            file = path / 'captures' / f'{CHANGED}.json'
            file.write_text(file.read_text(encoding='utf8').replace('"schema": 1', '"schema": 1, "schema": 1', 1), encoding='utf8')
        for label, damage in (('dirty', dirty), ('stale image', stale), ('missing scene', missing), ('extra scene', extra),
                              ('mixed commits', mixed), ('forged identity', digest), ('renamed', renamed),
                              ('duplicate key', duplicate)):
            with self.subTest(label), tempfile.TemporaryDirectory() as scratch:
                bad = Path(shutil.copytree(self.windows, Path(scratch) / 'bad'))
                damage(bad)
                good = self.candidates('good-' + label.replace(' ', '-'))
                code, _, err = self.run_tool(f'macos-26={good}', f'windows-2022={bad}')
                self.assertEqual(code, 1)
                self.assertTrue(err.startswith('FAIL: windows-2022: '), err)
                self.assertNotIn(scratch, err)
                self.assertEqual(self.snapshot(), {}, 'a valid runner must not be written beside an invalid one')

    def rewrite(self, path: Path, **updates):
        metadata = json.loads(path.read_text(encoding='utf8'))
        metadata.update(updates)
        path.write_text(json.dumps(metadata), encoding='utf8')

    def test_candidates_must_match_the_runner_they_replace(self):
        self.assertEqual(self.run_tool(f'macos-26={self.candidates("mac", environment=MACOS)}')[0], 0)
        before = self.snapshot()
        code, _, err = self.run_tool(f'macos-26={self.candidates()}')
        self.assertEqual(code, 1)
        self.assertIn('another platform or architecture', err)
        self.assertEqual(self.snapshot(), before)

    def test_a_missing_or_linked_artifact_is_reported_without_a_trace(self):
        code, _, err = self.run_tool(f'windows-2022={self.root / "never-downloaded"}')
        self.assertEqual(code, 1)
        self.assertIn('FAIL: windows-2022: ', err)
        self.assertNotIn(str(self.root), err)
        link = self.root / 'link'
        try:
            os.symlink(self.windows, link, target_is_directory=True)
        except (OSError, NotImplementedError):
            self.skipTest('symbolic links are unavailable')
        self.assertEqual(self.run_tool(f'windows-2022={link}')[0], 1)
        self.assertEqual(self.snapshot(), {})
        for arguments in ([], ['windows-2022'], ['=somewhere'], ['bad/runner=somewhere']):
            with self.subTest(arguments=arguments):
                if arguments:
                    self.assertEqual(self.run_tool(*arguments)[0], 1)
                else:
                    with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                        refresh.main([])

    def test_prune_removes_only_unreferenced_digest_named_images(self):
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        store = self.baselines / 'images'
        orphan = store / (hashlib.sha256(b'old reference').hexdigest() + '.png')
        orphan.write_bytes(b'old reference')
        stray = store / 'keep-me.png'
        stray.write_bytes(b'not a digest name')
        before = self.snapshot()
        self.assertEqual(self.run_tool('--prune', '--dry-run')[0], 0)
        self.assertEqual(self.snapshot(), before)
        code, out, _ = self.run_tool('--prune')
        self.assertEqual(code, 0, out)
        self.assertFalse(orphan.exists())
        self.assertTrue(stray.exists())
        self.assertEqual(set(before) - set(self.snapshot()), {str(orphan.relative_to(self.baselines))})

    def test_a_corrupt_stored_image_blocks_reuse(self):
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        victim = next((self.baselines / 'images').glob('*.png'))
        victim.write_bytes(b'bit rot')
        before = self.snapshot()
        code, _, err = self.run_tool(f'windows-2022={self.candidates("again")}')
        self.assertEqual(code, 1)
        self.assertIn('corrupt', err)
        self.assertEqual(self.snapshot(), before)

    def test_recompression_is_optional_and_cannot_change_the_image_header_or_pixels(self):
        shrink = lambda data: data[:-1]
        resize = lambda data: data[:19] + b'\x51' + data[20:-1]
        # (label, optimizer, decoded-pixel verdict, whether the smaller image is kept)
        for label, optimizer, pixels, keep in (('missing', None, None, False), ('smaller', shrink, None, True),
                                               ('verified', shrink, True, True), ('resized', resize, None, False),
                                               ('different pixels', shrink, False, False)):
            with self.subTest(label), patch.object(refresh, 'lossless_optimizer', return_value=optimizer), \
                    patch.object(refresh, 'decoded_pixels_equal', return_value=pixels):
                self.baselines = self.root / f'baselines-{label.replace(" ", "-")}'
                self.baselines.mkdir()
                code, out, _ = self.run_tool(f'windows-2022={self.candidates("recompress-" + label.replace(" ", "-"))}', '--recompress')
                self.assertEqual(code, 0, out)
                self.assertEqual('pyoxipng is not installed' in out, optimizer is None)
                metadata = json.loads((self.baselines / 'windows-2022.json').read_text(encoding='utf8'))['captures'][CHANGED]
                original = fixture_png(CHANGED)
                expected = shrink(original) if keep else original
                self.assertEqual(metadata['image_sha256'], hashlib.sha256(expected).hexdigest())
                self.assertEqual((self.baselines / 'images' / (metadata['image_sha256'] + '.png')).read_bytes(), expected)

    def test_a_new_encoding_of_unchanged_pixels_keeps_the_reviewed_image_and_receipt(self):
        self.assertEqual(self.run_tool(f'windows-2022={self.candidates()}')[0], 0)
        before = self.snapshot()
        reencoded = self.candidates('reencoded', commit='b' * 40, changed=self.scenes)
        for pixels, outcome in ((None, 'refreshed'), (False, 'refreshed'), (True, 'retained')):
            with self.subTest(pixels=pixels), patch.object(refresh, 'decoded_pixels_equal', return_value=pixels):
                code, out, _ = self.run_tool(f'windows-2022={reencoded}', '--dry-run')
                self.assertEqual(code, 0, out)
                self.assertIn(f'{len(self.scenes)} scenes ({len(self.scenes)} unchanged, 0 refreshed); 0 new images'
                              if outcome == 'retained' else f'(0 unchanged, {len(self.scenes)} refreshed)', out)
        with patch.object(refresh, 'decoded_pixels_equal', return_value=True):
            self.assertEqual(self.run_tool(f'windows-2022={reencoded}')[0], 0)
        self.assertEqual(self.snapshot(), before)

    def test_decoded_pixel_comparison_ignores_encoding_and_nothing_else(self):
        try:
            from PIL import Image
        except ImportError:
            with self.assertRaises(ImportError):
                import PIL  # noqa: F401  (documents why the remaining checks are skipped)
            self.skipTest('Pillow is optional and not installed')

        def encode(pixels, level, size=(4, 3)):
            image = Image.new('RGB', size, (10, 20, 30))
            for point, color in pixels.items():
                image.putpixel(point, color)
            stream = io.BytesIO()
            image.save(stream, 'PNG', compress_level=level)
            return stream.getvalue()
        base = encode({(1, 1): (200, 0, 0)}, 0)
        self.assertNotEqual(base, encode({(1, 1): (200, 0, 0)}, 9))
        self.assertIs(refresh.decoded_pixels_equal(base, encode({(1, 1): (200, 0, 0)}, 9)), True)
        for other in (encode({(1, 1): (201, 0, 0)}, 9), encode({(1, 1): (200, 0, 0)}, 9, (5, 3)), b'not a png'):
            self.assertIs(refresh.decoded_pixels_equal(base, other), False)
        with patch.dict(sys.modules, {'PIL': None}):
            self.assertIsNone(refresh.decoded_pixels_equal(base, base))

    def test_every_reviewed_receipt_names_a_stored_image_with_matching_bytes(self):
        directory = visual.ROOT / 'tests/fixtures/visual-baselines'
        digests = {}
        for path in sorted(directory.glob('*.json')):
            for metadata in refresh.read_receipts(path).values():
                digests.setdefault(metadata['image_sha256'], path.name)
        self.assertGreater(len(digests), 0)
        for digest, owner in digests.items():
            with self.subTest(digest=digest[:12], receipts=owner):
                self.assertIsNotNone(refresh.stored_image(directory / 'images', digest))


if __name__ == '__main__':
    unittest.main()
