# Dx12 시작 정지 — Windows 확인

[조사와 구현](../research/dx12-startup.md) · [ADR-0063](../adr/ADR-0063-Dx12-DXC-비교와-단계별-시작-진단.md)

오너 `4ddef5e28019`에서 **DXC 진단 전체 완료**를 확인했다. 이전 모듈 이름 읽기 오류는
해소됐다. 해당 실행본을 그대로 사용해 **3번 실제 사용**을 확인하면 된다. 갱신·재빌드·
DXC 재설치나 같은 진단 반복은 필요 없다. 실제 창과 이어 안내한 ARW 보정·저장·내보내기·종료/재실행도 오너가 정상이라고
확인했다. 기본 사용 확인은 완료됐으며 아래 절차는 재현/새 설치 시 참고한다.
아래 1·2번은 새 설치나 추가 진단이 필요할 때의 절차다.

## 2026-09-19 양쪽 백엔드 시작 장애

오너가 Vulkan·Dx12 모두 “응답 없음”으로 시작하지 못했다고 새로 보고했다.
위 정상 확인은 이전 실행본의 결과다. 이번 실행의 커밋·컴파일러·정지 단계는 아직
확인하지 못했다. 코드 조사에서 첫 UI 프레임의 egui 상태 쓰기 잠금 안에 같은 상태를
다시 읽는 교착을 확인했다. 백엔드와 무관한 공통 경로이며 Linux 회귀 검사에서 수정 전
5초 시간 초과, 수정 후 완료를 확인했다. 수정 커밋 `733f2bc` 안내 후 오너가 “잘된다”고
확인했다. 이번 Windows 시작 장애는 해소로 기록한다. 실행 커밋·선택 백엔드·각 세부
항목은 별도 미기록이다. 아래는 재현/새 설치 시 참고이며 현재 추가 실행·로그 수집은 필요 없다.

기존 멈춘 앱을 종료한 뒤 프로젝트 루트 PowerShell에서 수정본을 받는다:

```powershell
git pull --ff-only
cargo build --release -p studio --features libraw
```

아래 명령으로 창 표시·메뉴/버튼 반응·정상 종료·재실행을 확인한다. 정상 동작하면
반복 로그 수집은 필요 없다. Dx12는 기존 DXC 설치를 유지하고 `$env:WGPU_BACKEND = "dx12"`,
`$env:WGPU_DX12_COMPILER = "dxc"`로 같은 항목을 확인한다. 여전히 멈추면 로그를 공유한다.

기존 멈춘 앱을 종료한 뒤 프로젝트 루트 PowerShell에서:

```powershell
.\target\release\studio.exe --version
$env:WGPU_BACKEND = "vulkan"
$startupLog = Join-Path $env:TEMP ("studio-startup-" + (Get-Date -Format "yyyyMMdd-HHmmss") + ".log")
"로그: $startupLog"
.\target\release\studio.exe 2>&1 | Tee-Object -FilePath $startupLog
```

멈추면 출력이 끝날 때까지 기다릴 필요 없이 터미널의 마지막 40줄을 공유한다.
실행 터미널이 입력을 받지 않으면 별도 PowerShell에서 위에 표시된 실제 로그 경로로
`Get-Content "로그 경로" -Tail 40`을 실행한다. 앱 버전 출력도 함께 공유한다.
Vulkan 지정은 이미 실패한 경로의 로그를 모으기 위한 것이며 해결책이라는 뜻이 아니다.

첫 로그 이후 카탈로그 복원과 무관한지 구분할 필요가 있을 때만 별도 빈 카탈로그로
비교한다. 기존 앱 종료 후 같은 PowerShell에서 실행하며 기존 DB/작업 공간은 삭제하지 않는다.

```powershell
$probeCatalog = Join-Path $env:TEMP ("studio-probe-" + [guid]::NewGuid().ToString() + ".sqlite")
.\target\release\studio.exe --catalog $probeCatalog
```

빈 카탈로그에서 열리더라도 DB 손상을 확정할 수는 없다. 저장된 작업 공간·마지막 사진
재개 등도 달라지므로 로그와 함께 후속 조사한다. 이번 시작 장애는 위 오너 보고로 해소 확인했으며, 빈 카탈로그 비교 자체는 원인 확정 근거가 아니다.

## 1. 갱신과 DXC 준비

```powershell
git pull --ff-only
cargo build --release -p studio --features libraw
python scripts/fetch-dxc.py
.\target\release\studio.exe --version
```

Python3가 필요하다. `python` 대신 `py -3`으로 실행해도 된다. 설치 도구는 Microsoft
공식 ZIP을 받아 SHA-256을 검증하고 x64 DLL과 고지를 별도 폴더에 설치한다. 관리자 권한은
필요 없다. 다른 위치의 실행본은 `--binary-directory "실행 파일이 있는 폴더"`를 지정한다.
다시 실행하면 같은 파일은 유지하며 다른 내용이 있으면 덮어쓰지 않고 오류로 알린다.

## 2. 두 컴파일러 비교

```powershell
python scripts/check-dx12.py
```

FXC와 DXC를 각각 Dx12로 최대90초 검사한다. 편집 창/카탈로그는 열지 않는다. 멈춘 진단
자식만 종료하고 다음 비교를 계속한다. 화면에 나온 임시 폴더의 `summary.json`, `fxc.log`,
`dxc.log`가 결과다. 제한을 늘릴 필요가 있을 때만 `--timeout 180`을 사용한다.

| 결과 | 다음 판단 |
|---|---|
| FXC 정지·DXC 완료 | 컴파일러 경로 차이 확인. 아래 DXC 실제 창 확인 |
| 둘 다 같은 컴파일에서 정지 | 마지막 준비 행과 드라이버 버전으로 셰이더/드라이버 조사 |
| 컴파일 뒤 실행/읽기에서 정지 | 큐 제출·GPU 실행·장치 상태 조사 |
| 둘 다 완료·실제 창만 정지 | 첫 서피스 설정/프레임 획득/present 로그 확인 |
| DXC 누락/로딩 오류 | 설치 경로와 오류 확인. 다른 백엔드 통과로 대신하지 않음 |

## 3. DXC로 실제 사용

진단의 DXC가 완료된 뒤 실행한다.

```powershell
$env:WGPU_BACKEND = "dx12"
$env:WGPU_DX12_COMPILER = "dxc"
.\target\release\studio.exe 2>&1 | Tee-Object -FilePath "$env:TEMP\studio-dx12-startup.log"
```

GPU가 `Dx12`, 상세가 `DynamicDxc`인지 확인한다. 창 열기 → Sony α7 IV ARW → 노이즈/
선명화 변경 → 저장·PNG/TIFF 출력 → 정상 종료 → 재실행을 확인한다. 실제 창이 멈추면
마지막 준비/반환 행과 드라이버 버전을 남긴다. 기존 편집/카탈로그 파일은 삭제하지 않는다.

일상 작업으로 돌아갈 때:

```powershell
$env:WGPU_BACKEND = "vulkan"
Remove-Item Env:WGPU_DX12_COMPILER -ErrorAction SilentlyContinue
.\target\release\studio.exe
```

환경 변수는 현재 PowerShell 세션에만 적용된다. 로드맵104부터 오너 시험 ZIP은 고정 DXC 런타임/고지를 동봉한다.
소스 빌드 실행본에는 위 별도 설치 절차를 사용한다. 실제 Windows 새 폴더 패키지 검증은 W6 대기다.
