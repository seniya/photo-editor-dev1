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
    parser.add_argument('--binary-directory', type=Path,
                        default=Path(__file__).resolve().parents[1] / 'target' / 'release')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='photo-dxc-download-') as temporary:
        archive = args.archive or Path(temporary) / 'dxc.zip'
        if args.archive is None:
            with urllib.request.urlopen(URL, timeout=60) as response, archive.open('wb') as output:
                shutil.copyfileobj(response, output)
        print('DXC runtime: ' + str(install(archive, args.binary_directory)))
        print('PowerShell: $env:WGPU_BACKEND = "dx12"; .\\target\\release\\studio.exe --gpu-check')


if __name__ == '__main__':
    main()
