#!/usr/bin/env python3
"""Install pinned Microsoft DXC x64 beside studio, without running Windows binaries."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

VERSION = '1.8.2505.1'
SHA256 = '9ad895a6b039e3a8f8c22a1009f866800b840a74b50db9218d13319e215ea8a4'
URL = 'https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.8.2505.1/dxc_2025_07_14.zip'
DIRECTORY = 'gpu-runtime/dxc-' + VERSION
FILES = {'bin/x64/dxcompiler.dll': 'dxcompiler.dll', 'bin/x64/dxil.dll': 'dxil.dll',
         'LICENSE-LLVM.txt': 'LICENSE-LLVM.txt', 'LICENSE-MIT.txt': 'LICENSE-MIT.txt',
         'LICENSE-MS.txt': 'LICENSE-MS.txt', 'ReleaseNotes.md': 'ReleaseNotes.md'}

# 고정 SHA256 공식 ZIP에서 추출한 파일. 패키지 manifest 자체를 다시 써도 변조를 거부한다.
FILE_SHA256 = {
    'dxcompiler.dll': '5888d3e590f5bfd8743484e7f31313996734adec5741506271a5c6368cbe8ba9',
    'dxil.dll': '0cf5fa4b90f74550166108b3870c883f4a85243976b246b1da3ea90ad5b92015',
    'LICENSE-LLVM.txt': '729615317e28dd03907e46f0fc3b5e88f7853cee61d1a1471d2749335516b46f',
    'LICENSE-MIT.txt': '903df5512f7d02609fed0c780a9b704f5a3eeb6e4d84ebe42a29845c81899a3c',
    'LICENSE-MS.txt': '734f72f239fe7b07b4c7203f294c1a7ce27095687278bab7e56d630d7c672963',
    'ReleaseNotes.md': 'd3ad10d52b810b9aaebad1fcbb2872150aaba763c5461aac711d1ba8f4539a0b',
    'SOURCE.txt': '918ef0467e058df5f0144b610f937d1b5c262eb8c74baf1ada7ce58905410809',
}


def verify(binary_directory):
    """실행본 옆의 고정 DLL·고지·출처를 파일별로 검사하며 누락/변경/추가를 거부한다."""
    root = Path(binary_directory)
    directory = root / DIRECTORY
    if any(path.is_symlink() for path in (root, root / 'gpu-runtime', directory)):
        raise ValueError('DXC runtime directory cannot be a symlink')
    if not directory.is_dir() or {p.name for p in directory.iterdir()} != set(FILE_SHA256):
        raise ValueError('DXC runtime files missing or unexpected')
    for name, expected in FILE_SHA256.items():
        path = directory / name
        if path.is_symlink() or not path.is_file():
            raise ValueError('unsafe DXC runtime file: ' + name)
        with path.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != expected:
                raise ValueError('DXC runtime hash mismatch: ' + name)
    return directory


def install(archive, binary_directory, expected=SHA256):
    """Verify the whole archive, stage only allowlisted files, then publish a new directory."""
    archive, binary_directory = Path(archive), Path(binary_directory).resolve()
    if hashlib.sha256(archive.read_bytes()).hexdigest() != expected:
        raise ValueError('DXC archive SHA256 mismatch; nothing installed')
    destination = binary_directory / DIRECTORY
    # Read all required entries before touching the installation, including license texts.
    with zipfile.ZipFile(archive) as source:
        content = {name: source.read(entry) for entry, name in FILES.items()}
    if any(not data for data in content.values()):
        raise ValueError('DXC archive contains an empty required file')
    content['SOURCE.txt'] = (URL + '\nsha256=' + expected + '\n').encode('utf-8')
    if destination.exists():
        if all((destination / name).is_file() and (destination / name).read_bytes() == data
               for name, data in content.items()):
            return destination
        raise FileExistsError('Existing DXC runtime differs; close studio and inspect ' + str(destination))
    destination.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix='.dxc-', dir=destination.parent))
    try:
        for name, data in content.items():
            (staging / name).write_bytes(data)
        os.rename(staging, destination)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    return destination


def main():
    """Accept an optional cached archive; network download occurs only on explicit invocation."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, help='Use a previously downloaded pinned ZIP')
    parser.add_argument('--verify-only', action='store_true', help='Check installed pinned files without downloading')
    parser.add_argument('--binary-directory', type=Path,
                        default=Path(__file__).resolve().parents[1] / 'target' / 'release')
    args = parser.parse_args()
    if args.verify_only:
        print('Verified DXC runtime: ' + str(verify(args.binary_directory)))
        return
    with tempfile.TemporaryDirectory(prefix='photo-dxc-download-') as temporary:
        archive = args.archive or Path(temporary) / 'dxc.zip'
        if args.archive is None:
            with urllib.request.urlopen(URL, timeout=60) as response, archive.open('wb') as output:
                shutil.copyfileobj(response, output)
        print('DXC runtime: ' + str(install(archive, args.binary_directory)))
        print('PowerShell: $env:WGPU_BACKEND = "dx12"; .\\target\\release\\studio.exe --gpu-check')


if __name__ == '__main__':
    main()
