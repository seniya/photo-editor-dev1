# 카메라 호환성 매트릭스

> 최종 갱신: 2026-09-03 · 디코더: **LibRaw 0.22.2** (CDDL-1.0, `capabilities=0x40`)
> 관련: [roadmap_01.md](./roadmap_01.md) W3 · [ADR-0003](../adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md) · [ADR-0004](../adr/ADR-0004-RawDecoder-추상화와-LibRaw-심-설계.md)

이 문서는 **우리가 지원한다고 말할 수 있는 범위**를 실측으로 확정한다. 추정이나
LibRaw 문서의 주장이 아니라, 실제 파일을 열어 나온 결과만 기록한다.

---

## 1. 검증 방법

- 코퍼스: [raw.pixls.us](https://raw.pixls.us) 샘플. 등록된 모든 파일이 **CC0**라
  재배포·사용 조건에 제약이 없다(roadmap_01 R7 대응).
- 파일 목록과 체크섬: `assets/test-raw/manifest.toml`
- 확보 방법: `./scripts/fetch-corpus.sh`
- 검증 도구: `cargo run -p raw_dump -- <파일>` 및 `crates/raw/tests/corpus.rs`
- 검증 항목: 파일 열기 / 메타데이터 / 썸네일 / 센서 데이터 언팩 / 캘리브레이션 값

판정 기준은 3단계다.

| 판정 | 의미 |
|---|---|
| ✅ **완전** | 메타데이터·썸네일·센서 데이터가 모두 정상 |
| ⚠️ **부분** | 열리고 메타데이터는 나오나 일부 경로가 막힘 (그리드는 가능, 현상 불가 등) |
| ❌ **불가** | 센서 데이터를 얻을 수 없음 |

---

## 2. 결과

| 카메라 | 형식 | 압축 | 판정 | 메타 | 썸네일 | 센서 | 비고 |
|---|---|---|---|---|---|---|---|
| Canon EOS R5 Mark II | CR3 | CRAW | ⚠️ **부분** | ✅ | ❌ H.265 | ✅ 45.1MP | 프리뷰가 JPEG이 아님 → 그리드 경로 별도 필요 |
| Nikon Z 8 | NEF | 무손실 14bit | ✅ **완전** | ✅ | ✅ JPEG | ✅ 45.7MP | 기준선 |
| Nikon Z 8 | NEF | **High Efficiency** | ⚠️ **부분** | ✅ | ✅ JPEG | ❌ | **LibRaw가 HE 압축을 디코딩하지 못함** |
| Sony ILCE-1 (α1) | ARW | 무손실 압축 | ✅ **완전** | ✅ | ✅ JPEG | ✅ 50.1MP | |
| Fujifilm X-T50 | RAF | — | ✅ **완전** | ✅ | ✅ JPEG | ✅ 40.1MP | X-Trans 6x6 정상 인식 |
| Apple iPhone 12 Pro | DNG | linear | ⚠️ **부분** | ✅ | ✅ JPEG | ❌ 4채널 | 이미 색 분리됨 → 데모자이킹 불필요 경로 필요 |

브랜드 수: **5개** (Canon / Nikon / Sony / Fujifilm / Apple) — W3 최소 요건 충족.
바디 수는 6개로 W3 목표(12개 이상)에 미달이며, Phase 1에서 확대한다.

### 확인된 캘리브레이션 값

| 카메라 | 블랙 레벨 | 화이트 레벨 | WB (R/G/B 정규화) | 센서값 실측 범위 |
|---|---|---|---|---|
| Canon EOS R5 II | 512 | 16383 | 1.8350 / 1.0 / 1.7627 | 360 ~ 16383 |
| Nikon Z 8 (무손실) | 1008 | 16383 | 1.9082 / 1.0 / 1.5371 | 832 ~ 16383 |
| Sony ILCE-1 | 512 | 16383 | 2.3672 / 1.0 / 1.6309 | 0 ~ 16383 |
| Fujifilm X-T50 | 0 | 16383 | 1.8675 / 1.0 / 1.8742 | 0 ~ 16383 |

> Fujifilm의 블랙 레벨 0은 확인이 필요한 값이다. RAF는 블랙 레벨을 다른 방식으로
> 표현할 가능성이 있으며, 0을 그대로 쓰면 검은 부분이 들릴 수 있다. Phase 1의
> 현상 품질 검증(ΔE < 3)에서 반드시 재확인한다.

---

## 3. 발견된 제약과 대응

### 3.1 🔴 Nikon High Efficiency (HE / HE*) 디코딩 불가 — 영향 큼

**사실**: LibRaw 0.22.2는 NEF의 HE/HE* 압축(`NEFCompression` 13/14)을 **메타데이터
태그로 인식만 하고 실제 디코딩은 하지 못한다.** 소스 확인 결과 해당 압축 코드에 대한
디코더 구현이 없으며, Changelog에도 "read NEFCompression tag for HE/HE* files"까지만
기재되어 있다.

**영향**: Nikon Z 8 / Z 9는 플래그십 바디이고 HE/HE*는 파일 크기 이점 때문에 실제
사용 빈도가 높다. 이 형식을 못 읽으면 해당 사용자층에게 제품이 성립하지 않는다.
파일을 열고 그리드에 띄우는 것까지는 되지만 **현상이 불가능**하다.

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

### 3.2 🟡 Canon CR3 프리뷰가 JPEG이 아님 — 그리드 경로에 영향

**사실**: EOS R5 Mark II의 CR3에는 썸네일이 2개 있고 LibRaw는 둘 다 JPEG으로
**보고**하지만, 실제 바이트는 ISO BMFF 박스(`CISZ`)로 시작하는 H.265 계열이다.
큰 항목(1620x1080)과 작은 항목 모두 그대로 그릴 수 없다.

**영향**: `project.md` §5는 라이브러리 그리드가 임베디드 JPEG을 재활용한다고 전제한다.
최신 Canon 바디에서 그 전제가 성립하지 않는다.

**대응**:
1. 코드는 이미 **실제 바이트로 형식을 판별**하고(`ThumbnailFormat`), 그리드에서 쓸 수
   없으면 그렇게 보고한다. 잘못된 데이터를 그리려다 깨지는 일은 없다.
2. 그리드 폴백 경로가 필요하다 — 센서 데이터에서 축소 프리뷰를 직접 생성하는 방식.
   Phase 2(라이브러리)의 필수 과제로 이월한다.
3. HEVC 디코딩 도입은 별도 판단 사항이다(라이선스·의존성 비용).

### 3.3 🟡 linear DNG는 CFA 경로를 탈 수 없음

iPhone 12 Pro의 DNG는 정상 디코딩되지만 **4채널 16비트**로 나온다. 이미 색 분리된
데이터이므로 데모자이킹 단계를 건너뛰는 별도 경로가 필요하다.

코드는 이를 `DecodeError::UnsupportedLayout(Color4x16)`으로 구분해 보고한다.
"지원하지 않음"과 "다른 경로가 필요함"을 가르는 것이 중요하다 — 전자는 포기이고
후자는 할 일이다. Phase 1에서 처리한다.

### 3.4 🟡 libjpeg 미포함 — 손실 압축 DNG 미검증

현재 빌드는 `LIBRAW_CAPS_JPEG=off`다(`capabilities=0x40`). 개발 머신에
`libjpeg-dev`가 없어 configure가 이를 비활성화했다. 손실 압축 DNG 케이스를 아직
검증하지 못했다.

**대응**: `sudo apt install libjpeg-turbo8-dev` 후 `./scripts/build-libraw.sh`로
재빌드하고 압축 DNG 샘플을 추가한다. 라이선스 문제는 없다(IJG/BSD, ADR-0003 D5).

---

## 4. W3 완료 조건 대비 현황

roadmap_01 W3의 완료 조건과 비교하면 다음과 같다.

| 조건 | 상태 |
|---|---|
| 최소 5개 브랜드 | ✅ 5개 (Canon/Nikon/Sony/Fujifilm/Apple) |
| 12개 이상 바디 | ❌ 6개 — Phase 1에서 확대 |
| Canon CR3 | ✅ 센서 디코딩 성공 (프리뷰는 제약) |
| Nikon HE/HE* | ⚠️ **디코딩 불가 확인** — 제품 판단 필요 |
| Sony 최신 압축 ARW | ✅ |
| Fujifilm X-Trans | ✅ |
| 압축 DNG | ⏸ libjpeg 필요 (3.4) |
| 자동 회귀 테스트 | ✅ `crates/raw/tests/corpus.rs` 8개 |
| 실패 시 rawler/RawSpeed 비교 | ⏸ Nikon HE에 대해 문헌 조사만 수행 |

---

## 5. 갱신 절차

새 카메라를 추가할 때는 다음 순서를 따른다.

1. `scripts/fetch-corpus.sh`의 `SAMPLES` 배열에 항목과 SHA256 추가
2. `assets/test-raw/manifest.toml` 갱신
3. `cargo run -p raw_dump --release -- assets/test-raw/<파일>`로 결과 확인
4. `crates/raw/tests/corpus.rs`에 회귀 테스트 추가 — 확인된 값을 그대로 고정한다
5. 본 문서의 표 갱신

LibRaw 버전을 올릴 때는 회귀 테스트를 먼저 돌린다. **실패는 나쁜 소식일 수도, 좋은
소식일 수도 있다** — 예컨대 `nikon_high_efficiency_nef_is_not_decodable`이 실패하면
그것은 제약이 해소되었다는 뜻이다.
