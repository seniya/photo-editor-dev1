# 수동 노이즈 감소 검증

2026-09-11 Linux/Vulkan·GTX 1070 개발 검증. [ADR-0058](../adr/ADR-0058-수동-노이즈-감소와-원본-공간-재현.md),
[Windows 절차](../guides/manual-denoise.md), [로드맵 30](../roadmaps/roadmap_30.md).
로드맵 30-A~L의 개발·Linux 검증을 완료했다. Windows와 실제 고ISO 오너 판정은 별도 대기다.

## 기능과 독립 품질

밝기/색 강도·세부 보존은 유한 0..1이며 기본 `[0,0,0.5]`에서 기존 필터 산술을 건너뛴다.
선형 sRGB·원본 반경 1의 3×3 휘도 가중 필터로, 비네팅 뒤·렌즈 왜곡 보간/톤 앞에 적용한다.
프리뷰와 출력의 이웃 간격은 원본 1픽셀이다. CPU f64 기준은 GPU 구현과 독립적이다.

| 합성 사례 | 관측 결과 | 해석 |
|---|---|---|
| 200개 결정적 평탄부 패치, 진폭 ±0.04 | 필터 후/전 MSE = 0.04414775 | 밝기 강도 1·세부 0; 실제 센서 분포의 수치 아님 |
| 0.1↔0.8 밝기 경계, 세부 1 | 어두운 쪽 누출 0.000011904 | 밝기 경계 보호 |
| 0.3 배경의 한 픽셀 0.34 | 세부 0: 0.31029703 / 세부 1: 0.33823529 | 강한 감소의 미세 질감 손실도 확인 |
| 등휘도 색 잡음·색만 1 | RGB 편차 감소, 휘도 차이 <1e-12 | 색 강도의 분리; 색 경계 보호를 뜻하지 않음 |

휘도 차이만 가중하므로 **등휘도 색 경계는 흐려질 수 있다**. 세부 보존을 높이면 잡음도
남는다. 반복되는 결정적 합성 수치를 일반적인 SNR 개선율로 확대하지 않는다. 실제 고ISO와
낮은 ISO 기준의 통제 세트는 미확보이며 [오너 #38](../OWNER-ACTIONS.md#38-로드맵-30-windows-수동-노이즈-감소고iso-품질)에 대기한다.

## 저장/상호작용/실제 GPU

- PED1~4는 중립으로 읽고 비기본 노이즈를 PED5로 감싼다. 기반 조합/모든 절단·중첩/NaN/범위·
  정규화 거부, DB 재시작/이행 백업·복원/충돌과 XMP 비소유 원문 보존을 검사했다.
- 41개 정밀 값·숫자 묶음/재현 v4, 구버전 32/38개 중립, 원자 오류/취소·undo/redo와
  기본/사용자 색감 사전 설정의 대상 노이즈 보존을 확인했다.
- 복사 기본 제외/명시 포함·일괄 검토/취소·부분 실패와 후속 편집의 undo 보호,
  이력 출처/재시도 일치·workspace v6 복사 선택 재시작을 검사했다.
- 실제 Vulkan의 선형 RGB CPU 기대값과 RGBA8는 1코드 이내다. 홀수 활성 마진·축소 1/3·
  렌즈 결합 및 작은 타일 결과는 바이트 동일이다. Bayer/X-Trans 비균일 입력도 halo 5로
  전체/부분 타일이 동일하다. 기본값은 필터 중립 결과와 정확히 같다.
- 일반 조절의 최소 창/DPI 100/150/200% 실제 포인터/초기화와 정밀 붙여넣기/반영 고정 도구를
  검사했다. 새 탭이 검토 버튼을 가리던 회귀는 버튼을 텍스트 영역 위로 옮겨 해결했다.

## release 프리뷰

DJI 20MP 원본, 노이즈 `[0.12345679,0.8,0.6]`·WB `[0.1,-0.1]`·노출 -0.25EV,
맞춤 목표 폭 1000, 40회 중 초기 10회 제외 30회. GTX 1070/Vulkan의
현상+동기화 p95 **15.646ms**, scale 6, 실제 표본 912×608, 타깃 논리 상주 **42,214,656바이트**.
16ms 예산 아래지만 여유가 작고 전체 UI 입력/present 시간은 아니다. 해제 시 기존 배율로
돌아오는 것을 검사했다. 노이즈 활성/비활성 전환 시 표본 계획을 다시 만들며 100%는 유지한다.

## 실제 RAW/대형 출력/화면

노이즈 `[0.65,0.8,0.4]`와 렌즈/구도/노출/HSL을 사용한 **실제 RAW 13종**에서 직접 명세,
DB 재시작, XMP, 별도 카탈로그 원본 확인 재현의 네 경로를 대조했다. 각 경로에서 원본
해상도로 현상한 뒤 320px TIFF/PNG/JPEG를 기록했고 **156개 파일의 사진별·형식별 바이트가
모두 동일**했다. 원본 및 작업 사본의 SHA-256이 유지됐다. 기존 Nikon HE 1종은 디코더가 거부했다.

전체 하네스는 **797.28초·최대 RSS 1,380,076KiB(약 1.32GiB)**였다. RAW 복사/해시·DB/XMP·
네 경로 및 형식별 반복 현상/인코딩을 포함한다. 실행 중 짧은 비GPU 빌드/정적·관련 검사도
병행했으며 단일 출력 또는 GPU 단독 비용으로 해석하지 않는다. 다른 GPU 검사는 겹치지 않았다.
보유 코퍼스는 지원/재현 근거이며 통제된 실제 고ISO 품질 판정이 아니다.

60MP는 합성 10000×6000 **단일 채널·비CFA·균일 32768/65535** 입력이다. 실제 60MP 카메라의
데모자이킹 비용이 아니다. 노이즈는 두 경우 모두 켜져 있고, 렌즈/구도 포함 여부를 나누었다.
GPU/셰이더 캐시가 웜인 개발 환경의 독립 release 프로세스에서 순차 실행했다.

| 설정 | 현상 초 | 출력 크기 | 기록 초 | 파일 바이트 |
|---|---:|---|---:|---:|
| 노이즈·원본 | 1.389 | 6000×10000 | 4.956 | 360,080,822 |
| 노이즈·1600 | 같은 현상 재사용 | 960×1600 | 1.325 | 9,229,622 |
| 노이즈+렌즈/구도·원본 | 1.494 | 4420×7367 | 2.697 | 195,432,598 |
| 노이즈+렌즈/구도·1600 | 같은 현상 재사용 | 960×1600 | 0.922 | 9,229,622 |

전체 **13.23초·최대 RSS 1,110,476KiB(약 1.06GiB)**. 0.5초 간격 장치 전체 GPU 메모리는
시작 271MiB/최대 관측 295MiB였다. 앱 단독 VRAM peak가 아니며 짧은 최대값을 놓칠 수 있다.
TIFF의 센서+RGB32+scratch 논리 상한 1GiB, JPEG/PNG 768MiB, 프리뷰 512MiB는 프로세스 RSS와
다르다. 노이즈는 전체 중간 버퍼를 추가하지 않으며 할당 전 범위/예산·취소 계약을 유지한다.
균일 중립 기대 RGB16 48192±1과 strip/ICC/크기를 검사했다. 100MP/overflow/잘못된 치수의
안전 거부와 출력 취소·동명 충돌/부분 실패는 기존 통합 검사의 공통 경로에서 확인했다.

일반/정밀 패널과 일반 패널의 추가 스크롤 위치에서 **12개 Linux 오프스크린 화면**을 만들었다.
800×600 200%에서 세 슬라이더·초기화, 정밀 값과 고정 반영/닫기가 보이는 것을 직접 확인했다.
스크롤 위쪽에 일부 헤더가 가려지는 정상 동작과 접근 불가능한 컨트롤을 구분한다.

| 화면 | 일반 그룹 | 초기화까지 스크롤 | 정밀 값 |
|---|---|---|---|
| 1440×900 100% | [일반](../images/manual-denoise/denoise-1440x900-1.png) | [아래](../images/manual-denoise/controls/denoise-1440x900-1.png) | [정밀](../images/manual-denoise/denoise-precision-1440x900-1.png) |
| 800×600 100% | [일반](../images/manual-denoise/denoise-800x600-1.png) | [아래](../images/manual-denoise/controls/denoise-800x600-1.png) | [정밀](../images/manual-denoise/denoise-precision-800x600-1.png) |
| 800×600 150% | [일반](../images/manual-denoise/denoise-800x600-1.5.png) | [아래](../images/manual-denoise/controls/denoise-800x600-1.5.png) | [정밀](../images/manual-denoise/denoise-precision-800x600-1.5.png) |
| 800×600 200% | [일반](../images/manual-denoise/denoise-800x600-2.png) | [아래](../images/manual-denoise/controls/denoise-800x600-2.png) | [정밀](../images/manual-denoise/denoise-precision-800x600-2.png) |

기존 사전 설정/곡선/재현 코퍼스도 13종 통과했다. `target/o17-corpus`의 이전 PNG **36개가
파일 바이트까지 동일**했다. 중립 회귀 하네스는 43.17초·최대 RSS 615,236KiB였으며
노이즈 감소를 켠 코퍼스와 별도로 실행했다.

## 통합 검사 범위

기본 전체와 LibRaw 전체를 실행하고 실패한 studio 범위를 수정 후 재검증했다. 새 CFA halo와
단독 복사 검사까지 합산한 범위는 **기본 544개·LibRaw/Vulkan 611개**다. 이는 한 번의 전체
실행 숫자가 아니라 전체 기준점+영향받은 후속 검사 범위다. 비용 큰 명시 하네스/화면은 별도다.
통과한 다른 crate의 전체 검사를 반복하지 않았으며, 단독 복사 수정은 관련 3개와 일괄 검토
14개를 다시 검사했다. 마지막 소스의 두 clippy·fmt·core wasm도 통과했다.

release 실행 파일은 dc505b6과 같은 현상 소스를 커밋 전에 빌드했다. 후속 fb45f90은 단독
복사 판정·테스트/안내 수정이며 현상·저장·출력 수학은 바꾸지 않는다. 같은 파일로 품질/자원을
측정해 Git 메타데이터 갱신만을 위한 비용 큰 검사를 반복하지 않았다.

## 재현 명령

저장소 루트의 Linux 개발 환경에서 실행한다. 명시 실행한 비용 큰 하네스는 기본 전체 검사에서 제외한다.

```bash
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --workspace --features studio/libraw,photo-raw/libraw
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test -p photo-gpu --test develop denoise_tests
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw denoise_tests::denoise_preview_performance -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw denoise_tests::denoise_corpus_replay -- --exact --ignored --nocapture
PHOTO_REQUIRE_GPU=1 WGPU_BACKEND=vulkan cargo test --release -p studio --features libraw denoise_tests::denoise_60mp_probe -- --exact --ignored --nocapture
```

측정 실행에는 빌드와 분리한 release 테스트 실행 파일을 사용했다. 로그는
`target/task-timing/roadmap30/`에 있으며 state에 벽시계/실패/범위를 요약한다. CI 실행은 없다.

캡처는 `PHOTO_UI_CAPTURE_WORKSPACE=denoise` 또는 `denoise-precision`,
`PHOTO_UI_CAPTURE_DIR`를 지정해 `screenshot_tests::capture_workspaces`를 명시 실행한다.
`PHOTO_UI_CAPTURE_SCROLL=720`은 초기화까지 스크롤한 추가 화면이다.
