# 원본 확인 재현 기록 — Linux 개발 검증

2026-09-06 · [로드맵 12](../roadmaps/roadmap_12.md) ·
[ADR-0038](../adr/ADR-0038-원본-확인-재현-기록-불러오기.md) · [Windows O12](../guides/verified-replay.md).
Linux GTX 1070/Vulkan·LibRaw 0.22.2 환경이다. Windows 실기 결과는 미수령이다.

## 기능과 실패 보존

- 별도 카탈로그의 다른 사진 ID·같은 RAW 복사본을 실제 SHA-256으로 검증하고 32개 값/곡선을
  재현했다. JSON에는 원본 경로·사진 ID가 없음을 검사했다. DB 재시작/XMP도 같은 명세다.
- 검토는 미저장 보정을 덮지 않는다. 반영 전 재검사와 UI 수신 시 대상/기준 확인, 한 번의
  undo/redo·취소·오래된 응답·worker fatal 처리를 실제 App/worker로 검사했다.
- 검토 후 **같은 길이와 이전 mtime로 복구한 다른 바이트**도 전체 해시로 거부한다.
  DB revision 변경·다른 해시/크기도 거부하며 편집 정본을 유지한다. 원본의 fingerprint/online
  상태는 기존 원본 검사 계약에 따라 갱신될 수 있다.
- 다른 형식/버전/엔진·알 수 없는 필드·곡선 필드 누락·역전 곡선·범위 초과 숫자·출력 조건·
  64KiB 초과를 검사했다. Markdown/숫자 묶음은 이 파서의 지원 형식이 아니다.
- 기존 JSON 목적 파일의 바이트 보존, 임시 파일 동기화 후 취소에서 공개 파일 부재를 검사했다.
  새 파일 원자 공개가 끝난 뒤의 취소는 저장 완료를 알리고 생성 파일을 유지한다.
- 최소 창에서 실제 포인터로 취소 버튼을 누르고 정밀 창의 반영/닫기/JSON 저장·불러오기 버튼이
  클립되지 않는지 검사했다. 재현 검토 조건은 접이식으로 표시하고 출력 설정을 자동 바꾸지 않는다.

## 통합 결과

| 검사 | 결과 / 명령 경과 |
|---|---|
| 전체 workspace LibRaw | 461 통과·7 명시적 표본 제외, 77.60초 |
| 전체 workspace 기본 | 400 통과·1 명시적 표본 제외, 12.28초 |
| 후속 재현/취소/공개 관련 | 5 통과, 3.42초. 추가 취소 UI를 포함한 LibRaw 범위는 462개 |
| 정밀 값/포인터·footer 관련 | 6 통과, 3.59초 |
| 두 clippy / fmt / core wasm | 통과. 최종 clippy LibRaw 1.29초/기본 1.15초, wasm 0.19초 |
| release 앱 / 하네스 빌드 | 34.37초 / 47.23초 통과 |

통합 뒤 독립 취소 UI 검사를 추가하고 원자 공개 직전 취소/완료 처리를 보완했다. 영향이 있는
재현 관련 검사와 두 clippy를 다시 실행했고, 이유 없이 전체 workspace를 반복하지 않았다.
DB/PED/XMP 표현이나 GPU 셰이더는 변경하지 않았다. GitHub Linux/Windows CI와 대체 runner는 실행하지 않았다.

## 화면과 실제 사진

| 논리 크기·배율 | 재현 검토 |
|---|---|
| 1440×900·1 | [화면](../images/verified-replay/replay-1440x900-1.png) |
| 800×600·1 | [화면](../images/verified-replay/replay-800x600-1.png) |
| 800×600·1.5 | [화면](../images/verified-replay/replay-800x600-1.5.png) |
| 800×600·2 | [화면](../images/verified-replay/replay-800x600-2.png) |

DJI 공개 표본의 실제 egui/Vulkan 오프스크린 화면이다. 화면 fixture의 보정 차이·안내 문자열은
UI 배치 확인용이며 이 캡처가 해시 검증 수행 증거는 아니다. 원본 검증은 별도 실제 파일 테스트로
확인한다. Windows 창/present/DPI·입력 지연 판정과 구분하며 개인 오너 사진은 커밋하지 않는다.

[09 카메라/장면 표](presets.md#보유-실제-사진과-품질-범위)의 13종 성공·Nikon HE 거부를 유지한다.
DJI/Sony 오너 실내는 설계 확인 표본, 나머지 11종은 평가 표본이다. 각 RAW의 곡선 생성·점 수정·
해제 3단계에서 JSON 저장→별도 카탈로그 검토→반영 재검사→DB 저장/재개·XMP·GPU 픽셀을 비교한다.
각 단계는 3회의 전체 원본 해시를 포함한다. DJI 320px PNG는 각 단계의 원래/불러온 결과를 비교한다.
기존 사전 설정·수동 숫자/v2·곡선 회귀도 같은 하네스에 포함한다. 새 색감 품질 판정은 아니다.

## 비용과 비교

구현 커밋 `c0f6836700fe`의 준비된 release 하네스를 `/usr/bin/time -v`로 직접 실행했다.
앱 `--version`과 Cargo JSON의 build success/revision/실행 파일을 대조했다.
전체 실제 코퍼스 검사는 **32.45초·최대 RSS 605948KiB(591.75MiB)**, 13종 성공·기존 HE 1거부였다.
39개 재현 경우 모두 DB 재개/XMP/256px GPU 결과가 같고 DJI 3단계의 실제 320px PNG 3쌍도 같다.
11의 PNG 30개와 바이트가 동일했다. 기존 사전 설정/곡선 비교를 포함하므로 전체 시간을
새 불러오기 한 번의 비용으로 해석하지 않는다.

| 구간 | 표본 수 | p95 | 최대/합 |
|---|---:|---:|---|
| 원본 전체 해시 확인 | 117회 (저장·검토·반영 각 39회) | 47.301ms | 최대 62.619ms / 합 3361.360ms |
| 재현 JSON 저장·검토·재검사·대상 DB 저장/재개·XMP | 39회 | 151.420ms | 최대 169.436ms |
| 기존 DJI GPU 현상 타깃 재사용 | 120회 | 1.473ms | 2타일·scale 10·547×364 |

두 앞 구간은 서로 포함 관계이므로 합산하지 않는다. 같은 파일을 반복 읽는 Linux 캐시 조건이며
디스크 최초 읽기/Windows 응답 지연으로 일반화하지 않는다. 재현 구간은 RAW 디코딩·GPU 비교·
320px 파일 출력을 제외한다. GPU p95는 기존 사전 설정 현상 호출이며 원본 확인 시간과 별도다. 해시/검토/DB 비용과 기존 GPU 현상 p95,
컴파일 비용과 하네스 프로세스 RSS를 분리한다. 한 번의 전체 작업 시간을 UI 입력 지연이나
Windows 성능 목표 달성으로 해석하지 않는다. 24~40장 균형 표본과 새 Sony 밝은 문제 원본은 미확보다.

### 파일별 재현 작업 비용

각 행은 곡선 생성/점 수정/해제의 위 재현 작업 3회다. 모든 단계의 명세/픽셀이 일치했다.

| 파일 | 생성 ms | 점 수정 ms | 해제 ms |
|---|---:|---:|---:|
| DJI_FC6310.DNG | 71.052 | 74.119 | 71.070 |
| Sony_A4_owner_sample.ARW | 52.935 | 49.059 | 51.508 |
| Apple_iPhone12Pro.DNG | 54.152 | 52.493 | 51.624 |
| Canon_5D_Mark_IV.CR2 | 151.275 | 101.204 | 104.852 |
| Canon_EOS_R5m2_CRAW.CR3 | 52.498 | 49.662 | 50.076 |
| Fujifilm_X-T50_xtrans.RAF | 150.349 | 147.810 | 146.484 |
| Hasselblad_CFV-50c.3FR | 123.885 | 121.811 | 120.121 |
| Leica_SL2.DNG | 147.169 | 148.878 | 169.436 |
| Nikon_Z8_lossless_14bit.NEF | 106.945 | 101.461 | 101.653 |
| OM_System_OM-3.ORF | 44.561 | 39.073 | 37.664 |
| Panasonic_S5M2.RW2 | 70.031 | 65.316 | 63.733 |
| Sigma_SD1_Merrill_foveon.X3F | 85.733 | 80.309 | 78.224 |
| Sony_A1_lossless_compressed.ARW | 151.420 | 138.911 | 135.484 |

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o12-corpus-new" \
  cargo test -p studio --release --features libraw preset_gpu_tests:: -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=replay \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o12-screens-new" \
  cargo test -p studio --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
```

새 결과 경로로 실행한다. 원시 로그·개인 사진·JSON 표본은 무시되는 `target/task-timing/roadmap12/`에 있다.
[오너 O12](../guides/verified-replay.md)와 기존 색/카메라/지원/법률/출시 판정은 별도다.
