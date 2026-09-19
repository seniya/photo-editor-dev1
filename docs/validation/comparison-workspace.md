# 로드맵92~95 — 비교 작업 공간 Linux 검증

2026-09-19 · Linux · NVIDIA GTX1070/Vulkan Hardware.
[ADR0092](../adr/ADR-0092-비교-검토의-높이-제한과-접기-포커스.md),
[Windows 안내](../guides/comparison-workspace.md). Windows 오너68은 별도 대기다.

## 범위

- 항상 보이는 보기/저장 대상과 접을 수 있는 기준 관리, 제한 본문과 본문 밖의 필수 행동.
- 기준/초기값 두 대상·세 배율에서 접기/재개·선택/필터/후보 보존·오래된 후보 적용 차단.
- F6 진입·Space 그룹 선택·재개 후 첫 그룹·취소 후 보이는 비교 도구 복귀.
- 메뉴·이름 입력·배경 Escape 보호, 반복 입력 제외. 실제 press/release egui 이벤트 사용.
- 초기값 후보는 기준 유무×접힘 유무4조합의 저장/출력 명세·DB 재열기·단일 undo/redo·선별 보존.
  기준 후보도 접힌 상태에서 저장/취소/적용/후속 편집 보호를 확인했다.
- 보정 패널320pt를 포함한800×600·세 배율에서 후보/적용/취소 텍스트 전체가 clip 안에 있는지 검사.

## 자동 검사

로그: `target/task-timing/roadmap92-95/`. 시간은 빌드+검사 또는 명령 전체이며 병렬 구간은 합산하지 않는다.
GPU 명령은 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`으로 조용한 장치 생략을 막았다.

| 검사 | 결과 | 명령 시간 |
|---|---|---:|
| 92 관련 회귀 | 기본32개 통과 | 4.99초 |
| 93 접기 회귀 | 기본33개 통과 | 5.92초 |
| 94 포커스 회귀 | 기본35개 통과 | 5.50초 |
| 전체 workspace 기본 | 779개 통과·17 ignored | 20.08초 |
| 전체 workspace LibRaw | 854개 통과·48 ignored | 57.57초 |
| 실제 화면 발견 후 하단 회귀 포함 기본/LibRaw 관련 | 각36개 통과 | 3.75/8.51초 |
| 최종 clippy workspace all-targets 기본/LibRaw `-D warnings` | 통과 | 2.04/2.16초 |
| 최종 fmt / core wasm32 빌드 | 통과 | 0.88/0.13초 |
| Graft graph 갱신 | 4파일·6637관계 | 0.84초 |
| 최종 펼침 실제 RAW 화면 | B/C×두 크기×세 배율12개·하단 잘림 검사 통과 | 95.67초 |
| 접힘 실제 RAW 화면 | B/C×두 크기×세 배율12개·하단 잘림 검사 통과 | 102.03초 |
| Sony/DJI 후보 GPU 픽셀 회귀 | 1개 통과·두 RAW의 A/B/선택 복원/초기값 결과 일치 | 1.02초(하네스0.83초) |

전체 검사 뒤 발견된 스크롤 높이 회귀는 관련36개와 실제 화면/정적 검사만 다시 실행했다.
전체 검사 전체를 반복하지 않았다. 저장 형식·RAW/GPU 계산·작업자·빌드 설정은 변경하지 않았다.
성능/배포 판정이 아니므로 release·60MP·5만 행·장시간 RSS 벤치는 생략했다.
GitHub Actions/대체 CI는 실행하지 않았다. ignored 전체를 실행한 것은 아니다.

## 화면과 사진 공간

DJI 실제 RAW·기본 보정 패널 열린 상태에서800×600/1440×900 논리 크기×100/150/200%를 측정한다.
사진 크기는 CentralPanel 내부 사용 가능 영역이며 OS 물리 창/DPI 결과가 아니다.

| 논리 화면 | 검토 펼침 | 검토 접힘 |
|---|---|---|
|800×600|464×125pt|464×266pt|
|1440×900|1104×493pt|1104×634pt|

작은 창에서 접기는 사진 높이141pt를 반환한다. 선택·후보를 유지하고 하단 행동은 계속 보인다.
본문이 길면 스크롤이 필요하다. 화면 하네스는 히스토그램 작업자를 실행하지 않으므로
히스토그램은 갱신 중으로 표시된다. Windows/IME/OS 클립보드/스크린리더 인증은 이 검증에 포함하지 않는다.

## 실패와 수정

1. 최초135pt 본문에서 초기값 설명이 보고서 진입을 가려 관련 검사1개가 실패했다.
   설명을 상세 뒤로 옮겼다.93 첫 편집의 중괄호 오류도 컴파일 단계에서 수정했다.
2. Escape는 egui가 먼저 포커스를 해제해 취소가 동작하지 않았다. 직전 실제 포커스를 확인했다.
   새 테스트의 반복 누름은 release 누락으로 repeat가 되어 press/release 입력으로 수정했다.
3. 초기12화면은 생성됐지만 육안 확인에서 작은 창 하단 행동이 잘려 불합격이었다.
   중첩 스크롤의 최소 높이64pt와 이전 프레임의 패널 높이가 맞물려 배치가 여러 프레임에 걸쳐
   수렴했다. 본문 최소/최대 높이를135pt로 맞추고 보정 패널 포함 세 배율 회귀와 화면 하단
   텍스트 잘림 검사를 추가했다. 최종 펼침12화면을 다시 생성해 통과했다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw snapshot_real_raw_pixels -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_SNAPSHOT_RESTORE_CAPTURE=1 PHOTO_SNAPSHOT_INITIAL_CAPTURE=1 PHOTO_SNAPSHOT_CANDIDATE_CAPTURE=1 PHOTO_UI_CAPTURE_DIR="$PWD/target/task-timing/roadmap92-95/expanded-final" cargo test -p studio --features libraw capture_snapshots -- --ignored --nocapture
# 접힌 화면은 위 명령에 PHOTO_SNAPSHOT_FOLDED_CAPTURE=1을 추가하고 출력 폴더를 folded로 변경한다.
```

최종24화면 중 작은 창 펼침B100%, 접힘B200%·C200%, 일반 창 접힘C100%를 직접 확인했다.
사진·대상·미적용 안내와 하단 행동을 확인했다. 초기 실패12화면은 최종 근거에 포함하지 않는다.

![펼친 검토](../images/comparison-workspace/expanded-B-800x600-1.png)
![접힌 검토](../images/comparison-workspace/folded-B-800x600-1.png)
![작은 창 후보200%](../images/comparison-workspace/folded-C-800x600-2.png)
![일반 창 후보](../images/comparison-workspace/folded-C-1440x900-1.png)

[최종 작업·시간 기록](../state/20260919_220139.md).
