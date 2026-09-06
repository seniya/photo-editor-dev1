# 카메라 곡선 정밀 제어 — Linux 개발 검증

2026-09-06 · [로드맵 11](../roadmaps/roadmap_11.md) ·
[ADR-0037](../adr/ADR-0037-카메라-곡선-정밀-제어와-재현.md) · [Windows O11](../guides/camera-curve.md).
Linux GTX 1070/Vulkan·LibRaw 0.22.2 환경이다. Windows 실기 결과는 미수령이다.

## 검증 범위

- 기존 CameraLook의 모든 점/채널을 공개 정수 입력으로 왕복한다. 범위·소수·음수·NaN·역전·
  끝점 오류와 같은 높이 허용을 검사했다. 곡선 없음과 반올림 직선은 다른 명세다.
- v2 곡선 생성/수정/해제 검토, v1 기반 일치, 다른 사진/버전·필드 누락/스키마/크기/잘못된
  점·숨은 채널 오류의 기존 초안 보존, 32개 숫자와 곡선의 원자 반영을 확인했다.
- App의 실제 Action/worker/SQLite로 취소·한 번의 undo/redo·저장 재개·곡선 해제·오래된 초안
  거부를 검사했다. 사전 설정 일괄/버전 충돌과 보정 그룹 일괄/취소에서 각 곡선을 보존했다.
- 새 재현 Markdown의 실제 33점 표·전체 XMP를 확인했다. 기존 해시/원자 새 파일/충돌/취소와
  카탈로그 저장 회귀도 전체 검사에 포함했다. DB/XMP 표현과 현상 셰이더는 변경하지 않았다.
- 기존 Sony JPEG 추정 테스트에 공개 곡선 수동 입력과 v2 검토를 추가했다. 기존 추정 곡선의
  저장/PNG 경로가 그대로 유지된다. 밝은 원본 과보정 문제의 해소를 주장하지 않는다.
- 실제 egui 포인터로 곡선 탭/채널/생성/해제를 조작하고 Ctrl+A/Text로 정수를 입력했다.
  복사/OS Paste/검토와 최소 창의 고정 반영/닫기도 검사했다.

## 통합과 화면

| 검사 | 결과 / 명령 경과 |
|---|---|
| 전체 workspace LibRaw | 457 통과·7 명시적 표본 제외, 43.73초 |
| 전체 workspace 기본 | 395 통과·1 명시적 표본 제외, 7.74초 |
| UI 정리 후 정밀 입력 관련 | 6 통과, 2.07초 |
| 최종 곡선/원자 반영/일괄 관련 | 5 통과, 1.97초 |
| clippy 두 구성 / fmt / core wasm | 통과. 최종 clippy LibRaw 0.90초/기본 0.81초, wasm 0.12초 |
| release 앱 / 실제 표본 하네스 빌드 | 23.19초 / 31.69초 통과 |

전체 검사 후 곡선 탭의 배치와 입력 폭만 조정했다. 숨은 숫자/반영의 계약은 유지하며 관련 검사를
다시 실행했다. 전체 검사를 이유 없이 반복하지 않았다. 최초 테스트 초안의 잘못된 `AfterSave::Stay`
참조는 컴파일 오류(0.80초)였고 기존 `None`으로 수정했다. float literal 경고는 명시적 f32로 해결했다.

작은 창에서 묶음 도구/설명이 그래프를 밀어내므로 접이식으로 정리했다. 빈 숫자 Grid도 곡선 탭에서
생성하지 않는다. 점 입력칸은 5자리 정수가 잘리지 않게 130×28로 고정했다. 캡처는 6프레임의
레이아웃 정착 후 저장한다. 첫 3프레임 큰 창 캡처는 정착 중 footer가 빠져 최종 근거로 사용하지 않는다.

| 논리 크기·배율 | 곡선 화면 |
|---|---|
| 1440×900·1 | [화면](../images/camera-curve/curve-1440x900-1.png) |
| 800×600·1 | [화면](../images/camera-curve/curve-800x600-1.png) |
| 800×600·1.5 | [화면](../images/camera-curve/curve-800x600-1.5.png) |
| 800×600·2 | [화면](../images/camera-curve/curve-800x600-2.png) |

화면은 DJI 공개 표본이며 오너 사진은 커밋하지 않는다. 작은 창에서도 그래프·사용 체크·채널과
고정 반영/닫기를 볼 수 있고, 아래 숫자 표는 스크롤한다. Linux 오프스크린 캡처는 Windows 창의
입력→표시 시간이나 D3D12/DPI 승인 근거가 아니다.

## 실제 사진·재현·비용

기존 [09 카메라/장면 표](presets.md#보유-실제-사진과-품질-범위)의 13종 성공·Nikon HE 거부를
사용한다. DJI 항공 풍경/Sony 오너 실내는 설계 확인 표본, 나머지 11종은 평가 표본이다.
24~40장 균형 코퍼스·새로운 밝은 문제 원본 확보는 미완료다.

기존 6개 사전 설정의 32개 수동/v2/XMP 비교에 더해 각 RAW에 RGB 지수 0.85/0.90/0.95의
33점 시험 곡선을 입력하고 R 16번째 점을 앞 점 높이로 수정한 뒤 해제한다. 이 시험 곡선은
**재현 검사용 수동 곡선**이며 카메라별 최적 색감 정의나 새 자동 추정이 아니다.
각 단계에서 공개 입력/v2·DB 재시작·XMP의 GPU RGBA를 대조하며 해제 출력은 이전 기본과 같아야 한다.
DJI는 곡선 포함 320px 실제 PNG 파일도 비교한다. 각 원본의 길이/mtime 불변을 확인한다.

구현 커밋 `4c1940f210fb`의 준비된 release 하네스를 `/usr/bin/time -v`로 직접 실행했다.
앱 `--version`과 Cargo build-script의 소스 revision을 대조했다. 실제 RAW 하네스는 **19.25초·
최대 RSS 605508KiB(591.32MiB)**, 테스트 내부 19.24초였다. 13종×3단계×3재현 경로의
GPU 비교 117건과 해제/기본 13건, 기존 6개 후보 156건을 통과했다. 기존 09 release 및 10
코퍼스의 PNG 15개와 바이트가 같고, 추가 곡선 320px PNG 두 파일도 일치한다.
DJI 120회 기존 현상 타깃 재사용은 p95 **1.390ms**, 2타일·scale 10·547×364였다.
이 p95는 기존 후보의 GPU 현상 호출이며 곡선 입력 조작 전체 시간이나 Windows 표시 지연이 아니다.

곡선 수정/해제를 섞은 합성 행 120회는 루프 합 **294.254ms**, p95 **2.734ms**,
하네스 전체 약 **0.30초·최대 RSS 10344KiB(10.10MiB)**였다. 최대 묶음은 2216바이트다.
컴파일 시간과 하네스 RSS를 분리한다.
반복 DB/설정/숫자 검토는 합성 파일 행 120회이며 곡선 수정/해제를 섞는다. RAW/GPU/Windows
조작 시간을 포함하지 않는다. 실제 RAW 루프와 혼합해서 속도 향상률로 해석하지 않는다.

### 카메라별 시험 곡선 결과

암부/흰색 수는 각각 RGB 한 채널 이상이 0/255인 픽셀 수다. 같은 파일의 같은 크기에서
‘기본(해제) → 생성 → 점 수정’을 대조한다. 곡선이 장면 밝기/클리핑에 영향을 주지만 자동 품질
개선을 뜻하지 않는다. 각 행의 재현 비교는 모두 통과했다. 비용은 3단계 입력/DB 재개/XMP/12회
256px GPU 프리뷰 비교이며 RAW 디코딩과 320px 파일 출력은 제외한다.

| 카메라 파일 | 검증 구간 ms | 암부 수 기본→생성→수정 | 흰색 수 기본→생성→수정 |
|---|---:|---|---|
| DJI_FC6310.DNG | 127.619 | 11→11→11 | 909→931→931 |
| Sony_A4_owner_sample.ARW | 259.478 | 11→11→11 | 17→17→17 |
| Apple_iPhone12Pro.DNG | 224.991 | 3→3→3 | 68→73→73 |
| Canon_5D_Mark_IV.CR2 | 173.605 | 107→106→106 | 0→0→0 |
| Canon_EOS_R5m2_CRAW.CR3 | 219.055 | 1487→1416→1416 | 5→5→5 |
| Fujifilm_X-T50_xtrans.RAF | 201.912 | 2413→2371→2371 | 1→1→1 |
| Hasselblad_CFV-50c.3FR | 241.565 | 281→279→279 | 0→0→0 |
| Leica_SL2.DNG | 228.468 | 2952→2935→2935 | 3147→3262→3262 |
| Nikon_Z8_lossless_14bit.NEF | 220.827 | 681→673→673 | 4777→4777→4777 |
| OM_System_OM-3.ORF | 122.743 | 232→227→227 | 0→0→0 |
| Panasonic_S5M2.RW2 | 138.748 | 623→619→619 | 3314→3338→3338 |
| Sigma_SD1_Merrill_foveon.X3F | 1120.951 | 10146→10051→10051 | 165→173→173 |
| Sony_A1_lossless_compressed.ARW | 281.527 | 278→277→277 | 1562→1589→1589 |

[DJI 비교 화면](../images/camera-curve/dji-comparison.png): 왼쪽부터 기본·시험 곡선·R점 수정·해제.
Sony 오너 표본의 비교 결과도 로컬에서 확인했으며 파일은 커밋하지 않는다. 나머지 11종은
자동 재현/클리핑 비교이며 새 미적 선호 판정은 하지 않았다.

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o11-corpus-new" \
  cargo test -p studio --features libraw --release preset_gpu_tests:: -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=curve \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o11-screens-new" \
  cargo test -p studio --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
cargo test -p studio --features libraw --release repeated_preferences_and_precision_probe -- --nocapture
```

기존 결과 폴더를 덮지 않고 새 경로로 실행한다. 원시 로그/개인 사진 결과는 무시되는
`target/task-timing/roadmap11/`에 있다. GitHub Linux/Windows CI나 다른 CI/runner는 실행하지 않았다.
