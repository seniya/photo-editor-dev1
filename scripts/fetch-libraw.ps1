<#
.SYNOPSIS
    LibRaw 소스를 내려받아 압축을 푼다 (Windows).

.DESCRIPTION
    빌드는 하지 않는다. `cargo build --features libraw`가 `crates/raw/build.rs`에서
    소스를 직접 컴파일하므로, 이 스크립트는 **소스를 놓아 주는 일만** 한다.

    유닉스의 `build-libraw.sh`는 bash + autotools라 Windows에서 돌지 않고, LibRaw가
    함께 주는 `Makefile.msvc`는 nmake와 Visual Studio 개발자 프롬프트를 요구한다.
    그래서 외부 빌드 시스템을 아예 쓰지 않는 길을 택했다 — 자세한 근거는
    `crates/raw/build.rs`의 `compile_libraw_from_source` 설명에 있다.

    라이선스 준수는 **구성으로 보장된다.** ADR-0003이 금지한 컴포넌트(RawSpeed,
    DNG SDK, GoPro SDK)는 모두 `USE_*` 매크로로 켜지는데, build.rs가 그 매크로를
    정의하지 않으므로 켜질 방법이 없다.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
#>

# 이 파일은 **UTF-8 BOM**으로 저장해야 한다.
#
# Windows PowerShell 5.1은 BOM이 없는 .ps1을 ANSI 코드페이지로 읽는다. 한국어 문구가
# 깨져 파서가 죽는다 — CI에서 `Unexpected token`으로 실패해 발견했다. PowerShell 7은
# UTF-8을 기본으로 보지만 5.1도 지원해야 하므로 BOM이 가장 확실하다.

$ErrorActionPreference = 'Stop'

# 버전과 체크섬을 고정한다. CDDL 3.1은 "배포한 바이너리에 들어간 정확한 버전의
# 소스"를 입수 가능하게 할 것을 요구하므로 여기서 관리한다.
$Version = '0.22.2'
$Sha256  = 'de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa'
$Url     = "https://www.libraw.org/data/LibRaw-$Version.tar.gz"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$WorkDir  = Join-Path $RepoRoot 'vendor\build'
$Tarball  = Join-Path $WorkDir "LibRaw-$Version.tar.gz"
$SrcDir   = Join-Path $WorkDir "LibRaw-$Version"

function Say($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }

# tar는 Windows 10 1803부터 기본 포함된다. 없으면 진행할 수 없으므로 먼저 확인한다.
if (-not (Get-Command tar -ErrorAction SilentlyContinue)) {
    throw "tar를 찾을 수 없습니다. Windows 10 1803 이상이 필요합니다. " +
          "또는 LibRaw-$Version.tar.gz를 직접 풀어 $SrcDir 에 두세요."
}

if (Test-Path (Join-Path $SrcDir 'src\libraw_c_api.cpp')) {
    Say "소스가 이미 있습니다: $SrcDir"
    Say "다음: cargo run --release -p studio --features libraw -- <RAW 파일>"
    exit 0
}

New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null

if (-not (Test-Path $Tarball)) {
    Say "내려받기: $Url"
    # 진행률 표시를 끄면 훨씬 빠르다 (PowerShell의 알려진 동작).
    $prev = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    try { Invoke-WebRequest -Uri $Url -OutFile $Tarball }
    finally { $ProgressPreference = $prev }
}

Say '체크섬 확인'
$actual = (Get-FileHash -Algorithm SHA256 -Path $Tarball).Hash.ToLower()
if ($actual -ne $Sha256) {
    Remove-Item $Tarball -Force
    throw "SHA256이 맞지 않습니다.`n  기대: $Sha256`n  실제: $actual`n" +
          "받은 파일을 지웠습니다. 다시 실행하세요."
}

Say "압축 풀기: $SrcDir"
tar -xzf $Tarball -C $WorkDir
if ($LASTEXITCODE -ne 0) { throw "압축 풀기에 실패했습니다." }

if (-not (Test-Path (Join-Path $SrcDir 'src\libraw_c_api.cpp'))) {
    throw "압축을 풀었는데 소스가 예상 위치에 없습니다: $SrcDir"
}

Say '완료'
Write-Host ''
Write-Host '다음 명령으로 실행하세요:' -ForegroundColor Green
Write-Host '  cargo run --release -p studio --features libraw -- <RAW 파일 경로>'
Write-Host ''
Write-Host '첫 빌드는 LibRaw 79개 파일을 컴파일하므로 2~5분 걸립니다.'
