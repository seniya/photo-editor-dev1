<#
.SYNOPSIS
    libjpeg-turbo를 정적 라이브러리로 빌드해 vendor\libjpeg-install 에 설치한다 (Windows).

.DESCRIPTION
    손실 압축 DNG(JPEG 타일)를 풀려면 LibRaw가 libjpeg와 함께 컴파일되어야 한다.
    `crates/raw/build.rs`는 LibRaw를 소스에서 컴파일할 때 이 설치본(include\jpeglib.h,
    lib\jpeg-static.lib)이 있으면 `USE_JPEG`를 켜고 정적 링크한다. 없으면 이전과 같이
    손실 DNG를 형식 미지원으로 거부한다.

    Linux의 `scripts/build-libjpeg.sh`와 같은 버전·체크섬·구성을 쓴다(ADR-0109).
    필요한 것: cmake(Visual Studio의 "C++ CMake tools" 구성 요소 또는 별도 설치)와
    Visual Studio C++ 빌드 도구. 관리자 권한은 필요 없다.

    v1 오너 시험 패키지(`package-studio.ps1`)는 이 설치본이 있어도 libjpeg를 쓰지 않는다.
    손실 DNG는 v1 지원 범위 밖이고 배포 고지 목록을 바꾸지 않기 위해서다.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\build-libjpeg.ps1
#>

# 이 파일은 **UTF-8 BOM**으로 저장해야 한다(Windows PowerShell 5.1이 BOM 없는 파일을
# ANSI로 읽어 한국어 문구에서 파서가 죽는다 — fetch-libraw.ps1 설명 참고).

param(
    # 설치 경로. 기본은 저장소의 vendor\libjpeg-install 이다.
    [string]$Prefix
)

$ErrorActionPreference = 'Stop'

# 버전과 체크섬을 고정한다. Linux 스크립트와 같은 값이어야 한다.
$Version = '3.1.2'
$Sha256  = '8f0012234b464ce50890c490f18194f913a7b1f4e6a03d6644179fa0f867d0cf'
$Url     = "https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/$Version/libjpeg-turbo-$Version.tar.gz"

$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Prefix) { $Prefix = Join-Path $RepoRoot 'vendor\libjpeg-install' }
$WorkDir  = Join-Path $RepoRoot 'vendor\build'
$Tarball  = Join-Path $WorkDir "libjpeg-turbo-$Version.tar.gz"
$SrcDir   = Join-Path $WorkDir "libjpeg-turbo-$Version"
$BuildDir = Join-Path $WorkDir 'libjpeg-turbo-build-windows'

# 진행 상황을 눈에 띄게 출력한다.
function Say($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }

# cmake를 찾는다. PATH에 없으면 Visual Studio에 포함된 cmake를 vswhere로 찾는다.
# 개발자 프롬프트가 아닌 일반 PowerShell에서도 실행되게 하기 위해서다.
function Find-CMake {
    $onPath = Get-Command cmake -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $install = & $vswhere -latest -products * -property installationPath
        if ($install) {
            $bundled = Join-Path $install 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
            if (Test-Path -LiteralPath $bundled) { return $bundled }
        }
    }
    throw "cmake를 찾을 수 없습니다. Visual Studio Installer에서 'C++ CMake tools for Windows'를 " +
          "추가하거나 https://cmake.org 에서 설치한 뒤 다시 실행하세요."
}

# 외부 명령이 실패하면 로그 위치와 함께 멈춘다.
function Invoke-Checked($exe, [string[]]$arguments, $log) {
    & $exe @arguments *> $log
    if ($LASTEXITCODE -ne 0) { throw "실패했습니다: $exe $($arguments -join ' ')`n로그: $log" }
}

if (-not (Get-Command tar -ErrorAction SilentlyContinue)) {
    throw 'tar를 찾을 수 없습니다. Windows 10 1803 이상이 필요합니다.'
}
$cmake = Find-CMake
Say "cmake: $cmake"

# ─── 1. 소스 확보 ───────────────────────────────────────────────────────────
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
if (-not (Test-Path -LiteralPath $Tarball)) {
    Say "내려받기: $Url"
    $prev = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    try { Invoke-WebRequest -Uri $Url -OutFile $Tarball }
    finally { $ProgressPreference = $prev }
}
Say '체크섬 확인'
$actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Tarball).Hash.ToLower()
if ($actual -ne $Sha256) {
    Remove-Item -LiteralPath $Tarball -Force
    throw "SHA256이 맞지 않습니다.`n  기대: $Sha256`n  실제: $actual`n받은 파일을 지웠습니다. 다시 실행하세요."
}
foreach ($dir in @($SrcDir, $BuildDir)) {
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
}
tar -xzf $Tarball -C $WorkDir
if ($LASTEXITCODE -ne 0) { throw '압축 풀기에 실패했습니다.' }

# ─── 2. 정적 라이브러리로 빌드 ──────────────────────────────────────────────
#
#   WITH_CRT_DLL=ON  **필수.** 기본값은 정적 CRT(/MT)인데 Rust와 cc 크레이트는 /MD를 쓴다.
#                    섞이면 LNK2038(RuntimeLibrary 불일치)로 링크가 깨진다
#   ENABLE_SHARED=OFF  DLL을 만들지 않아 실행 파일이 jpeg DLL에 의존하지 않는다
#   WITH_SIMD=OFF      nasm이 필요 없게 한다. Linux 빌드와 같은 구성이다
#   WITH_TURBOJPEG=OFF LibRaw는 libjpeg API만 쓴다
#   CMAKE_INSTALL_LIBDIR=lib  build.rs가 lib\ 를 본다
$configure = @(
    '-S', $SrcDir, '-B', $BuildDir,
    "-DCMAKE_INSTALL_PREFIX=$Prefix",
    '-DCMAKE_INSTALL_LIBDIR=lib',
    '-DCMAKE_BUILD_TYPE=Release',
    '-DENABLE_SHARED=OFF', '-DENABLE_STATIC=ON',
    '-DWITH_SIMD=OFF', '-DWITH_TURBOJPEG=OFF',
    '-DWITH_CRT_DLL=ON'
)
# 생성기를 따로 고르지 않았으면 Visual Studio 생성기의 x64 플랫폼을 명시한다.
# (Ninja 같은 다른 생성기에 -A를 넘기면 cmake가 거부한다.)
if (-not $env:CMAKE_GENERATOR) { $configure += @('-A', 'x64') }

Say 'cmake 구성'
Invoke-Checked $cmake $configure (Join-Path $WorkDir 'libjpeg-cmake-windows.log')
Say "빌드·설치 → $Prefix"
Invoke-Checked $cmake @('--build', $BuildDir, '--config', 'Release') (Join-Path $WorkDir 'libjpeg-build-windows.log')
Invoke-Checked $cmake @('--install', $BuildDir, '--config', 'Release') (Join-Path $WorkDir 'libjpeg-install-windows.log')

# ─── 3. 설치 결과 확인 ──────────────────────────────────────────────────────
foreach ($required in @('include\jpeglib.h', 'lib\jpeg-static.lib')) {
    if (-not (Test-Path -LiteralPath (Join-Path $Prefix $required))) {
        throw "설치 결과에 $required 가 없습니다: $Prefix"
    }
}
# DLL이 섞이면 실행 시 PATH에 의존하게 되므로 거부한다.
if (Get-ChildItem -LiteralPath $Prefix -Recurse -Filter 'jpeg*.dll' -ErrorAction SilentlyContinue) {
    throw "공유 libjpeg(DLL)가 설치되었습니다. 정적 설치만 허용합니다: $Prefix"
}

Say '완료'
Write-Host ''
Write-Host "설치 경로: $Prefix"
Write-Host '확인 명령 (손실 DNG가 코퍼스에 있어야 실제 해독까지 확인된다):' -ForegroundColor Green
Write-Host '  cargo test -p photo-raw --features libraw --test corpus lossy -- --nocapture'
Write-Host '빌드 경고에 "libjpeg 켬"이 보이면 LibRaw가 libjpeg와 함께 컴파일된 것이다.'
Write-Host "고지 원문: $SrcDir\LICENSE.md, $SrcDir\README.ijg"
