"""Linux tests for archive verification/publication; never execute Windows binaries."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest
import zipfile

spec = importlib.util.spec_from_file_location('fetch_dxc', Path(__file__).parents[1] / 'fetch-dxc.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class DxcInstallTests(unittest.TestCase):
    """Exercise corruption, required notices, repeat installation and existing-file preservation."""

    def test_verified_install_is_repeatable_and_preserves_changes(self):
        """A verified archive publishes only x64 runtime/notices and never overwrites changed files."""
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / 'sample.zip'
            with zipfile.ZipFile(archive, 'w') as output:
                for entry in module.FILES:
                    output.writestr(entry, entry.encode())
                output.writestr('../escape.dll', b'excluded')
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            with self.assertRaises(ValueError):
                module.install(archive, root / 'bin')
            self.assertFalse((root / 'bin').exists())
            installed = module.install(archive, root / 'bin', digest)
            self.assertFalse((root / 'escape.dll').exists())
            self.assertEqual(installed, module.install(archive, root / 'bin', digest))
            (installed / 'dxcompiler.dll').write_bytes(b'keep')
            with self.assertRaises(FileExistsError):
                module.install(archive, root / 'bin', digest)
            self.assertEqual(b'keep', (installed / 'dxcompiler.dll').read_bytes())

    def test_missing_notice_prevents_publication(self):
        """Even a matching digest cannot publish a partial runtime without notices."""
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / 'sample.zip'
            with zipfile.ZipFile(archive, 'w') as output:
                output.writestr('bin/x64/dxcompiler.dll', b'fixture')
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            with self.assertRaises(KeyError):
                module.install(archive, root / 'bin', digest)
            self.assertFalse((root / 'bin').exists())


if __name__ == '__main__':
    unittest.main()
