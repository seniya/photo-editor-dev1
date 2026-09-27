# v1 Windows 통합 검사 W1~W6

> 2026-09-27: 모든 개발된 후속 기능을 `dev`에 통합했다([ADR-0128](../adr/ADR-0128-개발-기능의-dev-통합.md)).
> 이 문서의 기존 v1 범위·판정은 출시 기준으로 보존한다. 현재 `dev`는 DB v9이며,
> 새 후보에는 [추가 기능 Windows 확인](../guides/followup-owner-validation.md)도 필요하다. 기존 판정을 자동 승계하지 않는다.

[출시 조건](../product/v1-release-criteria.md)의 실행 자료다. 실제 결과는
[결과 양식](release-owner-results.md)과 후보 기록에 남긴다. 모든 묶음은 미판정으로 시작한다.
시험용 RAW 사본·새 카탈로그를 사용하고 실제 작업 DB를 오류 주입에 쓰지 않는다.

## 후보와 자료 고정

PowerShell, Python3.11+, Rust/MSVC 준비 후 저장소 루트에서 실행한다.

```powershell
git fetch origin
git switch dev
git pull --ff-only
powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
if ($LASTEXITCODE -ne 0) { throw 'LibRaw 준비 실패' }
cargo build --locked --release -p studio --features libraw
if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
python scripts\fetch-dxc.py
if ($LASTEXITCODE -ne 0) { throw 'DXC 준비 실패' }
.\target\release\studio.exe --version
Get-FileHash .\target\release\studio.exe -Algorithm SHA256
$env:WGPU_BACKEND = 'dx12'
$env:WGPU_DX12_COMPILER = 'dxc'
$trial = Join-Path $env:LOCALAPPDATA ('photo-v1-trial-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $trial | Out-Null
.\target\release\studio.exe --catalog "$trial\catalog.sqlite"
```

Sony α7 IV ARW10장을 별도 `RAW` 폴더에 복사한다. 밝은 원본·고ISO·가는 무늬·세로
사진을 포함하고 파일명/크기/SHA256을 기록한다. 기존 출력1개를 따로 준비한다.
아래 해시 비교는 지정 폴더의 RAW/기존 출력만 대상으로 하며 새 XMP/출력은 제외한다.

```powershell
$protected = @(Get-ChildItem "$trial\RAW" -File) + @(Get-Item "$trial\existing.png")
$before = @($protected | Get-FileHash -Algorithm SHA256 | Select-Object Path, Hash)
# 아래 W1~W3 수행 뒤 같은 세션에서 확인
$after = @($protected | Get-FileHash -Algorithm SHA256 | Select-Object Path, Hash)
Compare-Object $before $after -Property Path,Hash
```

차이가 없어야 한다. 폴더/기존 파일은 먼저 준비하고 실제 경로에 맞춘다. 앱 정보의
실행 커밋·GPU/드라이버·실제 Dx12/DynamicDxc를 기록한다. `git HEAD`만으로 실행본을
확정하지 않는다. 신규 사용자는 도움 여부와 시작/종료 시각을 따로 기록한다.

## W1 시작·첫 작업

10장 가져오기 → 파일명/별점 검색 → A사진 노출+1.25/별점5, B사진 노출−0.75/별점2 →
사진 전환 → 3장 JPEG 출력 → 정상 종료/재실행. 두 사진의 값/별점·출력 수·선택 범위를
대조한다. 빈 검색 해제 후 정렬 유지도 확인한다. 신규 사용자10분 목표와 익숙한 오너의
반복 시간을 분리한다. 화면 시작 성공만으로 전체 묶음을 통과하지 않는다.

## W2 보존·실패·복구

각 실패는 별도 시험 카탈로그 사본으로 실행한다. 기대/실제·오류 문구·재개 결과를 기록한다.

| 단계 | 조작과 기대 결과 |
|---|---|
| 잠긴 sidecar | A의 XMP를 아래 명령으로 잠근 뒤 보정·저장. DB 정본/미저장 안내를 확인하고 잠금 해제 후 재시도·재실행. 최신 값이 남아야 함 |
| 외부 변경 | 앱 밖에서 XMP에 다른 노출/키워드를 기록한 뒤 동기화. 충돌을 표시하고 검토 없이 덮지 않음. 검토 후 한쪽 선택·원문 보존 |
| 중단 | 시험 앱의 실제 PID를 확인하고 DB 저장 완료/XMP 대기 시점에 강제 종료. 재실행 후 마지막 커밋과 pending 재개 확인. 저장 완료 전 입력의 유실과 커밋 손실을 구분 |
| 두 실행 | 같은 시험 DB를 두 실행에서 열어 같은 사진 수정. 늦은 저장이 최신 revision을 덮지 않고 복구 가능해야 함 |
| 재연결 | 온라인에서 원본 내용 확인 후 시험 RAW 폴더 이동. 동일 파일 재연결은 ID/명세 유지, 다른 내용 후보는 거부 |
| 일괄 | 사전 설정/복사·XMP 정합 도중 취소/일부 실패. 성공·실패 ID와 최신 값을 기록하고 재검토/재시도 |
| 복원 | DB 백업·작업 묶음을 새 폴더에 복원. 사진별 값/선별·사용자 사전 설정 확인, 기존 DB/RAW/출력 불변 |

```powershell
# 경로를 실제 시험용 sidecar로 변경. 아래 대기 중 다른 앱 창에서 저장을 시도한다.
$lockedXmp = [IO.File]::Open("$trial\RAW\A.xmp", 'Open', 'ReadWrite', 'None')
try { Read-Host '앱 저장 실패/대기 상태를 확인한 뒤 Enter로 잠금 해제' }
finally { $lockedXmp.Dispose() }
# 강제 종료는 위 시험 앱의 PID를 직접 확인한 뒤에만 수행
Get-Process studio | Select-Object Id, Path, StartTime
# Stop-Process -Id <확인한 시험 앱 PID> -Force
```

저장 실패는 편집 보존·현재 창 유지가 기대 결과다. 잠금 해제 후 정상 작업을 이어갈 수
있어야 한다. [저장 계약](../design/catalog-storage.md), [복귀](update-rollback.md)도 대조한다.

## W3 정밀·비교·출력

A/B를 다른 값으로 시작한다. 사용자 사전 설정 생성→이동→다른 카탈로그 검토,
그룹 복사/일괄 적용, 카메라33점 곡선/재현 JSON, 렌즈·노이즈·선명화를 각각 적용하고
undo/redo·저장·재실행 값을 확인한다. 사진 이동과 일괄 부분 실패도 포함한다.

A 기준 캡처→노출/WB 변경→일부 그룹 복원 후보 표시→이력 검색/보고서 저장→닫기→
**후보 미적용 상태에서 현재/선택 출력**을 수행한다. 출력과 DB는 현재 명세여야 한다.
후보를 적용한 뒤 한 번 undo/redo하면 정확한 명세로 돌아가며 B/별점은 바뀌지 않아야 한다.
기준/초기값 복원, 세 탭, 접은 검토, 사진 이동 후 후보 격리도 확인한다.

JPEG/PNG/TIFF를 원본·긴 변320/1600으로 출력한다. 치수·방향/자르기·보정·TIFF16-bit/ICC를
확인하고 세 형식 각각 동명 충돌·취소·부분 실패/재시도를 실행한다. 무늬·경계·고ISO 질감·
halo·클리핑을 육안 판정하며 원본/기존 출력 해시가 그대로인지 확인한다.

## W4 입력과 화면

800×600 논리 창과 일반 창에서 DPI100/150/200%를 각각 실행한다. 한글 경로/IME,
숫자 입력 중 Ctrl+Z, OS 클립보드 숫자/곡선 붙여넣기, Tab/Shift+Tab/Space/Escape/F6,
명령 검색과 대화상자 전역 단축키 차단을 확인한다. 주요 버튼 접근·현재 포커스·사진 영역을
기록한다. Linux 합성 입력 검사를 실제 Windows IME/클립보드 판정으로 쓰지 않는다.

## W5 성능과 화질

1만 행 시험 카탈로그, RAW10장 이상의 혼합 실파일과 실제 썸네일을 준비한다. 행 생성만으로
1만 RAW 가져오기를 대체하지 않는다. 파일 수/카메라·캐시·SSD·RAM·GPU/드라이버/DPI를 고정한다.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\measure-studio.ps1 -CatalogPath "$trial\catalog.sqlite" -Seconds 1800 -SkipBuild
# 앱을 정상 종료한 뒤 출력된 결과 폴더 사용
powershell -ExecutionPolicy Bypass -File scripts\summarize-studio.ps1 -ResultDirectory '측정 결과 폴더'
```

30분 동안 가져오기/스크롤/검색/정렬/보정/출력/취소를 반복하고 단계 시각·반복 횟수를
scenario.md에 적는다. 캐시 있음/콜드는 별도 카탈로그에서 구분한다. draw·입력→present
호출 반환은 CPU 구간이며 실제 화면 표시 지연과 다르다. OS 자원 표본 최대는 순간 피크의
하한이고 논리 텍스처 바이트는 전체 VRAM이 아니다. GPU 카운터 부재는 미측정이다.
질의 p95<100ms·프레임 p95<16ms·입력 p95<100ms·RAM≤2GiB/VRAM≤1GiB 등은
[정본 기준](../product/v1-release-criteria.md#수치와-실패-판정)을 그대로 사용한다.

E2c는 공식 차트 기준·촬영/조명·설정이 있어야 실행한다. 없으면 blocked다.
Sony 밝은 사진은 카메라 색감 켬/끔, 노이즈/선명화는 중립/사용값을 나란히 판정한다.

## W6 배포와 복귀

[출시 후보](release-candidate.md)대로 깨끗한 후보 checkout에서 ZIP을 만든다.
`package-integrity.py install`로 새 폴더 설치하고 실행본/manifest/고지/소스/DXC 해시를
확인한다. 기존 `target/release`의 DXC 설치에 의존하지 않는 새 폴더에서 Dx12 시작·W1을
실행한다. 변조/누락/중복 ZIP은 거부되어야 한다. 이행 전 백업 사본으로 업데이트하고
이전 앱+백업의 새 사본으로 복귀한다. 자동 DB 다운그레이드를 시도하지 않는다.

지원 표·알려진 문제·지원 연락처·비용·고지/소스 제공 경로를 [정책 선택 자료](../product/v1-distribution-policy.md)와
맞춘다. 실제 Windows 패키지와 오너 결정 없이 R5/R6를 passed로 바꾸지 않는다.
