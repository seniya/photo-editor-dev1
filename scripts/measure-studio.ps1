# Windows 오너 PC에서 studio를 실행하고 프로세스/화면 측정 자료를 새 폴더에 남긴다.
# GitHub Actions 또는 다른 CI 서비스를 사용하지 않는다. PowerShell 5.1 이상.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$CatalogPath,
    [ValidateRange(5, 3600)][int]$Seconds = 120,
    [string]$OutputDirectory,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw '이 실행/자원 측정 스크립트는 Windows 오너 PC용입니다.'
}
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
$oldBackend = $env:WGPU_BACKEND
$oldMetrics = $env:PHOTO_METRICS_PATH
try {
    if (-not $OutputDirectory) {
        $OutputDirectory = Join-Path $repoRoot ('target\owner-validation\' + (Get-Date -Format 'yyyyMMdd_HHmmss_fff'))
    }
    $outputPath = [IO.Path]::GetFullPath($OutputDirectory)
    if (Test-Path -LiteralPath $outputPath) { throw '측정 결과는 새 폴더에 저장해야 합니다.' }
    $null = New-Item -ItemType Directory -Path $outputPath
    if (-not $SkipBuild) {
        & cargo build --release -p studio --features libraw
        if ($LASTEXITCODE -ne 0) { throw 'studio 빌드가 실패했습니다.' }
    }
    $catalogFullPath = [IO.Path]::GetFullPath($CatalogPath)
    $binary = Join-Path $repoRoot 'target\release\studio.exe'
    $identity = (& $binary --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or -not $identity) { throw '실행본 식별 실패' }
    $env:WGPU_BACKEND = 'dx12'
    $env:PHOTO_METRICS_PATH = Join-Path $outputPath 'frames.csv'
    $machine = [ordered]@{
        recorded_at = (Get-Date -Format o)
        commit = (& git rev-parse HEAD)
        executable_identity = $identity
        executable_sha256 = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()
        windows = [Environment]::OSVersion.VersionString
        powershell = $PSVersionTable.PSVersion.ToString()
        cpu = (Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name)
        ram_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
        gpu = @(Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion)
        requested_backend = 'dx12'
        actual_backend = 'studio.stderr.log의 선택 어댑터/GPU 시작 줄에서 Dx12 확인 필요'
        catalog = $catalogFullPath
        cache_state = '미기록: 콜드/웜 조건을 scenario.md에 작성'
    }
    $machine | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $outputPath 'environment.json') -Encoding UTF8
    @'
# Windows 오너 시나리오 기록

- 사용 사진 수/종류:
- 캐시 상태 (기존 캐시 보존; 콜드 실험은 별도 시험 카탈로그 사용):
- 실행 순서/시각: 가져오기, 스크롤, 정렬, 사진 전환, 준비 취소, 백업/복원
- 체감 멈춤/기대와 다른 결과:
- 실제 백엔드/컴파일러: studio.stderr.log의 GPU 시작 줄에서 Dx12/DynamicDxc 확인
- 실행본: environment.json의 executable_identity/SHA256 (git HEAD와 다를 수 있음)
- 판정: 미판정 (CSV 생성만으로 통과 아님)
'@ | Set-Content -LiteralPath (Join-Path $outputPath 'scenario.md') -Encoding UTF8
    $process = Start-Process -FilePath (Join-Path $repoRoot 'target\release\studio.exe') `
        -ArgumentList @('--catalog', ('"' + $catalogFullPath + '"')) -PassThru `
        -RedirectStandardOutput (Join-Path $outputPath 'studio.stdout.log') `
        -RedirectStandardError (Join-Path $outputPath 'studio.stderr.log')
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $samples = New-Object 'System.Collections.Generic.List[object]'
    $gpuUnavailable = $false
    Write-Host "측정 중: $outputPath"
    Write-Host 'studio에서 시험 사진 가져오기·스크롤·정렬·사진 전환·취소를 수행하세요.'
    while ($timer.Elapsed.TotalSeconds -lt $Seconds) {
        $process.Refresh()
        if ($process.HasExited) { break }
        $gpuBytes = $null
        if (-not $gpuUnavailable) {
            try {
                $counters = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples
                $matching = @($counters | Where-Object { $_.InstanceName -match ('^pid_' + $process.Id + '_') })
                if ($matching.Count -gt 0) { $gpuBytes = ($matching | Measure-Object -Property CookedValue -Sum).Sum }
            } catch {
                # 카운터 미지원/번역/권한 문제는 0바이트 통과로 기록하지 않는다.
                $gpuUnavailable = $true
                $_.Exception.Message | Set-Content -LiteralPath (Join-Path $outputPath 'gpu-counter-unavailable.txt') -Encoding UTF8
            }
        }
        $samples.Add([pscustomobject]@{
            elapsed_ms = [Math]::Round($timer.Elapsed.TotalMilliseconds, 3)
            process_id = $process.Id
            working_set_bytes = $process.WorkingSet64
            private_bytes = $process.PrivateMemorySize64
            gpu_dedicated_bytes = $gpuBytes
        })
        Start-Sleep -Milliseconds 250
    }
    $samples | Export-Csv -LiteralPath (Join-Path $outputPath 'resources.csv') -NoTypeInformation -Encoding UTF8
    Write-Host '자원 표본 기록 완료. 앱을 정상 종료하면 화면 CSV의 마지막 버퍼까지 저장됩니다.'
    Write-Host "결과 폴더: $outputPath"
    Write-Host 'GPU/자원 표본은 순간 피크의 하한이며 전체 성능 통과 판정은 별도입니다.'
} finally {
    $env:WGPU_BACKEND = $oldBackend
    $env:PHOTO_METRICS_PATH = $oldMetrics
    Pop-Location
}
