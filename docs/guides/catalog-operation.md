# Windows 5만 장 카탈로그·장시간 운용 오너 검증

> 로드맵 27 개발은 Linux에서 검증한다. 이 문서는 Windows 10/11 x64, NTFS와 D3D12의 별도 오너
> 판정 절차이며 현재 추가 실행을 요청하지 않는다. GitHub Actions나 다른 CI로 대체하지 않는다.

## 1. 준비와 범위 기록

PowerShell을 저장소 루트에서 열고 커밋, Windows/드라이버, GPU, 저장장치 종류와 실제 RAW 수/총 바이트를
먼저 기록한다. 기존 카탈로그를 쓰지 말고 새 폴더를 선택한다. 실제 5만 장 촬영 라이브러리를 우선하며,
같은 RAW의 NTFS hard link 복제는 등록·운영 fixture일 뿐 실제 메타데이터/총 바이트/HDD 판정으로
보고하지 않는다.

```powershell
git rev-parse HEAD
rustc -Vv
$TaskRoot = Join-Path $env:TEMP "photo-editor-roadmap27-owner"
$Catalog = Join-Path $TaskRoot "catalog.sqlite"
$Metrics = Join-Path $TaskRoot "exploration-metrics.csv"
New-Item -ItemType Directory -Force -Path $TaskRoot | Out-Null
cargo build -p studio --release --features libraw
$env:PHOTO_CATALOG_PATH = $Catalog
$env:PHOTO_METRICS_PATH = $Metrics
```

`$Catalog`과 `$Metrics`가 기존 파일이 아닌지 확인한다. 측정 CSV는 새 파일만 허용하므로 이전 실행 파일을
덮어쓰지 않는다.

## 2. 가져오기·취소·재개

`target\release\studio.exe`를 실행하고 실제 RAW 루트를 가져온다. 검색 입력과 첫 페이지가 전체 등록을
기다리지 않고 동작하는지 확인한다. 전체 수 확인 뒤 남은 수가 줄어드는 동안 처음/중간/끝 페이지,
검색·정렬을 왕복하고 한 기존 사진의 별점과 노출을 저장한다.

진행 중 작업 취소를 누른 뒤 다음을 확인한다.

- 현재 RAW/chunk 경계에서 멈추고 이미 보인 사진과 편집은 남는다.
- `가져오기 재개`에 이전 확인/실패 수가 보인다.
- 앱을 정상 종료·재실행해도 재개 항목이 남고 같은 루트를 다시 확인한다.
- 재개 뒤 중복 사진 수가 늘지 않고 기존 사진 ID에 연결된 별점·보정·XMP가 유지된다.
- 읽을 수 없는 RAW, 가져오기 중 교체한 RAW는 부분 실패로 남으며 다른 유효 사진은 계속 등록된다.

## 3. 30분 탐색·편집·자원

재개 완료 뒤 앱 정보의 탐색 응답성과 Windows 작업 관리자의 전용 GPU 메모리를 함께 본다. 별도
PowerShell에서 프로세스 RAM/handle을 30분 동안 1분 간격으로 기록하면서 검색어 입력/해제, 다섯 정렬,
처음/중간/끝 페이지, 빠른 스크롤, 프리뷰 열기/닫기와 별점·노출 저장을 반복한다.

```powershell
$Studio = Get-Process studio
$Samples = 1..30 | ForEach-Object {
    Start-Sleep -Seconds 60
    $Process = Get-Process -Id $Studio.Id
    [pscustomobject]@{
        Time = Get-Date -Format o
        WorkingSetMiB = [math]::Round($Process.WorkingSet64 / 1MB, 2)
        PrivateMiB = [math]::Round($Process.PrivateMemorySize64 / 1MB, 2)
        Handles = $Process.HandleCount
    }
}
$Samples | Export-Csv -NoTypeInformation -Encoding utf8 (Join-Path $TaskRoot "process-samples.csv")
```

앱 정보에서 `탐색 측정만 새 파일로 저장…`을 눌러 경로 없는 제한 보고서를 저장한다. 표본 20개 이상에서
frame p95 < 16ms, query p95 < 200ms, WAL pending <= 16,384 pages 판정이 `PASS`인지 확인한다. 이는
present 호출 반환까지의 앱 측정이며 카메라로 잰 광자 지연은 아니다. RAM/VRAM은 초반 상승 뒤 반복
동작만으로 계속 단조 증가하지 않아야 하고, 썸네일 1GiB·프리뷰 2GiB 캐시 파일은 각 예산을 넘지 않아야
한다. 앱 재시작 뒤 같은 작업을 5분 반복해 cold/warm 결과를 구분한다.

## 4. 경합·최소 창·결과 기록

두 번째 Studio를 같은 카탈로그로 열어 첫 앱이 가져오는 동안 검색하고, 서로 다른 사진을 저장한 뒤 같은
사진 revision 충돌도 확인한다. 무한 대기나 조용한 덮어쓰기가 없어야 한다. 800×600에서 Windows 배율
100/150/200%로 전체/남은 수, 취소·재개, 검색·정렬·페이지 버튼과 긴 오류가 포인터/Tab/Enter로
도달 가능한지 확인한다.

결과에는 커밋, Windows/드라이버/D3D12 GPU, 실제/복제 fixture 구분, 파일 수·총 바이트, SSD/HDD/외장
종류, 첫 상호작용/등록/재개 시간, 질의·프레임 p95, 30분 RAM/VRAM peak와 종료값, WAL/캐시 크기,
기대/실제·예외를 적는다. Linux 합성/NVMe·Vulkan 값과 섞어 하나의 통과로 기록하지 않는다.
