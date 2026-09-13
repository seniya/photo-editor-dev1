# 일괄 XMP 사진별 적용·명령 응답 검증

2026-09-13 Linux 개발 검증. 로드맵56~60 A~J 개발·Linux 검증을 완료했다.
Windows/Dx12/NTFS·실제 창 입력은 [오너 안내](../guides/xmp-application.md)와
OWNER-ACTIONS54에서 별도 추적한다. 구현 경계 `eaccef7` 이후 통합 하네스를 보강했다.

## 구현 계약

재구축 읽기/병합은 DB 없는 준비 한 슬롯에서 수행한다. writer는 준비 뒤 최신 DB
revision/명세/선별/baseline/동기화 상태·RAW stamp·현재 XMP를 다시 확인해 파일을
공개하고 재파싱/DB 완료를 기록한다. 최종 read/fsync/rename/reparse 비용은 남는다.

정합 UI는 사진별 DB 원자 선택 뒤 외부 선택을 완료하거나 카탈로그 선택의 XMP를
준비/공개한다. 기존 Catalog의 전체 묶음 원자 API와 테스트 참조는 유지한다.
한 사진 실패는 후속 사진을 막지 않는다. 취소는 이미 완료한 사진과 DB 선택을 롤백하지
않고 미시작 사진을 보존한다. DB 선택 뒤 미공개 XMP는 pending으로 재시작 복구할 수 있다.
취소 완료 직후에는 같은 작업의 자동 동기화를 재개하지 않는다. 이후 명시 저장/재시작은
pending 순회를 다시 켤 수 있다.

자동 동기화 준비는 명시 적용 시작에서 회수하고 적용 중 양보한다. 단일 적용 작업과
단일 준비 스레드만 활성화한다. 준비 입력은 한 사진이며 전체 검토/결과는 기존처럼
사진 수와 원문 크기에 비례한다. 전체 프로세스 메모리 상한을 보장하지 않는다.

## 자동 검사

| 범위 | 결과 | 명령 경과 |
|---|---|---:|
| workspace 기본 | 670개 통과 | 20.99s |
| workspace LibRaw/Vulkan | 740개 통과 | 59.27s |
| 별도 catalog 저장/복구 | 85개 통과 | 2.54s |
| 후속 XMP 관련 | 36개 통과·명시 실행4개 제외 | 5.13s |
| release 하네스 빌드 | 통과 | 84.85s |
| 두 clippy·fmt·core wasm | 통과 | clippy3.81/4.08s,wasm0.09s |
| 실제 RAW13개 | 재구축13/정합13·값/원본 일치 | 2.14s |
| 1만 재구축+정합 | 각1만 성공 | 93.20s |
| XMP 포함60초 혼합 | 56회·XMP1792개 성공 | 60.89s |
| 최종12화면 | 생성·대표 화면 직접 확인 | 빌드+실행30.02s/하네스19.85s |

전체 검사는 후속 종료/복원·진행 클릭 검사 보강 전이며 후속36개로 보완했다.
전체 테스트 수를 최종 전체 재실행 수로 부풀리지 않는다. 로그는
`target/task-timing/roadmap56-60/`에 있다. CI/대체 러너는 실행하지 않았다.

준비 차단 중 저장/페이지 완료와 늦은 revision 거절, 외부 변경 보존/실패 격리,
카탈로그/외부 선택의 사진별 성공, 취소 후 pending/미시작 revision·재시작,
준비 패닉/중복 요청/reset, 실제 writer의 명령 진행/취소 세대/종료/복원을 검사했다.
100/150/200% 배율에서 진행 숫자가 달라도 취소 버튼 위치와 실제 egui 클릭이 유지된다.

## 1만 파일

같은 Linux 시스템의 임시 폴더100개에100개씩 작은 DNG 이름 파일을 등록한 조건이다.
RAW 디코딩/현상은 수행하지 않는다. 이전 코드 기본release 동기 기준선 적용38.157초,
새 LibRaw release 사진별 재구축40.399초다. 새 측정은 중간100회 DB 페이지 조회를 포함한다.
**전체 소요 시간을 단축했다고 판정하지 않는다.** 피처 구성과 중간 조회/진행 처리가 달라
엄밀히 통제한 전후 성능 비교가 아니다. 개선 계약은 준비 중·사진 사이의 writer 진행 기회다.

재구축1만 개가 성공했고 파일 전수 파싱과 DB 명세·선별·revision을 대조했다.
중간 페이지100회 p95(95번째 표본)5.087ms·최대5.334ms다. 이는 하네스가 같은 writer
객체에서 호출한 DB 조회 구간이며 실제 UI 요청 왕복이나 Windows 입력→표시 지연이 아니다.
실제 worker 채널에서 저장·목록이 전체24사진 완료 전에 응답하는 별도 회귀가 통과했다.

같은1만 파일을 이어 카탈로그 선택 정합으로 처리한 적용 구간은32.832초이며1만 개가
모두 성공했다. 전체 하네스는93.20초다. 첫 재구축 뒤 전수 파싱·revision 대조를 수행하고
정합 뒤에는 각 사진의 writer 공개 재파싱과 실제 완료 집계를 확인한다.

## 실제 RAW

지원 manifest12파일(Nikon HE 제외)+오너 Sony α7 IV 총13개 복사본에서 재구축13개와
카탈로그/외부 선택 혼합 정합13개가 성공했다(2.14초). 파일 파싱과 DB 명세/선별·재시작
동기화 상태 및 RAW SHA256이 일치했다. 이 하네스는 RAW 디코딩/색 정확도 검사가 아니다.
전체 LibRaw 회귀에는 실제 RAW 재구축 뒤 GPU 픽셀 재현 검사가 포함된다.

## 혼합과 화면

Sony/DJI 원본·출력·이미지·히스토그램·저장과 매회32개 작은 DNG 이름 파일의 XMP
재구축을60초 동안56회 실행했다. XMP1792개가 성공했고 출력38성공/18취소,
히스토그램56성공(출력 완료 전38),이미지61성공/오래된 결과107폐기를 확인했다.
최종 DB 저장값·재시작과 실제 RAW SHA256도 일치했다. XMP 혼합용32파일은 작은
합성 입력이며 RAW 디코딩을 수행한 Sony/DJI와 구분한다. GPU는 GTX1070/Vulkan
Hardware·NVIDIA535.309.01이다. 명시 XMP가 끝난 뒤 자동 동기화56건도 완료했다.

저장 응답56회에서 하네스 하위 인덱스p95는6.131ms,반올림 로그의 nearest-rank는
6.429ms·최대7.115ms다. 이전 분석 혼합과는 XMP 부하가 달라 전후 성능 비교로
사용하지 않는다. RSS 표본614164~884140KiB는 전체 피크/누수 부재 증명이 아니다.

재구축/정합 각각 진행·부분 결과를800×600@1,1280×800@1.5,800×600@2로12개
생성했다. 실제 egui 위젯을 합성 배경에 그린 Linux 오프스크린 검사다. 대표 최소 창과
200% 부분 결과에서 취소/재검토/닫기를 직접 확인했다. Windows 창 검증은 별도다.
초기 화면의 재검토 문구가 취소도 포함하면서 실패만 표시해 두 창 모두
‘실패·취소만’으로 수정했다. 이후 관련36개2.95s·최종 화면·fmt를 재검사했다.
최초 기본 피처 캡처 요청은 LibRaw 전용 모듈이라0개 실행(0.21s)했으며 성공 근거에서
제외했다. LibRaw로 명시 실행한 최종12화면만 인계했다. 문자열 수정 뒤 전체/GPU
코퍼스·성능·두 clippy는 영향이 없어 반복하지 않았다.

![재구축 진행](../images/xmp-application/xmp-rebuild-pending-800x600-1.png)
![정합 부분 결과](../images/xmp-application/xmp-reconcile-result-800x600-2.png)

RAW/GPU 수학·출력 형식·대형 폴더 입력은 바꾸지 않아60MP 픽셀 전수·별도13종 전체
출력·5만 파일 입력은 반복하지 않았다. 전체LibRaw 회귀·실파일 XMP·혼합 GPU 출력으로
영향 범위를 검증했다. Windows 오너54는 미검증이다.

## 진단·한계

`xmp_apply`는 활성/준비 상한1, 선택/처리/성공/실패/취소, 회수 횟수와 마지막 준비/공개
경과를 경로 없이 고정 슬롯에 남긴다. 마지막 공개 경과는 정합 DB 선택 또는 최종 파일
공개 writer 단계이며 누적 시간/입력 지연이 아니다. 단일 OS 호출은 강제로 취소하지 않는다.
검토/적용 모달은 유지하며 비모달 배경 편집은 [61](../roadmaps/roadmap_61.md)의 계획이다.


제품 `cargo build --release -p studio --features libraw`는40.92초에 통과했다.
`studio 0.0.0 (5834e611375a; linux-x86_64; libraw=true)` 버전을 확인했다.
이후 저장 계약/기존 Windows 안내/인계 문서만 변경해 코드 검사·빌드를 반복하지 않았다.

Linux 개발 재현 명령은 다음과 같다. 오너의 Windows 실행은 별도 안내를 따른다.

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw ten_thousand_incremental_xmp_probe -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw actual_raw_incremental_xmp_probe -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw mixed_edit_export_cancel_restart_probe -- --ignored --nocapture
```

화면은 새 빈 폴더의 절대 경로를 `PHOTO_UI_CAPTURE_DIR`에 지정하고 같은 LibRaw 구성의
`capture_incremental_xmp -- --ignored --nocapture`로 기록한다. 기본 피처에는 이 모듈이 없다.
