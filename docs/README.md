# 문서 안내

> 갱신: 2026-09-23 · 개발 Linux / 오너 테스트 Windows

세션은 [STATUS](STATUS.md)와 [OWNER-ACTIONS](OWNER-ACTIONS.md)의 미완료 항목에서 시작한다.
v1 범위는 고정했으며 [102](roadmaps/roadmap_102.md) 보존 검증과 [103](roadmaps/roadmap_103.md) 측정 준비를 마쳤다.
104의 DXC 패키지 보완·105의 개발 대조까지 진행했으며 [최종 상태는 No-Go/외부 근거 대기](validation/v1-release-review.md)다.
Windows 통합 검사는 [W1~W6 실행 자료](guides/v1-owner-validation.md)를 따른다.
구현 완료·Linux 검사·Windows 통과·외부 출시 결정은 서로 다르다.

오너가 요청한 출시 차단·후속 기능의 통합 계획은 [107](roadmaps/roadmap_107.md), 세부 계획은
108~116이다. 111 색 편집/112 제한 마스크와113~115의 분류/평가/서명 도구를 구현했다.
109 수명 예약·112 마스크 복사/사전 설정·115 개발 설치 빌더·116 기존 캐시 기준선을 추가했다.
AI 추론/자동 업데이트·앱+DB 복귀 등 개발 잔여와 외부 판정은 미완료이며 기존 v1 범위/판정은 유지한다. [ADR0099](adr/ADR-0099-출시-보완과-후속-기능의-단계별-개발-계획.md).

| 알고 싶은 것 | 정본 |
|---|---|
| 제품 목표 | [project](product/project.md) |
| v1 포함/제외와 변경 규칙 | [v1-scope](product/v1-scope.md) |
| 출시 완료 조건·Windows 통합 순서 | [v1-release-criteria](product/v1-release-criteria.md) |
| 지금의 기술 상태 | [STATUS](STATUS.md) |
| 남은 개발 순서 | [107 통합 계획·의존성](roadmaps/roadmap_107.md) · [102 보존](roadmaps/roadmap_102.md)~[105 출시 판정](roadmaps/roadmap_105.md)·[106 UI](roadmaps/roadmap_106.md)의 잔여 + 108~116 후속 계획 |
| 실제 출시 판정 기록 | [release-results.json](validation/release-results.json), [결과 양식](guides/release-owner-results.md) |
| 실행·Windows 검증 | [run-studio](guides/run-studio.md), [OWNER-ACTIONS](OWNER-ACTIONS.md) |
| 저장/복구·호환 원리 | [catalog-storage](design/catalog-storage.md), [xmp-compatibility](design/xmp-compatibility.md) |
| 결정과 대안 | [ADR 색인](STATUS.md#4-결정-색인-adr), [범위 고정 ADR0095](adr/ADR-0095-v1-범위-고정과-출시-조건-중심-로드맵.md) |
| 실패·보류·재개 조건 | [research-agenda](research/research-agenda.md) |
| 배포 고지 | [third-party-notices](legal/third-party-notices.md), [notice-inventory](legal/notice-inventory.md) — 실제 배포/법률 판정은 미완료 |
| 개발 시간·검증 범위 | [development-timing](guides/development-timing.md) |

오너 요청의 추가 시각 정제는 [106](roadmaps/roadmap_106.md)과 [검증 화면](validation/ui-refinement.md)을 따른다.

## 분류

| 경로 | 역할 |
|---|---|
| product/ | 제품 목표·범위·출시 완료 기준 |
| roadmaps/roadmap_01.md ~ roadmap_118.md | 01~100 당시 개발 이력, 101 재편, 102~106 개발/외부 판정 분리, 107 통합 계획, 108~110 개발/외부 판정 분리, 111~115 개발/잔여 분리,116 후속 계획, 117·118 오너 입력 없는 잔여 개발 |
| design/ | 설계·저장 형식·호환 계약 |
| adr/ | 채택 결정의 배경·대안·결과 |
| validation/ | 실제 검사·성능·화질 근거와 판정 자료 |
| guides/ | 실행·개발·오너 테스트 절차 |
| research/ | 실패·보류 과제와 재개 조건 |
| reviews/ | 날짜별 검토 결과 |
| legal/ | 라이선스·배포 고지 자료 |
| state/ | 날짜_시간별 작업·검증·시간·다음 할 일 |
| images/ | 문서에서 참조하는 이미지 |

01~100과 날짜별 state/validation 수치는 당시 근거다. 오래된 “다음 계획”을 현재 지시로
사용하지 않는다. 현재 순서는 이 안내·STATUS·제품 목표에서 관리한다. v1 출시 조건에
연결되지 않는 기능 추가는107의 후속 개발선 계획으로 관리한다. Windows 오너 결과 대기는 다른 출시 준비를
막지 않지만 외부 출시 미준비 상태를 없애지 않는다. CI는 계속 중단한다.

## 주요 검증 근거

최신 [96~100 이력](validation/edit-history.md), [92~95 비교 작업 공간](validation/comparison-workspace.md),
[84~90 후보 비교](validation/adjustment-comparison.md), [91 초기값 복원](validation/adjustment-initial.md),
[76~80 키보드](validation/keyboard-workflow.md)는 Windows 판정과 별도로 읽는다.

| 문서 | 근거의 범위 |
|---|---|
| [새 색 편집·마스크](validation/color-masks.md) | 자유 곡선/그레이딩·4×16선분·저장/실제GPU·60MP 출력, Windows 잔여 |
| [색공간 비교](validation/working-color-space-comparison.md) | BT.2020 합성 비교·기존 sRGB 유지·실사진/E2c 미판정 |
| [RAW 지원 조사](validation/support-expansion.md) | Canon hvcC·고정Rawler 센서 비교와 미채택 근거 |
| [AI 평가 계약](validation/local-ai-evaluation.md) | 마스크 품질/측정·누수/상한 평가기, 실제 모델/추론 미구현 |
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

## 갱신 규칙

문서가 어긋나면 목표·결정·실제 구현·실험 시점을 구분한다. 현재 사실이 바뀌면 STATUS와
관련 안내를 즉시 고치며 과거 실험 수치·오너 판정을 새 결과처럼 덮어쓰지 않는다.
남은 계획은 항목 수·시간을 채우는 대신 출시 조건의 부족 근거를 해소하는 단위로 작성한다.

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
