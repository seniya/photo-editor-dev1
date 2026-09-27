# XMP 사이드카 — 호환 범위와 형식

> 최종 갱신: 2026-09-27 · 관련: roadmap_02 §3.7 (E1·E4) · 구현: `photo_core::xmp`

---

## 1. 왜 사이드카가 필요한가

`project.md`가 내세우는 약속이 **"언제든 이 제품을 떠날 수 있다"** 는 것이다. 편집
내용이 우리 전용 데이터베이스에만 있으면 그 약속은 지켜지지 않는다 — 제품을 떠나는
순간 작업이 사라진다.

XMP는 Adobe가 정의하고 사진 도구 전반이 읽는 형식이다. 사이드카로 남겨 두면 다른
도구가 최소한 **무엇을 했는지 알 수 있다.**

현재 studio는 SQLite를 편집 정본으로 사용한다. 첫 등록에서만 기존 XMP를 읽고 원문을
보존하며, 새 편집은 03-C의 보존 병합·충돌 검사 경로로 동기화한다. [ADR-0015](../adr/ADR-0015-소량-라이브러리와-비동기-사진-전환.md)를 참고한다.
이 문서의 `to_xmp`/`from_xmp` 설명은 core 변환기의 범위다. 실제 studio의 가져오기/병합은
`photo-catalog::xmp`가 XML 구조와 네임스페이스를 검증한다([ADR-0016](../adr/ADR-0016-XMP-원문-보존과-동기화.md)).

---

## 2. 호환 범위 — 자체 값이 정본, Lightroom 사본을 함께 쓴다 (2026-09-27 개정)

2026-09-27 오너 결정([ADR-0136](../adr/ADR-0136-Lightroom-Classic-기본-작업을-v1-기준으로-재정의.md) 결정 4)으로 이전 원칙("의미가 다른 값을 Adobe 태그에 쓰지 않는다")을 바꿨다.
정본은 계속 우리 네임스페이스(`pdev:`)의 정밀 값이다. 여기에 대응하는 Lightroom 필드를 **Lightroom 이름과 척도로 옮긴 사본**으로 같은 사이드카에 함께 쓴다.
사본은 이름과 척도가 호환될 뿐, 렌더 결과가 Lightroom과 같지는 않다. 사용자 안내에도 그렇게 적는다.

| 항목 | `pdev:` 정본 | `crs:` 사본(Lightroom 척도) |
|---|---|---|
| 노출 | `ExposureEv` | `Exposure2012`(EV, 같은 의미) |
| 대비 | `ContrastSlope`(로그 기울기) | `Contrast2012` = 3ᵛ/5ᵛ 대응 −100~+100 |
| 밝은/어두운 영역 | `Highlights`/`Shadows` | `Highlights2012`/`Shadows2012` = ×100 |
| 흰색·검정 계열, 외관 5종, 흑백 | `BasicV1`(PED10) | `Whites2012`·`Blacks2012`·`Texture`·`Clarity2012`·`Dehaze`·`Vibrance`·`Saturation` = ×100, `ConvertToGrayscale` True/False |
| HSL 6밴드 | `Hsl{Red…Magenta}` | `Hue/Saturation/LuminanceAdjustment{Red,Yellow,Green,Aqua,Blue,Magenta}`. 색조는 회전 ±0.25회전 → ±100, 나머지는 ×100. 주황·보라는 쓰지 않는다 |
| 자르기·수평 | `AdjustmentsV1` | `HasCrop`, `CropLeft/Top/Right/Bottom/Angle`(정규화 좌표·도) |
| 상대 WB | `AdjustmentsV1` | 쓰지 않는다. 켈빈은 카메라 캘리브레이션이 필요한데 사이드카 기록기는 편집 명세만 안다(후속 과제) |
| 하이라이트 여유·블랙/화이트 포인트(레벨)·카메라 색감·렌즈·NR·선명화·곡선·마스크 | 각 `pdev:` 태그 | 대응하는 Lightroom 필드가 없거나 정의가 달라 쓰지 않는다 |

항상 `crs:ProcessVersion=11.0`을 쓴다. 병합기는 우리가 쓰는 `crs:` 태그(`photo_core::xmp::crs_names`)만 소유한다.
따라서 값이 바뀌면 교체하고, `crs:Temperature`처럼 우리가 쓰지 않는 Lightroom 값은 원문 그대로 보존한다.

### 2.1 읽기 — 자체 값 우선, 없으면 Lightroom 값 가져오기

읽을 때는 항목별로 `pdev:` 값을 우선한다. `pdev:` 값이 없는 항목만 `crs:` 사본에서 되돌려 읽는다(대비·밝은/어두운 영역·Basic 확장·흑백·HSL).
그래서 우리가 쓴 파일은 정밀 값으로 정확히 왕복하고, Lightroom에서 만든 사이드카는 톤·외관·흑백·HSL을 가져온다(자르기·WB는 가져오지 않는다).
True/False 태그에 다른 값이 있으면 오류로 알린다.

아는 속성이 하나도 없으면 **오류로 알린다.** 조용히 중립 명세를 돌려주면 "편집이 없다"와
"읽지 못했다"를 구분할 수 없고, 사용자는 편집이 사라진 것으로 본다.

---

## 3. 형식

아래는 초기 필드만 보인 발췌다. 현재는 `HighlightHeadroom`, `BlackPoint`, `WhitePoint`,
`HslRed/Yellow/Green/Cyan/Blue/Magenta`도 기록한다. HSL은 밴드마다 세 값을 저장한다.
선택적 `CameraLookV1`은 sRGB 부호값 축의 33점 × RGB 순서로 0~65535 정수를 기록한다.
첫점은 0, 끝점은 65535이며 각 채널은 단조 증가(동일 값 허용)해야 한다. 개수·정수 범위·
단조성이 잘못되면 읽기를 거부한다. 태그가 없는 이전 XMP는 기존 현상을 유지한다.

```xml
<?xpacket begin="..." id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmlns:pdev="http://ns.photo-editor-dev1.local/develop/1.0/">
   <crs:Exposure2012>-0.750000</crs:Exposure2012>
   <pdev:ExposureEv>-0.750000</pdev:ExposureEv>
   <pdev:ContrastSlope>1.350000</pdev:ContrastSlope>
   <pdev:Shadows>0.350000</pdev:Shadows>
   <pdev:Highlights>-0.620000</pdev:Highlights>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
```

값은 소수점 6자리 표현이 원래 f32와 정확히 왕복할 때 그 표현을 유지한다. 값이 바뀌는 경우에는
최단 정확 왕복 숫자를 기록한다. 강도 보간의 `-0.06600001` 같은 값을 잃지 않기 위한 결정이다
([ADR-0035](../adr/ADR-0035-기본-사전-설정과-정밀-재현.md)). 기존 6자리 문서도 계속 읽는다.
사람이 읽을 수 있게 들여쓰기와 주석을 두는 이유는 사이드카가 **사용자가
열어 볼 수 있는 파일**이고 진단할 때 눈으로 확인하는 것이 중요하기 때문이다.

### 3.1 ⚠️ 네임스페이스 URI는 출시 전에 확정해야 한다

`http://ns.photo-editor-dev1.local/develop/1.0/`은 **개발용 임시값**이다.

네임스페이스 URI는 파일 호환성의 약속이므로 배포 후 바꾸려면 이전 URI를 계속 읽는
이행 경로가 필요하다. 그 없이 바꾸면 이전 사이드카를 읽지 못할 수 있다. 제품명이 정해지지 않았으므로([project.md §8](../product/project.md)
미결정 항목) 지금은 개발용 값을 쓴다.

**제품명 확정 시 함께 확정해야 하는 항목이다.** 그 시점에 이전 URI를 읽는 마이그레이션
경로도 함께 정한다 — 개발 중 저장한 파일이 남아 있을 수 있다.

### 3.2 파일 이름 규약

`photo.CR2` → `photo.xmp`로 **확장자를 바꾼다.** Lightroom과 같은 규약이며, 붙이는
방식(`photo.CR2.xmp`)을 쓰는 도구도 있으나 널리 쓰이는 쪽을 따르는 편이 다른 도구와
만날 확률이 높다.

**한계**: 같은 이름의 다른 형식이 한 폴더에 있으면 충돌한다 — `photo.CR2`와 `photo.JPG`가
같은 `photo.xmp`를 가리킨다. 규약 자체의 한계이며 Lightroom도 같은 문제를 갖는다.
카탈로그가 생기는 Phase 2에서 다시 볼 항목이다.

---

## 4. 읽기 구현의 한계

`photo_core::xmp`는 **일반 XML 파서가 아니다.** 이름으로 속성을 찾는 좁은 추출기이며,
XMP가 쓰는 두 형태를 모두 지원한다.

| 형태 | 예 | 지원 |
|---|---|---|
| 속성 | `<rdf:Description pdev:ExposureEv="1.5"/>` | ✅ |
| 요소 | `<pdev:ExposureEv>1.5</pdev:ExposureEv>` | ✅ |
| 네임스페이스 접두사 재정의 | `xmlns:x2="...camera-raw..."` 후 `x2:Exposure2012` | ❌ |
| CDATA·엔티티 참조 | `<pdev:ExposureEv><![CDATA[1.5]]></...>` | ❌ |
| 주석 안의 유사 속성 | `<!-- pdev:ExposureEv="9" -->` | ❌ 걸릴 수 있다 |

XML 파서 의존성을 넣지 않은 이유는 `photo-core`를 **의존성 없이 유지**하기 위해서다
(wasm 빌드로 플랫폼 독립성을 강제하고 있다 — ADR-0001 D4-1). 우리가 쓴 파일은 항상
왕복하며, 외부 파일 읽기는 **최선 노력**이다.

이름 경계는 검사한다 — `ExposureEv`를 찾을 때 `MyExposureEv`에 걸리지 않는다. 그것이
없으면 남의 값을 읽고도 알아채지 못한다.

초기에는 좁은 왕복 범위를 위해 일반 파서를 도입하지 않았다. 이제 외부 XMP 보존·
충돌 처리를 채택해 03-A에서 보존 계약을 정했고 03-C에서 구조 검증·원문 범위 병합을 구현했다.
`to_xmp` 자체는 새 문서를 만들며 미지 필드를 병합하지 않는다. Phase 1 studio의 전체
덮어쓰기 저장은 03-B에서 제거했다. 현재 studio는 DB를 먼저 커밋하고 XMP의 소유 속성만
교체한다. 별점/거부는 `xmp:Rating`, 라벨은 `xmp:Label`, 원래 별점/선택은 `pdev:Rating`/`pdev:Flag`에
기록한다. 이전 원문 백업·기준 바이트 비교·파일 교체 후 DB 기록 실패의 재시도를 구현했다.
외부 프로그램과의 완전한 원자적 CAS나 Windows 전원 장애 영속성을 보장하는 것은 아니다.

---

## 5. 검증 (E4)

Phase 1의 완료 조건 E4는 "편집 명세가 XMP 사이드카로 왕복"이다.

| 검증 | 결과 |
|---|---|
| 중립 명세 왕복 | ✅ |
| 값이 있는 명세 왕복 (노출 −1.75 / 대비 1.42) | ✅ 오차 < 1e-5 |
| 범위 전체에서 왕복 정밀도 (35개 조합) | ✅ |
| 실제 파일 왕복 — 저장 → 되읽기 → **현상 결과 바이트 일치** | ✅ |
| 다른 도구 XMP에서 노출 복원 | ✅ |
| 속성·요소 두 형태 읽기 | ✅ |
| 이름 경계 (접미사 오인 방지) | ✅ |
| XMP 아닌 입력 거부 / 아는 속성 없음 보고 | ✅ |
| 범위 벗어난 파일 값 클램프 | ✅ |
| 패킷 구조 준수 | ✅ |

초기 검증 당시 단위 테스트 14개와 `develop --save-xmp` / `--load-xmp`로 확인했다. 실제 파일 왕복에서
**현상 결과가 바이트 단위로 같다**는 것은 해당 파일·설정의 왕복 근거다. 외부 XMP
보존이나 충돌·복구 검증까지 포함하지 않는다. 현재 `xmp.rs`의 테스트는 15개다.

```bash
cargo run -p develop --features libraw --release -- <RAW> -o out.png \
    --exposure -0.75 --contrast 1.35 --save-xmp
cargo run -p develop --features libraw --release -- <RAW> -o out2.png \
    --load-xmp out.xmp
# out.png 와 out2.png 가 동일하다
```

---

## 6. 남은 것

- **네임스페이스 URI 확정** — 제품명과 함께 (§3.1). 출시 전 필수
- **향후 파라미터 확장** — 새 보정은 `pdev:` 정본을 먼저 정하고, 대응하는 Lightroom 필드가 있으면 §2 표에 사본 규칙을 추가한다
- **WB 켈빈 사본(`crs:Temperature/Tint`)** — 사이드카 기록기가 카메라 캘리브레이션을 받아야 한다
- **XMP를 RAW 파일에 내장하는 경로** — DNG는 XMP를 파일 안에 담을 수 있다. 사이드카가
  분실되는 문제를 줄이지만 원본 파일을 수정해야 하므로 논파괴 원칙과 충돌한다.
  현재 원본 읽기 전용 정책상 구현하지 않는다. 필요해지면 별도 판단한다
미지 필드 보존·충돌·원자적 저장·복구와 동명 파일 계약은 구현했다. 현재 저장 경계는
[카탈로그 저장 계약](catalog-storage.md#xmp-동기화-계약--03-c-통합)을 따른다. 후속 자유 곡선·그레이딩·마스크는
[ADR-0102](../adr/ADR-0102-버전별-자유-곡선과-선형-RGB-그레이딩.md)·[ADR-0114](../adr/ADR-0114-래스터-마스크-슬롯-참조와-GPU-표본화.md)의 확장 형식이다.
래스터 XMP는 격자 주소만 담으므로 다른 카탈로그로 sidecar만 옮겨서는 편집을 재현할 수 없다.


## 로드맵 04의 읽기 경로

studio와 `develop --load-xmp`는 카탈로그의 네임스페이스 검증 파서를 사용해 속성별
네임스페이스 선언이 있는 병합 XMP도 읽는다. core의 작은 파서는 자체 직렬화 왕복용으로
유지한다. `AdjustmentsV1`은 WB·구도 그룹 전체를 검증하며 손상된 벡터를 부분 적용하지 않는다.
카탈로그 파서는 알려진 속성이 없는 정상 XMP를 보존 가능한 중립 상태로 가져온다.

## 수동 노이즈 감소 (로드맵 30)

`pdev:DenoiseV1`은 밝기 강도·색 강도·세부 보존 순서의 세 유한 0..1 값을 저장한다.
필드 부재는 `[0,0,0.5]`이며 잘못된 길이/범위/NaN을 거부한다. 앱 소유 필드로 교체/해제하고
다른 네임스페이스의 속성/주체/주석 보존은 기존 계약을 따른다. 다른 현상기의 노이즈 감소
수치를 가져오거나 동일 렌더링을 약속하지 않는다. [ADR-0058](../adr/ADR-0058-수동-노이즈-감소와-원본-공간-재현.md).

## 수동 선명화

로드맵 31의 `pdev:SharpenV1`은 강도/정수 원본 반경/선형 휘도 문턱값 세 f32를 정확 왕복한다.
누락은 `[0,1,0]`이며 기본 그룹은 출력에서 생략한다. 카탈로그 파서는 소유 필드로 병합하고
비소유 XMP는 보존하며 잘못된 길이·범위·비유한 값을 거부한다. 타사 현상기 호환 값은 아니다.
