# 원본 준비·출력 응답성·재시도·혼합 작업 검증

2026-09-12 Linux 개발 결과. 로드맵38~40. Windows/NTFS/Dx12 실기는
[오너48](../OWNER-ACTIONS.md#48-로드맵-3840-windows-혼합-편집출력)에서 별도 추적한다.

## 구현과 계약

- 원본 SHA-256은64KiB 청크마다 취소를 확인하며 전체 내용 판독을 유지한다. 취소는
  정상 캐시를 보존하고 오류와 구분한다. 작업자/UI의 세대 대조로 늦은 원본을 차단한다.
- 캐시에는 촬영 메타데이터만 추가한다. 재방문에도 카탈로그 최신 편집과 원본 내용을 확인한다.
- RAW unpack 전 치수/채널/pitch의384MiB 센서 예산을 검사하고 실제 복사 크기도 확인한다.
  LibRaw 자체 메모리 검사512MiB는 모든 임시 할당·전체 RSS의 보장이 아니다.
- DB writer와 별도 출력 작업자는 요청 당시 명세를 사용하고 파일 내용/stamp를 현상 전후 확인한다.
  출력 중 저장/사진/목록을 처리하며 정상 종료는 취소·join을 완료한 뒤 응답한다.
- 마지막100행 결과와 실패/취소 재검토를 제공한다. 바뀐 보정은 직접 선택하고 동명/오프라인/
  변경 원본은 제외한다. 접수 시 revision을 재확인하고 실행 중 중복 제출은 취소를 해제하지 않는다.
- 출력 GPU는 세션 동안 재사용한다. 각 파일의 센서/픽셀은 처리 수명에만 남으며
  고정 진단 슬롯에 단계 CPU 시간·실제 GPU·상태 합계·활성 슬롯을 기록한다.

[ADR-0067](../adr/ADR-0067-원본-취소와-출력-작업자-분리.md),
[ADR-0068](../adr/ADR-0068-출력-결과와-현재-정본-재시도-검토.md),
[ADR-0069](../adr/ADR-0069-혼합-작업-진단과-세션-출력-GPU-수명.md).

## 자동 검사

| 범위 | 결과 | 경과 |
|---|---|---|
| 최종 전체 기본 구성 |602개 통과 |21.30초(빌드+테스트) |
| 최종 전체 LibRaw·실제 Vulkan |672개 통과, Studio286 포함 |67.09초(빌드+테스트) |
| 후속 열기 준비 중 종료 회귀 |기본/LibRaw 각각1개 통과 |3.18/3.16초(빌드+테스트), 각 하네스0.06초 |
| 결과/재시도 집중 회귀 |7개 통과,100행·세 배율 포인터/Tab·Enter 포함 |하네스0.10초 |
| 두 구성 clippy / fmt |통과 |최종 LibRaw0.28/기본3.31초 |
| core wasm32 |통과 |0.12초 |
| release 검사 실행 파일/앱 빌드 |통과 |84.85/39.38초 |
| 실제 RAW 코퍼스 |지원13종·기존 Nikon HE 거부,48개 출력 |50.62초, 최대RSS1227496KiB |
| 합성60MP |렌즈 유/무·TIFF 원본/1600, 노이즈/선명화 결합 |14.25초, 최대RSS1109004KiB |
| 실제 egui/Vulkan 화면 |결과/재시도 각4크기·배율, 총8장 |release 각2.30/2.32초, 문구 후속 debug 결과4장23.89초 |

RAW 코퍼스는 모든 파일의 직접 명세·DB 재개·XMP·다른 카탈로그 재현 명세를 대조한다.
GPU/인코딩 네 경로의 바이트 대조는 DJI에 집중하고 나머지는 각 형식1회다.
원본과 테스트 복사본 SHA-256이 보존됐다.60MP는 합성 센서이며 디스크 RAW 디코딩 표본이 아니다.
60MP TIFF 원본은 중립 렌즈6000×10000, 렌즈/구도 활성4420×7367이고 축소는960×1600이다.
전체 회귀 뒤 변경은 UI 결과의 PNG/JPEG/TIFF 이름·크기 문구와 종료 테스트 추가뿐이다.
관련 빌드/화면/종료 검사로 확인했으며 전체 회귀를 다시 반복하지 않았다.

## 실제 출력 중 명령 응답

Sony_A4_owner_sample.ARW, 원본 크기 PNG, Linux release, GTX1070/Vulkan,
NVIDIA535.309.01. OS 파일 캐시는 통제하지 않았다.

| 구현 | 페이지 명령 응답 | 출력 전체 |
|---|---|---|
| 기존 동기 출력 |5431.241ms |5442.639ms |
| 출력 작업자 분리 |3.605ms |5351.059ms |

같은1회씩의 작업자 경과다. 통계적인 속도 향상 비율·Windows 창 입력→표시 수치로
해석하지 않는다. 출력 수학/해상도를 낮춰 통과시키지 않았다.

## 60초 혼합 작업

최종 `mixed_edit_export_cancel_restart_probe`는 Sony/DJI 테스트 복사본을 왕복하며
출력 시작 직후 보정 저장과 다른 사진 열기를 요청한다. PNG/JPEG/TIFF를 순환하고
세 번째 큐마다 취소하며 중복 제출 거부·종료/DB 재개·원본 해시를 확인한다.
첫 출력은 Sony 원본 PNG, 이후 출력은 긴 변640이다.

-106회/60.432초, 성공71·취소35·파일 실패0. 모든 성공 결과의 실제 출력 GPU가
  GTX1070/Vulkan/Hardware임을 assertion으로 확인했다. 장치 초기화는1회였다.
- 저장 응답 p95는3.538ms다. 첫 원본 PNG의 저장 응답은 출력 완료 전에 도착했다.
- 정상 종료 뒤 두 사진의 최종 명세/revision과 RAW 해시가 일치했다.
- 매 완료/취소 시 실행0·출력 센서 슬롯0을 확인했다. 슬롯0은 재사용 GPU 디바이스 해제를 뜻하지 않는다.
- 최대 프로세스 RSS689884KiB. 워밍 뒤 같은 활성 사진끼리 비교하면 짝수10→104회
  317212→317388KiB(+176KiB), 홀수11→105회421648→421760KiB(+112KiB)였다.
  서로 다른 사진의 센서 크기 때문에 홀짝을 구분한다. 무기한 메모리 안정성 보장은 아니다.

첫40회 실험은27회부터 llvmpipe로 전환되어 성능 결과에서 제외했다. 원인/대안은
[연구 기록](../research/research-agenda.md)에 남겼다. 현재 세션 재사용은 최종106회에서
하드웨어 경로를 유지했으며 모든 드라이버의 반복 장애를 해결했다는 뜻은 아니다.

## LibRaw 자체 제한의 실제 확인

vendor LibRaw0.22.2에 실제 Sony RAW를 열고 `rawparams.max_raw_memory_mb=1`을
설정한 별도 C++ 하네스에서 unpack이 `LIBRAW_TOO_BIG(-100012)`를 반환했다.
제품의512MiB 설정과 같은 vendor 검사 경로를 낮은 예산으로 검증한 것이며,
512MiB 이상 실제 메모리를 할당하거나 프로세스 RSS 상한을 입증한 실험은 아니다.
재현 하네스/로그는 `target/task-timing/roadmap38-40/native-budget*`에 보존한다.

```cpp
#include <libraw/libraw.h>
// 실제 원본에서 vendor의 메모리 한도 거부를 확인한다.
int main(int argc, char **argv) {
    if (argc != 2) return 2;
    LibRaw raw;
    if (raw.open_file(argv[1]) != LIBRAW_SUCCESS) return 3;
    raw.imgdata.rawparams.max_raw_memory_mb = 1;
    return raw.unpack() == LIBRAW_TOO_BIG ? 0 : 1;
}
```

## Linux 재현

로그는 `target/task-timing/roadmap38-40/`에 보존한다. 기본/LibRaw 전체와 clippy는
[공통 명령](../STATUS.md#6-재현-방법)을 따른다. 성능 검사는 다른 GPU 작업과 겹치지 않게 실행한다.

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw mixed_edit_export_cancel_restart_probe -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw sharpen_corpus_replay -- --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw sharpen_60mp_probe -- --ignored --nocapture
```

화면 기록은 `PHOTO_UI_CAPTURE_DIR`에 **새 절대 경로**를 지정하고
`PHOTO_UI_CAPTURE_WORKSPACE=export-results` 또는 `export-retry`로 `capture_workspaces`를
명시 실행한다. 같은 이름을 보호하므로 기존 캡처 폴더로 재실행하면 충돌한다.

## 화면

합성100행 상태와 실제 DJI 현상 사진을 사용한 Linux egui/Vulkan 오프스크린 화면이다.
Windows 네이티브 창/배율 판정과 구분한다.8장 생성과 최소 화면 육안 확인을 마쳤다.

| 결과 | 재시도 검토 |
|---|---|
| [800×600/100%](../images/export-results/export-results-800x600-1.png) | [800×600/100%](../images/export-results/export-retry-800x600-1.png) |
| [800×600/150%](../images/export-results/export-results-800x600-1.5.png) | [800×600/150%](../images/export-results/export-retry-800x600-1.5.png) |
| [800×600/200%](../images/export-results/export-results-800x600-2.png) | [800×600/200%](../images/export-results/export-retry-800x600-2.png) |
| [1440×900](../images/export-results/export-results-1440x900-1.png) | [1440×900](../images/export-results/export-retry-1440x900-1.png) |

## 남는 범위

OS read/LibRaw 호출 자체의 강제 중단은 제공하지 않는다. 원본 준비와 썸네일 일부는
라이브러리 worker를 점유하므로41에서 독립 작업자로 옮긴다. 현재 논리 센서 상한은
라이브러리384MiB+출력384MiB이며, GPU 현상은 미리보기/출력 각각768MiB 범위다.
디코더 임시 버퍼·인코더·드라이버·전체 RSS/VRAM 예약과 혼동하지 않는다.
출력의 영구 이력/자동 재개·Windows 실제 표시/NTFS 오류 검증은 이번 개발 완료에 포함하지 않는다.
