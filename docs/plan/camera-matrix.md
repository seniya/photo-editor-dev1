# 카메라 호환성 매트릭스

> 최종 갱신: 2026-09-03 · 디코더: **LibRaw 0.22.2** (CDDL-1.0, `capabilities=0x50` — zlib + X3F)
> 관련: [roadmap_01.md](./roadmap_01.md) W3 · [ADR-0003](../adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) · [ADR-0004](../adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md)

이 문서는 **우리가 지원한다고 말할 수 있는 범위**를 실측으로 확정한다. 추정이나
LibRaw 문서의 주장이 아니라, 실제 파일을 열어 나온 결과만 기록한다.

---

## 1. 검증 방법

- 코퍼스: [raw.pixls.us](https://raw.pixls.us) 샘플. 등록된 모든 파일이 **CC0**라
  재배포·사용 조건에 제약이 없다(roadmap_01 R7 대응).
- 파일 목록·체크섬·선정 이유: `assets/test-raw/manifest.toml`, `scripts/fetch-corpus.sh`
- 확보 방법: `./scripts/fetch-corpus.sh` (약 650MB)
- 검증 도구: `cargo run -p raw_dump --features libraw --release -- <파일>`
- 회귀 테스트: `crates/raw/tests/corpus.rs` — **15개**

판정 기준은 3단계다.

| 판정 | 의미 |
|---|---|
| ✅ **완전** | 메타데이터·썸네일·센서 데이터가 모두 정상 |
| ⚠️ **부분** | 열리고 메타데이터는 나오나 일부 경로가 막힘 (그리드는 가능, 현상 불가 등) |
| ❌ **불가** | 파일을 열 수 없음 |

---

## 2. 결과 — 11개 브랜드 / 13개 파일

| 카메라 | 형식 | 판정 | 화소 | 메타 | 썸네일 | 센서 | 비고 |
|---|---|---|---|---|---|---|---|
| Canon EOS 5D Mark IV | CR2 | ✅ **완전** | 30.4MP | ✅ | ✅ JPEG | ✅ | 채널별 블랙 보정 있음 |
| Canon EOS R5 Mark II | CR3 | ⚠️ **부분** | 45.1MP | ✅ | ❌ H.265 | ✅ | 프리뷰가 JPEG이 아님 |
| Nikon Z 8 (무손실 14bit) | NEF | ✅ **완전** | 45.7MP | ✅ | ✅ JPEG | ✅ | Nikon 기준선 |
| Nikon Z 8 (**High Efficiency**) | NEF | ⚠️ **부분** | 45.7MP | ✅ | ✅ JPEG | ❌ | **HE 압축 디코딩 불가** |
| Sony ILCE-1 (α1, 무손실 압축) | ARW | ✅ **완전** | 50.1MP | ✅ | ✅ JPEG | ✅ | |
| Fujifilm X-T50 | RAF | ✅ **완전** | 40.1MP | ✅ | ✅ JPEG | ✅ | X-Trans 6x6 + 6x6 블랙 패턴 |
| Panasonic DC-S5M2 | RW2 | ✅ **완전** | 24.1MP | ✅ | ✅ JPEG | ✅ | 화이트 레벨 **16319** (비관행값) |
| OM System OM-3 | ORF | ✅ **완전** | 20.4MP | ✅ | ✅ JPEG | ✅ | **12비트** 센서 (화이트 4095) |
| Leica SL2 | DNG | ✅ **완전** | 47.1MP | ✅ | ✅ JPEG | ✅ | 2x2 블랙 패턴, GB/RG 배열 |
| DJI FC6310 | DNG | ✅ **완전** | 20.0MP | ✅ | ✅ JPEG | ✅ | 2x2 블랙 패턴 (값이 균일하지 않음) |
| Apple iPhone 12 Pro | DNG | ⚠️ **부분** | 12.2MP | ✅ | ✅ JPEG | ❌ 4채널 | linear DNG — 데모자이킹 불필요 |
| Sigma SD1 Merrill | X3F | ⚠️ **부분** | 15.4MP | ✅ | 없음 | ❌ 3채널 | Foveon — 별도 경로 필요 |
| Hasselblad CFV-50c | 3FR | ⚠️ **부분** | 51.3MP | ✅ | ❌ Bitmap | ✅ | 중형 포맷, 16비트 스케일 |

**브랜드 11개** (Canon / Nikon / Sony / Fujifilm / Panasonic / OM System / Leica / DJI / Apple / Sigma / Hasselblad)
**파일 13개** — roadmap_01 W3의 "5개 브랜드 / 12개 이상" 요건 충족.

센서 데이터까지 완주: **10 / 13**. 실패 3건은 모두 원인이 규명되어 있다(§3).

### 2.1 확인된 캘리브레이션 값

| 카메라 | 블랙 레벨 | 화이트 | WB (R/G/B 정규화) | 센서값 실측 범위 |
|---|---|---|---|---|
| Canon 5D IV | 511 + 채널 [1,0,0,1] | 16383 | 1.966 / 1.0 / 1.488 | 494 ~ 16383 |
| Canon R5 II | 512 | 16383 | 1.835 / 1.0 / 1.763 | 360 ~ 16383 |
| Nikon Z 8 | 1008 | 16383 | 1.908 / 1.0 / 1.537 | 832 ~ 16383 |
| Sony α1 | 512 | 16383 | 2.367 / 1.0 / 1.631 | 0 ~ 16383 |
| Fujifilm X-T50 | **6x6 패턴 · 전부 1020** | 16383 | 1.868 / 1.0 / 1.874 | 0 ~ 16383 |
| Panasonic S5M2 | 512 | **16319** | 2.055 / 1.0 / 1.664 | 513 ~ 16383 |
| OM System OM-3 | 254 + 채널 [1,0,1,1] | **4095** | 2.203 / 1.0 / 1.813 | 253 ~ 4095 |
| Leica SL2 | **2x2 패턴 · 전부 511** | 16383 | 1.810 / 1.0 / 1.697 | 494 ~ 16383 |
| DJI FC6310 | **2x2 패턴 · 3198/3193** | 65535 | 2.151 / 1.0 / 2.068 | 3296 ~ 65504 |
| Hasselblad CFV-50c | 256 | 65535 | 2.583 / 1.0 / 1.404 | 58 ~ 65535 |

> ⚠️ **Panasonic S5M2는 센서 최대값(16383)이 보고된 화이트 레벨(16319)을 초과한다.**
> 하이라이트 처리에서 클리핑 기준을 어디로 잡을지 판단이 필요하다. Phase 1의 톤
> 파이프라인에서 다룬다.

---

## 3. 발견된 제약과 대응

### 3.1 🔴 Nikon High Efficiency (HE / HE*) 디코딩 불가 — 영향 큼

**사실**: LibRaw 0.22.2는 NEF의 HE/HE* 압축(`NEFCompression` 13/14)을 **메타데이터
태그로 인식만 하고 실제 디코딩은 하지 못한다.** 소스에 해당 압축 코드에 대한 디코더
구현이 없으며, Changelog에도 "read NEFCompression tag for HE/HE* files"까지만
기재되어 있다.

**영향**: Nikon Z 8 / Z 9는 플래그십 바디이고 HE/HE*는 파일 크기 이점 때문에 실제
사용 빈도가 높다. 파일을 열고 그리드에 띄우는 것까지는 되지만 **현상이 불가능**하다.

**배경**: HE/HE*는 intoPIX의 TicoRAW 기반으로 알려져 있으며, 오픈소스 디코더 전반이
같은 제약을 갖는다. LibRaw 고유의 결함이 아니다.

**선택지**:

| 안 | 내용 | 비용 | 비고 |
|---|---|---|---|
| A | HE 미지원을 명시하고 사용자에게 무손실 압축 촬영을 안내 | 0 | 가장 정직하나 경쟁력 손실 |
| B | rawler의 실험적 HE 지원을 대안 백엔드로 검토 | 중 | dnglab 이슈 #835가 open 상태. **LGPL-2.1 only**라 ADR-0003의 라이선스 판단을 다시 해야 함 |
| C | TicoRAW 상용 라이선스 취득 | 높음(비용 미상) | Adobe·Nikon이 택한 경로로 추정 |
| D | Phase 1 이후로 유예하고 Nikon 무손실만 지원 | 0 | 현실적 출발점 |

**현재 결정**: **D + B 관찰**. Phase 0의 목적은 GPU 실시간성 검증이며 HE 지원 여부가
그 판정을 바꾸지 않는다. 다만 이 사안은 `RawDecoder` 추상화(ADR-0004)를 유지해야 할
가장 구체적인 이유가 되었으므로, Phase 1 착수 시 B안을 정식 평가한다.
오너 결정 항목으로 [OWNER-ACTIONS #7](../OWNER-ACTIONS.md#7-nikon-he-대응-방침-결정)에 등재.

### 3.2 🟡 임베디드 프리뷰를 그리드에 쓸 수 없는 경우가 있다

`project.md` §5는 라이브러리 그리드가 임베디드 JPEG을 재활용한다고 전제한다. **두
사례에서 그 전제가 성립하지 않았다.**

| 카메라 | 프리뷰 형식 | 상세 |
|---|---|---|
| Canon EOS R5 Mark II (CR3) | **H.265** | 썸네일 2개 모두 LibRaw가 JPEG으로 보고하나 실제 바이트는 ISO BMFF 박스(`CISZ`)로 시작. 앞 4KB에 JPEG 마커 없음 |
| Hasselblad CFV-50c (3FR) | **Bitmap** | 비압축 비트맵. 그대로는 그릴 수 없다 |

**대응**:
1. 코드는 **실제 바이트로 형식을 판별**하고(`ThumbnailFormat`), 그리드에서 쓸 수
   없으면 그렇게 보고한다. 잘못된 데이터를 그리려다 깨지는 일은 없다.
2. 그리드 폴백 경로가 필요하다 — 센서 데이터에서 축소 프리뷰를 직접 생성하는 방식.
   Phase 1에서 착수하고 Phase 2(라이브러리)에서 완결한다.
3. HEVC 디코딩 도입은 별도 판단 사항이다(라이선스·의존성 비용).

### 3.3 🟡 CFA가 아닌 데이터 — linear DNG와 Foveon

두 사례가 정상 디코딩되지만 CFA 배열이 아니다.

| 카메라 | 레이아웃 | 의미 |
|---|---|---|
| Apple iPhone 12 Pro (DNG) | 4채널 16비트 | 이미 디모자이크된 linear DNG |
| Sigma SD1 Merrill (X3F) | 3채널 16비트 | Foveon — 층별로 색을 분리해 기록 |

코드는 이를 `DecodeError::UnsupportedLayout(RawLayout)`으로 구분해 보고한다.
**"지원하지 않음"과 "다른 경로가 필요함"을 가르는 것이 중요하다** — 전자는 포기이고
후자는 할 일이다. Phase 1에서 데모자이킹을 건너뛰는 경로로 처리한다.

### 3.4 🟡 libjpeg 미포함 — 손실 압축 DNG 미검증

현재 빌드는 `LIBRAW_CAPS_JPEG=off`다. 개발 머신에 `libjpeg-dev`가 없어 configure가
이를 비활성화했다. 손실 압축 DNG 케이스를 아직 검증하지 못했다.

라이선스 문제는 없다(IJG/BSD, ADR-0003 D5). 조치는
[OWNER-ACTIONS #2](../OWNER-ACTIONS.md#2-libjpeg-개발-패키지-설치)에 있다.

---

## 4. 블랙 레벨은 세 곳 중 하나에 있다 — 실측이 바꾼 설계

코퍼스를 늘리면서 드러난 가장 중요한 사실이다. **블랙 레벨을 단일 필드로 가정하면
여러 카메라에서 차감이 전혀 일어나지 않는다.**

| 저장 위치 | 해당 카메라 | 값 |
|---|---|---|
| 스칼라 `black` | Canon, Nikon, Sony, Panasonic, OM, Hasselblad | 254 ~ 1008 |
| **2D 패턴** `cblack[4]x[5]` → `cblack[6..]` | **Fujifilm(6x6), Leica(2x2), DJI(2x2)** | 511 ~ 3198 |
| DNG 전용 `dng_levels` | (이번 코퍼스에서는 미사용) | — |

패턴을 쓰는 세 카메라는 모두 스칼라 `black`이 **0**이다. 패턴을 읽지 않으면 이들의
검은 부분이 그대로 들려 대비가 무너진다.

이 발견으로 중립 모델에 `BlackPattern`을 도입했고, 백엔드는 **패턴 → DNG 전용 필드 →
스칼라** 순으로 값을 찾는다. 이전 버전 문서가 "Fujifilm의 블랙 레벨 0은 확인이
필요한 값"이라고 남긴 의문도 이것으로 해소되었다 — 0이 아니라 6x6 패턴의 1020이었다.

---

## 5. W3 완료 조건 대비 현황

| 조건 | 상태 |
|---|---|
| 최소 5개 브랜드 | ✅ **11개** |
| 12개 이상 바디 | ✅ **13개 파일 / 12개 바디** |
| Canon CR3 | ✅ 센서 디코딩 성공 (프리뷰는 제약) |
| Nikon HE/HE* | ⚠️ **디코딩 불가 확인** — 제품 판단 필요 |
| Sony 최신 압축 ARW | ✅ |
| Fujifilm X-Trans | ✅ |
| 압축 DNG | ✅ Leica·DJI 무손실 DNG 통과 / ⏸ **손실** 압축은 libjpeg 필요 |
| 자동 회귀 테스트 | ✅ 15개 |
| 실패 시 rawler/RawSpeed 비교 | ⏸ Nikon HE에 대해 문헌 조사만 수행 |

---

## 6. 갱신 절차

새 카메라를 추가할 때는 다음 순서를 따른다.

1. `scripts/fetch-corpus.sh`의 `SAMPLES` 배열에 항목·SHA256·**선정 이유** 추가
2. `./scripts/fetch-corpus.sh` 실행 후 `assets/test-raw/manifest.toml` 재생성
3. `cargo run -p raw_dump --features libraw --release -- assets/test-raw/<파일>`로 확인
4. `crates/raw/tests/corpus.rs`에 회귀 테스트 추가 — 확인된 값을 그대로 고정한다
5. 본 문서의 표 갱신

LibRaw 버전을 올릴 때는 회귀 테스트를 먼저 돌린다. **실패는 나쁜 소식일 수도, 좋은
소식일 수도 있다** — 예컨대 `nikon_high_efficiency_nef_is_not_decodable`이 실패하면
그것은 제약이 해소되었다는 뜻이다.
