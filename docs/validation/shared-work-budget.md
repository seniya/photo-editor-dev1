# 공유 임시 작업 예산과 Linux 기준선 — 로드맵109

2026-09-20. [ADR0100](../adr/ADR-0100-공유-임시-작업-예산과-실측-경계.md).
프로세스 공유1GiB 임시 예약·FIFO·취소·RAII 반납을 source cache 디코드/이미지 센서 폴백/
JPEG·PNG·TIFF 현상에 연결했다. 디코딩은768MiB, 현상은 기존 출력 추정량을 예약한다.
source decode_ms에서 예약 대기 시간을 분리하고 공유 진단에 wait_ms/현재·피크 예약을 기록한다.

## 현재 계측/소유 범위

| 경로 | 기존 계측/한도 | 이번 연결 |
|---|---|---|
| 원본 캐시 | 해시/디코드 시간, 고유 센서/외부 Arc,192MiB 캐시/384MiB 센서 | 디코딩 전 공유 예약·대기 취소 |
| 이미지 worker | 읽기/현상/캐시 쓰기/센서 관측 | 센서 폴백 예약·요청 세대 취소 |
| 출력 | 직렬 큐/단계 시간·8-bit768MiB/TIFF1GiB 개별 추정 | 현상 임시량을 공유 예약 |
| UI/후보 GPU·디테일 캐시 | 타깃/캐시별 논리 추정·기존 상한 | 기존 계약 유지, 통합 수명 예약 미완료 |
| 반환 센서/픽셀·JPEG·드라이버 | 기존 개별 한도/관측 | 공유 임시 예약 수명 밖 |
| 분석 | 기존 센서 공유/최신 요청·상한 | 원본 준비 예약 경유, 분석 자체 상주량 통합 미완료 |

단위 검사: `work_budget`2개(실패/패닉 반납·대기 취소/후속 진행), `source_cache::tests`9개 통과.
기본/LibRaw·실제 GPU 통합 결과는 [110 근거](persistent-history.md)에 연결한다.

## 실제 Sony/DJI 왕복 및 합성60MP

Linux / NVIDIA GTX1070 / Vulkan / driver535.309.01 / release / 목표 폭1000px,
노이즈 감소 `[0.4,0.3,0.6]`. 기존 `source_cache::source_roundtrip_probe` 실행.
첫 센서 캐시 miss와 이후 hit를 분리했다. OS 파일 캐시는 통제하지 않아 cold disk라고 부르지 않는다.
UI 입력→표시 지연·임베디드 프리뷰 첫 표시 측정이 아니다.

| 표본 | 반복 | 첫 load/prepare/develop ms | warm load p50/p95 ms | warm prepare p50/p95 ms | warm develop p50/p95 ms |
|---|---:|---|---|---|---|
| Sony A4 오너 기존 표본 |188|383.067 /11.155 /70.566|14.187 /14.393|10.231 /11.146|45.806 /47.320|
| DJI FC6310 DNG |188|133.014 /4.237 /197.236|21.234 /21.555|4.222 /4.734|171.570 /173.922|

warm 통계는 각 첫 회를 뺀187개, nearest-rank 백분위수다. 총376왕복과60MP 합성2회에서
사진별 GPU 픽셀 SHA 일치를 확인했다. 합성60MP 준비11.704/11.355ms, 현상178.096/175.842ms.
이는 디스크의 실제60MP RAW 최초 열기 <1.5s 판정이 아니다.

프로세스 최대 RSS557,880KiB(약544.8MiB), Sony/DJI 타깃 논리 상주520,800,416 /
441,497,856bytes, 공유 임시 예약 피크805,306,368bytes, 마지막 사용0, 대기0ms.
타깃 바이트는 실제 총 VRAM 피크가 아니다. 60.96초 측정이므로30분 안정성 판정을 대신하지 않는다.
이 NR 조건의 현상 p95는16ms를 넘는다. 다른 조건의 기존 R4/중립 기준선을 덮어쓰거나
이번 변경의 속도 개선률을 만들지 않는다. 같은 입력/설정의 픽셀 보존만 확인했다.

측정 실행 파일은 110 작업 트리에서 release 빌드한 검사 바이너리다(빌드112.28s).
원시 로그: `target/task-timing/roadmap-108-110/source-roundtrip.log`, 요약 `source-summary.json`.
명령은 `cargo test --release -p studio --features libraw source_cache::source_roundtrip_probe -- --exact --ignored --nocapture`로 재현한다.
이번 실행은 이미 빌드한 해당 테스트 바이너리를 직접 실행해 빌드와 측정을 분리했다.

## 남은 범위

109C 전체 상주 예산은 미완료다. `OpenPhoto/DevelopTargets`·후보 GPU·디테일 캐시와
반환 `RawFrame/Pixels/LinearPixels`의 실제 소유 수명을 공유 예약에 합치는 작업이 남았다.
포인터/Arc 공유를 중복 계산하지 않고, UI에서 자원 대기로 멈추지 않는 축소/거부 계약과
출력 결과가 인코더로 이동한 뒤의 예약 유지까지 검증해야 한다.

109D LibRaw는 전체 센서 반환 계약이다. 부분 디코딩 구현/화질 동일 성능 개선으로 기록하지 않는다.
109B/E/F/G Windows 입력·실제60MP·5만 RAW/NTFS·내장 GPU는 오너72 실측 대기다.
현재 결과는 지원 확대나 전체109 완료가 아니다.

## 2026-09-20 후속 수명 예약

센서의 프로세스 공유 Weak 회계와 프리뷰/스냅숏/디테일 캐시의 수명 예약을 추가했다.
출력 디코딩의 예약 누락과 반환 버퍼의 인코딩 전 예약 해제를 보완했다.
[ADR0105](../adr/ADR-0105-센서와-프리뷰-수명-예약.md). 상주1GiB 비차단 + 임시1GiB FIFO이며
전체 RSS 상한은 아니다. UI 썸네일·JPEG·DB/이력·드라이버 메모리는 회계 밖이다.
Linux 기본 studio463개/별도 상주3개, LibRaw workspace906개, studio LibRaw clippy 통과.
LibRaw 명령205.14s·studio harness163.96s, 로그 `target/task-timing/roadmap-108-116/`의
`resident-libraw.log`, `resident-clippy.log`에 있다. 부분 디코딩/Windows·확대 표본은 잔여다.

반환 출력의 예약은 후속 통합에서 상주 예산으로 분리했으며 인코딩은 별도 임시 예약이다.
[최종 소유권·실제 표본 검증](roadmap-108-116-followup.md)을 따른다.

## 2026-09-23 로드맵117 A4 후속

상주 원장을 sensor/gpu/export/ui_texture로 나눠 보고하고 라이브러리 썸네일·프리뷰 텍스처를
ui_texture로 예약한다. 임베디드 JPEG 해독은 임시 예산에 넣고, 64MiB 이하 요청은 128MiB 차선에서
센서 해독을 앞지른다. 진단 저장은 RSS(Linux)·wgpu 할당기·원장 밖 값을 함께 적는다.
DB 페이지 캐시·드라이버·할당기 메모리는 입장 제한이 아니라 관측 대상이다. 전체 RSS 상한 보장과
Windows 관측, 형식별 부분 디코딩은 여전히 잔여다.
[ADR-0112](../adr/ADR-0112-종류별-상주-원장과-프로세스-메모리-관측.md),
[검증](roadmap-117-dev-residuals.md#a4-자원-회계).
