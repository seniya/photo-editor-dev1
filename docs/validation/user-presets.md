# 사용자 보정 사전 설정 — Linux 개발 검증

2026-09-07 · [로드맵 15](../roadmaps/roadmap_15.md) ·
[ADR-0041](../adr/ADR-0041-사용자-보정-사전-설정-저장과-재사용.md) · [Windows 재개 안내](../guides/user-presets.md).
제품 구현 `b11fcce` · Linux GTX 1070/Vulkan·LibRaw. 후속 변경은 단일 적용의 테스트 보강과 문서다.
Windows 오너 실기는 별도 대기다.

## 구현과 보존 계약

카탈로그 옆 v1 JSON에 최대 64개/64KiB를 즉시 저장한다. 선택한 명암·WB·HSL 그룹만 담고
곡선·구도·선별은 대상 사진 것을 유지한다. 내용 수정은 새 정의로 저장하고 이름 변경은 revision을
올린다. 사용자 정의는 기본 제공 즐겨찾기/최근 목록과 별도다. 강도·고정 기준·취소·정밀 입력 검토·
단일/일괄 적용은 기존 편집 경로를 공유한다. 사진의 최종 값은 정의 삭제와 독립적이다.

파일 작업은 worker에서 제한 읽기·전체 검증·create_new 잠금·읽었던 바이트 비교·임시 파일 sync와
원자 교체를 수행한다. 실패 전후 파일 바이트와 메모리 목록을 대조했다. 외부 변경 상시 감시나
자동 병합은 없으며 다시 읽기 전에는 로드한 정의 스냅숏을 사용한다. DB 백업에 정의 파일은 포함되지 않는다.

## 검사 범위

- 선택 그룹/제외 필드·곡선/구도 보존, 0/100% 정확한 끝값, 37% 보간, NaN/범위·잘못된 배열 거부.
- UTF-8 이름·빈/긴/제어 문자·대소문자 중복·정의 개수·ID 미재사용·rename revision.
- 즉시 저장/재시작·삭제 후 최종 편집/DB/XMP 보존·미리보기/취소·단일 적용과 정밀 반영의 undo/redo.
- 동시 작성자·손상/미래 버전/누락 필드·다른 카탈로그·64KiB 초과·남은 잠금·Linux 읽기 전용 디렉터리 보존.
- 실제 worker의 사용자 일괄 부분 revision 충돌·성공 항목만 undo·기본 제공 최근 목록 오염 부재.
- 세션 시작/DB 백업 복원 뒤 각각의 카탈로그 정의 표시. 복원 이벤트 뒤 새 목록을 보내 UI 초기화로
  새 정의가 사라지지 않도록 순서를 보완했다.
- 실제 공통 헤더/하단을 포함한 800×600·배율 1/1.5/2의 사용자 탭·후보·적용 포인터와 고정 강도/취소/일괄 버튼.

## 통합 결과

| 범위 | 결과 | 명령 벽시계 |
|---|---|---:|
| workspace LibRaw | 478 통과 / 기존 명시적 표본 7 제외 | 44.95초 |
| workspace 기본 | 415 통과 / 기존 명시적 표본 1 제외 | 9.23초 |
| 이후 세션/복원 추가 테스트 | 기본 1 통과 | 2.31초 (빌드 포함) |
| 이후 단일 사용자 적용 테스트 보강 | 기본 관련 1 통과 | 1.94초 (빌드 포함) |
| clippy LibRaw / 기본 | 통과 | 1.85 / 1.67초 |
| 테스트 보강 후 studio LibRaw clippy | 통과 | 1.87초 |
| fmt / core wasm32 | 통과 | wasm 0.13초 |
| release 앱 / 테스트 하네스 빌드 | 통과 | 25.16 / 34.76초 |
| release 실제 RAW 코퍼스 | 13종×6정의×3강도 동일 | 42.46초 |
| release 사용자 화면 캡처 | 4개 크기/배율 통과 | 2.73초 |

최초 clippy는 추가 테스트의 불필요한 `mut` 때문에 1.87초 뒤 실패했고 제거 후 통과했다.
처음 컴파일의 불필요한 괄호 경고도 정리했다. 전체 통과 후 테스트 추가/보강은 해당 검사와
정적 검사만 수행했으며 전체 테스트·release 빌드를 반복하지 않았다. GitHub CI/대체 runner는 실행하지 않았다.

## 실제 RAW 대조와 측정

기존 13종 코퍼스(DJI, Sony 오너 ARW, Apple, Canon 2종, Fuji, Hasselblad, Leica, Nikon lossless,
OM, Panasonic, Sigma, Sony A1)에 기본 제공 6개의 최종 값을 사용자 정의로 저장했다.
파일 재개 뒤 강도 0/37/100%를 대상 기준에 적용한 결과가 공개 수동 숫자·기존 사전 설정의
EditSpec 및 GPU RGBA와 모두 같았다(234개 조합). 이 표본은 자체 정의의 직렬화·적용 회귀이며
새 스타일의 미적 선호/장면별 적합성 판정은 아니다.

기존 13종×곡선 3단계의 별도 카탈로그 재현·DB/XMP/GPU와 DJI PNG 3쌍도 같은 실행에서
통과했다. 이전 로드맵13 결과와 공통 PNG **36개가 바이트 단위로 같았다**. Nikon HE는 기존처럼
디코더 거부다. RAW 해시 재검사와 기존 파일 보존 검사를 유지했다.

release 전체 하네스는 **42.46초·최대 RSS 606736KiB(592.52MiB)**였다. RAW 디코딩·해시·
추가 비교용 렌더·출력·파일 읽기까지 포함하며 앱 상주 RAM 상한/전체 창 지연이 아니다.
기존 DJI 타깃 재사용 120회는 현상 p95 1.400ms, 재현 비교는 1.382ms였다.
이번에는 VRAM 피크/Windows 화면 입력 지연을 새로 측정하지 않았다.
별도 합성 정의 64회 저장/재개 표본은 기본 debug 하네스에서 p95 4.285ms·최종 33930바이트다.
다른 검사와 함께 실행한 표본은 5.087ms였다. GPU/사용자 작업 완주 수치와 구분한다.

## 화면

실제 egui 한글 폰트·Vulkan 오프스크린과 DJI 사진을 사용했다. 하단 12장/체크 2장은 레이아웃 fixture다.
800×600에서는 이름 변경/삭제·정밀 차이 목록을 오른쪽 스크롤로 접근하며 강도·비교·적용/취소는 고정된다.

| 화면 | 기록 |
|---|---|
| 1440×900·100% | [사용자 목록](../images/user-presets/preset-user-1440x900-1.png) |
| 800×600·100% | [사용자 목록](../images/user-presets/preset-user-800x600-1.png) |
| 800×600·150% | [사용자 목록](../images/user-presets/preset-user-800x600-1.5.png) |
| 800×600·200% | [사용자 목록](../images/user-presets/preset-user-800x600-2.png) |

## Linux 재현 명령

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
cargo build -p studio --release --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o15-corpus-new" \
  cargo test -p studio --release --features libraw \
  preset_gpu_tests::real_corpus_manual_replay_and_repeat_probe -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=preset-user \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o15-screens-new" \
  cargo test -p studio --release --features libraw screenshot_tests::capture_workspaces -- --exact --ignored --nocapture
```

실측은 준비된 release 테스트 실행 파일을 직접 호출해 빌드 시간을 분리했다.
원시 로그는 `target/task-timing/roadmap15/`다. O15·기존 실기/색/카메라/지원/법률/출시는 미판정이다.
