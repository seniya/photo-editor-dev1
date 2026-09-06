#!/usr/bin/env python3
"""실제 Cargo에서 LibRaw 경로의 미설정→설정→해제 캐시 전환을 검사한다. Linux 명시 실행용."""
import os
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]


def check(environment, missing_source=None):
    """성공 캐시 또는 명시한 소스 부재 오류인지 판정하고 다른 실패를 숨기지 않는다."""
    result = subprocess.run(['cargo', 'check', '--locked', '-p', 'photo-raw', '--features', 'libraw'],
                            cwd=ROOT, env=environment, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    print(result.stdout)
    if missing_source is None:
        assert result.returncode == 0, 'default LibRaw check failed'
    else:
        assert result.returncode != 0 and 'LibRaw 소스를 찾을 수 없다' in result.stdout and str(missing_source) in result.stdout, 'stale native cache or unexpected build failure'


def main():
    """기본 빌드 뒤 두 번 소스를 바꾸고 환경을 해제해 실제 재평가와 복원을 확인한다."""
    environment = dict(os.environ)
    environment.pop('LIBRAW_SRC_DIR', None)
    environment.pop('LIBRAW_INSTALL_DIR', None)
    check(environment)
    try:
        with tempfile.TemporaryDirectory(prefix='libraw-env-') as temporary:
            root = pathlib.Path(temporary)
            changed = dict(environment, LIBRAW_INSTALL_DIR=str(root/'absent-install'))
            for name in ('missing-first', 'missing-second'):
                source = root/name
                changed['LIBRAW_SRC_DIR'] = str(source)
                check(changed, source)
    finally:
        check(environment)
    print('PASS: initial environment change, source change and reset; expected missing-source failures observed')


if __name__ == '__main__':
    main()
