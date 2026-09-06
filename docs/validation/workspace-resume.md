# 작업 재개·반복 출력 검증

2026-09-06 · 로드맵 08 · Linux/Vulkan 개발 검증. Windows 오너 실기 판정은 별도다.
[ADR-0034](../adr/ADR-0034-작업-공간-재개와-명시적-출력-재사용.md),
[Windows 절차](../guides/workspace-resume.md), [로드맵](../roadmaps/roadmap_08.md).

## 검증 범위와 결과

| 범위 | 확인한 동작 |
|---|---|
| UI 설정 저장 | UI v1/64KiB 한도, 한글 경로·필터·보기·출력 왕복, 손상/버전 없음·v0/v2/다른 카탈로그/범위 초과 거부, 원문 보존 |
| 원자성·동시 실행 | 임시 파일 sync/교체, 배타 잠금과 원문 대조, 남은 잠금·읽기/쓰기 권한 거부, 기존 설정/DB 보존 |
| 정상 종료/복원 | 편집 커밋 뒤 UI 저장, 편집 충돌 시 이전 설정 유지, 실제 worker 재시작에서 선택/필터·최근 출력 설정·오래된 페이지 보정 |
| 사진 정본 | 실제 DJI RAW의 ID·최신 편집·확대/팬/100% 복원, 오프라인/없는 ID·다른 카탈로그 분리, 설정 읽기 실패에도 DB 편집 저장 |
| 시작 경합 | 명시적 RAW 우선, 늦은 시작 설정이 이미 제출한 검색을 덮지 않고 초기 페이지를 요청 |
| 출력 계획 | worker의 실제 대상 경로 확인, 동명 RAW·기존 대소문자 충돌·유효하지 않은 폴더/접미사, 옵션 세대와 늦은 결과 폐기 |
| 보정/선택 연결 | 현상 화면의 선택 적용·출력 전에 미저장 WB/선별을 커밋, 제외 그룹 보존, 기존 버전 충돌·일괄 취소·출력 취소/재시도 회귀 |
| 실제 UI 입력 | 그룹 체크박스/적용 버튼·비활성 보호, Ctrl+Shift+C/V의 입력칸/모달 차단, 최소 창 출력 프리셋/폴더 선택/확정 실행 버튼 |

기본/LibRaw 전체 워크스페이스 명령을 실행했다. 최초에는 새 포인터 검사 1개가 두 구성에서
실패했다. 비활성 UI에서 활성으로 바꾸는 첫 입력 전에 활성 프레임을 제공하도록 하네스를
고쳤으며, 시작 설정/사용자 검색 경합 회귀도 추가했다. 그 뒤 **studio 기본 87개/LibRaw 97개**를
전부 재검증했다. 다른 패키지는 변경/실패가 없어 반복하지 않았다.

후속 실제 캡처에서 작은 창의 출력 실행 버튼이 스크롤 아래에 있는 것을 확인했다.
설정/목록만 스크롤하고 실행/취소 footer를 고정했다. 12개 대상이 있는 800×600 창에서
실제 클릭으로 실행하는 새 검사와 관련 theme 3개를 기본 구성·LibRaw release에서 통과했다.
최종 확인한 **전체 범위의 합계는 LibRaw 426개/기본 369개**다. 이 수는 전체 검사와 위 후속
관련 검사의 중복을 제외한 범위이며, 최종 커밋에서 전체 명령을 다시 반복했다는 뜻은 아니다.
양 구성 doc-test(각 0개)도 완료했다.

양 구성 전체 clippy, fmt, core wasm32, LibRaw studio release 실행본/테스트 빌드를 확인했다.
footer 후속은 studio LibRaw clippy·기본/LibRaw release theme 검사·release 실행본/출력 화면만
확대했다. GPU/RAW/색/출력 타일 알고리즘은 변경하지 않았으며 이미 통과한 코퍼스·워크스페이스·
반복 성능 검사를 footer 변경만으로 다시 실행하지 않았다. Linux/Windows CI는 실행하지 않았다.

## 실제 RAW 반복 비용

NVIDIA GTX 1070/Vulkan, Linux, LibRaw, release, 같은 로컬 DJI FC6310 DNG 코퍼스다.
새 probe는 원본 복사본 2장, 현재 사진을 GPU에 유지한 상태에서 UI 재개→보정 저장→두 장
320px JPEG 출력→정상 종료를 8회 반복한다. 각 회 GPU/worker를 다시 만들고 최신 DB 편집·
선택·설정·출력 디코딩·원본 바이트 보존을 확인한다. 읽기 캐시를 강제로 비우지 않았다.

| 측정 | 기존 한 장 출력/저장 probe | 새 두 장·현상 재개 probe |
|---|---:|---:|
| 반복 수 | 8 | 8 |
| 전체 프로세스 경과 | 5.309초 | 10.239초 |
| 최대 자식 RSS | 461.48MiB | 579.95MiB |
| 관측 GPU 최대 | 25MiB | 166MiB |
| GPU 관측 표본 수 | 33 | 78 |

두 과제는 출력 사진 수와 현상 GPU 상주 여부가 달라 속도 전후 비율로 비교하지 않는다.
새 경로는 사진 재개 디코딩/업로드와 현상 자원을 유지하고 두 번 출력하는 일을 추가했다.
기존 한 장 과제는 07 표본 4.848초/446.68MiB/25MiB에 비해 이번 5.309초/461.48MiB/25MiB였다.
한 번의 실행 차이만으로 회귀 원인을 확정하지 않는다. 논리 768MiB 출력 예산, 프로세스 RSS,
GPU 관측값은 서로 다른 범위다. RSS는 테스트와 작은 nvidia-smi 자식을 포함하는 최대 자식
RSS, GPU는 100ms 대기+nvidia-smi 실행 간격의 표본 하한이다.

새 경로의 구간은 다음과 같다.

| 구간 | 8회 범위 또는 집계 | 범위 제한 |
|---|---:|---|
| GPU 초기화·파이프라인 | 102.659~119.040ms | 앱 시작의 GPU 준비만 |
| UI 설정 직접 읽기 | 0.034~0.038ms | 별도 표본. worker 구간에도 실제 읽기가 포함됨 |
| 재개 worker 대기+전경 업로드 | 111.195~217.587ms | DB 열기·RAW 디코딩·poll/GPU 업로드를 합친 구간 |
| 키 이벤트+egui 구성/Action | 0.079~0.110ms | 헤드리스 Ctrl+Shift+C. OS 입력/present가 아님 |
| egui 구성 160프레임 | p95 0.124ms | 실제 UI 함수, 썸네일 요청/present·창 합성 제외 |
| 편집 저장+계획+두 장 출력 대기 | 891.321~906.264ms | UI 대화상자 사용자 숙고 시간 제외 |
| 정상 종료 대기 | 33.722~37.968ms | DB/설정 저장과 worker GPU 해제 포함 |
| 종료 후 RSS (2→8회) | 87.05→87.45MiB, +0.41MiB | 전체 실행 중 피크와 구분 |

재개 7번째 표본 217.587ms는 나머지 111~142ms보다 길었다. 합친 구간이므로 DB/디코더/
업로드/스케줄링 중 어느 부분인지 이번 기록만으로 확정하지 않는다. 지속적 증가나 누수는
8회 표본에서 관측하지 않았으며 장시간/Windows 판정은 남는다. 설정 직렬화의 비용을
재개 RAW 작업 전체와 혼동하지 않는다. [기계 판독 수치](workspace-resume-metrics.json).

## 화면과 조작 수

실제 egui/Vulkan 오프스크린 캡처다. 원본은 DJI 실제 RAW, 12개 카드 메타데이터는 합성
식별자이며 썸네일 이미지는 동일 DJI 표본을 사용했다. Windows D3D12/실제 DPI 판정은 아니다.

| 논리 창·배율 | 라이브러리 | 현상 | 출력 |
|---|---|---|---|
| 1440×900·1 | [화면](../images/resume/library-1440x900-1.png) | [화면](../images/resume/develop-1440x900-1.png) | [화면](../images/resume/export-1440x900-1.png) |
| 800×600·1 | [화면](../images/resume/library-800x600-1.png) | [화면](../images/resume/develop-800x600-1.png) | [화면](../images/resume/export-800x600-1.png) |
| 800×600·1.5 | [화면](../images/resume/library-800x600-1.5.png) | [화면](../images/resume/develop-800x600-1.5.png) | [화면](../images/resume/export-800x600-1.5.png) |
| 800×600·2 | [화면](../images/resume/library-800x600-2.png) | [화면](../images/resume/develop-800x600-2.png) | [화면](../images/resume/export-800x600-2.png) |

같은 사진을 보며 다음 2장에 기본 그룹 보정을 복사하는 과제는 기존 복사→라이브러리→
체크 2회→붙여넣기→현상 복귀의 6조작에서 복사→하단 체크 2회→선택에 적용의 4조작으로
줄였다. 그룹 변경/스크롤은 필요하면 별도로 센다. 최근 폴더 재사용은 네이티브 폴더 탐색을
줄이지만, 대상 확인 뒤 실행이라는 명시적 단계를 유지한다. 이 조작 수는 코드 흐름 비교이며
Windows 사용 시간/체감 개선을 판정한 것은 아니다.

## 의존성과 재현

serde/serde_json 직렬화의 신규 잠금 항목 itoa/serde_json/zmij를 포함해 Windows 대상 외부
160개 원본 archive/checksum/고지를 Linux에서 수집했다. 모드는 `resolved-plan-only`이며
Windows 실행본/실제 링크/법률 검토 완료를 뜻하지 않는다. [고지 수집](../legal/notice-inventory.md).

Linux 개발 명령:

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw --release resume::tests::resume_workflow_probe -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_DIR="$PWD/target/roadmap08-ui" cargo test -p studio --features libraw --release screenshot_tests::capture_workspaces -- --ignored
```

로그·명령 시간은 `target/task-timing/roadmap08/`에 보관한다. 저장 계약의 고장 주입과
원본/XMP/DB 회귀 범위는 위 표에 한정하며 전원 차단 파일시스템 내구성, 전체 RAW 코퍼스의
재개 지연, Windows 창 전체 사용성은 별도 검증이다.
