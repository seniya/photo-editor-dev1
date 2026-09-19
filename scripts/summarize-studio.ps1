# 정상 종료 후 기록 CSV를 요약한다. 수치는 실제 화면/오너 판정과 구분한다.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$ResultDirectory)
$ErrorActionPreference = 'Stop'

# 빈 열은 미측정으로 유지하고 문화권과 무관한 소수점으로 측정 값을 읽는다.
function Get-Numbers($Rows, [string]$Column) {
    @($Rows | ForEach-Object {
        $value = $_.$Column
        if (-not [string]::IsNullOrWhiteSpace($value)) {
            $number = [double]::Parse($value, [Globalization.CultureInfo]::InvariantCulture)
            if ([double]::IsNaN($number) -or [double]::IsInfinity($number) -or $number -lt 0) {
                throw "유효하지 않은 측정값: $Column=$value"
            }
            $number
        }
    })
}

# 올림 순위 p95와 최대값을 반환하며 표본이 없으면 null로 둔다.
function Get-SampleSummary([double[]]$Values) {
    if ($Values.Count -eq 0) { return [ordered]@{ samples = 0; p95 = $null; maximum = $null } }
    $sorted = @($Values | Sort-Object)
    [ordered]@{ samples = $sorted.Count; p95 = $sorted[[int][Math]::Ceiling($sorted.Count * 0.95) - 1]; maximum = $sorted[-1] }
}

$framesPath = Join-Path $ResultDirectory 'frames.csv'
$resourcesPath = Join-Path $ResultDirectory 'resources.csv'
$frames = @(Import-Csv -LiteralPath $framesPath)
$resources = @(Import-Csv -LiteralPath $resourcesPath)
$resourceTimes = @(Get-Numbers $resources 'elapsed_ms')
$resourceSpan = $null
if ($resourceTimes.Count -ge 2) {
    for ($index = 1; $index -lt $resourceTimes.Count; $index++) {
        if ($resourceTimes[$index] -lt $resourceTimes[$index - 1]) { throw '자원 측정 시각이 역전되었습니다.' }
    }
    $resourceSpan = ($resourceTimes[-1] - $resourceTimes[0]) / 1000
}
$phases = [ordered]@{}
foreach ($phase in @('import', 'prepare', 'library', 'develop')) {
    $rows = @($frames | Where-Object { $_.phase -eq $phase })
    $phases[$phase] = [ordered]@{
        draw_ms = Get-SampleSummary (Get-Numbers $rows 'draw_ms')
        input_to_present_call_ms = Get-SampleSummary (Get-Numbers $rows 'input_to_present_call_ms')
    }
}
[ordered]@{
    resource_observation_seconds = $resourceSpan
    resource_samples = $resources.Count
    gpu_missing_samples = $resources.Count - @(Get-Numbers $resources 'gpu_dedicated_bytes').Count
    phase_measurements = $phases
    working_set_bytes = Get-SampleSummary (Get-Numbers $resources 'working_set_bytes')
    private_bytes = Get-SampleSummary (Get-Numbers $resources 'private_bytes')
    gpu_dedicated_bytes = Get-SampleSummary (Get-Numbers $resources 'gpu_dedicated_bytes')
    logical_thumb_texture_bytes = Get-SampleSummary (Get-Numbers $frames 'thumb_texture_bytes')
    logical_preview_texture_bytes = Get-SampleSummary (Get-Numbers $frames 'preview_texture_bytes')
    verdict = '미판정: 실제 Dx12·자료/캐시 조건·오너 시나리오 확인 필요'
    scope = 'draw는 present 호출 반환까지의 CPU 경과. 자원 샘플 최대값은 순간 피크의 하한. 논리 텍스처는 전체 VRAM과 별도.'
} | ConvertTo-Json -Depth 6
