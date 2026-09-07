# 첫 사용·선택 사진 보정 흐름 — Linux 개발 검증

2026-09-07 · [로드맵 14](../roadmaps/roadmap_14.md) ·
[ADR-0040](../adr/ADR-0040-첫-사용-안내와-선택-사진-보정-이동.md) · [Windows 재개 안내](../guides/photo-workflow.md).
제품 구현 `dd769b0289fb` · Linux GTX 1070/Vulkan·LibRaw. Windows 오너 실기는 대기다.

## 작업 흐름 점검과 개선

| 흐름 | 이전 코드/화면에서 확인한 문제 | 구현 결과 |
|---|---|---|
| 가져오기 | 빈 결과의 원인과 관계없이 폴더 가져오기 안내 | 최초 시작·가져오기 중·검색 없음·빈 페이지별 다음 행동 |
| 검색·선별 | 결과가 있을 때 조건 초기화 버튼 없음. 정렬만 바꿔도 검색 실패로 분류 | 검색 제한만 한 번에 해제, 적용 정렬 유지. 결과 수를 ‘검색 결과’로 표시 |
| 보정 시작 | 체크 후 목록에서 첫 체크 사진을 다시 찾아야 함 | 페이지 순서의 ‘선택 보정 시작’ |
| 반복 보정 | 다음 체크 사진을 찾거나 중간 미선택 사진을 지나가야 함 | ‘이전 선택/다음 선택’으로 비연속 체크 사진만 이동, 페이지 끝에서 멈춤 |
| 저장·출력 | 헤더 출력 대상이 체크 대상인지 현재 사진인지 라벨만으로 불명확 | ‘현재 사진 내보내기…’와 ‘선택 출력…’ 구분. 미저장 상태에 Ctrl+S 안내 |
| 취소·재개 | 기존 폴더/충돌/설정 복원 흐름 존재 | 기존 저장/출력/정상 재개 경로를 재사용하고 회귀 검사 |

조작 수의 정적 예: 1·3번 체크 후 1번에서 3번으로 이동할 때 전체 다음 버튼은 2회,
새 ‘다음 선택’은 1회다. 기존에도 3번 사진을 직접 찾으면 1회 클릭할 수 있었다.
새 버튼의 효과는 체크 사진을 다시 찾는 과정을 줄이는 것이며 실제 사용자 속도 개선 수치는 아직 없다.

## 관련 검사

- 페이지 순서/역순·미선택 현재 사진·첫/마지막 경계·페이지 변경 후 선택 제거.
- 800×600 논리 창·배율 1/1.5/2에서 선택 보정 시작/다음 선택의 실제 포인터 입력,
  비선택/작업 잠금 거부. 하단 검사는 실제 공통 헤더·보정 패널을 함께 구성해 클리핑을 검사한다.
- 결과가 있는 검색에서 초기화 포인터 입력, 검색 입력·적용 조건 분리, 모든 검색 제한 초기화와
  정렬/방향 보존. 정렬만 있는 빈 목록·가져오기 진행·검색 없음·빈 페이지 안내 구분.
- 기존 미저장 보정/선별·XMP 충돌 상태 검사를 새 저장 안내에 맞춰 확인했다.

## 실제 RAW 전체 흐름

`workflow_import_selected_edit_export_and_resume`는 DJI 실제 RAW의 **3개 별도 파일 복사본**을
새 폴더/카탈로그로 가져온다. 서로 다른 카메라 3종이나 전체 카메라 색 판정이 아니다.

1. 1·3번을 체크하고 첫 사진의 노출/별점을 변경한다. 새 선택 이동 경로로 3번을 열어
   1번 커밋과 2번 건너뛰기를 확인한다. 3번을 다르게 보정한다.
2. 선택 출력 창의 2장/최신 보정 스냅숏을 검사한다. 출력 창 취소는 보정과 선택을 유지한다.
3. 목적지 확인 뒤 외부에서 같은 파일을 만들어 경합을 주입한다. 기존 파일 바이트 보존,
   다른 사진 성공 출력, 실패 항목 재시도에서 성공 파일 불변을 검사한다.
4. 새 접미사로 두 PNG를 정상 출력하고 긴 변 320을 확인한다. 정상 종료/재실행 뒤 마지막
   사진·보정·별점·체크·최근 폴더 복원, 출력 창/목적지의 자동 실행 부재를 확인한다.
5. 미선택 사진의 보정·선별 불변과 세 RAW 원본 바이트 동일을 확인한다.

기존 workspace 검사에는 RAW 출력 취소·저장 충돌/다음 사진 디코딩 실패·손상 설정/동시 실행·
XMP/DB 재개·실제 GPU 회귀도 포함한다. 새 선택 버튼은 기존 `OpenPath`를 사용하며 저장 형식이나
GPU 수학을 바꾸지 않았다. 이 검사에서는 실제 OS 파일 선택 창·Windows D3D12를 실행하지 않았다.

고정 구현 커밋의 release 앱 빌드 23.80초·테스트 하네스 빌드 34.59초다. 준비된 하네스의 위
실제 RAW 흐름은 **2.17초·최대 RSS 624456KiB(609.82MiB)**였다. 측정에는 임시 원본 복사·
검사용 원본 전체 읽기·GPU 생성·여러 출력·재시작이 포함된다. 앱 상주 RSS/VRAM 상한이나
사용자 완주 시간·단일 현상 지연이 아니다. 이번에는 VRAM 피크/창 입력 지연을 측정하지 않았다.

## 통합 검사

| 범위 | 결과 | 명령 경과 (빌드 포함) |
|---|---|---:|
| workspace LibRaw | 471 통과 / 7 명시적 표본 제외 | 43.22초 |
| workspace 기본 | 408 통과 / 1 명시적 표본 제외 | 7.42초 |
| 관련 선행 LibRaw | 새 5개 통과 / 기존 반복 비용 표본 1개 제외 | 11.33초 |
| 실제 패널 포함 후속 포인터/안내 | 4개 통과 | 2.24초 |
| clippy LibRaw / 기본 | 통과 | 1.11 / 0.94초 |
| fmt / core wasm32 | 통과 | wasm 0.12초 |

단계 통합 완료이므로 두 workspace 구성/정적 검사·wasm을 확인했다. 실제 작업/배포 실행본 확인을
위해 release를 빌드했다. 전체 통과 뒤 추가한 패널 포함 입력 검사는 관련 4개/해당 clippy만 확인했다.
캡처의 빈 화면 fixture는 열린 사진/저장됨 대신 실제 첫 사용 상태로 보완하고 캡처 범위만 다시 실행했다.
제품 동작이 바뀌지 않아 전체 테스트는 반복하지 않았다. GitHub CI·대체 runner는 실행하지 않았다.

## 화면

실제 egui 폰트·Vulkan 오프스크린을 1440×900·1과 800×600·1/1.5/2로 기록했다.
RAW 사진은 같은 DJI 표본을 쓰고 보관함 12장/체크 2장은 레이아웃 fixture다.
빈 목록·검색 없음·가져오기 진행도 화면 fixture이며 실제 가져오기 증거는 별도 App 검사다.
Windows 실제 창/DPI 통과와 구분한다.

| 상태 | 800×600·200% | 1440×900·100% |
|---|---|---|
| 첫 사용 | [화면](../images/photo-workflow/library-empty-800x600-2.png) | [화면](../images/photo-workflow/library-empty-1440x900-1.png) |
| 검색 없음 | [화면](../images/photo-workflow/library-search-800x600-2.png) | [화면](../images/photo-workflow/library-search-1440x900-1.png) |
| 가져오기 중 | [화면](../images/photo-workflow/library-importing-800x600-2.png) | [화면](../images/photo-workflow/library-importing-1440x900-1.png) |
| 보관함/선택 시작 | [화면](../images/photo-workflow/library-800x600-2.png) | [화면](../images/photo-workflow/library-1440x900-1.png) |
| 현상/선택 이동 | [화면](../images/photo-workflow/develop-800x600-2.png) | [화면](../images/photo-workflow/develop-1440x900-1.png) |

작은 창의 카드 하단은 그리드 스크롤로 접근한다. 고정 검색 해제·선택 보정 시작/출력·사진 이동
도구는 화면 안에 유지된다. 첫 사용/검색/가져오기 안내와 현상/보관함 최소 창을 직접 열어 확인한다.

## Linux 재현 명령

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p photo-core --target wasm32-unknown-unknown
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --release --features libraw \
  resume::tests::workflow_import_selected_edit_export_and_resume -- --exact --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=library-empty \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o14-screens-new" \
  cargo test -p studio --release --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
```

캡처 상태는 `library`, `library-empty`, `library-search`, `library-importing`, `develop`을 선택한다.
`PHOTO_UI_CAPTURE_DIR`는 절대 경로를 사용한다. 원시 로그/시각/캡처는 `target/task-timing/roadmap14/`다.
Windows O14/기존 실기·Sony 밝은 원본·E2c·Nikon HE·법률/지원/출시는 별도 미판정이다.
