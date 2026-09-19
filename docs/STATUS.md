# 기술 현황 (STATUS)

> 기준일: 2026-09-19 · 브랜치 `dev`
> 상위: [project.md](product/project.md) · 결정 기록: [docs/adr/](adr) · 오너 조치: [OWNER-ACTIONS.md](OWNER-ACTIONS.md)

오너 사용 카메라는 **Sony α7 IV(소니 알파7 M4, ILCE-7M4)**다. 2026-09-12 오너가 직접 확인했다.

이 문서 하나만 읽으면 **지금 무엇이 서 있고 무엇이 열려 있는지** 알 수 있게 하는 것이
목적이다. 세부 근거는 각 절에서 원 문서로 연결한다. 문서는 역할별 폴더로 정리했으며
제품 목표는 `product/`, 다음 계획은 `roadmaps/`, 검증 근거는 `validation/`에 있다.
전체 구조와 파일명 규칙은 [문서 안내](README.md)를 따른다.

`docs/state/`의 시점별 스냅숏과 역할이 다르다. 그쪽은 **그때의 기록**이고 이 문서는
**지금의 사실**이다. 사실이 바뀌면 이 문서를 고친다.

---

## 0. 한 문단 요약

2026-09-19: [96](roadmaps/roadmap_96.md)~[100](roadmaps/roadmap_100.md) 개발·Linux 검증 완료.
현재 사진의 읽기 전용 세션 보정 이력·현재/redo 위치·정확한 전후 값, 이름/값 검색·범위·
키보드 탐색·선택/전체 보고서·선택→현재 순변경 비교를 제공한다. 목록/상세/보고서 세 탭,
지연 조회·세대별 검색 재사용·검토 비우기·비식별 논리 자원 진단도 연결했다.
읽기 선택은 현재/기준/후보 표시·저장/출력 명세·기존 undo를 바꾸지 않는다.
기본798/LibRaw873개·두clippy/fmt/wasm·Sony/DJI 실제 GPU·최종24화면을 확인했다.
[검증·화면](validation/edit-history.md), [Windows 안내](guides/edit-history.md),
[ADR0093](adr/ADR-0093-세션-보정-이력의-읽기-전용-탐색.md),
[ADR0094](adr/ADR-0094-보정-이력-검색-보고서와-조회-자원.md). Windows 오너69는 별도 대기다.
다음은 [101](roadmaps/roadmap_101.md) 현상 undo/redo 행동의 정확한 상태 안내 계획이며 미착수다.

2026-09-19: [92](roadmaps/roadmap_92.md)~[95](roadmaps/roadmap_95.md) 개발·Linux 검증 완료.
기준 관리 높이 제한·검토 접기/재개·선택/후보 보존·키보드 진입/복귀·Escape 입력 보호를 제공한다.
800×600 보정 패널 열린 화면에서 검토 접기는 사진 영역 높이를125→266pt로 늘린다.
기본779/LibRaw854개·후속 관련 각36개·두clippy/fmt/wasm·Sony/DJI 실제 후보 GPU 픽셀과
최종24화면을 확인했다. 첫 화면 검사에서 발견한 하단 잘림은 최소 본문 높이 고정과 회귀로 해소했다.
[ADR0092](adr/ADR-0092-비교-검토의-높이-제한과-접기-포커스.md), [검증·화면](validation/comparison-workspace.md),
[Windows 안내](guides/comparison-workspace.md). Windows 오너68은 별도 대기다.
후속96도 개발·Linux 검증을 완료했으며 다음은 [101](roadmaps/roadmap_101.md)이다.

2026-09-19: [91](roadmaps/roadmap_91.md) 초기값 그룹 되돌리기 A~E 개발·Linux 검증 완료.
기준 없이 앱 초기값 후보를 검토하고 선택 그룹만 단일 undo로 적용한다. 기존 기준·선별을
보존하며 후보 중 저장/출력은 현재 보정이다. 기본775/LibRaw850개·최종 관련 각5개·두clippy/fmt/
wasm·Sony/DJI 실제 초기값 GPU 픽셀·12화면을 확인했다. 당시 작은 창 사진 공간 제약은92~95에서 개선했다.
[ADR0091](adr/ADR-0091-앱-초기값의-그룹-선택-되돌리기.md), [검증·화면](validation/adjustment-initial.md),
[Windows 안내](guides/adjustment-initial.md). Windows 오너67은 대기다.
후속92~95도 개발·Linux 검증을 완료했다.

2026-09-19 Linux 개발 도구: Graft0.18.0의 Kotlin 네이티브 모듈 누락을
npm12 설치 스크립트 개별 허용·재빌드로 해결했다. Node24.16.0 유지,
버전·init 도움말·초기화 dry-run 통과. 실제 에이전트 연동 초기화는 미실행이다.
[해결 명령·검증](state/20260919_210018.md).

**2026-09-19 Windows 시작 장애 해소 확인:** 오너가 Vulkan·Dx12 모두 빌드/실행했으나
“응답 없음” 창에서 시작하지 못했다고 보고했다. 실행 커밋·DXC 선택·마지막 시작 로그는
아직 미확인이다. 과거 Dx12/DXC 정상 사용 확인은 당시 결과이며 이번 실행의 통과 근거가 아니다.
공통 첫 UI 프레임의 `data_mut` 안에서 같은 egui Context를 다시 조회하는 교착을 확인·수정했다.
수정 전 회귀 검사는5초 시간 초과, 수정 후 첫/후속 프레임·명령/도움말 보호를 통과했다.
Linux Studio 기본416/LibRaw438개·두 clippy/fmt·LibRaw release 빌드와 GTX1070/Vulkan
실제 창의 첫 present→정상 종료→같은 카탈로그 재실행을 확인했다.
[작업·검증 기록](state/20260919_204817.md), [ADR0090](adr/ADR-0090-첫-프레임-UI-잠금-재진입-제거.md).
수정 커밋 `733f2bc` 안내 후 오너가 “잘된다”고 확인하여 이번 Windows 시작 장애를 해소로 기록한다.
실제 실행 커밋·선택 백엔드와 백엔드별 세부 동작은 별도 미기록이며 양쪽 전체 검사 통과로 확대하지 않는다.
[재현 시 참고 절차](guides/dx12-startup.md#2026-09-19-양쪽-백엔드-시작-장애).

2026-09-19: [84](roadmaps/roadmap_84.md)~[90](roadmaps/roadmap_90.md) 개발·Linux 검증 완료.
복원 후보 C/현재 B 비교·그룹 선택 도구·차이 검색·전체/후보 보고서 복사·세션 기준 이름·
지원 상태 진단을 제공한다. 후보는 미적용이며 저장·출력은 현재 편집, 적용만 단일 undo다.
기본769/LibRaw844개·후속 관련 각26개·두clippy/fmt/wasm·Sony/DJI 실제 후보 픽셀·12화면을 확인했다.
[검증·화면](validation/adjustment-comparison.md), [Windows 안내](guides/adjustment-comparison.md),
[ADR0089](adr/ADR-0089-복원-후보-표시와-비교-보조-도구.md). Windows 오너66 실기는 대기다.
후속 [91](roadmaps/roadmap_91.md)도 개발·Linux 검증 완료다.

2026-09-18: [83](roadmaps/roadmap_83.md) A~J 개발·Linux 검증 완료.
네 그룹 선택과 읽기 필터를 분리하고 원자 후보 검증·곡선/비활성 설정 복원·오래된 검토
차단·단일 undo/redo·선별 보존을 제공한다. 검토는 저장/출력 명세를 바꾸지 않는다.
기본763/LibRaw838개 고유 검사 범위에서 명령 테스트1개 실패를 관련 재검사로 해소했고
두clippy/fmt/wasm·실제 Sony/DJI 선택 복원 GPU 픽셀·12화면을 확인했다.
[Linux 근거·화면](validation/adjustment-group-restore.md), [Windows 안내](guides/adjustment-group-restore.md),
[ADR0088](adr/ADR-0088-현상-기준의-그룹-선택-복원.md). 오너65 실기는 별도 대기다.
후속84~90도 완료했으며 다음은 [101](roadmaps/roadmap_101.md) 계획이다.

2026-09-18: [82](roadmaps/roadmap_82.md) A~J 개발·Linux 검증 완료.
기준/현재 동일·변경 안내와44개 스칼라+곡선의 읽기 전용 차이·네 그룹 필터를 제공한다.
비활성 설정·곡선 활성/해제와 정확한 변경점을 포함하며 검토는 저장/undo/GPU 세대를 바꾸지 않는다.
기본758/LibRaw833개·두clippy/fmt/wasm, 실제 Sony/DJI 각6회 GPU 픽셀 왕복과12화면을 확인했다.
[검증·화면](validation/adjustment-differences.md), [ADR0087](adr/ADR-0087-현상-기준의-읽기-전용-명세-차이.md),
[Windows 안내](guides/adjustment-differences.md). 오너64 실기는 대기이며 다음은
[101](roadmaps/roadmap_101.md)의 undo/redo 행동 상태 안내 계획이다.


2026-09-18: [81](roadmaps/roadmap_81.md) A~J 개발·Linux 검증 완료.
일반 현상 세션 기준 한 개·A/B 표시·명시 복원/undo, B 키·명령22개·F6을 제공한다.
비교 중 저장·출력은 현재 편집이며 사진 열기/재연결/카탈로그 복원은 기준을 비운다.
전체 기본752/LibRaw827개·두 clippy/fmt/wasm, Sony/DJI 각6회 GPU 표시 픽셀 일치와
12개 Vulkan 화면을 확인했다. [검증·화면](validation/adjustment-snapshots.md),
[ADR0086](adr/ADR-0086-현상-세션-기준과-명시적-복원.md), [Windows 안내](guides/adjustment-snapshots.md).
오너63 Dx12/DPI 실기는 대기다. 후속84~90도 완료했으며 다음은 [101](roadmaps/roadmap_101.md) 계획이다.

2026-09-18: [76](roadmaps/roadmap_76.md)~[80](roadmaps/roadmap_80.md) 개발·Linux 검증 완료.
안정 ID 키보드 커서·포커스 복귀,현재 페이지 Shift 범위/체크·별점/플래그,두 XMP 검토 행
탐색·선택,명령18개 검색과F6 영역 순환을 제공한다. 키는 기존 저장/적용 보호를 공유하며
검색/검토 선택만으로 파일을 적용하지 않는다. 포커스는 세션 내 상태다.
전체 기본744/LibRaw814개,후속 키보드 각21개·검토 탐색 각9개·명령5개,두 clippy/fmt/wasm,
GTX1070/Vulkan32화면을 확인했다. 전체 검사 뒤 입력 보호/필터 보강은 관련 범위만 재검사했다.
[검증·화면](validation/keyboard-workflow.md), [ADR0085](adr/ADR-0085-키보드-탐색과-명시적-명령-실행.md),
[Windows 안내](guides/keyboard-workflow.md). 오너62 IME·DPI·Dx12 실기는 대기다.
후속 [81](roadmaps/roadmap_81.md)도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)다.

2026-09-18: [로드맵75](roadmaps/roadmap_75.md)의 A~L 개발·Linux 검증 완료.
중립 표면/공통 버튼 상태·고정 폭 세로 필름스트립·보정 숫자/초기화 정렬·검토 주 행동과
지원 상세 위계를 정리했다. 기존 저장/undo/XMP 보호·배치 복원을 유지한다.
전체 기본727/LibRaw802개·두 clippy/fmt/wasm, 후속 Studio373/395개·grid15개,
XMP 하단 버튼 공간 수정 후 관련78/82개·한글/세 배율 위치 검사,
기준선28/최종48 Vulkan 화면과 같은 DJI 사진 영역 RGB 차이0을 확인했다.
[검증·전후 화면](validation/photo-workspace-polish.md), [ADR0084](adr/ADR-0084-사진-중심-공통-시각-체계.md),
[Windows 안내](guides/photo-workspace-polish.md). 오너61 외관·Dx12/DPI 실기는 대기다.
후속 [81](roadmaps/roadmap_81.md)도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)다.

2026-09-18: [로드맵74](roadmaps/roadmap_74.md)의 A~E 개발·Linux 검증 완료.
범위 확인의 두 창별 요청/성공/실패/취소/수명 무효화/도착한 응답 폐기를 고정 크기로
집계하여 지원 미리보기·저장에 제공한다. 검토/카탈로그 초기화에도 세션 집계를 보존하고
경로·표식·원문·오류 상세는 이 진단에 넣지 않는다. 마지막 UI 종결 경과는 writer 시간이 아니다.
기본 XMP78개·LibRaw82개·두 clippy 통과. [검증](validation/xmp-scope-diagnostics.md),
[ADR0083](adr/ADR-0083-XMP-범위-확인-세션-진단.md), [Windows 안내](guides/xmp-scope-diagnostics.md).
오너60 실기는 대기다. 후속75도 개발·Linux 검증 완료이며 다음은 [101](roadmaps/roadmap_101.md)이다.

2026-09-18: [로드맵73](roadmaps/roadmap_73.md)의 A~E 개발·Linux 검증 완료.
두 검토 창의 **범위 상태 확인**은 선택·커서·원문·검색을 보존하고 DB 표식만 읽는다.
마지막 성공 시점·실패/재시도·확인 취소를 제공하며 재조사/적용·검토/카탈로그 교체 뒤
늦은 응답을 폐기한다. 자동 파일 감시는 아니다. 기본 XMP76/LibRaw80개·카탈로그94개,
두 clippy·fmt·Vulkan12화면을 확인했다. [검증](validation/xmp-scope-check.md),
[ADR0082](adr/ADR-0082-XMP-선택-보존-범위-상태-확인.md), [Windows 안내](guides/xmp-scope-check.md).
오너59 실기는 대기다. 후속 [81](roadmaps/roadmap_81.md)도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)다.
이전72의 묶음 요청 시점 관찰에 명시 상태 확인을 추가했다.

2026-09-18: [로드맵72](roadmaps/roadmap_72.md)의 A~E 개발·Linux 검증 완료.
DB 변경 표식·적용 응답의 재탐색 안내와 두 검토 창의 **처음부터 다시 조사**를 제공한다.
성공 시 선택을 교체하고 실패·취소는 기존 검토/선택/커서/안내를 유지한다.
관찰은 묶음 읽기 때이며 외부 XMP 파일 감시가 아니다. 범위 밖 쓰기에도 안내할 수 있다.
카탈로그93개+후속 표식2개, Studio XMP 기본72/LibRaw76개+후속2개와 두 clippy,
Vulkan12화면을 확인했다. 5만 행 표식 중앙 약0.003ms, COUNT0.708/2.818ms다.
[검증](validation/xmp-review-rescan.md), [ADR0081](adr/ADR-0081-XMP-범위-변경-표식과-재탐색.md),
[Windows 안내](guides/xmp-review-rescan.md). 오너58 실기는 대기다.
후속 [81](roadmaps/roadmap_81.md)도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)다.

2026-09-17: [로드맵71](roadmaps/roadmap_71.md)의 A~E 개발·Linux 검증 완료.
선택 ID 직접 조회와 안정 ID의1~100장 묶음·요청 시점 전체/남은 수·명시 다음/현재 묶음
읽기를 제공한다. 오류·취소는 기존 검토/선택/커서를 유지한다. 기본712개·LibRaw782개,
후속 XMP69/73개·두clippy/fmt/wasm·실제13RAW의26적용/원본해시·Vulkan12화면을 확인했다.
5만 행100 ID 질의 중앙108.055→0.652ms,재구축100장/건수2.351ms는 함수 측정이다.
묶음 간 최신 DB를 읽으며 커서 앞 신규 사진/충돌은 새 범위에서 재탐색한다. COUNT 순회,
전체 RSS 예약·선택/커서 재시작 복원은 남는다. [검증](validation/xmp-review-batches.md),
[Windows 안내](guides/xmp-review-batches.md), [ADR0080](adr/ADR-0080-XMP-검토-묶음과-ID-직접-조회.md).
오너57은 실기 대기다. 후속 [81](roadmaps/roadmap_81.md)도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)다.
이전 단계 설명의 완료 당시 한계는 위 최신 사실과 구분한다.

2026-09-17 후속: [66](roadmaps/roadmap_66.md)~[70](roadmaps/roadmap_70.md) 개발·Linux 검증 완료.
검토당1만 행·baseline/파일 각각32MiB 예산, 불변 원문 공유, 검색/요약 재사용,
완료 행 해제·검토 비우기·경로 없는 바이트 진단을 제공한다. 초과는 전체 요청을 거절하고
기존 검토를 보존한다. 기본706개·LibRaw776개·두clippy/fmt/wasm,실제32MiB/초과,
1만 재구축·정합 각1만 성공과10,001거절/100장 복귀,실제13RAW의26적용·12화면을 확인했다.
반복1만 경로 검색 p95 2.538→0.008ms는 함수 측정이며 창 전체 지연이 아니다.
전체 RSS 예약·전역 예산은 미제공이다. 연속 묶음은 후속71에서 제공한다.
[검증](validation/xmp-review-resources.md), [Windows 안내](guides/xmp-review-resources.md).
제품 release `28db5985ce2b`의 LibRaw 빌드41.42초·버전 표시를 확인했다.
오너56 실기는 대기다. 후속71은 위 최신 상태를 따른다.

2026-09-17: [61](roadmaps/roadmap_61.md)~[65](roadmaps/roadmap_65.md)의 A~J 개발·Linux 검증을 완료했다.
비모달 XMP 정합·재구축,숨김/재열기·후속 편집 보호·명시 저장/재검토,100행 페이지·검색/필터,
복원 격리·경로 없는 수명 진단을 제공한다. 기본687/LibRaw757개·후속 관련51/10개,
두 구성 정적 검사·wasm,실제13RAW의26적용·12화면을 확인했다. 파일 취소 세대를 공유하는
관리 작업은 활성 XMP와 겹치지 않게 거절한다. 당시 남았던 원문 보관·복제와 검색/집계 비용은 후속66~70에서 제한·개선했다.
[검증·한계](validation/nonmodal-xmp-review.md), [Windows 안내](guides/nonmodal-xmp-review.md),
오너55는 미검증 대기다. 제품 release `8e147a710bb7`의 LibRaw 빌드41.30초·버전 표시를 확인했다. 후속66~70도 개발·Linux 검증 완료다.
아래 날짜별 완료 설명의 모달 유지 경계는 당시 구현이며 현재 검토는 위 비모달 계약을 따른다.

2026-09-13: [56](roadmaps/roadmap_56.md)~[60](roadmaps/roadmap_60.md)의 A~J 개발·Linux 검증을 완료했다.
재구축 준비1·사진별 writer 공개, 정합의 사진별 DB 선택·준비/공개와 실패 격리,
진행/취소·재검토·종료/복원 회수·경로 없는 진단을 제공한다. 취소는 완료 사진과
DB 선택을 롤백하지 않으며 미공개 pending은 재시작에서 복구할 수 있다.
전체 기본670개/LibRaw740개와 후속관련36개·두clippy/fmt/wasm,실제13RAW의26적용,
1만 재구축/정합 각1만 성공·60초 혼합56회/XMP1792개·12화면을 확인했다.
재구축40.399s(이전 기준선38.157s)는 총시간 단축 근거가 아니다. 내부 명령 진행을
검증했으며 모달 UI는 유지한다. [검증·한계](validation/xmp-application.md),
[Windows 안내](guides/xmp-application.md), 오너54는 미검증 대기다.
제품 release `5834e611375a`의 LibRaw 빌드40.92초·버전 표시를 확인했다.
후속61~65도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)이다.

2026-09-13: [51](roadmaps/roadmap_51.md)~[55](roadmaps/roadmap_55.md)의 A~J 개발·Linux 검증을 완료했다.
분석 활성1/종류별 대기1·센서384MiB 논리 검사, 최신 히스토그램·고정 오류/재시도,
비모달 카메라 색감 검토·명시적 적용·후속 편집 보호와 진단을 제공한다.
전체 기본662개/LibRaw732개와 후속 분석4개·세션34개, 두 clippy/fmt/wasm,
실제13RAW 히스토그램26개 정확 일치·카메라9성공/4예상 실패, 60초 혼합56회를 확인했다.
Linux 화면9개를 생성했다. 제품 release `c1265a47e351`의 LibRaw 빌드(41.47s)와 버전 표시도 확인했다. [검증·한계](validation/analysis-scheduling.md),
[Windows 안내](guides/analysis-scheduling.md), 오너53은 미검증 대기다.
후속56~60도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)이다.


[47](roadmaps/roadmap_47.md)~[50](roadmaps/roadmap_50.md)의 A~J 개발·Linux 검증을 완료했다.
단일 XMP 입력 준비·정본 재대조·pending 순환/실패 격리·종료/복원 회수,
일괄 검토 입력 작업자와 독립 취소 세대·경로 없는 준비/공개 진단을 제공한다.
전체 기본650개/LibRaw721개,후속 관련·두 clippy/fmt/wasm,실제14 RAW/XMP42저장과
60초 혼합56회·1만 XMP 정합/재구축을 확인했다. 저장 응답 p95는 XMP 코퍼스16.013ms,
혼합 nearest-rank3.285ms(반올림 로그)이며 전후 성능 비교나 Windows 창 지연이 아니다.
최종 파일 공개는 writer에 남으며 후속56~60에서 일괄 적용을 사진별 진행으로 바꿨다. 정상 종료는 DB를 커밋하고 XMP pending은
재시작에서 처리한다. 검토 모달과 전체 검토 스냅숏 보관을 유지한다.
[검증·한계](validation/xmp-scheduling.md),[Windows 안내](guides/xmp-scheduling.md),
[오너52](OWNER-ACTIONS.md#52-로드맵4750-windows-xmp-저장일괄-검토재개).
제품 release `a8697ae35f22`의 빌드·버전 표시도 확인했다.
후속51~55도 완료했다. 다음은 [101](roadmaps/roadmap_101.md)이다.


로드맵 [46](roadmaps/roadmap_46.md)의 A~J 개발·Linux 검증을 완료했다.
폴더 순회·RAW 헤더/XMP 준비를 DB 없는 작업자로 이동했다. 채널32·등록chunk32·활성1,
준비 전후/등록 직전 파일 stamp 대조·취소 폐기/회수·재개·기존 ID/편집 보존을 제공한다.
전체 기본638개/LibRaw708개와 후속 관련·두 clippy/fmt/wasm을 확인했다.
실제13종40입력과5만 작은 파일 등록/재시작,가져오기 중 저장·원본·이미지·출력을 확인했다.
제품 release 앱 `5f6f0fec84a5`의 빌드·버전 표시도 확인했다.
단일 혼합 실행의 저장 응답1회3.578ms·페이지44회 최대10.910ms이며 창 지연/전후 비교는 아니다.
[검증·한계](validation/folder-input.md),[Windows 안내](guides/folder-input.md),
[오너51](OWNER-ACTIONS.md#51-로드맵46-windows-폴더-입력-준비등록재개).
다음은 [101](roadmaps/roadmap_101.md)이다.


로드맵 [44](roadmaps/roadmap_44.md)·[45](roadmaps/roadmap_45.md)의 A~J 개발·Linux 검증을 완료했다.
썸네일/큰 프리뷰/전체 준비를 단일 활성 이미지 작업자로 옮기고, 최신 정본/원본 재대조,
준비 실행 격리·실제 완료 집계·명령8개/가시 요청4개 뒤 진행 기회·고정 자원 진단을 제공한다.
전체 기본633개·LibRaw703개, 후속 기본42개와 두 clippy/fmt/wasm을 확인했다.
실제 지원13종 이미지39개와 HE 실패 복귀,13종48출력·60MP·5만 행500페이지를 확인했다.
Sony 센서 썸네일 뒤 페이지511.010→1.306ms, 저장512.429→2.565ms(각1회)다.
이미지 렌더를 포함한60초 혼합48회(출력 성공32/취소16), 최신 이미지 성공·늦은 결과 차단과
두 Hardware GPU를 확인했다. 저장 응답 nearest-rank p95=4.432ms(하네스 하위 인덱스3.960ms).
제품 release 앱은c5bc79c87f6d, 후속4c39a4a는 하네스 보강이다.
[검증·한계](validation/image-scheduling.md), [Windows 안내](guides/image-scheduling.md),
[오너50](OWNER-ACTIONS.md#50-로드맵-4445-windows-이미지-준비목록저장). 46의 폴더 입력 준비 분리도 완료했다. 다음은 [101](roadmaps/roadmap_101.md)이다.

로드맵 [41](roadmaps/roadmap_41.md)·[42](roadmaps/roadmap_42.md)·[43](roadmaps/roadmap_43.md)의
A~J 개발·Linux 검증을 완료했다. 원본 전용 작업자·최신 요청 조정·선행 저장 보호,
준비 중 그리드/필름스트립 탐색·취소·실패 재시도, 명령/원본 진단·경계 자원 회수를 제공한다.
전체 기본616개·LibRaw687개, 후속 기본30개와 두 clippy/fmt/wasm, 실제13종48출력·60MP·8화면을 확인했다.
Sony 첫 원본 뒤 페이지375.545→0.527ms, 저장376.679→2.551ms(각1회)다. 원본 자체 가속 수치는 아니다.
60초 혼합107회(성공72/취소35), 저장 응답p95=3.208ms와 RAW/재개 정합성을 확인했다.
완료 코드8604da58d01a의 release 앱 빌드와 버전 표시도 확인했다.
[검증·한계](validation/source-navigation.md), [Windows 안내](guides/source-navigation.md),
[오너49](OWNER-ACTIONS.md#49-로드맵-4143-windows-원본-준비-중-탐색복귀). 후속44·45도 완료했고 다음은 [101](roadmaps/roadmap_101.md)이다.

로드맵 [38](roadmaps/roadmap_38.md)·[39](roadmaps/roadmap_39.md)·[40](roadmaps/roadmap_40.md)의
A~J 개발·Linux 검증을 완료했다. 원본 청크 취소/세대 차단·촬영 정보 재사용·RAW 사전 예산,
DB와 독립된 출력 작업자·100행 결과/실패·취소 재검토, 혼합 진단과 세션 출력 GPU 재사용을 제공한다.
전체 기본602/LibRaw672개와 후속 종료 회귀 각1개, 두 clippy/fmt/wasm·실제13종48출력·60MP·8화면을 확인했다.
Sony 원본 PNG 출력 중 페이지 응답5431.241→3.605ms,60초 혼합106회(성공71/취소35)의
저장 응답p95는3.538ms다. 최종 혼합은 GTX1070/Vulkan 하드웨어 경로를 유지했다.
수치는 Linux 작업자 경과이며 전체 창 지연·전체 RSS/VRAM 예약이 아니다.
[검증](validation/responsive-export.md), [Windows 안내](guides/responsive-export.md),
[오너48](OWNER-ACTIONS.md#48-로드맵-3840-windows-혼합-편집출력).
현재 [41](roadmaps/roadmap_41.md) 구현에서 원본 헤더/해시/디코딩은 전용 작업자가 소유한다.
단일 OS read/LibRaw 호출은 강제 중단하지 않으며 종료/복원 회수는 반환을 기다릴 수 있다.

[로드맵 37](roadmaps/roadmap_37.md)의 A~J 개발·Linux 검증을 완료했다.
내용 확인 원본 캐시(2장/192MiB), 공개 센서384MiB 검사, 출력/교체/오류/수동 정리와
CPU/GPU 자원 진단을 제공한다. 전체 기본586/LibRaw655개와 최종 관련 기본357개,
바이트 경계 두 구성·두 clippy/fmt/wasm·실제376회 왕복/60MP 픽셀·13종48개 출력을 확인했다.
Sony 첫 원본 로드377.084ms/재방문 중앙14.195ms이며 해시 읽기와 GPU 준비·현상은 남는다.
상한은 정상 공개 자원의 논리 범위로 프로세스 전체 메모리 예약을 보장하지 않는다.
[검증](validation/source-reuse.md), [Windows 오너47](OWNER-ACTIONS.md#47-로드맵-37-windows-원본-재사용자원-진단).
후속38~40도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)이다.

[로드맵 35](roadmaps/roadmap_35.md)·[36](roadmaps/roadmap_36.md)의 A~J 개발·Linux 검증을 완료했다.
동일 명세 미리보기 계산 생략·작업 단계/수동 재준비·표시 호출 계측과 workspace v8의
카탈로그별 패널 폭·목록·분류·일괄 도구 저장/재개를 제공한다. 전체 기본578/LibRaw645개,
최종 Studio243/263개·두 clippy·fmt·wasm, 실제 DJI/Sony·60MP 픽셀 대조·13종48개 출력·
8화면을 확인했다. Sony60초 입력 중1916회 공개·마지막 명세 일치, 관측 RSS 증가40KiB다.
노이즈 변경 p95 Sony29.572ms/합성60MP158.866ms는 남아 가속 완료로 표시하지 않는다.
[검증](validation/preview-workspace-repeat.md), [Windows #46](OWNER-ACTIONS.md#46-로드맵-3536-windows-반복-미리보기배치-재개).
37 원본 준비 재사용·자원 진단도 완료했으며 후속38~40도 완료했으며 다음은 [101](roadmaps/roadmap_101.md)이다.

2026-09-12 오너 `4ddef5e28019`/Windows x64/LibRaw/RTX5080/Dx12/드라이버32.0.16.1047에서
**DXC 컴파일·합성 GPU 실행/readback·표시 셰이더 진단 전체 완료**를 확인했다.
이전 `원본 선형` 모듈 이름 읽기 오류는 label 생략 수정(6f98452) 후 해소됐다.
DXC 중립2.172초·디테일2.411초·float 중립3.297초를 기록했다. 이전 c70098e의 FXC도
진단을 완료했다. 캐시 조건이 통제되지 않아 두 로그를 엄밀한 성능 비교로 사용하지 않는다.
오너가 같은 실행본의 Dx12/DXC 창 실행 안내 후 “잘열린다!!”고 확인했다.
**보고된 창 시작 정지는 Dx12/DXC 경로에서 해소 확인**이다. 이어 소니 ARW 보정→저장·
내보내기→종료 후 재실행 확인 안내에 오너가 “잘된다”고 응답해 기본 사용 정상으로 기록했다.
형식별 출력/오류 복구 전체 검증이나 FXC 실제 창 성공으로 확대하지 않는다.
[조사](research/dx12-startup.md), [Windows 실행](guides/dx12-startup.md).
Dx12 우선 조사와 기본 사용 확인을 마쳤으며 37 개발도 완료했으며 후속38~40도 완료했으며 다음 개발 계획은 [로드맵82](roadmaps/roadmap_82.md)다.

[로드맵 34](roadmaps/roadmap_34.md)의 비동기 미리보기 A~L 개발·Linux 검증을 완료했다.
GPU 준비/현상을 전용 작업자로 옮기고 진행 중 완성 결과와 최신 대기 입력을 이어서 처리한다.
60초 Sony 연속 입력에서851회 공개·마지막 명세 일치·RSS 약4MiB 증가를 확인했다.
전체 기본569/LibRaw641개, 최종 App 변경 후 Studio234/254개와 정적·wasm·8화면·릴리스를
검증했다. [근거](validation/async-preview.md), [Windows 안내](guides/async-preview.md).
Sony 노이즈 GPU 작업 p95 약31ms와 실제 창의 공용 큐 대기 가능성은 남는다.
35의 반복 미리보기와 36의 작업 공간 복원은 위 최신 상태에서 추적한다.
Windows 입력 지연·RTX 5080/Dx12는 오너 결과 대기이며 해결됐다고 판정하지 않는다.

2026-09-12 오너가 33 UI에 ‘훨씬 보기 좋다’고 응답했다. UI 외관/가독성 개선 확인이며
개별 배율·저장/출력·Dx12 검증 완료로 확대하지 않는다. [오너 #43](OWNER-ACTIONS.md#43-로드맵-33-windows-ui-업그레이드).

[로드맵 33](roadmaps/roadmap_33.md)의 사진 중심 UI A~L 개발·Linux 검증을 완료했다.
일괄 도구 접기·패널 폭 조절·사진 목록 숨김, 보정 분류와 숫자 입력, 처리/저장 상태와 상세 창,
공통 간격/선택 강조를 제공한다. 전체 기본 566/LibRaw 638개와 후속 실제 배치 1개,
정적·wasm·8화면을 확인했다. [검증](validation/workspace-ui.md), [Windows 안내](guides/workspace-ui.md).
새 보기 선택은 36에서 workspace v8 재시작 복원을 추가했다. GPU 동기 준비는
[34](roadmaps/roadmap_34.md)에서 작업자로 분리했다. Windows UI와 Dx12 실기는 오너 결과 대기다.

[로드맵 32](roadmaps/roadmap_32.md)의 A~L 개발·Linux 검증을 완료했다.
원본 선형/노이즈/선명화·렌즈/톤·출력을 분리하고 최대 384MiB 캐시·512MiB 프리뷰 예산,
100% 가시 타일·타일 사이 취소를 연결했다. 기본 합산 561개/전체 LibRaw 633개와
정적·wasm·8화면, 실제 RAW 13종의 이전 선형 셰이더 중앙/모서리 대조(최대 차이 0)를 확인했다.
실제 코퍼스 저장·재현·48개 출력 하네스는 50.01초(이전 3415.70초)다.
DJI 맞춤 1368×912에서 톤 p95 5.250ms, Sony α7 IV 1156×770에서 5.002ms다.
노이즈 연속 변경 29~33ms·콜드 준비 53~209ms는 남아
[로드맵 34](roadmaps/roadmap_34.md)에서 이어간다. [검증](validation/detail-pipeline.md).
중립/활성 셰이더 컴파일 분리와 `--gpu-check`를 제공하나 **Windows RTX 5080/Dx12 해결은
오너 실행 결과 대기**다. [Windows 절차](guides/detail-pipeline.md), [오너 #42](OWNER-ACTIONS.md#42-로드맵-32-windows-디테일-가속확대출력).

2026-09-12 오너가 슬라이더 조작 중 숫자/현상 하단 이미지 영역 떨림을 보고했다.
히스토그램 갱신 시 그래프를 한 줄 문구로 대체해 아래 슬라이더가 78 논리 픽셀 이동하는
레이아웃 결함을 Linux egui 회귀로 재현했다. 갱신/완료 모두 제목 한 줄·그래프 70 높이를
예약하도록 수정했고 관련 UI 검사 5개가 통과했다. 수정본 `99543e0` 안내 후 오너가
“ui 흔들림 없이 잘된다”고 확인했다. Windows/Vulkan UI 떨림 해소 보고를
[오너 #41](OWNER-ACTIONS.md#41-windows-슬라이더현상-영역-떨림)에 기록했다.

2026-09-12 Windows 오너가 XMP 클릭 뒤 멈춤과 종료 후 `studio.exe` 재실행 실패를 보고했다.
XMP 직접 열기를 UI/worker에서 저장·RAW 디코딩 전에 거부하는 안내를 추가했다.
오너가 소스/Windows 실행본 `396ac37` 일치와 `--version` 정상 응답을 확인했다.
RTX 5080/Dx12에서는 GPU 정보 출력 뒤 진행되지 않았지만, 같은 실행본에
`WGPU_BACKEND=vulkan`을 지정하면 창이 열린다고 확인했다. 당장은 Vulkan으로 실행한다.
이후 ARW 열기·보정·정상 종료·재실행 확인 안내에 오너가 “잘된다”고 응답했다.
Vulkan 사용·재실행의 전반적인 정상 보고이며 개별 저장값·출력·XMP 재선택 검증으로 확대하지 않는다.
Dx12 정지의 세부 원인과 XMP 클릭 장애는 미확정이며 [오너 #40](OWNER-ACTIONS.md#40-windows-xmp-클릭-후-멈춤재실행-실패)에서 추적한다.
GPU 파이프라인 준비 전후 콘솔 표시로 창 생성 전 정지 위치를 구분한다.

[로드맵 31](roadmaps/roadmap_31.md)의 수동 선명화 A~L 개발·Linux 검증을 완료했다.
강도/정수 반경/문턱값·노이즈 뒤 원본 휘도 필터, PED6/XMP·44개 정밀 값/재현 v5·명시적 복사를 제공한다.
기본 551개/LibRaw 618개 합산 검사 범위와 정적·wasm·8화면, 실제 13종의 세 형식 출력/원본 보존,
DJI 네 경로 재현·이전 PNG 36개 동일·60MP를 확인했다. 활성 코퍼스 56:55.70·최대 RSS 1186.91MiB다.
맞춤 p95 10.996ms는 **195×130 내부 해상도**의 현상 구간이며 전체 창 지연이 아니다. 강한 결합은
원본 출력이 매우 느렸으며 로드맵 32에서 개선했다. Windows #39와 통제 고ISO 품질은 대기다.
[검증](validation/manual-sharpen.md), [결정](adr/ADR-0059-수동-선명화와-제한된-원본-반경.md),
[Windows 절차](guides/manual-sharpen.md).

[로드맵 30](roadmaps/roadmap_30.md)의 수동 노이즈 감소 A~L 개발·Linux 검증을 완료했다.
밝기/색/세부 보존·원본 3×3·PED5/XMP·41개 정밀 값/재현 v4·명시적 복사·workspace v6을 제공한다.
기본 544/LibRaw·Vulkan 611개 합산 범위와 두 clippy·fmt·wasm, 실제 13종의 156개 출력/원본 보존·
이전 PNG 36개 동일, 60MP·12개 화면을 확인했다. DJI 맞춤 현상 p95 15.646ms는 창 지연이 아니다.
강한 필터의 질감/등휘도 색 경계 손실과 고ISO 통제 코퍼스 부족을 공개하며 Windows #38은 대기다.
[검증](validation/manual-denoise.md), [결정](adr/ADR-0058-수동-노이즈-감소와-원본-공간-재현.md),
[Windows 절차](guides/manual-denoise.md). 후속 수동 선명화도 개발·Linux 검증을 완료했으며 32 디테일 가속도 완료했으며 UI 개편 33과 비동기 미리보기 34도 완료했으며 37 원본 재사용도 완료했으며 후속38~40도 완료했으며 다음은 [로드맵82](roadmaps/roadmap_82.md)다.

**로드맵 03은 개발 완료**다. 2026-09-06 오너 요청으로 남은 F1~F10 실기 판정을
[오너 검증 #10](OWNER-ACTIONS.md#로드맵-03에서-이관한-검증)으로 이관했다.
[로드맵 04](roadmaps/roadmap_04.md)의 04-A~F 개발과 Linux 검증을 마쳤다. 상대 WB·히스토그램,
확대/팬·자르기/수평, 사진별 undo/redo·보정 복사, JPEG/PNG 일괄 출력·취소/실패 재시도를 제공한다.
전체 워크스페이스 LibRaw 385개/기본 327개와 후속 관련 검사, clippy/fmt/wasm/release를 확인했다.
실제 RAW 두 사진의 보정 복사·재시작·출력 release 표본은 1.11초·최대 RSS 약 456.36MiB였다.
[검증 근거](validation/basic-editing.md), [Windows 절차](guides/editing-owner-validation.md).
[로드맵 05](roadmaps/roadmap_05.md)의 05-A~E 개발·Linux 검증도 완료했다. 버전/환경·세션 진단,
Windows 로컬 패키징, 단축키/최소 창·빈 화면 안내를 제공한다. 05 완료 당시 전체 검사는
LibRaw 392개/기본 337개, 두 clippy/fmt/wasm/release 통과다. 실제 RAW 8회 반복은
5.061초·최대 RSS 526.66MiB·관측 GPU 139MiB, 2→8회 종료 RSS 증가 5.12MiB였다.
[베타 검증](validation/beta-readiness.md), [Windows 안내](guides/beta-guide.md).
[로드맵 06](roadmaps/roadmap_06.md)의 06-A~E 개발·Linux 검증도 완료했다. 결과 근거 검사,
외부 157개 Windows 계획 의존성 고지/원본과 실제 빌드 대조, 버전별 설치/복귀 도구·계약,
선형 sRGB 면적 평균 출력 축소와 출시 후보 안내를 제공한다. LibRaw 경로의 최초 환경
변경을 놓치던 빌드 캐시 감시도 고쳤다. 06 완료 당시 전체 검사는 LibRaw 396개/기본 341개,
Python 16개, 두 clippy/fmt/wasm/release 및 PowerShell Linux 입력 검사가 통과했다.
실제 RAW 8회는 5.152초·최대 RSS 508.35MiB·관측 GPU 139MiB였다.
[06 검증](validation/release-candidate.md), [Windows 절차](guides/release-candidate.md).
Windows 실제 패키지/설치·실기·외부 고지/법률/지원 정책 판정은 별도이며 출시는 미준비다.
[로드맵 07](roadmaps/roadmap_07.md)의 07-A~H 개발·Linux 검증을 마쳤다.
1024px 출력 타일·방향/구도/축소 결합·PNG 행 기록으로 논리 768MiB 상한을 유지하며 버퍼를 줄였다.
실제 RAW 13종은 기존과 같이 출력 가능하고 Nikon HE는 디코더 거부다. 합성 60MP 원본/축소도 확인했다.
DJI 1600 출력 관측 RSS 454.54→389.07MiB·GPU 139→25MiB, 실제 RAW 8회 저장/출력/재시작은
4.848초·최대 RSS 446.68MiB·관측 GPU 25MiB였다. 합성/실제 및 논리 예산/프로세스 RSS를 구분한다.
전체 폭 라이브러리·오른쪽 접이식 보정·하단 사진 이동·고정 저장/출력·공통 컨트롤/상태를 제공한다.
07 완료 당시 전체 검사는 LibRaw 410개/기본 354개·두 clippy/fmt/wasm/release 통과이며 후속 썸네일 출처 표시의
관련 7검사·clippy·화면도 확인했다. [07 검증·전후 화면](validation/large-export-ui.md),
[Windows 안내](guides/workspace-large-export.md). Windows O7 실기는 #15로 별도 대기다.
[로드맵 08](roadmaps/roadmap_08.md)의 08-A~F 개발·Linux 검증을 마쳤다.
카탈로그별 UI v1 설정은 정상 종료의 편집 커밋 뒤 원자 교체하며, 손상/다른 카탈로그/동시 실행
설정은 보존한다. ID로 마지막 사진·필터/정렬/페이지/선택·보기/패널을 복원한다.
최근 출력 폴더의 명시적 사용과 worker 대상 확인, 공통 보정 그룹/하단 체크 선택을 제공한다.
최종 확인 범위는 LibRaw 426개/기본 369개(전체 검사+후속 관련 재검증), 두 clippy/fmt/wasm/release다.
실제 RAW 두 장 재개/출력 8회는 10.239초·최대 RSS 579.95MiB·관측 GPU 166MiB였고,
종료 RSS의 2→8회 증가는 0.41MiB였다. 헤드리스 UI 구성과 Windows 실제 표시 지연은 구분한다.
작은 창의 출력 실행/취소 버튼도 고정하고 실제 입력·화면을 확인했다.
[08 검증·화면](validation/workspace-resume.md), [저장 결정](adr/ADR-0034-작업-공간-재개와-명시적-출력-재사용.md),
[Windows 안내](guides/workspace-resume.md). Windows O8은 오너 #16 대기다.
[로드맵 09](roadmaps/roadmap_09.md)의 09-A~F 개발·Linux 검증을 마쳤다. 기본 제공 6개·
고정 기준 미리보기/강도·한 번의 적용/undo·32개 정밀 값·페이지 일괄 적용을 제공한다.
저장한 최종 값은 정의 ID와 독립적이며 새 재현 기록에 RAW 해시·정밀 숫자·전체 XMP·환경을 담는다.
XMP의 6자리 반올림 손실도 해결했다. 09 완료 당시 통합 검사는 LibRaw 442/기본 380과 두 clippy/fmt/wasm/release
통과다. 실제 13종×6개 후보의 수동/XMP 픽셀은 같고 기존 Nikon HE는 거부한다. release 표본은
14.73초·최대 RSS 590.24MiB, DJI 120회 타깃 재사용의 현상 p95 1.377ms다. 창 전체 지연은 아니다.
작은 창·DPI별 Linux 캡처와 실제 포인터/클리핑도 확인했다.
[09 검증·화면](validation/presets.md), [적용·재현 결정](adr/ADR-0035-기본-사전-설정과-정밀-재현.md),
[Windows 안내](guides/presets.md). Windows O9는 #17 대기다. CameraLook 기반과 기존 HSL의 작은
흑백 잔색 한계를 명시하며 다른 엔진/드라이버의 픽셀 일치를 보장하지 않는다.
[로드맵 10](roadmaps/roadmap_10.md)의 10-A~E 개발·Linux 검증을 마쳤다. 카탈로그별
즐겨찾기/최근 적용과 강도를 작업 공간 v2에 저장하며 v1도 읽는다. 정의 누락/갱신은 자동 치환하지 않는다.
정밀 그룹·변경 값 대조와 같은 카탈로그 사진의 숫자 묶음 복사/검토를 제공한다. 검토까지는
입력칸만 바꾸고 ‘반영’이 전체 원자 편집을 만든다. 10의 v1 묶음은 다른 사진/앱 버전/곡선 기반·잘못된 값을 거부한다.
10 완료 당시 확인 범위는 전체 LibRaw 452/기본 390과 후속 관련 9검사, 두 clippy/fmt/wasm/release다.
13종×6개의 숫자 묶음 경유 GPU 재현과 09의 PNG 15개 결과가 같았다. release 실제 표본은
14.59초·최대 RSS 590.77MiB, 합성 행 120회 DB/설정 재개/숫자 검토는 p95 2.703ms다.
최소 창의 강도/비교를 스크롤 밖에 두고 포인터/Paste와 12개 오프스크린 화면을 확인했다.
[10 검증·화면](validation/preset-repeat.md), [결정](adr/ADR-0036-사전-설정-반복-사용과-정밀-입력-검토.md),
[Windows 안내](guides/preset-repeat.md). Windows O10은 #18 대기이며 원본 해시 증명/전체 기록 불러오기와는 구분한다.
[로드맵 11](roadmaps/roadmap_11.md)의 11-A~E 개발·Linux 검증을 마쳤다. 기존 33점 RGB 곡선의
기준/입력 그래프·정수 수정·해제·원자 반영/undo와 v2 숫자 묶음 검토·재현 기록의 곡선 표를 제공한다.
v1은 기존 기반 일치 조건을 유지한다. DB/PED/XMP 표현·현상 수학과 장면별 곡선의 그룹 복사 제외는 같다.
11 완료 당시 전체 LibRaw 457/기본 395와 후속 관련 검사, 두 clippy/fmt/wasm/release가 통과했다.
13종 RAW의 곡선 생성/수정/해제에서 공개 입력/v2·DB 재시작·XMP 픽셀이 일치하며 이전 PNG 15개도 같다.
release 실제 표본은 19.25초·최대 RSS 591.32MiB, 곡선 포함 합성 행 120회 검토/저장 p95 2.734ms다.
작은 창의 그래프·정수 폭과 4개 크기/배율 화면을 확인했다. Windows O11은 오너 #19 대기다.
[11 검증·화면](validation/camera-curve.md), [결정](adr/ADR-0037-카메라-곡선-정밀-제어와-재현.md),
[Windows 안내](guides/camera-curve.md). [로드맵 12](roadmaps/roadmap_12.md)의 12-A~E 개발·Linux 검증도 마쳤다. 별도 재현 JSON v1에
SHA-256/크기·전체 숫자/곡선·실행본/출력 조건을 기록하며 다른 카탈로그의 같은 RAW를 검토한다.
반영 직전 원본을 다시 확인하고 대상/revision/기준·취소·늦은 응답을 검사한다. 출력 설정은 자동 변경하지 않는다.
전체 LibRaw 461/기본 400과 후속 관련 검사를 확인했으며 추가 취소 UI를 포함한 LibRaw 범위는 462개다.
두 clippy/fmt/wasm/release, 13종×3단계 별도 카탈로그 재현·DB/XMP/GPU·DJI PNG 3쌍이 통과했고
이전 PNG 30개도 같았다. release 코퍼스는 32.45초·최대 RSS 591.75MiB, 원본 해시 117회 p95 47.301ms다.
[12 검증·화면](validation/verified-replay.md), [결정](adr/ADR-0038-원본-확인-재현-기록-불러오기.md),
[Windows O12](guides/verified-replay.md). 오너 #20은 별도 대기다.
[로드맵 13](roadmaps/roadmap_13.md)의 13-A~E 개발·Linux 검증도 완료했다. 오른쪽 재현 패널에서
고정 기준/초안·숫자/곡선/구도를 사진으로 비교하고, 명시적 선택 뒤 원본 재검사·보정 저장이
성공해야 기록의 출력 형식/품질/크기를 출력 창으로 가져온다. 목적지·대상 확인과 새 파일 출력은 별도다.
전체 LibRaw 466/기본 404·두 clippy/fmt/wasm/release, 13종×3단계 재현·기존 PNG 36개 동일,
최소 창 포인터/8개 화면을 확인했다. release 전체 검증은 31.17초·최대 RSS 614.54MiB,
DJI 비교 타깃 120회 현상 p95 1.394ms다. 전체 창/Windows 지연이 아니다.
[13 검증](validation/replay-comparison.md), [결정](adr/ADR-0039-재현-초안-비교와-출력-조건-재사용.md),
[Windows O13](guides/replay-comparison.md). 2026-09-07 오너 테스트 불가로 #21을 대기로 두며
지금 추가 실기를 요청하지 않는다. [로드맵 14](roadmaps/roadmap_14.md)의 14-A~E 개발·Linux 검증도
완료했다. 빈 목록/검색/가져오기별 안내, 정렬 유지 검색 해제, 체크 사진 보정 시작·이전/다음 선택을
제공한다. 현재 사진/일괄 출력 대상 라벨과 미저장 저장 안내를 구분한다. 전체 LibRaw 471/기본 408,
두 clippy/fmt/wasm/release와 최소 창·세 배율 포인터/5상태 화면을 확인했다.
실제 DJI RAW 3개 복사본의 가져오기·비연속 선택 보정·출력 취소/경합/재시도·정상 재개와 원본 보존이
통과했다. release 전체 표본 2.17초·최대 RSS 609.82MiB는 검사용 원본 읽기/복사·GPU 초기화도 포함하며
사용자 완주 시간/상주 RAM 상한이 아니다. [14 검증](validation/photo-workflow.md),
[결정](adr/ADR-0040-첫-사용-안내와-선택-사진-보정-이동.md), [Windows O14](guides/photo-workflow.md).
오너 #22는 재개 대기다. [로드맵 15](roadmaps/roadmap_15.md)의 15-A~E 개발·Linux 검증도 완료했다.
카탈로그별 사용자 명암/WB/HSL 정의를 즉시 저장·이름 변경/삭제하며 고정 기준·강도·정밀 검토·
단일/일괄 적용을 제공한다. 정의 수명과 최종 편집을 분리하고 대상 곡선/구도/선별은 유지한다.
두 workspace LibRaw 478/기본 415와 후속 관련 검사, 두 clippy/fmt/wasm/release를 확인했다.
13종×6정의×3강도의 파일 재개/수동/GPU 결과와 이전 PNG 36개가 같았다. 최소 창 세 배율
포인터·4개 화면, 세션/카탈로그 복원·충돌/중단 보존도 확인했다. release 코퍼스 42.46초·최대
RSS 592.52MiB는 검사용 해시/추가 렌더/파일 작업 포함이며 상주 RAM/창 지연이 아니다.
[15 검증](validation/user-presets.md), [결정](adr/ADR-0041-사용자-보정-사전-설정-저장과-재사용.md),
[Windows O15](guides/user-presets.md). 오너 #23은 재개 대기다. 정의 파일은 DB 백업에 자동 포함되지 않는다.
[로드맵 16](roadmaps/roadmap_16.md)의 16-A~E 개발·Linux 검증도 완료했다. 별도 이동 JSON v1은
내부 ID/경로 없이 선택 정의를 새 파일로 보관하며 다른 카탈로그에서 이름 충돌을 수정/제외하고
전체를 새 ID로 원자 추가한다. 사진 자동 적용과 기존 파일 덮어쓰기는 하지 않는다.
기본 workspace 423개와 LibRaw 범위 486개(전체 485+작은 창 회귀 수정 후 1개 재검증),
두 clippy/fmt/wasm/release를 확인했다. 13종×6정의×3강도의 이동/재개/GPU와 이전 PNG 36개가
같았다. 작은 창 세 배율 포인터·12개 화면을 확인했다. release 전체 코퍼스는 42.06초·최대
RSS 592.72MiB이며 정의 이동 단독 비용/상주 RAM/창 지연이 아니다.
[16 검증](validation/preset-transfer.md), [결정](adr/ADR-0042-사용자-사전-설정-이동과-원자-가져오기.md),
[Windows O16](guides/preset-transfer.md). 오너 #24는 재개 대기이며 DB 백업에는 정의가 자동 포함되지 않는다.
[로드맵 17](roadmaps/roadmap_17.md)의 17-A~E 개발·Linux 검증도 완료했다. 이름/포함 그룹·탭 검색,
사용자 즐겨찾기 64개·최근 12개/강도와 작업 공간 v3 저장·v1/v2 읽기를 제공한다. 삭제/갱신 참조는
사용 불가로 보존하고 명시적 정리/새 선택으로 처리한다. 정의 v1/이동 v1과 사진 편집은 독립적이다.
기본 workspace 427개·LibRaw 합산 범위 490개, 두 clippy/fmt/wasm/release와 실제 13종×6정의×3강도
재개/검색/GPU 일치·작은 창 포인터/12개 화면을 확인했다. release 전체 하네스는 42.80초·최대
RSS 592.74MiB이며 검색 단독 비용·상주 RAM/전체 창 지연이 아니다.
[17 검증](validation/user-preset-repeat.md), [결정](adr/ADR-0043-사용자-사전-설정-탐색과-사용-이력.md),
[Windows O17](guides/user-preset-repeat.md). 오너 #25는 재개 대기다. 사용 이력은 정상 종료 때 저장한다.
[로드맵 18](roadmaps/roadmap_18.md)의 18-A~E 개발·Linux 검증도 완료했다. 사전 설정 일괄은
현재 페이지 체크 ID·정의/강도·최신 DB/미저장 현재 기준을 검토하고 명시적으로 확정한다. 취소는
저장하지 않으며 사진별 성공/실패·이유와 실패 최신 기준 재검토·성공분 undo를 제공한다.
기본 workspace 435개·LibRaw 499개, 두 clippy/fmt/wasm/release와 실제 DJI 3복사본 중 2선택의
DB 재개/XMP/GPU·원본 보존, 100개 긴 목록 포인터·12개 화면을 확인했다. release 실제 표본
0.52초·최대 RSS 381.51MiB는 RAW 복사/읽기·DB/worker/XMP·GPU 준비/비교를 포함한
검사 비용이며 사용자 완주/상주 RAM/창 지연이 아니다. DB/정의/이동/workspace 형식과 GPU 수학은 유지한다.
[18 검증](validation/batch-preset-review.md), [결정](adr/ADR-0044-일괄-사전-설정-검토와-결과-확인.md),
[Windows O18](guides/batch-preset-review.md). 오너 #26은 재개 대기다.
[로드맵 19](roadmaps/roadmap_19.md)의 19-A~E 개발·Linux 검증도 완료했다. 보정 복사는
원본 명세/이름·WB/노출/톤/HSL/구도 그룹과 현재 페이지/미저장 기준을 검토하고 명시적으로
확정한다. 카메라 곡선/선별·제외 그룹을 유지하며 클립보드 변경을 거부한다. 닫은 최근 결과를
다시 열어 출처·성공/실패·undo 후보를 확인하고 실패 최신 기준 재검토·후속 편집 충돌을 보존한다.
기본 workspace 439개·LibRaw/Vulkan 504개, 두 clippy/fmt/wasm/release와 실제 DJI 3복사본 중
2선택의 DB 재개/XMP/GPU·원본 보존, 8개 화면을 확인했다. release 실제 표본은 0.74초·최대
RSS 381.25MiB이며 RAW/DB/worker/XMP/GPU 준비/비교를 포함한 검사 비용이다.
[19 검증](validation/batch-copy-review.md), [결정](adr/ADR-0045-보정-복사-일괄-검토와-최근-결과-수명.md),
[Windows O19](guides/batch-copy-review.md). 오너 #27은 재개 대기다. 19의 최근 결과/undo는 실행 중 수명이며,
20에서 별도의 제한 이력만 영속화한다.
[로드맵 20](roadmaps/roadmap_20.md)의 20-A~L 개발·Linux 검증도 완료했다. 경로 없는 v1 일괄
이력은 최근 100건/1MiB로 제한하고 기본/사용자/복사/undo 출처와 사진 안정 ID·revision·결과를
카탈로그별 원자 파일에 저장한다. 재시작 뒤 목록은 복원하되 undo는 복원하지 않는다. 현재/페이지 밖/
누락 사진 찾기, 선택 실패의 현재 출처·최신 기준 재검토, 개별/전체 삭제와 두 writer 추가 병합·
삭제 충돌/복원 대상 격리를 제공한다. 기본 workspace 449개·LibRaw/Vulkan 508개의 전체 기준점과
후속 UTC 표시/Unix 권한 실패 관련 8개, 두 clippy, fmt/wasm/release 및 실제 DJI DB/XMP/GPU·
원본/경로 비노출, 작은 창 4개 화면을 확인했다. release 이력 검사 실행 파일 8개는 0.23초·최대
RSS 약 11.77MiB이며 전체 창/Windows 지연이 아니다.
[20 검증](validation/batch-history.md), [결정](adr/ADR-0047-제한된-일괄-이력과-안전한-후속-행동.md),
[Windows O20](guides/batch-history.md). 오너 #28은 재개 대기다.
[로드맵 21](roadmaps/roadmap_21.md)의 21-A~L 개발·Linux 검증도 완료했다. 무압축 `.pewb` v1은
역할/크기/SHA-256 manifest로 DB와 선택한 workspace·사용자 정의·일괄 이력을 묶고 RAW/XMP/캐시는
제외한다. worker가 미저장 편집을 먼저 커밋하며 새 파일/새 디렉터리만 원자 공개하고, 전체 제한 검증
뒤 workspace/정의의 카탈로그 경로를 재결합한다. 기본 workspace 457개(2 제외), LibRaw/Vulkan
518개(8 제외), 두 clippy/fmt/wasm/release와 실제 DJI RAW 원본 불변, 8개 화면을 확인했다.
1만 사진·64정의·100이력의 9.85MiB release 표본은 생성 0.050초, 검사 0.005초, 복원 1.441초,
최대 RSS 약 28.4MiB였다. [21 검증](validation/catalog-bundle.md), [Windows O21](guides/catalog-bundle.md),
[결정](adr/ADR-0048-제한-컨테이너와-새-디렉터리-작업-묶음-복원.md). 오너 #29는 재개 대기다.
[로드맵 22](roadmaps/roadmap_22.md)의 22-A~L 개발·Linux 검증도 완료했다. 전체 오프라인/체크 ID
인벤토리, 두 OS 구분자와 명시적 대소문자 루트 매핑, 후보/제외 미리보기, 최대 4-worker SHA-256과
적용 직전 재검사·단일 DB 트랜잭션을 제공한다. RAW/이전·새 XMP 원문은 바꾸지 않고 XMP 충돌 및
메모리 캐시 무효화를 연결한다. 기본 workspace 469개(3 제외), LibRaw/Vulkan 531개(9 제외),
두 clippy/fmt/wasm/release와 실제 DJI 재연결 전후 GPU 픽셀/RAW 해시, 8개 화면을 확인했다.
1만 사진 release 기능 구간은 인벤토리 0.026초·후보 0.026초·첫 해시 0.047초·재해시/원자 적용
0.652초, 최대 RSS 약 50.2MiB였다. [22 검증](validation/source-relink.md),
[결정](adr/ADR-0049-내용-확인-원본-루트-일괄-재연결.md), [Windows O22](guides/source-relink.md).
오너 #30은 재개 대기다. [로드맵 23](roadmaps/roadmap_23.md)의 23-A~L 개발·Linux 검증도 완료했다.
전체 충돌/체크 ID의 sidecar를 최대 4-worker로 1MiB·링크 제한 안에서 읽고 없음·동일·외부 변경·
손상을 분류하며 WB/톤/HSL/곡선/구도/선별 차이와 사진별 카탈로그/외부/건너뛰기 선택을 제공한다.
원문·RAW stamp·revision을 재검사한 선택 묶음은 DB 정본/복구 이력을 원자 반영하고, 카탈로그 유지
XMP는 이후 사진별 비소유 원문 보존·백업/원자 교체한다. 기본 workspace 480개(4 제외),
LibRaw/Vulkan 543개(10 제외), 두 clippy/fmt/wasm/release와 실제 DJI 재시작 GPU 픽셀·RAW/XMP 원문,
8개 화면을 확인했다. 1만 사진 release 기능 구간은 정본 읽기 0.038초·분류 0.411초·원자 반영
2.508초, 최대 RSS 약 127.5MiB였다. [23 검증](validation/xmp-reconcile.md),
[결정](adr/ADR-0050-제한된-XMP-일괄-검토와-정본-우선-정합.md),
[Windows O23](guides/xmp-reconcile.md). 오너 #31은 재개 대기다. [로드맵 24](roadmaps/roadmap_24.md)의
24-A~L 개발·Linux 검증도 완료했다. 전체/체크 범위의 최신·누락·대기·충돌·손상을 제한 검사하고
새 생성/소유 값 갱신/쓰기 없음/제외 계획을 명시적으로 선택한다. 적용 직전 RAW·DB revision/baseline·
현재 XMP를 재검사하며 유실 baseline의 비소유 원문을 복원하거나 기존 원문을 백업/원자 교체한다.
공개 파일의 정확한 바이트와 재파싱 소유 값이 DB와 맞아야 동기화 완료를 기록하며 편집 revision은
바꾸지 않는다. 기본 workspace 490개(5 제외), LibRaw/Vulkan 554개(11 제외), 두 clippy/fmt/wasm/release와
실제 DJI 재시작 XMP/DB·GPU 픽셀/RAW 해시, 8개 화면을 확인했다. 1만 사진 release 기능 구간은 정본
읽기 0.049초·인벤토리 0.699초·재검사/원자 공개/재파싱 39.082초, 최대 RSS 약 86.3MiB였다.
[24 검증](validation/xmp-rebuild.md),
[결정](adr/ADR-0051-카탈로그-정본-XMP-재구축과-출력-후-검증.md),
[Windows O24](guides/xmp-rebuild.md). 오너 #32는 재개 대기다. 다음은
[로드맵 25](roadmaps/roadmap_25.md)의 25-A~L 개발·Linux 검증도 완료했다. SQLite quick/full·외래키·
필수 행, RAW 온라인/누락/stamp 변경/해시 없음, XMP 최신/누락/대기/충돌/손상과 캐시/세 부속 경계를
읽기 전용으로 구분한다. 자동 복구 없는 순서와 경로 없는 1MiB JSON/텍스트 보고서, SHA-256/현재 범위
재검증을 제공한다. 기본 workspace 499개(6 제외), LibRaw/Vulkan 564개(12 제외), 두 clippy/fmt/wasm/
release와 실제 DJI RAW 불변, Vulkan 화면 4개를 확인했다. 1만 사진 release 기능 구간은 0.826초,
최대 RSS 약 86.1MiB였다. [25 검증](validation/catalog-integrity.md),
[결정](adr/ADR-0052-읽기-전용-카탈로그-무결성-점검과-제한-보고서.md),
[Windows O25](guides/catalog-integrity.md). 오너 #33은 재개 대기다.
[로드맵 26](roadmaps/roadmap_26.md)의 26-A~L 개발·Linux 검증도 완료했다. DB v5 복합 탐색 인덱스와
실행 계획, 페이지 요청 세대 이중 폐기, 가시 텍스처 해제와 현재→인접→전체 준비 우선순위, 검색 해제
위치 복원, 시작 중 입력과 경로 없는 제한 측정 보고서를 제공한다. 합성 1만 장 질의 최악 p95는
50.317ms, worker 페이지 p95 42.945ms, 헤드리스 egui CPU p95 0.490ms였다. 기본 workspace
505개(6 제외), LibRaw/Vulkan 570개(12 제외), 두 clippy/fmt/wasm/release와 실제 RAW 동시 GPU,
Vulkan 화면 4개를 확인했다. [26 검증](validation/catalog-exploration.md),
[결정](adr/ADR-0053-세대별-대형-카탈로그-탐색과-제한-응답성-측정.md),
[Windows O26](guides/catalog-exploration.md). 오너 #34는 재개 대기다. 다음은
[로드맵 27](roadmaps/roadmap_27.md)의 27-A~L 개발·Linux 검증도 완료했다. DB v6는 최대 32장
`FULL` chunk와 가져오기 재개 체크포인트, 양방향 안정 정렬 인덱스를 제공한다. Studio는 전체 경로
manifest 없이 폴더를 두 번 제한 순회하고 완료 chunk만 공개하며, 취소·재시작에서 같은 파일의 ID와
편집을 유지한다. 합성 5만 장 등록은 24.901초, 질의 최악 p95 155.882ms, 500페이지 worker p95
96.622ms, 헤드리스 egui CPU p95 0.453ms였다. 30분 DB 표본은 질의 p95 104.700ms·최대 RSS
34,668KiB·WAL pending 0이었고 Studio 직접 500페이지 표본은 최대 RSS 64,648KiB였다. 기본
workspace 512개(6 제외), LibRaw/Vulkan 578개(12 제외), 두 clippy/fmt/wasm/release와 가져오기 중
탐색·편집, 실제 혼합 RAW 재등록, Vulkan 진행/재개 화면 8개를 확인했다.
[27 검증](validation/catalog-operation.md),
[결정](adr/ADR-0054-제한-chunk-가져오기와-5만-장-운영.md),
[Windows O27](guides/catalog-operation.md). 오너 #35는 재개 대기다.
[로드맵 28](roadmaps/roadmap_28.md)의 A~L 수동 렌즈 보정 개발·Linux 검증을 완료했다.
EditSpec/PED4·LensV1 XMP·38개 정밀 입력/숫자 v3·재현 v2·workspace v4를 연결했다.
GPU 선형 네 표본과 비네팅·렌즈 UI·명시적 복사/일괄 검토·undo를 제공한다. 기본 workspace 529개,
LibRaw 합산 595개(전체 594+대기 검사 수정 후 1개)를 확인했고 실제 RAW 13종×3단계와 합성 60MP
출력이 통과했다. 두 clippy/fmt·wasm/release와 최소 창/DPI별 UI를 확인했다.
DJI 맞춤 프리뷰의 최종 release p95는 10.780ms(684×456·배율 8)이며 속도를 위한 축소의 결과다.
100%·원본 출력은 해상도를 유지하며 네이티브 창 전체 지연/Windows 성능을 보장하지 않는다.
[좌표 계약](adr/ADR-0055-수동-렌즈-보정의-전체-좌표와-표본-계약.md),
[통합 결정](adr/ADR-0056-렌즈-편집-형식과-타일-현상-통합.md), [검증](validation/manual-lens.md),
[Windows O28](guides/manual-lens.md). 오너 #36은 대기다. [로드맵 29](roadmaps/roadmap_29.md)의 A~L 개발·Linux 검증도 완료했다.
선형 RGBA32Float→RGB32 타일 합성/선형 면적 축소→RGB16 sRGB ICC TIFF를 제공한다.
workspace v5/재현 v3와 기존 직렬 출력 큐·원자 새 파일 공개를 연결했다. 기본 536개·LibRaw/Vulkan
603개의 합산 회귀 범위, 두 clippy/fmt/wasm·release, 13종×4경로 TIFF 동일·원본 해시와
기존 PNG36 동일·최소 창 4화면을 확인했다. 합성 60MP 원본/1600·렌즈/구도 하네스는
22.98초·최대 RSS 1,201,432KiB다. TIFF의 논리 1GiB 예산과 프로세스 RSS는 구분한다.
[29 검증](validation/tiff-export.md), [Windows O29](guides/tiff-export.md),
[결정](adr/ADR-0057-선형-float-현상과-16-bit-sRGB-TIFF.md). 오너 #37은 대기다.
로드맵 30도 개발·Linux 검증 완료이며 후속 수동 선명화도 개발·Linux 검증을 완료했으며 32 디테일 가속도 완료했으며 UI 개편 33과 비동기 미리보기 34도 완료했으며 37 원본 재사용도 완료했으며 후속38~40도 완료했으며 다음은 [로드맵82](roadmaps/roadmap_82.md)다.
이후 로드맵도 기본 10개 이상의 독립 개발
항목을 한 수직 결과로 묶는다 ([ADR-0046](adr/ADR-0046-로드맵-개발-주기와-완주-단위-확대.md)).
Sony 밝은 원본/색/출시 판정은 별도다.
편집 payload는 PED1~3을 유지하며 렌즈가 있으면 PED4로 저장한다. 현재 DB는 v6이며 이행 전 백업을 남긴다.
[ADR-0028](adr/ADR-0028-기본-편집과-출력-계약.md). Windows 신규 기능의 실기 판정은 별도 대기다.
개발 진행과 오너 검증을 분리한다 ([ADR-0027](adr/ADR-0027-개발-로드맵과-오너-검증-분리.md)).

RAW 한 장을 GPU로 현상·편집하고 PNG로 출력하는 최소 경로가 구현되어 있다.
Phase 0은 기준 코퍼스의 기능·성능 검증을 마쳤고, Phase 1은 주요 구현과 E1/E3/E4/E5/E6,
E2a·E2b 및 E2c 측정 하네스를 갖췄다. **E2c 유채색 판정은 기준값 대기로 미완료**다.
Windows C1은 통과 보고 후 수치 미기록이며, 전체 UI 응답성·화면 색·출시 품질을
완료 처리한 것은 아니다. **로드맵 03-A의 저장 계약과 최소 카탈로그 구현·Linux 검증을 마쳤다**.
03-B의 소량 라이브러리를 studio에 연결했고 해당 Windows/Linux CI도 통과했다.
03-C의 XMP 보존 동기화·선별/검색·편집 썸네일과 촬영정보 추출·DB v2 이행을 구현했다.
촬영일·렌즈·ISO 검색까지 구현한 03-C의 Linux/Windows CI도 통과했다.
03-D는 디스크 썸네일 LRU·합성 1만 행 질의·백그라운드 GPU 현상·전체 썸네일 준비까지 연결했다.
03-D 3차에서 1600px 큰 프리뷰·별도 2GiB 캐시와 오래된 가시 요청 폐기를 연결했다.
03-D 정렬 확장과 03-E 원본 내용 확인·재연결·XMP 충돌 선택·백업 복원 UI를 구현했다.
03-E 당시 카탈로그는 v3였으며 04에서 v4로 확장했다. 이전 버전 이행 전 백업을 남긴다. Linux 전체 LibRaw 366개·기본 313개 검사와
별도 1만 행 규모 측정을 통과했다. 14개 질의 p95 최대 47.244ms, Worker 페이지 p95
40.764ms, 논리 썸네일 캐시 최대 25MiB였다. 실제 RAW 동시 작업의 최대 RSS 747.75MiB,
GPU 관측 최대 276MiB를 기록했다. **Windows 전체 UI·대량 자원·복구 종합 판정은 남았다.**
[검증](validation/library-completion.md), [Windows 실행/측정 절차](guides/library-owner-validation.md).
후속으로 2026-09-06 Windows 오너가 **“대부분 잘 되는것으로 확인되었다”**고 보고했다.
전반적인 정상 동작 확인을 반영했다. 확인한 항목·예외·실행 커밋·성능 수치는 미기록이므로
개별 F1~F10 통과로 확대하지 않는다 ([보고 기록](state/20260906_120644.md)).
2026-09-06 Windows 오너가 빌드·실행, 단일 사진 열기, 폴더 가져오기 정상 동작을 보고했다.
폴더 가져오기는 “매우 빠르다”는 체감 평가이며 사진 수·소요 시간·캐시 상태는 미기록이다.
기본 열기 보고는 [첫 기록](state/20260906_091033.md)에 남겼다. 이어 두 사진의 서로 다른
노출·별점 저장→정상 종료→재실행 후 각 값 유지도 오너가 확인했다
([저장·복원 보고](state/20260906_091405.md)). XMP 충돌·장애 복구·전체 시나리오 판정은 남았다.
**Sony α7 IV(ILCE-7M4) 오너 ARW의 파랑·보라 변색을 Linux에서 재현하고 수정했다.**
축소 YCC RAW에 이미 적용된 촬영 화이트밸런스를 다시 곱하던 오류였다. 디코더의 적용 완료
정보를 전달해 재적용을 막고 썸네일/큰 프리뷰 캐시 키를 v2로 갱신했다.
기본·실제 LibRaw/Vulkan 검사와 원본 PNG 비교를 확인했다. 2026-09-06 Windows 오너가
편집 화면의 보랏빛 해소를 확인했다. 다만 Sony에서만 썸네일보다 어둡고 회색이 낀 듯한
현상이 남는다고 보고했다. Linux에서 자동 밝기를 끈 LibRaw 기준 출력과 자체 출력은
거의 일치했지만 카메라 JPEG와 밝기·색감 차이는 남는다. 후속으로 선택적 **카메라 색감
맞추기**를 구현했다. Sony 표본의 미사용 영역 RGB MAE가 32.198→10.128로 줄었고
저장/복원·전체 PNG를 Linux에서 확인했다. 이후 Windows 오너가 여전히 회색 느낌을
보고했다. 후속 오너 확인에서 **‘카메라 색감 맞추기’를 누르면 많은 사진의 어두움이
카메라 프리뷰와 거의 비슷하게 개선되었다**고 보고했다. 다만 **촬영 원본부터 밝은
사진에서는 적용 후 오히려 과하게 밝아지는 문제**를 새로 보고했다. 편집기에서 노출을
올린 사진을 뜻하는지 물었고 오너가 촬영 원본의 밝기라고 명확히 했다.
**일반 장면의 개선은 부분 확인, 밝은 원본의 과도한 밝기는 미해결 장기 과제**로 구분한다.
밝은 문제 사진의 RAW·정확한 실행 커밋·전체 편집 값·PNG 비교는 미확보이며 원인은 미확정이다. 기본값은 기존 중립 현상이다. 제조사 프로파일 재현이나 E2c 정확도 통과가 아니다.
2026-09-06 [darktable 소스 조사](research/darktable-camera-rendering.md)에서 카메라 입력 보정과
선택적 기종 스타일의 분리, ILCE-7M4 기본 행렬 일치, 축소 YCC 비교 제한을 확인했다.
밝은 영역 채택 조건과 JPEG 근사의 학습/적용 위치 차이를 후속 후보로 남겼다.
제품 코드는 바꾸지 않았으며 darktable 실사진 현상 비교·새 밝은 문제 재현은 미실행이다.
후속 [M/S 분석 대조](research/darktable-camera-rendering.md#8-전달받은-ms-raw-분석과-우리-결함의-구분-2026-09-06-후속)에서
darktable의 축소 RAW 입력 미지원과 우리 앱의 맞추기 적용 후 밝기 문제를 별도로 유지했다.
M/S 형식만으로 과도한 밝기의 원인을 확정하지 않는다.
[검증 근거](validation/sony-ycc-color.md). 새 기능 `70b3d8c`의 [Linux CI](https://github.com/seniya/photo-editor-dev1/actions/runs/34005233025)는
기존 결제/한도 안내로 5잡 모두 step 실행 전 차단됐다. 기본 열기/저장 확인을 색 정확도 전체 판정으로 확대하지 않는다.
이전 색감 기능의 Linux 전체 범위 361개·기본 피처 studio/raw 42개 검사, 양쪽 clippy/fmt,
core wasm32와 release 빌드를 확인했다 ([실행 범위·중단 후 재검증](state/20260906_102425.md)).
[조사 과제](research/research-agenda.md#17-windows-편집-화면-파랑보라-변색-2026-09-06).

**개발은 Linux에서, 사용자 테스트(오너 테스트)는 Windows에서 진행한다.**
오너가 실행할 명령과 재현 절차는 Windows/PowerShell 기준으로 안내한다.
Linux 개발 환경의 테스트 통과와 Windows 오너 테스트 완료는 별도로 기록한다.
이 운영 방식은 2026-09-05 오너가 명시했다.
**2026-09-06 오너 요청으로 GitHub Linux/Windows CI를 모두 중단했다.**
필요한 빌드·테스트는 현재 Linux 개발 시스템에서 수행하고 Windows 검증은 오너 PC에서
진행한다. 다른 자동 검사 서비스로 대체하지 않는다. [ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md).
설정 변경 `7678ae5`의 [CI](https://github.com/seniya/photo-editor-dev1/actions/runs/34000170983)에서
Linux 5개 잡만 생성된 것을 확인했다. Linux 잡은 기존 결제/한도 안내로 실행 전 차단됐다.

---

## 1. 지금 되는 것 / 안 되는 것

### 된다

| 기능 | 어디서 | 비고 |
|---|---|---|
| 사용자 보정 사전 설정 | `studio` | 카탈로그별 저장·이름 변경/삭제·그룹/강도·정밀 검토·단일/일괄 적용·손상/동시 실행 보존 |
| 첫 사용·선택 사진 보정 이동 | `studio` | 상태별 안내·정렬 유지 검색 해제·선택 시작/이전/다음·현재/일괄 출력 구분 |
| 재현 초안 비교·출력 조건 재사용 | `studio` | 사진 옆 기준/초안·구도 비교, 명시적 선택·재검사/저장 뒤 출력 창·대상 확인 |
| 원본 확인 재현 JSON | `studio` | 별도 카탈로그 SHA/크기 검토·반영 전 재검사·원자 새 파일·취소/이력 |
| 카메라 곡선 정밀 제어 | `studio` | RGB 33점·기준/입력 그래프·수정/해제·v2 검토·원자 반영/undo·재현 표 |
| 작업 공간 재개·반복 출력 | `studio` | UI v5 별도 저장(v1~v4 읽기)·ID 복원·최근 폴더 명시적 사용·비동기 대상 확인·공통 그룹/체크 선택 |
| 사진 중심 작업 공간·사진 이동 | `studio` | 전체 폭 그리드·오른쪽 접이식 보정·고정 도구/상태·현재 페이지 이동 전 저장 |
| 버전·환경·진단 기록 | `studio` | 커밋/피처·실제 GPU·경로, 최근 200건 미리보기 후 새 파일 저장 |
| RAW 열기 (11개 브랜드) | `crates/raw` | LibRaw 0.22.2를 소스에서 컴파일해 정적 링크 |
| 임베디드 프리뷰 추출 | `photo-raw::preview` | JPEG. 열기 체감을 좌우한다 |
| 베이어 방향성 데모자이킹 | `develop.wgsl` | 경계 폭 0.78px — 정답과 일치 |
| X-Trans 전용 데모자이킹 | `develop.wgsl` | 경계 폭 1.35px. 육안 판정 통과(E3) |
| 비CFA 입력 (linear DNG, Foveon) | `develop.wgsl` | 데모자이킹을 건너뛰는 별도 경로 |
| 노출·대비·섀도·하이라이트 | `photo-core::edit` | 모두 중립값에서 항등 |
| 선택적 카메라 색감 맞추기 | `studio`, `photo-core::camera_look` | JPEG 참조의 장면별 곡선을 RAW에 적용. DB/XMP·화면·PNG 공통. 오너: 많은 사진의 어두움 개선 확인. 촬영 원본부터 밝은 사진은 과도하게 밝아짐, 미해결 |
| 레벨 (블랙/화이트 포인트) | 〃 | |
| HSL 6밴드 | 〃 | 색상·채도·명도 |
| 수동 선명화 | `photo-core::sharpen`, `studio`, GPU | 세 제한 값·PED6/XMP·44개 정밀 값/재현 v5·명시 복사. 13종/60MP·8화면 검증. 낮은 맞춤 해상도·원본 출력 비용 한계 공개. [근거](validation/manual-sharpen.md) |
| 수동 노이즈 감소 | `photo-core::denoise`, `studio`, GPU | 세 유한 값·PED5/XMP·41개 정밀 값/재현 v4·명시적 복사·공유 halo 8(선명화 포함). 실제 13종/60MP·12화면 검증 완료. [근거](validation/manual-denoise.md) |
| 하이라이트 여유 | 〃 | 화이트 레벨을 넘는 밝기를 담는다 |
| 이미지 방향 적용 | `photo-core::orientation` | 세로 촬영 |
| XMP 명세 변환 왕복 | `photo-core::xmp` | 왕복 후 현상 결과가 바이트 일치 |
| 폴더 가져오기·썸네일 그리드 | `apps/studio` | 100장 페이지·가시 행, 임베디드 JPEG와 센서 폴백 |
| 5만 장 제한 가져오기·재개 | `photo-catalog`, `studio` | 최대 32장 내구 chunk·DB v6 체크포인트·두 번 제한 순회·남은 수/부분 실패·취소/재시작 재개 |
| 촬영정보·선별 검색 | `photo-catalog`, `studio` | 현지 날짜·ISO·렌즈·별점/플래그, 미수집/미보고 구분 |
| 편집 DB 저장·복원 | `photo-catalog`, `studio` | 전환 전 커밋·XMP 보존 병합/충돌·정상 종료 전 작업 마무리 |
| 창에 표시하고 편집 | `apps/studio` | egui + wgpu, 우리 GPU 디바이스를 공유 |
| JPEG/PNG/TIFF 일괄 출력 | 〃 | 저장 스냅숏·직렬 큐·크기/품질·충돌/취소/실패 재시도, 8-bit 1024px 이하/TIFF float 512px 타일·구도/선형 축소·행 인코딩, 형식별 예산 초과 거부 |
| 상대 WB·히스토그램 | `photo-core`, `studio` | 촬영 WB 기준 조절·512px 이하 sRGB 표본, 세대/명세로 오래된 결과 폐기 |
| 확대/팬·자르기/수평 | `photo-core::geometry`, `studio` | 보기와 편집 분리·8방향 공통 구도, 비율 잠금 |
| 이력·보정 복사 | `studio`, `photo-core` | 사진별 세션 이력·최대 100사진 그룹 검토/확정, 최근 결과와 제한된 카탈로그별 작업 이력 복원·안정 ID 찾기·선택 실패 재검토·revision 충돌 보존 |
| 라이브러리 정렬 | `photo-catalog`, `studio` | 파일명/촬영일/가져온 시간/별점, 누락 마지막·동점 고정 |
| 원본 내용 확인·재연결 | 〃 | 지연 SHA-256 일치 후보만 연결, 편집·ID 유지 |
| XMP 충돌 선택·카탈로그 복원 | 〃 | 이전 편집/원문 보존, 검증된 복원 사본을 새 경로에 공개 |
| XMP sidecar 일괄 검토·정합 | 〃 | 전체 충돌/체크 범위 제한 읽기·소유 그룹 차이·사진별 선택·재검사/원자 DB·비소유 원문 백업·부분 결과 |
| 카탈로그 무결성 점검·제한 보고서 | 〃 | DB quick/full·RAW/XMP/캐시/부속 읽기 전용 집계·복구 순서·경로 없는 1MiB 보고서/현재 범위 재검증 |
| 합성 프레임으로 성능 측정 | `develop --synthetic` | RAW 파일 없이 잰다 |

### 안 된다 (알고 있는 것)

| 못 하는 것 | 원인 | 다룬 곳 |
|---|---|---|
| Sony α7 IV 기본 현상의 카메라 색감 재현 | 카메라 색감 맞추기로 많은 사진 개선 확인. 촬영 원본부터 밝은 사진의 과도한 밝기는 미해결 장기 과제 | [검증](validation/sony-ycc-color.md) |
| Nikon Z8/Z9 **High Efficiency** 센서 현상 | 코퍼스 Z8 HE는 메타·JPEG 프리뷰만 가능, 센서 디코딩 불가 | [camera-matrix §3.1](validation/camera-matrix.md), [OWNER-ACTIONS #7](OWNER-ACTIONS.md) |
| Canon R5 Mark II 코퍼스의 **임베디드 프리뷰** | 현행 추출 결과는 JPEG 경로에서 사용 불가. H.265 분류와 추출 위치 재확인 예정 | [camera-matrix §3.2](validation/camera-matrix.md) |
| 손실 압축 DNG | libjpeg 미설치로 **미검증** (미지원 확정이 아니다) | [OWNER-ACTIONS #2](OWNER-ACTIONS.md) |
| 유채색 정확도 판정 (E2c) | 차트 기준값이 없다 | [OWNER-ACTIONS #9](OWNER-ACTIONS.md) |
| 대량 라이브러리의 Windows 전체 성능 판정 | Linux 5만 행 등록·질의/500페이지·30분 DB와 혼합 RAW/Vulkan 표본 확인. 실제 5만 RAW·NTFS/D3D12 전체 화면·30분 RAM/VRAM 실측 남음 | [오너 #35](OWNER-ACTIONS.md#35-로드맵-27-windows-5만-장-카탈로그장시간-운용) |
| 로컬 보정 (브러시·그라디언트) | Phase 3 | |
| 색 그레이딩·자유 곡선 모델 | 의도적으로 미루었다. 기존 카메라 33점 곡선은 정밀 입력 제공 | [research-agenda.md](research/research-agenda.md) |

---

## 2. 구조 지도

### 2.1 크레이트와 앱

```
crates/catalog photo-catalog SQLite 정본·식별·저장·백업 (studio 연결)
crates/core   photo-core   중립 데이터 모델, 편집 명세, 색 계산, XMP. GPU를 모른다
crates/raw    photo-raw    LibRaw 심(C ABI) + RawDecoder 트레이트. 추출만 한다
crates/gpu    photo-gpu    wgpu 컨텍스트, WGSL 셰이더, 타일링, 서피스

apps/studio          소량 라이브러리·비동기 열기·DB 편집 저장·내보내기 (egui)
apps/develop         CLI 현상 + 성능 측정 (--bench, --synthetic)
apps/preview         프리뷰 경로 실험
apps/colorcheck      색 정확도 측정 (E2a/E2b/E2c)
apps/qualitycheck    데모자이킹 화질 측정 (합성 참값 대조)
apps/highlightcheck  하이라이트 계조 측정 (Spearman 순위상관)
apps/raw_dump        RAW 메타데이터 진단
```

03-D 3차 Linux 관련 검증: catalog/studio의 LibRaw·실제 Vulkan 구성 **82개**, 기본 구성 **77개** 통과.
큰 프리뷰 JPEG/센서/보정·재열기·LRU·취소 세대·늦은 결과를 포함한다. 두 구성 clippy/fmt 통과.
전체 워크스페이스·릴리스 재빌드는 영향 범위를 고려해 생략했다. 코드 `bb609e9`의 [CI](https://github.com/seniya/photo-editor-dev1/actions/runs/33999806748)는 계정 결제/지출 한도 안내로
8잡 모두 실행 전에 실패했다. 해당 Windows 검사는 미실행 이력으로 남긴다.
이후 오너 요청으로 Linux/Windows CI를 모두 중단했다.
[오너 조치 #11](OWNER-ACTIONS.md#11-github-actions-계정-결제지출-한도-확인)은 조치 불필요로 종결했다. 계정 문제가 해소되어도 자동 재개하지 않는다.

이전 03-D 2차 Linux 검증: LibRaw·실제 Vulkan GPU·모든 타깃 포함 **336개**, 기본 피처 **286개** 통과.
카탈로그 39개·벤치마크 2개·studio 36개(LibRaw 구성)를 포함한다. fmt/clippy와 release 진단 빌드를 확인했다.
core wasm32는 03-C 변경에서 통과했고 03-D는 core를 바꾸지 않았다.
03-D 2차 커밋 `375873f`의 [CI 8개 잡](https://github.com/seniya/photo-editor-dev1/actions/runs/33971473546)은 모두 통과했다.
새 백그라운드 GPU 검사도 Vulkan/D3D12 CI에서 통과했다. 실제 Windows 오너 판정은 별도다. [촬영정보 근거](validation/capture-metadata.md),
[1만 행 질의: Linux p95 5.683~43.120ms](validation/library-benchmark.md),
[동시 GPU 표본: RSS 1210.99MiB, 관측 GPU 288MiB](validation/background-thumbnail.md).
GPU 관측값은 샘플링 하한이며 전체 프레임/전체 자원 상한 통과를 뜻하지 않는다.
기본 검사에서 surface 프로세스 종료 SIGSEGV 1건이 있었다. 검사별 GPU 수명 보완 후
별도 프로세스 10회와 두 전체 구성의 정상 종료를 확인했다. native 원인 스택은 미확보다.

### 2.2 데이터 흐름

```
RAW 파일
  └ LibRaw (추출기 역할만 — dcraw_process는 심 헤더에 없다)
      └ RawFrame  ← 중립 데이터 모델. 여기부터 LibRaw를 모른다
          └ wgpu 업로드 (타일 단위, 무복사)
              └ develop.wgsl
                  └ RGBA8 출력 → 화면 블릿 또는 PNG
```

타일링은 **개별 자원의 크기를 제한**한다. 전체 타일의 업로드·상주량까지 센서 크기와
무관한 것은 아니다. 현상 시간은 출력 픽셀 수 외에도 CFA·축소 배율·보정 내용에
의존하며 Phase 0의 약 1.1ms/MP를 전체 UI나 현재 모든 경로의 상수로 사용하지 않는다.
여기서 무복사는 일부 레이아웃의 CPU 타일 사본 제거를 뜻하며 LibRaw→RawFrame 복사나
CPU→GPU 전송 전체가 사라졌다는 뜻은 아니다.

### 2.3 현상 파이프라인 단계 순서

```
블랙 레벨 → 화이트밸런스 → 데모자이킹 → 카메라→sRGB 행렬 → 선택적 카메라 색감 곡선
  → 노출 → 레벨 → 톤 곡선 → HSL → 하이라이트 여유 → 색역 맞춤 → 감마
```

노출·레벨·톤·HSL·하이라이트 여유의 **사용자 보정은 중립값에서 항등**이다.
블랙 차감·WB·데모자이킹·색 변환·감마 등 기본 현상까지 항등이라는 뜻은 아니다. 이것이 회귀를 잡는 가장 강한 성질이다 —
값을 건드리지 않았는데 출력 바이트가 바뀌면 그 단계가 틀린 것이다.

---

## 3. 실측으로 확정된 사실

기존 실행 결과와 그 측정 조건을 적는다. 대량 임포트 환산처럼 추정인 값은 별도 표시한다.

### 3.1 성능 — Linux 코퍼스의 엔진·열기·메모리 기록

측정 환경: GTX 1070 / Vulkan / Linux Mint 22.3. 근거: [phase0-benchmark.md](validation/phase0-benchmark.md)

| 지표 | 목표 | 측정 조건별 기록 | 판정 |
|---|---|---|---|
| Phase 0 GPU 현상 p95 (UI 전체 지연 제외) | < 16ms | **2.50ms** | ✅ 6.4배 여유 |
| GPU 전체 보정 경로, 4K 목표 (E5) | < 16ms | **14.34ms** (코퍼스 12/12 통과) | ✅ |
| 50~51MP RAW CLI 열기 기록 | 60MP 목표 < 1.5s | **약 0.87~0.97s** (측정별 차이) | 코퍼스 통과, 60MP 실파일·Windows 화면 표시 별도 |
| GPU 메모리 피크 | < 2GB | **0.35GB** | ✅ |

Windows/D3D12 측정은 **통과 보고를 받았으나 수치가 아직 문서에 없다**
([OWNER-ACTIONS #4](OWNER-ACTIONS.md)).

`develop --bench`는 파라미터 갱신부터 GPU 완료 대기까지를 측정한다. 실제 입력·UI
합성·화면 표시 전체 지연은 이 수치에 포함되지 않는다. 과거 Windows D3D12 CI는
03-A에서 `WGPU_BACKEND=dx12` 강제와 실제 백엔드 확인을 보완한 뒤 통과했다.
2026-09-06부터 해당 CI 잡은 제거했다. Windows 백엔드 확인과 성능 수치는 오너 PC에서
검증·기록하며 과거 CI 통과로 현재 실기 검증을 대신하지 않는다.

성능에 대해 알아낸 비직관적 사실 둘.

1. **홀수 축소 배율이 3배 느리다.** 홀수 배율에서는 CFA 패리티가 픽셀마다 번갈아
   바뀌어 워프 안의 분기가 갈라진다. 베이어에만 있는 현상이고 X-Trans에는 없다
   (X-Trans의 균일 루프에는 사이트별 분기가 없다). → [§5.1](validation/phase0-benchmark.md)
2. **2D 블랙 패턴 조회가 1.65배 비싸다.** 그런데 대부분의 카메라는 패턴이 균일해서
   스칼라로 접을 수 있었다. → [§5.4](validation/phase0-benchmark.md)

### 3.2 색 — E2a·E2b 통과, E2c 대기

근거: [color-accuracy.md](validation/color-accuracy.md)

| 기준 | 목표 | 실측 | 판정 |
|---|---|---|---|
| E2a 중성 축 최대 C\*ab | < 2.0 | **1.73** (평균 0.72) | ✅ |
| E2b 그레이 램프 단조성 | 단조 감소 | 유지 | ✅ |
| E2c 유채색 평균 ΔE\*ab | < 3 | — | ⏸ 기준값 없음 |

E2c는 **기준값을 추측해 넣지 않는다.** 틀린 기준값으로 재면 하네스 자체가 무의미해지고,
그것이 맞는지 확인할 방법도 없다. 하네스는 기준값 파일을 주면 바로 쓰는 형태로
만들어 두었다.

색차는 CIE76 ΔE\*ab를 쓴다. ΔE00이 지각 균등성 면에서 낫지만 구현의 정확성을 공개
시험 데이터로 검증해야 하며, 검증되지 않은 색차는 **틀렸는지 알 수 없는 숫자**가 된다.

### 3.3 화질 — 데모자이킹

근거: [demosaic-quality.md](validation/demosaic-quality.md), [e3-visual-review.md](validation/e3-visual-review.md)

| 경로 | 경계 폭 | 정답 | 비고 |
|---|---|---|---|
| 베이어 (방향성) | **0.78px** | 0.78px | 일치 |
| X-Trans | **1.35px** | 0.78px | 1.7배 무르다. 개선 전 3.36px |

X-Trans는 수치상 베이어보다 무르지만 **육안 판정(E3)을 통과했다**(2026-09-05).
수치가 나쁘다고 화질이 나쁜 것은 아니며, 그래서 사람이 봐야 했다.

### 3.4 카메라 호환성 — 11개 브랜드 13개 파일

근거: [camera-matrix.md](validation/camera-matrix.md). 회귀 테스트가 코퍼스를 매번 검증한다.

코퍼스 13/13 파일에서 메타데이터, 12/13에서 센서 현상, CLI 프리뷰 경로에서 13/13
프리뷰를 얻었다. 프리뷰는 임베디드 11/센서 폴백 2다. 라이브러리 UI 구현 완료를 뜻하지
않으며, 코퍼스 부재 시 해당 테스트는 건너뛰므로 CI 전체에 실제 파일 검증을 보장하지 않는다.

### 3.5 프리뷰 준비 비용과 임포트 추정 (2026-09-05 측정 기록)

Phase 2의 전제가 되는 수치다. 한 장을 그리드에 올리는 데 드는 **실제 작업**만 잰
것이며 PNG 쓰기·DB·전체 해시·캐시 저장·UI 표시는 포함하지 않는다. 측정: `develop --preview --max-width 1600`, GTX 1070.

| 경로 | 파일 | 열기+디코딩+현상 |
|---|---|---|
| **임베디드 JPEG** | DJI FC6310 | 6.2ms |
| | Sony ILCE-1 (유효 50.1MP) | 11.9ms |
| | Nikon Z8 | 17.4ms |
| | Canon 5D Mark IV | 56.6ms |
| | Fujifilm X-T50 | 82.0ms |
| | Sigma SD1 Merrill | 106.3ms |
| **센서 경로** | Canon EOS R5 Mark II (CR3) | **547.8ms** |
| | Hasselblad CFV-50c (3FR) | **888.9ms** |

선택한 샘플 사이에는 수십 배 차이가 있다. 1만 장 직렬 합산은 임베디드 약 1~18분,
센서 약 1.5~2.5시간으로 **추정**된다. 실제 대량 임포트는 병렬 수·디스크·해시·캐시 쓰기를
포함해 다시 잰다. 해당 센서 경로 약 548ms 중 RAW 디코딩 약 536ms, 현상 약 10ms로
디코딩이 지배적이다. Canon 전체나 모든 CR3의 고정 비용으로 일반화하지 않는다.

---

## 4. 결정 색인 (ADR)

| # | 결정 | 한 줄 |
|---|---|---|
| [0001](adr/ADR-0001-1차-개발-OS-및-기준-벤치마크-머신.md) | 개발 OS와 출시 타겟 | Linux에서 개발하고 Windows로 출시. CI 정책은 ADR-0025로 변경, Windows 오너 PC 검증 유지 |
| [0002](adr/ADR-0002-저장소-및-크레이트-구조.md) | 크레이트 구조 | core는 GPU를 모르고 raw는 LibRaw를 가둔다 |
| [0003](adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) | LibRaw 라이선스 | CDDL-1.0 수령 → 정적 링크 + 독점 상용 배포 가능. 금지 컴포넌트는 **매크로를 정의하지 않아** 켜질 수 없다 |
| [0004](adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md) | 디코더 추상화 | 좁은 C ABI 심. `dcraw_process()`가 헤더에 없어 호출 경로가 존재하지 않는다 |
| [0005](adr/ADR-0005-소프트웨어-렌더링-기반-GPU-파이프라인-개발.md) | 헤드리스 개발 | 창 없이 오프스크린 + 타일 단위. GPU가 없던 기간을 이것으로 건넜다 |
| [0006](adr/ADR-0006-Phase-1-착수-판정.md) | Phase 1 착수 | 조건부 Go. 조건 C1 = Windows D3D12 측정 |
| [0007](adr/ADR-0007-톤-매핑과-색역-맞춤-색상-보존-방식.md) | 톤·색역 | 확장 Reinhard. H=1에서 대수적으로 항등 |
| [0009](adr/ADR-0009-베이어-방향성-데모자이킹.md) | 베이어 데모자이킹 | 방향 적응. 경계 폭 3.41 → 0.78px |
| [0010](adr/ADR-0010-X-Trans-전용-데모자이킹.md) | X-Trans | 전용 경로. 베이어 커널을 재사용할 수 없다 |
| [0011](adr/ADR-0011-최소-UI-스택-선택.md) | UI 스택 | egui + wgpu. 우리 GPU 디바이스를 공유해 CPU 왕복이 없다 |
| [0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md) | Phase 2 진행과 저장·검증 | 채택. DB 정본 + XMP 동기화, 소량 완주 후 대량 확장, 단계별 Windows 오너 검증 |
| [0013](adr/ADR-0013-문서-분류와-경로-규칙.md) | 문서 분류·경로 | 목표·로드맵·설계·검증·가이드·연구·검토 분리, 기존 ADR/상태 식별자 유지 |
| [0014](adr/ADR-0014-카탈로그-저장과-복구-계약.md) | 카탈로그 저장·복구 | 별도 SQLite 크레이트, FULL 커밋, 버전 충돌, 안정 ID와 온라인 백업 |
| [0015](adr/ADR-0015-소량-라이브러리와-비동기-사진-전환.md) | 소량 UI·사진 전환 | 제한된 작업 큐, 전환 전 DB 커밋, XMP 최초 가져오기, 방향 표시 |
| [0016](adr/ADR-0016-XMP-원문-보존과-동기화.md) | XMP 보존과 동기화 | URI/원문 범위 파싱, 이전 문서 백업·버전 확인·중단 재시도 |
| [0017](adr/ADR-0017-촬영정보와-카탈로그-v2-이행.md) | 촬영정보·DB v2 | EXIF 원문 시각/오프셋, 현지 날짜 검색, 백업 후 이행 |
| [0018](adr/ADR-0018-디스크-썸네일-캐시와-대량-측정.md) | 디스크 캐시·대량 측정 | 정본과 별도 SQLite LRU·1GiB 페이지 상한·합성 질의 구분 |
| [0019](adr/ADR-0019-백그라운드-GPU-썸네일과-전체-준비.md) | 백그라운드 GPU·전체 준비 | 작업 디바이스·작은 결과 큐·100 ID 페이지·취소/실패 집계 |
| [0020](adr/ADR-0020-개발-시간-기록과-검증-범위.md) | 개발 시간·검증 범위 | 단계별 시간, 변경에 맞는 로컬 검사 |
| [0021](adr/ADR-0021-큰-프리뷰-캐시와-가시-요청-폐기.md) | 큰 프리뷰·요청 폐기 | 1600px·별도 2GiB LRU, 작업 전후 세대 검사 |
| [0022](adr/ADR-0022-Windows-CI-중단과-오너-PC-검증.md) | Windows CI 중단 | 당시 Linux CI 유지 결정은 ADR-0025로 대체, Windows 오너 검증 유지 |
| [0023](adr/ADR-0023-촬영-WB-적용-상태와-캐시-무효화.md) | 촬영 WB 적용 상태 | 원래 계수 보존·재적용 방지, 현상 캐시 v2 |
| [0024](adr/ADR-0024-선택적-카메라-색감-근사.md) | 선택적 카메라 색감 근사 | 장면별 RGB 곡선·PED2/XMP 저장, 기존 중립 현상 유지 |
| [0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md) | CI 전체 중단 | 필요한 검사는 현재 Linux 시스템에서 실행, Windows 오너 검증 유지 |
| [0026](adr/ADR-0026-라이브러리-정렬과-안전한-복구.md) | 정렬·안전한 복구 | v3, 지연 내용 증거·명시적 XMP 선택·새 카탈로그 복원, 측정 범위 분리 |
| [0027](adr/ADR-0027-개발-로드맵과-오너-검증-분리.md) | 개발·오너 검증 분리 | 03 개발 완료, F1~F10 오너 이관, 04 기능·Linux 검증 계획 |
| [0028](adr/ADR-0028-기본-편집과-출력-계약.md) | 기본 편집·출력 계약 | 상대 WB·공통 구도·PED3/v4·세션 이력·직렬 출력 |
| [0029](adr/ADR-0029-베타-진단과-로컬-패키징.md) | 베타 진단·로컬 패키징 | 제한된 세션 기록·선택 저장·Windows 오너 묶음·반복 자원 기준 |
| [0030](adr/ADR-0030-출시-근거와-검증된-버전-폴더.md) | 출시 근거·고지·버전별 설치 | Windows 결과 분리·원문/소스·실제 실행본 대조·기존 버전/DB 보존 |
| [0031](adr/ADR-0031-출력-축소의-선형-면적-평균.md) | 출력 축소 화질 | 선형 sRGB 면적 평균·투명 경계·비정수 축소·행별 취소 |
| [0032](adr/ADR-0032-출력-타일-상한과-구도-축소-결합.md) | 출력 메모리 | 1024 타일·방향/구도/면적 평균 결합·PNG 행 스트림·768MiB 논리 예산 |
| [0033](adr/ADR-0033-사진-중심-작업-공간과-공유-캔버스.md) | 사진 중심 UI | 공통 컨트롤·현재 페이지 사진 이동·입력/GPU 공유 캔버스·고정 저장/출력 |
| [0034](adr/ADR-0034-작업-공간-재개와-명시적-출력-재사용.md) | 작업 재개 | 별도 UI v1 원자 저장·ID 복원·명시적 최근 출력·공통 복사 문맥 |
| [0035](adr/ADR-0035-기본-사전-설정과-정밀-재현.md) | 사전 설정·재현 | 고정 기준/강도·정밀 값·새 재현 기록 |
| [0036](adr/ADR-0036-사전-설정-반복-사용과-정밀-입력-검토.md) | 반복 탐색 | 즐겨찾기/최근·설정 v2·숫자 검토 |
| [0037](adr/ADR-0037-카메라-곡선-정밀-제어와-재현.md) | 카메라 곡선 | 기존 33점 RGB 공개 입력·해제·묶음 v2·수동 재현 |
| [0038](adr/ADR-0038-원본-확인-재현-기록-불러오기.md) | 재현 기록 불러오기 | 제한 JSON·SHA 재확인·별도 카탈로그·초안/반영·취소/실패 보존 |
| [0039](adr/ADR-0039-재현-초안-비교와-출력-조건-재사용.md) | 재현 초안 비교·출력 재사용 | 임시 명세·성공 GPU 구도·명시적 선택·저장 후 출력 조건 |
| [0040](adr/ADR-0040-첫-사용-안내와-선택-사진-보정-이동.md) | 첫 사용·선택 사진 보정 | 상태별 다음 행동·검색 제한 해제·기존 저장 후 선택 이동 |
| [0041](adr/ADR-0041-사용자-보정-사전-설정-저장과-재사용.md) | 사용자 보정 정의 저장·재사용 | 카탈로그별 원자 파일·선택 그룹·정의/최종 값 수명 분리 |
| [0042](adr/ADR-0042-사용자-사전-설정-이동과-원자-가져오기.md) | 사용자 정의 이동·백업 | 별도 의미 버전·선택 새 파일·이름 충돌 검토/원자 추가 |
| [0043](adr/ADR-0043-사용자-사전-설정-탐색과-사용-이력.md) | 사용자 정의 탐색·반복 | 이름/그룹·ID/revision 참조·즐겨찾기/최근 강도·설정 v3 |
| [0044](adr/ADR-0044-일괄-사전-설정-검토와-결과-확인.md) | 일괄 검토·결과 | 최신 읽기 전용 검토·명시적 확정·실패 ID 재검토·성공분 undo |
| [0045](adr/ADR-0045-보정-복사-일괄-검토와-최근-결과-수명.md) | 보정 복사 검토·최근 결과 | 클립보드/그룹 고정·저장 없는 검토·결과 재열기·undo 수명 |
| [0046](adr/ADR-0046-로드맵-개발-주기와-완주-단위-확대.md) | 로드맵 개발 주기 확대 | 20부터 기본 10개 이상 독립 개발 항목·수직 완주·체크포인트 기록 |
| [0047](adr/ADR-0047-제한된-일괄-이력과-안전한-후속-행동.md) | 제한된 일괄 이력·안전한 후속 행동 | 경로 없는 v1·100건/1MiB·원자 병합/격리·과거 undo 금지·현재 기준 재검토 |
| [0048](adr/ADR-0048-제한-컨테이너와-새-디렉터리-작업-묶음-복원.md) | 제한 컨테이너·새 디렉터리 작업 묶음 | 무압축 v1·역할별 SHA-256/상한·worker 논리 스냅숏·경로 재결합·원자 새 디렉터리 |
| [0049](adr/ADR-0049-내용-확인-원본-루트-일괄-재연결.md) | 내용 확인 원본 루트 일괄 재연결 | 실행 중 성분 매핑·4-worker SHA-256·적용 직전 재검사·원자 위치 갱신·XMP 원문 보존 |
| [0050](adr/ADR-0050-제한된-XMP-일괄-검토와-정본-우선-정합.md) | 제한 XMP 일괄 검토·정본 우선 정합 | 4-worker 제한 읽기·소유 그룹 차이·사진별 전체 선택·원문/revision 재검사·DB 우선 원자 반영·파일 부분 결과 |
| [0051](adr/ADR-0051-카탈로그-정본-XMP-재구축과-출력-후-검증.md) | 카탈로그 정본 XMP 재구축·출력 후 검증 | 정본/baseline 인벤토리·명시적 쓰기 계획·적용 직전 재검사·비소유 복원·원자 공개 뒤 바이트/재파싱 확인 |
| [0052](adr/ADR-0052-읽기-전용-카탈로그-무결성-점검과-제한-보고서.md) | 읽기 전용 카탈로그 무결성 점검·제한 보고서 | DB/RAW/XMP/캐시·부속 구분, 자동 복구 금지, 경로 없는 상한 보고서·SHA-256/현재 범위 재검증 |
| [0053](adr/ADR-0053-세대별-대형-카탈로그-탐색과-제한-응답성-측정.md) | 세대별 대형 카탈로그 탐색·제한 응답성 측정 | DB v5 인덱스/계획·페이지 세대 폐기·가시 자원/우선순위·경로 없는 제한 지표 |
| [0054](adr/ADR-0054-제한-chunk-가져오기와-5만-장-운영.md) | 제한 chunk 가져오기·5만 장 운영 | DB v6·32장 트랜잭션·두 번 제한 순회/재개·동적 질의/안정 정렬·장시간 지표 |
| [0055](adr/ADR-0055-수동-렌즈-보정의-전체-좌표와-표본-계약.md) | 수동 렌즈 전체 좌표·표본 계약 | CPU 기준·단조 방사형/비네팅·선형 보간/검정 경계, 0056에서 제품 연결 |
| [0056](adr/ADR-0056-렌즈-편집-형식과-타일-현상-통합.md) | 렌즈 편집 형식·타일 현상 통합 | PED4/XMP·정밀/재현·명시 복사, 선형 표본/ROI·프리뷰 비용/메모리 예산 |
| [0058](adr/ADR-0058-수동-노이즈-감소와-원본-공간-재현.md) | 수동 노이즈 감소·원본 공간 재현 | 선형 sRGB 3×3·중립 보존·세 값/PED5/XMP·v4 기록·명시 복사 |
| [0059](adr/ADR-0059-수동-선명화와-제한된-원본-반경.md) | 수동 선명화·원본 반경 | 휘도 tent unsharp·문턱/변화량 제한·PED6/v5·공통 표본 루프와 비용 한계 |
| [0060](adr/ADR-0060-디테일-필터-단계-분리와-제한-캐시.md) | 디테일 단계 분리·제한 캐시 | RGBA32Float 네 단계·의존성별 384MiB·원본 출력 가속·Dx12 실기 분리 |
| [0061](adr/ADR-0061-사진-중심-UI와-작업-상태-분리.md) | 사진 중심 UI·처리 상태 | 세션 보기·분류·공통 입력·고정 상태/상세·엔진 응답성 후속 분리 |
| [0062](adr/ADR-0062-비동기-미리보기와-완성-출력-공개.md) | 비동기 미리보기 | 전용 GPU 작업자·완성 출력 복사·진행 중 계산 보존과 최신 입력 병합·정상 종료 |
| [0063](adr/ADR-0063-Dx12-DXC-비교와-단계별-시작-진단.md) | Dx12 시작 진단 | 고정 동적 DXC·명시 FXC 비교·실행/readback·첫 present 로그·시간 제한 진단 자식 |
| [0064](adr/ADR-0064-미리보기-반복-계산과-수동-재준비.md) | 반복 미리보기 | 동일 명세 생략·표시 호출 계측·명시적 재준비 |
| [0065](adr/ADR-0065-카탈로그별-보기-배치-복원.md) | 배치 재개 | workspace v8·범위 검증·구버전 이행·편집 독립 |
| [0066](adr/ADR-0066-내용-확인-원본-캐시와-상주-회계.md) | 원본 준비 재사용 | 내용 확인2장/192MiB·공개 센서384MiB·공유 자원 회계 |
| [0067](adr/ADR-0067-원본-취소와-출력-작업자-분리.md) | 원본/출력 응답성 | 청크 취소·세대·사전 센서 예산·DB 없는 출력 작업자 |
| [0068](adr/ADR-0068-출력-결과와-현재-정본-재시도-검토.md) | 출력 결과/재시도 |100행 상태·현재 정본 재검토·변경 보정 개별 선택 |
| [0069](adr/ADR-0069-혼합-작업-진단과-세션-출력-GPU-수명.md) | 혼합 진단/GPU 수명 | 고정 진단 슬롯·실제 출력 GPU·세션 재사용 |
| [0070](adr/ADR-0070-원본-준비-소유권과-단일-writer.md) | 원본 전용 작업자 | 헤더/디코딩 소유권·단일 writer·최신 결과/회수 |
| [0071](adr/ADR-0071-준비-중-탐색과-응답-진단.md) | 준비 중 탐색/진단 | 저장 응답 뒤 탐색 허용·고정 진행/명령 관측 |
| [0072](adr/ADR-0072-파생-이미지-작업자와-정본-연결.md) | 파생 이미지 작업자 | DB 없는 캐시/GPU 소유권·최신 정본 연결·종료 회수 |
| [0073](adr/ADR-0073-이미지-준비-공정성과-완료-집계.md) | 전체 준비 공정성·집계 | 실행 ID·4:1 선택·명령8개 뒤 진행·고정 자원 관측 |
| [0074](adr/ADR-0074-폴더-입력-준비와-단일-writer-등록.md) | 폴더 입력 준비·단일 writer | DB 없는 순회/헤더/XMP·32입력 채널·등록 직전 대조·취소/회수·재개 |
| [0075](adr/ADR-0075-XMP-입력-준비와-정본-공개-경계.md) | XMP 입력 준비·정본 공개 | 활성1·pending 순환·최신값 재대조·종료 후 재개·일괄 검토 취소 세대 |
| [0076](adr/ADR-0076-분석-작업자와-명시적-카메라-색감-적용.md) | 분석 작업자·명시 색감 | 종류별 최신 대기·384MiB 논리 상한·편집 재대조·명시 적용·독립 취소 |
| [0077](adr/ADR-0077-일괄-XMP의-사진별-적용과-준비-분리.md) | 일괄 XMP 사진별 적용 | 준비1·사진별 커밋/공개·부분 실패/취소·회수 |
| [0078](adr/ADR-0078-비모달-XMP-검토와-편집-보호.md) | 비모달 XMP 검토 | 독립 pending·후속 편집 보호·숨김/재열기·100행 표시 |
| [0079](adr/ADR-0079-XMP-검토-자원-예산과-불변-원문.md) | XMP 검토 자원 | 1만 행·원문32MiB별 예산·불변 공유·완료 회수·약30분 계획 단위 |
| [0080](adr/ADR-0080-XMP-검토-묶음과-ID-직접-조회.md) | XMP 검토 묶음 | 선택 PK·1~100장 ID 커서·수량 고지·명시 후속 읽기 |
| [0081](adr/ADR-0081-XMP-범위-변경-표식과-재탐색.md) | 범위 변경 표식 | DB 표식·명시 재탐색·실패/취소 보존 |
| [0082](adr/ADR-0082-XMP-선택-보존-범위-상태-확인.md) | 범위 상태 확인 | 선택 보존·요청 수명·늦은 응답 격리 |
| [0083](adr/ADR-0083-XMP-범위-확인-세션-진단.md) | 범위 확인 진단 | 창별 고정 세션 집계·취소/무효화/폐기·UI 경과 |
| [0085](adr/ADR-0085-키보드-탐색과-명시적-명령-실행.md) | 키보드 탐색·명령 실행 | 안정 ID·페이지 범위 체크·포커스 복귀·명시 실행·입력 소유권 |
| [0084](adr/ADR-0084-사진-중심-공통-시각-체계.md) | 사진 중심 UI | 중립 공통 표면·명시 주 행동·고정 폭 사진 목록·기존 저장 계약 유지 |

| [0086](adr/ADR-0086-현상-세션-기준과-명시적-복원.md) | 현상 세션 기준 | 한 개 기준·A/B 표시·명시 전체 복원·현재 저장/출력 |
| [0087](adr/ADR-0087-현상-기준의-읽기-전용-명세-차이.md) | 읽기 전용 보정 차이 | 44개 필드/곡선·그룹 필터·정밀 값·비활성 설정 포함 |

| [0088](adr/ADR-0088-현상-기준의-그룹-선택-복원.md) | 그룹 선택 복원 | 원자 명세 병합·별도 선택/검토·후속 편집 차단·단일 undo |

| [0092](adr/ADR-0092-비교-검토의-높이-제한과-접기-포커스.md) | 비교 작업 공간 | 본문 높이 제한·접기/재개·입력 포커스 보호 |

| [0093](adr/ADR-0093-세션-보정-이력의-읽기-전용-탐색.md) | 세션 보정 이력 | 사진/현재 명세/세대 대조·읽기 선택·기존 undo 격리 |
| [0094](adr/ADR-0094-보정-이력-검색-보고서와-조회-자원.md) | 이력 탐색·자원 | 검색/순변경·범위 명시 보고서·지연 캐시·세 탭 |

ADR-0008은 결번이다.

---

- [ADR-0057](adr/ADR-0057-선형-float-현상과-16-bit-sRGB-TIFF.md): 선형 float·고정 RGB16/sRGB ICC·행 TIFF·v5/v3·1GiB 예산.

## 5. 열려 있는 것

### 5.1 오너 조치 — [OWNER-ACTIONS.md](OWNER-ACTIONS.md)

| # | 항목 | 상태 |
|---|---|---|
| 4 | Windows D3D12 측정 | 통과 보고를 받았으나 **수치 미기록** |
| 9 | SpyderCHECKR 기준값 | E2c를 막고 있다 |
| 2 | libjpeg 설치 | 손실 압축 DNG 검증 |
| 5 | LibRaw 소스 공개 호스팅 | 첫 배포 전 (CDDL 3.1 이행) |
| 6 | 변호사 검토 | 상용 배포 전 |
| 7 | Nikon HE 대응 방침 | 결정 필요 |
| 10 | Windows 단계별 오너 테스트 | 기능 산출물 준비에 맞춰 실행·기록 |
| 28 | Windows 20 일괄 이력·복구 | 개발 완료와 분리, 파일 경합·DPI/입력 실기 재개 대기 |
| 30 | Windows 22 원본 루트 재연결 | 개발 완료와 분리, NTFS 드라이브/권한·해시 취소·DPI/입력 실기 재개 대기 |
| 31 | Windows 23 XMP 일괄 정합 | 개발 완료와 분리, NTFS 잠금/권한·두 실행·부분 결과·DPI/입력 실기 재개 대기 |
| 34 | Windows 26 1만 장 탐색·응답성 | 개발 완료와 분리, 실제 저장장치·NTFS/D3D12·DPI/입력·장시간 자원 실기 재개 대기 |
| 35 | Windows 27 5만 장·장시간 운용 | 개발 완료와 분리, 실제 RAW/NTFS/D3D12·30분 자원 실기 재개 대기 |
| 38 | Windows 30 수동 노이즈 감소 | 고ISO/기준 표본·질감/색 경계·D3D12/NTFS·DPI/입력 실기 재개 대기 |
| 36 | Windows 28 수동 렌즈 보정 | 개발 완료와 분리, 광학/경계·D3D12/대형 출력·DPI/입력 실기 재개 대기 |
| 37 | Windows 29 TIFF 출력 | 외부 RGB16/sRGB ICC·D3D12/NTFS·대형 출력·DPI 실기 재개 대기 |
| 14 | Windows 06 설치/복귀·축소·출시 정책 | 개발 완료와 분리, 실제 패키지/지원 정책 판정 대기 |
| 11 | GitHub Actions 결제/지출 한도 | CI 전체 중단으로 조치 불필요·종결. 결제 문제 해결 판정은 아님 |

### 5.2 외부 코퍼스 확보의 제약

2026-09-05 이전 측정에서 `raw.pixls.us` 연결 타임아웃이 보고되었다. 이는 당시
관측이며 현재 장애 지속 여부나 서버 측 원인을 확정하지 않는다. 이번 문서 점검에서는
외부 호스트를 재측정하지 않았다. 로컬에는 코퍼스 13개 파일이 있고, `--synthetic`과
`docs/images/e3/`로 일부 검증을 외부 다운로드와 독립적으로 수행할 수 있다.

### 5.3 미결정 (제품)

제품명·브랜딩이 미정이며 여기에 **XMP 네임스페이스 URI가 묶여 있다.** 배포 후에는
호환성 이행 없이 바꿀 수 없으므로 출시 전 확정이 필요하다([xmp-compatibility.md §3.1](design/xmp-compatibility.md)).

### 5.4 채택한 다음 설계와 현재 구현의 차이

[ADR-0012](adr/ADR-0012-로드맵-03-착수와-제품-검증-기준.md)는 **Accepted**다.
[로드맵 03](roadmaps/roadmap_03.md)의 DB 정본 + XMP 동기화와 03-A~E 개발은 완료했다.
F1~F10의 남은 실기 판정은 OWNER-ACTIONS #10으로 이관했다. 03-A의 [저장 계약과 예산](design/catalog-storage.md)을 작성하고 최소 DB API를 구현했다.

현재 studio의 편집 정본은 **SQLite**다. 기존 XMP는 첫 등록 때만 가져오고 원문 기준을 보관한다.
외부 XMP는 구조·네임스페이스 검증 후 소유 속성만 교체하며 이전 원문을 백업한다.
별점·플래그·라벨과 이름/경로·카메라·선별 검색, 버전별 편집 썸네일을 연결했다.
촬영일·렌즈·ISO 메타데이터/질의와 기존 v1 DB의 백업 후 v2 이행도 연결했다. 판독 실패/없는 사이드카에서
이전 사진 값이 이어지는 경로를 제거했고, 정상 전환·종료는 편집 커밋 응답을 기다린다.

256px 결과는 별도 SQLite 디스크 캐시에 LRU로 보관한다. 주 파일 1GiB 상한·체크섬/원본/버전 검사를
연결했고 캐시 실패는 정본 작업과 분리한다. 전체 썸네일 준비는 100 ID 페이지·취소·실패 집계로 연결했다.
RAW 디코딩·카탈로그·캐시 파일·폴더 탐색·센서 썸네일 GPU 현상은 작업 스레드에서 수행한다.
현상 화면 사진의 GPU 업로드·파일 대화상자는 UI 스레드에서 처리한다. JPEG/PNG/TIFF 출력은
04에서 작업 스레드의 직렬 큐로 옮겼고 사진/타일 사이와 파일 공개 전에 취소를 확인한다.
큰 프리뷰는 라이브러리 카드에서 요청하며 저장된 보정 결과 또는 출처를 표시한 카메라 JPEG를 제공한다.
별도 `.preview-cache.sqlite`는 2GiB LRU이고 최대 1600px다. 가시 요청과 프리뷰를 세대별로 폐기한다.
정렬 확장·재연결/복원 UI를 구현했고 v3 이행/복구와 Linux 자원 표본을 확인했다.
Windows 전체 자원 피크 판정은 남았다. Linux 헤드리스 측정은 실제 창의 조작·지연과 별도다. egui 가시 행/실제 텍스처 구성과
GPU 표시 픽셀은 헤드리스로 검증했다. Windows 빌드·실행·단일/폴더 가져오기는 오너 정상
동작 보고를 받았으며 두 사진의 노출·별점 저장과 정상 종료 후 재실행 복원도 확인했다.
Windows 표시 색·전체 UI 지연과 03-B~E 종합 시나리오 판정은 미완료다.
[정렬/복구/측정 도구](guides/library-owner-validation.md)를 준비했으며 오너의 전반적 정상 보고를 받았으며 세부 항목/수치 판정은 남았다.
이 오너 판정은 개발 완료와 분리한다. 로드맵 04~28의 개발·Linux 검증을 마쳤다.
로드맵 29의 고정밀 TIFF 출력·색 표현과 재현은 개발·Linux 검증 완료다. 로드맵 30의 수동 노이즈 감소도 개발·Linux 검증 완료이며 로드맵 31~34도 개발·Linux 검증 완료이며 35·36도 개발·Linux 검증 완료다.
E3는 기록된 Fujifilm 크롭의 오너 판정 범위로 유지한다.
문서 역할과 현재 기준은 [문서 안내](README.md), 정합성 수정 내역은
[점검 보고서](reviews/20260905-documentation-audit.md)를 참고한다.

---

## 6. 재현 방법

아래는 **Linux 개발 검증** 명령이다. Windows 오너 실행 절차는 [RUN](guides/run-studio.md)에 있다.

```bash
# 빌드 전제 — LibRaw를 vendor/ 아래에 빌드한다
./scripts/build-libraw.sh

# 실제 GPU와 studio 내부의 LibRaw 경로까지 검증
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw

# 기본 피처 경로
cargo test --workspace

# 로컬 정적 검사
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features studio/libraw,photo-raw/libraw -- -D warnings

# 성능 측정 (RAW 파일 불필요)
cargo run --release -p develop --features libraw -- \
    --synthetic 8660x5784 --max-width 1600 --bench 50

# UI 띄우기
cargo run --release -p studio --features libraw
```

**피처 두 갈래를 모두 확인해야 한다.** `--features libraw` 없이도 워크스페이스가
빌드되어야 하며, 실제로 이 규칙을 어긴 커밋을 CI가 잡은 적이 있다.

Windows에서 백엔드를 고르려면 `$env:WGPU_BACKEND = "dx12"`. 자세한 사항은
[run-studio.md](guides/run-studio.md).

---

## 7. 함정 모음 — 다시 밟지 않기 위해

이 프로젝트에서 실제로 시간을 잡아먹은 **조용한 실패**들이다. 공통점은 오류가 나지
않고 잘못된 결과가 나온다는 것이다.

| 함정 | 증상 | 원인과 교훈 |
|---|---|---|
| `WGPU_BACKEND`이 무시된다 | 백엔드를 바꿔도 같은 것이 잡힌다 | wgpu를 `default-features = false`로 쓰면 `std`가 꺼지고, 그러면 환경 변수 조회가 통째로 no-op이 된다. **경고조차 없다** |
| LibRaw가 매번 재컴파일 | 빌드마다 42초 | `cargo:rerun-if-changed`를 **없는 경로**에 걸면 "항상 다시"가 된다. 존재하는 가장 가까운 조상으로 걸어야 한다 |
| 파일이 없는데 "읽을 수 없습니다" | 디코더 결함으로 오해 | 부재와 읽기 실패는 사용자가 취할 행동이 다르다. `DecodeError::NotFound`로 분리했다 |
| 중립 레벨이 출력을 바꾼다 | 코퍼스 12장 전부 바이트가 달라짐 | 색역 밖 색의 휘도가 0 이하라 검정으로 잘렸다. 중립일 때 **정확히 조기 반환**해야 한다 |
| HSL이 아무 일도 안 한다 | 슬라이더가 무반응 | 파라미터 리터럴에 `spec.hsl()`이 아니라 `[[0.0;3];6]`이 하드코딩되어 있었다 |
| 셰이더 파라미터가 어긋난다 | 값이 엉뚱한 필드로 들어감 | `#[repr(C)]`와 WGSL 유니폼의 16바이트 배열 정렬이 다르다. 배열은 구조체 끝으로 보내고 패딩을 명시한다 |
| PowerShell이 한글에서 구문 오류 | `.ps1` 파싱 실패 | PowerShell 5.1은 BOM 없는 `.ps1`을 ANSI로 읽는다. **UTF-8 BOM 필수** |
| `git checkout <경로>`로 작업 손실 | 미커밋 변경이 사라짐 | 이 프로젝트에서 두 번 발생했다. 실험 전에 커밋한다 |
| `pkill -f "..."`가 자기 셸을 죽인다 | 종료 코드 144 | 패턴이 자기 명령줄과도 맞는다. `pkill -x <이름>`을 쓴다 |

측정 방법에 대한 교훈도 하나 있다. **합성 데이터로 성능을 재려면 분기 발산까지
닮아야 한다.** 규칙적인 무늬만으로 만든 프레임은 실제 파일보다 17% 빨랐다
([phase0-benchmark §10](validation/phase0-benchmark.md)).

---

## 8. 이 프로젝트가 일하는 방식

2026-09-06부터 [작업 시간·검증 범위](guides/development-timing.md)를 적용한다.
시간은 state에 기록하며 문서·주석 변경의 로컬 코드 테스트는 생략한다.
작은 기능 수정은 관련 검사부터, 저장·GPU·동시성 등은 영향 범위에 맞춰 검증한다.
CI는 중단하고 현재 Linux 시스템에서 범위별로 검증한다 ([ADR-0025](adr/ADR-0025-CI-중단과-로컬-Linux-검증.md)).
[첫 시간 조사](validation/development-timing.md)의 10분 56초는 과거 CI 한 표본이다.
순수 모델 추론 비율은 미측정이다. [ADR-0020](adr/ADR-0020-개발-시간-기록과-검증-범위.md).

문서에 반복해서 나타나는 규칙을 명시해 둔다.

1. **먼저 재고, 측정이 계획과 어긋나면 계획을 고친다.** 실제로 로드맵 항목 셋이
   측정 때문에 의미가 바뀌었다 — B2의 합성 중성 실험은 렌더링 범위 문제였고, B3는
   HSL 이전 휘도 전용 단계에서 항등이었으며, C4의 절반은 베이어에서 원리적으로 불가능하다.
2. **부정적 결과를 보존한다.** 실패한 시도는 이유와 함께 남긴다. 남기지 않으면
   누군가 같은 것을 다시 시도한다. → [research-agenda.md](research/research-agenda.md)
3. **기준값을 추측하지 않는다.** 검증할 수 없는 숫자로 재면 하네스가 무의미해진다.
4. **위험한 것을 먼저 한다.** 배선보다 셰이더 수학을 먼저 맞춘다.
5. **코퍼스 바이트 비교가 최종 회귀 방어선이다.** 단위 테스트가 놓친 결함 둘을
   이것이 잡았다.
