# 반복 사전 설정·정밀 숫자 검토 — Linux 개발 검증

2026-09-06 · [로드맵 10](../roadmaps/roadmap_10.md) ·
[ADR-0036](../adr/ADR-0036-사전-설정-반복-사용과-정밀-입력-검토.md) · [Windows O10](../guides/preset-repeat.md).
Linux GTX 1070/Vulkan·LibRaw 0.22.2 환경이다. Windows 실기 사용성은 별도로 남긴다.

## 기능 검사

- 기본 제공 정의/보정 계산은 09와 같다. 즐겨찾기/최근 사용은 사진의 최종 편집값과 분리한다.
  즐겨찾기 토글·최근 중복 제거/강도·6개 상한·정의 누락/revision 변경/명시적 정리를 검사했다.
- v1 설정에서 목록 누락→빈 상태→v2 저장, 정상 종료/재시작의 목록/강도 복원, 다른 카탈로그
  및 동시 실행 CAS 충돌, 손상/미지원/긴 목록 원문 보존을 검사했다.
- 단일 적용과 일부 성공 일괄만 최근에 기록한다. 후보 탐색/취소·전체 실패·worker 편집 오류는
  최근을 만들지 않으며 뒤따르는 보정 복사 batch에 출처를 누출하지 않는다.
- 실제 800×600 egui 포인터로 최근 37% 후보와 즐겨찾기 별표/탭을 선택했다. 강도는 복원하지만
  정본은 그대로이며 취소 후 기준으로 복귀한다.
- 6개×0/33/65/100% 묶음의 복사/검토 결과는 정확하다. 사진 ID·앱/포맷 버전·곡선 기반 불일치,
  알 수 없는 필드·과대 입력·비유한/범위 밖 숫자는 기존 입력을 모두 보존한다.
- 네 그룹은 32개 필드를 중복 없이 덮는다. 필터에 숨은 잘못된 값도 복사/반영을 막으며
  변경 목록에서 잘못된 입력을 숨기지 않는다. ‘반영’은 보기와 관계없이 전체 원자 편집이다.
- 실제 OS CopyText 출력→Paste 이벤트→검토 버튼→그룹 전환을 검사했다. 긴 JSON이 입력 영역을
  늘려 검토 버튼이 밀리던 실패는 내부 96px 스크롤로 해결했다. 검토 전후 사진은 변경되지 않는다.

사진 ID는 같은 카탈로그 작업 대상을 확인하는 키다. 원본 내용 해시·다른 카탈로그 복사본·다른
엔진 자동 이행·전체 Markdown 기록 불러오기를 검증/구현했다고 해석하지 않는다. 기존 09의
SHA-256 재현 기록과 CameraLook 기반/흑백 잔색 한계를 유지한다.

## 검사 범위와 실패

첫 studio 전체 실행은 필수 GPU 환경 변수를 빠뜨렸다. 기존 출력 제한 시간 실패와 GPU 동시
대기가 발생해 119.65초에서 중단했다. Vulkan 명시 단독 출력은 3.94초에 통과했다. 다음 studio
실행에서는 GPU 검사가 완료되고 새 Paste 버튼 검사만 실패했으며, 수정 후 관련 4개가 통과했다.
원인을 백엔드 초기화 문제로 단정하지 않고 [연구 과제 26](../research/research-agenda.md#26-반복-사전-설정과-정밀-숫자-검토-2026-09-06)에 재개 조건을 남겼다.

작업 공간 영속화·편집 UI·입력 검토를 연결하므로 두 구성의 전체 workspace와 clippy/fmt/wasm,
실제 RAW/최적화 반복/최소 창을 검증한다. GitHub Linux/Windows CI와 다른 CI/runner는 실행하지 않는다.
검사 원시 로그는 `target/task-timing/roadmap10/`에 두고 완료 수치/화면은 최종 검사 뒤 아래에 기록한다.

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
# 새 결과 폴더를 사용한다. 표본도 기존 파일을 덮지 않는다.
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o10-corpus-new" \
  cargo test -p studio --features libraw --release preset_gpu_tests:: -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=preset-recent \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o10-screens-new" \
  cargo test -p studio --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
cargo test -p studio --features libraw --release repeated_preferences_and_precision_probe -- --nocapture
```

`PHOTO_UI_CAPTURE_WORKSPACE`는 `presets`/`preset-recent`/`precision`을 선택할 수 있다.
최종 반복 비용은 준비된 실행 파일을 직접 실행해 컴파일 경과와 프로세스 RSS를 분리한다.
