- 모든 함수에 주석을 작성한다.
- 로드맵의 중간 단계마다 사용자에게 묻거나 종료하지 않고 남은 개발·검증을 계속 진행한다. 주요 경계는 기록·커밋·푸시로 보존한다.
- 기능 작성 후 테스트를 작성한다.
- 작업 시간과 검증 범위는 `docs/guides/development-timing.md`에 따라 기록한다. 문서·주석만 바꾸면 로컬 코드 테스트를 생략하고, 작은 기능 수정은 관련 테스트를 우선한다. 저장·복구·GPU·동시성·빌드 설정 변경은 영향 범위에 맞춰 넓게 검증한다. 통과 후 변경이나 새 근거 없이 전체 검사를 반복하지 않는다.
- 주요 변경점이 생기면 commit 및 push 를 진행한다.
- 모든 개발된 기능과 수정은 변경 범위에 맞게 검증한 뒤 반드시 `dev`에 병합·커밋·푸시하고 오너에게 안내한다. 작업 브랜치는 임시로 사용할 수 있지만 완료된 기능을 별도 브랜치에만 남기지 않는다. DB·편집 형식의 비호환 변경도 `dev`에 통합하며, 이행·백업·구버전 복귀 제한과 Windows/PowerShell 확인 방법을 함께 안내한다. `dev` 반영은 Windows 검증 완료나 외부 출시 승인을 뜻하지 않는다.
- GitHub Actions의 Linux/Windows CI는 실행하지 않는다. 필요한 빌드·테스트는 현재 Linux 개발 시스템에서 변경 범위에 맞춰 수행하고, Windows 검증은 오너 PC에서 진행한다. 다른 CI 서비스나 self-hosted runner로 자동 대체하지 않는다 (docs/adr/ADR-0025-CI-중단과-로컬-Linux-검증.md).
- 개발은 Linux 시스템에서 진행하고, 사용자 테스트(오너 테스트)는 Windows 시스템에서 진행한다. 오너에게 실행·재현·검증 방법을 안내할 때는 Windows/PowerShell 기준으로 작성하며, Linux 개발 환경의 검증 결과와 Windows 오너 테스트 결과를 구분한다.
- docs/product/project.md 는 프로젝트의 목표이다.
- docs/roadmaps/roadmap_XX.md 는 프로젝트 개발 진행에 대한 계획이다. 단계별로 진행하고, 완료 후 다시 다음 계획을 작성한다.
- 진행 과정 중 주요한 기술 결정을 ADR 형식으로 정리한다. 배경, 결정, 검토한 대안, 예상되는 결과를 포함해서 docs/adr/ 아래 마크다운으로 저장한다.
- 큰 틀에서 작업이 완료 되면 해당 작업 내용을 저장하고, 다음 할일에 대한 내용을 작성한다. 날짜_시간 파일이름으로 docs/state 아래 마크다운으로 저장한다.
- 세션을 시작할 때 docs/STATUS.md 로 현재 기술 상태를 먼저 확인한다. 이 문서는 시점 기록이 아니라 **지금의 사실**이므로, 사실이 바뀌면 그 자리에서 갱신한다.
- 시도했다가 안 된 것과 의도적으로 미룬 것은 docs/research/research-agenda.md 에 근거와 함께 남긴다. 남기지 않으면 나중에 같은 것을 다시 시도하게 된다.
- 오너가 직접 처리해야 하는 작업(sudo, 하드웨어, 법률 검토 등)은 docs/OWNER-ACTIONS.md 에 누적한다. 작업 중 그런 항목이 생기면 이 문서에 추가하고, 세션을 시작할 때 이 문서의 미완료 항목을 먼저 확인한다.
- 문서 분류와 파일명 규칙은 docs/README.md 를 따른다. 문서를 이동하거나 이름을 바꾸면 문서 링크, 코드 주석, 스크립트 안내, AGENTS.md 의 경로 참조도 함께 갱신한다.

<!-- graft:start -->
## Graft — repo context graph

This repo is indexed in `graft/`: small linked markdown nodes that explain each
system and carry exact file:line spans, kept in sync with the code through git.

For ANY task here — understanding how something works, finding where code lives,
or scoping a change — get context from the graph before grepping or opening
source files. Re-ask freely (it's cheap) and reuse literal identifiers you
already have (symbol, error string, file name) as the query. New to this repo?
Run `graft map` first — a token-budgeted orientation (dir clusters, hubs,
hotspots), no LLM, no key.

- Run `graft ask "<your question>" --source` → ranked nodes with the relevant
  code spans inlined (each hit's ≤8-line crux by default; `--full` for whole
  definitions when the crux isn't enough). Match the tool to the task shape:
  for understanding or editing, the top node IS the answer — cite its
  `covers:` file:line spans and edit straight from `--source`. For
  exhaustive tasks ("every occurrence / every caller of this pattern"), ranked
  results are top-N, not complete — run `graft grep "<literal>"` instead
  (exhaustive over indexed files, grouped by enclosing symbol), falling back
  to raw `grep -rn` only for unindexed files.
- `graft skeleton <file>` → every definition's signature + span, ~10× cheaper
  than reading the file; use it to skim an API surface.
- `graft callers <symbol>` gives precomputed, exact edges — who calls this.
  Add `--direction out` for what it calls, or `--depth N` to walk
  transitively for the full blast radius. For structural questions, skip
  ranking and use this directly.
- Or browse: `graft/INDEX.md` lists every node; follow the links.
- Monorepos and folders of multiple repos rank fairly across sub-projects —
  hits carry `[scope/]` labels naming which one they're from. Narrow with
  `graft ask "<task>" --in <scope>/` once you know where you're working.

If a returned span is truncated ("+N more lines"), open the file at that exact
range before finalizing. Only open source files when a node genuinely lacks a
needed detail, and then at the exact file:line the node points to — never
re-read whole files.

After big code changes, refresh the graph with `graft build` (deterministic,
no API key, $0).
<!-- graft:end -->
