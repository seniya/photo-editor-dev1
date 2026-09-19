# Roadmap 90 — 보정 비교 작업 통합 완주

> 작성: 2026-09-19 · 상태: 개발·Linux 검증 완료 · Windows 실기 별도 · 예상 약30분 개발 단위(납기 아님)
> 선행: [89](roadmap_89.md) · 상위: [제품 목표](../product/project.md)

84~89의 키보드·작은 창·비동기 GPU·실제 RAW·저장/출력/undo를 통합 검증하고 발견 결함을 수정한다.

| 단계 | 개발·완료 기준 |
|---|---|
| A | 기존 상태/입력/저장 계약 조사와 사용자 동작 확정 |
| B | 제품 상태·동작 구현, 편집 정본과 읽기 전용 도구 분리 |
| C | UI·키보드·빈 상태·제한 길이·무효 상태 처리 |
| D | 기능 작성 뒤 관련 회귀, 통합 경계에서는 기본/LibRaw·실제 GPU 검사 |
| E | STATUS·ADR·Windows 안내·시간 기록·다음 계획·commit/push |

영속/다중 기준·개별 필드 복원·픽셀 차이맵은 별도 설계로 남긴다.
Windows 실기는 오너 PC에서 별도로 판정하며 개발을 대기시키지 않는다.

## 완료 근거

[84~90 Linux 검증·화면](../validation/adjustment-comparison.md),
[Windows 절차](../guides/adjustment-comparison.md),
[ADR0089](../adr/ADR-0089-복원-후보-표시와-비교-보조-도구.md).
기본769/LibRaw844개·후속 관련 각26개·두clippy/fmt/wasm·Sony/DJI 실제 후보 픽셀·최종12화면을 확인했다.
Windows 오너66은 별도 대기다. 다음은 [91](roadmap_91.md) 초기값 그룹 선택 되돌리기 계획이며 미착수다.
