# 세션 보정 이력 — Linux 검증

2026-09-19 로드맵96 개발·Linux 검증. Windows 오너69는 별도 대기.
[계약](../adr/ADR-0093-세션-보정-이력의-읽기-전용-탐색.md), [Windows 안내](../guides/edit-history.md).

- 기본 워크스페이스 중 Studio 이전354개 + 수정 후 Studio430개 통과. 첫 실행의 Studio3개
  실패(명령 위치 인덱스·Escape·현상 fixture)는 수정 후 패키지 전체로 검증했다.
- 전체 LibRaw859개 통과. 이력 재삽입 세대 보강 후 기본/LibRaw 관련 각23개 재검사.
- 두 구성 workspace all-targets clippy `-D warnings`, fmt, core wasm32 빌드 통과.
- Sony ARW/DJI DNG 실제 Vulkan 픽셀: 이력 창 반복 조회 중 후보 표시·확정 명세 보존,
  복원 적용/단일 undo와 기존 A/B 왕복 통과. GPU를 필수로 설정했다.
- DJI 실제 RAW/egui/Vulkan12화면: 현재/기준 ×800×600/1440×900 ×1/1.5/2배율.
  제한 본문·상단 닫기·인접 값 가독성을 확인했다. 오프스크린 fixture는 Windows 입력 검증이 아니다.

증거 로그: `target/task-timing/roadmap96-100/96-*.log`. 화면은 같은 디렉터리 `96-screens/`.
대표 화면은 [800×600](../images/edit-history/96-small.png).

검증 명령:

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
cargo test -p studio history
cargo test -p studio --features libraw history
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --features libraw snapshot_real_raw_pixels -- --ignored --nocapture
```

새 저장 형식·GPU 계산 변경은 없다. 성능/배포 판정이 아니므로 release·60MP·장시간 RSS는
생략했다. ignored 전체를 실행한 것은 아니다. 최종 통합 범위는 아래 로드맵100에 기록했다.


## 97 — 검색·범위·키보드 탐색

기본/LibRaw 관련 각26개 통과. 새3개는 검색/redo·숨겨진 선택·100단계 경계·실제 목록/검색 키·
128자 한도를 검사한다. 기존 작은 창 세 배율 검사 포함. 기본 Studio clippy 통과.
첫 실제 입력 검사에서 Escape의 텍스트 포커스도 프레임 시작에 해제됨을 확인했다.
직전 소유 포커스가 TextEdit인지 함께 검사하도록 수정하고 재검사했다.
변경이 제한된 읽기 UI이므로 전체 검사/GPU/화면 생성은100 통합으로 묶는다.


## 98 — 범위 명시 보고서

기본/LibRaw 관련 각29개·기본 clippy/fmt 통과. 새3개는 선택/전체의 필터 독립·첫 위치·
곡선 고정점/비활성 값·선택/세대 무효화·경로/ID 미포함·상한 오류·실제 포인터 복사의
egui CopyText 명령을 검사한다. OS 클립보드 서비스 자체는 Windows 오너 검증 대상이다.
큰 합성 보고서는 오류를 반환하며 일부 텍스트를 성공 보고서로 반환하지 않는다.


## 99 — 선택 위치→현재 순변경

기본/LibRaw 관련 각32개·기본 clippy/fmt 통과. 새3개는 중간 변경 소거·첫 위치·현재 선택의
0항목·redo 역방향 곡선·인접 전체 보고서와 순변경 선택 보고서·실제 모드 버튼 입력을 검사한다.
코드 검토에서 선택 보고서의 범위 헤더가 인접으로 남는 문제를 발견해 순변경 문구와 회귀를
보강했다. 자동 검사 실패는 없었다. 최종 항목 수 라벨은 정적 검사로 확인하고100에서 통합한다.


## 100 — 최종 통합 결과

2026-09-19 Linux / NVIDIA GeForce GTX1070 / Vulkan. GitHub Actions와 대체 CI는 실행하지 않았다.

| 범위 | 결과 | 명령 경과 |
|---|---|---:|
| 전체 워크스페이스 기본 | 798개 통과 | 24.60초 |
| 전체 워크스페이스 LibRaw | 873개 통과 | 72.38초 |
| 이력 관련 새 자원/탭/수명 검사 포함 | 36개 통과; 이후 진입 보호1개는 전체 검사에 포함 | 5.98초 |
| 최종 workspace all-targets clippy 기본/LibRaw | `-D warnings` 통과 | 11.53/4.67초 |
| fmt / core wasm32 빌드 | 통과 | 시간은 최종state 참조 |
| Sony ARW·DJI DNG 실제 픽셀 | A/B·선택 복원·초기값·이력 세 탭/보고서·조회 비우기 중 표시/확정값 보존 | 11.80초 (실행0.92초) |
| 목록·상세·보고서·후보 중 보고서 | 각6개, 최종24 PNG·필수 행동 클립 검사 통과 | 42.40/41.72/41.52/47.98초 |

전체 검사 이후 제품 코드 변경은 없다. 테스트용 실제 픽셀/화면 시나리오를 추가하고 해당
명시 검사와 두 clippy만 실행했다. ignored 전체 실행은 아니다. 기본/LibRaw는 같은 테스트를
다른 피처에서 반복하는 구성별 수치이며 합을 서로 다른 테스트 수로 부르지 않는다.

대표 화면: [목록](../images/edit-history/100-list.png), [선택 상세](../images/edit-history/100-detail.png),
[보고서](../images/edit-history/100-report.png), [후보 중 보고서](../images/edit-history/100-candidate.png).
각800×600/1440×900 logical point와1/1.5/2배율로 생성했다.24개 파일 수·물리 크기와
상단 닫기/비우기/탭의 클립을 검사했고 대표 최소 창/고배율 화면을 육안 확인했다.
본문의 긴 값/보고서는 의도된 스크롤 영역이다. 실제 Windows DPI·포인터·IME 인증은 아니다.

### 자원과 수명

101위치·곡선 활성/해제 fixture의 조회 명세/요약/검색/보고서 논리 크기387,229바이트,
캐시 조회/검색2000회395.209ms를 기본 debug 테스트에서 관찰했다. 명세 벡터·색인 벡터·
검색 문자열 포인터가 유지되고 재포맷 없이 재사용됨을 검사했다. 타이머에는 테스트/할당 확인
비용이 포함되므로 제품 프레임 지연·전체 RAM 상한·성능 게이트로 해석하지 않는다.
현재 사진 최대101명세, 보고서256KiB를 제한하며 문자열/명세 길이의 합을 진단한다.

창을 열기 전/닫힌 동안에는 `run_ui`에서 캐시를 생성하지 않는 것을 검사했다. 검토 비우기
뒤 논리 바이트0, 재열기와 undo/redo·후보·DB 재시작 보정 보존도 확인했다. 재시작의 영속
undo는 제공하지 않는다. 보고서/검색/ID/경로를 지원 요약에 넣지 않는다.

### 한계와 후속

Windows 오너69 실기·OS 클립보드·IME·Dx12·스크린리더는 미판정이다.
저장/렌더 형식이나 최적화 출력 변경이 없어 release·60MP·5만 행·장시간 RSS는 생략했다.
[ADR0094](../adr/ADR-0094-보정-이력-검색-보고서와-조회-자원.md),
[다음101](../roadmaps/roadmap_101.md)는 기존 undo/redo 행동의 상태 안내 계획이며 미착수다.

[최종 시간·명령·Git 기록](../state/20260919_224020.md). 제품 완료 커밋은 `10ebdd6`이다.
