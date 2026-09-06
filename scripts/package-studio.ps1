# Windows 로컬 오너 시험용 ZIP을 만든다. 외부 배포 승인을 뜻하지 않는다.
[CmdletBinding()]
param(
    [string]$Repository = (Split-Path -Parent $PSScriptRoot),
    [string]$Executable = '',
    [string]$OutputDirectory = '',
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
        'Cargo.lock', 'docs/guides/beta-guide.md', 'docs/legal/third-party-notices.md',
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

if (-not $ValidateOnly) {
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw '실제 빌드/ZIP 생성은 Windows 오너 PC에서 실행하세요. Linux에서는 -ValidateOnly를 사용합니다.' }
    # 소스 커밋과 바이너리의 관계를 추적할 수 있도록 커밋된 트리만 묶는다.
    Push-Location $Repository
    try {
        $dirty = & git status --porcelain
        if ($LASTEXITCODE -ne 0 -or $dirty) { throw '깨끗한 Git 작업 트리에서 패키징하세요.' }
        $revision = (& git rev-parse HEAD)
        if ($LASTEXITCODE -ne 0) { throw 'Git 커밋 조회 실패' }
        & cargo build --locked --release -p studio --features libraw --target $target
        if ($LASTEXITCODE -ne 0) { throw 'Windows release 빌드 실패' }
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
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $tempZip
    [IO.File]::Move($tempZip, $zip)
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $tempZip) { Remove-Item -LiteralPath $tempZip -Force }
}
