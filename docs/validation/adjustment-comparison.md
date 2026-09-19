# 로드맵84~90 — 후보 비교·검토 도구 Linux 검증

2026-09-19 · Linux · GTX1070/Vulkan Hardware.
구현 체크포인트 `f28e60e`/`d5eea10`, 최종 통합에서 작은 창 선택 메뉴와 회귀를 보강했다.
[ADR0089](../adr/ADR-0089-복원-후보-표시와-비교-보조-도구.md),
[Windows 안내](../guides/adjustment-comparison.md). Windows 오너66은 별도 대기다.

## 구현·검증 범위

- 84: 유효한 그룹 후보의 C 표시, 현재 B 복귀·기준 A 전환, 선택 변경 시 표시/히스토그램
  세대 무효화. 사진 ID/기준/현재/검토 무효를 확인하며 적용 전 편집 정본은 유지한다.
- 85: 변경 그룹·선택 반전·단일 그룹 선택. 최소 창 사진 공간을 위해 **선택 도구** 메뉴로 묶었다.
- 86: 한글/영문 이름과 정확한 전후 값의 복수 단어 검색·그룹 필터 결합·빈 결과.
  검색은 복원 선택을 바꾸지 않는다. 곡선 개별 점 검색은 제공하지 않는다.
- 87: 명시 전체/후보 보고서 복사. 필터 없이 전체 변경과 곡선점, 방향/미적용 문구를 포함한다.
  egui 클립보드 명령의 텍스트를 검사했다. Windows OS 클립보드 붙여넣기는 별도다.
- 88: 한글 이름 입력64자 제한을 실제 붙여넣기 이벤트로 검사했다. 이름은 세션 전용이며
  캡처 교체/비우기와 기존 사진 세션 초기화에서 소멸한다. 명세·undo·파일 형식은 바꾸지 않는다.
- 89: 지원 미리보기와 저장에 같은 상태 요약을 연결했다. 기준 유무·보기·검토/무효·선택 수만
  기록하고 이름/검색/사진 ID/보정값 제외를 검사했다. GPU 완료 여부나 성능 집계가 아니다.
- 90: 후보 중 저장 정본, A와 C 각각의 일괄 출력 스냅숏, 적용 단일 undo/redo,
  후속 편집 차단·연속 선택/적용 중 늦은 GPU 응답 격리와 실제 RAW 픽셀을 확인했다.

기존16개 그룹 조합·곡선 활성/해제·비활성 설정·사진 이동/복원·오류 보호 회귀도 포함한다.
사진 표시는 검증된 `display_spec`을 사용하며 히스토그램은 같은 명세의 사진이 준비된 뒤
요청하는 기존 경로를 유지한다. 화면 하네스는 히스토그램 작업자를 구동하지 않아 갱신 중으로 보인다.

## 실행 결과

로그: `target/task-timing/roadmap84-90/`. GPU 검사는 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`.

| 검사 | 결과 | 벽시계 |
|---|---|---:|
| `cargo test --workspace` | 769통과·17 ignored | 23.57초 |
| `cargo test --workspace --features libraw` | 844통과·48 ignored | 64.30초 |
| 전체 뒤 출력/빠른 선택 회귀 기본/LibRaw | 각26통과 | 3.46/3.50초 |
| 선택 메뉴 정리 뒤 기본/LibRaw 관련 회귀 | 각26통과 | 5.26/5.79초 |
| 실제 메뉴 포인터·후보 갱신·보고서 | 1통과(세 배율) | 4.35초 |
| 기본/LibRaw clippy all-targets `-D warnings` | 통과 | 최종1.88/2.01초 |
| fmt / core wasm32 빌드 | 통과 | 0.83/0.12초 |
| 명시 LibRaw 실제 RAW 후보 픽셀 | 1통과(Sony/DJI 각6회 A/B+후보/적용) | 12.78초(하네스0.84초) |
| 최초 B/C 12화면 | 통과, 사진 영역 검토 후 메뉴로 개선 | 82.36초 |

전체 검사는 개발 통합 체크포인트에서 실행했으며 이후 UI 배치·회귀 보강은 관련 범위만
재검사했다. ignored 전체를 실행한 것은 아니다. 최종 B/C 12화면도 통과했다(84.09초, 하네스83.86초).

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw snapshot_real_raw_pixels -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_SNAPSHOT_RESTORE_CAPTURE=1 PHOTO_SNAPSHOT_CANDIDATE_CAPTURE=1 PHOTO_UI_CAPTURE_DIR="$PWD/target/task-timing/roadmap84-90/screens-final" cargo test -p studio --features libraw capture_snapshots -- --ignored --nocapture
```

GPU 계산·RAW 디코더·저장 형식·작업자 스케줄·빌드 설정은 변경하지 않았다. 성능/배포 판정이
아니므로 release·60MP·5만 행·장시간 RSS 벤치는 생략했다. CI는 실행하지 않았다.
Linux 오프스크린과 실제 RAW 결과로 Windows Dx12·DPI·IME·스크린리더 인증을 대신하지 않는다.

## 최종 화면

800×600/1440×900 ×100/150/200% ×B/C의12개 Vulkan 화면을 저장했다.
최소 창의 B100%·C200%를 직접 확인했다. 선택 메뉴로 한 줄을 줄였으나 검토를 펼치면
작은 창의 사진 공간은 여전히 제한된다. 큰 사진 비교에는 보정 패널을 숨기거나 창을 넓힐 수 있다.

![최소 창 현재](../images/adjustment-comparison/snapshot-B-800x600-1.png)
![최소 창 후보200%](../images/adjustment-comparison/snapshot-C-800x600-2.png)
![일반 창 후보](../images/adjustment-comparison/snapshot-C-1440x900-1.png)
