# 로드맵91 — 선택 그룹 초기값 Linux 검증

2026-09-19 · Linux · NVIDIA GTX1070/Vulkan Hardware.
[ADR0091](../adr/ADR-0091-앱-초기값의-그룹-선택-되돌리기.md),
[Windows 안내](../guides/adjustment-initial.md), [시간 기록](../state/20260919_212429.md).
Windows 오너67은 별도 대기다.

## 구현과 판정 범위

- 기준/초기값 대상을 구분하고 기준 없이 초기값 검토·미리보기·적용을 제공한다.
- 네 그룹16조합에서44개 스칼라·곡선·비활성 디테일/렌즈 설정의 정확한 초기화와 비선택 값
  보존을 검사했다. 기준 복원32조합을 포함하면 총48조합이다.
- 초기값 후보의 현재 편집 저장·DB 재열기·체크 사진 출력 스냅숏과 적용 후 DB 보존,
  기존 기준·별점/플래그·단일 undo/redo를 검사했다. 기준 유무 두 경우를 모두 실행했다.
- 후속 편집 후 값 되돌림·기준 교체·취소·busy·사진 재열기·직접 명세 변경·기준 비우기·
  정밀 검토의8개 보호 조건, 선택 없음/같은 값의 무동작을 검사했다.
- Ctrl+K 초기값 검색·활성 조건,480×600 논리 화면/세 배율의 초기값 진입·선택 메뉴·후보
  보고서 복사·적용·오래된 검토 다시 열기 버튼을 실제 egui 포인터 이벤트로 검사했다.
- 실제 Sony/DJI RAW에서 기존 A/B·그룹 복원과 초기값 전체 후보의 GPU 픽셀을 독립 중립
  렌더 결과와 비교하고 적용 명세·기준 보존·undo를 확인했다. RAW/GPU 계산은 변경하지 않았다.

## 실행 결과

로그: `target/task-timing/roadmap91/`. 아래 시간은 빌드+테스트 또는 명령 전체 벽시계다.
GPU 실행은 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`으로 장치 부재를 실패 처리했다.

| 검사 | 결과 | 명령 경과 |
|---|---|---:|
| 초기 관련 검사 | 30통과·1실패(새 테스트의 잘못된 버튼 지정) | 9.63초 |
| 테스트 지정 수정 후 `cargo test -p studio snapshot` | 31통과 | 3.14초 |
| `cargo test --workspace` | 775통과·17 ignored | 22.89초 |
| `cargo test --workspace --features libraw` | 850통과·48 ignored | 92.00초 |
| 적용/다시 검토 클릭 보강 후 `snapshot_initial` 기본/LibRaw | 각5통과 | 6.22/0.57초 |
| `snapshot_real_raw_pixels --ignored --nocapture` LibRaw | 1통과·Sony/DJI 실제 GPU | 18.15초(하네스0.83초) |
| `capture_snapshots --ignored --nocapture` LibRaw | 1통과·B/C12화면 | 90.04초(하네스85.28초) |
| clippy workspace all-targets 기본/LibRaw `-D warnings` | 통과 | 5.65/4.65초 |
| fmt / core wasm32 빌드 | 통과 | 0.84/0.12초 |
| `graft build` | 변경6파일 반영·6585관계 | 1.58초 |

전체 검사 후 제품 코드 변경은 없고 포인터 테스트만 보강하여 관련 구성만 재실행했다.
LibRaw 전체 검사 후반과 명시 GPU 검사의 빌드/실행 일부가 겹쳤다. 시간을 합산해 총 작업시간으로
쓰거나 성능 비교값으로 해석하지 않는다. ignored 전체를 실행한 것은 아니다.
저장 형식·디코더·GPU 계산·작업자 스케줄·빌드 설정은 변경하지 않았다. 성능/배포 판정이 아니므로
release·60MP·5만 행·장시간 RSS 벤치는 생략했다. GitHub Actions/대체 CI는 실행하지 않았다.

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw snapshot_real_raw_pixels -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan PHOTO_SNAPSHOT_RESTORE_CAPTURE=1 PHOTO_SNAPSHOT_INITIAL_CAPTURE=1 PHOTO_SNAPSHOT_CANDIDATE_CAPTURE=1 PHOTO_UI_CAPTURE_DIR="$PWD/target/task-timing/roadmap91/screens" cargo test -p studio --features libraw capture_snapshots -- --ignored --nocapture
```

## 화면 확인과 한계

800×600/1440×900 논리 크기 ×100/150/200% ×B/C의12개 오프스크린 화면을 생성했다.
B800×600100%, C800×600200%, C1440×900100%를 직접 확인했다. 대상·전후 값·미적용 상태·
적용/취소는 보인다. 작은 창에서는 검토가 차지하는 높이로 사진이 매우 작아진다.
[로드맵92](../roadmaps/roadmap_92.md)에서 이 배치를 개선한다. 현재 큰 비교에는 창 확대나
보정 패널 숨기기를 사용할 수 있다. 화면 하네스는 히스토그램 작업자를 실행하지 않으므로
히스토그램은 갱신 중으로 표시된다. Windows Dx12·DPI·IME·OS 클립보드는 별도 오너 검증이다.

![작은 창 현재](../images/adjustment-initial/snapshot-B-800x600-1.png)
![작은 창 후보200%](../images/adjustment-initial/snapshot-C-800x600-2.png)
![일반 창 후보](../images/adjustment-initial/snapshot-C-1440x900-1.png)
