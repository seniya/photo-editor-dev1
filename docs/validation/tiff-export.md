# 16-bit TIFF 출력 검증

2026-09-10 Linux/Vulkan·GTX 1070 개발 검증. [계약 ADR-0057](../adr/ADR-0057-선형-float-현상과-16-bit-sRGB-TIFF.md),
[Windows 절차](../guides/tiff-export.md), [로드맵 29](../roadmaps/roadmap_29.md).
Windows D3D12/외부 편집기 호환은 오너 #37 대기다.

## 구현과 정밀도

공통 현상 셰이더의 마지막 출력만 선형 RGBA32Float로 선택한다. RGB32 원본 타일 합성,
EXIF·구도 gather와 f64 선형 면적 평균 뒤 sRGB 전달 함수/16-bit 반올림을 적용한다.
기존 JPEG/PNG는 기존 RGBA8 경로를 유지한다. unsigned RGB16·무압축·행 strip·orientation=1·
sRGB ICC를 기록하며 GPS/원본 메타를 추가하지 않는다. 비트 깊이/색 표현은 `Tiff16` 형식에 고정한다.

- 합성 센서 1,031폭 ramp: 1,000개 초과 16-bit 코드, CPU 중립 선형 값 오차 <0.00001.
- 렌즈/HSL/노출 포함 float→sRGB8 결과와 기존 GPU 출력 오차 ≤1코드, 512 경계 float 바이트 동일.
- 독립 libtiff scanline: 1,024개 서로 다른 RGB16 ramp 값·0/65535 끝점 동일.
  Pillow/Little CMS는 포함 ICC를 `sRGB built-in`으로 인식했다.
- 3→2 축소의 2/3 선형 광량은 54788±1 sRGB16, 8방향·세 자르기/수평을
  기존 좌표 라벨 변환과 비교했다. NaN/잘못된 크기·예산·기존 파일·취소를 거부한다.
- workspace v5와 재현 v3에서 TIFF16 복원, 이전 버전의 새 형식 및 미지원 형식 거부.
- 실제 worker JPEG/TIFF 혼합 큐의 부분 충돌·계속 진행·취소와 기존 파일 보존 통과.

libtiff는 무압축 Predictor=1 태그에 unknown-field 경고를 냈으나 정밀 scanline 읽기는
통과했다. 외부 앱 전체 호환 판정으로 확대하지 않으며 연구 과제에 기록했다.

## 60MP release 표본

합성 10000×6000 단일 채널·중립 32768/65535. 원본과 1600px, 중립 및 렌즈/구도
설정을 한 프로세스에서 순차 실행했다. CPU 독립 중립 기대값 48192±1을 모든 strip에서
확인했다. 실제 60MP 카메라 파일/Windows/전체 창의 측정이 아니다.

| 설정 | 현상 초 | 출력 크기 | 기록 초 | 파일 바이트 |
|---|---:|---|---:|---:|
| 중립 원본 | 7.263 | 6000×10000 | 5.113 | 360,080,822 |
| 중립 1600 | 같은 현상 재사용 | 960×1600 | 2.076 | 9,229,622 |
| 렌즈/구도 원본 | 2.960 | 4420×7367 | 4.060 | 195,432,598 |
| 렌즈/구도 1600 | 같은 현상 재사용 | 960×1600 | 0.936 | 9,229,622 |

첫 현상은 GPU/파이프라인 초기화도 포함하므로 두 현상 시간의 차이를 렌즈 가속으로
해석하지 않는다. 전체 하네스 **22.98초·최대 RSS 1,201,432KiB(약 1,173MiB)**.
0.5초 간격으로 관측한 **장치 전체 GPU 메모리** 최대 294MiB, 실행 전 271MiB였다.
이는 앱 단독 GPU 할당량 또는 정밀한 peak가 아니다. 논리 TIFF 예산 1GiB는
센서+RGB32+64MiB scratch를 제한하며 프로세스 RSS와 다르다. 다른 앱/드라이버/allocator는 포함하지 않는다.
100MP/산술 overflow/잘못된 치수는 사전 거부한다. 원본 버퍼가 초과하면 축소로 해결되지 않는다.

## 통합 검사

기본/LibRaw 전체 실행에서 기존 workspace 버전 기대값 1건이 실패했고 v5로 고친 뒤
영향받은 studio 전체를 재검증했다. 통과한 다른 crate의 전체 검사는 반복하지 않았다.
최종 합산 범위 **기본 536개·LibRaw/Vulkan 603개**(명시 실행 대형/코퍼스는 별도),
두 구성 clippy·fmt·core wasm 통과. release 테스트 실행본 빌드 첫 86.72초, 후속 67.14초.
상세 명령/실패/시간은 `target/task-timing/roadmap29/`와 해당 state에 기록한다.

## 실제 RAW·기존 PNG·화면

13종 각각의 렌즈·구도·노출/HSL 명세를 직접/DB 재시작/XMP/별도 카탈로그 원본 확인
재현의 네 경로로 full float 현상하고 320px TIFF를 만들었다. **52개 TIFF의 사진별
바이트가 동일**했고 원본 및 작업 사본 RAW 해시가 유지됐다. Nikon HE는 기존대로 거부했다.
최종 release 하네스 **86.13초·최대 RSS 1,019,760KiB**, 관측 장치 전체 GPU 최대 298MiB다.
검사용 RAW 복사/해시·DB/XMP·GPU 초기화·네 번 현상/출력을 포함하며 단일 출력 지연이 아니다.

기존 사전 설정/곡선/재현 코퍼스도 13종 통과했고 `target/o17-corpus`와 같은 이름의
**PNG 36개가 파일 바이트까지 동일**했다. release 하네스 45.50초·최대 RSS 632,696KiB.

실제 포인터로 800×600에서 TIFF 선택→1600px→폴더 선택을 확인했고 고정 실행/취소 회귀도
통과했다. 다음 네 화면은 Linux Vulkan 오프스크린 캡처이며 Windows 네이티브 입력 지연과 구분한다.

| 화면 | 근거 |
|---|---|
| 1440×900 100% | [넓은 창](../images/tiff-export/export-tiff-1440x900-1.png) |
| 800×600 100% | [최소 창](../images/tiff-export/export-tiff-800x600-1.png) |
| 800×600 150% | [150%](../images/tiff-export/export-tiff-800x600-1.5.png) |
| 800×600 200% | [200%](../images/tiff-export/export-tiff-800x600-2.png) |

재현 명령은 저장소 루트에서 `PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test
--release -p studio --features libraw tiff_tests::tiff_corpus_replay -- --ignored --nocapture`와
같은 명령의 `tiff_tests::tiff_60mp_probe`다. 기본 회귀에는 이 두 비용 큰 표본을 자동 포함하지 않는다.
