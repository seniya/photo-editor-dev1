#!/usr/bin/env python3
"""Windows 오너 패키지의 누락/변조를 검사하고 별도 버전 폴더에 설치한다."""
import argparse
import hashlib
import json
import pathlib
import re
import runpy
import shutil
import stat
import struct
import tempfile
import zipfile

TARGET = 'x86_64-pc-windows-msvc'
DXC = runpy.run_path(str(pathlib.Path(__file__).with_name('fetch-dxc.py')))


def relative(value):
    """Windows 별칭·드라이브·상위 이동을 차단해 모든 파일을 선택한 폴더 안에 제한한다."""
    path = pathlib.PurePosixPath(value)
    if not value or '\\' in value or path.is_absolute() or '..' in path.parts or not path.parts:
        raise ValueError(f'unsafe package path: {value}')
    reserved = {'CON', 'PRN', 'AUX', 'NUL', *(f'COM{i}' for i in range(1, 10)), *(f'LPT{i}' for i in range(1, 10))}
    for part in path.parts:
        if part.endswith(('.', ' ')) or any(ord(c) < 32 or c in '<>:"|?*' for c in part) or part.split('.')[0].upper() in reserved:
            raise ValueError(f'unsafe Windows filename: {value}')
    if path.as_posix() != value: raise ValueError(f'noncanonical path: {value}')
    return path


def digest(path):
    """파일 전체를 메모리에 올리지 않고 정확한 바이트를 확인한다."""
    with path.open('rb') as stream: return hashlib.file_digest(stream, 'sha256').hexdigest()


def verify_pe(path):
    """실행하지 않고 PE 서명·AMD64·PE32+ 헤더를 검사한다."""
    with path.open('rb') as stream:
        header = stream.read(64)
        if len(header) < 64 or header[:2] != b'MZ': raise ValueError('missing DOS header')
        offset = struct.unpack_from('<I', header, 60)[0]
        if offset < 64 or offset > path.stat().st_size - 26: raise ValueError('invalid PE offset')
        stream.seek(offset)
        pe = stream.read(26)
        if pe[:4] != b'PE\0\0' or struct.unpack_from('<H', pe, 4)[0] != 0x8664 or struct.unpack_from('<H', pe, 24)[0] != 0x20b:
            raise ValueError('not Windows x64 PE32+')


def verify(root):
    """목록 누락/추가/중복과 고지·실행본·Cargo.lock의 연결을 검사한다. 서명 검사는 아니다."""
    if root.is_symlink(): raise ValueError('package root cannot be a symlink')
    manifest = json.loads((root / 'manifest.json').read_text(encoding='utf-8-sig'))
    if manifest.get('schema') != 1 or manifest.get('target') != TARGET or manifest.get('kind') != 'owner-local-test':
        raise ValueError('unsupported package manifest')
    commit = manifest['commit']
    if not re.fullmatch('[a-f0-9]{40}', commit): raise ValueError('full source commit required')
    if f'({commit[:12]}; windows-x86_64; libraw=true)' not in manifest['identity']:
        raise ValueError('package identity mismatch')
    expected = {'manifest.json'}
    folded = {'manifest.json'}
    for entry in manifest['files']:
        name = relative(entry['path']).as_posix()
        if name.casefold() in folded: raise ValueError('duplicate/case-colliding manifest entry')
        folded.add(name.casefold())
        expected.add(name)
        path = root / name
        if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()) or not path.is_file():
            raise ValueError(f'missing/unsafe package file: {name}')
        if path.stat().st_size != entry['bytes'] or digest(path) != entry['sha256']:
            raise ValueError(f'package hash mismatch: {name}')
    actual = {'manifest.json'}
    for path in root.rglob('*'):
        if path.is_symlink(): raise ValueError('package contains symlink')
        if path.is_file(): actual.add(path.relative_to(root).as_posix())
    if actual != expected: raise ValueError('unlisted package files')
    required = {'studio.exe', 'Cargo.lock', 'notices/inventory.json', 'sources/LibRaw-0.22.2.tar.gz', 'sources/LICENSE.CDDL', 'sources/COPYRIGHT', 'docs/guides/beta-guide.md', 'docs/guides/update-rollback.md'}
    if not required <= expected: raise ValueError('required package files absent')
    verify_pe(root / 'studio.exe')
    DXC['verify'](root)
    inventory = json.loads((root / 'notices/inventory.json').read_text(encoding='utf-8-sig'))
    if inventory.get('schema') != 1 or inventory.get('target') != TARGET or inventory.get('mode') != 'observed-build-plus-resolved':
        raise ValueError('actual Windows build notice inventory required')
    if inventory['executable_sha256'] != digest(root / 'studio.exe') or inventory['cargo_lock_sha256'] != digest(root / 'Cargo.lock'):
        raise ValueError('notices refer to different executable/lockfile')
    if not inventory.get('packages') or not inventory.get('rust_runtime'): raise ValueError('empty dependency/runtime notices')
    for package in inventory['packages']:
        if not package.get('files') or not package.get('archive'): raise ValueError('missing crate notices/source archive')
        for entry in [*package['files'], package['archive']]:
            name = 'notices/' + relative(entry['path']).as_posix()
            if name not in expected or digest(root / name) != entry['sha256']: raise ValueError('notice inventory file mismatch')
    for entry in inventory['rust_runtime']:
        name = 'notices/' + relative(entry['path']).as_posix()
        if name not in expected or digest(root / name) != entry['sha256']: raise ValueError('runtime notice mismatch')
    if digest(root / 'sources/LibRaw-0.22.2.tar.gz') != 'de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa':
        raise ValueError('LibRaw source hash mismatch')
    return manifest


def install(archive, versions):
    """검사된 ZIP을 새 커밋 폴더에만 공개하며 기존 실행본·카탈로그를 수정하지 않는다."""
    versions.mkdir(parents=True, exist_ok=True)
    if versions.is_symlink(): raise ValueError('versions directory cannot be symlink')
    with tempfile.TemporaryDirectory(prefix='.install-', dir=versions) as temporary:
        stage = pathlib.Path(temporary) / 'package'
        stage.mkdir()
        with zipfile.ZipFile(archive) as zipped:
            seen = set()
            size = 0
            for entry in zipped.infolist():
                name = relative(entry.filename.rstrip('/'))
                key = name.as_posix().casefold()
                if key in seen or stat.S_ISLNK(entry.external_attr >> 16): raise ValueError('duplicate/symlink ZIP entry')
                seen.add(key)
                size += entry.file_size
                if size > 4 * 1024**3: raise ValueError('package unpack size exceeds 4GiB')
                path = stage / name
                if entry.is_dir(): path.mkdir(parents=True, exist_ok=True)
                else:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    with zipped.open(entry) as source, path.open('xb') as destination: shutil.copyfileobj(source, destination)
        manifest = verify(stage)
        destination = versions / manifest['commit']
        if destination.exists(): raise ValueError('version already installed; choose its existing executable')
        stage.rename(destination)
    return destination


def main():
    """검사 또는 명시적 새 버전 설치만 수행하고 실행·다운로드·자동 업데이트하지 않는다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('operation', choices=['verify', 'install'])
    parser.add_argument('package', type=pathlib.Path)
    parser.add_argument('--versions', type=pathlib.Path)
    args = parser.parse_args()
    try:
        if args.operation == 'verify': print(f"verified: {verify(args.package)['commit']}")
        else:
            if args.versions is None: raise ValueError('--versions is required')
            print(install(args.package, args.versions))
    except (ValueError, OSError, KeyError, TypeError, zipfile.BadZipFile) as error: parser.exit(1, f'{error}\n')


if __name__ == '__main__':
    main()
