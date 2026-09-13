# XMP 입력 준비·저장 응답·일괄 검토 검증

2026-09-13 · 로드맵47~50 · Linux 개발 검증. Windows 오너 결과는 별도다.
[결정 ADR75](../adr/ADR-0075-XMP-입력-준비와-정본-공개-경계.md),
[PowerShell 안내](../guides/xmp-scheduling.md).

## 구현 경계

- 자동 XMP는 DB 없는 준비 활성1, DB pending의 안정 ID 커서 순환이다. 경로 대기 큐를
  만들지 않는다. 1MiB 제한 읽기·병합 뒤 writer가 revision·명세·선별·경로·baseline·RAW
  stamp를 재검사한다. 새 저장이 대체한 결과는 파일 공개와 현재 오류 표시에서 제외한다.
- 파일 최종 재대조·임시 파일·백업·원자 교체·재파싱·DB 완료는 writer에 남는다.
  준비 분리는 느린 fsync/파일 공개 전체를 비동기로 만든 것이 아니다.
- 실패/충돌은 자동 반복하지 않는다. 최신 revision의 명시적 재시도만 pending으로 돌린다.
  정상 종료는 DB 커밋 뒤 준비를 회수·폐기하고 pending을 다음 재시작에서 처리한다.
  복원 경계도 회수하며 기존처럼 복원 직후 자동 sync는 시작하지 않는다.
- 일괄 정합·재구축 검토는 DB 스냅숏 후 단일 활성 검토 작업으로 읽기를 옮긴다.
  내부 읽기 작업자는 기존 최대4개다. 접수 시 취소 세대를 고정하고 완료 회수에서도
  재대조한다. 적용은 기존 revision/외부 원문 재검사를 유지한다. 모달 UI와 전체 검토
  스냅숏/결과 보관 방식은 유지하므로 5만 큰 XMP의 총 메모리 상한을 주장하지 않는다.
- XMP 진단은 고정 슬롯으로 활성·시작·완료·폐기·실패와 마지막 준비/공개 경과를 기록한다.
  새 미저장 편집 중 이전 XMP 완료가 와도 미저장 안내를 저장 완료로 바꾸지 않는다.

## 자동 검사

| 범위 | 결과 | 경과 |
|---|---|---:|
| 전체 기본 workspace | 650개 통과 | 20.58s |
| 전체 LibRaw/Vulkan workspace | 721개 통과 | 58.78s |
| 후속 기본 XMP | 18개 통과: 순환/큰 문서 격리·명시 재시도 포함 | 1.20s |
| 후속 기본 library | 52개 통과: 새 명령 취소 세대/종료 진단 포함 | 7.35s |
| 준비 작업자 | 차단 중 저장·페이지, stale 차단, 종료·재시작 2개 통과 | 3.79s(최초) |
| 일괄 검토 작업자 | 차단 중 DB 명령·취소, 복원 폐기/다음 실행 2개 통과 | 4.04s |
| session | 종료 DB·재시작 XMP와 stale 오류 포함31개 통과 | 3.95s |
| clippy | 기본/LibRaw 통과 | 3.43/3.85s |
| release 테스트 빌드 | e455d47 작업자·하네스 | 81.30s |

전체 검사 뒤 커서/오류 격리·종료 진단·추가 회귀를 관련 검사로 확인했다. 이후 UI의
미저장 안내 보강은 최종 session32개(4.47s)와 두 clippy(1.69/1.79s)로 확인했다.
core wasm32(0.12s)와 fmt도 통과했다. 전체 검사 수를 최신 전체
재실행 수로 부풀리지 않는다. 로그는 `target/task-timing/roadmap47-50/`에 있다.
첫 실패와 수정 이유는 [연구 기록](../research/research-agenda.md)에 보존했다.

## 실제 파일과 혼합 결과

Linux x86_64, LibRaw0.22.2, GTX1070/Vulkan Hardware, NVIDIA535.309.01.
코퍼스는 manifest13개와 Sony α7 IV 오너 표본1개로 **헤더/XMP 14개**다.
Nikon HE를 포함한 헤더 입력이며 센서 지원 범위를 확장하지 않는다.

14개 RAW 복사본의42회 저장·42회 페이지, 외부 비소유 원문·RAW SHA-256 보존,
최종 명세/선별과 재시작 synced를 확인했다(2.33s). 저장 응답 nearest-rank p95=16.013ms,
페이지 응답 p95=16.582ms다. 저장 handler p95=1.146ms, 저장 큐 대기 p95=14.824ms다.
마지막 XMP 준비0.233ms/공개4.239ms이며 **각 마지막1개 값**으로 p95가 아니다.
이 실행에서 자동 동기화42개가 모두 완료됐고 종료 전 폐기는0개였다. pending 재시작은
별도의 제어된 종료 회귀로도 검사한다. 파일 준비가 짧고 공개 비용이 남아 전후 가속을
주장하지 않는다. 전체 창 입력→표시·Windows 지연도 아니다.

별도60초 Sony/DJI 원본·이미지·출력·저장 혼합은56회/60.481s,출력 성공38/취소18,
최신 이미지 성공61/이전 revision 거절107이었다. 이미지 활성 관측 뒤 출력 접수54회,
이미지와 출력 두 Hardware GPU,최신 저장/원본 해시·재시작 정합성 검사가 통과했다.
저장 응답의 하네스 p95=3.275ms다. 하네스는 `(n-1)*95/100` 인덱스를 사용한다. 로그의 소수3자리56개 표본으로
계산한 nearest-rank p95는3.285ms다.
이 실행과 위 XMP 단독 코퍼스는 작업량·파일 공개 시점이 달라 직접 비교하지 않는다.

기존1만 sidecar 하네스는 실제 작은 XMP 파일의 정합 분류·적용을 확인했다.
seed17.971s,DB 스냅숏0.038s,파일 검토0.437s,적용2.572s,전체21.33s다.
이 하네스는 분류 함수의 규모 검사이고 실제 창의 대규모 검토 지연이나 메모리 상한은 아니다.

## 재현·생략 범위

```sh
cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
cargo test --release -p studio --features libraw --no-run
# 빌드 출력의 테스트 실행 파일 경로 사용
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan target/release/deps/studio-e02f756b79fb5664 xmp_corpus_commands_restart_probe --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan target/release/deps/studio-e02f756b79fb5664 mixed_edit_export_cancel_restart_probe --ignored --nocapture
```

GPU 계산/출력 형식과 화면 배치를 바꾸지 않아 기존60MP 픽셀·전체13종48출력·동일 화면
캡처를 반복하지 않았다. 전체 GPU 회귀와 실제 혼합 출력을 사용했다. 5만 폴더 등록의
입력/DB chunk는 변경하지 않아 기존 검증과 새 전체 library 회귀를 사용했다.
CI 및 대체 러너는 실행하지 않았다. Windows NTFS/Dx12·입력 반응은 [오너52](../OWNER-ACTIONS.md#52-로드맵4750-windows-xmp-저장일괄-검토재개) 대기다.

1만 재구축은 seed17.872s,DB 스냅숏0.050s,파일 검토0.722s,적용38.732s,전체57.77s로
통과했다. 이 측정은 e455d47의 기존 분류/적용 하네스이며 최종 UI 문구 보강과 재구축
중복 사전 동명 검사1회 제거 전이다. 제거 후에도 최종 공개 직전 동명 검사는 유지하며
관련 저장/재구축 회귀를 확인한다. 이 작은 중복 제거의 가속 수치를 따로 주장하지 않는다.

최종 중복 사전 검사 제거 후 기본 XMP18개0.70s·재구축6개2.70s와 두 clippy1.79/1.66s가
통과했다. 최종 공개 검사를 삭제하지 않았으며 전체/성능 검사를 불필요하게 반복하지 않았다.

제품 release 빌드43.10s와 버전 표시를 확인했다:
`studio 0.0.0 (a8697ae35f22; linux-x86_64; libraw=true)`.
최종 문서 갱신은 이후 커밋이며 제품 코드는 이 버전과 같다.
