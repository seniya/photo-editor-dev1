# Dx12 시작 정지 — Windows 확인

[조사와 구현](../research/dx12-startup.md) · [ADR-0063](../adr/ADR-0063-Dx12-DXC-비교와-단계별-시작-진단.md)

오너 c70098e 결과는 **FXC 진단 완료, DXC 모듈 이름 읽기 오류**다. 후속 수정은
해당 파일 인자를 제거한다. 갱신·재빌드 후 2번 비교를 다시 실행한다. 기존 DXC 설치는
그대로 사용하므로 1번의 설치 명령을 반복할 필요는 없다. 실제 창 성공은 아직 미확인이다. Vulkan 정상 사용은 유지할
수 있다. 아래 명령은 프로그램을 정상 종료한 뒤 프로젝트 폴더 PowerShell에서 실행한다.
각 갱신/빌드/설치가 실패하면 해당 오류를 먼저 확인한다.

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

환경 변수는 현재 PowerShell 세션에만 적용된다. DXC 런타임을 자동 포함하는 배포 패키지는
이번 범위가 아니며 현재는 소스 빌드 실행본의 오너 진단/사용용 설치다.
