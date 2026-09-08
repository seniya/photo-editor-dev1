# 카탈로그 작업 묶음 — Windows 재개 안내

> 로드맵 21 Linux 개발 검증은 완료했다. 이 문서는 오너 PC의 Windows/D3D12 실기 절차이며
> [Linux 근거](../validation/catalog-bundle.md)와 판정을 구분한다. 현재 테스트 재개 전 추가 실행을
> 요청하지 않는다.

## 준비

PowerShell에서 테스트할 커밋과 D3D12를 고정한다. 실제 카탈로그/RAW는 먼저 별도 백업하고,
테스트용 폴더는 기존 자료와 분리한다.

```powershell
git switch dev
git pull --ff-only
powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
cargo build -p studio --features libraw --release
$env:WGPU_BACKEND = "dx12"
$env:PHOTO_CATALOG_PATH = "C:\PhotoTest\roadmap21\catalog.sqlite"
.\target\release\studio.exe
```

앱 정보에서 실행 커밋·GPU·`Dx12`를 기록한다. 테스트 폴더에 RAW 10장 이상을 가져오고 사용자 정의,
작업 공간의 검색/선택/최근 출력 폴더, 일괄 이력을 만든다.

## O21-1: 포함·개인정보·일관 스냅숏

1. 사진 하나에 저장하지 않은 노출과 별점을 만든다.
2. 라이브러리 **관리 · 복구 → 작업 묶음 백업…**을 연다. DB 필수, 세 부속 선택, 경로 개인정보와
   RAW/XMP/캐시/출력 제외 설명을 확인한다.
3. 세 부속을 모두 선택해 `D:\PhotoBundleTest\catalog-work.pewb`라는 새 파일로 저장한다.
4. 현재 편집이 먼저 저장되고 묶음 완료가 표시되는지 확인한다. 같은 이름을 다시 선택하면 기존
   묶음을 덮지 않고 새 이름 안내가 나와야 한다.
5. 세 부속을 하나씩 제외한 묶음도 만들어 복원 선택에 실제 포함 항목만 활성화되는지 확인한다.

## O21-2: 새 경로 복원·재결합

1. **작업 묶음 복원…**에서 전체 묶음을 고른다. 전체 SHA-256 검사 뒤 원본 카탈로그 이름·크기와
   부속 선택이 나타나는지 확인한다.
2. 존재하지 않는 `D:\PhotoBundleTest\restored-full`을 새 복원 디렉터리 이름으로 선택한다.
3. `restored-full\catalog.sqlite`로 앱이 전환되고 사진 편집/선별, 사용자 정의, workspace와 이력
   목록이 돌아오는지 확인한다. 과거 일괄 undo 후보는 돌아오면 안 된다.
4. 앱을 정상 종료하고 다음 명령으로 복원 DB를 직접 열어 같은 상태인지 확인한다.

```powershell
$env:PHOTO_CATALOG_PATH = "D:\PhotoBundleTest\restored-full\catalog.sqlite"
.\target\release\studio.exe
```

다른 PC/드라이브에서 원래 RAW 경로가 없으면 오프라인으로 보여야 한다. RAW를 자동으로 다른 파일에
연결하지 말고 기존 **원본 연결 확인/재연결** 절차로 같은 내용인지 확인한다.

## O21-3: 손상·권한·취소·경합

시험 묶음의 복사본만 사용한다. PowerShell로 마지막 바이트를 바꾼 뒤 복원을 시도한다.

```powershell
$source = "D:\PhotoBundleTest\catalog-work.pewb"
$broken = "D:\PhotoBundleTest\catalog-work-broken.pewb"
[byte[]]$bytes = [System.IO.File]::ReadAllBytes($source)
$bytes[$bytes.Length - 1] = $bytes[$bytes.Length - 1] -bxor 1
[System.IO.File]::WriteAllBytes($broken, $bytes)
```

1. 손상 묶음은 SHA-256 오류로 거부되고 선택한 복원 디렉터리가 생기지 않아야 한다.
2. 이미 파일/폴더가 있는 목적지, 읽기 전용 폴더와 공간이 부족한 시험 드라이브에서는 기존 자료를
   유지하고 오류를 보여야 한다. 실제 디스크를 가득 채우지는 말고 용량이 제한된 시험 환경만 쓴다.
3. 큰 묶음 검사/복원 중 취소하고 공개된 부분 디렉터리가 없는지 확인한다.
4. 앱 두 개로 같은 새 묶음 파일 또는 같은 새 복원 디렉터리를 동시에 선택한다. 하나만 성공하거나
   명시적 충돌이 나며 먼저 성공한 결과가 유지되어야 한다.
5. 같은 묶음을 같은 경로에 다시 복원하면 덮지 않아야 한다. 새 경로로 반복 복원하면 같은 사진 수,
   정의/이력과 workspace가 나와야 한다.

## O21-4: 최소 창·DPI·다른 드라이브

Windows 배율 100/150/200%, 앱 최소 창에서 백업/복원 검토를 연다. 실제 포인터와 Tab/Shift+Tab,
Enter/Space, Esc로 체크·실행·취소·닫기를 확인한다. 긴 한글 카탈로그 이름과 64정의/100이력에서도
경고가 스크롤되고 하단 행동이 고정되어야 한다. HDD/USB 등 다른 드라이브가 있으면 약 10MiB 이상
시험 묶음의 저장·검사·복원 시간을 기록하되 장치 종류와 파일시스템을 함께 적는다.

끝나면 환경 변수를 지운다.

```powershell
Remove-Item Env:\WGPU_BACKEND
Remove-Item Env:\PHOTO_CATALOG_PATH
```

결과는 [OWNER-ACTIONS #29](../OWNER-ACTIONS.md#29-로드맵-21-windows-카탈로그-작업-묶음)에
기록한다. Linux 통과만으로 Windows 항목을 완료 처리하지 않는다.
