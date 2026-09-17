# Roadmap 61 — 비모달 XMP 정합 검토와 편집 보호

> 작성: 2026-09-17 · 상태: A~J 개발·Linux 검증 완료 / Windows 오너 실기 대기
> 선행: [60](roadmap_60.md) · 상위: [제품 목표](../product/project.md)

61~65는 사진 탐색·편집을 유지하면서 XMP 검토와 적용을 끝내는 수직 개발 묶음이다.
기존 writer의 사진별 revision·원문 재대조를 유지하고 UI 수명과 결과 공개를 보호한다.

| 단계 | 개발 항목 | 상태 |
|---|---|---|
| A | 모달 기준선과 차단 원인 기록 | 완료 |
| B | 배경 탐색·보정 허용 | 완료 |
| C | 독립 pending과 중복 요청 차단 | 완료 |
| D | 미저장 적용 거절·저장 안내 | 완료 |
| E | 검토 뒤 DB revision 재대조 | 완료 |
| F | 후속 편집과 선별 보존 | 완료 |
| G | 다른 사진·이전 revision 결과 차단 | 완료 |
| H | 명시 적용 undo/redo 연결 | 완료 |
| I | 창 숨김과 작업 취소 분리 | 완료 |
| J | 실제 writer 정합 회귀 | 완료 |

CI와 대체 러너는 실행하지 않는다. Windows 실기는 오너 결과로 별도 판정한다.
전체 원문 보관의 메모리 상한, 전역 롤백, 단일 OS 호출 강제 중단은 범위 밖이다.

완료 근거: [통합 검증](../validation/nonmodal-xmp-review.md), [Windows 안내](../guides/nonmodal-xmp-review.md),
[ADR0078](../adr/ADR-0078-비모달-XMP-검토와-편집-보호.md). 후속은 [66](roadmap_66.md)이다.
