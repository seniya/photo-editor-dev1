# v1 출시 준비 대조 — 로드맵105

> 2026-09-27: 모든 개발된 후속 기능을 `dev`에 통합했다([ADR-0128](../adr/ADR-0128-개발-기능의-dev-통합.md)).
> 이 문서의 기존 v1 범위·판정은 출시 기준으로 보존한다. 현재 `dev`는 DB v9이며,
> 새 후보에는 [추가 기능 Windows 확인](../guides/followup-owner-validation.md)도 필요하다. 기존 판정을 자동 승계하지 않는다.

2026-09-19 · **개발 측 No-Go / 오너 결정 대기**. 외부 배포하지 않았다.
작업/시간, [실제 기록](release-results.json),
[Windows 실행 순서](../guides/v1-owner-validation.md).

| 조건 | 이번 준비/검증 | 남은 근거 |
|---|---|---|
| R1 | 로드맵100 범위 고정 유지 | 새 기능 확대 없음 |
| R2 | 저장·충돌·pending·중단·복구 계약 대조, 두 사진 통합 회귀 추가 | W1/W2/W3 Windows NTFS·실제 작업 |
| R3 | 비교/이력→현재 명세 출력·undo/redo 회귀, 입력/배율 절차 | W1 신규 사용자·W3 실출력·W4 IME/DPI/클립보드 |
| R4 | 실행본 identity/hash·기간/GPU 누락·잘못된 수치 방지, Sony/DJI 실제 Vulkan | W5 Windows30분/1만 행·공식 E2c·화질 |
| R5 | DXC 패키지 누락 수정·고정 파일 검사, 현재 고지162개 수집 | W6 실제 Windows 패키지·설치/복귀, 법률/소스/지원/비용/이름 |
| R6 | schema2 후보/coverage/수용/결정 검사, 실제 미준비 반환 확인 | 위 항목과 후보 Windows 실행본·오너 Go/No-Go |

기존29개는 passed0/partial4/pending20/blocked5를 유지한다. 시나리오 W1~W6는 모두
pending. 후보 commit/SHA256은 실제 Windows 빌드를 선택하기 전 null이다.
`--validate-only`는0, 일반 실행은2이며 unresolved41개다. 이는41개의 서로 독립된
결함을 뜻하지 않는다. 조건/시나리오/후보/수용이 함께 열거된다.

P0 등록0건. P1 **PACKAGE-DXC 1건 fixed-linux**이며 Windows 미검증이므로 출시를 차단한다.
SONY-BRIGHT/EXPORT-RESIZE/EXPORT-MEMORY의 P2는 기존 상태를 유지하고 오너 수용은
미접수다. 알려진 문제라는 이유만으로 자동 면제하지 않는다.

## Linux 재검증 범위와 재사용

기본799/LibRaw869·실제 Vulkan 강제, 별도 Sony/DJI 표시6왕복·선택 복원1개,
Python25개(판정10/패키지12/DXC2/Dx12진단1), 두 clippy/fmt 통과.
PowerShell은 Linux pwsh에서 측정/패키지 문법과 fixture만 검사했다.
공식 고정 DXC ZIP의 SHA256과 실제7개 파일 해시를 대조했고 Windows 실행은 하지 않았다.

제품 GPU/RAW/색/저장/화면 구현·의존성·툴체인은 바꾸지 않았다. 기본/LibRaw 통합은
102 보존 계약의 현재 회귀와105 통합 근거로 한 번씩 수행했다. UI24화면·core wasm32·
성능 수치는 기존100 근거의 조건을 유지하고 반복하지 않았다. release 재빌드는
새 Linux 성능/배포 판정이 없어 생략했다. 기존 수치를 새 실측으로 보고하지 않는다.
Windows 패키지 변경에 대한 Linux fixture/고정 파일 검사는 실제 Windows 빌드로 대체되지 않는다.

## 다음 처리 순서

1. 오너가 후보 Windows 빌드 커밋/실행본 SHA256을 정하고 W1~W4를 실행한다.
2. W5의30분 실측·공식 E2c 기준/표본을 기록한다. 값이 없으면 blocked/pending을 유지한다.
3. W6 새 폴더 Dx12/DynamicDxc·기본 작업을 확인하여 PACKAGE-DXC를 Windows 재검증한다.
4. 오너5/6/14/70에서 소스 제공/법률/지원·제품/비용/배포 정책과 P2 수용을 기록한다.
5. 후보 변경 영향에 필요한 회귀만 실행하고 schema2 검사+수동 근거 대조 후 오너 결정을 받는다.

미완료는 원래102~104 항목으로 돌아간다. 새 기능 roadmap106은 만들지 않는다.
Go 이후에는 출시 결함 재현→최소 수정→기능 테스트→관련 Linux/Windows 회귀→
고지/지원 표 갱신→후보 재판정의 유지보수 순서를 사용한다. 실제 게시 범위는 오너 결정에 따른다.
