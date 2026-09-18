# 로드맵82 — 기준/현재 보정 차이 Linux 검증

2026-09-18 · Linux · 구현 `2f3af2f`. [결정](../adr/ADR-0087-현상-기준의-읽기-전용-명세-차이.md),
[Windows 절차](../guides/adjustment-differences.md). Windows 오너64 실기는 별도 대기다.

## 범위

기준/현재 동일·변경 상태, 기본7/색상20/디테일6/구도·렌즈11개 스칼라와 별도 곡선
1항목, 그룹 필터/빈 결과/정확한 기준→현재 값과 변경 곡선점을 제공한다. f32 문자열은
왕복 가능한 정밀도를 유지하며 곡선은 RGB u16 원값이다. 비활성 효과 설정도 비교한다.

펼쳐진 검토의 높이는 최대150논리px, 값은 줄바꿈한다. 검토 열기·닫기·필터는 현재 편집,
저장, undo, GPU 세대를 바꾸지 않는다. 명령 검색은23개이며 차이 검토 명령은 기준이
있는 현상 상태에서만 활성이다. 기존 F6 비교 영역과 Tab/Space/Enter를 사용한다.

## 자동 검증 근거

- 공개44개 필드를 각각 하나씩 변경하여 누락/중복 없이1항목으로 식별하고 정확한 f32로
  다시 파싱된다. 극소 노출 변경도 반올림으로 숨기지 않는다.
- 곡선 없음→항등 곡선 활성·활성 곡선 내부 한 채널 변경·해제를 식별한다. 강도0의
  선명화 반경/문턱값, 비활성 노이즈 세부 및 렌즈 중심도 빠짐없이 비교한다.
- 480×600 논리 영역·100/150/200%에서 네 그룹/빈 결과/긴 곡선·정확한 노출 문자열,
  텍스트 가로 범위를 검사했다. 필터 포인터 선택→키보드 Space 재선택은 편집/표시를 보존한다.
- 명령 검색의 기준 없음 비활성/기준 있음 Enter 실행과 검색 입력 포커스 해제를 검사했다.
  기존 작업 영역·도구 포커스 복귀 회귀도 전체 검사에 포함한다.
- 검토 상태에서 저장은 현재 편집을 저장하며 전체 복원→undo가 기존 값을 보존한다.
  기준 비우기 뒤 검토 실행은 세대를 바꾸지 않는다. 기존 사진/카탈로그 격리,
  저장 실패/초안 잠금·비동기 최신 보기·출력 명세 회귀를 함께 실행한다.

## 실행 결과

로그: `target/task-timing/roadmap82/`. GPU 실행은
`PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`으로 조용한 건너뜀을 차단한다.
| 검사 | 결과 | 벽시계 |
|---|---|---:|
| `cargo test --workspace` | 758 통과 / 17 명시 ignored | 22.43초 |
| `cargo test --workspace --features libraw` | 833 통과 / 48 명시 ignored | 59.92초 |
| 기본/LibRaw `cargo clippy --workspace --all-targets -- -D warnings` | 각각 통과 | 3.76/4.21초 |
| `cargo fmt --all -- --check` | 통과 | 0.82초 |
| `cargo build -p photo-core --target wasm32-unknown-unknown` | 통과 | 0.12초 |
| LibRaw `snapshot -- --include-ignored --nocapture` | 기능/RAW16개 통과, 화면1개 설정 누락 실패 | 11.13초 / 하네스0.85초 |
| LibRaw `capture_snapshots -- --ignored --nocapture` | 설정 수정 후1개 통과, 12화면 | 91.31초 / 하네스91.09초 |

전체 검사 수는 각 하네스 passed 합계다. ignored 전체를 실행한 것으로 해석하지 않는다.
실제 RAW 검사에서 Sony α7 IV ARW/DJI DNG 각각6회 A/B의320×240 GPU 표시 픽셀이
참조와 정확히 일치했다. GTX1070/Vulkan Hardware를 확인했다.
`--include-ignored`가 화면 검사까지 포함했지만 첫 호출에 `PHOTO_UI_CAPTURE_DIR`가
없어서 화면1개만 실패했다. 통과한16개는 반복하지 않고 환경변수를 지정해 화면만 재실행하여 통과했다.
실행 예시는 다음과 같다(출력 경로는 저장소 루트에서 절대경로를 지정한다).

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw snapshot -- --include-ignored --skip capture_snapshots --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_DIR="$PWD/target/task-timing/roadmap82/screens" cargo test -p studio --features libraw capture_snapshots -- --ignored --nocapture
```

첫 UI 검사의 실패는 egui 최초 측정 프레임에서 도형을 찾은 것이므로3프레임 안정화 뒤
검사했다. 필터 포인터 클릭 후 Space 실패는 실제 포커스 부재였으며 클릭 시 명시 포커스를
요청하도록 수정했다. 이후 관련15개 검사를 통과했다. 실패 로그도 보존한다.

GPU 계산/저장 형식·원본 디코더·작업자 스케줄은 바꾸지 않았다. 성능/배포 판정이 아니므로
release/60MP/5만 행/장시간 RSS 벤치는 반복하지 않는다. CI 실행 없음.
Windows 창·DPI 전환·Dx12 입력 지연·스크린리더 인증과 외부 색 정확도 판정은 포함하지 않는다.


## 화면

실제 제품 패널·한글 폰트·DJI 프리뷰를800×600/1440×900 ×100/150/200% ×A/B의
12개 Vulkan 오프스크린 화면으로 기록했다. 대표3개를 확인·보존한다. 작은 창에서는
차이 내용이150논리px 안에서 스크롤되며 현재 보정 패널과 사진이 함께 남는다.
사진 위 A/B 표시는 선택한 보기이며 차이와 오른쪽 숫자는 현재 보정 기준이다.
하네스는 히스토그램 작업자를 실행하지 않아 해당 영역은 갱신 중으로 표시한다.

![최소 창 현재 차이](../images/adjustment-differences/snapshot-B-800x600-1.png)
![최소 창 기준 보기와 현재 차이](../images/adjustment-differences/snapshot-A-800x600-1.png)
![일반 창 차이 검토](../images/adjustment-differences/snapshot-B-1440x900-1.png)
