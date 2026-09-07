# 보정 복사 일괄 검토·최근 결과 검증

2026-09-07 · [로드맵 19](../roadmaps/roadmap_19.md) · 개발 Linux/Vulkan.
19-A~E 개발·Linux 검증 완료. Windows O19·D3D12 실제 표시/입력·파일 경합 판정은 재개 대기다.

## 구현 계약

[ADR-0045](../adr/ADR-0045-보정-복사-일괄-검토와-최근-결과-수명.md)에 따라 복사 원본의
정확한 명세·이름과 WB/노출·톤/HSL/구도 그룹을 고정한다. 현재 페이지 체크 사진을 worker의
최신 DB 기준으로 읽되 대상인 현재 사진의 미저장 보정·선별은 검토 기준에만 포함한다.
검토/취소는 저장하지 않으며 명시적 확정만 기존 사진별 revision/부분 성공 저장을 실행한다.

결과는 앱 실행 중 가장 최근 완료분을 보존한다. 닫아도 ‘최근 일괄 결과…’로 다시 열어 출처·
성공/실패·현재 undo 후보를 확인한다. 클립보드/그룹 변경은 오래된 검토와 실패 재검토를 막고,
후속 편집/다른 저장은 undo 때 충돌 결과로 남긴다. DB/PED/XMP/workspace·정의/이동 형식과 GPU
수학은 바꾸지 않았다.

## 검사 범위와 결과

새 기본 테스트 4개와 실제 RAW 테스트 1개가 다음을 확인한다.

- WB·노출/톤·HSL·구도의 선택 그룹과 정확한 값, 제외 그룹·대상 곡선/선별 보존.
- 대상 현재 사진의 미저장 기준, 취소 전 DB 불변, 명시적 확정과 성공분 undo 생성.
- 클립보드 값/이름·그룹 변경의 확정/재검토 거부와 사진 불변.
- 부분 실패 ID만 최신 기준으로 다시 읽고 성공 사진은 반복 적용하지 않음.
- 결과 닫기/재열기·복사 출처·undo 후보, 후속 현재 편집 저장 뒤 충돌/값 보존.
- 800×600 100/150/200%의 100개 긴 목록·고정 버튼 포인터, Tab 포커스와 Esc 닫기.
- 실제 DJI RAW 3복사본 중 2선택의 검토/확정·DB 재개/XMP/GPU 픽셀 일치·원본 보존.

| 검증 | 결과 | 명령 벽시계 |
|---|---|---:|
| workspace 기본 | 439 통과·명시 표본 1 제외 | 9.75초 |
| workspace LibRaw/Vulkan | 504 통과·명시 표본 7 제외 | 45.56초 |
| 구조 보완 후 관련 검토/UI | 12 + 1 통과 | 0.77 / 0.20초 |
| clippy LibRaw / 기본 | 통과 | 1.95 / 1.69초 |
| fmt / core wasm32 | 통과 | 0.42 / 0.32초 |
| release 앱 / 테스트 하네스 | 통과 | 28.17 / 39.51초 |
| release 실제 RAW 보정 복사 | 통과 | 0.74초 |
| release 화면 2종×4크기/배율 | 8개 캡처 | 2.31 / 2.29초 |

전체 검사 뒤 clippy가 복사 원본을 직접 담은 enum 크기와 8인자 UI 함수를 거부했다.
명세를 `Box`로 간접화하고 표시 상태를 `BarContext`로 묶은 뒤 두 clippy와 영향받는 13개,
release 실제 RAW를 다시 확인했다. 동작/저장 수학은 바뀌지 않아 전체 검사는 반복하지 않았다.
초기 관련 테스트의 곡선 fixture 한 점이 단조 조건을 어겨 실패했고 유효한 값으로 고친 뒤 통과했다.
CI/대체 runner는 실행하지 않았다.

## 실제 RAW와 자원 범위

고정 구현 커밋 `0c2d87b77a65`의 `studio 0.0.0 (0c2d87b77a65; linux-x86_64; libraw=true)`를
사용했다. 실제 DJI DNG를 복사한 세 파일 중 비연속 두 장에 WB·톤·HSL·구도를 검토/확정했다.
다시 연 DB와 XMP 명세가 검토 값과 같고, Vulkan RGBA가 같은 그룹 수학의 수동 결과와 같았다.
세 RAW 원본 바이트를 보존했다.

release 하네스는 **0.74초·최대 RSS 390396KiB(381.25MiB)**였다. RAW 복사/읽기, DB/worker,
XMP 대기, GPU 초기화/추가 렌더를 포함한 검사 비용이며 사용자 완주 시간·일괄 저장 단독 지연·
상주 RAM/VRAM 상한·Windows 입력 지연이 아니다. GPU 수학이 그대로여서 17의 234조합 코퍼스와
이전 PNG 전체 비교는 반복하지 않았다.

## 화면

실제 egui 한글 폰트·DJI 사진·Vulkan 오프스크린으로 1440×900 100%, 800×600 100/150/200%를
캡처하고 1440×900과 800×600 200%를 직접 확인했다. 배경 사진과 부분 실패는 화면 fixture이며
실제 저장/충돌은 위 worker 테스트와 구분한다.

| 화면 | 800×600 100% | 800×600 200% |
|---|---|---|
| 복사 그룹·구도 검토 | [화면](../images/batch-copy-review/batch-copy-review-800x600-1.png) | [화면](../images/batch-copy-review/batch-copy-review-800x600-2.png) |
| 최근 부분 실패·undo 후보 | [화면](../images/batch-copy-review/batch-result-800x600-1.png) | [화면](../images/batch-copy-review/batch-result-800x600-2.png) |

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --release --features libraw \
  batch_review::tests::actual_raw_clipboard_review_restart_xmp_gpu -- --exact --nocapture
```

원시 로그는 `target/task-timing/roadmap19/`에 있다. [Windows 절차](../guides/batch-copy-review.md)는
오너 재개용이며 기존 색/카메라/법률/출시 판정은 유지한다.
