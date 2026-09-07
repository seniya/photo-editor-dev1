# 사용자 사전 설정 탐색·반복 검증

2026-09-07 · [로드맵 17](../roadmaps/roadmap_17.md) · 개발 Linux/Vulkan.
17-A~E 개발·Linux 검증 완료. Windows O17·파일 교체·실제 사용성/D3D12는 재개 대기다.

## 구현과 계약

[ADR-0043](../adr/ADR-0043-사용자-사전-설정-탐색과-사용-이력.md)에 따라 전체/즐겨찾기/최근
탭에서 이름·포함 그룹을 찾고, 사용자 ID/revision별 즐겨찾기 64개·최근 12개/강도를 기록한다.
정상 종료의 편집 저장 뒤 workspace v3로 저장하며 v1/v2도 읽는다. 정의 v1/이동 v1과 DB/XMP/GPU
수학은 유지한다. 정의 이름 변경/삭제는 과거 참조를 자동 치환하지 않고 사용 불가 안내로 남긴다.
단일 적용은 메모리 편집 확정, 일괄은 한 장 이상 저장 성공 때 기록한다. 취소/실패/정밀 검토와 구분한다.

## 확인한 범위

- 새 테스트 4개: 64개 이름/그룹·최근 순서/상한·삭제/갱신·새 ID 분리; v1/v2→v3·재시작·카탈로그
  분리·동시 작성·손상 원문 보존; 전체 실패/worker 오류/빈 대상/오래된 정의의 기록 누출 방지;
  800×600 세 배율의 빈 결과 해제·최근 37% 선택·별표·즐겨찾기 포인터.
- 기존 테스트 확장: 단일 취소·적용/undo·정밀 검토/삭제 후 독립 편집, 실제 worker의 일괄 부분
  revision 충돌/성공분 undo, 정상 종료/재개 이력, DB 복원 시 출발 카탈로그 이력 초기화.
- 기존 workspace/정의 저장의 크기 제한·읽기 전용·남은 잠금·외부 변경·중단 원문 보존 및
  이동 원자 추가/취소/충돌 회귀를 함께 실행했다. 사용 이력 때문에 원본·사진 명세·이동 파일은 바꾸지 않는다.

| 검증 | 결과 | 명령 벽시계 |
|---|---|---:|
| 최초 사용자 관련 범위 | 13 통과 | 4.40초 |
| workspace LibRaw | 489 통과·작은 창 1 실패·명시 표본 7 제외 | 44.56초 |
| 작은 창 최종 수정 후 관련 LibRaw | 21 통과 → 합산 일반 범위 490 통과 | 2.42초 |
| workspace 기본 | 427 통과·명시 표본 1 제외 | 8.97초 |
| 수정한 카탈로그 복원 이력 LibRaw | 1 통과 | 1.69초 |
| 남은 LibRaw doc-test | 성공·테스트 0개 | 0.31초 |
| clippy LibRaw / 기본 | 통과 | 1.97 / 1.74초 |
| fmt / core wasm32 | 통과 | 0.42 / 0.12초 |
| release 앱 / 테스트 하네스 빌드 | 통과 | 26.32 / 38.09초 |
| release 실제 RAW 재개/검색/GPU | 13종×6정의×3강도 동일 | 42.80초 |
| release 화면 3종×4크기/배율 | 12개 캡처 | 2.66 / 2.67 / 2.68초 |

선택 이름을 위한 고정 행 추가가 기본 제공 마지막 후보를 잘라 첫 통합 검사에서 실패했다.
사용자 선택 때만 행을 추가한 첫 수정도 선택 직후 프레임의 하단 적용 버튼을 잘라 21개 중 1개가
실패했다(5.01초). 기존 비교 행에 후보 이름을 잘라 표시하고 hover로 전체 이름을 제공해 고정 높이를
유지했다. 두 회귀를 포함한 관련 21개를 다시 통과했으며 통과한 전체 LibRaw를 반복하지 않았다.
화면 fixture의 최근 37%와 표시 GPU 강도를 맞춘 뒤 해당 studio clippy(2.27초)와 fmt도 확인했다.

## 실제 RAW·비용·화면

DJI·Sony 오너 ARW·Apple·Canon 2종·Fuji·Hasselblad·Leica·Nikon lossless·OM·Panasonic·Sigma·
Sony A1의 13종에 6개 정의를 저장·다른 카탈로그로 이동했다. 각 강도 0/37/100%의 사용자 이력을
workspace v3에 기록·재개한 뒤 이름/명암 그룹·최근 탭으로 선택해 기존 공개 수동 적용과 GPU RGBA를
대조했다. **234조합 모두 일치**했다. 기존 공개 정밀 입력·DB/XMP/별도 원본 확인 재현과 PNG 쌍
동일성도 같은 하네스에서 확인했다. Nikon HE는 기존 디코더 거부이며 지원을 확대한 것은 아니다.
이전 실행의 PNG 파일 전체와 새 실행 파일 간 비교는 이번 범위에 포함하지 않았다.

전체 release 하네스 **42.80초·최대 RSS 606964KiB(592.74MiB)**는 원본 해시·디코딩·추가 GPU
비교/PNG·정의 이동·사용 이력 파일 작업을 포함한다. 검색 단독 지연·앱 상주 RAM 상한·실제 창
입력 지연이 아니다. 이번에는 VRAM 피크·Windows 반응성을 새로 측정하지 않았다.

실제 egui 한글 폰트·DJI 사진·Vulkan 오프스크린을 1440×900 100%, 800×600 100/150/200%로
캡처했다. 하단 12장/체크 2장은 레이아웃 fixture다. 최근 선택 37%와 빈 검색에도 남는 후보 이름·
고정 적용 도구를 확인했다. 빈 결과에서 후보를 유지하는 것은 검색 해제·사진 확정을 분리한 계약이다.

| 화면 | 800×600 100% | 800×600 200% |
|---|---|---|
| 전체/즐겨찾기 표시 | [화면](../images/user-preset-repeat/preset-user-800x600-1.png) | [화면](../images/user-preset-repeat/preset-user-800x600-2.png) |
| 최근 37% 선택 | [화면](../images/user-preset-repeat/preset-user-recent-800x600-1.png) | [화면](../images/user-preset-repeat/preset-user-recent-800x600-2.png) |
| 빈 검색·해제·후보 유지 | [화면](../images/user-preset-repeat/preset-user-empty-800x600-1.png) | [화면](../images/user-preset-repeat/preset-user-empty-800x600-2.png) |

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o17-corpus-new" \
  cargo test -p studio --release --features libraw \
  preset_gpu_tests::real_corpus_manual_replay_and_repeat_probe -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=preset-user-recent \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o17-screens-new" \
  cargo test -p studio --release --features libraw screenshot_tests::capture_workspaces -- --exact --ignored --nocapture
```

계측은 준비된 release 테스트 실행 파일을 직접 호출했다. 로그는 `target/task-timing/roadmap17/`.
CI/대체 runner는 실행하지 않았다. [Windows 절차](../guides/user-preset-repeat.md)는 오너 재개용이다.
