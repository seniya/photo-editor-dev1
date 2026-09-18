# 로드맵81 — 현상 기준과 A/B Linux 검증

2026-09-18 · 구현 커밋 `af35edc` · Linux · NVIDIA GTX1070/Vulkan Hardware,
드라이버535.309.01. [결정](../adr/ADR-0086-현상-세션-기준과-명시적-복원.md),
[Windows 안내](../guides/adjustment-snapshots.md). Windows 실기는 오너63 대기다.

## 기능과 경계

세션 기준 한 개의 캡처/교체/비우기, A/B 표시와 준비 중 상태, 기준→현재의 명시 복원,
undo/redo, B 키·명령 검색 네 항목(전체22개)·F6을 제공한다. 캡처는 현재 편집을 읽으며
임시 사전 설정/정밀/재현 초안과 동시 실행하지 않는다. 수동 편집은 현재 보기로 돌아간다.
저장/출력은 현재 명세를 사용하고 기준 복원은 선별을 바꾸지 않는다. 사진 열기·카탈로그
복원·일괄 재연결에서 기준을 비운다. 오류는 현재 보기로 복귀한다.

기준과 비교 진입 현재 명세 및 ID의 논리 보관 크기는4KiB 이하를 테스트한다. RAW/픽셀/
추가 전체 해상도 GPU 버퍼를 보관하지 않는다. 같은 프로세스/엔진/원본 열기 수명에 한정하며
재시작 복원·다중 기준·외부 파일 실시간 감시·전체 RSS 상한은 제공하지 않는다.

## 실행 결과

로그는 `target/task-timing/roadmap81/`에 있다. GPU 검사는
`PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`으로 건너뜀을 차단했다.

| 검사 | 결과 | 벽시계 |
|---|---|---:|
| `cargo test --workspace` | 752 통과 / 17 명시 ignored | 21.86초 |
| `cargo test --workspace --features libraw` | 827 통과 / 48 명시 ignored | 65.58초 |
| 기본/LibRaw `cargo clippy --workspace --all-targets -- -D warnings` | 각각 통과 | 2.90/4.88초 |
| `cargo fmt --all -- --check` | 통과 | 0.83초 |
| `cargo build -p photo-core --target wasm32-unknown-unknown` | 통과 | 0.12초 |
| LibRaw `snapshot -- --include-ignored --nocapture` | 10 통과, 실제 RAW2종 포함 | 5.72초 / 하네스0.97초 |
| LibRaw `capture_snapshots -- --ignored --nocapture` | 1 통과, 12개 화면 | 127.31초 / 하네스124.27초 |

전체 검사 수는 각 하네스의 passed 합계다. ignored 전체를 실행한 것으로 해석하지 않는다.
실제 RAW 검사 뒤 F6/재연결 처리와 화면 하네스까지 전체 두 구성 검사에 포함했다.
전체 검사 뒤 제품 코드는 바꾸지 않았다. 성능 판정·배포 빌드·새 RAW 엔진 구현이 아니므로
release/60MP/5만 행/장시간 RSS 벤치는 반복하지 않았다. CI도 실행하지 않았다.

## 회귀 근거

- A 보기 중 DB 저장과 일괄 출력 명세가 현재 편집을 유지한다. 저장 충돌은 현재 편집과
  기준을 보존하고 현재 보기로 돌아간다. 복원은 undo/redo 가능하고 선별을 보존한다.
- 수동 편집 복귀, 초안/잠금 거절, 다른 사진 ID·재열기/카탈로그 복원 격리를 검사했다.
- 실제 작업자에서 A 제출 직후 B 전환, 완료 후 A 재요청을 수행해 마지막 공개 명세와
  저장 명세를 확인했다. 표시와 히스토그램은 기존 세대/명세 경로를 공유한다.
- Sony α7 IV ARW/DJI DNG에서 각각6회 A/B를 현상하고 실제 표시 blit의320×240 RGBA를
  readback했다. A/B는 서로 다르며 각 참조 화면과 모든 왕복 픽셀이 정확히 일치했다.
- 480×600 논리 영역·100/150/200%에서 실제 기준 복원 버튼 위치·클릭과 준비 중 상태,
  B 새 입력/잠금/모달/반복 보호, 명령 검색/가용성, 기존 포커스 회귀를 검사했다.

## 화면

실제 제품 패널·한글 폰트·테마와 DJI 프리뷰를 Vulkan 오프스크린으로 캡처했다.
800×600/1440×900 ×100/150/200% ×A/B =12장이다. 아래 대표3장을 저장한다.
A 화면에서도 오른쪽 노출0.75는 현재 보정이며 저장/출력 대상임을 비교 행에서 안내한다.
캡처 하네스는 히스토그램 작업자를 실행하지 않아 히스토그램 영역은 갱신 중 표기다.
Windows 실제 창·DPI 전환·Dx12 입력 지연·스크린리더 인증은 확인하지 않았다.

![현재 B 최소 창](../images/adjustment-snapshots/snapshot-B-800x600-1.png)
![기준 A 최소 창](../images/adjustment-snapshots/snapshot-A-800x600-1.png)
![기준 A 일반 창](../images/adjustment-snapshots/snapshot-A-1440x900-1.png)
