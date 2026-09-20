#!/usr/bin/env python3
"""격리된 개발 채널의 서명 검증/버전 staging. 독립 Windows 설치 프로그램은 아니다."""
import argparse
import datetime as dt
import hashlib
import json
import os
import pathlib
import re
import runpy
import shutil
import subprocess
import tempfile

PACKAGE = runpy.run_path(str(pathlib.Path(__file__).with_name('package-integrity.py')))
LIMIT = 64 * 1024


def unique_pairs(pairs):
    """서명 JSON의 중복 키를 거부해 도구별 해석 차이를 방지한다."""
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('duplicate manifest key')
        result[key] = value
    return result


def read_limited(path, limit):
    """심볼릭 링크와 상한 초과 파일을 읽기 전에 거부하고 읽는 동안에도 제한한다."""
    if path.is_symlink() or not path.is_file() or path.stat().st_size > limit:
        raise ValueError('unsafe or oversized input')
    with path.open('rb') as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError('input grew beyond limit')
    return data


def verify(manifest, signature, public_key, pin, channel, sequence, now=None):
    """외부 신뢰 pin→RSA 서명→스키마/제품/채널/만료/재전송 순으로 검사한다."""
    data = read_limited(manifest, LIMIT)
    sig = read_limited(signature, 1024)
    key = read_limited(public_key, LIMIT)
    if hashlib.sha256(key).hexdigest() != pin:
        raise ValueError('publisher key pin mismatch')
    with tempfile.TemporaryDirectory(prefix='photo-update-verify-') as directory:
        root = pathlib.Path(directory)
        for name, value in [('manifest', data), ('signature', sig), ('public.pem', key)]:
            (root / name).write_bytes(value)
        # 호출자는 다운로드된 실행본/키를 실행하지 않는다. 설치된 OpenSSL만 사용한다.
        subprocess.run(['openssl', 'rsa', '-pubin', '-in', str(root / 'public.pem'), '-noout'],
                       check=True, capture_output=True, timeout=10)
        subprocess.run(['openssl', 'dgst', '-sha256', '-verify', str(root / 'public.pem'),
                        '-signature', str(root / 'signature'), str(root / 'manifest')],
                       check=True, capture_output=True, timeout=10)
    value = json.loads(data, object_pairs_hook=unique_pairs)
    fields = {'schema', 'product', 'target', 'channel', 'sequence', 'commit', 'archive_sha256',
              'archive_bytes', 'catalog_schema', 'key_id', 'expires'}
    if not isinstance(value, dict) or set(value) != fields:
        raise ValueError('manifest fields mismatch')
    if type(value['schema']) is not int or value['schema'] != 1 or value['product'] != 'photo-editor-dev1' or value['target'] != PACKAGE['TARGET']:
        raise ValueError('wrong product/schema/target')
    if channel != 'development' or value['channel'] != channel or value['key_id'] != pin:
        raise ValueError('unapproved channel/key')
    if type(value['sequence']) is not int or not sequence < value['sequence'] <= 2**53 - 1:
        raise ValueError('replayed or invalid sequence')
    if type(value['archive_bytes']) is not int or not 0 < value['archive_bytes'] <= 4 * 1024**3:
        raise ValueError('invalid archive size')
    if type(value['catalog_schema']) is not int or value['catalog_schema'] != 7:
        raise ValueError('unapproved catalog migration')
    if not re.fullmatch('[a-f0-9]{40}', value['commit']) or not re.fullmatch('[a-f0-9]{64}', value['archive_sha256']):
        raise ValueError('invalid commit/hash')
    expiry = dt.datetime.fromisoformat(value['expires'])
    now = now or dt.datetime.now(dt.timezone.utc)
    if expiry.tzinfo is None or expiry <= now or expiry > now + dt.timedelta(days=90):
        raise ValueError('expired or excessive manifest lifetime')
    return value


def stage(archive, manifest, signature, public_key, pin, root):
    """파일·서명·패키지를 모두 검사한 뒤 새 폴더에 공개한다. 실행/활성 교체/DB 이행은 하지 않는다."""
    root = pathlib.Path(root)
    root.mkdir(parents=True, exist_ok=True)
    if root.is_symlink() or any(p.is_symlink() for p in [root, *root.parents]):
        raise ValueError('unsafe versions directory')
    lock = root / '.update.lock'
    # create_new 잠금: 중단 뒤 남은 잠금은 자동 삭제하지 않으며 사람이 상태를 검토한다.
    with lock.open('xb'):
        pass
    try:
        state_path = root / 'update-state.json'
        state = {'sequence': 0, 'commit': None}
        if state_path.exists():
            state = json.loads(read_limited(state_path, LIMIT), object_pairs_hook=unique_pairs)
            if set(state) != {'sequence', 'commit'} or type(state['sequence']) is not int or state['sequence'] < 0:
                raise ValueError('corrupt update state')
        info = verify(manifest, signature, public_key, pin, 'development', state['sequence'])
        destination = root / info['commit']
        if destination.exists():
            raise ValueError('version already exists; preserve it')
        if archive.is_symlink() or not archive.is_file() or archive.stat().st_size != info['archive_bytes']:
            raise ValueError('archive size/path mismatch')
        with tempfile.TemporaryDirectory(prefix='.update-', dir=root) as temporary:
            temporary = pathlib.Path(temporary)
            snapshot = temporary / 'package.zip'
            count = 0
            digest = hashlib.sha256()
            with archive.open('rb') as source, snapshot.open('xb') as output:
                while data := source.read(1024 * 1024):
                    count += len(data)
                    if count > info['archive_bytes']:
                        raise ValueError('archive grew during copy')
                    digest.update(data)
                    output.write(data)
                output.flush()
                os.fsync(output.fileno())
            if count != info['archive_bytes'] or digest.hexdigest() != info['archive_sha256']:
                raise ValueError('archive hash mismatch')
            staged = PACKAGE['install'](snapshot, temporary / 'versions')
            if staged.name != info['commit']:
                raise ValueError('signed/package commit mismatch')
            # 기존 버전/현재 실행본을 건드리지 않는 디렉터리 공개다.
            staged.rename(destination)
            next_state = temporary / 'state.json'
            with next_state.open('x', encoding='utf-8') as stream:
                json.dump({'sequence': info['sequence'], 'commit': info['commit']}, stream)
                stream.flush()
                os.fsync(stream.fileno())
            os.replace(next_state, state_path)
        return destination
    finally:
        lock.unlink()


def main():
    """명시적으로 지정한 로컬 산출물만 staging하고 결과 경로를 출력한다."""
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['archive', 'manifest', 'signature', 'public-key', 'versions']:
        parser.add_argument('--' + name, type=pathlib.Path, required=True)
    parser.add_argument('--key-sha256', required=True)
    args = parser.parse_args()
    print(stage(args.archive, args.manifest, args.signature, args.public_key, args.key_sha256, args.versions))


if __name__ == '__main__':
    main()
