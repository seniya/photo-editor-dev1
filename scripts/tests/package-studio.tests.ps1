# Windows 빌드를 실행하지 않고 실제 고정 소스와 임시 입력으로 패키징 계약을 검사한다.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$script = Join-Path $root 'scripts/package-studio.ps1'
$tokens = $null; $errors = $null
$null = [System.Management.Automation.Language.Parser]::ParseFile($script, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw ($errors | Out-String) }
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('studio-package-' + [Guid]::NewGuid().ToString('N'))
# 예외 없이 통과한 잘못된 입력을 테스트 실패로 보고한다.
function Assert-Rejected {
    param([scriptblock]$Operation)
    $rejected = $false
    try { & $Operation | Out-Null } catch { $rejected = $true }
    if (-not $rejected) { throw '잘못된 입력을 허용했습니다.' }
}
try {
    $null = New-Item -ItemType Directory -Path $fixture
    Copy-Item -LiteralPath (Join-Path $root 'docs') -Destination $fixture -Recurse
    Copy-Item -LiteralPath (Join-Path $root 'Cargo.lock') -Destination $fixture
    $vendor = Join-Path $fixture 'vendor/build/LibRaw-0.22.2'
    $null = New-Item -ItemType Directory -Path $vendor -Force
    foreach ($name in @('LICENSE.CDDL','COPYRIGHT')) { Copy-Item -LiteralPath (Join-Path $root "vendor/build/LibRaw-0.22.2/$name") -Destination $vendor }
    $source = Join-Path $fixture 'vendor/build/LibRaw-0.22.2.tar.gz'
    Copy-Item -LiteralPath (Join-Path $root 'vendor/build/LibRaw-0.22.2.tar.gz') -Destination $source
    $exe = Join-Path $fixture '한글 실행 파일.exe'
    [IO.File]::WriteAllBytes($exe, [byte[]]@(77,90,0,0))
    & $script -Repository $fixture -Executable $exe -ValidateOnly
    [IO.File]::WriteAllBytes($exe, [byte[]]@(0,0))
    Assert-Rejected { & $script -Repository $fixture -Executable $exe -ValidateOnly }
    [IO.File]::WriteAllBytes($exe, [byte[]]@(77,90))
    $notice = Join-Path $fixture 'docs/legal/third-party-notices.md'
    $noticeBytes = [IO.File]::ReadAllBytes($notice)
    Remove-Item -LiteralPath $notice
    Assert-Rejected { & $script -Repository $fixture -Executable $exe -ValidateOnly }
    [IO.File]::WriteAllBytes($notice, $noticeBytes)
    [IO.File]::WriteAllBytes($source, [byte[]]@(1,2,3))
    Assert-Rejected { & $script -Repository $fixture -Executable $exe -ValidateOnly }
    Remove-Item -LiteralPath $exe
    Assert-Rejected { & $script -Repository $fixture -Executable $exe -ValidateOnly }
    'PASS: syntax, Unicode paths, missing files/notices, non-Windows header, source integrity'
} finally { if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Recurse -Force } }
