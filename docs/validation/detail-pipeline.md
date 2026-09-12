# 디테일 단계 분리 — 검증 근거

2026-09-12 · [로드맵 32](../roadmaps/roadmap_32.md) · [ADR-0060](../adr/ADR-0060-디테일-필터-단계-분리와-제한-캐시.md)

## 환경과 범위

Linux / NVIDIA GeForce GTX 1070 / Vulkan Hardware / max_texture 8192 / max_buffer 256MB.
실제 GPU 검사는 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan`으로 건너뜀을 막았다.
첫 구현 체크포인트 aaabc6e 이후 캐시·가시 영역·출력 예산을 수정한 최종 코드 4a3c81a다.
Windows RTX 5080/Dx12와 실제 입력부터 창 표시까지 지연은 미판정이다. CI는 실행하지 않았다.
로그는 로컬 `target/task-timing/roadmap32/`에 있으며 아래 수치와 판정을 저장소에 보존한다.

## 계산과 수명

- 원본 선형 RGBA32Float → 노이즈 → 선명화/렌즈 → 톤·출력. 원본 작업 영역은 1024² 이하로
  분할하며 필터 경계와 센서 halo를 포함한다. 이전 셰이더는 테스트용으로 동결했다.
- 독립 CPU 선명화/경계, 동결 GPU RGBA8(최대 1 LSB)/선형 f32(절대 2e-5) 기준 통과.
  중립, 결합, 렌즈 바깥 검정 마스크, 다중 chunk와 취소 후 재시작을 검사했다.
- LibRaw 실제 13종 각각 중앙·네 모서리 40×40 표본의 선형 출력 최대 차이는 **0**이다.
  WB/노출/렌즈/노이즈/반경 3 선명화 결합을 사용했다. 전체 사진의 모든 픽셀 비교나
  고ISO 미학적 품질 보장은 아니다. Nikon HE는 기존 미지원 거부를 확인했다.
- 톤 변경은 준비 결과, 선명화 변경은 노이즈 결과, 노이즈 변경은 선형 결과를 재사용한다.
  WB/렌즈/메타데이터/사진·타깃 교체의 무효화와 캐시 퇴출·디스패치 횟수를 검사했다.
- 캐시 최대 384MiB, 프리뷰 센서/출력/교체 합계 512MiB. 전체 원본 float 상주를 피한다.
  출력은 CPU 전체 버퍼 할당 전에 실제 타일 임시량을 계산하고 타일 최대 192MiB,
  JPEG/PNG 총 768MiB·TIFF 총 1GiB 예산을 유지한다. 이는 논리 자원 예산이며 드라이버의
  물리 VRAM 사용량 측정이 아니다. 장치 상실 실기 유발은 수행하지 않았다.
- 100%는 화면 역변환·EXIF/자르기/수평/DPI를 반영한 가시 영역을 512px 격자로 준비한다.
  팬·맞춤 복귀, 가시 타일 픽셀 대조, 취소 후 후속 렌더 통과. 비동기 GPU worker 전환은 미구현이다.

## 자동 검증

| 검사 | 최종 결과 | 로그 |
|---|---|---|
| 기본 구성 | 합산 561 pass, studio 9 ignored | workspace-default + studio-default-final |
| 전체 LibRaw workspace | 633 pass / 24 ignored, 128.64초(빌드 포함) | workspace-libraw-final |
| 기존 GPU 통합 | 53 pass / 6.38초 | gpu-final |
| 단계/캐시/분할/취소 | 3 pass / 1.98초 | detail-final |
| 가시 영역/취소 | 3 pass / 1.88초 | viewport-tests |
| 실제 13종 이전 선형 대조 | 1 pass / 11.99초 | actual-reference-final |
| 기본/LibRaw+reference-tests clippy | 두 구성 -D warnings 통과 | clippy-*-final |
| fmt / core wasm32 | 통과 | fmt-final / wasm |
| 기본 문서 테스트 | 통과 | docs-default |
| release 테스트 실행 파일 빌드 | 통과 / 73초 | release-final-build |
| release studio 실행 파일 | 통과 / 38.49초 | release-binary-final |
| 화면 캡처 | 두 작업 공간 × 네 크기 = 8장 | screens-develop / screens-sharpen |

첫 기본 workspace 실행은 studio 예산 회귀 1개로 실패했다. 선행 패키지 335개 통과 뒤
예산 수정 후 studio 226개를 다시 실행한 **합산 범위**이며 처음부터 한 번에 통과했다고
보고하지 않는다. 기본 doc-tests도 별도로 완료했다. LibRaw 첫 빌드는 preview의 기존
DevelopParams 누락으로 실패해 중립 기본값을 보충했다. 전체 LibRaw 최종 실행은 통과했다.
실제 대조 피처 추가 이후 clippy가 지적한 테스트 byte 반복을 동등한 고정 배열 반복으로
바꿨다. 제품 산술 변경이 없어 전체 검증을 반복하지 않았다.

## 같은 해상도에서 보정 변경 비용

Release, 실제 RAW, 파이프라인 컴파일 제외, 콜드 1회와 변경 종류별 16회 실행 중 첫 회를 제외한 15회 p95.
현상 함수의 엔진 구간이며 마우스 이벤트·창 표시까지의 종단 지연이 아니다.

| 사진 | 내부 크기 / scale | 콜드 ms | 톤 p95 ms | 선명화 p95 ms | 노이즈 p95 ms | 논리 상주 bytes / 캐시 bytes |
|---|---|---:|---:|---:|---:|---|
| DJI FC6310 | 1368×912 / 4 | 209.070 | 5.250 | 17.337 | 33.193 | 441497856 / 396466944 |
| Sony α7 IV 오너 표본 | 1156×770 / 4 | 52.932 | 5.002 | 12.686 | 29.386 | 520800416 / 402415744 |

이전 31의 DJI 맞춤은 195×130/p95 10.996ms였다. 32는 표시 해상도도 함께 개선했다.
첫 128MiB 캐시에서는 DJI 선명화/노이즈 166.856/171.743ms로 작업면 퇴출이 반복됐다.
384MiB와 보정 의존성별 보관으로 개선했으나 모든 조작 16ms 달성은 아니다.
콜드 준비와 노이즈 변경은 [로드맵 33](../roadmaps/roadmap_33.md)으로 이어간다.
로그: `preview-cost.log`, `preview-cache-policy.log`. 동일 명세 반복만 측정한 별도
`preview-first.log`의 5.579ms를 연속 노이즈 응답성으로 인용하지 않는다.

## 저장·출력·대형 사진

| release 하네스 | 결과 | 경과 | 최대 RSS |
|---|---|---:|---:|
| sharpen_corpus_replay | 13종·48개 JPEG/PNG/TIFF·DB/XMP/별도 카탈로그 재현·원본 보존 통과 | 50.01초 | 1247316KiB |
| sharpen_60mp_probe | 합성 mono 60MP·노이즈/반경 3·렌즈/구도·전체/1600 TIFF 네 경로 통과 | 14.11초 | 1105780KiB |

이전 31의 같은 코퍼스 하네스는 3415.70초, 60MP는 18.67초였다. **전체 검증 작업 시간의
비교**이며 단일 사진 출력이나 모든 카메라가 같은 비율로 빨라졌다는 뜻은 아니다.
GPU 작업은 겹치지 않았다. 코퍼스 끝 무렵 CPU 전용 추가 피처 cargo check(0.86초)가 있었으므로
완전한 시스템 독점 벤치마크는 아니다. RSS는 드라이버 포함 프로세스 관측값이며 위 논리
GPU 자원 예산과 다른 지표다. 실제 고ISO 품질/외부 앱 색상/Windows 사용성은 오너 확인 대상이다.

## 화면 확인

Linux offscreen egui 실제 RAW 렌더링이다. 1440×900 100%, 최소 800×600 100/150/200%의
현상·선명화 총 8장을 확인했다. 사진/히스토그램/보정/저장 표시와 스크롤 영역이 나타난다.
최소 창에서는 일괄 도구가 여러 줄을 써 사진 영역이 작다. 정지 캡처만으로 Windows의
시간축 떨림이나 입력 지연이 해결됐다고 판정하지 않는다.

| 작업 공간 | 1440×900 | 800×600 100% | 150% | 200% |
|---|---|---|---|---|
| 현상 | [화면](../images/detail-pipeline/develop-1440x900-1.png) | [화면](../images/detail-pipeline/develop-800x600-1.png) | [화면](../images/detail-pipeline/develop-800x600-1.5.png) | [화면](../images/detail-pipeline/develop-800x600-2.png) |
| 선명화 | [화면](../images/detail-pipeline/sharpen-1440x900-1.png) | [화면](../images/detail-pipeline/sharpen-800x600-1.png) | [화면](../images/detail-pipeline/sharpen-800x600-1.5.png) | [화면](../images/detail-pipeline/sharpen-800x600-2.png) |

## Dx12와 재현 명령

중립에서 중첩 디테일 함수를 제거하고 활성 필터 컴파일을 분리했다. 시작/완료 stdout 로그와
`studio --gpu-check`를 추가했다. Linux debug Vulkan 전체 점검은 1.790초에 완료했다.
최종 release 4a3c81a의 Vulkan 점검도 완료했다(준비 1.402초, 프로세스 1.59초).
`--version`은 4a3c81a50b97/linux-x86_64/libraw=true를 보고했다.
Windows RTX 5080의 원인 확정과 성공 판정은 [오너 #40](../OWNER-ACTIONS.md#40-windows-xmp-클릭-후-멈춤재실행-실패)에 남겨 둔다.
[PowerShell 실행·ARW 절차](../guides/detail-pipeline.md). 자동 백엔드 변경은 하지 않는다.

Linux 관련 재현 예시(소요가 긴 ignored 검사는 필요한 경우에만 실행):

```sh
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p photo-gpu --features reference-tests actual_raw_legacy_linear_samples_match -- --nocapture --test-threads=1
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --release --features libraw detail_preview_cost_probe -- --ignored --nocapture --test-threads=1
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p studio --release --features libraw sharpen_corpus_replay -- --ignored --nocapture --test-threads=1
```
