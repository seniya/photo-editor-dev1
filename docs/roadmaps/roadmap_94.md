# Roadmap 94 — 비교 도구 키보드 이동과 복귀

> 작성: 2026-09-19 · 상태: A~E 개발·Linux 검증 완료 · Windows 오너68 별도 대기
> 선행: [93](roadmap_93.md) · 상위: [제품 목표](../product/project.md)

92~95는 기존92의 사진 공간 문제를 끝내는 연속 개발 묶음이다. 각 단계는 관련 검사와
기록으로 보존하고95에서 통합 검증한다. Windows 실기는 오너 작업으로 분리한다.

| 단계 | 개발·완료 기준 |
|---|---|
| A | 접힌 도구의 F6 진입과 복귀 대상 조사 |
| B | 항상 보이는 비교 도구 진입점과 검토 재개 포커스 |
| C | Escape·텍스트/팝업 입력 보호와 배경 작업 검사 |
| D | Tab/Space·취소/적용 복귀·관련 기본/LibRaw 검사 |
| E | ADR·Windows 절차·시간 기록·commit/push |

저장 형식·GPU 계산·다중/영속 기준은 변경하지 않는다. CI는 실행하지 않는다.

## 완료 근거 (2026-09-19)

[통합 검증·24화면](../validation/comparison-workspace.md), [Windows 안내](../guides/comparison-workspace.md),
[ADR0092](../adr/ADR-0092-비교-검토의-높이-제한과-접기-포커스.md).
기본779/LibRaw854개·하단 회귀 보강 후 관련 각36개·두clippy/fmt/wasm·실제 Sony/DJI GPU 통과.
92의 작은 창 하단 잘림을95에서 발견·수정한 뒤 최종 화면을 확인했다. Windows 결과로 확대하지 않는다.
