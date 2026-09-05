# ADR-0004 — RawDecoder 추상화와 LibRaw 심(shim) 설계

- **상태**: 채택 (Accepted)
- **일자**: 2026-09-03
- **관련 문서**: [project.md](../product/project.md) §5 · [roadmap_01.md](../roadmaps/roadmap_01.md) W2 · [ADR-0003](ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) · [camera-matrix.md](../validation/camera-matrix.md)

> **2026-09-05 적용 범위 정리**: 좁은 심·추출 경계는 유지한다. CFA 외 입력과 방향 처리는 이후 구현됐다. CR3의 H.265 설명은 당시 분류이며 코덱/추출 재확인 대상으로 추적한다. D6은 센서 캘리브레이션 확정 시점을 뜻하며 라이브러리용 기본 메타데이터를 읽을 때까지 센서 unpack을 강제하지 않는다.
> 현재 사실: [STATUS](../STATUS.md) · 후속 계획: [roadmap_03](../roadmaps/roadmap_03.md).

---

## 1. 배경 (Context)

`project.md` §5는 두 가지를 원칙으로 정했다.

1. `RawDecoder` trait으로 추상화해 **디코더를 언제든 교체 가능**하게 한다.
2. LibRaw는 **추출기로만** 쓰고 `dcraw_process()`는 사용하지 않는다.

ADR-0003이 라이선스 조건을 확정했으므로, 이제 이 원칙들을 실제 코드 구조로 옮겨야
한다. 결정해야 할 것은 세 가지다 — **바인딩을 어떻게 만들 것인가**, **중립 데이터
모델의 필드를 무엇으로 확정할 것인가**, **후처리 미사용을 어떻게 강제할 것인가**.

ADR-0003 §8은 `bindgen` 직접 생성을 잠정 권고하면서 최종 판단을 본 ADR로 미뤘다.

---

## 2. 결정 (Decision)

### D1. LibRaw 전체를 바인딩하지 않고 **좁은 C ABI 심(shim)** 을 둔다

`crates/raw/csrc/libraw_shim.{h,cpp}`가 LibRaw의 C++ API를 감싸 평평한 C 인터페이스로
노출한다. Rust 측은 이 심만 바라본다.

```
photo-raw (Rust)
  └── ffi.rs          손으로 쓴 extern 선언 (~10개 함수, 2개 구조체)
        └── libraw_shim.cpp   ← 여기서만 LibRaw C++ API를 안다
              └── LibRaw 0.22.2
```

노출하는 함수는 다음으로 한정한다.

| 함수 | 역할 |
|---|---|
| `pr_open` / `pr_close` | 파일 열기·해제 |
| `pr_metadata` | 메타데이터·캘리브레이션 복사 |
| `pr_unpack` / `pr_raw_image` / `pr_raw_layout` | 센서 데이터 언팩과 레이아웃 조회 |
| `pr_unpack_thumb` / `pr_unpack_thumb_at` / `pr_thumb_data` | 임베디드 썸네일 |
| `pr_thumb_count` / `pr_thumb_item_at` | 썸네일 목록 조회 |
| `pr_libraw_version` / `pr_libraw_capabilities` / `pr_camera_count` | 빌드 구성 확인 |

### D2. `dcraw_process()` 미사용을 **구조로** 강제한다

심 헤더에 후처리 API를 선언하지 않는다. `dcraw_process()`, `dcraw_make_mem_image()`,
`dcraw_ppm_tiff_writer()`는 심을 통과할 수 없으므로 **Rust 측에서 호출할 방법이
없다.** 규율이나 코드 리뷰가 아니라 타입 시스템 바깥의 물리적 경계가 원칙을 지킨다.

이것이 D1을 택한 가장 큰 이유다. `bindgen`으로 LibRaw 전체를 바인딩했다면
`dcraw_process`도 함께 생성되어, "쓰지 않기로 했다"는 약속만 남았을 것이다.

### D3. 중립 데이터 모델을 실측 기반으로 확정한다

`photo-core::raw_frame`의 필드는 LibRaw가 **실제로 주는 값**을 확인한 뒤 정했다
(camera-matrix.md 참조). 주요 타입은 다음과 같다.

- `RawMetadata` — 카메라, 치수, `ActiveArea`, `CfaPattern`, `BlackLevel`,
  화이트 레벨, `ColorCalibration`, `ThumbnailInfo`
- `RawFrame` — 메타데이터 + 센서 버퍼 + stride. 생성 시 치수·stride·버퍼 길이·
  유효 영역을 검증해 잘못된 데이터가 상위 계층으로 흘러가지 못하게 한다
- `CfaPattern` — `Bayer([CfaColor; 4])` / `XTrans([CfaColor; 36])` / `Monochrome` /
  `NoCfa`
- `ThumbnailFormat` — `Jpeg` / `Bitmap` / `H265` / `JpegXl` / `Unknown`

**디코더 고유의 인코딩은 중립 모델에 들어오지 않는다.** LibRaw의 `filters` 비트 코드
(dcraw 유래)는 `photo-raw` 안에서 `CfaPattern`으로 변환되어 흡수된다. 다른 백엔드로
교체해도 상위 계층은 변화를 느끼지 않는다.

### D4. 오류는 범주로 접되, **"미지원"과 "다른 경로 필요"는 가른다**

`DecodeError`는 백엔드의 세부 코드를 그대로 노출하지 않는다. 호출 측이 취할 행동이
범주 단위로만 갈리기 때문이다. 다만 한 가지 구분은 반드시 유지한다.

```rust
UnsupportedFormat            // 디코딩 자체가 불가능하다 — 포기
UnsupportedLayout(RawLayout) // 디코딩은 됐으나 CFA 배열이 아니다 — 할 일
```

이 구분은 실측에서 필요성이 드러났다. Nikon HE NEF는 전자(디코더가 압축을 못 푼다),
Apple linear DNG는 후자(4채널로 정상 디코딩됨)다. 둘을 같은 오류로 뭉치면 카메라
호환성 매트릭스에서 포기해야 할 것과 구현해야 할 것을 구분할 수 없다.

### D5. LibRaw 백엔드를 **기본 꺼진 피처**로 둔다

`photo-raw`의 `libraw` 피처는 기본값이 꺼져 있다. 켜면 `build.rs`가 심을 컴파일하고
정적 라이브러리를 링크한다.

이유는 **CI와 신규 개발자의 `cargo build`가 외부 C++ 라이브러리 없이도 성공해야**
하기 때문이다. LibRaw 빌드는 `scripts/build-libraw.sh` 실행이 선행되어야 하는데, 그
전제를 모든 빌드에 강요하면 진입 장벽이 생기고 CI가 무거워진다. 피처가 꺼진 상태에서도
`RawDecoder`와 `DecodeError`는 쓸 수 있어 상위 계층 개발이 막히지 않는다.

LibRaw 설치 경로는 `LIBRAW_INSTALL_DIR` 환경 변수로 재지정할 수 있고, 지정하지 않으면
`vendor/libraw-install`을 본다.

### D6. 메타데이터는 **언팩 이후에** 읽는다

`RawDecoder::unpack()` 구현은 `pr_unpack()`을 먼저 호출하고 그 다음 메타데이터를
읽는다. 순서가 뒤바뀌면 캘리브레이션 값이 0으로 채워진다(§4.1).

`LibRawFile::metadata()`는 언팩 없이도 호출할 수 있게 남겨 둔다. 라이브러리 그리드가
수만 장의 메타데이터만 훑는 경로에서 언팩 비용을 치를 수 없기 때문이다. 대신 문서에
"블랙 레벨은 이 시점에 확정되지 않았을 수 있다"를 명시했다.

### D7. 썸네일은 **목록에서 실제로 쓸 수 있는 것을** 고른다

LibRaw의 기본 `unpack_thumb()`이 고르는 항목이 항상 쓸 만하지는 않다(§4.2). 그래서
`thumbnail()`은 목록을 크기 순으로 훑으며 언팩해 보고, **실제 바이트로 형식을
판별**해 그리드에서 쓸 수 있는 것을 반환한다. 없으면 가장 큰 것을 형식 정보와 함께
돌려주어, 호출 측이 별도 경로로 처리할 수 있게 한다.

형식 판별은 LibRaw의 보고보다 **실제 매직 넘버를 우선**한다. 보고와 데이터가 어긋나는
사례를 실제로 만났기 때문이다.

---

## 3. 검토한 대안 (Alternatives Considered)

### A1. `bindgen`으로 LibRaw 전체 바인딩 (ADR-0003의 잠정 권고)

- **장점**: LibRaw API 전체에 즉시 접근할 수 있고, 헤더가 바뀌면 바인딩이 자동으로
  따라간다. 손으로 쓴 선언이 헤더와 어긋날 위험이 없다.
- **단점**:
  - `dcraw_process()`가 함께 노출되어 D2의 구조적 강제가 불가능하다.
  - `libraw_data_t`는 매우 크고 버전마다 레이아웃이 바뀐다. Rust가 그 구조체를 직접
    읽으면 LibRaw 버전 업그레이드가 곧 바인딩 깨짐이 된다.
  - libclang 의존성이 생긴다. 개발 머신에 `libclang-dev`가 없었고, Windows(MSVC)
    빌드에서도 별도 설치가 필요하다 — 출시 타겟이 Windows인 상황(ADR-0001)에서
    빌드 환경 요구사항을 늘리는 것은 불리하다.
- **기각 이유**: D2를 포기하게 만든다. 심 방식은 같은 목적을 달성하면서 버전 안정성과
  빌드 단순성까지 얻는다.

### A2. 기존 크레이트 사용 (`libraw-rs`, `rsraw`, `libraw_rs_vendor`)

- **장점**: 즉시 시작할 수 있다.
- **단점**: 세 후보 모두 LibRaw 0.20~0.21 기준이고 우리는 0.22.2의 카메라 커버리지가
  필요하다. 무엇보다 **빌드 구성을 우리가 통제할 수 없다** — 벤더링 크레이트는 자체
  빌드 스크립트로 configure 옵션을 정하므로, ADR-0003 D5의 라이선스 오염 차단
  (RawSpeed/DNGSDK 비활성)을 보장할 수 없다.
- **기각 이유**: 라이선스 준수를 남의 빌드 스크립트에 맡길 수 없다.

### A3. LibRaw의 C API(`libraw_c_api`)를 직접 바인딩

- **장점**: C API이므로 C++ 심을 작성하지 않아도 되고 이름 맹글링 문제가 없다.
- **단점**: C API도 결국 `libraw_data_t`를 그대로 노출하므로 A1의 구조체 문제가 남는다.
  `libraw_dcraw_process()`도 포함되어 D2를 달성하지 못한다.
- **기각 이유**: 심을 쓰지 않는 이점이 거의 없다. 어차피 C++ 컴파일러는 필요하다.

### A4. 센서 버퍼를 복사하지 않고 LibRaw 포인터를 빌려 쓰기

- **장점**: 60MP 기준 약 120MB의 복사를 없앨 수 있다.
- **단점**: 버퍼의 수명이 LibRaw 핸들에 묶여 Rust 측 수명 관리가 복잡해지고, 언팩된
  데이터를 들고 있는 동안 핸들을 닫을 수 없다.
- **기각 이유**: Phase 0에서는 정확성을 우선한다. 무복사 경로는 GPU 업로드를 설계하는
  W4~W5의 최적화 과제로 명시적으로 이월한다 — 그때는 "GPU 스테이징 버퍼로 직접
  쓰기"라는 더 나은 형태가 될 수 있다.

---

## 4. 실측에서 드러난 사실 (Findings)

설계 결정의 근거가 된 관측이다. 모두 실제 RAW 파일에서 재현된다.

### 4.1 캘리브레이션 값은 `unpack()` 이후에 확정된다

Canon EOS R5 Mark II의 CR3에서 `open_file()` 직후 블랙 레벨은 `0`이었고, `unpack()`
이후 `512`가 되었다.

```
블랙 레벨 : 전역 512 / 채널별 [0,0,0,0]   (언팩 전: 0 / [0,0,0,0])
값 범위   : 360 ~ 16383
```

블랙 레벨 0을 그대로 쓰면 검은 부분이 들려 대비가 무너진다. 이 순서 의존성을 모르고
구현했다면 "왜 그림자가 뜨는가"를 셰이더에서 찾았을 것이다. D6은 이 관측의 결과다.

### 4.2 LibRaw의 썸네일 형식 보고가 실제 데이터와 어긋날 수 있다

같은 CR3에서 썸네일 목록은 두 항목을 모두 JPEG으로 보고했으나, 언팩한 바이트는
ISO BMFF 박스로 시작했다.

```
목록 : [0]     2 x   320   29320 bytes  JPEG=true
       [1]  1620 x  1080  424040 bytes  JPEG=true
실제 : 00 00 00 14 43 49 53 5A  |....CISZ|   ← JPEG 아님
```

앞 4KB 안에 JPEG 시작 마커(`FF D8 FF`)가 없었다. D7의 "실제 바이트 우선" 원칙과
`ThumbnailFormat` 도입이 여기서 나왔다.

### 4.3 Nikon High Efficiency는 디코딩되지 않는다

LibRaw 0.22.2는 `NEFCompression` 13/14(HE/HE*)를 **태그로 인식만** 한다. 소스에 해당
압축의 디코더가 없고, Changelog도 "read NEFCompression tag for HE/HE* files"까지만
기록한다. 실제로 Z 8의 HE 파일은 메타데이터와 썸네일까지는 나오지만 `unpack()`이
`UnsupportedFormat`으로 실패한다.

이는 우리 코드의 결함이 아니라 디코더의 한계이며, **제품 차원의 판단이 필요한
사안**이다. 상세와 선택지는 camera-matrix.md §3.1에 정리했다.

동시에 이 사실은 `RawDecoder` 추상화를 유지해야 할 가장 구체적인 이유가 되었다.
rawler에 실험적 HE 지원 작업(dnglab 이슈 #835)이 진행 중이며, 그 결과에 따라 백엔드를
바꾸거나 병용해야 할 수 있다. 추상화가 없었다면 그 선택지 자체가 없다.

### 4.4 CFA가 아닌 데이터가 두 종류 나온다

Apple iPhone 12 Pro의 DNG는 `pr_unpack()`이 성공하지만 `raw_image`가 비어 있고
`color4_image`가 채워진다(4채널 linear DNG). Sigma SD1 Merrill의 X3F는 `color3_image`가
채워진다(Foveon). 둘 다 디코딩은 성공했으나 CFA 배열이 아니다.

D4의 `UnsupportedLayout(RawLayout)` 구분이 여기서 필요해졌다. 어떤 레이아웃인지까지
알려주지 않으면 Phase 1에서 어떤 경로를 만들어야 하는지 알 수 없다.

### 4.5 블랙 레벨은 세 곳 중 하나에 있다 — 가장 파급이 큰 발견

코퍼스를 11개 브랜드로 넓히면서 드러났다. **블랙 레벨을 단일 스칼라로 가정하면 여러
카메라에서 차감이 전혀 일어나지 않는다.**

| 저장 위치 | 해당 카메라 | 값 |
|---|---|---|
| 스칼라 `color.black` | Canon, Nikon, Sony, Panasonic, OM, Hasselblad | 254 ~ 1008 |
| **2D 패턴** `cblack[4]x[5]` → `cblack[6..]` | **Fujifilm(6x6), Leica(2x2), DJI(2x2)** | 511 ~ 3198 |
| DNG 전용 `color.dng_levels` | (현재 코퍼스에서는 미사용) | — |

패턴을 쓰는 세 카메라는 **모두 스칼라 `black`이 0**이다. 이를 그대로 쓰면 검은 부분이
전혀 차감되지 않아 대비가 무너진다. 실제로 Leica SL2의 센서값 바닥은 494인데 패턴 값
511과 일치하고, DJI FC6310은 바닥 3296에 패턴 3198/3193이다.

이 발견으로 중립 모델에 `BlackPattern`을 도입했고, 백엔드는 **패턴 → DNG 전용 필드 →
스칼라** 순으로 값을 찾는다. 잘린 패턴은 쓰지 않고 스칼라로 되돌아간다 — 부분만 쓰면
잘못된 값을 차감하기 때문이다.

부수적으로, 이전에 "확인이 필요한 값"으로 남겨 두었던 Fujifilm의 블랙 레벨 0도
해소되었다. 0이 아니라 6x6 패턴의 1020이었다.

### 4.6 기본 `libraw`는 스레드 안전하지 않다

LibRaw는 `libraw.a`와 `libraw_r.a` 두 변형을 만든다. 전자의 pkg-config 설명이 스스로
"non-thread-safe"라고 밝힌다. Rust 테스트 하네스가 테스트를 병렬로 돌리기 때문에 이
문제가 테스트 단계에서 드러났다.

`build.rs`가 `libraw_r`를 우선 링크하고, 없으면 경고와 함께 기본 변형으로 되돌아가도록
했다. 장차 병렬 임포트(Phase 2)에서도 같은 요건이 필요하다.

### 4.7 없는 파일을 LibRaw에 넘기면 "손상"으로 보고될 수 있다

X3F 지원을 켠 빌드에서 존재하지 않는 경로를 `open_file()`에 넘기자 `Corrupted`가
반환되었다. 사용자에게 "파일이 손상되었습니다"라는 틀린 메시지가 나가는 상황이다.

파일 부재와 손상은 **사용자가 취할 행동이 다르다**. 그래서 `LibRawFile::open()`이
LibRaw를 부르기 전에 경로 존재 여부를 확인하고 확정적으로 `Unreadable`을 반환한다.

---

## 5. 예상되는 결과 (Consequences)

### 긍정적

- **후처리 미사용이 구조적으로 보장된다.** 심 헤더가 경계이므로, 새 개발자가 실수로
  `dcraw_process()`를 부를 방법이 없다.
- **LibRaw 버전 업그레이드의 충격이 한 파일 안에 갇힌다.** `libraw_data_t` 레이아웃이
  바뀌어도 심만 고치면 된다.
- **빌드 의존성이 가볍다.** libclang이 필요 없고, C++ 컴파일러만 있으면 된다.
- **백엔드 교체 비용이 실제로 낮다.** Nikon HE 때문에 rawler를 병용하게 되더라도
  `RawDecoder`를 구현하는 것으로 끝난다.
- **라이선스 준수가 테스트로 들어왔다.** `no_license_forbidden_components_are_linked`
  테스트가 링크된 바이너리의 `capabilities()`를 검사한다(ADR-0003 D5).

### 부정적 / 감수하는 비용

- **심을 손으로 유지해야 한다.** 새 필드가 필요하면 헤더·구현·Rust 선언 세 곳을 함께
  고쳐야 한다. 불일치는 컴파일 오류가 아니라 잘못된 값으로 나타나므로, `ffi.rs`에
  구조체 크기를 검사하는 테스트를 두었다. 완전한 방어는 아니다.
- **센서 데이터를 한 번 복사한다.** 60MP 기준 약 120MB. A4에서 의도적으로 감수했으며
  W4~W5에서 무복사 경로를 검토한다.
- **`libraw` 피처가 꺼진 기본 빌드는 백엔드를 포함하지 않는다.** CI의 기본 잡은 백엔드
  코드를 컴파일하지 않으므로, 그 경로의 회귀는 피처를 켠 잡에서만 잡힌다.
- **`LibRawFile`은 `Send`가 아니다.** LibRaw 인스턴스를 스레드 간에 옮기는 것이
  안전하다는 보장을 확인하지 않았고, 확인되지 않은 안전성을 가정하지 않았다. 병렬
  임포트가 필요해지면 그때 LibRaw의 스레드 안전성(`libraw_r`)을 조사해 판단한다.

---

## 6. 후속 조치 (Action Items)

| # | 조치 | 시점 |
|---|---|---|
| 1 | `libjpeg-dev` 설치 후 LibRaw 재빌드 — 손실 압축 DNG 검증 | [OWNER-ACTIONS #2](../OWNER-ACTIONS.md) |
| 2 | CI에 `libraw` 피처 잡 추가 (LibRaw 빌드 → 테스트) | **완료** |
| 3 | Nikon HE 대응 방침 결정 (camera-matrix.md §3.1의 A~D안) | Phase 1 착수 시 |
| 4 | 비CFA 처리 경로 구현 — linear DNG(4채널)와 Foveon(3채널) | Phase 1 |
| 5 | 그리드 프리뷰 폴백 (센서에서 축소본 생성) — CR3·3FR 대응 | Phase 1~2 |
| 6 | 센서 버퍼 무복사 GPU 업로드 경로 검토 | W4~W5 |
| 7 | ~~`libraw_r`(스레드 안전 변형) 조사~~ | **완료** — 기본으로 링크 |
| 8 | 블랙 패턴이 6x6을 넘는 카메라 확인 — 현재 심은 36칸까지만 담는다 | Phase 1 |
| 9 | Panasonic처럼 센서 최대값이 화이트 레벨을 넘는 경우의 클리핑 기준 | Phase 1 |
