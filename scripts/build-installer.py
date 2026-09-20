#!/usr/bin/env python3
"""검증된 Windows 오너 패키지로 사용자별 독립 개발 설치 EXE를 만든다."""
import argparse
import json
import os
import pathlib
import runpy
import shutil
import subprocess
import tempfile

PACKAGE = runpy.run_path(str(pathlib.Path(__file__).with_name('package-integrity.py')))


def quoted(value, runtime=True):
    """경로를 NSIS 문자열로 인용하며 변수/명령 주입과 줄 구분을 차단한다."""
    value = str(value)
    if any(ord(c) < 32 for c in value) or "${" in value:
        raise ValueError('control characters in installer path')
    if runtime:
        value = value.replace("$", "$$")
    return '"' + value.replace('"', '$\\"') + '"'


def script(payload, manifest, output):
    """새 버전 폴더 설치와 정확한 설치 파일만 제거하는 개발용 스크립트를 생성한다."""
    commit = manifest['commit']
    # 이 함수도 직접 호출될 수 있으므로 식별자와 파일 이름을 다시 검사한다.
    import re
    if not re.fullmatch('[a-f0-9]{40}', commit):
        raise ValueError('invalid installer commit')
    names = ['manifest.json', *(entry['path'] for entry in manifest['files'])]
    reserved = {'uninstall.exe', '.install.lock', '.installed.ini'}
    for name in names:
        PACKAGE['relative'](name)
        if name.casefold() in reserved:
            raise ValueError('installer-owned filename in payload')
    folders = sorted({str(pathlib.PurePosixPath(name).parent) for name in names})
    lines = [
        'Unicode true', 'RequestExecutionLevel user', 'SetCompressor lzma',
        'CRCCheck force', '!include "x64.nsh"', '!include "LogicLib.nsh"',
        f'Name "Photo Editor Development {commit[:12]}"', f'OutFile {quoted(output, runtime=False)}',
        f'InstallDir "$LOCALAPPDATA\\photo-editor-dev1\\versions\\{commit}"',
        'Page directory', 'Page instfiles', 'UninstPage uninstConfirm', 'UninstPage instfiles',
        '; 개발 설치는 기존 버전/DB를 바꾸거나 실행하지 않는다.',
        'Function .onInit', '  SetShellVarContext current',
        f'  IfFileExists "$SMPROGRAMS\\Photo Editor Development {commit}.lnk" 0 +2', '    Abort',
        '  ${IfNot} ${RunningX64}', '    MessageBox MB_ICONSTOP "Windows x64 is required."',
        '    Abort', '  ${EndIf}', 'FunctionEnd',
        '; 선택한 폴더의 기존 파일은 설치 전에 거절한다.',
        'Function .onVerifyInstDir', '  IfFileExists "$INSTDIR\\*.*" 0 empty',
        '    Abort', '  empty:', 'FunctionEnd',
        'Section "Install"', '  SetShellVarContext current',
        '  IfFileExists "$INSTDIR\\*.*" install_failed 0',
        '  CreateDirectory "$INSTDIR"',
        '  System::Call \'kernel32::CreateFileW(w "$INSTDIR\\.install.lock", i 0x40000000, i 0, p 0, i 1, i 0x80, p 0) p.r9\'',
        '  StrCmp $9 -1 install_failed', '  ClearErrors',
    ]
    for folder in folders:
        suffix = '' if folder == '.' else '\\' + folder.replace('/', '\\').replace('$', '$$')
        lines.append(f'  SetOutPath "$INSTDIR{suffix}"')
        for name in names:
            if str(pathlib.PurePosixPath(name).parent) == folder:
                lines.append(f'  File {quoted("/oname=" + pathlib.PurePosixPath(name).name)} {quoted(payload / name, runtime=False)}')
                lines.append('  IfErrors extraction_failed')
    lines += [
        '  WriteUninstaller "$INSTDIR\\uninstall.exe"', '  IfErrors extraction_failed',
        f'  WriteINIStr "$INSTDIR\\.installed.ini" "install" "commit" "{commit}"',
        '  WriteINIStr "$INSTDIR\\.installed.ini" "install" "directory" "$INSTDIR"', '  IfErrors extraction_failed',
        '  System::Call \'kernel32::CloseHandle(p r9)\'', '  Delete "$INSTDIR\\.install.lock"',
        '  SetOutPath "$INSTDIR"',
        f'  CreateShortcut "$SMPROGRAMS\\Photo Editor Development {commit}.lnk" "$INSTDIR\\studio.exe"',
        '  Goto installed', '  extraction_failed:',
        '  System::Call \'kernel32::CloseHandle(p r9)\'',
        '  ; 부분 설치는 보존하고 다시 설치할 새 폴더를 안내한다.',
        '  install_failed:', '  SetErrorLevel 1',
        '  MessageBox MB_ICONSTOP "Installation failed or folder is not empty. Existing data was preserved. Choose a new empty folder."',
        '  Abort', '  installed:', 'SectionEnd',
        '; 재귀 삭제 없이 이 빌드에 포함한 파일만 제거한다. DB/RAW는 별도 위치에 남는다.',
        'Section "Uninstall"', '  SetShellVarContext current', '  SetOutPath "$TEMP"',
        '  ReadINIStr $0 "$INSTDIR\\.installed.ini" "install" "commit"',
        f'  StrCmp $0 "{commit}" 0 uninstall_failed',
        '  ReadINIStr $0 "$INSTDIR\\.installed.ini" "install" "directory"',
        '  StrCmp $0 "$INSTDIR" 0 uninstall_failed',
        '  IfFileExists "$INSTDIR\\.install.lock" uninstall_failed 0',
        '  System::Call \'kernel32::CreateFileW(w "$INSTDIR\\studio.exe", i 0x80000000, i 0, p 0, i 3, i 0x80, p 0) p.r9\'',
        '  StrCmp $9 -1 uninstall_failed', '  System::Call \'kernel32::CloseHandle(p r9)\'',

    ]
    for name in names:
        lines.append('  Delete "$INSTDIR\\' + name.replace('/', '\\').replace('$', '$$') + '"')
    lines += ['  Delete "$INSTDIR\\uninstall.exe"', '  Delete "$INSTDIR\\.installed.ini"',
              f'  Delete "$SMPROGRAMS\\Photo Editor Development {commit}.lnk"']
    parents = set()
    for name in names:
        parents.update(str(p) for p in pathlib.PurePosixPath(name).parents if str(p) != '.')
    for folder in sorted(parents, key=lambda p: (-len(p.split('/')), p)):
        lines.append('  RMDir "$INSTDIR\\' + folder.replace('/', '\\').replace('$', '$$') + '"')
    lines += ['  RMDir "$INSTDIR"', '  Goto uninstalled', '  uninstall_failed:', '  SetErrorLevel 1', '  MessageBox MB_ICONSTOP "Close the application and run the uninstaller from its original completed installation."', '  Abort', '  uninstalled:', 'SectionEnd']
    return '\n'.join(lines) + '\n'


def build(package, destination, compiler='makensis'):
    """검증한 불변 사본만 컴파일하고 새 산출물 폴더에 EXE/해시 근거를 원자 공개한다."""
    package, destination = pathlib.Path(package), pathlib.Path(destination)
    if destination.exists() or destination.is_symlink():
        raise ValueError('installer output already exists')
    original = PACKAGE['verify'](package)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.installer-', dir=destination.parent) as temporary:
        temporary = pathlib.Path(temporary).resolve()
        payload = temporary / 'payload'
        shutil.copytree(package, payload, symlinks=True)
        snapshot = PACKAGE['verify'](payload)
        if snapshot != original:
            raise ValueError('package changed during installer snapshot')
        artifact = temporary / 'artifact'
        artifact.mkdir()
        output = artifact / 'setup.exe'
        source = temporary / 'installer.nsi'
        source.write_text(script(payload, snapshot, output), encoding='utf-8-sig')
        prefix = '/' if os.name == 'nt' else '-'
        subprocess.run([compiler, prefix + 'NOCD', prefix + 'V2', str(source)],
                                   check=True, capture_output=True, timeout=300)
        if not output.is_file() or output.stat().st_size < 64:
            raise ValueError('installer compiler produced no executable')
        with output.open('rb') as stream:
            if stream.read(2) != b'MZ':
                raise ValueError('installer is not a Windows executable')
        receipt = {'schema': 1, 'kind': 'development-installer', 'commit': snapshot['commit'],
                   'target': PACKAGE['TARGET'], 'package_manifest_sha256': PACKAGE['digest'](payload / 'manifest.json'),
                   'setup_sha256': PACKAGE['digest'](output), 'setup_bytes': output.stat().st_size,
                   'installer_script_sha256': PACKAGE['digest'](source),
                   'windows_execution': 'not-tested-by-builder', 'signed': False}
        (artifact / 'build.json').write_text(json.dumps(receipt, indent=2) + '\n', encoding='utf-8')
        # Windows rename도 기존 디렉터리를 교체하지 않는다. Linux는 빈 폴더 경쟁을 아래 재검사한다.
        if destination.exists():
            raise ValueError('installer output appeared during build')
        artifact.rename(destination)
        return receipt


def main():
    """명시한 Windows 패키지의 개발 설치 EXE만 만들고 게시하거나 실행하지 않는다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=pathlib.Path)
    parser.add_argument('destination', type=pathlib.Path)
    parser.add_argument('--compiler', default='makensis')
    args = parser.parse_args()
    print(json.dumps(build(args.package, args.destination, args.compiler), indent=2))


if __name__ == '__main__':
    main()
