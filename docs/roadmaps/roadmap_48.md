# Roadmap 48 — XMP 대기·실패 복구와 저장 상태

> 작성: 2026-09-13 · 상태: A~J 개발·Linux 검증 완료 · Windows 오너 실기 별도
> 선행: [47](roadmap_47.md) · 상위: [제품 목표](../product/project.md)

DB 정본과 외부 문서 보존 계약을 유지하며 저장·탐색·복구의 연속성을 개선한다.
Linux 개발 검증과 Windows 오너 실기를 구분하며 CI는 실행하지 않는다.

| 단계 | 개발 항목 | 완료 기준 |
|---|---|---|
| A | DB 저장과 파일 상태 구분 | 카탈로그 저장 응답 뒤 XMP pending/synced/failed/conflict 구분 |
| B | 사진별 명시적 재시도 | 최신 revision만 pending으로 전환하고 baseline 보존 |
| C | 오래된 재시도 거절 | 이전 revision의 재시도가 최신 상태를 바꾸지 않음 |
| D | 충돌 자동 재시도 금지 | 외부 바이트를 보존하고 pending에서 제외 |
| E | 실패 뒤 다른 사진 진행 | 실패 사진 격리 뒤 다른 ID의 동기화 완료 |
| F | pending 재시작 복구 | 실제 종료·재시작에서 DB 명세와 XMP 최종값 일치 |
| G | 종료 시 정본 보존 | 종료 전 FULL 저장 뒤 파일 준비 회수·pending 보존 |
| H | 카탈로그 교체 격리 | 복원 전 join·결과 폐기, 새 카탈로그에 이전 결과 미적용 |
| I | 재시도·저장 회귀 | stale 오류·새 미저장 중 과거 성공의 안내 덮기 차단 |
| J | Windows 복구 인계 | NTFS/외장 디스크·재시도 PowerShell 절차와 오너 항목 |

파일 공개의 OS 호출 강제 중단, 외부 편집 무조건 덮어쓰기, Windows 실기 대체는 범위 밖이다.
단계별 실제 결과와 한계는 완료 근거에 추가하며 계획을 완료로 간주하지 않는다.

## 완료 근거

계약·구현·자동 회귀와 실제 파일 검증을 완료했다.
[검증 범위·측정·한계](../validation/xmp-scheduling.md),
[ADR75](../adr/ADR-0075-XMP-입력-준비와-정본-공개-경계.md),
[Windows 인계](../guides/xmp-scheduling.md).

최신 revision 재시도·안정 ID 순환·실패 격리·pending 재시작·종료/복원 회수를 제공한다.
이전 revision 오류와 새 미저장 편집 중 과거 성공 안내를 차단한다.
