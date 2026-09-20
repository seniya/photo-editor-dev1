# 개발용 독립 Windows 설치 EXE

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
통과했다. 실제 패키지의 Windows 설치/제거·NTFS 잠금·표준 사용자·Dx12·카탈로그
보존은 오너 검증 대기다. 배포 전 NSIS 런타임 고지와 서명 정책도 오너70에서 확인한다.
