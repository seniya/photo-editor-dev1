<#
.SYNOPSIS
    테스트 RAW 코퍼스를 내려받는다 (Windows).

.DESCRIPTION
    파일 자체는 저장소에 커밋하지 않는다 — 650MB이고 저작권 판단이 필요하다
    (roadmap_01 R7). 모든 샘플은 raw.pixls.us의 **CC0** 파일이라 사용 조건에 제약이
    없다.

    `scripts/fetch-corpus.sh`와 같은 목록·같은 체크섬을 쓴다. 그쪽은 bash라 Windows에서
    돌지 않으므로 같은 일을 하는 PowerShell 판을 둔다.

    이 파일은 **UTF-8 BOM**으로 저장해야 한다. Windows PowerShell 5.1이 BOM 없는
    .ps1을 ANSI로 읽어 한국어 문구가 깨진다.

.PARAMETER Only
    특정 파일만 받는다. 이름의 일부만 적어도 된다.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\fetch-corpus.ps1
    powershell -ExecutionPolicy Bypass -File scripts\fetch-corpus.ps1 -Only Fujifilm
#>

param([string]$Only = '')

$ErrorActionPreference = 'Stop'

$Base = 'https://raw.pixls.us/data'
$Dest = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\test-raw'

# 이름 · 원격 경로 · 기대 SHA256. `fetch-corpus.sh`의 목록과 같아야 한다.
$Samples = @(
    @{ Name = 'Canon_5D_Mark_IV.CR2'; Path = 'Canon/EOS%205D%20Mark%20IV/B13A0729.CR2'; Sha256 = '85bfec149261ffbae90797e45caae5e204e1e61ac62b92783925b5ee0f267d76' },
    @{ Name = 'Canon_EOS_R5m2_CRAW.CR3'; Path = 'Canon/Canon%20EOS%20R5m2/CRAW.CR3'; Sha256 = 'b3c08a5c7a97299dfd58896a12b939e7b43ec78682761812524825e6e5d087be' },
    @{ Name = 'Nikon_Z8_high_efficiency.NEF'; Path = 'Nikon/Z%208/Nikon_Z8_high_efficiency_low.NEF'; Sha256 = '82df041542b8d328738443bb5ff3373b396e406ecc8cbe7dc3b35252790c53e7' },
    @{ Name = 'Nikon_Z8_lossless_14bit.NEF'; Path = 'Nikon/Z%208/Nikon_Z8_raw_14_bit_lossless_compression.NEF'; Sha256 = 'c13a8675294456b9c979e6c1e556951654f35377b2870af2874bfb556f21ce40' },
    @{ Name = 'Sony_A1_lossless_compressed.ARW'; Path = 'Sony/ILCE-1/A1_full_lossless_compressed.ARW'; Sha256 = '4012536ee0f938d8c5c5e932bb7953a03134abbd9f3f4c664cb2526c1903d492' },
    @{ Name = 'Fujifilm_X-T50_xtrans.RAF'; Path = 'FUJIFILM/X-T50/DSCF0118.RAF'; Sha256 = '65c7c0972a040ff0cda02f9307cc4ca9e015c18abbeb7a6b564e3a57b62e8800' },
    @{ Name = 'Panasonic_S5M2.RW2'; Path = 'Panasonic/DC-S5M2/P1126458_mechanical.RW2'; Sha256 = '53a171521a7f9af6910b4ab61c5a4a42de0cceb24166e15b07eee1e00675028f' },
    @{ Name = 'OM_System_OM-3.ORF'; Path = 'OM%20Digital%20Solutions/OM-3/P5048182.ORF'; Sha256 = '1cee7deb661e45101ab3ca6c4240d24ed949b167ed423703fca15c09dd8ec176' },
    @{ Name = 'Apple_iPhone12Pro.DNG'; Path = 'Apple/iPhone%2012%20Pro/IMG_1361.DNG'; Sha256 = 'e91e77a4533ed7cce551d83330676ea5c47dd5e55fb38adda7819366afdbdfc2' },
    @{ Name = 'DJI_FC6310.DNG'; Path = 'DJI/FC6310/DJI_0220.DNG'; Sha256 = '6d10b59405200c84d0a7f1e317bfc2ef5a592f042ba3072b7208dc10da611bda' },
    @{ Name = 'Leica_SL2.DNG'; Path = 'LEICA%20CAMERA%20AG/LEICA%20SL2/L1020010.DNG'; Sha256 = 'd00f05468793e4509b53230e90dcdc078e823b254eee95f1c68b29e217df99bf' },
    @{ Name = 'Sigma_SD1_Merrill_foveon.X3F'; Path = 'Sigma/SIGMA%20SD1%20Merrill/SDIM0042.X3F'; Sha256 = '74c0421f53e82b6a37a9ed63c7963f7cf34e49b5a51e70ff0ea7b41f726b2141' },
    @{ Name = 'Hasselblad_CFV-50c.3FR'; Path = 'Hasselblad/CFV-50c/20200215_BERLIN_OldNew_WestHafen_B0000420.3FR'; Sha256 = 'e27ff177519298fe7bae64506b975190789dc0e6ad70bea58be7c78fd094eae0' },
    @{ Name = 'Adobe_5D3_lossy.DNG'; Path = 'Adobe%20DNG%20Converter/Canon%20EOS%205D%20Mark%20III/5G4A9394-compressed-lossy.DNG'; Sha256 = '159326856c29073e845c3c5a9ecf98c6474f43ca15798a88ad5e2baecd0664b7' },
    @{ Name = 'Adobe_5D3_lossless.DNG'; Path = 'Adobe%20DNG%20Converter/Canon%20EOS%205D%20Mark%20III/5G4A9394-compressed-lossless.DNG'; Sha256 = '3118116735d4f6dd01fd9d6a80ee9aac52a2c2debdc6dcd112bd5e3059044a55' }
)

function Say($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }

# PowerShell 5.1은 기본 보안 프로토콜이 TLS 1.0이라 요즘 서버와 협상에 실패한다.
# .NET이 아는 프로토콜 중 TLS 1.2 이상만 켠다.
$tls = [Net.SecurityProtocolType]::Tls12
foreach ($n in 'Tls13') {
    if ([Enum]::GetNames([Net.SecurityProtocolType]) -contains $n) {
        $tls = $tls -bor [Net.SecurityProtocolType]::$n
    }
}
[Net.ServicePointManager]::SecurityProtocol = $tls

# Invoke-WebRequest가 실패하면 curl.exe로 한 번 더 시도한다.
# (Windows 10 1803 이상에 기본 포함. 프록시·TLS 처리 경로가 달라 자주 이쪽이 성공한다.)
function Get-File($uri, $out) {
    $prev = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    try {
        try {
            Invoke-WebRequest -Uri $uri -OutFile $out -UseBasicParsing -TimeoutSec 900
            return
        } catch {
            Write-Host "    Invoke-WebRequest 실패: $($_.Exception.Message)" -ForegroundColor DarkYellow
        }
    } finally { $ProgressPreference = $prev }

    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if (-not $curl) { throw "내려받기에 실패했고 curl.exe도 없습니다: $uri" }

    Write-Host '    curl.exe로 다시 시도합니다' -ForegroundColor DarkYellow
    & $curl.Source -fLsS --connect-timeout 30 --max-time 1800 -o $out $uri
    if ($LASTEXITCODE -ne 0) {
        if (Test-Path $out) { Remove-Item $out -Force }
        throw @"
$uri 를 내려받지 못했습니다 (curl 종료 코드 $LASTEXITCODE).

raw.pixls.us 서버 자체가 멈춰 있을 수 있습니다. 다음으로 구분하세요.
  curl.exe -sSI https://pixls.us/       # 모체 사이트 - 이게 되면 인터넷은 정상
  curl.exe -sSI https://raw.pixls.us/   # 이게 안 되면 서버 장애이니 나중에 다시

X-Trans 화질(E3)을 지금 봐야 한다면 내려받지 않고도 됩니다.
docs/validation/e3-visual-review.md 의 1장을 보세요 - 판정용 크롭이 저장소에 들어 있습니다.
"@
    }
}

New-Item -ItemType Directory -Force -Path $Dest | Out-Null

$done = 0
$skipped = 0
foreach ($s in $Samples) {
    if ($Only -and $s.Name -notlike "*$Only*") { continue }

    $out = Join-Path $Dest $s.Name
    if (Test-Path $out) {
        $have = (Get-FileHash -Algorithm SHA256 -Path $out).Hash.ToLower()
        if ($have -eq $s.Sha256) {
            Say "이미 있음: $($s.Name)"
            $skipped++
            continue
        }
        Say "체크섬이 다름, 다시 받음: $($s.Name)"
        Remove-Item $out -Force
    }

    Say "내려받기: $($s.Name)"
    Get-File "$Base/$($s.Path)" $out

    $have = (Get-FileHash -Algorithm SHA256 -Path $out).Hash.ToLower()
    if ($have -ne $s.Sha256) {
        Remove-Item $out -Force
        throw "$($s.Name)의 SHA256이 맞지 않습니다.`n  기대: $($s.Sha256)`n  실제: $have"
    }
    $done++
}

Say "완료 — 새로 받음 $done개, 건너뜀 $skipped개"
Write-Host ''
Write-Host '열어 보시려면:' -ForegroundColor Green
Write-Host '  cargo run -p studio --features libraw -- assets\test-raw\Fujifilm_X-T50_xtrans.RAF'
