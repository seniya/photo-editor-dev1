# 재현 초안 비교·출력 조건 재사용 — Linux 개발 검증

2026-09-07 · [로드맵 13](../roadmaps/roadmap_13.md) ·
[ADR-0039](../adr/ADR-0039-재현-초안-비교와-출력-조건-재사용.md) · [Windows O13](../guides/replay-comparison.md).
구현 커밋 `3347b1a` · Linux GTX 1070/Vulkan·LibRaw 0.22.2. Windows 오너 테스트는 현재 불가하여 대기한다.

## 확인 범위

- 실제 파일/worker/App에서 불러오기 → 고정 기준/초안/수정/오류 → 닫기 → 단일 반영/undo/redo를 검사한다.
  비교만으로 정본·선별·DB·출력 조건이 바뀌지 않는다. 원본 확인 경로/revision이 달라지면 기준을 표시한다.
- 출력 재사용 기본 해제, 명시적 선택 뒤 원본 재검사/보정 저장 응답 순서, 저장된 현재 사진 한 장,
  세 출력 값과 기존 접미사, 새 목적지 선택·최근 폴더 보존·기존 계획 세대 무효화를 확인한다.
- 실제 RAW 변경/취소 및 CAS 저장 충돌을 주입한다. 저장 전에는 출력 조건/창을 바꾸지 않는다.
  후속 저장 실패에서는 적용된 미저장 보정이 남는 것을 확인하고 오류를 보고한다.
- 기존 파일이 있는 경로를 실제 worker로 검사해 충돌을 확인하고 ‘내보내기’가 실행되지 않는지 검사한다.
  출력 창 취소/사진 undo/redo에서 출력 조건은 유지되며 기존 파일 바이트도 같다.
- 최소 800×600 논리 창·배율 1/1.5/2에서 실제 포인터로 비교/전후/출력 선택을 누른다.
  반영/닫기/JSON 버튼 클리핑과 사진 영역 최소 폭을 확인한다. 이는 Windows 실제 입력 판정과 별개다.
- GPU 실패 경로는 성공 명세를 무효화하고 비교를 중지한다. 실제 GPU 장치 분실을 주입하지 않았다.
  새 요청 중 비교 정지, 취소/오래된 응답·worker fatal·해시 교체는 기존 및 추가 App 검사에 포함한다.

## 통합 검사

| 검사 | 결과 / 빌드 포함 명령 경과 |
|---|---|
| workspace LibRaw | 466 통과 · 7 명시적 표본 제외 / 44.65초 |
| workspace 기본 | 404 통과 · 1 명시적 표본 제외 / 8.95초 |
| 재현 관련 선행 검사 | 9 통과 / 5.60초 (하네스 0.55초) |
| clippy LibRaw / 기본 | 통과 / 1.80초 / 1.58초 |
| fmt / core wasm32 | 통과 / wasm 0.12초 |

전체 검사 뒤 제품 동작 변경은 없다. 필드 주석 정리로 코드 검사를 반복하지 않았다.
DB/JSON/PED/XMP 형식·현상 셰이더·의존성/빌드 설정은 바꾸지 않았다. GPU 화면 수명과 저장 후
출력 연결을 바꿨으므로 기본/LibRaw workspace·정적 검사·wasm·실제 RAW와 release 검증을 선택했다.
GitHub Linux/Windows CI와 대체 runner는 실행하지 않았다.

## 실제 RAW·화면·비용

고정 구현 커밋 `3347b1a83959`의 release 앱/하네스를 24.36초/33.79초에 빌드했다.
Cargo JSON의 success·실행 경로와 앱 `--version`을 대조한 뒤 준비된 하네스를 직접 실행했다.
전체 코퍼스는 **31.17초·최대 RSS 629292KiB(614.54MiB)**였다. 13종 RAW 성공·기존 Nikon HE 거부,
39개 곡선 생성/수정/해제 경우의 DB 재시작/XMP/초안 전후 GPU 픽셀 검사를 통과했다.
DJI의 재사용 조건 경유 320px PNG 3쌍이 같고, 12의 PNG 36개 모두 바이트가 동일했다.
기존 공개/오너 RAW를 로컬 검증에만 사용하며 새 카메라 지원이나 Sony 밝은 원본 문제 해결 판정이 아니다.

| 측정 구간 | 표본 | p95 | 최대/합 |
|---|---:|---:|---|
| 전체 원본 해시 | 117회 | 45.480ms | 최대 50.736ms / 합 3228.776ms |
| 초안 전후 검증용 256px 재렌더·읽기·픽셀 대조 | 39회 | 556.696ms | 최대 557.666ms / 합 5139.429ms |
| JSON 저장·검토·위 사진 대조·재검사·DB 저장/재개·XMP | 39회 | 635.751ms | 최대 640.863ms / 합 8604.020ms |
| DJI 비교용 기존 타깃 현상 | 120회 | 1.394ms | 2타일·scale 10·547×364 |
| 기존 사전 설정 타깃 현상 회귀 | 120회 | 1.382ms | 동일 타깃 계획 유지 |

세 앞 구간은 포함 관계이므로 합산하지 않는다. 13의 `structured` 로그 필드 이름은 기존
`verify_and_save_ms`를 유지하지만 측정 안에 새 비교 검증이 포함되므로 위 표에서 전체 검증 작업으로
분류했다. 12의 같은 필드와 직접 속도를 비교하지 않는다. 비교 검증은 상태마다 기준/초안을 각각
재렌더해 읽는 6회의 검사용 호출과 타깃 생성/픽셀 대조를 포함하며 UI의 단일 미리보기 비용이 아니다.
실제 재사용 경로의 별도 120회 값은 현상 호출만 측정하며 창/present·파일 해시·사용자 입력 지연은 제외한다.

DJI에서 노출/곡선/자르기/수평을 가진 초안과 기준을 120회 전환했다. 성공 명세·타일 수를 매번
확인하고 실제 창과 같은 `draw_edited` 방향/구도 blit을 320×240 오프스크린으로 읽었다.
초안은 기준과 다르고 닫기 뒤 복원 화면은 기준과 바이트가 같았다. 별도 비교용 상주 타깃을 추가하지 않았다.
프로세스 최대 RSS는 전체 코퍼스/검사용 재렌더/화면 읽기의 합성 비용이며 앱 상주 메모리나 VRAM
상한이 아니다. 이번에는 별도 VRAM 피크 계측을 하지 않았다. 순수 엔진과 전체 작업 시간을 구분한다.

### 최종 화면

| 논리 크기·배율 | 초안 | 적용 전 |
|---|---|---|
| 1440×900·1 | [초안](../images/replay-comparison/replay-1440x900-1.png) | [기준](../images/replay-comparison/replay-before-1440x900-1.png) |
| 800×600·1 | [초안](../images/replay-comparison/replay-800x600-1.png) | [기준](../images/replay-comparison/replay-before-800x600-1.png) |
| 800×600·1.5 | [초안](../images/replay-comparison/replay-800x600-1.5.png) | [기준](../images/replay-comparison/replay-before-800x600-1.5.png) |
| 800×600·2 | [초안](../images/replay-comparison/replay-800x600-2.png) | [기준](../images/replay-comparison/replay-before-800x600-2.png) |

준비된 release 하네스의 캡처 실행은 초안 2.69초/기준 2.59초이며 8개 모두 생성했다.
800×600·200% 초안과 1440×900 기준을 직접 열어 확인했다. 작은 창에서는 가운데 값 목록을
스크롤하며 비교/반영/닫기/출력 선택은 고정이다. DJI 공개 표본의 실제 egui/Vulkan 오프스크린 화면이다.
해시 확인 문구와 Photo/Record는 레이아웃 fixture이며 이 화면 자체가 원본 해시 수행 증거는 아니다.
실제 파일 확인은 별도 App/worker/코퍼스 검사에서 수행했다. Windows 창/DPI 실기는 미검증이다.

## Linux 재현

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o13-corpus-new" \
  cargo test -p studio --release --features libraw preset_gpu_tests:: -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=replay \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o13-screens-new" \
  cargo test -p studio --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
```

적용 전 화면은 `PHOTO_UI_CAPTURE_WORKSPACE=replay-before`로 선택한다. 새 결과 경로를 사용한다.
원시 로그/RAW/JSON은 무시되는 `target/task-timing/roadmap13/`에 둔다. Windows 전체 창 표시 지연,
카메라 색감·E2c·Sony 밝은 원본·Nikon HE·법률/지원/출시 판정은 별도다.
