# 108~116 잔여 개발의 후속 검증

2026-09-20 Linux / `followup/roadmap-108-116`. Windows·출시 성공과 구분한다.
시작 체크포인트 `7d96c2e`, 첫 수명 예약 `2c9ee55`는 원격에 보존했다.

## 구현 경계

- 109: 센서 Weak/프리뷰 타깃/비교 출력/디테일 캐시/반환 출력의 상주1GiB 비차단 예약.
  디코딩/렌더/인코딩 임시1GiB FIFO를 분리했다. 반환 픽셀은 인코딩 실패에도 예약을 유지한다.
- 111/112: 색 곡선/그레이딩·마스크의 일괄 변경 표시. 마스크 기본 제외/명시 전체 교체,
  원본 정규화 좌표, 사용자 정의/이동v3와 작업 공간v9, 강도0/부분/100·이력 출처/재검토.
- 115: 검증된 패키지→불변 사본 재검사→독립 개발 설치EXE/receipt 빌더. 실제 NSIS 컴파일은
  fixture payload로 검증했다. Windows 앱 실행을 검증한 것이 아니다.
- 116: 현재 의존성 캐시의 제한 기준선. 새 범용 DAG/Tauri 구현·채택은 아니다.

[예약 ADR0105](../adr/ADR-0105-센서와-프리뷰-수명-예약.md),
[복사 ADR0106](../adr/ADR-0106-정규화-마스크-명시-복사와-사전-설정.md),
[설치 ADR0107](../adr/ADR-0107-개발-채널-독립-설치-빌더.md),
[구조 ADR0108](../adr/ADR-0108-의존성-캐시-유지와-구조-전환-조건.md).

## 자동 검사

원시 로그는 `target/task-timing/roadmap-108-116/`에 보관한다. 통과 후 코드 변경 없는 전체
검사는 반복하지 않았다. 기본·LibRaw의 작업 공간 미래 버전 fixture는9→10으로 수정했다.
새9 버전이 유효해진 계약 변경이 원인이며 손상 입력을 허용한 결함이 아니었다.

| 범위 | 결과 | 근거 |
|---|---|---|
| 첫 수명 예약 기본 studio |463 통과 + 상주3개 직접 검사|studio-resident.log / resident-tests.log|
| 첫 수명 예약 workspace LibRaw |906 통과|resident-libraw.log|
| 후속 workspace 기본 |373 통과, studio465 통과/1 실패 →최종studio466 통과|masks-workspace.log / studio-final-basic.log|
| 후속 workspace LibRaw |421 통과, studio487 통과/1 실패 →관련1개 수정 후 통과|masks-libraw.log / workspace-version-fix.log|
| 통합 검증 범위 합계 |기본839 / LibRaw909, 실패 수정 재검증 포함|단일 새 전체 실행 수치가 아닌 위 범위 합계|
| 기본/LibRaw clippy |두 구성 통과|final-clippy-basic.log / final-clippy-libraw.log|
| GPU 측정 코드 clippy |통과|gpu-probe-clippy.log|
| core wasm32 |통과|core-wasm.log|
| Python 전용 도구 |37 통과, 설치 marker 추가 후 관련4개 재검증 통과|python-final.log / installer-final.log|

CI/다른 runner는 사용하지 않았다. NSIS는 Ubuntu 공식 저장소의 `3.09-4ubuntu1` deb를
다운로드하고 target 아래에만 풀었다. 시스템 패키지 설치/sudo는 하지 않았다.

## 실제 RAW·대형 출력

GTX1070/Vulkan/driver535.309.01. `color_masks_output_probe` release 검사에서 Sony14.24MP,
DJI19.96MP와 합성60MP에4×16선분·색 곡선/그레이딩을 적용했다. XMP 재현 명세와 실제
PNG/JPEG/TIFF 출력이 일치했다. 출력 함수가 반환한 두 RGBA 결과를 동시에 보관한 뒤
TIFF를 만드는 경로도 완료했다. 검사8.47s, 빌드 포함116.04s (`output-probe.log`).

`source_roundtrip_probe`에서 Sony/DJI218왕복·합성60MP2회 픽셀 해시 일치를 확인했다.
공유 상주 피크707,770,400B, 거절0, 관측 RSS 피크502,156KiB. 실제 총VRAM 측정이 아니다.
이 실행은 다른 로컬 빌드/GPU 검사와 경합했으므로 속도 개선률/단독 성능 판정에는 쓰지 않는다.
60초 반복의 누수/회계·픽셀 보존 범위다. `source-roundtrip.log`, `source-summary.json`.

116 최초 측정도 경합했고 출력 카운터 표기를 수정했다. 다른 GPU 작업 종료 뒤 한 번
재실행한 독립 기준선은 재계산 p50/p95 2.854/2.950ms, 재사용0.201/0.497ms다.
25회 중 선행3단계는 각1회, 최종 단계25회이며 매회 픽셀 동일. 합성769×513이므로
실제60MP 최초 열기, Windows 입력→표시, R4 전체 통과로 확대하지 않는다.

## 실패·제한과 재개 입력

| 로드맵 | 남은 개발/판정 | 재개 조건 |
|---|---|---|
|108|실제 밝기 결함 수정·E2c|실패 RAW/JPEG/보정값과 공식 차트 기준·촬영 대응|
|109|UI/JPEG/DB/드라이버 포함 전체 회계·부분 디코딩·Windows 확대 판정|경로별 실제 할당 수명/형식 계약과 실제 장치·60MP·5만 RAW|
|110|Windows 영속 이력·충돌/복구 실기|오너73|
|111|실제 품질·새 작업 색공간 채택/Windows|108 차트/독립 사진·오너74|
|112|임의 래스터/AI 경계 표현·Windows/전체 자원|114 모델 출력/수동 수정 계약·오너74|
|113|자동 렌즈·지원 확대·대체 디코더 통합·내장GPU|렌즈/차트·HE/손실DNG 표본과 검증된 모델/장치|
|114|모델·추론·제안 UI·래스터 저장/복구|정답/수정시간 평가자료, 모델/표현/예산·재배포 계약|
|115|실제 설치/제거·자동 업데이트 UI·앱+DB 복귀·서명 키 교체/폐기|104 W6·오너70 제품/배포 정책과 실제 후보|
|116|범용 DAG/Tauri 신규 시제품과 조건부 이행|현 구조로 해소되지 않는 재현 병목/Windows UI 기준선|

마스크 자동 추적, AI 경계의16선분 강제 근사, 렌즈 계수의 무검증 전사, DB 호환을 무시한
자동 구버전 실행은 구현하지 않았다. 미구현과 자료 대기를 외부 판정만 남은 것으로 축소하지 않는다.
