# 로드맵83 — 기준 그룹 선택 복원 Linux 검증

2026-09-18 · Linux · 구현 `f2bd1ee`.
[ADR0088](../adr/ADR-0088-현상-기준의-그룹-선택-복원.md),
[Windows 절차](../guides/adjustment-group-restore.md). Windows 오너65는 별도 대기다.

## 구현·검증 범위

기본7·색상20+곡선·디테일6·구도/렌즈11의 네 그룹을 선택한다. 읽기 필터와 별개이며
미선택으로 시작한다. 후보의 정확한 현재→복원 값·곡선점과 변경 수를 제공한다.
전체 명세 원자 검증 후 명시 적용만 단일 undo/redo에 기록하며 선별·비선택 값은 유지한다.

- 16가지 선택 조합×곡선 활성/해제 양방향에서44개 필드/곡선의 정확한 보존을 검사했다.
  서로 겹치지 않는 흑점/백점과 crop 범위를 사용해 순차 setter의 손실을 방지한다.
  강도0 선명화·노이즈·렌즈의 비활성 설정도 포함한다.
- 검토 시작 이후 편집·기준 교체·사진 이동·취소·busy·비우기, 적용 직전 명세 대조를 검사한다.
  선택 없음/동일 값은 GPU 세대나 편집을 바꾸지 않는다. 저장 전 후보 자동 반영은 없다.
- 단일 undo/redo·선별 보존·최종 DB 저장, 기존 저장/출력/복원·오류/초안 잠금 회귀를 실행했다.
  실제 비동기 GPU 요청 중 복원해 이전 표시를 무효화하고 최종 명세 공개를 확인했다.
- 최소480×600 논리폭·세 배율에서 Space 선택·현재→후보 값·버튼 위치·Escape 취소와
  읽기 필터 독립성을 검사했다. 명령 검색은24개이며 기준이 있어야 검토 명령을 실행한다.
- Sony α7 IV ARW/DJI DNG 각각6회 A/B와 선택 그룹 복원 후320×240 GPU 표시 픽셀이
  기대 명세 참조와 정확히 일치했다. GTX1070/Vulkan Hardware를 확인했다.

## 실행 결과

로그는 `target/task-timing/roadmap83/`. GPU 검사는 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`.
전체 실행 중 실패는 새 명령 추가에 따른 기존 테스트의 순번/개수 기대값 하나뿐이었다.
기존 순서를 유지하도록 명령을 끝에 배치하고 기대 개수를5→6으로 수정했다.
두 구성에서 명령7개씩 재검사해 통과했다. 이미 통과한 전체 검사를 반복하지 않았다.

| 검사 | 결과 | 벽시계 |
|---|---|---:|
| 초기/관련 `cargo test -p studio snapshot` | 15/20 통과 | 10.84/5.80초 |
| `cargo test --workspace` | 762 통과·명령1 실패·17 ignored | 24.32초 |
| `cargo test --workspace --features libraw` | 837 통과·같은1 실패·48 ignored | 65.42초 |
| 명령 순서 수정 뒤 관련 검사 | 6 통과·개수 기대1 실패 | 2.73초 |
| 최종 명령 검사 기본/LibRaw | 각각7 통과·실패 해소 | 2.52/2.64초 |
| 기본/LibRaw workspace doc tests | 각각 통과(0개) | 0.98/0.32초 |
| 기본/LibRaw clippy all-targets `-D warnings` | 각각 통과 | 3.89/4.22초 |
| fmt / core wasm32 빌드 | 통과 | 0.82/0.12초 |
| LibRaw snapshot 명시 ignored 포함 | 22 통과·RAW·12화면 포함 | 105.66초(하네스93.34초) |

전체의 고유 검사 범위는 기본763개/LibRaw838개이며 실패1개를 관련 재검사로 해소한 결과다.
전체 명령을 마지막에 재실행하여 모두 통과한 것으로 표현하지 않는다. ignored 전체를 실행한 것도 아니다.
최종 후속은 보호 테스트의 조건 독립성 보강이며 그룹 관련 기본/LibRaw 각3개를 재검사해
통과했다(2.80/2.93초, 하네스 각각0.09초). 최종 fmt도 통과했다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_SNAPSHOT_RESTORE_CAPTURE=1 PHOTO_UI_CAPTURE_DIR="$PWD/target/task-timing/roadmap83/screens" cargo test -p studio --features libraw snapshot -- --include-ignored --nocapture
```

GPU 계산·저장 형식·RAW 디코더·작업자 스케줄은 변경하지 않았다. 성능/배포 판정이 아니므로
release·60MP·5만 행·장시간 RSS 벤치는 생략했다. CI 실행 없음. Windows/Dx12·NTFS·실제
DPI 전환·스크린리더 인증·외부 색 정확도 판정은 포함하지 않는다.

## 화면

실제 패널·한글 폰트·DJI 프리뷰의800×600/1440×900 ×100/150/200% ×A/B 12화면을
Vulkan 오프스크린으로 기록했다. 작은 창에서도 체크·요약·명시 적용/취소가 보인다.
하네스는 히스토그램 작업자를 실행하지 않아 해당 영역은 갱신 중이다.

![최소 창 그룹 검토](../images/adjustment-group-restore/snapshot-B-800x600-1.png)
![200% 기준 보기 중 검토](../images/adjustment-group-restore/snapshot-A-800x600-2.png)
![일반 창 그룹 검토](../images/adjustment-group-restore/snapshot-B-1440x900-1.png)
