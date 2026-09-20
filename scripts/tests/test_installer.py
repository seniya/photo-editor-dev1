"""독립 설치 빌더의 입력 검증·명령 인용·실제 NSIS 컴파일을 검사한다."""
import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('build_installer', ROOT / 'scripts/build-installer.py')
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class InstallerTests(unittest.TestCase):
    """컴파일 표본은 가짜 payload다. 실행/Windows 설치 성공을 주장하지 않는다."""

    def setUp(self):
        """한글·공백·달러가 있는 제한 표본 패키지를 준비한다."""
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.payload = self.root / '사진 $source'
        self.payload.mkdir()
        self.manifest = {'commit': 'a' * 40, 'files': [{'path': 'studio.exe'}, {'path': 'notices/한글 $name.txt'}]}
        (self.payload / 'manifest.json').write_text(json.dumps(self.manifest))
        (self.payload / 'studio.exe').write_bytes(b'fixture executable; never executed')
        (self.payload / 'notices').mkdir()
        (self.payload / 'notices/한글 $name.txt').write_text('fixture notice')

    def test_script_exact_removal_and_injection_boundaries(self):
        """변수 인용·정확한 파일 삭제·비관리자 권한과 기존 폴더 거절을 확인한다."""
        script = MODULE.script(self.payload, self.manifest, self.root / 'setup.exe')
        self.assertIn('RequestExecutionLevel user', script)
        self.assertIn('사진 $source', script)
        self.assertIn('$$name.txt', script)
        self.assertNotIn('RMDir /r', script)
        self.assertNotIn('ExecWait', script)
        self.assertNotIn('Delete "$INSTDIR\\*', script)
        self.assertIn('IfFileExists "$INSTDIR\\*.*" install_failed', script)
        self.assertIn('CreateFileW', script)
        for name in ['../studio.exe', 'uninstall.exe', '.install.lock', 'x\n!system command']:
            with self.assertRaises(ValueError):
                MODULE.script(self.payload, {'commit': 'a' * 40, 'files': [{'path': name}]}, self.root / 'out')
        with self.assertRaises(ValueError):
            MODULE.quoted('x\n!system command')

    def test_invalid_package_and_failed_compiler_preserve_outputs(self):
        """실제 패키지 검증 실패와 컴파일 실패가 산출물을 게시하지 않는다."""
        destination = self.root / 'build'
        with self.assertRaises((ValueError, KeyError)):
            MODULE.build(self.payload, destination)
        self.assertFalse(destination.exists())
        with mock.patch.dict(MODULE.PACKAGE, {'verify': lambda _: self.manifest}), mock.patch.object(MODULE.subprocess, 'run', side_effect=subprocess.CalledProcessError(1, 'fixture')):
            with self.assertRaises(subprocess.CalledProcessError):
                MODULE.build(self.payload, destination)
        self.assertFalse(destination.exists())
        self.assertFalse(list(self.root.glob('.installer-*')))
        destination.mkdir()
        (destination / 'keep').write_text('preserve')
        with self.assertRaises(ValueError):
            MODULE.build(self.payload, destination)
        self.assertEqual((destination / 'keep').read_text(), 'preserve')

    def test_changed_snapshot_is_rejected_before_compile(self):
        """검증과 사본 사이의 변경은 컴파일 전에 거절한다."""
        with mock.patch.dict(MODULE.PACKAGE, {'verify': mock.Mock(side_effect=[self.manifest, {'commit': 'b' * 40}])}):
            with self.assertRaises(ValueError):
                MODULE.build(self.payload, self.root / 'build')

    @unittest.skipUnless(os.environ.get('PHOTO_NSIS_COMPILER') or shutil.which('makensis'), 'NSIS compiler not supplied')
    def test_real_compiler_builds_pe_and_receipt(self):
        """고정 로컬 NSIS로 설치 EXE를 컴파일하고 receipt 해시를 대조한다."""
        compiler = os.environ.get('PHOTO_NSIS_COMPILER') or shutil.which('makensis')
        destination = self.root / 'build'
        with mock.patch.dict(MODULE.PACKAGE, {'verify': lambda _: self.manifest}):
            receipt = MODULE.build(self.payload, destination, compiler)
        self.assertEqual(receipt['setup_sha256'], MODULE.PACKAGE['digest'](destination / 'setup.exe'))
        self.assertFalse(receipt['signed'])
        self.assertEqual(receipt['windows_execution'], 'not-tested-by-builder')
        self.assertEqual({p.name for p in destination.iterdir()}, {'setup.exe', 'build.json'})


if __name__ == '__main__':
    unittest.main()
