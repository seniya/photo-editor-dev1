"""고지 누락·잘못된 빌드·패키지 변조·실패한 설치의 기존 자료 보존을 검사한다."""
import copy
import hashlib
import importlib.util
import json
import pathlib
import shutil
import struct
import tempfile
import unittest
from unittest import mock
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]


def load(name):
    """하이픈을 포함한 유지보수 CLI를 독립 모듈로 읽는다."""
    spec = importlib.util.spec_from_file_location(name, ROOT / 'scripts' / f'{name}.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


NOTICES = load('collect-notices')
PACKAGE = load('package-integrity')


def sha(content):
    """검사 자료의 예상 바이트 해시를 만든다."""
    return hashlib.sha256(content).hexdigest()


class NoticeTests(unittest.TestCase):
    """실제 Cargo 캐시 구조를 닮은 독립 fixture로 수집 실패를 재현한다."""
    def setUp(self):
        """앱 하나와 일반/개발 의존성을 분리한 최소 그래프를 준비한다."""
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        (self.root / 'docs/legal').mkdir(parents=True)
        (self.root / 'docs/legal/notice-supplements.json').write_text('{"설명": "UTF-8 고지 검사"}', encoding='utf-8')
        self.crate = self.root / 'registry/src/test-index/dep-1.0.0'
        self.crate.mkdir(parents=True)
        (self.crate / 'Cargo.toml').write_text('[package]')
        (self.crate / 'LICENSE-MIT').write_text('fixture permission text')
        archive = self.root / 'registry/cache/test-index/dep-1.0.0.crate'
        archive.parent.mkdir(parents=True)
        archive.write_bytes(b'fixture archive')
        source = 'registry+https://github.com/rust-lang/crates.io-index'
        (self.root / 'Cargo.lock').write_text(f'[[package]]\nname="dep"\nversion="1.0.0"\nsource="{source}"\nchecksum="{sha(b"fixture archive")}"\n')
        self.metadata = dict(workspace_members=['studio'], packages=[dict(id='studio', name='studio', version='0.0.0', source=None), dict(id='dep',name='dep', version='1.0.0', source=source, manifest_path=str(self.crate/'Cargo.toml'),license='MIT',authors=['fixture'],repository=None)], resolve=dict(nodes=[dict(id='studio', deps=[dict(pkg='dep',dep_kinds=[dict(kind=None)])], features=['libraw']),dict(id='dep',deps=[],features=['std'])]))

    def test_collects_original_text_archive_and_features(self):
        """고지·원본 archive·피처는 정확히 보존되며 계획 목록을 실제 빌드로 표시하지 않는다."""
        output = self.root / 'notices'
        result = NOTICES.collect(self.metadata, self.root, output)
        self.assertEqual(result['mode'], 'resolved-plan-only')
        self.assertEqual(result['packages'][0]['resolved_features'], ['std'])
        self.assertIsNone(result['packages'][0]['observed_features'])
        self.assertEqual((output/'dep@1.0.0/LICENSE-MIT').read_text(), 'fixture permission text')
        with self.assertRaises(ValueError): NOTICES.collect(self.metadata,self.root,output)

    def test_missing_text_or_tampered_archive_never_publishes(self):
        """누락 고지와 archive 체크섬 불일치는 출력 폴더를 남기지 않는다."""
        (self.crate/'LICENSE-MIT').unlink()
        with self.assertRaises(ValueError): NOTICES.collect(self.metadata,self.root,self.root/'missing')
        self.assertFalse((self.root/'missing').exists())
        (self.crate/'LICENSE-MIT').write_text('restored')
        (self.root/'registry/cache/test-index/dep-1.0.0.crate').write_bytes(b'changed')
        with self.assertRaises(ValueError): NOTICES.collect(self.metadata,self.root,self.root/'tampered')
        self.assertFalse((self.root/'tampered').exists())

    def test_dev_dependencies_are_excluded(self):
        """dev-only 의존성과 정상/빌드 경로를 혼동하지 않는다."""
        self.metadata['resolve']['nodes'][0]['deps'].append(dict(pkg='test-only',dep_kinds=[dict(kind='dev')]))
        self.assertEqual(NOTICES.resolved_ids(self.metadata), {'studio','dep'})

    def test_failed_wrong_target_or_missing_artifacts_rejected(self):
        """실패/다른 타깃의 JSON을 Windows release 근거로 쓰지 않는다."""
        artifact = self.root/'artifacts.jsonl'
        artifact.write_text(json.dumps(dict(reason='build-finished',success=False)))
        with self.assertRaises(ValueError): NOTICES.observed_artifacts(artifact, NOTICES.TARGET)
        item=dict(reason='compiler-artifact',package_id='studio',target=dict(name='studio'),executable='/tmp/linux/release/studio',profile=dict(test=False),features=['libraw'])
        artifact.write_text(json.dumps(item))
        with self.assertRaises(ValueError): NOTICES.observed_artifacts(artifact, NOTICES.TARGET)

    def test_observed_build_binds_executable_features_and_runtime(self):
        """성공 빌드 fixture의 실행본·관측 피처·Rust 고지를 연결하고 누락 런타임을 거부한다."""
        exe = self.root / NOTICES.TARGET / 'release/studio.exe'
        exe.parent.mkdir(parents=True)
        exe.write_bytes(b'fixture executable; never executed')
        artifacts = self.root / 'success.jsonl'
        records = [dict(reason='compiler-artifact',package_id='dep',target=dict(name='dep'),executable=None,features=['actual-feature']),
                   dict(reason='compiler-artifact',package_id='studio',target=dict(name='studio'),executable=str(exe),profile=dict(test=False),features=['libraw']),
                   dict(reason='build-finished',success=True)]
        artifacts.write_text('\n'.join(json.dumps(r) for r in records))
        with self.assertRaises(ValueError):
            NOTICES.collect(self.metadata,self.root,self.root/'missing-runtime',artifacts=artifacts)
        self.assertFalse((self.root/'missing-runtime').exists())
        sysroot = self.root / 'sysroot'
        rust = sysroot / 'share/doc/rust'
        (rust/'licenses').mkdir(parents=True)
        (rust/'COPYRIGHT-library.html').write_text('fixture runtime copyright')
        (rust/'licenses/LICENSE-MIT').write_text('fixture runtime license')
        result = NOTICES.collect(self.metadata,self.root,self.root/'observed',artifacts=artifacts,rust_sysroot=sysroot)
        self.assertEqual(result['mode'],'observed-build-plus-resolved')
        self.assertEqual(result['executable_sha256'],sha(exe.read_bytes()))
        self.assertEqual(result['packages'][0]['observed_features'],['actual-feature'])
        self.assertEqual(len(result['rust_runtime']),2)

    def test_real_libraw_source_modification_is_detected(self):
        """고정 원본 tarball 추출·재사용과 수정된 빌드 소스 거부를 확인한다."""
        output = self.root/'source'
        NOTICES.prepare_source(ROOT,output)
        NOTICES.prepare_source(ROOT,output)
        (output/'libraw/libraw.h').write_text('modified header')
        with self.assertRaises(ValueError): NOTICES.prepare_source(ROOT,output)


class PackageTests(unittest.TestCase):
    """실행하지 않는 PE 헤더 fixture로 설치 전 검사와 이전 자료 보존을 검증한다."""
    def setUp(self):
        """필수 파일·원본 소스·연결된 고지 목록을 갖춘 작은 시험 패키지를 만든다."""
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.package = self.root/'package'
        self.package.mkdir()
        pe = bytearray(128)
        pe[:2]=b'MZ'; struct.pack_into('<I',pe,60,64)
        pe[64:68]=b'PE\0\0'; struct.pack_into('<H',pe,68,0x8664); struct.pack_into('<H',pe,88,0x20b)
        files={'studio.exe': bytes(pe),'Cargo.lock':b'fixture lock','sources/LICENSE.CDDL':b'fixture','sources/COPYRIGHT':b'fixture', 'docs/guides/beta-guide.md':b'fixture','docs/guides/update-rollback.md':b'fixture','notices/dep/LICENSE':b'fixture license','notices/dep/source.crate':b'fixture source','notices/rust/COPYRIGHT':b'fixture Rust'}
        for name,content in files.items():
            path=self.package/name; path.parent.mkdir(parents=True,exist_ok=True); path.write_bytes(content)
        shutil.copyfile(ROOT/'vendor/build/LibRaw-0.22.2.tar.gz',self.package/'sources/LibRaw-0.22.2.tar.gz')
        self.inventory=dict(schema=1,target=PACKAGE.TARGET,mode='observed-build-plus-resolved',executable_sha256=sha(bytes(pe)),cargo_lock_sha256=sha(files['Cargo.lock']),packages=[dict(files=[dict(path='dep/LICENSE',sha256=sha(files['notices/dep/LICENSE']))],archive=dict(path='dep/source.crate',sha256=sha(files['notices/dep/source.crate'])))],rust_runtime=[dict(path='rust/COPYRIGHT',sha256=sha(files['notices/rust/COPYRIGHT']))])
        self.write_inventory()
        runtime = self.package / PACKAGE.DXC['DIRECTORY']
        runtime.mkdir(parents=True)
        hashes = {}
        for name in PACKAGE.DXC['FILE_SHA256']:
            content = ('DXC fixture ' + name).encode()
            (runtime / name).write_bytes(content)
            hashes[name] = sha(content)
        patch = mock.patch.dict(PACKAGE.DXC['FILE_SHA256'], hashes, clear=True)
        patch.start()
        self.addCleanup(patch.stop)
        self.commit='a'*40
        self.manifest=dict(schema=1,target=PACKAGE.TARGET,kind='owner-local-test',commit=self.commit,identity=f'studio 0.0.0 ({self.commit[:12]}; windows-x86_64; libraw=true)')
        self.write_manifest()

    def write_inventory(self):
        """fixture 고지와 실행 파일의 연결 목록을 저장한다."""
        (self.package/'notices/inventory.json').write_text(json.dumps(self.inventory))

    def write_manifest(self):
        """변조 경로별 검사에서 외부 manifest와 내부 연결 검사를 분리한다."""
        self.manifest['files']=[dict(path=p.relative_to(self.package).as_posix(),bytes=p.stat().st_size,sha256=PACKAGE.digest(p)) for p in self.package.rglob('*') if p.is_file() and p.name!='manifest.json']
        (self.package/'manifest.json').write_text(json.dumps(self.manifest))

    def zip(self):
        """검사할 ZIP은 시험 패키지의 상대 경로만 담는다."""
        path=self.root/'package.zip'
        with zipfile.ZipFile(path,'w') as zipped:
            for file in self.package.rglob('*'):
                if file.is_file(): zipped.write(file,file.relative_to(self.package))
        return path

    def test_install_and_duplicate_preserve_catalog_and_old_version(self):
        """새 버전만 추가하고 중복 설치·카탈로그/이전 실행본을 보존한다."""
        versions=self.root/'versions'; old=versions/'old';old.mkdir(parents=True)
        (old/'studio.exe').write_bytes(b'old'); db=self.root/'catalog.sqlite';db.write_bytes(b'catalog')
        result=PACKAGE.install(self.zip(),versions)
        self.assertEqual(result,versions/self.commit)
        with self.assertRaises(ValueError): PACKAGE.install(self.root/'package.zip',versions)
        self.assertEqual(db.read_bytes(),b'catalog');self.assertEqual((old/'studio.exe').read_bytes(),b'old')
        self.assertEqual(set(p.name for p in versions.iterdir()),{'old',self.commit})

    def test_dxc_missing_changed_or_unlisted_is_rejected_before_install(self):
        """manifest를 다시 만든 경우도 DXC DLL/고지 누락과 변조를 거부하고 설치를 남기지 않는다."""
        runtime = self.package / PACKAGE.DXC['DIRECTORY']
        for name in ('dxcompiler.dll', 'dxil.dll', 'LICENSE-MS.txt', 'SOURCE.txt'):
            path = runtime / name
            content = path.read_bytes()
            for change in ('missing', 'modified'):
                if change == 'missing': path.unlink()
                else: path.write_bytes(b'changed runtime')
                self.write_manifest()
                versions = self.root / 'versions'
                with self.assertRaises(ValueError): PACKAGE.install(self.zip(), versions)
                self.assertEqual(list(versions.iterdir()), [])
                path.write_bytes(content)
        (runtime / 'extra.dll').write_bytes(b'unexpected')
        self.write_manifest()
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)

    def test_corruption_and_unlisted_files_rejected(self):
        """파일 변조·목록에 없는 추가 파일을 검사한다."""
        (self.package/'Cargo.lock').write_bytes(b'changed')
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)
        (self.package/'Cargo.lock').write_bytes(b'fixture lock')
        (self.package/'extra').write_bytes(b'unlisted')
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)

    def test_plan_inventory_and_pe_machine_mismatch_rejected(self):
        """계획상 고지나 x86 실행 파일은 실제 Windows x64 패키지가 아니다."""
        self.inventory['mode']='resolved-plan-only';self.write_inventory();self.write_manifest()
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)
        self.inventory['mode']='observed-build-plus-resolved';self.write_inventory()
        pe=bytearray((self.package/'studio.exe').read_bytes());struct.pack_into('<H',pe,68,0x14c);(self.package/'studio.exe').write_bytes(pe)
        self.inventory['executable_sha256']=sha(pe);self.write_inventory();self.write_manifest()
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)

    def test_notice_archive_mismatch_rejected_even_with_new_manifest(self):
        """외부 manifest를 갱신해도 고지 내부의 소스 해시와 연결이 어긋나면 거부한다."""
        (self.package/'notices/dep/source.crate').write_bytes(b'wrong');self.write_manifest()
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)

    def test_zip_traversal_and_case_aliases_leave_no_install(self):
        """상위 경로 탈출·드라이브·중복 Windows 별칭을 파일 공개 전에 거부한다."""
        for value in ['../outside','C:/outside','NUL.txt','x.','a\\b']:
            with self.assertRaises(ValueError): PACKAGE.relative(value)
        path=self.root/'bad.zip'
        with zipfile.ZipFile(path,'w') as zipped:zipped.writestr('../outside',b'bad')
        versions=self.root/'versions'
        with self.assertRaises(ValueError): PACKAGE.install(path,versions)
        self.assertEqual(list(versions.iterdir()),[]);self.assertFalse((self.root/'outside').exists())
        self.manifest['files'].append(dict(self.manifest['files'][0],path=self.manifest['files'][0]['path'].upper()))
        (self.package/'manifest.json').write_text(json.dumps(self.manifest))
        with self.assertRaises(ValueError): PACKAGE.verify(self.package)


if __name__ == '__main__':
    unittest.main()
