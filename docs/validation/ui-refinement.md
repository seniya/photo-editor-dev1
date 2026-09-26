# UI 시각 정제 — 로드맵106

2026-09-19 · Linux 개발 검증 · Windows 오너71 대기
[로드맵](../roadmaps/roadmap_106.md) · [ADR0098](../adr/ADR-0098-중성-작업-공간과-네이티브-보정-컨트롤.md)

## 변경

[Adobe 공식 작업 공간](https://helpx.adobe.com/lightroom-classic/desktop/workspace/workspace-basics.html)의
중앙 사진·오른쪽 보정·하단 목록 구성을 참고했다. 기존 Rust/egui 화면에 직접 적용했다.

- 사진 주변은 중성 회색, 버튼 배경/테두리는 절제하고 선택·초점·주 실행만 강조한다.
- 라이브러리/현상과 보정 분류를 밑줄 탭으로 구분한다. 키보드 초점·비활성·선택 정보를 유지한다.
- 보정 그룹의 들여쓰기를 제거하고 왼쪽 라벨·고정폭 수치·초기화를 정렬한다.
- 얇은 레일·원형 손잡이는 기존 egui 슬라이더를 사용한다. 직접 입력·화살표·범위 제한은 그대로다.
- 히스토그램 중성 배경·분할선·RGB 표시와 어두움/밝음 축 안내, 선택 카드/사진 목록을 정리한다.

## 검증

환경: Linux, NVIDIA GTX1070/Vulkan Hardware. `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`을
지정한 순차 검사·화면 캡처. 모든 함수에 설명 주석을 두고 기능 작성 뒤 회귀 검사를 추가했다.

| 범위 | 결과 |
|---|---|
| 기본 `cargo test -p studio -- --test-threads=1` | 448 통과 / 14 ignored · 26.94초(하네스26.75초) |
| LibRaw `cargo test -p studio --features libraw -- --test-threads=1` | 470 통과 / 45 ignored · 142.36초(하네스137.18초) |
| 새 회귀 3개 | 긴 한글/극값·최소 패널 폭·세 배율, 탭 비활성/Tab/Space, 히스토그램 대기/완료 위치 |
| 기존 회귀 | 숫자 직접 입력/상한/초기화, 패널 숨김/폭/분류, 사진 목록/선별/출력/저장 |
| studio 두 구성 clippy `--all-targets -- -D warnings` | 통과 · 4.10/4.71초 |
| fmt / diff / graft | 형식·공백 검사 및 그래프 갱신 |
| 실제 화면 | 현상/라이브러리/내보내기 각각 1440×900 100%, 800×600 100/150/200% |

기본 전체 통과 뒤 탭 초점/접근성 정보·숫자 타입 명시만 추가했으며 최종 LibRaw 구성에서 확인한다.
코어/저장/GPU 구현·의존성·빌드 설정은 변경하지 않아 workspace 전체·wasm·release 성능 빌드는
반복하지 않았다. CI를 실행하거나 다른 runner로 대체하지 않았다.

첫 기본445개 통과 뒤 신규 테스트/정렬 보완을 추가했다. 초기 LibRaw 실행은469통과/신규
UI fixture1실패였으며, 최소 창/DPI 초기 프레임 설정을 고쳤다. 기본 재검사와 GPU 캡처를
겹친 실행은 디테일 검사 무응답으로 중단했다. 이후 GPU 검사는 서로 겹치지 않게 순차 실행했다.
[실패·보류 근거](../research/research-agenda.md#2026-09-19--ui-정제의-의도적-제외와-검사-보정).
시간/로그는 [state](../state/20260919_235000.md)에 보존한다.

제품/검증 커밋: `02491b5` (`dev` push 완료).

## 실제 화면

실제 DJI RAW 렌더링과 egui/Vulkan offscreen 캡처다. 사진 카드 12개는 동일 RAW를 사용하는
하네스 fixture이며 실제 촬영분의 다양성이나 Windows 화면 성능을 증명하지 않는다.
현상 화면은 최종 라벨 정렬 후 재캡처했다. 라이브러리/출력8장은 그 직전 캡처이며
출력 창 뒤의 현상 라벨 정렬은 최종 현상 화면을 기준으로 본다.
800×600은 논리 포인트 크기이고150/200% 캡처 출력은1200×900/1600×1200이다.

| 화면 | 1440×900 | 800×600 100% | 150% | 200% |
|---|---|---|---|---|
| 현상 | [화면](../images/ui-refinement/develop-1440x900-1.png) | [화면](../images/ui-refinement/develop-800x600-1.png) | [화면](../images/ui-refinement/develop-800x600-1.5.png) | [화면](../images/ui-refinement/develop-800x600-2.png) |
| 라이브러리 | [화면](../images/ui-refinement/library-1440x900-1.png) | [화면](../images/ui-refinement/library-800x600-1.png) | [화면](../images/ui-refinement/library-800x600-1.5.png) | [화면](../images/ui-refinement/library-800x600-2.png) |
| 내보내기 | [화면](../images/ui-refinement/export-1440x900-1.png) | [화면](../images/ui-refinement/export-800x600-1.png) | [화면](../images/ui-refinement/export-800x600-1.5.png) | [화면](../images/ui-refinement/export-800x600-2.png) |

[변경 전 현상](../images/ui-refinement/before-develop-1440x900-1.png)도 같은 하네스로 보존한다.
작은 창에서는 도구 막대가 줄바꿈되고 보정/라이브러리 본문은 스크롤된다. 모든 보정을 한 번에
보이게 하는 설계가 아니며 주 실행/취소와 사진 영역이 유지되는지 확인한다.

## Windows 오너 확인

PowerShell에서 저장소 폴더를 열고:

```powershell
git pull --ff-only
cargo run --release -p studio --features libraw
```

Sony ARW를 열고 라이브러리→현상→저장→내보내기를 실행한다. Windows 배율100/150/200%와
800×600/일반 창에서 글자·숫자·탭 간격, 패널 폭/숨김, 목록 선택, 직접 수치 입력·초기화·
Ctrl+Z·F6/Tab/Space를 확인한다. 실행 커밋·배율·창 크기와 외관 의견은 오너71에 기록한다.
Linux 결과는 Windows/Dx12 실기 또는 출시 사용성 판정을 대체하지 않는다.

2026-09-27 추가 확인: `dev`의 별도 버전 제목 표시줄이 없어지고 상단 작업 도구 줄에 창 버튼이 있다.
`studio` 글자/빈 공간 끌기와 두 번 클릭, 최소화·최대화/복원·닫기, 가장자리·모서리 크기 조절을
800×600/일반 창과 Windows 배율 100/150/200%에서 확인한다. 복사한 시험 DB에서 미저장 편집 뒤
닫기와 재실행을 확인한다. 긴 버전 문자열은 `정보` 또는 `studio.exe --version`에서 확인한다.
