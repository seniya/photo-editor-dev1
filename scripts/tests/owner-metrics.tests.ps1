# 측정 스크립트 문법과 CSV 요약 계약을 독립 임시 자료로 검사한다. Windows 앱을 실행하지 않는다.
$ErrorActionPreference='Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
foreach ($path in @('scripts/measure-studio.ps1','scripts/summarize-studio.ps1')) {
    $tokens=$null; $errors=$null
    $null=[System.Management.Automation.Language.Parser]::ParseFile((Join-Path $repoRoot $path),[ref]$tokens,[ref]$errors)
    if ($errors.Count) { throw ($errors | Out-String) }
}
$fixture=Join-Path ([IO.Path]::GetTempPath()) ('photo-owner-metrics-' + [Guid]::NewGuid().ToString('N'))
try {
$null=New-Item -ItemType Directory -Path $fixture -Force
@'
elapsed_ms,phase,draw_ms,input_to_present_call_ms,thumb_texture_bytes,preview_texture_bytes
1,library,1.0,,1024,0
2,library,4.0,8.0,2048,0
3,develop,2.0,,0,4096
'@ | Set-Content (Join-Path $fixture 'frames.csv')
@'
elapsed_ms,process_id,working_set_bytes,private_bytes,gpu_dedicated_bytes
1,1,1000,2000,
2,1,3000,4000,
'@ | Set-Content (Join-Path $fixture 'resources.csv')
$result=(& (Join-Path $repoRoot 'scripts/summarize-studio.ps1') -ResultDirectory $fixture) | ConvertFrom-Json
if ($result.phase_measurements.library.draw_ms.p95 -ne 4) {throw 'p95 error'}
if ($result.phase_measurements.library.input_to_present_call_ms.samples -ne 1) {throw 'missing input interpreted as zero'}
if ($null -ne $result.gpu_dedicated_bytes.maximum) {throw 'missing GPU interpreted as zero'}
if ($result.working_set_bytes.maximum -ne 3000) {throw 'resource maximum error'}
if ($result.phase_measurements.import.draw_ms.samples -ne 0) {throw 'empty phase error'}
if ($result.gpu_missing_samples -ne 2) {throw 'missing GPU sample count error'}
if ($result.resource_observation_seconds -ne 0.001) {throw 'observed duration error'}
foreach ($bad in @('NaN', 'Infinity', '-1')) {
    $framePath = Join-Path $fixture 'frames.csv'
    $original = [IO.File]::ReadAllText($framePath)
    [IO.File]::WriteAllText($framePath, $original.Replace('1.0', $bad))
    $rejected = $false
    try { & (Join-Path $repoRoot 'scripts/summarize-studio.ps1') -ResultDirectory $fixture | Out-Null }
    catch { $rejected = $true }
    finally { [IO.File]::WriteAllText($framePath, $original) }
    if (-not $rejected) {throw "invalid measurement accepted: $bad"}
}
'PASS: PowerShell parse + CSV percentile/missing/invalid values/duration/resource fixtures'

} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Recurse -Force }
}
