# XMP 범위 확인 지원 진단 — Linux 검증

2026-09-18 · 로드맵74 · [ADR0083](../adr/ADR-0083-XMP-범위-확인-세션-진단.md) ·
[Windows 안내](../guides/xmp-scope-diagnostics.md). CI/대체 러너 미실행.

| 검사 | 결과 | 명령 경과 |
|---|---|---:|
| `cargo test -p studio xmp` | 78 통과·6 ignored | 6.86초 |
| `cargo test -p studio --features libraw xmp` | 82 통과·8 ignored | 8.99초 |
| `cargo clippy -p studio --all-targets -- -D warnings` | 경고 없음 | 8.65초 (Cargo 잠금 대기 포함) |
| `cargo clippy -p studio --all-targets --features libraw -- -D warnings` | 경고 없음 | 2.36초 |

빌드 포함 테스트이며 하네스 실행은 기본1.10초/LibRaw2.86초다. 신규 회귀는 요청 중복,
성공·민감한 오류 실패·명시 취소·수명 무효화·늦은 성공/실패·포화 카운터·경과 존재·
보고서 원문 미포함을 확인한다. 실제 App 이벤트 분배의 두 창 독립 집계도 확인했다.
두 창의 기존 egui 800×600·배율1/1.5/2 테스트를 확장하여 숨김/재열기, 선택·커서 보존,
검토 비우기와 전체 State 초기화 뒤 누적/폐기를 확인했다. 기존 XMP 검사는 writer 실제
요청/응답과 저장·실패·재시작 회귀를 포함한다. LibRaw 구성의 실제 RAW 재시작 픽셀
검사도 통과했다. ignored 수는 실행하지 않은 별도 수동/자원 검사를 뜻한다.

추가 진단은 고정 숫자/시각 필드이며 로그 큐·경로·원문·오류 문자열을 보관하지 않는다.
실제 지원 미리보기와 저장 분기는 동일한 `RangeNotice::report` 출력을 두 창에 사용한다.
카탈로그 복원의 초기화 호출이 집계를 보존하는 reset을 사용함을 코드 검토했다.
Windows/NTFS/Dx12 실제 실행·지원 파일 대화상자 조작은 오너 대기다.

DB/파일 저장·worker 스케줄링·GPU/RAW 계산·빌드 설정을 바꾸지 않았다. 관련 두 구성의
XMP/앱 정적 검사를 선택하고 전체 workspace·별도 카탈로그/wasm·대형 코퍼스·release
빌드를 생략했다. 화면 배치가 같아 Vulkan 캡처를 반복하지 않았다. UI 기능 테스트는 실행했다.
원시 로그는 `target/task-timing/roadmap74/`에 보관한다.
