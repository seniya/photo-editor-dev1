# Windows 설치·업데이트·이전 버전 복귀

`dev` ZIP의 로컬 버전 폴더 계약이다. 이 ZIP 경로는 자동 다운로드·자동 실행·레지스트리·관리자
권한을 사용하지 않는다. 후속 사용자 설치 EXE는 [별도 설치 안내](development-installer.md)를 따른다.
실제 Windows 통합 시험 결과는 별도 대기다.

## 파일 경계

- 실행본: 선택한 설치 루트 아래 `versions/<전체 커밋>/studio.exe`. 기존 버전 폴더를 덮지 않는다.
- 카탈로그: 기본 `%LOCALAPPDATA%\photo-editor-dev1\catalog.sqlite`, 또는 `--catalog`/환경 변수로 지정한 위치.
- 썸네일·큰 프리뷰 캐시: 카탈로그와 연결된 별도 캐시 DB. 원본이나 편집의 정본이 아니다.
- 원본 RAW/XMP: 원래 사진 위치. 실행본 설치/삭제가 이 경로를 수정하지 않는다.
- 진단: 사용자가 선택한 새 파일에만 저장하며 실행본 설치 폴더 밖에 보관한다.

## 새 버전 설치

릴리스 담당자는 Python 3.11 이상과 해당 Rust의 rust-docs가 필요하다. 앱 사용자에게
Python/Rust를 요구하는 것은 아니며, 아래 도구를 사용하는 오너 PC의 준비 조건이다.

```powershell
python --version
rustup component add rust-docs
powershell -ExecutionPolicy Bypass -File scripts\package-studio.ps1
python scripts\package-integrity.py install 'D:\패키지\studio-owner-커밋-시각.zip' --versions "$env:LOCALAPPDATA\photo-editor-dev1-app\versions"
```

설치 도구는 ZIP의 경로·중복·심볼릭 링크·크기와 전체 파일 해시, PE x64 헤더, 실제
빌드 고지·Cargo.lock·소스 연결을 검사한다. 통과한 폴더만 새 커밋 경로로 공개한다.
실패하면 기존 실행본·카탈로그를 그대로 두고 준비 폴더를 정리한다. 이미 설치한 커밋은
덮지 않고 오류를 반환한다. 버전을 확인한 뒤 출력된 새 폴더의 실행본을 직접 실행한다.
해시는 누락/손상 검사용이며 발행자 전자서명을 대신하지 않는다.

## 카탈로그를 보존한 업데이트 시험

1. 현재 앱에서 작업을 저장하고 ‘카탈로그 백업’으로 새 백업 파일을 만든다. 진행 중인
   출력/저장이 끝나도록 정상 종료한다. 실행 중 DB/WAL 파일을 탐색기로 복사하지 않는다.
2. 새 실행본을 별도 버전 폴더에 설치한다. 초기 시험은 **백업의 복사본**을 새 경로에
   두고 `--catalog`로 지정한다. 원본 사진/XMP와 동기화될 수 있으므로 독립 시험이
   필요하면 RAW/XMP도 별도 시험 폴더로 준비한다.
3. 새 앱에서 보정·선별·출력·정상 종료/재실행을 확인한다. 실제 카탈로그를 전환할지는
   시험 결과를 보고 결정한다. 설치 도구는 카탈로그 경로나 기본 앱을 자동 전환하지 않는다.

```powershell
Copy-Item -LiteralPath 'D:\백업\catalog-backup.sqlite' -Destination 'D:\시험\catalog-upgrade-test.sqlite'
& 'C:\새 버전 폴더\studio.exe' --catalog 'D:\시험\catalog-upgrade-test.sqlite'
```

현재 `dev` 실행본은 DB v9다. 병합 전 v1 기준선 `7d404e8`은 DB v6다. 낮은 버전은 이행 전 백업을 만들며,
각 실행본보다 높은 스키마나 다른 앱의 DB는 거부한다. 편집 payload(PED)와 작업 공간의 호환도
실행 버전에 의존한다. 후속 v9 DB·PED9를 구형 앱과 왕복 편집하지 않는다.

## 이전 버전으로 복귀

새 앱을 정상 종료한 뒤 이전 버전 폴더의 실행본을 선택한다. 새 버전에서 이행한 DB를
구버전에 그대로 넣지 않는다. 이행 전 백업을 **새 복귀 경로에 복사**하고 이전 실행본에
`--catalog`로 지정한다. 백업 뒤에 한 편집은 그 백업에 없으므로 두 DB를 모두 보존한다.
XMP가 백업 이후 갱신됐다면 외부 변경/충돌로 다루며 자동 병합을 가정하지 않는다.

설치 제거는 앱 종료 후 해당 버전 폴더만 삭제하는 방식이다. 원본·카탈로그·백업·진단을
함께 지우지 않는다. 후속 설치 EXE·서명 staging 도구는 별도 개발 기능이며 v1 ZIP의 자동 업데이트를 뜻하지 않는다.
실제 업데이트 게시·앱 자동 전환·DB 자동 다운그레이드는 제공하지 않는다.
