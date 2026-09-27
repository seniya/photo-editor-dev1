"""로컬 테스트 키만 사용한 서명/채널/재전송/부분 파일/원자 staging 회귀."""
import datetime as dt
import hashlib
import json
import pathlib
import runpy
import subprocess
import tempfile
import unittest
from unittest import mock

MODULE = runpy.run_path(str(pathlib.Path(__file__).parents[1] / 'signed-update.py'))


class SignedUpdateTests(unittest.TestCase):
    """실제 RSA 서명으로 신뢰 검사를 하고 패키지 검사는 기존 전용 fixture에 맡긴다."""

    def setUp(self):
        """네트워크 없는 임시 개발 키/manifest/아카이브를 만든다."""
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.private = self.root / 'private.pem'
        self.public = self.root / 'public.pem'
        subprocess.run(['openssl', 'genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048', '-out', str(self.private)], check=True, capture_output=True)
        subprocess.run(['openssl', 'pkey', '-in', str(self.private), '-pubout', '-out', str(self.public)], check=True, capture_output=True)
        self.pin = hashlib.sha256(self.public.read_bytes()).hexdigest()
        self.archive = self.root / 'package.zip'
        self.archive.write_bytes(b'fixture package')
        self.manifest = self.root / 'manifest.json'
        self.signature = self.root / 'signature.bin'
        self.versions = self.root / 'versions'
        self.value = {'schema': 1, 'product': 'photo-editor-dev1', 'channel': 'development',
                      'target': 'x86_64-pc-windows-msvc', 'sequence': 1, 'commit': 'a' * 40,
                      'archive_sha256': hashlib.sha256(self.archive.read_bytes()).hexdigest(),
                      'archive_bytes': self.archive.stat().st_size, 'catalog_schema': 7,
                      'key_id': self.pin, 'expires': (dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=1)).isoformat()}
        self.sign()

    def sign(self):
        """시험 키로 정확한 manifest 바이트를 서명한다."""
        self.manifest.write_text(json.dumps(self.value), encoding='utf-8')
        subprocess.run(['openssl', 'dgst', '-sha256', '-sign', str(self.private), '-out', str(self.signature), str(self.manifest)], check=True, capture_output=True)

    def verify(self, sequence=0):
        """제품 검증기와 고정 외부 pin을 사용한다."""
        return MODULE['verify'](self.manifest, self.signature, self.public, self.pin, 'development', sequence)

    def install_fixture(self, archive, versions):
        """패키지 검증 이후 게시 경계만 격리한다; 실제 ZIP 검사는 기존 검사 묶음이 담당한다."""
        path = versions / ('a' * 40)
        path.mkdir(parents=True)
        (path / 'studio.exe').write_bytes(archive.read_bytes())
        return path

    def stage(self):
        """검증/잠금/staging 함수를 실제 임시 디스크에서 실행한다."""
        return MODULE['stage'](self.archive, self.manifest, self.signature, self.public, self.pin, self.versions)

    def test_signature_tamper_and_external_pin(self):
        """유효 서명을 수락하고 바이트 변조/다른 발행자 pin을 거부한다."""
        self.assertEqual(self.verify()['sequence'], 1)
        self.manifest.write_bytes(self.manifest.read_bytes() + b' ')
        with self.assertRaises(subprocess.CalledProcessError):
            self.verify()
        self.sign()
        self.pin = '0' * 64
        with self.assertRaises(ValueError):
            self.verify()

    def test_signed_wrong_product_channel_version_expiry(self):
        """정상 서명도 잘못된 제품/채널/버전/만료를 정당화하지 않는다."""
        original = self.value.copy()
        for key, value in [('product', 'other'), ('channel', 'stable'), ('sequence', 0), ('sequence', True),
                           ('catalog_schema', 8), ('expires', '2020-01-01T00:00:00+00:00'), ('key_id', '0' * 64)]:
            with self.subTest(key=key, value=value):
                self.value = {**original, key: value}
                self.sign()
                with self.assertRaises(ValueError):
                    self.verify()

    def test_stage_replay_old_files_and_partial_download(self):
        """새 폴더/단조 sequence만 게시하며 기존 앱/DB를 유지한다."""
        self.versions.mkdir()
        old = self.versions / 'old.exe'
        old.write_bytes(b'old app')
        database = self.versions / 'catalog.db'
        database.write_bytes(b'user data')
        self.archive.write_bytes(b'partial')
        with self.assertRaises(ValueError):
            self.stage()
        self.assertFalse((self.versions / 'update-state.json').exists())
        self.archive.write_bytes(b'fixture package')
        with mock.patch.dict(MODULE['PACKAGE'], {'install': self.install_fixture}):
            destination = self.stage()
            self.assertTrue(destination.is_dir())
            with self.assertRaises(ValueError):
                self.stage()
        self.assertEqual(old.read_bytes(), b'old app')
        self.assertEqual(database.read_bytes(), b'user data')
        self.assertEqual(json.loads((self.versions / 'update-state.json').read_text())['sequence'], 1)

    def test_lock_and_failed_package_leave_old_state(self):
        """동시 실행/손상 ZIP에서 sequence를 소비하지 않고 잠금을 정리한다."""
        self.versions.mkdir()
        lock = self.versions / '.update.lock'
        lock.write_bytes(b'other process')
        with self.assertRaises(FileExistsError):
            self.stage()
        self.assertEqual(lock.read_bytes(), b'other process')
        lock.unlink()
        with mock.patch.dict(MODULE['PACKAGE'], {'install': mock.Mock(side_effect=ValueError('bad package'))}):
            with self.assertRaises(ValueError):
                self.stage()
        self.assertFalse(lock.exists())
        self.assertFalse((self.versions / 'update-state.json').exists())

    def test_bad_zip_and_publication_interruption_are_not_activation(self):
        """실제 ZIP 파서 실패와 상태 파일 게시 실패는 기존 앱/DB를 바꾸지 않는다."""
        import zipfile
        with self.assertRaises(zipfile.BadZipFile):
            self.stage()
        self.assertFalse((self.versions / 'update-state.json').exists())
        with mock.patch.dict(MODULE['PACKAGE'], {'install': self.install_fixture}), mock.patch.object(MODULE['os'], 'replace', side_effect=OSError('disk full')):
            with self.assertRaises(OSError):
                self.stage()
        self.assertTrue((self.versions / ('a' * 40)).is_dir())
        self.assertFalse((self.versions / 'update-state.json').exists())
        self.assertFalse((self.versions / '.update.lock').exists())
        # 공개된 새 폴더가 있으면 재시도가 덮어쓰거나 실행하지 않는다.
        with self.assertRaises(ValueError):
            self.stage()


if __name__ == '__main__':
    unittest.main()
