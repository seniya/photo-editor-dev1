#!/usr/bin/env python3
"""검증된 Windows 오너 패키지로 사용자별 설치 EXE(개발 격리/사용자 고정 설치)를 만든다."""
import argparse
import json
import os
import pathlib
import re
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


def payload_names(manifest):
    """manifest의 commit과 설치 파일 이름을 검사하고 설치 대상 이름 목록을 돌려준다."""
    commit = manifest['commit']
    # 스크립트 생성 함수도 직접 호출될 수 있으므로 식별자와 파일 이름을 다시 검사한다.
    if not re.fullmatch('[a-f0-9]{40}', commit):
        raise ValueError('invalid installer commit')
    names = ['manifest.json', *(entry['path'] for entry in manifest['files'])]
    reserved = {'uninstall.exe', '.install.lock', '.installed.ini'}
    for name in names:
        PACKAGE['relative'](name)
        if name.casefold() in reserved:
            raise ValueError('installer-owned filename in payload')
    return commit, names


def native(name):
    """패키지 상대 경로를 NSIS 런타임 문자열 안의 Windows 경로 조각으로 바꾼다."""
    return name.replace('/', '\\').replace('$', '$$')


def extract_lines(payload, names, failure):
    """폴더별 SetOutPath와 File 명령을 만들고 각 추출 실패를 지정 라벨로 보낸다."""
    lines = []
    folders = sorted({str(pathlib.PurePosixPath(name).parent) for name in names})
    for folder in folders:
        suffix = '' if folder == '.' else '\\' + native(folder)
        lines.append(f'  SetOutPath "$INSTDIR{suffix}"')
        for name in names:
            if str(pathlib.PurePosixPath(name).parent) == folder:
                lines.append(f'  File {quoted("/oname=" + pathlib.PurePosixPath(name).name)} {quoted(payload / name, runtime=False)}')
                lines.append(f'  IfErrors {failure}')
    return lines


def removal_lines(names):
    """알려진 설치 파일과 그 하위 폴더만 깊은 순서로 지우는 명령을 만든다(재귀 삭제 없음)."""
    lines = ['  Delete "$INSTDIR\\' + native(name) + '"' for name in names]
    parents = set()
    for name in names:
        parents.update(str(p) for p in pathlib.PurePosixPath(name).parents if str(p) != '.')
    for folder in sorted(parents, key=lambda p: (-len(p.split('/')), p)):
        lines.append('  RMDir "$INSTDIR\\' + native(folder) + '"')
    return lines


def script(payload, manifest, output):
    """새 버전 폴더 설치와 정확한 설치 파일만 제거하는 개발용 스크립트를 생성한다."""
    commit, names = payload_names(manifest)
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
    lines += extract_lines(payload, names, 'extraction_failed')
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
    lines += removal_lines(names)
    lines += ['  Delete "$INSTDIR\\uninstall.exe"', '  Delete "$INSTDIR\\.installed.ini"',
              f'  Delete "$SMPROGRAMS\\Photo Editor Development {commit}.lnk"']
    lines += ['  RMDir "$INSTDIR"', '  Goto uninstalled', '  uninstall_failed:', '  SetErrorLevel 1', '  MessageBox MB_ICONSTOP "Close the application and run the uninstaller from its original completed installation."', '  Abort', '  uninstalled:', 'SectionEnd']
    return '\n'.join(lines) + '\n'


# 사용자 설치의 표시 이름·등록 키·표식. 제품명은 오너70 결정 전 임시 값이다.
PRODUCT = 'Photo Editor'
REGISTRY = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\PhotoEditor'
MARKER = 'photo-editor-user'
# 앱 카탈로그·작업 공간·사전 설정이 모이는 위치(apps/studio/src/library.rs의 catalog_path).
DATA_FOLDER = 'photo-editor-dev1'


def display_version(manifest):
    """패키지 실행본 식별 문자열에서 Cargo 버전을 읽어 commit 앞자리와 함께 표시한다."""
    match = re.match(r'studio ([0-9A-Za-z.+-]{1,32}) \(', manifest.get('identity', ''))
    if not match:
        raise ValueError('package identity has no version')
    return f"{match.group(1)} ({manifest['commit'][:12]})"


def locked_check(path, failure):
    """파일이 있으면 공유 없이 열어 실행 중인 앱을 감지하고, 열 수 없으면 실패 라벨로 보낸다."""
    return [
        f'  IfFileExists "{path}" 0 +4',
        f'  System::Call \'kernel32::CreateFileW(w "{path}", i 0x80000000, i 0, p 0, i 3, i 0x80, p 0) p.r9\'',
        f'  StrCmp $9 -1 {failure}', '  System::Call \'kernel32::CloseHandle(p r9)\'',
    ]


def user_script(payload, manifest, output):
    """고정 사용자 폴더 설치·제자리 업그레이드·앱 목록 등록·선택적 데이터 삭제 스크립트를 만든다."""
    commit, names = payload_names(manifest)
    version = display_version(manifest)
    size_kib = (sum(entry['bytes'] for entry in manifest['files']) + 1023) // 1024
    key = f'HKCU "{REGISTRY}"'
    marker = '$INSTDIR\\.installed.ini'
    lines = [
        'Unicode true', 'ManifestDPIAware true', 'RequestExecutionLevel user', 'SetCompressor /SOLID lzma',
        'CRCCheck force', '!include "MUI2.nsh"', '!include "x64.nsh"', '!include "LogicLib.nsh"',
        f'Name "{PRODUCT}"', f'OutFile {quoted(output, runtime=False)}',
        f'InstallDir "$LOCALAPPDATA\\Programs\\{PRODUCT}"',
        f'InstallDirRegKey {key} "InstallLocation"',
        'BrandingText " "', 'ShowInstDetails show', 'ShowUninstDetails show',
        '!define MUI_ABORTWARNING',
        f'!define MUI_WELCOMEPAGE_TEXT "{PRODUCT} {version}을(를) 이 사용자 계정에 설치합니다.$\\r$\\n$\\r$\\n'
        '관리자 권한이 필요하지 않습니다. 이전 버전이 설치되어 있으면 앱 파일만 교체하고 '
        '카탈로그·편집 기록·원본 사진은 그대로 둡니다.$\\r$\\n$\\r$\\n앱을 실행 중이면 먼저 닫아 주세요."',
        '!define MUI_FINISHPAGE_RUN "$INSTDIR\\studio.exe"',
        f'!define MUI_FINISHPAGE_RUN_TEXT "{PRODUCT} 실행"',
        '!insertmacro MUI_PAGE_WELCOME', '!insertmacro MUI_PAGE_DIRECTORY', '!insertmacro MUI_PAGE_COMPONENTS',
        '!insertmacro MUI_PAGE_INSTFILES', '!insertmacro MUI_PAGE_FINISH',
        '!insertmacro MUI_UNPAGE_CONFIRM', '!insertmacro MUI_UNPAGE_COMPONENTS', '!insertmacro MUI_UNPAGE_INSTFILES',
        '!insertmacro MUI_LANGUAGE "Korean"',
        '; 설치 프로그램 중복 실행과 32-bit Windows를 거절한다.',
        'Function .onInit', '  SetShellVarContext current',
        '  System::Call \'kernel32::CreateMutexW(p 0, i 0, w "PhotoEditorUserSetup") p .r1 ?e\'',
        '  Pop $0', '  StrCmp $0 183 0 +3', '    MessageBox MB_ICONSTOP "설치 프로그램이 이미 실행 중입니다."', '    Abort',
        '  ${IfNot} ${RunningX64}', '    MessageBox MB_ICONSTOP "64-bit Windows가 필요합니다."',
        '    Abort', '  ${EndIf}', 'FunctionEnd',
        '; 비어 있지 않은 폴더는 이 제품의 설치 표식이 있을 때만 받는다. $0은 1이면 허용.',
        'Function CheckTarget', '  StrCpy $0 1', '  IfFileExists "$INSTDIR\\*.*" 0 done',
        f'  ReadINIStr $1 "{marker}" "install" "product"', f'  StrCmp $1 "{MARKER}" done',
        '  FindFirst $2 $1 "$INSTDIR\\*.*"', '  loop:', '    StrCmp $1 "" close', '    StrCmp $1 "." next',
        '    StrCmp $1 ".." next', '    StrCpy $0 0', '    Goto close', '  next:', '    FindNext $2 $1', '    Goto loop',
        '  close:', '  FindClose $2', '  done:', 'FunctionEnd',
        'Function .onVerifyInstDir', '  Call CheckTarget', '  StrCmp $0 1 +2', '    Abort', 'FunctionEnd',
        f'Section "{PRODUCT} (필수)" SecApp', '  SectionIn RO', '  SetShellVarContext current',
        '  Call CheckTarget', '  StrCmp $0 1 0 not_ours',
        *locked_check('$INSTDIR\\studio.exe', 'app_running'),
        '; 이전 설치는 그 버전의 제거 프로그램으로 앱 파일만 지운다. 사용자 데이터 섹션은 조용한 모드에서 꺼져 있다.',
        f'  ReadINIStr $1 "{marker}" "install" "product"', f'  StrCmp $1 "{MARKER}" 0 fresh',
        '  IfFileExists "$INSTDIR\\uninstall.exe" 0 fresh',
        '  DetailPrint "이전 버전의 앱 파일을 제거합니다."',
        '  ExecWait \'"$INSTDIR\\uninstall.exe" /S _?=$INSTDIR\' $1', '  StrCmp $1 0 0 upgrade_failed',
        '  Delete "$INSTDIR\\uninstall.exe"', '  fresh:', '  CreateDirectory "$INSTDIR"', '  ClearErrors',
        '; 추출 전에 표식과 제거 프로그램을 먼저 둬 중단된 설치도 재설치·제거할 수 있게 한다.',
        f'  WriteINIStr "{marker}" "install" "product" "{MARKER}"',
        f'  WriteINIStr "{marker}" "install" "commit" "{commit}"',
        f'  WriteINIStr "{marker}" "install" "directory" "$INSTDIR"',
        f'  WriteINIStr "{marker}" "install" "state" "incomplete"',
        '  WriteUninstaller "$INSTDIR\\uninstall.exe"', '  IfErrors extraction_failed',
        *extract_lines(payload, names, 'extraction_failed'),
        '  SetOutPath "$INSTDIR"',
        f'  WriteRegStr {key} "DisplayName" "{PRODUCT}"',
        f'  WriteRegStr {key} "DisplayVersion" "{version}"',
        f'  WriteRegStr {key} "Publisher" "{PRODUCT}"',
        f'  WriteRegStr {key} "InstallLocation" "$INSTDIR"',
        f'  WriteRegStr {key} "DisplayIcon" "$INSTDIR\\studio.exe,0"',
        f'  WriteRegStr {key} "UninstallString" \'"$INSTDIR\\uninstall.exe"\'',
        f'  WriteRegStr {key} "QuietUninstallString" \'"$INSTDIR\\uninstall.exe" /S\'',
        f'  WriteRegDWORD {key} "NoModify" 1', f'  WriteRegDWORD {key} "NoRepair" 1',
        f'  WriteRegDWORD {key} "EstimatedSize" {size_kib}',
        f'  CreateShortcut "$SMPROGRAMS\\{PRODUCT}.lnk" "$INSTDIR\\studio.exe"',
        '  IfErrors extraction_failed',
        f'  WriteINIStr "{marker}" "install" "state" "complete"',
        '  Goto installed',
        '  not_ours:', '  MessageBox MB_ICONSTOP "선택한 폴더에 다른 파일이 있습니다. 빈 폴더나 기존 설치 폴더를 선택하세요."',
        '  Goto failed',
        '  app_running:', f'  MessageBox MB_ICONSTOP "{PRODUCT}이(가) 실행 중입니다. 앱을 닫고 다시 설치하세요."',
        '  Goto failed',
        '  upgrade_failed:', '  MessageBox MB_ICONSTOP "이전 버전을 제거하지 못했습니다. 앱을 닫고 다시 시도하세요. 사용자 데이터는 바뀌지 않았습니다."',
        '  Goto failed',
        '  extraction_failed:', '  MessageBox MB_ICONSTOP "파일을 설치하지 못했습니다. 설치 프로그램을 다시 실행하면 같은 폴더에 이어서 설치합니다. 사용자 데이터는 바뀌지 않았습니다."',
        '  failed:', '  SetErrorLevel 1', '  Abort', '  installed:', 'SectionEnd',
        'Section "바탕 화면 바로 가기" SecDesktop', '  SetShellVarContext current',
        f'  CreateShortcut "$DESKTOP\\{PRODUCT}.lnk" "$INSTDIR\\studio.exe"', 'SectionEnd',
        '!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN',
        '  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "앱 실행 파일, 셰이더 컴파일러, 고지 문서, 시작 메뉴 바로 가기"',
        '  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "바탕 화면에 바로 가기를 만듭니다."',
        '!insertmacro MUI_FUNCTION_DESCRIPTION_END',
        'Function un.onInit', '  SetShellVarContext current', 'FunctionEnd',
        '; 이 빌드가 설치한 파일만 제거한다. 원본 사진과 XMP는 사진 폴더에 있어 건드리지 않는다.',
        f'Section "un.{PRODUCT} 앱 파일 (필수)" UnSecApp', '  SectionIn RO', '  SetShellVarContext current', '  SetOutPath "$TEMP"',
        f'  ReadINIStr $0 "{marker}" "install" "product"', f'  StrCmp $0 "{MARKER}" 0 uninstall_failed',
        f'  ReadINIStr $0 "{marker}" "install" "directory"', '  StrCmp $0 "$INSTDIR" 0 uninstall_failed',
        *locked_check('$INSTDIR\\studio.exe', 'app_running'),
        *removal_lines(names),
        '  Delete "$INSTDIR\\uninstall.exe"', f'  Delete "{marker}"',
        f'  Delete "$SMPROGRAMS\\{PRODUCT}.lnk"', f'  Delete "$DESKTOP\\{PRODUCT}.lnk"',
        '; 다른 위치의 설치가 등록을 차지했으면 그 등록은 남긴다.',
        f'  ReadRegStr $0 {key} "InstallLocation"', '  StrCmp $0 "$INSTDIR" 0 +2',
        f'  DeleteRegKey {key}',
        '  RMDir "$INSTDIR"', '  Goto uninstalled',
        '  app_running:', f'  MessageBox MB_ICONSTOP "{PRODUCT}이(가) 실행 중입니다. 앱을 닫고 다시 제거하세요." /SD IDOK',
        '  Goto uninstall_abort',
        '  uninstall_failed:', '  MessageBox MB_ICONSTOP "완료된 설치 폴더의 제거 프로그램이 아닙니다. 설치 폴더의 uninstall.exe를 실행하세요." /SD IDOK',
        '  uninstall_abort:', '  SetErrorLevel 1', '  Abort', '  uninstalled:', 'SectionEnd',
        '; 기본 꺼짐. 고정 데이터 폴더만 지우며, 개발 설치(versions)가 남아 있으면 지우지 않는다.',
        'Section /o "un.사용자 데이터 (카탈로그·편집 기록·설정)" UnSecData',
        '  SetShellVarContext current', '  StrCmp $LOCALAPPDATA "" data_kept',
        f'  StrCpy $0 "$LOCALAPPDATA\\{DATA_FOLDER}"', '  IfFileExists "$0\\*.*" 0 data_kept',
        '  IfFileExists "$0\\versions\\*.*" 0 +3',
        '    MessageBox MB_ICONEXCLAMATION "개발용 설치 버전이 같은 데이터 폴더에 있어 사용자 데이터를 지우지 않았습니다: $0" /SD IDOK',
        '    Goto data_kept',
        '  MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "카탈로그·편집 기록·사전 설정·작업 공간을 영구히 삭제합니다.$\\r$\\n$0$\\r$\\n$\\r$\\n원본 사진과 XMP 파일은 삭제하지 않습니다. 계속할까요?" /SD IDNO IDYES +2',
        '    Goto data_kept', '  RMDir /r "$0"', '  data_kept:', 'SectionEnd',
        '!insertmacro MUI_UNFUNCTION_DESCRIPTION_BEGIN',
        '  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecApp} "설치한 앱 파일, 바로 가기, 앱 목록 등록을 제거합니다."',
        f'  !insertmacro MUI_DESCRIPTION_TEXT ${{UnSecData}} "%LOCALAPPDATA%\\{DATA_FOLDER}의 카탈로그와 설정을 지웁니다. 원본 사진은 지우지 않습니다."',
        '!insertmacro MUI_UNFUNCTION_DESCRIPTION_END',
    ]
    return '\n'.join(lines) + '\n'


SCRIPTS = {'development': script, 'user': user_script}


def output_name(channel, commit):
    """채널별 설치 EXE 파일 이름을 정한다. 개발 채널은 기존 setup.exe 이름을 유지한다."""
    return 'setup.exe' if channel == 'development' else f'photo-editor-{commit[:12]}-win64.exe'


def build(package, destination, compiler='makensis', channel='development'):
    """검증한 불변 사본만 채널별 스크립트로 컴파일하고 새 산출물 폴더에 EXE/해시 근거를 원자 공개한다."""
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
        # 'setup' 이름은 Windows 호환성 shim을 부르므로 사용자 설치본은 제품/commit 이름을 쓴다.
        output = artifact / output_name(channel, snapshot['commit'])
        source = temporary / 'installer.nsi'
        source.write_text(SCRIPTS[channel](payload, snapshot, output), encoding='utf-8-sig')
        prefix = '/' if os.name == 'nt' else '-'
        strict = [prefix + 'WX'] if channel == 'user' else []
        subprocess.run([compiler, prefix + 'NOCD', prefix + 'V2', *strict, str(source)],
                       check=True, capture_output=True, timeout=300)
        if not output.is_file() or output.stat().st_size < 64:
            raise ValueError('installer compiler produced no executable')
        with output.open('rb') as stream:
            if stream.read(2) != b'MZ':
                raise ValueError('installer is not a Windows executable')
        receipt = {'schema': 1, 'kind': f'{channel}-installer', 'commit': snapshot['commit'],
                   'target': PACKAGE['TARGET'], 'package_manifest_sha256': PACKAGE['digest'](payload / 'manifest.json'),
                   'setup_file': output.name, 'setup_sha256': PACKAGE['digest'](output), 'setup_bytes': output.stat().st_size,
                   'installer_script_sha256': PACKAGE['digest'](source),
                   'windows_execution': 'not-tested-by-builder', 'signed': False}
        (artifact / 'build.json').write_text(json.dumps(receipt, indent=2) + '\n', encoding='utf-8')
        # Windows rename도 기존 디렉터리를 교체하지 않는다. Linux는 빈 폴더 경쟁을 아래 재검사한다.
        if destination.exists():
            raise ValueError('installer output appeared during build')
        artifact.rename(destination)
        return receipt


def main():
    """명시한 Windows 패키지의 설치 EXE만 만들고 게시하거나 실행하지 않는다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=pathlib.Path)
    parser.add_argument('destination', type=pathlib.Path)
    parser.add_argument('--compiler', default='makensis')
    parser.add_argument('--channel', choices=sorted(SCRIPTS), default='development',
                        help='development: commit별 격리 폴더, user: 고정 폴더 설치·업그레이드·앱 목록 등록')
    args = parser.parse_args()
    print(json.dumps(build(args.package, args.destination, args.compiler, args.channel), indent=2))


if __name__ == '__main__':
    main()
