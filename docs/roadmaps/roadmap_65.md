# Roadmap 65 — 비모달 XMP 통합 검증과 오너 인계

> 작성: 2026-09-17 · 상태: A~J 개발·Linux 검증 완료 / Windows 오너 실기 대기
> 선행: [64](roadmap_64.md) · 상위: [제품 목표](../product/project.md)

61~65는 사진 탐색·편집을 유지하면서 XMP 검토와 적용을 끝내는 수직 개발 묶음이다.
기존 writer의 사진별 revision·원문 재대조를 유지하고 UI 수명과 결과 공개를 보호한다.

| 단계 | 개발 항목 | 상태 |
|---|---|---|
| A | 기본 workspace 검증 | 완료 |
| B | LibRaw·실제 GPU 검증 | 완료 |
| C | 실제 RAW XMP 왕복 | 완료 |
| D | 저장·탐색 혼합 회귀 | 완료 |
| E | 취소·재시작·외부 충돌 회귀 | 완료 |
| F | 최소 창 세 배율 입력 | 완료 |
| G | 정적 검사 두 구성·wasm | 완료 |
| H | Windows PowerShell 인계 | 완료 |
| I | STATUS·제품·연구 기록 정합 | 완료 |
| J | 완료 기록과 다음 로드맵 | 완료 |

CI와 대체 러너는 실행하지 않는다. Windows 실기는 오너 결과로 별도 판정한다.
전체 원문 보관의 메모리 상한, 전역 롤백, 단일 OS 호출 강제 중단은 범위 밖이다.

완료 근거: [통합 검증](../validation/nonmodal-xmp-review.md), [Windows 안내](../guides/nonmodal-xmp-review.md),
[ADR0078](../adr/ADR-0078-비모달-XMP-검토와-편집-보호.md). 후속은 [66](roadmap_66.md)이다.
