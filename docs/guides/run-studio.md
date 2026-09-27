# studio 실행과 오너 테스트

> 갱신: 2026-09-27 · 개발: Linux · 오너 테스트: Windows / PowerShell
> 현재 구현·검증의 정본: [STATUS](../STATUS.md) · 남은 판정: [OWNER-ACTIONS](../OWNER-ACTIONS.md)

## 1. Windows에서 실행하기

Rust는 `rust-toolchain.toml`의 **1.98.0**, Windows는 MSVC용 Visual Studio C++ Build Tools와 Windows SDK,
DXC 준비 도구는 Python 3.11+를 사용한다. 아래 명령은 저장소 루트 PowerShell에서 실행한다.

| 확인할 빌드 | 브랜치·절차 | 데이터 경계 |
|---|---|---|
| 모든 개발된 기능·공통 UI | `dev`, [W1~W6](v1-owner-validation.md) 및 [추가 기능 확인](followup-owner-validation.md) | DB v9·작업 공간 v11·래스터 편집 PED9 |
| 병합 전 v1 기준선(과거 재현용) | 고정 커밋 `7d404e8` | DB v6, 현재 DB를 열 수 없음 |

기존 후속 기능도 모두 `dev`에 포함된다. 첫 통합본 확인에는 **새 카탈로그나 복사한 DB**를 사용하고,
구버전 복귀는 해당 버전에서 만든 백업을 별도 경로에 복원한다([복귀 지침](update-rollback.md)).

통합 `dev` 실행 예시다. 단계가 실패하면 다음 명령을 실행하지 않는다.

```powershell
git fetch origin
git switch dev
git pull --ff-only
powershell -ExecutionPolicy Bypass -File scripts\fetch-libraw.ps1
if ($LASTEXITCODE -ne 0) { throw 'LibRaw 준비 실패' }
cargo build --locked --release -p studio --features libraw
if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
python scripts\fetch-dxc.py
if ($LASTEXITCODE -ne 0) { throw 'DXC 준비 실패' }
$env:WGPU_BACKEND = 'dx12'
$env:WGPU_DX12_COMPILER = 'dxc'
git rev-parse HEAD
.\target\release\studio.exe --version
.\target\release\studio.exe --catalog '.\target\owner-dev-trial.sqlite'
```

LibRaw 소스를 받아 두면 Cargo가 C++ 소스를 직접 컴파일한다. 첫 빌드는 수 분 걸릴 수 있다.
기존 DB를 시험하려면 [추가 기능 안내](followup-owner-validation.md)의 복사 절차를 따른다. v6~v8은 v9로 이행하며 구형 앱으로 열 수 없다.

상단 **파일 → RAW 열기…**, 탐색기에서 끌어다 놓기, 파일 메뉴의 경로 입력으로 사진을 연다.
시작 인자로 RAW와 카탈로그 경로도 지정할 수 있다.

```powershell
.\target\release\studio.exe --catalog '.\target\owner-trial.sqlite' 'C:\사진\sample.ARW'
```

코퍼스 RAW는 Git에 포함되지 않는다. 필요하면 `scripts\fetch-corpus.ps1`로 받는다.
배포용 ZIP 생성 도구는 [베타 안내](beta-guide.md)에 있다. **외부 출시는 아직 No-Go**이며,
후속 사용자 설치 EXE는 [설치 안내](development-installer.md)의 Windows 검증 대기 상태다.

## 2. 현재 할 수 있는 것

공통 기능은 [v1 범위](../product/v1-scope.md), 후속 확장은 [STATUS](../STATUS.md)에 정리한다.

- 라이브러리 가져오기·검색·정렬·별점/플래그/라벨, 썸네일·큰 프리뷰 캐시.
- 노출·톤·HSL·상대 WB·히스토그램·자르기/수평·확대/팬·수동 렌즈·노이즈 감소·선명화.
- 사전 설정·정밀 입력·명시적 보정 복사·비교·세션 이력, JPEG/PNG/16-bit TIFF 일괄 출력.
- DB 편집 저장·XMP 보존 동기화/충돌 검토·카탈로그 백업/복원·원본 재연결.
- 통합된 추가 기능: 영속 편집 이력·자유 곡선/그레이딩·수동/래스터 마스크·가져오기/폴더/컬렉션 소스.

편집 저장·사진 전환·라이브러리 복귀·정상 종료에서 변경 값을 저장한다. **DB 저장 성공과 XMP 동기화 성공은 별도**다.
강제 종료 직전의 미저장 화면 값까지 복구를 보장하지 않는다. 백업/복원 UI를 사용하고,
실행 중인 카탈로그의 DB 파일 하나만 복사해 백업으로 취급하지 않는다.

Sony 사진의 **카메라 색감 맞추기**는 카메라 JPEG를 참고하는 선택 기능이다. 자동 기본 적용이 아니며
**중립 RAW**는 그 곡선만 해제한다. 많은 사진의 어두움은 개선 보고가 있으나, 밝은 촬영 원본의 과도한 밝기는
실패 표본을 기다리고 있다([Sony 검증](../validation/sony-ycc-color.md#windows-결과와-남은-확인)).

## 3. Windows 검증 순서와 결과

`dev`에서 [W1~W6 통합 절차](v1-owner-validation.md)와 [추가 기능 Windows 안내](followup-owner-validation.md)를 함께 따른다.
상세 재현이 필요할 때 [라이브러리·복구](library-owner-validation.md)와 [편집·출력](editing-owner-validation.md)을 참고한다.
초기 로드맵별 시나리오를 별도 완료 목록으로 중복 실행하지 않는다.

각 결과에는 실행 커밋·`studio.exe` SHA256·Windows/GPU/드라이버·실제 백엔드/컴파일러·DPI·기대/실제를 남긴다.
[결과 양식](release-owner-results.md)을 사용하며, 기능 구현·Linux 테스트·Windows 오너 통과를 구분한다.

2026-09-19 양쪽 백엔드의 첫 화면 교착은 `733f2bc` 이후 오너가 해소를 확인했다.
정상 실행 중이면 과거 로그 수집을 반복할 필요가 없다. 재발할 때만 [시작 장애 안내](dx12-startup.md)를 따른다.
W1~W6 전체 판정과 후속 Windows 판정은 아직 미완료다.

## 4. Linux 개발 실행과 빌드 구성

```bash
./scripts/build-libraw.sh
cargo run -p studio --features libraw -- '/path/to/sample.ARW'
```

`vendor/` 아래에 빌드하므로 시스템 설치 권한은 필요 없다. C++ 컴파일러 등 빌드 도구와
그래픽 세션(`DISPLAY`/`WAYLAND_DISPLAY`)은 준비되어 있어야 한다. 성능 측정에는 release 빌드를 사용한다.
변경 범위별 검증은 [개발 시간 지침](development-timing.md)을 따른다. GitHub Actions는 실행하지 않는다.

손실 DNG 개발 검증은 **`dev`에서** `scripts/build-libjpeg.sh` 후 `scripts/build-libraw.sh`를 실행한다.
Windows 대응 도구는 `scripts\build-libjpeg.ps1`이며 MSVC 실기 확인은 오너 대기다.
Linux autotools와 소스 컴파일 경로의 vendor libjpeg 연결은 검증했고, v1 패키지는 손실 DNG를 명시적으로 끈다.
선택 기능은 OS 이름이 아니라 실행본의 빌드 능력으로 판단한다([카메라 매트릭스](../validation/camera-matrix.md)).

## 5. 실행 문제 확인

- `LibRaw 백엔드 없이 빌드되었습니다`: `--features libraw`로 다시 빌드한다.
- LibRaw 소스를 찾지 못함: Windows에서 `fetch-libraw.ps1`을 먼저 실행한다. 별도 소스는 `LIBRAW_SRC_DIR`로 지정한다.
- 느리거나 검은 화면: 시작 로그의 어댑터·실제 백엔드·컴파일러를 확인한다. 소프트웨어 렌더러 수치는 하드웨어 성능 근거로 쓰지 않는다.
- Nikon HE·Canon HEVC 프리뷰 등의 한계는 [카메라 매트릭스](../validation/camera-matrix.md)를 따른다. 파일 대화상자의 확장자 목록은 지원 보증이 아니다.
- Sony 축소 YCC의 과거 보라색 문제는 수정되었다. 저장 DB/XMP를 삭제하지 말고 재발하면 [검증 안내](../validation/sony-ycc-color.md)에 따라 결과를 남긴다.

Windows에서 Vulkan을 비교하려면 `$env:WGPU_BACKEND = 'vulkan'`으로 바꾸고 같은 실행본의 로그를 남긴다.
자동 선택으로 돌아갈 때는 `Remove-Item Env:\WGPU_BACKEND`를 사용한다. 환경 변수는 현재 PowerShell 창에만 적용된다.
