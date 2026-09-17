# Roadmap 70 — XMP 자원 통합 검증과 인계

> 작성: 2026-09-17 · 상태: 개발·Linux 검증 완료 / Windows 실기 대기 · 예상 개발 단위 약 30분
> 선행: [69](roadmap_69.md) · 상위: [제품 목표](../product/project.md)

66~70은 XMP 검토 자원을 제한하는 연속 개발 묶음이다. 예상은 조사·구현·관련 검증·기록을 포함하며 실제 시간과 구분한다. 통합 검증은70에서 수행한다.

| 단계 | 완료 기준 | 상태 |
|---|---|---|
| A | 두 구성 workspace·정적·wasm 검증 | 완료 |
| B | 실제 XMP 왕복·실패/취소 통합 | 완료 |
| C | 1만 행과 대형 원문 자원 측정 | 완료 |
| D | Windows PowerShell 절차·오너 등록 | 완료 |
| E | STATUS·연구·다음71 작성 | 완료 |

주요 경계마다 기록·커밋·푸시하며 중간 승인 대기 없이 이어간다. CI/대체 러너는 실행하지 않는다. Windows 실기는 오너 결과로 별도 판정한다.

완료 근거: [자원 검증](../validation/xmp-review-resources.md), [Windows 안내](../guides/xmp-review-resources.md). 다음은 [71](roadmap_71.md)이다.
