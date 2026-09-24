# Windows 로컬 오너 시험용 ZIP을 만든다. 외부 배포 승인을 뜻하지 않는다.
[CmdletBinding()]
param(
    [string]$Repository = (Split-Path -Parent $PSScriptRoot),
    [string]$Executable = '',
    [string]$OutputDirectory = '',
    [string]$DxcArchive = '',
    [switch]$Installer,
    [string]$NsisCompiler = '',
    [switch]$ValidateOnly
)
$ErrorActionPreference = 'Stop'
$Repository = [IO.Path]::GetFullPath($Repository)
$target = 'x86_64-pc-windows-msvc'
if (-not $Executable) { $Executable = Join-Path $Repository "target/$target/release/studio.exe" }
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $Repository 'target/packages' }
$Executable = [IO.Path]::GetFullPath($Executable)
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)

# 누락된 고지·고정 소스·빈 입력·Windows 실행 파일 헤더를 패키지 생성 전에 거부한다.
function Test-PackageInputs {
    param([string]$Root, [string]$Binary)
    $required = @(
        'Cargo.lock', 'docs/guides/beta-guide.md', 'docs/guides/update-rollback.md', 'docs/legal/third-party-notices.md',
        'docs/legal/licenses/jpeg-encoder-0.7.1-mit.txt',
        'docs/legal/licenses/jpeg-encoder-0.7.1-apache.txt',
        'docs/legal/licenses/jpeg-encoder-0.7.1-ijg.txt',
        'vendor/build/LibRaw-0.22.2/LICENSE.CDDL', 'vendor/build/LibRaw-0.22.2/COPYRIGHT',
        'vendor/build/LibRaw-0.22.2.tar.gz'
    )
    foreach ($path in (@($Binary) + @($required | ForEach-Object { Join-Path $Root $_ }))) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or (Get-Item -LiteralPath $path).Length -eq 0) {
            throw "패키징 입력 누락 또는 빈 파일: $path"
        }
    }
    $stream = [IO.File]::OpenRead($Binary)
    try { if ($stream.ReadByte() -ne 77 -or $stream.ReadByte() -ne 90) { throw 'Windows 실행 파일(MZ)이 아닙니다.' } }
    finally { $stream.Dispose() }
    $source = Join-Path $Root 'vendor/build/LibRaw-0.22.2.tar.gz'
    if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant() -ne 'de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa') {
        throw 'LibRaw 원본 소스 SHA256 불일치'
    }
    return $required
}

# 사용자 설치본을 요청하면 긴 빌드 전에 NSIS 컴파일러 위치를 확정한다.
function Resolve-NsisCompiler {
    param([string]$Requested)
    if ($Requested) { $candidates = @($Requested) }
    else {
        $candidates = @((Get-Command makensis -ErrorAction SilentlyContinue).Source,
            (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'), (Join-Path $env:ProgramFiles 'NSIS\makensis.exe'))
    }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) { return [IO.Path]::GetFullPath($candidate) }
    }
    throw 'NSIS makensis.exe를 찾을 수 없습니다. NSIS 3.x를 설치하거나 -NsisCompiler로 지정하세요.'
}

if ($Installer -and -not $ValidateOnly) { $NsisCompiler = Resolve-NsisCompiler $NsisCompiler }
if (-not $ValidateOnly) {
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw '실제 빌드/ZIP 생성은 Windows 오너 PC에서 실행하세요. Linux에서는 -ValidateOnly를 사용합니다.' }
    if (-not (Get-Command python -ErrorAction SilentlyContinue)) { throw '패키징 도구에 Python 3.11 이상이 필요합니다. 앱 실행에는 필요 없습니다.' }
    & python -c 'import sys; sys.exit(0 if sys.version_info >= (3,11) else 1)'
    if ($LASTEXITCODE -ne 0) { throw 'Python 3.11 이상을 사용하세요.' }
    # 소스 커밋과 바이너리의 관계를 추적할 수 있도록 커밋된 트리만 묶는다.
    Push-Location $Repository
    try {
        $dirty = & git status --porcelain
        if ($LASTEXITCODE -ne 0 -or $dirty) { throw '깨끗한 Git 작업 트리에서 패키징하세요.' }
        $revision = (& git rev-parse HEAD)
        if ($LASTEXITCODE -ne 0) { throw 'Git 커밋 조회 실패' }
        $rustSysroot = (& rustc --print sysroot | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath (Join-Path $rustSysroot 'share/doc/rust/COPYRIGHT-library.html'))) { throw '이 Rust 도구체인의 rust-docs가 필요합니다: rustup component add rust-docs' }
        $buildInfo = Join-Path $Repository 'target/package-build-records'
        $null = New-Item -ItemType Directory -Path $buildInfo -Force
        $sourceRoot = Join-Path $buildInfo 'LibRaw-0.22.2-pristine'
        & python scripts/collect-notices.py --repository $Repository --prepare-source --output $sourceRoot
        if ($LASTEXITCODE -ne 0) { throw '고정 LibRaw 빌드 소스 검사 실패' }
        $previousSource = $env:LIBRAW_SRC_DIR
        $previousInstall = $env:LIBRAW_INSTALL_DIR
        $previousJpeg = $env:LIBJPEG_INSTALL_DIR
        try {
            $env:LIBRAW_SRC_DIR = $sourceRoot
            $env:LIBRAW_INSTALL_DIR = Join-Path $buildInfo 'no-prebuilt'
            # v1 패키지는 손실 DNG를 지원하지 않으며 고지 목록에 libjpeg가 없다. vendor에
            # libjpeg 설치본(build-libjpeg.ps1)이 있어도 빈 폴더를 가리켜 명시적으로 끈다.
            $env:LIBJPEG_INSTALL_DIR = Join-Path $buildInfo 'no-libjpeg'
            $null = New-Item -ItemType Directory -Path (Join-Path $env:LIBJPEG_INSTALL_DIR 'lib') -Force
            if (@(Get-ChildItem -LiteralPath $env:LIBJPEG_INSTALL_DIR -Recurse -Force -File).Count -ne 0) { throw '패키지는 libjpeg를 링크하지 않습니다.' }
            # 안정된 빈 lib 폴더를 감시해 고지/기록 파일 생성이 네이티브 재컴파일을 유발하지 않게 한다.
            $emptyLib = Join-Path $env:LIBRAW_INSTALL_DIR 'lib'
            $null = New-Item -ItemType Directory -Path $emptyLib -Force
            if (@(Get-ChildItem -LiteralPath $env:LIBRAW_INSTALL_DIR -Recurse -Force -File).Count -ne 0) { throw '패키지는 미리 빌드된 LibRaw를 사용하지 않습니다.' }
            & cargo build --locked --release -p studio --features libraw --target $target --target-dir (Join-Path $Repository 'target') --message-format=json | Set-Content -LiteralPath (Join-Path $buildInfo 'artifacts.jsonl') -Encoding UTF8
            if ($LASTEXITCODE -ne 0) { throw 'Windows release 빌드 실패' }
        } finally { $env:LIBRAW_SRC_DIR = $previousSource; $env:LIBRAW_INSTALL_DIR = $previousInstall; $env:LIBJPEG_INSTALL_DIR = $previousJpeg }
        & cargo metadata --locked --format-version 1 --filter-platform $target --features studio/libraw | Set-Content -LiteralPath (Join-Path $buildInfo 'metadata.json') -Encoding UTF8
        if ($LASTEXITCODE -ne 0) { throw 'Cargo 의존성 조회 실패' }
        $noticeDirectory = Join-Path $buildInfo ('notices-' + [Guid]::NewGuid().ToString('N'))
        & python scripts/collect-notices.py --repository $Repository --metadata (Join-Path $buildInfo 'metadata.json') --artifacts (Join-Path $buildInfo 'artifacts.jsonl') --rust-sysroot $rustSysroot --output $noticeDirectory
        if ($LASTEXITCODE -ne 0) { throw '실제 빌드 고지/원본 소스 수집 실패' }
        # 임의 실행 파일을 새 빌드로 오인하지 않도록 실제 산출물 위치를 고정한다.
        $Executable = Join-Path $Repository "target/$target/release/studio.exe"
    } finally { Pop-Location }
}
$required = @(Test-PackageInputs -Root $Repository -Binary $Executable)
if ($ValidateOnly) { "PASS: package inputs ($($required.Count) files + executable); ZIP/Windows execution not tested"; return }
$identity = (& $Executable --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or -not $identity.Contains($revision.Substring(0,12)) -or -not $identity.Contains('libraw=true')) { throw '실행본 버전/커밋/LibRaw 피처 확인 실패' }
$null = New-Item -ItemType Directory -Path $OutputDirectory -Force
$name = 'studio-owner-' + $revision.Substring(0,12) + '-' + (Get-Date -Format 'yyyyMMdd-HHmmss')
$zip = Join-Path $OutputDirectory ($name + '.zip')
if (Test-Path -LiteralPath $zip) { throw "기존 패키지를 덮을 수 없습니다: $zip" }
$stage = Join-Path $OutputDirectory ('.staging-' + [Guid]::NewGuid().ToString('N'))
$tempZip = $stage + '.zip'
try {
    $null = New-Item -ItemType Directory -Path $stage
    Copy-Item -LiteralPath $Executable -Destination (Join-Path $stage 'studio.exe')
    # 새 설치에서도 고정 DXC와 고지가 함께 존재하도록 검증된 런타임을 단계 폴더에 준비한다.
    $dxcArguments = @('--binary-directory', $stage)
    if ($DxcArchive) { $dxcArguments += @('--archive', [IO.Path]::GetFullPath($DxcArchive)) }
    & python (Join-Path $Repository 'scripts/fetch-dxc.py') @dxcArguments
    if ($LASTEXITCODE -ne 0) { throw '패키지 DXC 런타임/고지 준비 실패' }
    & python (Join-Path $Repository 'scripts/fetch-dxc.py') --verify-only --binary-directory $stage
    if ($LASTEXITCODE -ne 0) { throw '패키지 DXC 고정 파일 검사 실패' }
    Copy-Item -LiteralPath $noticeDirectory -Destination (Join-Path $stage 'notices') -Recurse
    Copy-Item -LiteralPath (Join-Path $Repository 'Cargo.lock') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $Repository 'docs') -Destination $stage -Recurse
    $sources = Join-Path $stage 'sources'
    $null = New-Item -ItemType Directory -Path $sources
    foreach ($path in $required | Where-Object { $_.StartsWith('vendor/') }) {
        Copy-Item -LiteralPath (Join-Path $Repository $path) -Destination $sources
    }
    '오너 로컬 시험용. 시작: studio.exe / 안내: docs/guides/beta-guide.md. 외부 배포 고지·법률 검토는 미완료.' | Set-Content -LiteralPath (Join-Path $stage 'README.txt') -Encoding UTF8
    $files = @(Get-ChildItem -LiteralPath $stage -File -Recurse | Sort-Object FullName | ForEach-Object {
        [ordered]@{ path = $_.FullName.Substring($stage.Length + 1).Replace('\','/'); bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
    })
    [ordered]@{ schema = 1; kind = 'owner-local-test'; commit = $revision; identity = $identity; target = $target; files = $files } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $stage 'manifest.json') -Encoding UTF8
    & python (Join-Path $Repository 'scripts/package-integrity.py') verify $stage
    if ($LASTEXITCODE -ne 0) { throw '완성 패키지 무결성 검사 실패' }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $tempZip
    [IO.File]::Move($tempZip, $zip)
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
    if ($Installer) {
        # 검증을 마친 같은 단계 폴더로 사용자 설치 EXE를 만든다. 빌더가 사본을 다시 검증한다.
        $installerOutput = Join-Path $OutputDirectory ($name + '-installer')
        & python (Join-Path $Repository 'scripts/build-installer.py') $stage $installerOutput --channel user --compiler $NsisCompiler
        if ($LASTEXITCODE -ne 0) { throw '사용자 설치 EXE 생성 실패' }
    }
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $tempZip) { Remove-Item -LiteralPath $tempZip -Force }
    if ($noticeDirectory -and (Test-Path -LiteralPath $noticeDirectory)) { Remove-Item -LiteralPath $noticeDirectory -Recurse -Force }
}
