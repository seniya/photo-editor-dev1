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
검사 원시 로그는 `target/task-timing/roadmap10/`에 두고 완료 수치/화면을 아래에 기록한다.

## 통합 결과와 화면

| 검사 | 결과 / 명령 경과 |
|---|---|
| 전체 workspace LibRaw | 452 통과·7 명시적 표본 제외, 45.63초 |
| 전체 workspace 기본 | 390 통과·1 명시적 표본 제외, 8.86초 |
| 새 정밀 입력/실제 Paste 관련 | 4 통과, 2.42초 |
| 작은 창 강도/비교 고정 후 사전 설정 | 관련 9 통과, 2.41초 |
| clippy 두 구성 / fmt / core wasm | 통과. 마지막 UI 배치 변경도 관련 검사와 clippy로 확인; wasm 0.12초 |
| release 앱 / 표본 하네스 빌드 | 22.81초 / 30.38초 통과 |

전체 검사 뒤 강도/비교의 화면 배치만 바꿨으므로 전체 검사를 반복하지 않았다. 9개 관련 검사에
버튼 글자뿐 아니라 강도/비교의 clip 경계도 포함했다. 이후 제품 코드는 `9ef093c`로 고정했다.
초기 clippy의 조건문/contains 제안은 동등한 표현으로 반영했다.

실제 egui/Vulkan 캡처다. ‘전체’에서 강도가 스크롤 경계에 걸리는 것을 보고 후보 목록만
스크롤하도록 보완했다. 후보가 많은 경우에도 강도·전후 비교·적용/취소/일괄 버튼이 표시된다.
정밀 숫자는 입력 전 기준과 `0.097500004` 같은 실제 값을 보여준다. Windows 창/present/DPI 판정을
대체하지 않는다. 화면은 DJI 코퍼스이며 개인 오너 사진은 커밋하지 않았다.

| 논리 크기·배율 | 전체/즐겨찾기 별표 | 최근 적용 | 정밀 차이 |
|---|---|---|---|
| 1440×900·1 | [화면](../images/preset-repeat/presets-1440x900-1.png) | [화면](../images/preset-repeat/preset-recent-1440x900-1.png) | [화면](../images/preset-repeat/precision-1440x900-1.png) |
| 800×600·1 | [화면](../images/preset-repeat/presets-800x600-1.png) | [화면](../images/preset-repeat/preset-recent-800x600-1.png) | [화면](../images/preset-repeat/precision-800x600-1.png) |
| 800×600·1.5 | [화면](../images/preset-repeat/presets-800x600-1.5.png) | [화면](../images/preset-repeat/preset-recent-800x600-1.5.png) | [화면](../images/preset-repeat/precision-800x600-1.5.png) |
| 800×600·2 | [화면](../images/preset-repeat/presets-800x600-2.png) | [화면](../images/preset-repeat/preset-recent-800x600-2.png) | [화면](../images/preset-repeat/precision-800x600-2.png) |

## 실제 사진과 반복 범위

09와 같은 DJI 항공 풍경·Sony 오너 실내 인물/간판은 설계 확인 표본, 나머지 11종은 평가 표본이다.
카메라/장면·암부/밝은 영역의 관측과 균형 표본 공백은 [09 표](presets.md#보유-실제-사진과-품질-범위)를
따른다. 새 후보·셰이더·색 계산을 추가하지 않았으므로 기존 선호/화질 판정을 갱신하지 않는다.

실제 RAW 검사는 32개 숫자의 수동 왕복 뒤 새 숫자 묶음 복사/검토를 통과시켜 GPU 픽셀을 대조한다.
원본/카메라·장면별 색감 선호와 이 프로토콜의 정확성은 별개다. 24~40장 균형 표본과 Windows
초보자 10분 목표는 달성 사실이 아니다. 최근 한 번 선택으로 강도까지 복원되고 32개를 묶음으로
검토하는 것은 입력 검사로 확인했지만, Windows 조작 시간/절감률은 아직 측정하지 않았다.

최적화 구현 커밋 `9ef093c`의 하네스를 Cargo 없이 직접 실행했다.

| 명시적 표본 | 결과 / 비용 |
|---|---|
| 실제 RAW 13종×6개 숫자 묶음/수동·XMP 대조 | 13 성공·기존 Nikon HE 1 거부, 14.59초·최대 RSS 590.77MiB |
| DJI 120회 후보/강도 전환 | 기존 GPU 타깃 2개·547×364 재사용, 현상 p95 1.392ms |
| 합성 행 120회 DB 저장·설정 저장/재개·숫자 묶음 검토 | 총 307.632ms·p95 2.703ms, 하네스 0.32초·최대 RSS 9.875MiB |
| 정상 숫자 묶음 관측 최대 / 목록 크기 | 557바이트 / 최근 6·즐겨찾기 1, 반복 뒤 상한 유지 |

13×6×2 렌더 대조(수동/숫자 묶음 경유 및 XMP)와 DJI 33%→원본 현상/긴 변 320 PNG가 동일했다.
새 비교 PNG 13개·실제 출력 PNG 2개는 09 release 결과와도 바이트가 같다. 새 탐색/입력 기능이
기존 현상 결과를 바꾸지 않음을 이 보유 표본/엔진에서 확인했다. CameraLook의 중립부터 수동
점별 입력이나 다른 카탈로그 원본 자동 수락은 이 검사의 범위가 아니다.

GPU 시간은 현상 호출이며 OS 창/present/광자 지연이 아니다. RSS는 순차 디코딩·비교 출력까지
수행한 전체 테스트 프로세스 피크다. 합성 행 반복은 실제 SQLite/설정 쓰기와 숫자 검토를 실행하지만
RAW 디코딩·GPU·Windows 사용자 조작은 제외한다. 두 구간을 합치거나 속도 절감률로 해석하지 않는다.
통과 후 새 근거 없이 전체 검사를 반복하지 않았다. 마지막 문서/이미지 변경은 코드 테스트를 생략한다.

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
