# 로드맵76~80 — 키보드 작업 완주 Linux 검증

2026-09-18 · [Windows 안내](../guides/keyboard-workflow.md) · [ADR0085](../adr/ADR-0085-키보드-탐색과-명시적-명령-실행.md)

## 구현·입력 소유권

| 범위 | 구현과 수용 근거 |
|---|---|
|76 A~F | 라이브러리 안정 PhotoId 커서·검색 결과 명시 진입·행/페이지 이동·Enter 열기·Space 체크, 가시 행 노출·필름스트립 목록 포커스. 실제 키/페이지 도착·삭제·텍스트/조회 잠금 검사 |
|76 G~L | 사전 설정·두 XMP·카메라 검토와 원본 오류의 진입/복귀, F1 작업 안내. 기존 저장/undo·후속 편집 보호 회귀와 작은 창·배율 검사 |
|77 A~J | Shift 범위의 가역 확장/축소·독립 체크 보존, 페이지 체크/해제/반전, 현재 위치0~5/P/X/U. 실제 Windows Ctrl 표현·현재 ID/명세·조회 잠금 검사 |
|78 A~J | 창별 검색/행 커서·표시 페이지 이동·행 노출, 재구축Space·정합C/E/S. 기존 eligible/can_catalog/can_external 조건 재사용. 실제 선택 변경과 파일 적용 미발생 검사 |
|79 A~J | 명령18개·한국어/영문 검색·Ctrl+K/버튼·↑↓/Enter/Escape·빈 결과/비활성. 기존 Action 경로·실제 검색/키/세 배율 포인터 검사 |
|80 A~J | F6/Shift+F6·실제 가시 영역/활성 대상·숨김 제외·검토 레이어 격리·영역 표시. 실제 작업 화면100/150/200% 순환, 새 오버레이 첫 프레임 보호·필터에서 현재 행 제거 회귀 |

목록·검토 탐색 키는 해당 탐색 컨트롤에 포커스가 있을 때만 소비한다. 텍스트 입력·일반
Tab 탐색은 유지한다. Ctrl+K는 실제 TextEdit 포커스를 보호하고 버튼에서는 허용한다.
F6은 가시 작업 영역을 순환하며 검토 레이어의 키를 배경에 보내지 않는다.
사전 설정/기존 모달과 명령·도움말의 중첩 열기를 차단한다. 비모달 검토의 후속 편집·저장 보호는 유지한다.

## 검사 결과

기능 체크포인트는19b6c3a(76),efcb9e3(77),6bc3104(78),6fa3847(79·80)이며 후속
첫 프레임 입력/필터 축소 보강을 포함한다. 로그는 `target/task-timing/roadmap76-80/`다.

| 검사 | 결과·범위 |
|---|---|
| 기본 workspace |744개 통과·17개 명시 실행 전용 생략,47.957초 |
| LibRaw workspace |814개 통과·46개 명시 실행 전용 생략,171.915초 |
| 최종 입력 보호 보강 | 두 구성 keyboard 각21개 통과,6.696/13.890초 |
| 필터 현재 행/페이지 보강 | 두 구성 xmp_review_view 각9개 통과·성능 probe1개 생략,6.98/7.17초 |
| 명령 검색 |5개 통과; 실제 ↑↓/검색/Enter/Escape·세 배율 포인터,최종3.92초 |
| 정적 검사 | 두 workspace clippy·fmt 통과. 마지막 필터 변경 뒤 영향 패키지 studio 두 clippy 재확인 |
| wasm | photo-core wasm32-unknown-unknown 빌드 통과,0.129초 |
| 실제 화면 | GTX1070/NVIDIA535.309.01/Vulkan Hardware, DJI RAW와 실제 egui32화면,229.104초 |

전체 검사 뒤 오버레이/필터 관련 코드를 보강했으므로 해당 범위를 다시 검사했다.
전체744/814를 최종 코드 전체 재실행 수치로 바꾸거나 후속 검사를 더해 새 전체 수로 보고하지 않는다.
초기 XMP 검사81개와 관련 부분 검사는 체크포인트 근거이며 전체 결과에 중복 합산하지 않는다.

## 화면

1440×900/100% 및800×600 논리 창/100·150·200%에서 라이브러리·현상·도움말·명령 검색·
사전 설정·두 XMP·원본 오류8종을 캡처했다. 모달 첫 프레임 보호 코드의 화면이며 이후
필터에서 현재 행이 사라지는 경우의 페이지 보강은 초기 화면 배치를 바꾸지 않는다.
작은 창 명령 목록과 검토 본문은 스크롤하며 닫기·적용 행동은 화면 안에 남는다.

| 화면 | 보관본 |
|---|---|
| 라이브러리 | [800×600](../images/keyboard-workflow/library-800x600-1.png) |
| 명령 검색 | [800×600](../images/keyboard-workflow/commands-800x600-1.png) |
| 키보드 안내 | [800×600](../images/keyboard-workflow/keyboard-help-800x600-1.png) |
| 현상 | [800×600](../images/keyboard-workflow/develop-800x600-1.png) |
| XMP 정합 | [800×600](../images/keyboard-workflow/xmp-review-800x600-1.png) |
| XMP 재구축 | [800×600·200%](../images/keyboard-workflow/xmp-rebuild-review-800x600-2.png) |

## 실패·한계

처음 열린 egui 창의 크기 계산 프레임은 비활성일 수 있었다. 다음 프레임 기본 포커스가
명시 행 이동을 덮어쓰던 회귀2개를 재현하고, 이미 같은 창에서 선택한 포커스를 보존해 해결했다.
clippy의 조건식 내부 블록/접을 수 있는 if2건도 수정·재검사했다.
새 모달 첫 프레임의 배경 키를 명시 차단하고 선택만 필터에서 현재 행이 사라지면 표시 페이지도
첫 유효 행으로 옮기도록 검사했다. 이 보강 때문에 관련 검사만 반복했다.

DB/XMP 형식·현상 산술·작업자 큐·영속 편집 이력은 변경하지 않았다.60MP/5만 장/장시간
RSS 성능 probe와 release 성능 빌드는 반복하지 않았다. 원본·저장/복구·실제 GPU의 기존
회귀는 위 두 구성 workspace 검사에 포함된다. Linux/Windows CI는 실행하지 않았다.
Windows IME·NTFS·실제 Dx12 입력 반응은 오너62 대기다. 포커스 영속 저장, 전체 카탈로그
범위 체크, 스크린리더 인증은 제공하지 않는다. 별점/플래그는 현재 위치 한 장에만 적용한다.

## Linux 화면 재현

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan \
PHOTO_UI_CAPTURE_DIR=/tmp/keyboard-workflow-capture \
PHOTO_UI_CAPTURE_WORKSPACE=library,develop,keyboard-help,commands,xmp-review,xmp-rebuild-review,source-failure,presets \
cargo test -p studio --features libraw capture_workspaces -- --ignored --nocapture
```

PNG 덮어쓰기를 피하려면 새 출력 폴더를 사용한다. Windows 실기는 위 개발 하네스 대신
[PowerShell 안내](../guides/keyboard-workflow.md)를 따른다.
