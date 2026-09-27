# Windows 설치 EXE (사용자 설치·개발 설치)

후속 브랜치 `followup/roadmap-108-116` 전용 도구다. Linux에서 빌더를 검증했으며 Windows 실행은 오너 확인 대기다.

같은 검증 패키지로 두 가지 설치 EXE를 만든다. 결정은 [ADR-0124](../adr/ADR-0124-Windows-사용자-설치와-제거.md)(사용자)·
[ADR-0107](../adr/ADR-0107-개발-채널-독립-설치-빌더.md)(개발)에 있다.

| 채널 | 설치 위치 | 기존 설치 | 제거 |
|---|---|---|---|
| `user` | `%LOCALAPPDATA%\Programs\Photo Editor` (변경 가능) | 같은 폴더에서 이전 버전을 제거하고 교체 | 설정 > 앱 또는 `uninstall.exe`, 사용자 데이터는 선택 |
| `development` (기본) | `%LOCALAPPDATA%\photo-editor-dev1\versions\<commit>` | 바꾸지 않음(빈 새 폴더만) | 폴더의 `uninstall.exe` |

## 사용자 설치 EXE

### 만들기 (빌드 PC)

빌드 PC에는 Python 3.11+와 [NSIS 3.x](https://nsis.sourceforge.io/Download)가 필요하다. 설치 EXE를 실행하는 PC에는 둘 다 필요 없다.
Windows 패키징과 함께 만들려면(ZIP 옆에 `<패키지 이름>-installer\` 폴더가 생긴다):

```powershell
.\scripts\package-studio.ps1 -Installer
# NSIS가 기본 위치가 아니면
.\scripts\package-studio.ps1 -Installer -NsisCompiler 'D:\Tools\NSIS\makensis.exe'
```

이미 검증된 패키지 폴더(ZIP 압축을 푼 폴더)에서 만들려면:

```powershell
python scripts/build-installer.py .\verified-package .\installer-output --channel user `
  --compiler 'C:\Program Files (x86)\NSIS\makensis.exe'
Get-Content .\installer-output\build.json
Get-FileHash .\installer-output\photo-editor-*-win64.exe -Algorithm SHA256
```

### 설치·업그레이드 (사용자 PC)

1. `photo-editor-<commit>-win64.exe`를 실행한다. 관리자 권한을 묻지 않는다. 미서명이라 SmartScreen이
   "Windows의 PC 보호" 창을 띄울 수 있다(추가 정보 > 실행).
2. 설치 폴더와 바탕 화면 바로 가기 여부를 고른다. 비어 있지 않은 다른 폴더는 선택할 수 없다.
3. 새 버전을 설치할 때는 **앱을 닫고** 같은 설치 EXE 절차를 반복한다. 이전 버전의 앱 파일만 제거하고 교체하며
   카탈로그·편집 기록·사전 설정·원본 사진은 그대로 둔다. 앱이 실행 중이면 설치를 멈추고 안내한다.
4. 중간에 실패하면 설치 EXE를 다시 실행한다. 같은 폴더에 이어서 설치한다.

설치 확인:

```powershell
Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PhotoEditor' |
  Select-Object DisplayName, DisplayVersion, InstallLocation, UninstallString
& "$env:LOCALAPPDATA\Programs\Photo Editor\studio.exe" --version
```

### 제거

- **설정 > 앱 > 설치된 앱 > Photo Editor > 제거**, 또는 설치 폴더의 `uninstall.exe`.
- 제거 화면의 **사용자 데이터(카탈로그·편집 기록·설정)** 항목은 기본 꺼짐이다. 켜면 한 번 더 확인한 뒤
  `%LOCALAPPDATA%\photo-editor-dev1`만 지운다. 원본 사진과 XMP 파일은 지우지 않는다. 같은 폴더에 개발 설치
  (`versions`)가 있으면 데이터를 지우지 않고 알린다.
- 조용한 제거(데이터 보존): `& "$env:LOCALAPPDATA\Programs\Photo Editor\uninstall.exe" /S`
- 앱이 실행 중이면 제거를 멈춘다. 이 빌드가 설치한 파일만 지우므로 설치 폴더에 직접 넣은 파일은 남는다.

낮은 버전으로 되돌리면 새 버전이 이행한 DB를 못 열 수 있다. [앱/DB 복귀 지침](update-rollback.md)을 따른다.

## 개발 설치 EXE

[기존 Windows 패키징](v1-owner-validation.md)의 검증된 패키지 폴더가 입력이다.
최종 제품명/배포 정책을 확정하는 도구가 아니다. 빌드 PC에는 Python3.11+와 NSIS가
필요하고, 완성 setup.exe를 실행하는 PC에는 두 도구가 필요하지 않다.

Windows PowerShell:

```powershell
python scripts/package-integrity.py verify .\verified-package
python scripts/build-installer.py .\verified-package .\installer-output `
  --compiler 'C:\Program Files (x86)\NSIS\makensis.exe'
Get-Content .\installer-output\build.json
Get-FileHash .\installer-output\setup.exe -Algorithm SHA256
.\installer-output\setup.exe
```

기본 설치 위치는 `%LOCALAPPDATA%\photo-editor-dev1\versions\<전체 commit>`이다.
기존 파일이 있는 폴더는 거절한다. 설치 후 시작 메뉴의 해당 버전 바로가기를 사용한다.
기존 앱과 같은 카탈로그 위치를 사용하므로 실기에서는 별도 DB를 지정한다:

```powershell
$env:PHOTO_CATALOG_PATH = "$env:LOCALAPPDATA\photo-editor-owner-test\catalog.sqlite"
& "$env:LOCALAPPDATA\photo-editor-dev1\versions\<전체 commit>\studio.exe"
```

앱을 닫은 뒤 설치 폴더의 `uninstall.exe`를 실행한다. 카탈로그·RAW와 설치 목록 밖의
파일은 제거하지 않는다. 중단된 부분 설치는 보존하고 새 빈 폴더에서 재시도한다.
기존 버전 보존은 DB 복귀 기능이 아니다. [앱/DB 복귀 지침](update-rollback.md)을 따른다.

Linux 검증: 입력 실패/변경 사본/컴파일 실패·인용 검사와 fixture 설치 EXE 컴파일을
통과했다. 사용자 채널은 NSIS 3.09 경고 오류 모드(`-WX`) 컴파일과 업그레이드·등록·데이터 삭제 조건 검사를 통과했다. 실제 패키지의 Windows 설치/제거·NTFS 잠금·표준 사용자·Dx12·카탈로그
보존은 오너 검증 대기다. 배포 전 NSIS 런타임 고지와 서명 정책도 오너70에서 확인한다.
