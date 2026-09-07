# 일괄 사전 설정 검토·결과 검증

2026-09-07 · [로드맵 18](../roadmaps/roadmap_18.md) · 개발 Linux/Vulkan.
18-A~E 개발·Linux 검증 완료. Windows O18·파일 교체·실제 입력/색·D3D12 판정은 재개 대기다.

## 구현 계약

[ADR-0044](../adr/ADR-0044-일괄-사전-설정-검토와-결과-확인.md)에 따라 현재 페이지 체크 ID와
정의/강도를 고정하고 worker에서 최신 DB 보정을 읽어 사진별 변경 그룹/숫자를 검토한다.
현재 미저장 보정/선별은 대상일 때만 기준에 포함한다. 준비/취소는 저장하지 않으며
‘검토한 사진에 적용’만 고정 스냅숏을 저장한다. 요청 세대·페이지/선택·현재 사진/입력·정의를 검사한다.

기존 사진별 revision/부분 성공 커밋과 undo를 유지하고 실패에 사진 ID/경로·이유를 붙인다.
실패 재검토는 실패 ID만 최신 기준으로 읽고 다시 확정받는다. 성공은 DB 저장이며 XMP 동기화는
별도다. 정의/이동/workspace·DB/PED/XMP 형식과 GPU 수학은 바꾸지 않았다.

## 검사 범위와 결과

새 테스트 9개가 다음을 확인한다.

- 검토/취소의 DB·현재 미저장 보정/선별·체크·최근 기록 불변, 확정과 성공분 undo의 기준 복원.
- 부분 충돌의 성공/실패 ID·이유, 실패 최신 기준 재검토의 읽기 전용 동작, 성공 사진 재적용 방지,
  재시도 뒤 undo와 후속 편집 충돌 보호.
- 현재 사진 대상 제외 시 미저장 보존, 선택/현재 입력 드리프트 거부와 명시적 재검토.
- 준비 취소/다른 세대 응답의 검토 재열기·다른 작업 busy 해제 방지와 배경 액션 보호.
- 전체 실패·정의 삭제/변경·큐 부재에서 성공 기록 배제·검토 유지.
- 빈/중복/100개 초과 ID·오래된 미저장 기준 거부와 0% 항등 값.
- 800×600 100/150/200%에서 100개의 긴 대상/오류 목록과 고정 확정/취소·재검토/undo 포인터.
- 실제 DJI RAW 3복사본 중 2선택의 검토/확정·DB 재개/XMP/GPU·원본/제외 사진 보존.
- UI 목록이 늦어도 worker가 이미 읽은 사용자 정의 삭제를 확정 직전에 거부하고 사진별 실패 보고.

기존 기본/사용자 일괄 테스트는 새 검토/확정 액션을 거치도록 바꿨다. 기존 저장/읽기 전용·복원·
XMP/원본 확인·보정 복사/undo·기본/사용자 최근 사용·실제 RAW/GPU 회귀도 전체 workspace에서 확인했다.

| 검증 | 결과 | 명령 벽시계 |
|---|---|---:|
| 기존 일괄 관련 범위 | 8 통과 | 4.35초 |
| 새 저장/충돌 관련 범위 | 14 통과 | 2.83초 |
| 관련 LibRaw/GPU/화면 | 16 통과 | 5.85초 |
| workspace LibRaw | 499 통과·명시 표본 7 제외 | 45.77초 |
| workspace 기본 | 435 통과·명시 표본 1 제외 | 9.78초 |
| clippy LibRaw / 기본 | 통과 | 1.99 / 1.76초 |
| fmt / core wasm32 | 통과 | 0.43 / 0.13초 |
| 최초 release 앱 / 테스트 하네스 | 통과 | 26.74 / 39.53초 |
| 되돌리기 안내 수정 후 관련 check / fmt | 통과 | 1.27 / 0.43초 |
| 최종 release 앱 / 테스트 하네스 | 통과 | 26.68 / 39.59초 |
| 최종 release 실제 RAW 일괄 검사 | 통과 | 0.52초 |
| 최종 release 화면 3종×4크기/배율 | 12개 캡처 | 1.96 / 1.96 / 2.04초 |

첫 컴파일은 `match`의 논리 AND 결합 괄호 누락으로 실패(1.57초)했다. 수정 후 기존 8개를 통과했다.
새 검사 실행의 unused import 경고는 정적 검사 전에 제거했다. 관련 clippy도 1.93초에 통과했다.
최종 문구 검토에서 되돌리기 실패 안내를 후속 편집 보존/현재 값 확인으로 구분했다. 문구만 바뀌었으므로
관련 check/fmt와 최신 release 산출물을 갱신했고 통과한 전체 테스트/clippy는 반복하지 않았다.
CI/대체 runner는 실행하지 않았다.

## 실제 RAW와 자원 범위

실제 DJI 원본을 등록한 3복사본에서 비연속 두 장을 선택했다. 현재 사진의 미저장 노출을 포함해
검토·확정하고, XMP 동기화와 다시 연 DB의 명세가 검토 결과와 일치함을 확인했다. 재개 명세의
Vulkan RGBA는 같은 RAW에 공개 기본 제공 수학을 직접 적용한 결과와 같았다. 제외 사진의
revision과 세 RAW 복사본의 원본 바이트를 보존했다.

준비된 release 하네스 단독 실행은 **0.52초·최대 RSS 390668KiB(381.51MiB)**다. RAW 복사/읽기·
DB/worker 준비·XMP 대기·GPU 초기화/추가 렌더를 포함한 테스트 비용이다. 사용자 완주 시간이나
일괄 저장 단독 지연·상주 RAM 상한·Windows 입력 지연이 아니다. VRAM 피크는 새로 측정하지 않았다.
이번 변경은 GPU 수학/정의 값의 변경이 없어 17의 234조합 release 코퍼스·이전 PNG 전체 비교는
반복하지 않았다. 전체 workspace의 기존 실제 RAW/GPU 검사와 위 새 실제 저장 경로를 확인했다.

## 화면

실제 egui 한글 폰트·DJI 사진·Vulkan 오프스크린으로 1440×900 100%, 800×600 100/150/200%를
캡처했다. 배경과 사진 대상/성공·충돌 결과는 화면 구성 fixture이며 실제 저장 결과는 위 worker
테스트로 별도 검증했다. 고정 확정/취소·결과 버튼과 사진별 정보가 작은 창에서도 보인다.

| 화면 | 800×600 100% | 800×600 200% |
|---|---|---|
| 기본 제공 검토 | [화면](../images/batch-preset-review/batch-review-800x600-1.png) | [화면](../images/batch-preset-review/batch-review-800x600-2.png) |
| 사용자·미저장 기준 검토 | [화면](../images/batch-preset-review/batch-user-review-800x600-1.png) | [화면](../images/batch-preset-review/batch-user-review-800x600-2.png) |
| 부분 실패·다음 행동 | [화면](../images/batch-preset-review/batch-result-800x600-1.png) | [화면](../images/batch-preset-review/batch-result-800x600-2.png) |

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --release --features libraw \
  batch_review::tests::actual_raw_batch_review_restart_xmp_gpu -- --exact --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=batch-result \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o18-screens-new" \
  cargo test -p studio --release --features libraw screenshot_tests::capture_workspaces -- --exact --ignored --nocapture
```

실측은 준비된 release 테스트 실행 파일을 직접 호출했다. 로그는 `target/task-timing/roadmap18/`.
[Windows 절차](../guides/batch-preset-review.md)는 오너 재개용이며 기존 색/카메라/법률/출시 판정은 유지한다.
