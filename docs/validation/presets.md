# 기본 제공 사전 설정과 정밀 재현 — Linux 개발 검증

2026-09-06 · [로드맵 09](../roadmaps/roadmap_09.md) ·
[ADR-0035](../adr/ADR-0035-기본-사전-설정과-정밀-재현.md) · [Windows 안내](../guides/presets.md).
Linux GTX 1070/Vulkan·LibRaw 0.22.2 개발 시스템에서 검사했다. Windows O9는 별도 오너 대기다.

## 구현과 계약 검사

- 기본 제공 6개 revision 1, 고정 기준 A→B→A·강도 0/33/50/100·비포함 값/카메라 곡선 보존,
  잘못된 정의·NaN·범위·서로 맞지 않는 정밀 구도/레벨을 원자 거부한다.
- 임시 후보는 저장/이력을 바꾸지 않으며 적용 한 번을 undo/redo한다. 저장/종료 시 기존 수동
  기준만 커밋한다. 사진/명세가 바뀐 오래된 후보를 표시/확정하지 않는다.
- 6개×강도 0/33/100의 최종 값은 DB 재시작·XMP·중립에서 정밀 문자열 입력으로 동일하다.
  정의 ID lookup 없이 읽는 저장 형식이므로 정의 누락/변경에 의존하지 않는다.
- 실제 두 사진 기준의 일괄 적용·제외 WB/노출/선별 보존, 현재 미저장 값 우선 저장,
  후속 revision 충돌의 부분 undo를 검사했다. 기존 batch 회귀는 최초 부분 성공도 검사한다.
- 기록은 RAW 전체 해시·정확한 숫자·최종 XMP를 포함한다. 새 파일 원자 공개와 덮어쓰기 거부,
  읽기 취소·revision 충돌·재시작 원본 해시·동일 크기/시각 내용 변경 거부를 검사했다.
- 실제 공통 상·하단 도구를 포함한 800×600 egui 포인터 입력으로 6개 후보/적용/취소/일괄
  버튼과 정밀 반영/기록 저장 위치를 검사했다. 버튼 글자의 clip 경계도 확인한다.
- 실제 RAW GPU 검사에서 후보 A의 늦은 히스토그램을 후보 B에 붙이지 않고, 취소 후에는
  임시 명세 응답을 받지 않음을 확인했다. 후보별 사진 자원을 만들지 않고 기존 타깃을 재사용한다.

| 검사 | 결과/명령 경과 |
|---|---|
| 전체 workspace LibRaw | 442 통과·7 명시적 표본 제외, 45.59초 |
| 전체 workspace 기본 | 380 통과·1 명시적 표본 제외, 8.52초 |
| core/catalog 관련 선행 검사 | 154 통과, 2.38초 |
| 새 studio 기능 검사 | 7 통과, 후속 최소 창 실제 도구/클리핑 검사 1 통과 |
| clippy 두 구성 `--all-targets -D warnings` | LibRaw 2.34초·기본 1.48초 통과 |
| fmt / core wasm32 | 통과 / 0.46초 |
| 정적 제안 반영 후 core 사전 설정 | 관련 3 통과, 0.35초 |
| 실제 RAW 코퍼스 명시적 검사 | 13 성공·기존 Nikon HE 1 거부, 27.58초(하네스 25.93초) |

소규모 컴파일 오류 2회(테스트 fixture 반환형/소유권, 출력 helper 호출)와 6자리 XMP 손실,
초기 흑백 허용치 가정, 실제 최소 창 footer 오류를 관련 검사로 수정/확인했다.
clippy의 고정 크기 슬라이스 제안은 `as_chunks`로 반영했다. 마지막 변경은 동등한 슬라이스
순회와 검사 코드이므로 통과한 전체 검사를 반복하지 않고 관련 core와 최적화 GPU 검사로 확인한다.
CI는 실행하지 않았고 다른 서비스/runner로 대체하지 않았다.

## 보유 실제 사진과 품질 범위

보유 RAW 14개 중 성공 13종을 전부 확인했다. 첫 두 사진은 설계 확인, 나머지 11종은 평가로
구분했다. 값은 작은 공개 조절로 정했고 평가 표본을 보고 재튜닝하지 않았다. 전체 센서 현상의
축소 표본(긴 변 ≤256)에서 노출 +0.13EV·상대 WB -0.07/+0.03 기반, 후보 100%로 비교했다.
기준과 각 후보의 픽셀 및 흑백 잔색을 기록했다. 각 후보의 수동 입력·XMP 복원 렌더도 같은 GPU로
비트 단위 비교했다(13×6×2 대조). DJI는 33% 실제 원본 현상→긴 변 320 PNG 두 파일도 동일했다.

| 역할/카메라 | 화면에서 확인한 장면 | 기준→선명한 색감, 검정/흰색에 닿은 픽셀 수 |
|---|---|---|
| 설계 DJI FC6310 | 항공 건물·연못·수목 | 11→30 / 909→1015 (40920px) |
| 설계 Sony A4 오너 표본 | 실내 인물·간판·붉은 소품 | 11→64 / 17→17 (39366px) |
| 평가 iPhone 12 Pro | 호수·하늘·갈대 | 3→11 / 68→90 (47628px) |
| 평가 Canon 5D IV | 야외 색표·산·등 | 107→304 / 0→0 (41334px) |
| 평가 Canon R5 II CRAW | 어두운 실내 과일·병 | 1487→2448 / 5→5 (41334px) |
| 평가 Fujifilm X-T50 | 햇빛/그늘 수목·하늘 | 2413→3863 / 1→1 (41750px) |
| 평가 Hasselblad CFV-50c | 흐린 항구·저장 탱크 | 281→391 / 0→0 (46750px) |
| 평가 Leica SL2 | 강한 햇빛 벽돌집·창·관목 | 2952→6864 / 3147→3491 (43180px) |
| 평가 Nikon Z8 lossless | 역광 수목·강·하늘 | 681→1968 / 4777→4783 (41750px) |
| 평가 OM-3 | 정원·나무·그늘 | 232→471 / 0→0 (46128px) |
| 평가 Panasonic S5M2 | 건물·나무·잔디 | 623→2002 / 3314→3429 (41750px) |
| 평가 Sigma SD1 Foveon | 어두운 잎/줄기 접사 | 10146→12168 / 165→174 (42504px) |
| 평가 Sony A1 | 햇빛을 받은 수목·수면 | 278→1108 / 1562→1598 (43180px) |

검정/흰색은 출력 RGB 중 한 채널이라도 0/255인 픽셀 수다. 센서 클리핑·ΔE·미적 선호도가 아니다.
선명한 색감은 일부 사진의 암부/밝은 영역 경계값을 늘린다. 후보·강도/노출을 직접 비교하도록
설명하며 보편적인 화질 개선을 주장하지 않는다. 기존 Sony 밝은 원본 문제의 해결 판정도 아니다.
흑백은 기존 HSL의 근무채색 보호 때문에 최대 채널 차이 8/255가 관측됐다. 최초 ≤1 가정은 실패했다.
기존 선형 색차 <0.001과 sRGB 암부 증폭에 따른 상한 12 이내를 검사하고 셰이더는 유지했다.

연구의 24~40장·혼합광/피부별 균형 표본은 확보되지 않았다. 수동/저장 재현 통과를 Windows
선호도나 다른 엔진/드라이버 픽셀 일치로 확대하지 않는다. CameraLook이 있으면 그 곡선 기반을
보존해야 하며 32개 숫자만 중립부터 입력하는 범위와 다르다.

## 반복 비용과 화면

개발 빌드에서 DJI 120회 후보/강도 전환은 기존 업로드/출력 타깃 2개를 재사용했다.
출력 547×364·배율 10, GPU 현상 p95 1.580ms. 센서 재디코딩/매 후보 재업로드/후보 캐시는 없다.
히스토그램 진행은 최대 1개다. 이 시간은 드라이버 제출을 포함한 현상 호출 구간이며 실제 OS
창/present·광자 지연이나 Windows 수치가 아니다. 현상 자원 논리 상한과 프로세스 RSS도 구분한다.

최종 최적화 빌드/반복 비용과 고정 footer·정밀 값 캡처 결과는 마무리 검사 후 아래에 기록한다.
원시 로그/비교표본은 `target/task-timing/roadmap09/`에 두며 원본 RAW는 커밋하지 않는다.

## Linux 재현 명령

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
cargo clippy --workspace --all-targets --features libraw -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p photo-core --target wasm32-unknown-unknown
cargo fmt --all -- --check
# 새 폴더를 사용한다. 표본 출력도 기존 파일을 덮지 않는다.
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_PRESET_ARTIFACTS="$PWD/target/o9-corpus-new" \
  cargo test -p studio --features libraw preset_gpu_tests:: -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_UI_CAPTURE_WORKSPACE=presets \
  PHOTO_UI_CAPTURE_DIR="$PWD/target/o9-screens-new" \
  cargo test -p studio --features libraw screenshot_tests::capture_workspaces -- --ignored --nocapture
```
