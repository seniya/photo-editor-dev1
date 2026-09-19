# 문서 안내

> 최종 갱신: 2026-09-19 · 개발 Linux / 오너 테스트 Windows

문서는 역할별로 분류한다. 제품 목표, 실행 계획, 설계 설명, 검증 근거를 각각 찾을 수
있도록 구성했으며, 현재 상태와 오너 작업은 세션 진입점으로 최상위에 둔다.

```text
docs/
├── README.md             문서 안내와 분류 규칙
├── STATUS.md             지금의 구현·검증 상태
├── OWNER-ACTIONS.md      오너가 처리할 작업
├── product/              제품 목표·범위·성공 기준
│   └── project.md
├── roadmaps/             단계별 개발 계획과 진행 이력
│   └── roadmap_01.md ~ roadmap_101.md
├── design/               설계 원리·형식·호환성 설명
│   ├── working-color-space.md
│   └── xmp-compatibility.md
├── adr/                  채택한 결정·대안·결과
├── validation/           지원 범위·성능·색·화질 검증
│   └── e3-visual-review.md 등
├── guides/               실행·개발·테스트 절차
│   └── run-studio.md
├── research/             실패·보류 과제와 재개 조건
│   └── research-agenda.md
├── reviews/              날짜별 검토·점검 보고서
├── legal/                라이선스·배포 고지
├── state/                날짜_시간별 작업 기록과 다음 할 일
└── images/               문서가 참조하는 이미지
    └── e3/
```

세션을 시작할 때 [현재 기술 상태](STATUS.md)와 [오너 작업의 미완료 항목](OWNER-ACTIONS.md)을
먼저 확인한다. 문서의 “계획 채택”, “구현 완료”, “검증 통과”는 서로 다른 상태다.

| 알고 싶은 것 | 기준 문서 | 읽는 방식 |
|---|---|---|
| 지금 구현·검증된 것 | [STATUS](STATUS.md) | 현재 사실. 코드·검증 근거가 바뀌면 즉시 갱신 |
| 제품 목표와 완료 모습 | [project](product/project.md) | 목표를 현재 구현으로 해석하지 않음 |
| 채택한 기술 결정과 이유 | [ADR 색인](STATUS.md#4-결정-색인-adr) | 상태와 적용 범위 확인. 후속 ADR이 변경한 결정은 이전 결론과 구분 |
| 다음 개발 순서 | [roadmap_101](roadmaps/roadmap_101.md) | 현상 undo/redo 상태 안내 계획.96~100의 [이력 탐색](validation/edit-history.md)은 개발·Linux 검증 완료 |
| 이전 단계 진행 이력 | [roadmap_01](roadmaps/roadmap_01.md), [roadmap_02](roadmaps/roadmap_02.md), [roadmap_03](roadmaps/roadmap_03.md), [roadmap_04](roadmaps/roadmap_04.md) | 첫머리의 현재 판정과 본문의 날짜별 이력을 구분 |
| Dx12 시작 정지 | [조사](research/dx12-startup.md), [Windows 비교](guides/dx12-startup.md) | FXC/DXC 진단·오너 결과 별도 |
| 실행·Windows 테스트 | [studio 실행 안내](guides/run-studio.md), [OWNER-ACTIONS](OWNER-ACTIONS.md) | 현재는 소스 빌드. 오너 명령은 PowerShell 기준 |
| 개발 시간·검증 생략 기준 | [운영 안내](guides/development-timing.md), [첫 측정](validation/development-timing.md) | 시간은 기존 state에 기록, CI와 실제 대기 구분 |
| 실패·보류·재개 조건 | [research-agenda](research/research-agenda.md) | 부정적 결과와 보류 이유를 보존 |
| 실제 지원과 측정 조건 | 아래 측정 문서 | 샘플·OS·파이프라인·측정 구간을 함께 확인 |
| 배포 의무 준비 | [third-party-notices](legal/third-party-notices.md) | 아직 초안. 전체 배포 고지·법률 검토 완료가 아님 |
| 특정 시점의 작업 내용 | `state/날짜_시간.md` | 당시 기록. 현재 사실을 찾는 첫 문서로 사용하지 않음 |

현재 채택한 방향은 [ADR-0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md)의
**DB 정본 + XMP 동기화**다. [ADR-0027](adr/ADR-0027-개발-로드맵과-오너-검증-분리.md)에 따라
개발 계획과 Windows 오너 검증은 별도 관리하며, 오너 결과 대기만으로 다음 개발을 막지 않는다. 현재 studio는 소량 라이브러리와 SQLite 편집 저장을 제공한다.
03-C에서 XMP 보존 동기화·선별/기본 검색·편집 썸네일을 연결했고 촬영정보 추출·검색과 DB v2 이행까지 구현했다. [저장 계약](design/catalog-storage.md)을 참고한다.
03-D는 [디스크 캐시와 1만 행 질의](validation/library-benchmark.md)와 [백그라운드 전체 준비](validation/background-thumbnail.md)까지 진행했다. 1600px 큰 프리뷰·별도 캐시와 가시 요청 폐기도 연결했다. 전체 화면·자원 판정은 남았다.
03-D 정렬·03-E 재연결/복구 UI도 구현했고 [Linux 검증](validation/library-completion.md)과
[Windows 종합 실행/측정 절차](guides/library-owner-validation.md)를 준비했다. 로드맵 03은 개발 완료이며 Windows 종합 판정은
[오너 검증 #10](OWNER-ACTIONS.md#로드맵-03에서-이관한-검증)에서 추적한다. 로드맵 04도 개발·Linux 검증을 마쳤고
[기본 편집·출력 Windows 절차](guides/editing-owner-validation.md)를 준비했다. 로드맵 05의 베타 준비도 개발·Linux 검증 완료이며 로드맵 06의 출시 근거/설치 도구·축소 화질 개선도 개발 완료했다.
로드맵 07의 출력/UI 개발·Linux 통합 검증과 최종 측정/전후 화면을 완료했다. 로드맵 08의 작업 재개·출력 재사용·보정 연결도 개발·Linux 검증을 마쳤다. 로드맵 09의 기본 제공 사전 설정·비교/강도·정밀 값·재현 기록도 개발·Linux 검증을 완료했다.
[09 사용 안내](guides/presets.md), [검증·화면](validation/presets.md). 로드맵 10의 최근/즐겨찾기·정밀 그룹/차이·숫자 묶음 검토도 개발·Linux 검증 완료다.
[10 안내](guides/preset-repeat.md), [검사/화면](validation/preset-repeat.md). 카메라 곡선의 공개 정밀 입력·수정/해제·v2 재현은 로드맵 11에서 개발했다.
[11 안내](guides/camera-curve.md), [검증·화면](validation/camera-curve.md). Windows/외부 출시 판정은 별도이며 로드맵 12의 원본 확인 재현 JSON도 개발·Linux 검증 완료다.
[12 안내](guides/verified-replay.md), [검증·화면](validation/verified-replay.md). 로드맵 13의 재현 초안 비교·명시적 출력 조건 재사용도 개발·Linux 검증을 완료했다.
[13 안내](guides/replay-comparison.md), [검증·화면](validation/replay-comparison.md). 로드맵 14의 첫 사용·선택 보정 흐름도 개발·Linux 검증을 마쳤다.
[14 안내](guides/photo-workflow.md), [검증·화면](validation/photo-workflow.md). 로드맵 15의 사용자 보정 저장·재사용도 개발·Linux 검증을 마쳤다.
[15 안내](guides/user-presets.md), [검증·화면](validation/user-presets.md). 로드맵 16의 사용자 정의 이동·백업도 개발·Linux 검증을 마쳤다.
[16 안내](guides/preset-transfer.md), [검증·화면](validation/preset-transfer.md). 로드맵 17의 사용자 정의 탐색·반복도 개발·Linux 검증을 마쳤다.
[17 안내](guides/user-preset-repeat.md), [검증·화면](validation/user-preset-repeat.md). 로드맵 18의 일괄 사전 설정 검토·결과도 개발·Linux 검증을 마쳤다.
[18 안내](guides/batch-preset-review.md), [검증·화면](validation/batch-preset-review.md). 로드맵 19의 보정 복사 일괄 검토·최근 결과 재열기도 개발·Linux 검증을 마쳤다.
[19 안내](guides/batch-copy-review.md), [검증·화면](validation/batch-copy-review.md). 로드맵 20의 제한된 일괄 이력·복구·후속 행동도 개발·Linux 검증을 마쳤다.
[20 안내](guides/batch-history.md), [검증·화면](validation/batch-history.md). 로드맵 21의 이동 가능한 카탈로그 작업 묶음도 개발·Linux 검증을 마쳤다.
[21 안내](guides/catalog-bundle.md), [검증·화면](validation/catalog-bundle.md). 로드맵 22의 내용 확인 원본 루트 일괄 재연결도 개발·Linux 검증을 마쳤다.
[22 안내](guides/source-relink.md), [검증·화면](validation/source-relink.md). 로드맵 23의 재연결 후 XMP 일괄 검토·정합도 개발·Linux 검증을 마쳤다.
[23 안내](guides/xmp-reconcile.md), [검증·화면](validation/xmp-reconcile.md). 로드맵 24의 카탈로그 정본
XMP 일괄 재구축·출력 후 재파싱 검증도 개발·Linux 검증을 마쳤다.
[24 안내](guides/xmp-rebuild.md), [검증·화면](validation/xmp-rebuild.md). 로드맵 25의 읽기 전용
카탈로그 무결성 점검·제한 보고서도 개발·Linux 검증을 마쳤다.
[25 안내](guides/catalog-integrity.md), [검증·화면](validation/catalog-integrity.md). 로드맵 26의 1만 장
탐색·응답성과 로드맵 27의 제한 5만 장 가져오기·재개·장시간 운용도 개발·Linux 검증을 마쳤다.
[26 안내](guides/catalog-exploration.md), [검증·화면](validation/catalog-exploration.md),
[27 안내](guides/catalog-operation.md), [검증](validation/catalog-operation.md).
[로드맵 28](roadmaps/roadmap_28.md)의 수동 렌즈 보정은 A~L 개발·Linux 검증을 완료했다.
[28 검증](validation/manual-lens.md), [Windows 안내](guides/manual-lens.md).
[로드맵 29](roadmaps/roadmap_29.md)의 고정밀 TIFF 출력도 개발·Linux 검증 완료다. [29 검증](validation/tiff-export.md), [Windows 안내](guides/tiff-export.md). [로드맵 30](roadmaps/roadmap_30.md)의 수동 노이즈 감소도 개발·Linux 검증 완료다. [30 검증](validation/manual-denoise.md), [Windows 절차](guides/manual-denoise.md). [로드맵 31](roadmaps/roadmap_31.md)의 수동 선명화도 개발·Linux 검증 완료다. [31 검증](validation/manual-sharpen.md), [Windows 절차](guides/manual-sharpen.md). [로드맵 32](roadmaps/roadmap_32.md)의 디테일 가속도 개발·Linux 검증 완료다. [32 검증](validation/detail-pipeline.md), [Windows 안내](guides/detail-pipeline.md). [33 UI 개편](roadmaps/roadmap_33.md)도 개발·Linux 검증을 완료했다. [UI 안내](guides/workspace-ui.md), [검증·화면](validation/workspace-ui.md). [34 비동기 미리보기](roadmaps/roadmap_34.md)도 개발·Linux 검증을 완료했다. [검증](validation/async-preview.md), [Windows 안내](guides/async-preview.md). [35 반복 미리보기](roadmaps/roadmap_35.md)·[36 배치 복원](roadmaps/roadmap_36.md)의 [검증](validation/preview-workspace-repeat.md)과 [Windows 안내](guides/preview-workspace-repeat.md)를 제공한다. [37](roadmaps/roadmap_37.md) 원본 재사용도 완료했다. [검증](validation/source-reuse.md), [Windows 안내](guides/source-reuse.md). 38~40도 [개발·검증](validation/responsive-export.md)을 완료했다. 41~43 원본 준비/탐색/진단을 개발·[Linux 통합 검증](validation/source-navigation.md)을 완료했다. 44·45 파생 이미지와46 폴더 입력도 개발·Linux 검증을 마쳤으며 다음은 [71](roadmaps/roadmap_71.md)이다. Dx12/DXC 시작·기본 사용은 오너 확인 완료이며 상세 입력/출력은 별도다.
[Windows 베타 안내](guides/beta-guide.md)와 [검증 근거](validation/beta-readiness.md)를 제공한다.
C1의 Windows 수치, E2c의 공식 기준값, Nikon HE의 제품 지원 정책은 여전히 미완료다.

검증 근거와 관련 설계 문서는 다음과 같이 나뉜다.

| 문서 | 근거의 범위 |
|---|---|
| [사진 중심 UI](validation/workspace-ui.md) | 사진 공간·보정 분류·숫자 입력·처리/저장 상태·8화면·Windows 미판정 |
| [디테일 단계 분리](validation/detail-pipeline.md) | 원본 호환·가시 타일·캐시/자원·실제 RAW/60MP·콜드/변경별 성능·Dx12 미판정 |
| [수동 선명화](validation/manual-sharpen.md) | 원본 반경/CPU·GPU·PED6/44값·복사·8화면·낮은 맞춤 해상도와 원본 비용 검증 |
| [수동 노이즈 감소](validation/manual-denoise.md) | 원본 3×3·CPU 품질/질감 손실·PED5/XMP/v4/복사·Vulkan/13종/60MP·12화면과 고ISO/Windows 미판정 |
| [16-bit TIFF 출력](validation/tiff-export.md) | 선형 float·RGB16/sRGB ICC·행 기록·버전/큐·실제 RAW/60MP와 Windows 미판정 |
| [수동 렌즈 보정](validation/manual-lens.md) | PED4/XMP/정밀·재현 이행, CPU/GPU·EXIF/타일·실제 RAW/60MP·맞춤 축소와 Windows 미판정 |
| [5만 장 카탈로그 운영](validation/catalog-operation.md) | 32장 chunk·재개/경합·동적 질의와 깊은 페이지·30분 DB/RAM/WAL·500페이지/논리 텍스처·실제 RAW/Vulkan 화면과 Windows 미판정 |
| [1만 장 카탈로그 탐색](validation/catalog-exploration.md) | 요청 세대·가시 자원/썸네일 우선순위·복합 필터·경로 없는 지표·1만 사진/최소 창과 Windows 미판정 |
| [카탈로그 무결성 점검](validation/catalog-integrity.md) | DB quick/full·필수 행, RAW/XMP/캐시·부속 구분, 경로 없는 제한 보고서·재검증, 1만 사진·실제 RAW/최소 창과 Windows 미판정 |
| [카탈로그 정본 XMP 재구축](validation/xmp-rebuild.md) | 최신/누락/대기/충돌/손상·제한 계획·baseline 비소유 복원·원자 공개/재파싱·부분 결과·1만 사진·실제 RAW/최소 창과 Windows 미판정 |
| [XMP sidecar 일괄 정합](validation/xmp-reconcile.md) | 제한 읽기·소유 그룹 차이·사진별 선택·원문/revision 재검사·DB 우선/파일 부분 결과·1만 사진·실제 RAW/최소 창과 Windows 미판정 |
| [원본 루트 일괄 재연결](validation/source-relink.md) | 성분 경계 매핑·4-worker SHA-256·적용 직전 재검사·원자 위치 갱신·1만 사진·실제 RAW/최소 창과 Windows 미판정 |
| [카탈로그 작업 묶음](validation/catalog-bundle.md) | 제한 `.pewb`·스냅숏/해시·새 디렉터리 복원·1만 사진·실제 RAW·최소 창과 Windows 미판정 |
| [일괄 이력·복구](validation/batch-history.md) | v1/상한·원자 병합/격리·재시작·사진 찾기/선택 실패·revision·실제 RAW/최소 창과 Windows 미판정 |
| [작업 공간 재개·반복](validation/workspace-resume.md) | UI v1 실패 보존·ID 복원·대상 확인·공통 보정 그룹·실제 RAW 반복/화면과 Windows 미판정 |
| [대형 출력·작업 공간](validation/large-export-ui.md) | 07 메모리/타일·취소/저장·공통 UI·실제 egui 입력/화면과 Windows 미판정 |
| [출시 후보 개발](validation/release-candidate.md) | 06 고지/설치/출시 근거 도구·축소 화질·실제 RAW 전후 비교와 Windows 미판정 |
| [베타 준비](validation/beta-readiness.md) | 버전·진단·패키징 입력·키보드·실제 RAW 8회 반복의 Linux 근거 |
| [기본 편집·일괄 출력](validation/basic-editing.md) | 로드맵 04의 저장·실제 GPU·출력 통합, Linux 검사와 Windows 미확인 범위 |
| [camera-matrix](validation/camera-matrix.md) | 코퍼스 13개 파일의 메타데이터·임베디드 프리뷰·센서 경로 |
| [phase0-benchmark](validation/phase0-benchmark.md) | 날짜·조건별 GPU 현상·열기·메모리 측정 |
| [open-time](validation/open-time.md) | CLI 디코딩·프리뷰 준비 경로. 전체 UI/임포트 시간과 별도 |
| [color-accuracy](validation/color-accuracy.md) | 차트·설정별 E2a/b 기록, E2c 미판정 |
| [demosaic-quality](validation/demosaic-quality.md) | 합성 입력의 알고리즘 비교와 한계 |
| [E3 육안 판정](validation/e3-visual-review.md) | Fuji 한 샘플의 두 크롭을 본 오너 판정 |
| [highlight-detail](validation/highlight-detail.md) | 합성 중성 입력의 밝기 순위와 하이라이트 여유 |
| [working-color-space](design/working-color-space.md) | 톤 단계 불변성, HSL 도입 후 sRGB 기준 유지 판단 |
| [xmp-compatibility](design/xmp-compatibility.md) | 현재 왕복 필드·파서·저장의 한계와 향후 보존 계약 |

문서가 어긋나면 목표·결정·실제 구현·실험 시점을 먼저 구분한다. 현재 상태 설명이 코드와
다르면 코드를 확인해 STATUS를 고치고, 결정을 바꾸는 일은 ADR에 남긴다. 날짜가 붙은
실험 수치와 과거 `state/` 기록을 최신 값으로 덮어쓰지 않는다.

로드맵20~65는 [ADR-0046](adr/ADR-0046-로드맵-개발-주기와-완주-단위-확대.md)에 따라
기본 10개 이상의 독립 개발 항목을 계약부터 통합 검증까지 한 주기로 묶었다. 66~70은 최신 오너 요청에 따라 각 약30분 예상 단위로 계획했다. [운영 안내](guides/development-timing.md)를 따른다. 문서·테스트를
잘게 나눠 개수만 채우지 않으며, 긴 주기의 중간 사실은 state와 주요 변경 커밋으로 보존한다.

[방향성 검토](reviews/20260905-roadmap-review.md)는 수용 전 문제와 제안의 기록이다.
수용 후 반영 내용과 남은 검증은 [2026-09-05 문서 정합성 점검](reviews/20260905-documentation-audit.md)에 있다.

새 문서를 추가할 때는 주된 목적에 따라 폴더를 고른다. `design/`은 동작 원리와 계약,
`adr/`은 왜 그 결정을 내렸는지, `validation/`은 무엇을 어떻게 검증했는지를 기록한다.
`research/`는 살아 있는 과제 목록이고 `reviews/`는 특정 날짜에 수행한 검토 결과다.

파일명은 일반 문서에 영어 소문자와 하이픈을 사용한다. 로드맵의 `roadmap_XX.md`,
기존 ADR의 번호·제목, 상태 기록의 `YYYYMMDD_HHMMSS.md`는 식별과 이력 유지를 위해
계속 사용한다. 날짜별 검토 보고서는 `YYYYMMDD-topic.md`로 작성한다.
ADR 번호와 로드맵 번호는 서로 다른 체계이므로 파일 이동으로 다시 매기지 않는다.

문서 링크는 해당 파일 기준 상대 경로를 쓰고, 저장소에서 직접 실행하는 명령의 경로는
저장소 루트 기준을 유지한다. 이동할 때는 이미지 링크·코드 주석·스크립트 안내·AGENTS.md도
갱신한다. 과거 상태 기록의 판단과 수치는 보존하되 탐색용 경로 참조는 새 위치로 갱신한다.
이전 커밋에서의 실제 파일 위치는 Git 이력으로 확인한다.

분류 결정과 검토한 대안은 [ADR-0013](adr/ADR-0013-문서-분류와-경로-규칙.md)에 있다.

[46 폴더 입력 준비](roadmaps/roadmap_46.md)의 개발·Linux 검증을 완료했다. [검증](validation/folder-input.md), [Windows 안내](guides/folder-input.md). 다음은 [71](roadmaps/roadmap_71.md)이다.

[47~50 XMP 준비·복구·일괄 검토·진단](validation/xmp-scheduling.md)을 개발·Linux 검증 완료했다. [Windows 안내](guides/xmp-scheduling.md).

[56~60 일괄 XMP 사진별 적용](validation/xmp-application.md)의 개발·Linux 검증을 완료했다. [Windows 안내](guides/xmp-application.md).

[61~65 비모달 XMP 검토](validation/nonmodal-xmp-review.md)를 개발·Linux 검증 완료했다. [Windows 안내](guides/nonmodal-xmp-review.md).

[66~70 XMP 검토 자원](validation/xmp-review-resources.md), [Windows 안내](guides/xmp-review-resources.md).

[84~90 후보 비교·검토 도구](validation/adjustment-comparison.md), [Windows 안내](guides/adjustment-comparison.md).
91의 [초기값 되돌리기](validation/adjustment-initial.md)도 개발·Linux 검증 완료다.
92~95의 [비교 작업 공간](validation/comparison-workspace.md)도 개발·Linux 검증 완료다.
96~100의 [보정 이력 탐색](validation/edit-history.md) 개발·Linux 검증 완료. 다음은 [101](roadmaps/roadmap_101.md)이다.
