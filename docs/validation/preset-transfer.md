# 사용자 사전 설정 이동·백업 검증

2026-09-07 · [로드맵 16](../roadmaps/roadmap_16.md) · 개발 Linux/Vulkan.
16-A~E 개발·Linux 검증 완료. Windows O16·네이티브 파일 대화상자·D3D12 판정은 재개 대기다.

## 구현 계약

[ADR-0042](../adr/ADR-0042-사용자-사전-설정-이동과-원자-가져오기.md)의 별도 JSON v1에
정의 v1/의미 엔진 버전·이름·명암/WB/HSL 그룹·정밀 목표값만 담는다. ID/revision·카탈로그
경로·사진·곡선/구도/선별/출력은 제외한다. 내부 v1 파일과 DB는 이행하지 않는다.

1~64개/64KiB·일반 파일을 제한 읽기하고 전체 필드/값을 검증한다. 내보내기는 선택 스냅숏을
임시 sync/새 파일 공개로 보관하며 기존 파일을 덮지 않는다. 가져오기는 대상/선택 항목의 이름
중복을 사용자가 수정/제외한 뒤 새 ID로 원자 추가한다. 기존 Store의 잠금/바이트 대조/교체를
공유하며 성공 뒤 목록을 갱신한다. 사진에 자동 적용하거나 원문을 수정하지 않는다.

## 검사 범위와 결과

새 관련 검사 7개는 다음을 확인한다.

- 다른 카탈로그 이동/새 ID/revision 1·정밀 값·재시작·출발/목적 DB와 원문 보존.
- 중복 이름 수정/선택 해제·선택 항목끼리 충돌·전체 해제 거부·검토 취소의 사진 불변.
- 잘못된 형식/엔진/정의 버전·누락/추가 필드·배열/값/이름·UTF-8/손상·64KiB/64개 상한.
- 마지막 항목의 NaN/중복 오류·외부 변경/오래된 작성자·남은 잠금에서 부분 추가 방지.
- 기존 목적지와 공개 직전 생성 경합·두 취소 시점에서 원문 보존/임시 파일 정리.
- 실제 worker 읽기/검토/추가/내보내기·실패 후 검토 유지·미저장/DB 사진 보정 불변.
- 800×600 논리 창의 100/150/200% 포인터 실행/취소·충돌 버튼 비활성.

기존 사용자 정의의 손상/미래 버전/다른 카탈로그/읽기 전용/잠금·저장 재개·곡선/구도 보존·
단일/일괄 적용/undo도 통합 실행 범위에 포함했다.

| 검증 | 결과 | 명령 벽시계 |
|---|---|---:|
| 새 관련 테스트 | 7 통과 | 최종 관련 실행 2.07초 |
| workspace LibRaw | 전체 실행 485 통과·작은 창 1 실패·명시 표본 7 제외 | 44.62초 |
| 작은 창 수정 후 LibRaw 재검증 | 실패 항목 1 통과 → 합산 범위 486 통과 | 5.03초 |
| 남은 LibRaw doc-test | 4개 크레이트, 테스트 0개·성공 | 1.05초 |
| workspace 기본 | 423 통과·명시 표본 1 제외 | 9.06초 |
| clippy LibRaw / 기본 | 통과 | 1.89 / 1.70초 |
| fmt / core wasm32 | 통과 | 0.40 / 0.09초 |
| release 앱 / 테스트 하네스 빌드 | 통과 | 25.49 / 36.40초 |
| release 실제 RAW 코퍼스 | 13종×6정의×3강도 이동/GPU 동일 | 42.06초 |
| release 화면 3종×4크기/배율 | 12개 캡처 | 2.61 / 2.60 / 2.70초 |

처음 두 빌드는 새 Task에 Action이 요구하는 Clone/Debug가 없어 실패(1.81/1.48초)했다.
전체 LibRaw에서는 추가 버튼 행으로 기존 사용자 후보가 잘리는 회귀를 발견했다. 저장/다시 읽기를
한 줄로 묶고 관련 검사로 수정 확인했다. 이후 전체 LibRaw를 반복하지 않고 기본 전체·남은
LibRaw doc-test와 정적/release/실제 GPU 검사를 완료했다. CI/대체 runner는 실행하지 않았다.

## 실제 RAW 및 자원 표본

기존 DJI·Sony 오너 ARW·Apple·Canon 2종·Fuji·Hasselblad·Leica·Nikon lossless·OM·Panasonic·
Sigma·Sony A1의 13종에 6개 정의를 저장했다. 이동 JSON을 읽어 다른 카탈로그에 추가하고
재시작한 정의의 강도 0/37/100% 결과가 기존 적용 명세/GPU RGBA와 같았다(234조합).
동일 하네스의 공개 수동 숫자/v2 묶음·XMP·별도 카탈로그 원본 확인 재현·곡선/구도 검사도 유지했다.
기존 로드맵15 코퍼스와 공통 PNG **36개가 바이트 단위로 같았다**. Nikon HE는 기존 디코더 거부다.

release 전체 하네스는 **42.06초·최대 RSS 606944KiB(592.72MiB)**다. 디코딩·원본 해시·
재현/비교용 추가 GPU 렌더·PNG/정의 파일 작업을 포함한 검사 비용이며 앱 상주 RAM 상한·
정의 이동 단독 비용·전체 창 지연을 뜻하지 않는다. 이번에는 VRAM 피크나 Windows 응답성을
새로 측정하지 않았다. 원본/기존 파일 보존을 확인했으며 OS/장치 전원 장애 보증은 확대하지 않는다.

## 화면

실제 egui 한글 폰트·DJI 사진·Vulkan 오프스크린이다. 하단 12장/체크 2장은 레이아웃 fixture다.
각 화면을 1440×900 100%, 800×600 100/150/200%로 남겼다. 작은 창 가져오기에서 이름 충돌·
실행 비활성·취소, 내보내기에서 선택/검토·새 파일 버튼을 확인했다. 긴 숫자는 접이식 스크롤로 연다.

| 화면 | 800×600 100% | 800×600 200% |
|---|---|---|
| 내보내기 검토 | [화면](../images/preset-transfer/preset-transfer/preset-transfer-800x600-1.png) | [화면](../images/preset-transfer/preset-transfer/preset-transfer-800x600-2.png) |
| 가져오기 이름 충돌 | [화면](../images/preset-transfer/preset-transfer-import/preset-transfer-import-800x600-1.png) | [화면](../images/preset-transfer/preset-transfer-import/preset-transfer-import-800x600-2.png) |
| 사용자 목록 | [화면](../images/preset-transfer/preset-user/preset-user-800x600-1.png) | [화면](../images/preset-transfer/preset-user/preset-user-800x600-2.png) |

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o16-corpus-new" \
  cargo test -p studio --release --features libraw \
  preset_gpu_tests::real_corpus_manual_replay_and_repeat_probe -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=preset-transfer-import \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o16-screens-new" \
  cargo test -p studio --release --features libraw screenshot_tests::capture_workspaces -- --exact --ignored --nocapture
```

실측은 준비된 release 테스트 실행 파일을 직접 호출했다. 원시 로그는 `target/task-timing/roadmap16/`.
Windows 절차는 [O16 안내](../guides/preset-transfer.md)에 있고 기존 색/카메라/법률/출시 판정은 유지한다.
