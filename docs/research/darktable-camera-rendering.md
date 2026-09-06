# darktable의 카메라별 RAW 기본 현상과 Sony 색감 문제 조사

> 조사일: 2026-09-06 · 상태: 소스 분석 완료, 제품 변경·실사진 현상 비교 미실행
> 관련: [Sony 검증](../validation/sony-ycc-color.md) · [연구 과제 §17](research-agenda.md#17-windows-편집-화면-파랑보라-변색-2026-09-06)

## 1. 결론

오너의 **“카메라별 기본 RAW 처리가 달라 프리뷰와의 차이도 달라진다”는 가설은
방향상 타당하다.** 다만 다음 세 종류를 나눠야 한다.

1. **입력 해석·보정**: RAW 저장 형식, 블랙/화이트 레벨, 촬영 WB, 카메라 색 행렬.
2. **기본 현상 외관**: 중간톤 밝기, 대비, 채도, 하이라이트 압축, 국소 대비.
3. **사진별 조건**: 촬영 노출·조명·카메라 스타일/DRO, 밝은 영역 분포와 기존 사용자 편집.

darktable은 첫 번째를 디코더·입력 프로파일·WB로 처리하고, 두 번째를 기본 워크플로와
선택적 카메라 스타일로 처리한다. 기본 현상을 카메라 JPEG와 항상 일치시키지는 않는다.
우리 프로젝트도 카메라별 보정 메타데이터를 이미 사용한다. 차이가 큰 부분은 **기본
외관을 만드는 톤 처리와 장면별 JPEG 근사의 계약**이다. 이것은 구조 비교에 따른
판단이며, 밝은 원본의 과도한 밝기에 대한 원인 확정은 아니다.

이번 조사에서 확인한 핵심은 다음과 같다.

- darktable에 **Sony ILCE-7M4 전용 스타일**이 있다. 노출 약 +1.1EV, filmic,
  색 조정, 국소 대비를 함께 적용하며, basecurve와 sigmoid는 끈다.
- darktable의 기본 scene-referred 경로는 이 스타일과 별개다. 체크아웃의 기본 설정은
  sigmoid이며, 해당 컬러 RAW의 첫 exposure 인스턴스 기본값은 +0.7EV다.
- RawSpeed와 현재 LibRaw의 **ILCE-7M4 기본 XYZ→카메라 행렬 9개 값은 동일**하다.
  행렬 테이블 부재만으로 우리 쪽의 어두움·회색 느낌을 설명할 근거는 없다.
- **같은 ILCE-7M4라도 Bayer RAW와 축소 YCC RAW는 다르다.** 보유한 오너 표본의
  YCbCr 형식은 조사한 RawSpeed의 해당 분기에서 거부 대상이다. darktable의 기종
  지원 표기를 이 표본의 지원·화질 통과로 읽으면 안 된다.
- 우리 JPEG 근사는 8비트 최종 출력으로 학습하고, 실제로는 색역 맞춤 이전에 적용한다.
  밝은 영역 별도 검증 부재와 함께 점검할 후보이며, 재현 없이 수정하지 않는다.

## 2. 조사 대상과 재현 범위

| 대상 | 고정한 버전·상태 |
|---|---|
| 로컬 darktable | `/home/malrang/workspace/darktable`, `d63f1023a3ca8db0c192c902e2d2151a161b6dac`, 커밋 날짜 2026-09-05, 조사 시작 시 작업 트리 깨끗함 |
| RawSpeed | 위 체크아웃의 gitlink `7cf3dc3b9d9c82b414198b1f57460478be6c6c9d` |
| Lua 스크립트 | 위 체크아웃의 gitlink `055ef31b09a4a67671aa51c4b2a5a5ea9d1317c7` |
| 우리 프로젝트 | 조사 기준 HEAD `b16ed8cdf979110331de7de95c93bc0a7a5915ba`; 진행 중이던 출력·배포 변경과 분리해 색 처리 코드를 읽음 |
| 우리 디코더 | 로컬 `vendor/build/LibRaw-0.22.2` |
| 사진 | 기존 `assets/test-raw/Sony_A4_owner_sample.ARW`의 메타데이터만 읽음. 새 밝은 문제 표본은 미확보 |

darktable의 RawSpeed·LibRaw·Lua 등 서브모듈은 미초기화 상태였다. 체크아웃을 바꾸지
않고 gitlink에 고정된 RawSpeed 소스/카메라 표와 Lua 스크립트만 공식 GitHub에서 읽어
`target/task-timing/20260906-darktable-color/`에 보관했다. 임의의 최신 브랜치를
체크아웃의 실제 의존성으로 취급하지 않았다.

이 문서의 소스 행 번호는 위 버전에 대한 것이다. 온라인 매뉴얼은 의도 설명을 보완하며,
현재 체크아웃의 실제 기본값은 소스가 우선한다. darktable 빌드·실행·PNG 생성, GPU 검사,
Windows 오너 시험은 하지 않았다. **Sony 증상이 darktable에서 해결된다는 실험 결과는 없다.**

## 3. darktable은 어떤 단계에서 차이를 처리하는가

| 단계 | 소스에서 확인한 동작 | 우리 문제와의 관계 |
|---|---|---|
| RAW 추출 | RawSpeed에서 정규화한 maker/model, 블랙/화이트, WB, 색 행렬을 전달 | 브랜드 이름만으로 보정하지 않고 실제 입력 형식과 메타데이터부터 확인 |
| RAW 정규화 | `rawprepare`가 채널별 블랙을 빼고 `white − black`으로 나눔 | 화이트 레벨은 센서/디코더 값이며 JPEG를 밝히는 톤 곡선과 역할이 다름 |
| WB·색순응 | 촬영 WB와 기준 조명을 구분하고, modern 경로에서 CAT16 색순응을 연결 | WB 계수 하나로 제조사 색감 전체를 재현하지 않음 |
| 입력 색 프로파일 | embedded ICC/행렬, standard matrix 및 대체 프로파일 경로 | 센서 RGB의 의미를 정의하며 제조사 JPEG 스타일과 구분 |
| 기본 밝기·톤 | exposure와 sigmoid 또는 filmic | 중간톤 밝기와 밝은 영역 압축을 함께 다룸 |
| 카메라 스타일 | 기종별 모듈 설정 묶음을 선택 적용 | 단일 노출 상수보다 넓은 외관 조정 |
| 썸네일 | 조건에 따라 embedded JPEG 또는 편집 파이프라인 출력 | 썸네일과 편집 화면의 출처 차이를 인정하고 관리 |

### 3.1 입력 보정과 기종 테이블

[`imageio_rawspeed.cc:210–276`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/imageio/imageio_rawspeed.cc#L210)는
디코더가 정한 보정값을 `dt_image_t`로 옮긴다.
[`rawprepare.c:345–398, 691–714`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/rawprepare.c#L691)는
실제 정규화를 수행한다. 단순한 “Sony 밝기 설정”과는 다른 계층이다.

RawSpeed의 [ILCE-7M4 항목](https://github.com/darktable-org/rawspeed/blob/7cf3dc3b9d9c82b414198b1f57460478be6c6c9d/data/cameras.xml#L13783)은
RGGB 2×2 CFA, black=512, white=16383, 크롭과 색 행렬을 정의한다.
단, 디코더는 파일에서 읽은 블랙/화이트 값을 추가 반영한다
([`ArwDecoder.cpp:640–651`](https://github.com/darktable-org/rawspeed/blob/7cf3dc3b9d9c82b414198b1f57460478be6c6c9d/src/librawspeed/decoders/ArwDecoder.cpp#L640)).
테이블 값이 모든 촬영 모드의 최종 정규화 값이라는 뜻은 아니다.

RawSpeed 항목과 우리 LibRaw의 `src/tables/colordata.cpp:1772`에는 동일한 행렬 계수가
있다: 행별로 `7460, -2365, -588 / -5687, 13442, 2474 / -624, 1156, 6584`.
이는 **기본 테이블 숫자의 일치**다. 우리 쪽은 LibRaw의 `rgb_cam`을 받고 darktable은
XYZ 관련 행렬로 프로파일을 생성하므로, 화이트포인트·정규화·색순응과 최종 출력까지
동일하다고 주장하지 않는다. [LibRaw 원문](https://github.com/LibRaw/LibRaw/blob/0.22.2/src/tables/colordata.cpp#L1772).

### 3.2 WB와 입력 색 프로파일은 카메라 스타일과 다르다

[`temperature.c:1432–1494`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/temperature.c#L1432)는
촬영 WB를 우선하고, 없으면 행렬에서 계산한 기준 WB, 기종 프리셋, 마지막 폴백 순으로
처리한다. [`wb_presets.json:192615`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/data/wb_presets.json#L192615)에
ILCE-7M4의 Daylight/Shade/Cloudy 등이 있지만 이를 모든 사진에 적용하는 기본 색감 표로
해석하면 안 된다.

현재 소스의 modern 경로는 단순히 “앞에서 D65 WB만 곱한다”보다 복잡하다.
[`temperature.c:1563–1622`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/temperature.c#L1563)에서
촬영 WB와 D65 계수를 보존하고 `DT_IOP_TEMP_D65_LATE`를 설정한다. 실제 계수는 촬영
WB로 시작하고, [`colorin.c:1200–1213`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/colorin.c#L1200)에서
D65/as-shot 비율로 늦게 보정한다. 이후
[`channelmixerrgb.c:3856–3900`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/channelmixerrgb.c#L3856)의
색순응 계약과 연결한다. 이는 LibRaw가 Sony YCC 픽셀에 이미 적용한 WB를 다시 곱하는
우리 과거 오류와 같은 처리가 아니다.

[`colorin.c:1886–1915`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/colorin.c#L1886)는
파일 종류·프로파일 존재에 따라 기본 입력 프로파일을 고른다. 일반 RAW는 standard
matrix가 후보이며, enhanced/vendor/alternate 경로가 존재한다고 모든 Sony에 enhanced
프로파일을 기본 적용한다고 해석하지 않는다. 작업 프로파일 기본값은 linear Rec.2020
([`colorin.c:83`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/colorin.c#L83))이다.

### 3.3 기본 노출과 하이라이트 압축

[`darktableconfig.xml.in:4075–4096`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/data/darktableconfig.xml.in#L4075)의
기본 워크플로는 `scene-referred (sigmoid)`다.
[`exposure.c:345–372`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/exposure.c#L345)의
rawprepare 지원 컬러 RAW·scene-referred·첫 인스턴스 조건에서 기본 노출은 +0.7EV,
블랙은 약 −0.00024414이고 촬영 노출 보상 상쇄를 켠다. 처리 시에는
[`exposure.c:628–634`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/exposure.c#L628)에 따라
사용자 노출에서 EXIF 노출 보상을 빼고, 활성화된 경우 별도 하이라이트 보존 보상을 더한다.
이는 브랜드별 자동 노출이나 매 사진 JPEG를 분석하는 알고리즘이 아니다.

[`sigmoid.c:300–396`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/sigmoid.c#L300)는
장면의 0·중간 회색·매우 큰 밝기를 각각 디스플레이 블랙·중간 회색·화이트에 대응시키는
곡선을 구성한다. 밝기를 높이는 작업과 출력 범위로 압축하는 작업이 분리되어 있다.
filmic 선택 시에도 노출 보상에 따른 입력 흑·백점 조정 경로가 있다
([`filmicrgb.c:3156–3181`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/filmicrgb.c#L3156)).
이 구조가 모든 밝은 사진의 품질을 자동 보장한다는 뜻은 아니다.

카메라의 동적 범위 모드를 읽는 코드도 있다. 그러나 Sony DRO 분기는 **TODO**로
남아 있다([`exif.cc:1375–1395`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/common/exif.cc#L1375)).
darktable이 Sony DRO Auto의 장면별 처리를 그대로 복원한다고 볼 근거는 없다.

### 3.4 카메라 JPEG 근사: 기본 경로와 선택적 스타일

기존 [`basecurve.c:311`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/iop/basecurve.c#L311)에
`sony alpha like` 제조사 커브가 있다. 기종별 프리셋 우선 여부는 설정에 따르며,
자동 적용은 display-referred 경로다(`basecurve.c:489–563`). 조사한 기본 sigmoid
워크플로에서 이 커브까지 무조건 함께 적용하는 것이 아니다.

더 직접적인 근거는 [`darktable_Sony_ILCE-7M4.dtstyle`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/data/styles/darktable_Sony_ILCE-7M4.dtstyle#L2)다.
XML을 읽고 노출 v6 필드를 해당 버전 구조체 순서로 해석했다.

| 모듈 | 스타일의 활성 상태 | 확인한 의미 |
|---|---|---|
| exposure v6 | 켬 | manual, EV 약 1.1, black 약 −0.00024414, 촬영 노출 보상 상쇄 끔 |
| filmicrgb v6 | 켬 | 톤 매핑 |
| colorbalancergb v5 | 켬 | 색·외관 조정 |
| bilat v3 | 켬 | 국소 대비 |
| sigmoid v3 | 끔 | 스타일 적용 시 톤 매핑 중복 방지에 관련된 설정 |
| basecurve v6 | 끔 | 같은 스타일에서 제조사 기본 커브를 켜지 않음 |

**+1.1EV를 우리 앱의 Sony 기본값으로 옮길 근거는 없다.** 이 숫자는 해당 모듈 조합의
저장값이고, 단독 실험 결과·Sony의 물리적 노출 보정 상수·모든 장면에 대한 정답이 아니다.
이 스타일에서 input profile/WB 모듈을 별도로 덮어쓰는 항목은 발견하지 않았다.

기본 스타일을 DB로 불러오는 동작(`styles.c:1827`)과 사진에 적용하는 동작(`styles.c:809`)
역시 별개다. 공식 [5.x 사용 안내](https://www.darktable.org/2024/12/howto-in-5.0/)는
카메라 JPEG와 기본 RAW의 외관 차이를 설명하고 카메라 스타일의 수동 적용 또는 Lua 자동
적용을 안내한다. 고정된 [`apply_camera_style.lua:392–425`](https://github.com/darktable-org/lua-scripts/blob/055ef31b09a4a67671aa51c4b2a5a5ea9d1317c7/official/apply_camera_style.lua#L392)는
maker/model을 정규화해 스타일을 고르고, 적용 태그로 같은 스타일의 재적용을 피한다.
픽셀별 JPEG 대응 곡선을 매번 추정하는 우리 기능과는 다른 방식이다.

### 3.5 직접 프로파일을 만드는 도구도 톤·색과 표본 조건을 구분한다

[`tools/basecurve/README.cmake.md`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/tools/basecurve/README.cmake.md)는
RAW/JPEG 쌍에서 근사 곡선을 만드는 도구를 설명한다. 여러 장의 계조 자료를 누적하며,
곡선만으로 카메라 JPEG를 완전히 재현할 수 없다고 명시한다. sRGB JPEG 가정, 녹색 채널
기반 basecurve, 방향 불일치 등의 한계도 있다. 현재 scene-referred 기본 동작과는 별도 도구다.

`darktable-chart`는 차트 패치의 톤·색을 분리한다.
[`src/chart/main.c:978–1072`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/chart/main.c#L978)에서
중성에 가까운 패치로 톤 곡선을 만들고, 참조에서 곡선 영향을 제거한 뒤 색 LUT를
적합한다. [공식 개요](https://docs.darktable.org/usermanual/development/en/special-topics/darktable-chart/overview/)도
차트 기반 스타일을 설명한다. 일반 장면의 RGB 채널 세 개를 각각 맞추는 것과는 다르다.
JPEG 외관 근사와 공식 차트 기준값에 대한 E2c 색 정확도는 여전히 별도 판정이다.

### 3.6 프리뷰와 편집 결과의 차이를 숨기지 않는다

[`mipmap_cache.c:1545–1609`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/common/mipmap_cache.c#L1545)는
미편집 사진·설정된 크기 조건에서 embedded JPEG를 사용한다. 필요하면 같은 파일
`:1638–1668`의 현상·export 경로로 썸네일을 만든다. JPEG의 색공간 정보도 함께 전달한다.
[공식 처리 안내](https://docs.darktable.org/usermanual/development/en/overview/workflow/process/#why-doesnt-the-raw-image-look-like-the-jpeg)는
처음 보던 카메라 프리뷰와 현상 화면의 대비·채도가 달라질 수 있음을 설명한다.
“프리뷰와 비슷함” 하나만으로 RAW 해석 정확성을 판정하지 않는 것이 핵심이다.

## 4. Sony 축소 YCC 표본은 별도 입력 형식이다

기존 진단은 이 표본을 CFA 없는 RGB 입력, LibRaw `sony_ycbcr_load_raw()`,
블랙 1024·화이트 17536·WB 적용 완료로 확인했다. 이번에는 보존된 ExifTool을 이용해
메타데이터를 다시 읽었다. 센서 SubIFD는 **Compression=7, PhotometricInterpretation=6,
SamplesPerPixel=3, BitsPerSample=15/15/15**였다. IFD0·IFD1의 Compression=6은
별도 IFD 기록이므로 RAW 압축값과 섞지 않는다. 기존 표본의 ExposureCompensation은 0이다.

고정 RawSpeed의 [`ArwDecoder.cpp:177–186`](https://github.com/darktable-org/rawspeed/blob/7cf3dc3b9d9c82b414198b1f57460478be6c6c9d/src/librawspeed/decoders/ArwDecoder.cpp#L177)은
Compression=7을 `DecodeLJpeg()`로 보내지만,
[`299–316`](https://github.com/darktable-org/rawspeed/blob/7cf3dc3b9d9c82b414198b1f57460478be6c6c9d/src/librawspeed/decoders/ArwDecoder.cpp#L299)은
PhotometricInterpretation=32803(CFA)만 허용하고 8/12/14bit를 허용한다.
**표본의 6(YCbCr)·15bit는 이 조건을 충족하지 않는다.** 이것은 소스와 파일 태그를
대조한 거부 조건 확인이며, 실제 darktable에서 관측한 에러 메시지는 아니다.

darktable의 [`imageio_libraw.c:300–329`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/imageio/imageio_libraw.c#L300)는
기본 확장자 목록을 `cr3 x3f`로 제한하며,
[`416–425`](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/imageio/imageio_libraw.c#L416)는
`rawdata.raw_image` 없는 입력을 거부한다. 설정에 ARW를 추가한다고 YCC RGB 버퍼 지원이
자동으로 생기지 않는다. 따라서 “darktable은 같은 LibRaw를 사용하니 그대로 비교하면 된다”는
전제도 성립하지 않는다. [호출 경로](https://github.com/darktable-org/darktable/blob/d63f1023a3ca8db0c192c902e2d2151a161b6dac/src/imageio/imageio.c#L1652).

우리 LibRaw의 [`sonycc.cpp:235–344`](https://github.com/LibRaw/LibRaw/blob/0.22.2/src/decoders/sonycc.cpp#L235)는
YCC를 RGB로 변환한 뒤 black=1024, maximum=17536으로 설정한다. 소스 주석은 이 maximum을
과노출 ISO100 프레임에서 추정한 값으로 설명한다. 따라서 RawSpeed의 Bayer 기종 표
512/16383을 이 경로에 덮어쓰는 것은 의미가 다른 값을 섞는 것이다. 이 추정 white가
밝은 문제의 원인이라는 근거 역시 아직 없다.

## 5. 우리 구현과 비교해 남기는 원인 후보

우리 입력값 전달은 [`libraw_shim.cpp:221–238`](../../crates/raw/csrc/libraw_shim.cpp#L221),
WB 적용 여부 처리는 [`raw_frame.rs:260–275`](../../crates/core/src/raw_frame.rs#L260)에 있다.
보랏빛을 해결한 WB 재적용 방지는 유지한다. 기본 편집은
[`EditSpec::neutral()`](../../crates/core/src/edit.rs#L128)의 노출 0·중립 톤·headroom 1이다.
darktable의 기본 노출+톤 매핑과 동일한 출발점이 아니다.

| 후보 | 현재 근거 | 판정·다음 확인 |
|---|---|---|
| 카메라별 기본 메타데이터가 전혀 반영되지 않음 | 우리 코드도 black/white/WB/rgb_cam을 사용하고 ILCE-7M4 행렬 표도 존재 | 이 설명만으로는 부족. 값의 출처와 형식별 전달 정확성은 비교 가능 |
| 기본 외관 처리 차이 | darktable은 기본 톤 매핑과 선택적 카메라 스타일을 분리. 우리 중립은 해당 외관 조정을 하지 않음 | 프리뷰 대비 어두움·회색 느낌의 유력한 구조적 설명. 실사진 기여도는 미측정 |
| JPEG 맞추기의 밝은 영역 채택 조건 부족 | 전체 평균 RGB MAE 개선으로 채택, 밝은 영역 오차·포화 증가 별도 제한 없음 | 적용 후 과도한 밝기 조사에서 우선 확인 |
| 학습과 실제 적용 위치 차이 | 8비트 최종 중립 출력으로 학습하지만 GPU에서는 색역 맞춤 전 곡선 적용 | gamut 밖 색·밝은 영역에서 예측 개선과 실제 PNG 개선이 다를 수 있음. 새 회귀 후보 |
| 기존 사용자 편집과 결합 | 곡선만 교체하고 기존 노출·WB·톤·HSL을 유지 | 초기 편집값과 함께 비교. 촬영 원본이 밝다는 보고를 사용자 노출 조작으로 바꿔 해석하지 않음 |
| JPEG의 국소 처리·색공간·구도 차이 | 단조 채널 곡선은 위치 의존 보정을 표현하지 못함. 비율 검사만으로 세밀한 정렬은 보장되지 않음 | DRO/촬영 스타일·JPEG 프로파일·렌즈 보정과 정렬을 통제 |
| YCC white·WB·색 변환 문제 | Bayer와 다른 입력 계약. 이전 LibRaw 대조는 거의 일치했지만 독립된 정답은 아님 | 새 형식/ISO별 표본이 있을 때 검사. 모델명 상수로 보정하지 않음 |

학습·검증 위치의 근거는 [`library.rs:936–970`](../../apps/studio/src/library.rs#L936),
[`camera_look.rs:66–176`](../../crates/core/src/camera_look.rs#L66),
[`develop.wgsl:1244–1255, 1301–1346`](../../crates/gpu/shaders/develop.wgsl#L1244)이다.
학습 입력은 중립 RGBA8이며 이미 색역 맞춤·감마를 지난 결과다. GPU는 곡선을 적용한
뒤 사용자 보정·headroom·색역 맞춤을 수행한다. 곡선 내부의 sRGB 부호화/역변환은
존재하므로 단순한 “감마를 두 번 적용했다”는 결론도 아니다. 특히 곡선은 선형값 ≤0,
≥1을 그대로 통과시킨다. 최종 출력까지 다시 확인하는 검증이 필요한 이유다.

## 6. 후속 조사 순서와 완료 조건 제안

이번 요청은 조사·문서화다. 아래는 **채택 전 실험안**이며 제품 기본값 변경, 새 프로파일
도입, 디코더 교체 또는 장기 보류 결함의 수정 완료를 뜻하지 않는다. ADR-0024의 선택적
외관 근사 계약을 유지하며, 실제 기본 현상 계약을 바꾸기로 할 때 별도 ADR을 작성한다.

1. **형식과 출처를 먼저 분리한다.** 표본별 maker/model, RAW 크기·압축·CFA/YCC,
   실제 디코더, black/white/WB 적용 여부, 색 행렬, 촬영 노출·DRO·스타일을 기록한다.
   같은 기종의 Bayer와 축소 YCC를 같은 프로파일 검증군으로 묶지 않는다.
2. **밝은 문제 표본에서 현재 기능을 재현한다.** 중립/맞추기/카메라 JPEG를 같은
   구도로 비교하고, 전체 MAE뿐 아니라 밝기 구간별 오차·포화 비율·밝은 영역 계조를
   측정한다. 학습에 쓰지 않은 블록과 실제 최종 PNG 양쪽을 평가한다.
3. **기본 외관과 장면별 근사를 독립 비교한다.** 우리 중립, 현재 JPEG 근사,
   기본 밝기+하이라이트 압축 실험을 분리한다. darktable이 실제 지원하는 표본에서는
   기본 sigmoid와 해당 카메라 스타일도 별도로 비교한다. darktable 출력은 참고 현상이며
   색 정확도의 정답이 아니다. YCC를 열지 못하면 그 제한을 기록한다.
4. **일반화는 다른 장면으로 판단한다.** 어두운/보통/밝은 원본, 서로 다른 조명과
   채도, Bayer/YCC, 촬영 모드·ISO를 분리한다. 한 장에서 만든 곡선의 다른 장면 적용과
   매 사진 재추정 결과는 별도 실험이다. 여러 사진에서 모은 프로파일과 단일 사진 근사를
   같은 지표로 섞지 않는다.
5. **수정안 선택은 측정 뒤에 한다.** 밝은 영역 악화를 거부하는 채택 조건, 실제
   출력 기반 검증, 밝기와 색 적합의 분리, 선택적 기종 스타일을 후보로 둔다. 기존
   일반 장면의 개선·해제·저장/재시작 재현성을 유지하는지 확인한 뒤 Windows에서 판정한다.

완료 근거에는 같은 출력 색공간·크기·구도, 파일/실행 커밋·편집값, 적용 모듈, 원본
센서 포화와 출력 클리핑 구분이 필요하다. 구간별 수치가 좋아도 하이라이트가 평탄해지면
개선으로 처리하지 않는다. 밝은 새 문제 RAW 없이 기존 어두운 표본의 재검사를 반복해
해결 근거로 쓰지 않는다.

Windows 오너 확인은 기존 [Sony 검증 절차](../validation/sony-ycc-color.md#장기-과제-재개-후-절차)를
따른다. 이번에는 추가 촬영·설치·검사를 요청하지 않았다. 나중에 darktable 실기 비교를
진행한다면 새 비교용 사진 사본과 별도 카탈로그를 사용하고, 버전·기본 워크플로·카메라
스타일 유무·모니터 프로파일을 결과에 함께 남긴다.

## 7. 검증 범위와 보류 이유

- 수행: 고정 소스·분기·행 번호 대조, 스타일 XML/노출 v6 파라미터 판독,
  ILCE-7M4 행렬 테이블 대조, 기존 RAW의 ExifTool 태그 읽기, 공식 설명 교차 확인.
- 미수행: darktable/우리 앱의 새 렌더링, 밝은 문제 재현, Windows 화면/PNG 비교,
  새 품질 지표 실측. 기능 변경이 없어 코드 테스트·빌드·CI는 생략했다.
- 보류: RawSpeed로 축소 YCC 결과를 비교하는 실험은 소스상 입력 제한부터 해결해야 한다.
  서브모듈 전체 초기화와 프로그램 설치·빌드는 이번 소스 조사에 필요하지 않았다.
- 보류: +0.7/+1.1EV나 Bayer black/white 복사, 자동 스타일 적용, 무조건적인 의존성
  업그레이드. 해당 숫자의 처리 전제와 새 밝은 문제의 인과관계가 확보되지 않았다.
- 새 기술 선택은 하지 않았다. 소스·스타일 데이터를 제품에 복사하지 않았으며,
  장기 과제의 원인 미확정 상태를 유지한다.

조사 로그·태그·구조 대조 결과는 로컬 무시 경로 `target/task-timing/20260906-darktable-color/`에,
작업 시간과 다음 할 일은 [세션 기록](../state/20260906_143740.md)에 남긴다.

## 8. 전달받은 M/S RAW 분석과 우리 결함의 구분 (2026-09-06 후속)

오너가 `DSC00118.ARW`를 분석했다는 외부 대화 내용을 전달한 뒤 “어쩌면 다른 문제일
수 있겠다”고 지적했다. **darktable의 입력 미지원과 우리 앱의 적용 후 과도한 밝기는
분리해 조사한다.** 이번 메시지에서 새 파일의 바이트를 확인한 것은 아니며, 기존 로컬
`Sony_A4_owner_sample.ARW`와 `DSC00118.ARW`가 같은 파일인지도 확정하지 않았다.

| 현상 | 확인된 범위 | 설명할 수 없는 것 |
|---|---|---|
| darktable이 축소 M/S를 못 읽음 | 소스의 CFA 입력 제한과 공식 5.6.1 미지원 목록 | 우리 앱에서 이미 읽은 사진의 밝기 오류 원인 |
| 우리 중립 RAW가 카메라 JPEG보다 어둡거나 평평함 | 입력 보정과 JPEG 외관 처리의 차이, 기존 표본 비교 | 모든 Sony 사진의 정상성·오류 여부 |
| 맞추기 기능을 누른 뒤 밝은 원본이 과하게 밝아짐 | 오너 보고, 기존 곡선 추정/적용 계약의 한계 | M/S라는 이유만으로 인과관계 확정 |

[darktable 5.6.1 발표의 미지원 목록](https://www.darktable.org/2026/08/darktable-5.6.1-released/)
(2026-08-27)은 Sony ARW 4.0/5.0의 축소 무손실 M(풀프레임)·S(풀프레임/APS-C)를
명시한다. [Sony RAW 종류 안내](https://helpguide.sony.net/ilc/2110/v1/en/contents/TP1000659395.html)는
M/S의 해상도가 L보다 낮다고 설명한다. 이는 전달 내용의 핵심과 일치하지만,
카메라 내부 알고리즘 전체나 우리 밝기 오류를 설명하는 자료는 아니다.

기존 로컬 표본의 태그는 다시 읽어 확인했다: SonyRawFileType=4,
저장 래스터 5120×3584, SonyRawImageSize=4624×3080,
DefaultCropOrigin=(8,4), DefaultCropSize=4608×3072, YCbCrSubSampling=2×2,
BitsPerSample=15/15/15. **저장 크기·디코더 유효 크기·기본 크롭을 구분**해야 한다.
4608×3072만 보고 촬영 모드와 전체 입력 구조를 확정하지 않는다. Sony의
[크기 안내](https://helpguide.sony.net/ilc/2110/v1/en/contents/TP1000659393.html)는
M/S의 화소 수가 풀프레임/APS-C 전환으로 달라지지 않는다고 설명한다.
YCC 태그·RAW 종류·촬영 모드를 함께 본다.

전달 내용에서 다음은 확정된 사실보다 강하게 표현되어 있어 그대로 채택하지 않는다.

- **“1.52배 축소하려면 반드시 전체 RGB demosaic 후 resize한다”**: 일반 이미지처럼
  CFA 채널을 섞어 평균할 수 없다는 지적은 타당하지만, 파일의 출력 표현만으로 카메라
  내부의 정확한 연산 순서를 알 수는 없다. CFA를 고려한 통합 복원·축소 등도 구분해야 한다.
- **“15~16bit이므로 이만큼의 후보정 자유도를 보장한다”**: 비트 표기는 저장/부호화의
  정밀도다. 실제 유효 계조·포화·노이즈·WB 가역성은 따로 측정해야 한다. SOF3 16bit와
  펌웨어 v5.01은 이번 후속 조사에서 직접 확인하지 않았다.
- **“무손실이므로 원센서 정보가 보존된다”**: 압축의 가역성과 축소·색차 표본화 이전
  정보의 보존은 다른 문제다. LibRaw `sonycc.cpp:44–141`에는 2×2 휘도 표본에 Cb/Cr을
  공유하는 4:2:0 복원 경로가 있다. 저장된 표본의 무손실 압축을 원센서 CFA 보존과 혼동하지 않는다.
- **“디코딩하려면 Sony의 내부 현상 알고리즘 전체를 복원해야 한다”**: 저장된 YCC와
  메타데이터의 계약을 해석하는 일과, 카메라가 그 데이터를 만든 과정 전체를 재현하는
  일은 다르다. 우리 LibRaw 0.22.2는 이미 YCC 디코딩과 RGB 변환을 제공한다.
- **“L을 PC에서 줄이면 M보다 화질이 낫다”**: 가능한 결과지만 이번에 비교한 사실은
  아니다. 동일 촬영 조건·출력 크기의 노이즈·디테일·하이라이트 실험이 필요하다.

따라서 다음 조사의 질문은 **“M RAW인가?”에서 끝나지 않고, “같은 RAW에서 맞추기
전후 어떤 단계가 밝은 영역을 더 올리는가?”**다. M/S는 비교할 입력 조건으로 유지하고,
최종 PNG에서 밝기 구간별 오차·클리핑, 기존 편집값, 학습/적용 위치 차이를 확인한다.
새 밝은 문제 표본은 계속 미확보이며 기존 어두운 표본의 태그 확인을 재현으로 바꾸지 않는다.
이번에는 제품 코드·기본값·저장 형식을 바꾸지 않았다.

## 9. 오너가 제안한 v1 지원 범위 축소 후보

오너는 “Lossless L에서 프리뷰와 현상의 차이가 없다면 M/S를 지원하지 않는 편이
좋지 않을까”라고 제안했다. **조건부 제품 정책 후보**로 기록하며, L 사진의 비교 통과
보고나 M/S 미지원 확정 지시로 해석하지 않는다.

여러 장면의 L에서 기본 외관·밝은 영역·저장/출력 품질을 확인하고 M/S의 추가 검증·
유지 비용이 v1 범위를 넘는다면, 검증된 Bayer 형식에 지원을 집중하는 선택은 가능하다.
단, JPEG 외관 일치와 RAW 정확도는 별도 기준이며 L 한 장의 결과만으로 판단하지 않는다.
가능하면 같은 장면·노출/WB·촬영 스타일로 L/M을 비교하고 JPEG의 출처·크기를 통제한다.
S는 별도 표본으로 확인하거나 미검증으로 남긴다.

darktable은 해당 형식의 입력 지원이 없지만 우리 앱은 LibRaw로 이미 읽는다. 지원을
제외한다면 사유는 **“현재 현상 품질을 검증·보장하지 않는 형식”**으로 정확히 표현한다.
정식 지원 제외와 파일 열기 차단은 별도 결정이다. 기존 M/S 사진과 저장 편집의 처리,
실험적 열기 허용 여부, 안내 문구는 정책 확정 후 설계한다. 파일 확장자나 카메라 모델명
전체로 차단하지 않고 실제 RAW 형식으로 구분해야 한다.

현재는 기존 동작과 지원 판정을 바꾸지 않았다. L/M 비교 결과와 오너의 최종 지원
범위 결정이 확보되면 ADR에 배경·대안·영향을 기록하고 필요한 제품 변경을 진행한다.
