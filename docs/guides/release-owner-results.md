# Windows 결과 접수와 결함 우선순위

> 2026-09-19 갱신: [v1 범위](../product/v1-scope.md)는 고정했으며 외부 출시는 미준비다.
> 현재 실행 순서와 완료 기준은 [R1~R6·Windows W1~W6](../product/v1-release-criteria.md)를 따른다.
> 아래 기존 O4/O5/O6 절차는 세부 실행 자료이며 로드맵100까지의 전체 판정을 대신하지 않는다.

로드맵 06-A. [현재 판정 데이터](../validation/release-results.json)는 Linux 통과와
Windows 오너 판정을 분리한다. 새 보고의 근거는 기존 OWNER-ACTIONS 또는 날짜별
state/validation 문서에 남기고 해당 항목에서 연결한다. 여러 항목을 한 번에 통과로
바꾸지 않으며 ‘대부분 정상’ 보고는 실행 범위가 확인된 항목의 부분 근거로만 쓴다.

## 결과 양식

아래 내용을 텍스트로 기록한다. 모르는 항목은 미측정/미확인으로 둔다.

```text
출시 조건/시나리오: R1~R6 / W1~W6 (실제로 실행한 세부 범위)
기존 판정 ID: F1~F10 / O4-1~5 / O5-1~4 / O6-1~3 / C1 / E2c / 외부 결정 ID
연결한 OWNER-ACTIONS 번호:
실행 커밋 (앱 정보 또는 studio.exe --version):
실행일:
Windows 버전 / GPU / 드라이버 / 실제 백엔드:
DPI / 표시 색 관리:
사진 수·형식 / 저장 장치 / 캐시 준비 상태:
실행 단계:
기대 결과:
실제 결과 / 수치 / 반복 횟수:
진단 파일·검증 기록 경로 (개인 정보 확인 후):
```

편집/출력/복구 문제는 사용한 DB와 원본을 보존하고 임의로 삭제하지 않는다. 진단 파일은
선택적으로 직접 저장하며 자동 전송하지 않는다. 색·화질 보고는 촬영 원본의 특성과
편집기 보정 값을 구분한다. Sony 밝은 원본 문제는 이미 이 조건을 명확히 기록했다.

## 우선순위와 처리

| 등급 | 영향 | 처리 |
|---|---|---|
| P0 | 원본/편집 데이터 손실·잘못된 덮어쓰기 | 출시 차단, 재현·보존·복구부터 처리 |
| P1 | 기본 가져오기/저장/출력/실행 불가, 반복 충돌 | 출시 차단, 수정 후 Windows 재검증 |
| P2 | 특정 조건의 화질/성능 제한, 우회 가능 | 조건·지원 범위를 공개하고 근거로 우선순위 결정 |
| P3 | 문구·편의·경미한 배치 문제 | 관련 기능 작업에서 처리 |

Linux에서 고친 결함은 `fixed-linux`, 실제 Windows에서 확인한 뒤 `verified-windows`로
구분한다. 알려진 P2/P3를 자동으로 숨기거나 출시 승인으로 해석하지 않는다.

개발/릴리스 담당자는 Python 3.11 이상이 설치된 PowerShell에서 실행한다:

```powershell
python scripts\release-readiness.py --validate-only
python scripts\release-readiness.py
```

첫 명령은 기록 형식·근거를 확인한다. 두 번째는 미판정/차단 항목이 있으면 종료 코드 2,
기록 오류는 1, 기록상 필수 조건이 모두 충족되면 0이다. 실제 배포나 오너 승인 행위는
하지 않는다. 현재 기록은 출시 미준비가 정상 결과다. 앱 실행에는 Python이 필요 없다.

## 통합 시나리오 완료와 후보 대조

한 기록을 여러 항목에서 참조할 때 각 항목의 기대 결과를 실제로 확인했는지 적는다.
Windows 기본 사용 성공·기존 버전의 O4 성공만으로 새 정밀/복구/비교/이력 범위를 채우지 않는다.
W1 첫 사용은 신규/기존 사용자·도움 여부와 경과 시간을 구분한다. P2/P3에는 공개 안내·우회와
오너 수용 결정을 남긴다. 후보가 바뀌면 이전 근거의 재사용 사유 또는 영향받은 재검증 결과를 적는다.
schema2 검사기는 후보·W1~W6 coverage·수용/오너 결정의 기록도 검사한다.
실제 수행 범위와 정책 타당성은 R6에서 수동 대조한다. 문서 형식 검사 성공을 Windows 실행이나 출시 승인으로 표시하지 않는다.

## schema2 후보와 통합 기록

release-results.json의 기존 gates/defects는 유지한다. `release.candidate`에 Windows
실행본의 전체40자리 commit과64자리 executable_sha256을 함께 기록한다. 빌드 전에는
둘 다 null이며 미준비다. `studio.exe --version`과 `Get-FileHash`로 확인한다.

`release.scenarios`의 각 항목은 pending/partial/blocked로 둘 수 있다. 실제로 모두
확인한 경우에만 passed로 바꾸고 다음을 기록한다: 같은 후보 commit/executable_sha256,
platform=`windows`, date(YYYY-MM-DD), steps/expected/actual, os/gpu/backend/driver/dpi/data_cache,
evidence(저장소 내 상세 결과 문서), coverage(실제로 확인한 아래 하위 ID).

| 묶음 | 필수 coverage ID |
|---|---|
| W1 | startup, import-select, edit-export-restart, new-user |
| W2 | hashes, photo-isolation, save-failure, interruption-pending, external-xmp-lock, partial-cancel, relink, backup-bundle |
| W3 | presets-copy, curve-replay, lens-denoise-sharpen, comparison-history, current-export, undo-redo-restart, jpeg-png-tiff, conflict-cancel-retry |
| W4 | dpi-sizes, ime-paths, keyboard-focus, clipboard |
| W5 | catalog-mixed, cache-first-display, input-frame-query, resources-30min, engine, chart-e2c, photo-quality |
| W6 | package-identity, notices-sources-dxc, fresh-install, update-rollback, policies |

coverage는 세부 근거를 가리키는 체크 기록이다. 문자열을 채웠다고 검사기가 실제 화질/
30분 운용을 확인한 것은 아니다. [W1~W6 절차](v1-owner-validation.md)의 각 기대/실제 결과를
evidence 문서에 남긴다. 과거 gate를 재사용하면 `reviewed_for`(현재 전체 commit),
`reuse_reason`(영향 분석)을 기록한다. W 시나리오는 현재 실행본에 맞춰 재검증한다.

verified-windows 결함에는 현재 후보 commit/executable_sha256과 date/steps/expected/actual을
기록한다. 미해결 P2/P3의 acceptance는 commit/date/decision_by/workaround/support_scope,
disclosure(공개 안내 경로 목록)/evidence(실제 오너 수용 근거 목록)를 갖춘다.
P0/P1의 fixed-linux는 수용으로 우회할 수 없다.

`release.decision`의 pending/no-go를 유지하다가 실제 오너 Go 접수 시에만 status=`go`,
같은 commit/executable_sha256, decision_by/date/scope(배포 허용 범위), evidence를 기록한다.
Go를 적어도 남은 gate/시나리오/결함이 있으면 ready는 false다. 검사 성공은 배포 실행이 아니다.
