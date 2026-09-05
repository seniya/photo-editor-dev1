# 문서 안내

> 최종 갱신: 2026-09-05 · 개발 Linux / 오너 테스트 Windows

세션을 시작할 때 [현재 기술 상태](STATUS.md)와 [오너 작업의 미완료 항목](OWNER-ACTIONS.md)을
먼저 확인한다. 문서의 “계획 채택”, “구현 완료”, “검증 통과”는 서로 다른 상태다.

| 알고 싶은 것 | 기준 문서 | 읽는 방식 |
|---|---|---|
| 지금 구현·검증된 것 | [STATUS](STATUS.md) | 현재 사실. 코드·검증 근거가 바뀌면 즉시 갱신 |
| 제품 목표와 완료 모습 | [project](plan/project.md) | 목표를 현재 구현으로 해석하지 않음 |
| 채택한 기술 결정과 이유 | [ADR 색인](STATUS.md#4-결정-색인-adr) | 상태와 적용 범위 확인. 후속 ADR이 변경한 결정은 이전 결론과 구분 |
| 다음 개발 순서 | [roadmap_03](plan/roadmap_03.md) | 03-A 저장 계약 → 작은 사용 흐름 → 영속성 → 대량 확장 → 실패 복구 |
| 이전 단계 진행 이력 | [roadmap_01](plan/roadmap_01.md), [roadmap_02](plan/roadmap_02.md) | 첫머리의 현재 판정과 본문의 날짜별 이력을 구분 |
| 실행·Windows 테스트 | [RUN](RUN.md), [OWNER-ACTIONS](OWNER-ACTIONS.md) | 현재는 소스 빌드. 오너 명령은 PowerShell 기준 |
| 실패·보류·재개 조건 | [research-agenda](plan/research-agenda.md) | 부정적 결과와 보류 이유를 보존 |
| 실제 지원과 측정 조건 | 아래 측정 문서 | 샘플·OS·파이프라인·측정 구간을 함께 확인 |
| 배포 의무 준비 | [third-party-notices](legal/third-party-notices.md) | 아직 초안. 전체 배포 고지·법률 검토 완료가 아님 |
| 특정 시점의 작업 내용 | `state/날짜_시간.md` | 당시 기록. 현재 사실을 찾는 첫 문서로 사용하지 않음 |

현재 채택한 방향은 [ADR-0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md)의
**DB 정본 + XMP 동기화**와 단계별 Windows 오너 검증이다. 현재 코드는 DB 없이 XMP만
저장하며 로드맵 03 구현은 미착수다. C1의 Windows 수치, E2c의 공식 기준값,
Nikon HE의 제품 지원 정책은 여전히 미완료다.

측정 문서는 다음과 같이 나뉜다.

| 문서 | 근거의 범위 |
|---|---|
| [camera-matrix](plan/camera-matrix.md) | 코퍼스 13개 파일의 메타데이터·임베디드 프리뷰·센서 경로 |
| [phase0-benchmark](plan/phase0-benchmark.md) | 날짜·조건별 GPU 현상·열기·메모리 측정 |
| [open-time](plan/open-time.md) | CLI 디코딩·프리뷰 준비 경로. 전체 UI/임포트 시간과 별도 |
| [color-accuracy](plan/color-accuracy.md) | 차트·설정별 E2a/b 기록, E2c 미판정 |
| [demosaic-quality](plan/demosaic-quality.md) | 합성 입력의 알고리즘 비교와 한계 |
| [E3 육안 판정](E3-육안-판정.md) | Fuji 한 샘플의 두 크롭을 본 오너 판정 |
| [highlight-detail](plan/highlight-detail.md) | 합성 중성 입력의 밝기 순위와 하이라이트 여유 |
| [working-color-space](plan/working-color-space.md) | 톤 단계 불변성, HSL 도입 후 sRGB 기준 유지 판단 |
| [xmp-compatibility](plan/xmp-compatibility.md) | 현재 왕복 필드·파서·저장의 한계와 향후 보존 계약 |

문서가 어긋나면 목표·결정·실제 구현·실험 시점을 먼저 구분한다. 현재 상태 설명이 코드와
다르면 코드를 확인해 STATUS를 고치고, 결정을 바꾸는 일은 ADR에 남긴다. 날짜가 붙은
실험 수치와 과거 `state/` 기록을 최신 값으로 덮어쓰지 않는다.

[방향성 검토](plan/roadmap-review-20260905.md)는 수용 전 문제와 제안의 기록이다.
수용 후 반영 내용과 남은 검증은 [2026-09-05 문서 정합성 점검](plan/documentation-audit-20260905.md)에 있다.
