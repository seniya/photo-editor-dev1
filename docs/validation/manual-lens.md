# 수동 렌즈 보정 검증

2026-09-10 · Linux/Vulkan GTX 1070 개발 결과. Windows 실기는 별도 대기다.
[로드맵 28](../roadmaps/roadmap_28.md), [통합 결정](../adr/ADR-0056-렌즈-편집-형식과-타일-현상-통합.md).

## 현재 확인 범위

기본 전체 workspace 529개 통과. LibRaw 전체 범위는 594개 통과/기존 출력 대기 1개 실패였으며,
10초 recv_timeout을 전체 60초 제한 안의 재대기로 수정한 뒤 해당 1개가 통과했다. 중복 제외 595개
범위다. 이후 프리뷰 비용 개선·격자·UI 관련 검사도 통과했다. 기본/LibRaw clippy와 core wasm,
fmt·최종 Studio LibRaw release 빌드가 통과했다. 통과 뒤 변경 범위만 재검사했다.

- `crates/core/tests/lens.rs`: 범위·항등·등방성·f64 격자/단조성·bilinear·비네팅·경계·EXIF/구도,
  38개 정밀 값/XMP/복사/사전 설정 보존.
- `crates/catalog/src/codec.rs`: PED1~3 각 기반의 PED4 왕복, 모든 절단 길이·악성 중첩·손상 거부.
  카탈로그 persistence/adjustments fixture에도 렌즈를 넣어 재시작·충돌/실패 롤백·XMP·복구를 확인했다.
- `crates/gpu/tests/develop/lens.rs`: RGB 그라디언트와 고대비 격자의 EXIF 8방향×왜곡 3개×배율 2개에서
  CPU/GPU 차이 ≤ 1/255, 작은 타일/단일 타일은 바이트 동일. 잘못된 업로드 거부·비활성 정확 항등.
- Studio: v1/v2 숫자·v1 재현 중립 렌즈 이행, v3/v2 정확 재현·잘못된 값의 입력 보존·undo/redo,
  명시적 렌즈 복사·일괄 취소/반영과 제외 그룹 보존, workspace v4 재개, 렌즈 이력 재시도 조건.
- 최소 800×600 논리 창 100/150/200%에서 실제 포인터의 슬라이더/그룹 초기화, 다른 노출 보존.

## 실제 RAW와 대형 출력

보유 14파일 중 기존 지원 13종×왜곡/중립 3단계의 임시 복사본으로 검증했다. 기존 Nikon HE 1개는
디코더 거부로 별도 판정했다. RAW 복사 → 저장/종료/재시작 → XMP → 원본 해시 확인 별도 카탈로그
재현 → GPU 미리보기 동일과 원본/복사본 SHA-256 불변이 통과했다. DJI는 원본 해상도 구도/렌즈 출력
배열 두 개 동일, 320px JPEG/PNG 생성과 선행 취소도 확인했다.

준비된 release 검사 실행 파일의 전체 코퍼스는 **21.84초**, 최대 RSS **713,876KiB**였다.
해시/RAW 복사·디코딩·여러 GPU 디바이스/출력 대조까지 포함하며 사용자 완주 시간이나 상주 RAM 상한이
아니다. 최초 DJI 타깃 재사용 p95 25.231ms는 16ms 목표를 넘겨 프리뷰 비용 개선의 근거로 남긴다.

합성 60MP 단일 채널·EXIF 회전·양의 왜곡/비네팅의 원본/320/1600 PNG는 **4.18초**, 최대 RSS
**858,300KiB**였다. 모든 출력이 불투명이고 검정 빈 경계와 비검정 영역을 확인했다.
논리 출력 예산 768MiB와 드라이버/프로세스 RSS는 다르며, 합성 60MP를 실제 60MP RAW로 주장하지 않는다.

원시 로그는 `target/task-timing/roadmap28/`에 있으며 Git에는 넣지 않는다.

## 최종 성능·중립 회귀

네 선형 센서 표본의 비균일 CFA 비용 때문에 최초 p95 25.231ms와 비용 추정 12배의
17.807ms는 실패로 남겼다. 맞춤 추정을 24배로 강화한 **최종 release p95 10.780ms**는
DJI·target width 1000·684×456·배율 8, 준비 후 10회 warm + 30회 타깃 재사용 표본이다.
논리 GPU 상주량은 **38,030,096바이트**였다. 맞춤 해상도를 낮춘 절충이며 100%·원본 출력은
유지한다. 다른 GPU와 네이티브 창 전체/Windows 지연을 대표하지 않는다.

기존 `preset_gpu_tests::real_corpus_manual_replay_and_repeat_probe`를 후속 실행하여
기존 13종의 사전 설정·정밀/재현·곡선 경로도 통과했다. `target/o17-corpus`의 같은 이름
**PNG 36개와 파일 전체 바이트가 동일**했다. 후속 코퍼스 표본은 46.28초·최대 RSS
675,152KiB였으며 일부 화면 캡처와 겹쳤으므로 성능 전후 비교에는 사용하지 않는다.

## 최소 창·화면

렌즈와 정밀 입력을 1440×900 100%, 800×600 100/150/200%에서 오프스크린 캡처했다.
일반 패널은 기본 조절 아래에 있어 실제 휠 입력으로 상단/하단을 나누어 확인한다. 정밀 창은
고정 반영/취소와 내부 스크롤을 사용한다. 단일 화면에 여섯 값이 전부 들어간다는 주장은 아니다.
독립 UI 테스트는 3배율 실제 포인터 슬라이더/초기화와 노출 보존을 확인한다.

| 근거 | 800×600 100% |
|---|---|
| 일반 보정 시작 위치·사진 경계 | [화면](../images/manual-lens/lens-800x600-1.png) |
| 렌즈 제목·왜곡·중심 | [스크롤 위](../images/manual-lens/scrolled/lens-800x600-1.png) |
| 렌즈 비네팅·그룹 초기화 | [스크롤 아래](../images/manual-lens/bottom/lens-800x600-1.png) |
| 정밀 입력 상단·고정 버튼 | [정밀 위](../images/manual-lens/lens-precision-800x600-1.png) |
| 정밀 입력 마지막 값 | [정밀 아래](../images/manual-lens/bottom/lens-precision-800x600-1.png) |

각 폴더의 같은 이름 `-1.5.png`/`-2.png`는 높은 배율, `1440x900-1.png`는 넓은 창이다.
최초 다시 캡처에서는 기존 파일을 덮어쓰지 않는 출력 보호로 실패했다(1.14초). 새 `scrolled/`,
`bottom/` 경로로 기록했고 이전 증거는 보존했다. Windows 폰트/D3D12/포인터 판정은
[별도 절차](../guides/manual-lens.md)와 오너 #36으로 남긴다.

## Linux 재현 명령

저장소 루트에서 필요한 범위만 실행한다. CI는 실행하지 않는다. 성능 검사는 다른 GPU 작업과
분리하며, 코퍼스와 캡처에는 로컬 RAW/한글 폰트가 필요하다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p photo-gpu --test develop lens_tests
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw --release lens_tests::lens_preview_performance -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw --release lens_tests::lens_corpus_restarts_replays_and_exports -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw --release render::export_gpu_tests::synthetic_lens_large_export_probe -- --exact --ignored --nocapture
```

캡처는 `PHOTO_UI_CAPTURE_WORKSPACE=lens` 또는 `lens-precision`, 새
`PHOTO_UI_CAPTURE_DIR`를 지정해 `screenshot_tests::capture_workspaces`를 명시 실행한다.
`PHOTO_UI_CAPTURE_SCROLL=1200`(일반 아래)/`160`(정밀 아래)는 실제 휠 입력을 재현한다.
시간 측정은 준비된 테스트 실행 파일을 직접 실행해 컴파일 비용과 분리했다.
