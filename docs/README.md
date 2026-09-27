# 문서 안내

> 갱신: 2026-09-27 · 개발 Linux / 오너 테스트 Windows

세션은 [STATUS](STATUS.md)와 [OWNER-ACTIONS](OWNER-ACTIONS.md)의 미완료 항목에서 시작하고,
보고서 P0 후속은 [roadmap_130](roadmaps/roadmap_130.md), 구도·히스토그램·비교 후속은 [roadmap_128](roadmaps/roadmap_128.md), UI 재정비의 Windows·사용성 확인은 [roadmap_126](roadmaps/roadmap_126.md), 기존 UI Windows 확인은 [roadmap_124](roadmaps/roadmap_124.md), 출시·자료 대기는 [roadmap_121](roadmaps/roadmap_121.md)의 A(출시 판정)·C(자료 대기)에서 확인한다.
라이브러리 소스 로드맵122는 개발·Linux 검증을 마쳤고 Windows 확인은 OWNER-ACTIONS G에 남아 있다.

## 브랜치와 문서 범위

모든 개발된 기능은 `dev`에 통합한다(DB v9·작업 공간 v11·래스터 편집 PED9). 기존 후속 브랜치의 기능·도구도 포함한다.
작업 브랜치는 임시로 사용하고, 검증 후 `dev` 병합·푸시와 오너 안내까지 완료한다.
[Windows 추가 기능 확인](guides/followup-owner-validation.md)도 `dev`에서 실행한다. 병합 전 v1 기준선은
`7d404e8`(DB v6)이며, 출시 승인과 지원 범위는 별도 판정한다([ADR-0128](adr/ADR-0128-개발-기능의-dev-통합.md)).

## 어디를 보면 되나

| 알고 싶은 것 | 정본 |
|---|---|
| 제품 목표 | [project](product/project.md) |
| v1 포함/제외·출시 완료 조건·배포 정책 | [v1-scope](product/v1-scope.md), [v1-release-criteria](product/v1-release-criteria.md), [v1-distribution-policy](product/v1-distribution-policy.md) |
| 지금의 기술 상태 | [STATUS](STATUS.md) |
| 남은 개발·판정 순서 | [roadmap_130](roadmaps/roadmap_130.md)(보고서 P0·P1 후속), [roadmap_128](roadmaps/roadmap_128.md)(구도·분석·비교), [roadmap_126](roadmaps/roadmap_126.md)(UI 후속 판정), [roadmap_124](roadmaps/roadmap_124.md)(Windows), [roadmap_121](roadmaps/roadmap_121.md)(출시·자료) |
| 오너가 직접 할 일 | [OWNER-ACTIONS](OWNER-ACTIONS.md) |
| 결정과 대안 | [ADR 색인](adr/README.md) |
| 실패·보류·재개 조건 | [research-agenda](research/research-agenda.md) |
| 저장/복구·XMP·색공간·UI 설계 | [catalog-storage](design/catalog-storage.md), [xmp-compatibility](design/xmp-compatibility.md), [working-color-space](design/working-color-space.md), [studio-workspace](design/studio-workspace.md) |
| 실행·Windows 오너 검증 | [run-studio](guides/run-studio.md), [v1-owner-validation](guides/v1-owner-validation.md)(W1~W6), [followup-owner-validation](guides/followup-owner-validation.md)(후속 개발선) |
| 출시 판정 기록 | [release-results.json](validation/release-results.json), [결과 양식](guides/release-owner-results.md), [최종 대조](validation/v1-release-review.md) |
| 배포 고지 | [third-party-notices](legal/third-party-notices.md), [notice-inventory](legal/notice-inventory.md) — 실제 배포/법률 판정은 미완료 |
| 개발 시간·검증 범위 | [development-timing](guides/development-timing.md) |
| Lightroom 대비 기능 격차·작업 흐름·개발 방향 | [Lightroom 격차 진단](research/lightroom-gap-review.html) — 96개 항목 대조, 1920×1080 캡처, 공식 문서·YouTube 근거, A~F 단계 제안, 2026-09-27 |
| Lightroom 대비 기능·UI 차이와 개선 후보(이전) | [HTML 비교 보고서](research/lightroom-ui-review.html) — 단일 파일·이미지 내장·검색·인쇄, 2026-09-27 검토 |

## 폴더

| 경로 | 역할 | 남기는 기준 |
|---|---|---|
| product/ | 제품 목표·범위·출시 기준 | 현재 약속 |
| roadmaps/ | 다음 계획 `roadmap_XX.md` | **진행 중인 계획만.** 끝난 계획은 요점을 STATUS·다음 로드맵에 옮기고 삭제 |
| design/ | 설계·저장 형식·호환 계약 | 현재 코드의 계약 |
| adr/ | 결정의 배경·대안·결과 | 전부 유지(대체되어도 삭제하지 않음) |
| validation/ | 검증 근거 | 코드·스크립트·판정 데이터가 참조하는 것, 현재 기준 수치의 원 근거 |
| guides/ | 실행·개발·오너 테스트 절차 | 지금 실행할 수 있는 절차 |
| research/ | 실패·보류 과제와 재개 조건 | 살아 있는 과제 목록 |
| legal/ | 라이선스·배포 고지 | 전부 유지 |
| state/ | `YYYYMMDD_HHMMSS.md` 작업 기록 | **최근 기록만.** 요점이 STATUS에 반영되면 오래된 것은 삭제 |
| images/ | 남은 문서가 참조하는 이미지 | 참조가 없어지면 함께 삭제 |

## 정리 이력

2026-09-24 문서가 과도하게 늘어(로드맵 120개, state 199개, 가이드 66개, 검증 86개, 이미지 약 200MB)
필요한 문서만 남겼다. 삭제한 문서는 Git 이력에 그대로 있다.

```bash
git show dd864b4:docs/roadmaps/roadmap_02.md          # 삭제 직전 커밋에서 한 파일 보기
git ls-tree -r --name-only dd864b4 docs/ | less        # 당시 전체 목록
```

코드 주석이 가리키던 로드맵 절(예: roadmap_02 §4.4)도 이 방법으로 본다.

2026-09-27에는 완료한 로드맵122와 STATUS·ADR·연구 과제에 반영된 9월24일 작업 기록 7개를 정리했다.
이번 후속 브랜치의 삭제 직전 내용은 `git show 81299dd:docs/<경로>`로 확인한다.
`dev`에도 같은 정본 구조를 반영했다. `dev` 정리 직전 내용은 `git show 8ce6d95:docs/<경로>`로 확인한다.
최근 `dev` 전용 검증 기록 3개는 두 브랜치에 보존했고, 기존 측정 근거·오너 판정·ADR·법률 문서는 정리본에 유지한다.

## 규칙

- 현재 사실이 바뀌면 STATUS와 관련 안내를 즉시 고친다. 과거 수치·오너 판정을 새 결과처럼 덮어쓰지 않는다.
- 새 문서를 만들기 전에 기존 정본에 절을 추가할 수 있는지 먼저 본다. 로드맵마다 가이드·검증 문서를 새로 만들지 않고
  기능 영역별 문서에 누적한다.
- 파일명은 영어 소문자와 하이픈. 로드맵 `roadmap_XX.md`, ADR 번호·제목, state `YYYYMMDD_HHMMSS.md`는 유지한다.
  ADR 번호와 로드맵 번호는 서로 다른 체계다.
- 링크는 해당 파일 기준 상대 경로, 명령의 경로는 저장소 루트 기준. 문서를 옮기거나 지우면 링크·코드 주석·스크립트·
  `validation/release-results.json`의 근거 경로·AGENTS.md를 함께 고친다(`scripts/release-readiness.py`가 근거 파일 존재를 검사한다).
- 분류 결정의 배경은 [ADR-0013](adr/ADR-0013-문서-분류와-경로-규칙.md).

2026-09-27 구도·분석·비교 개선의 완료 로드맵127은 `git show c7b7786:docs/roadmaps/roadmap_127.md`에
보존했다. 구현·Linux 검증은 [기록](state/20260927_123530.md), 남은 판정은 [128](roadmaps/roadmap_128.md)에 있다.

2026-09-27 보고서 P0의 완료 로드맵129는 `git show 4e6aa75:docs/roadmaps/roadmap_129.md`로
보존했다. [개발 기록](state/20260927_134830.md)과 [다음 계획130](roadmaps/roadmap_130.md)을 따른다.
