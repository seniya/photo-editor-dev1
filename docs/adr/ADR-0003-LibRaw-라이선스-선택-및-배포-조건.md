# ADR-0003 — LibRaw 라이선스 선택(CDDL-1.0) 및 배포 조건

- **상태**: 채택 (Accepted) — 단, §5의 법률 검토 권고를 조건으로 함
- **일자**: 2026-09-02
- **관련 문서**: [project.md](../product/project.md) §5 · [roadmap_01.md](../roadmaps/roadmap_01.md) W2 / R1 · [ADR-0002](ADR-0002-저장소-및-크레이트-구조.md)
- **검토 대상**: LibRaw 0.22.2 (2026-07-16 릴리스, 최신)

> ⚠️ 이 문서는 라이선스 원문을 직접 읽고 정리한 **엔지니어링 판단**이다. 법률 자문이 아니다. 상용 배포 개시 전에 §5의 권고에 따라 변호사 검토를 받는다.

> **2026-09-05 적용 범위 정리**: CDDL 선택과 배포 전 고지·소스 제공·법무 검토 원칙은 유지한다. D5의 활성은 허용/목표 구성이며 실제 링크 구성은 다르다: Linux 기록은 zlib+X3F(0x50), 소스 직접 컴파일은 X3F(0x10), libjpeg는 미포함이다. FFI는 ADR-0004의 좁은 심을 채택했다. 아래 초기 조사·예시를 현재 의존성 목록으로 사용하지 않는다.
> 현재 사실: [STATUS](../STATUS.md) · 후속 계획: [roadmap_03](../roadmaps/roadmap_03.md).

---

## 1. 배경 (Context)

roadmap_01은 "LibRaw CDDL 조건이 상용 배포에 부적합으로 판명"되는 것을 **R1, 치명 등급** 리스크로 등재했다. 이 판정이 부정적으로 나오면 이후 모든 작업이 무의미해지므로 W2의 최우선 항목으로 배치했다.

`project.md` §5는 LibRaw를 1순위 디코더로 두면서 "CDDL 선택 시 상용 배포에 유리"라고 적었으나, 이는 **검증되지 않은 전제**였다. 본 ADR은 라이선스 원문을 직접 읽어 그 전제를 확인한다.

### 1.1 검토한 1차 자료

모두 LibRaw 공식 저장소(`github.com/LibRaw/LibRaw`, master)에서 직접 받아 읽었다.

| 파일 | 내용 |
|---|---|
| `COPYRIGHT` | 라이선스 선택 조항, 내장 서드파티 코드 목록 |
| `LICENSE.CDDL` | CDDL-1.0 전문 (16,906 bytes) |
| `LICENSE.LGPL` | LGPL-2.1 전문 (24,389 bytes) |
| `README.demosaic-packs` | GPL 데모자이크 팩의 현재 상태 |
| `README.RawSpeed.txt` | RawSpeed 연동 조건 |
| `README.DNGSDK.txt` | Adobe DNG SDK 연동 조건 |
| `README.GoPro.txt` | GPR SDK 연동 조건 |
| `INSTALL` | 빌드 옵션 (OpenMP, LCMS 등) |

---

## 2. 결정 (Decision)

### D1. LibRaw를 **CDDL-1.0**으로 수령하여 사용한다

`COPYRIGHT` 원문은 선택권을 명시한다.

> LibRaw is free software; you can redistribute it and/or modify it under the terms of the **one of two licenses as you choose**:
> 1. GNU LESSER GENERAL PUBLIC LICENSE version 2.1
> 2. COMMON DEVELOPMENT AND DISTRIBUTION LICENSE (CDDL) Version 1.0

선택은 수령자의 일방적 행위이며 **LibRaw LLC에 통지하거나 승인받는 절차는 없다.** 우리 배포물의 고지 파일에 "CDDL-1.0 조건으로 수령하여 사용한다"고 기재하는 것으로 선택이 표시된다.

### D2. 정적 링크를 포함한 상용 독점 배포가 가능하다 — R1 해소

이것이 본 ADR의 핵심 결론이다. 근거는 CDDL이 **파일 단위(file-scoped) 약한 카피레프트**라는 점이다.

**1.9 Modifications** 정의:
> A. Any file that results from an addition to, deletion from or modification of the contents of a file containing Original Software or previous Modifications; B. Any new file that contains any part of the Original Software or previous Modification; or C. Any new file that is contributed or otherwise made available under the terms of this License.

즉 Modifications는 **"LibRaw 파일을 고친 것"과 "LibRaw 코드 일부를 포함하는 새 파일"뿐**이다. 우리가 처음부터 작성한 Rust 파일은 LibRaw 코드를 담지 않으므로 Modifications가 아니고, 따라서 Covered Software(1.3)도 아니다.

**3.6 Larger Works**가 이를 명시적으로 허용한다:
> You may create a Larger Work by combining Covered Software with other code not governed by the terms of this License and distribute the Larger Work as a single product. In such a case, You must make sure the requirements of this License are fulfilled for the Covered Software.

**3.5 Distribution of Executable Versions**는 실행 형태의 라이선스를 자유롭게 정할 수 있게 한다:
> You may distribute the Executable form of the Covered Software under the terms of this License **or under the terms of a license of Your choice**, which may contain terms different from this License, provided that You are in compliance with the terms of this License and that the license for the Executable form does not attempt to limit or alter the recipients rights in the Source Code form...

CDDL에는 LGPL과 달리 "링크로 인한 2차적 저작물" 이론이 없다. 정적 링크 여부가 의무를 바꾸지 않으며, 의무는 **LibRaw 파일 자체**에만 걸린다. 따라서 우리 애플리케이션은 독점 라이선스(영구 라이선스 판매)로 배포할 수 있다.

### D3. 이행해야 하는 의무 — 5개

| # | 의무 | 근거 | 이행 방법 |
|---|---|---|---|
| O1 | LibRaw **소스 코드를 CDDL 조건으로 입수 가능하게** 제공 | 3.1 | 빌드에 사용한 정확한 버전의 LibRaw 소스 tarball을 공개 URL에 호스팅 |
| O2 | 소스 배포 시 **CDDL 사본 동봉** | 3.1 | 소스 tarball에 `LICENSE.CDDL` 포함 |
| O3 | 실행 형태 수령자에게 **소스 입수 방법 안내** | 3.1 | 앱 내 고지 화면과 배포 패키지의 고지 파일에 URL 명시 |
| O4 | LibRaw 파일을 수정했다면 그 **수정분을 CDDL로 공개**하고 기여자 고지 삽입 | 3.2, 3.3 | 패치 파일을 소스 배포에 포함 (아래 D6 참조) |
| O5 | **저작권·특허·상표 고지와 기여자 표시를 제거·변경하지 않음** | 3.3 | 고지 파일에 원문 유지 |

3.1 원문:
> Any Covered Software that You distribute or otherwise make available in Executable form must also be made available in Source Code form and that Source Code form must be distributed only under the terms of this License. You must include a copy of this License with every copy of the Source Code form... You must inform recipients of any such Covered Software in Executable form **as to how they can obtain such Covered Software in Source Code form in a reasonable manner on or through a medium customarily used for software exchange.**

주의할 점은 O1이 요구하는 것이 **우리 애플리케이션의 소스가 아니라 LibRaw의 소스**라는 것이다. 이 구분이 CDDL을 상용 배포에 쓸 수 있게 하는 지점이다.

### D4. LibRaw는 수정하지 않는 것을 원칙으로 한다

LibRaw 파일을 고치면 그 파일이 Modifications가 되어 O4가 발생한다. 의무 자체는 감당 가능하지만(패치 공개), 업스트림 버전을 올릴 때마다 패치를 재적용해야 하는 유지 비용이 더 큰 문제다.

따라서 **바닐라 LibRaw를 그대로 빌드**하고, 우리가 필요한 동작은 Rust 측 래퍼(`photo-raw`)에서 구현한다. 부득이 패치가 필요하면 그 패치를 소스 배포에 포함하고 기여자 고지를 넣는다.

### D5. 빌드 구성으로 라이선스 오염을 차단한다

LibRaw는 선택 컴포넌트를 켜면 **다른 라이선스가 유입된다.** 이는 CDDL 선택만으로 해결되지 않는 별개의 위험이며, 빌드 플래그로 통제해야 한다.

| 컴포넌트 | 라이선스 | 결정 | 이유 |
|---|---|---|---|
| **RawSpeed v1** (`CFLAGS_RAWSPEED`) | **LGPL-2.1** | ❌ **비활성** | LGPL이 유입되면 CDDL 선택의 이점이 사라진다. `README.RawSpeed.txt`는 지원 버전이 "really outdated"이며 최신 버전은 "not stable enough for production"이라고도 적고 있어, 기능상 이점도 크지 않다 |
| **RawSpeed v3** (`LIBRAW_CAPS_RAWSPEED3`) | **LGPL-2.1** | ❌ **비활성** | 실측 중 발견한 항목. 0.22.2에는 `LIBRAW_CAPS_RAWSPEED3`와 `LIBRAW_CAPS_RAWSPEED_BITS`가 추가되어 있다. 실체는 `darktable-org/rawspeed`(LGPL-2.1)이므로 v1과 동일하게 배제한다. Huffman 압축 파일(CR2, NEF)에서 수십 % 빠르다는 이점이 있으나, `RawSpeed3/README.md`는 소스가 "constantly changing"이고 유지관리자가 서드파티 패치를 "extremely reluctant to accept" 한다고 밝혀 의존 위험이 크다 |
| **demosaic packs** | GPL-2 / GPL-3 | ❌ **비활성** | 독점 배포와 양립 불가. 다만 실질적 위험은 없다고 확인됐다 — `README.demosaic-packs`에 따르면 0.19 이후 **폐기(abandoned)** 되었고, 실측 결과 0.22.2에는 `LIBRAW_CAPS_DEMOSAICSGPL2/3` **상수 자체가 존재하지 않는다** |
| **Adobe DNG SDK** (`USE_DNGSDK`) | Adobe 자체 라이선스 | ⏸ **보류** | 8bit DNG·JpegXL 압축·Enhanced DNG 등 희귀 변종에만 필요. LibRaw 자체로 "most common DNG formats"를 처리한다. 필요성이 확인되면 별도 ADR로 라이선스를 검토한다 |
| **GPR SDK** (`USE_GPRSDK`) | GoPro / Adobe 혼합 | ❌ **비활성** | GoPro GPR 파일은 제품 범위 밖이며, `USE_DNGSDK`를 선행 요구해 위험을 중첩시킨다 |
| **OpenMP** (`--enable-openmp`, 기본 켜짐) | libgomp: GPLv3 + Runtime Exception | ❌ **비활성** | 주로 후처리(`dcraw_process`) 병렬화에 쓰이며, 우리는 후처리를 사용하지 않으므로 이득이 없다. Runtime Exception으로 배포는 가능하나 컴파일러별 조건을 따져야 하는 복잡도를 애초에 만들지 않는다 |
| **LCMS** (`--enable-lcms`, 기본 켜짐) | MIT | ❌ **비활성** | 색 관리는 자체 GPU 파이프라인의 책임이다(ADR-0005 예정). 라이선스 문제는 없으나 불필요한 의존성이다 |
| **examples** | — | ❌ **비활성** | 배포물에 불필요 |
| **X3FTOOLS** (`-DUSE_X3FTOOLS`) | BSD 스타일 (Roland Karlsson) | ✅ **활성** | Foveon(X3F) 파일 지원. 허용적 라이선스라 CDDL 선택과 충돌하지 않으며, 저작자 표시 의무는 D6에 이미 반영되어 있다. 켜지 않으면 Sigma 카메라 파일을 **아예 열 수 없다**(실측). 지원 카메라 수가 1258 → 1274로 늘어난다 |
| **zlib** | zlib License (허용적) | ✅ **활성** | 압축 DNG의 deflate 해제에 필요 |
| **libjpeg / libjpeg-turbo** | IJG / BSD-3 (허용적) | ✅ **활성** | 손실 압축 DNG 디코딩에 필요 |

권고 configure 옵션:

```bash
./configure \
  --disable-openmp \
  --disable-lcms \
  --disable-examples \
  CPPFLAGS="-DUSE_X3FTOOLS"
# RawSpeed / DNG SDK / GPR SDK 관련 플래그는 일절 지정하지 않는다
```

빌드 산출물의 컴포넌트 구성은 `LibRaw::capabilities()` 반환값으로 런타임 검증이 가능하다. CI에서 이를 확인해 의도하지 않은 컴포넌트가 섞이는 것을 막는다(후속 조치 #4).

### D6. 내장 서드파티 코드에 대한 저작자 표시를 이행한다

`COPYRIGHT`에 따르면 LibRaw 자체가 여러 서드파티 코드를 포함한다. 모두 허용적 라이선스이지만 **저작자 표시 의무**가 있다.

| 코드 | 저작권자 | 라이선스 |
|---|---|---|
| dcraw.c 파생 코드 | Dave Coffin (1997–2018) | dcraw 조건. LibRaw는 "do not use RESTRICTED code from dcraw.c"라고 명시 |
| DCB demosaic, FBDD denoise | Jacek Gozdz (2010) | BSD 유사 3-clause |
| X3F library (Foveon 언팩) | Roland Karlsson (2010) | BSD 스타일 |
| Adobe DNG SDK 1.4 일부 | Adobe Systems (2005) | MIT |
| LibRaw 본체 | LibRaw LLC (2008–2025) | CDDL-1.0 (우리 선택) |

DCB/FBDD는 데모자이킹·노이즈 제거 코드로 우리가 호출하지 않지만, 바이너리에 컴파일되어 포함되므로 표시 의무는 그대로 발생한다. "사용하지 않는다"와 "배포하지 않는다"는 다르다.

이행 산출물로 `docs/legal/third-party-notices.md`를 작성했다. 배포 시 이 내용을 앱 내 고지 화면과 패키지 고지 파일에 반영한다.

### D7. `dcraw_process()` 미사용 원칙이 라이선스 측면에서도 정당화된다

`project.md` §5는 아키텍처 이유(자체 GPU 파이프라인)로 `dcraw_process()` 미사용을 정했다. 라이선스 검토 결과 이 결정은 부수적 이득도 있음이 확인됐다.

- 후처리 경로를 쓰지 않으므로 OpenMP를 끌 수 있다 (D5)
- 데모자이크 팩(GPL)을 켜야 할 유인이 원천적으로 없다
- LCMS 색 관리를 쓰지 않으므로 의존성이 줄어든다

흥미롭게도 LibRaw 팀 스스로 같은 방향을 말한다. `README.demosaic-packs` 원문:
> we (LibRaw team) focused on RAW decode and metadata extraction, but not on postprocessing (demosaic, noise suppression, etc).

우리가 LibRaw를 "추출기로만 쓴다"는 설계는 업스트림의 자기 인식과 일치한다.

---

## 3. 검토한 대안 (Alternatives Considered)

### A1. LGPL-2.1로 수령

LibRaw가 제시하는 다른 선택지다. 정적 링크 시 LGPL-2.1 §6이 아래 중 하나를 요구한다.

> a) ... with the complete machine-readable "work that uses the Library", as object code and/or source code, **so that the user can modify the Library and then relink** to produce a modified executable...
> b) Use a suitable shared library mechanism for linking with the Library...

즉 **동적 링크(6b)로 가거나, 재링크 가능한 오브젝트 코드를 제공(6a)** 해야 한다. 추가로 §6은 배포 조건이 "modification of the work for the customer's own use and reverse engineering for debugging such modifications"를 허용해야 한다고 요구하는데, 이는 통상적인 상용 EULA의 리버스 엔지니어링 금지 조항과 충돌한다.

- **장점**: 동적 링크만 지키면 의무가 명확하고, 오픈소스 생태계에서 익숙하다.
- **단점**: Windows 배포에서 DLL을 별도 관리해야 하고(단일 실행 파일 배포가 어려워짐), EULA 문구를 LGPL §6에 맞춰 조정해야 한다. 오브젝트 코드 제공(6a)은 사실상 채택 불가다.
- **기각 이유**: CDDL이 동일 목적을 더 낮은 제약으로 달성한다. 정적 링크와 통상적 EULA를 모두 유지할 수 있다.

### A2. rawler (Rust 네이티브)로 전환

- **장점**: Rust 네이티브라 FFI가 불필요하고 개발 경험이 최상이다.
- **단점**: **LGPL-2.1 only** — CDDL 선택지가 없어 A1의 제약을 그대로 받는다. 게다가 프로젝트 스스로 alpha / API unstable을 공식 경고한다.
- **기각 이유**: 라이선스 유연성이 없고 안정성 경고가 있다. `RawDecoder` 추상화를 유지해 2순위 후보로 남긴다.

### A3. Adobe DNG SDK를 처음부터 포함

- **장점**: 희귀 DNG 변종(8bit, JpegXL, Enhanced DNG)까지 커버 범위가 넓어진다.
- **단점**: Adobe 자체 라이선스를 별도 검토해야 하고, `README.DNGSDK.txt`가 밝히듯 카메라에서 직접 나오는 파일이 아니라 "일부 처리 소프트웨어가 중간 형식으로 만든" 희귀 케이스다. GPR SDK 연동은 패치를 여러 개 손으로 적용해야 하는 수준으로 복잡하다.
- **기각 이유**: 비용 대비 효용이 낮고 새 라이선스 위험을 들여온다. W3 카메라 매트릭스에서 실제 실패 케이스가 확인되면 그때 별도 ADR로 판단한다.

### A4. 자체 RAW 디코더 개발

- **장점**: 라이선스 위험이 0이 되고 완전한 통제권을 얻는다.
- **단점**: 카메라 모델별 포맷 리버스 엔지니어링은 수년 단위 작업이다. LibRaw가 2008년부터 축적한 커버리지를 재현하는 것은 Phase 0~1 범위를 압도한다.
- **기각 이유**: 규모가 프로젝트를 삼킨다. 다만 특정 브랜드에서 LibRaw가 실패하면 그 브랜드만 자체 구현하는 부분적 접근은 남겨둔다.

---

## 4. 예상되는 결과 (Consequences)

### 긍정적

- **R1(치명)이 해소됐다.** CDDL-1.0으로 정적 링크 + 독점 상용 배포가 가능하다. `project.md`의 영구 라이선스 판매 모델과 충돌하지 않는다.
- 단일 실행 파일 배포가 가능해 Windows 패키징이 단순해진다.
- 통상적인 상용 EULA를 유지할 수 있다 (LGPL §6의 리버스 엔지니어링 허용 요구를 받지 않음).
- 이행 의무가 **문서·호스팅 작업**으로 한정된다. 코드 구조나 아키텍처를 바꿀 필요가 없다.
- LibRaw를 추출기로만 쓰는 설계가 라이선스 관점에서도 유리함이 확인됐다 (D7).

### 부정적 / 감수하는 비용

- **소스 호스팅 의무가 영구적으로 남는다.** 제품이 팔리는 동안 해당 버전의 LibRaw 소스를 계속 입수 가능하게 유지해야 한다(O1). 버전을 올릴 때마다 그 버전의 소스도 함께 보존해야 하므로, 릴리스 프로세스에 포함시켜야 한다.
- **CDDL은 GPL과 비호환이다.** 향후 GPL 라이브러리를 도입하면 LibRaw와 함께 배포할 수 없다. 의존성 추가 시 라이선스 확인이 상시 필요하다.
- **특허 보복 조항(6.2)이 있다.** 우리가 LibRaw LLC나 기여자를 상대로 특허 침해를 주장하면 60일 후 권리가 소멸한다. 실무상 문제될 가능성은 낮지만 사실로 기록한다.
- **위반 시 30일 치유 기간(6.1)** 이후 라이선스가 자동 종료된다. 다만 종료 전에 유효하게 부여된 최종 사용자 라이선스는 존속한다(6.3). 고지 누락 같은 실수가 곧바로 치명적 결과로 이어지지는 않으나, 방치하면 그렇게 된다.
- **빌드 구성이 라이선스 준수의 일부가 된다.** 누군가 편의를 위해 OpenMP나 RawSpeed를 켜면 그 순간 라이선스 상태가 바뀐다. 사람의 주의력에 맡기지 않도록 CI 검증이 필요하다(후속 조치 #4).
- **보증 부인(5)·책임 제한(7)** 으로 LibRaw 측 보증은 전무하다. 우리가 고객에게 보증을 제공한다면 그것은 전적으로 우리 부담이며, LibRaw 측이 제공하는 것처럼 오인시켜서는 안 된다(3.4).

---

## 5. 법률 검토 권고

본 ADR은 라이선스 원문에 근거한 엔지니어링 판단이며 법률 자문이 아니다. 다음 시점에 변호사 검토를 받는 것을 권고한다.

- **상용 배포(유료 판매) 개시 전** — 필수. 특히 EULA 문구와 CDDL 3.4·3.5의 정합성, O1 소스 제공 방식의 적법성
- Adobe DNG SDK 도입을 결정하는 시점 — 새 라이선스 검토 필요
- 제품에 서드파티 라이브러리를 추가할 때마다 — CDDL 비호환(특히 GPL) 여부 확인

검토 요청 시 본 문서와 `docs/legal/third-party-notices.md`를 함께 제출하면 사실관계 확인 시간을 줄일 수 있다.

---

## 6. 후속 조치 (Action Items)

| # | 조치 | 시점 |
|---|---|---|
| 1 | `docs/legal/third-party-notices.md` 작성 | **완료** (본 ADR과 함께) |
| 2 | LibRaw 0.22.2 소스 tarball 보관 및 공개 호스팅 위치 확정 | 첫 배포 전 |
| 3 | 빌드 스크립트에 D5의 configure 옵션 고정 | **완료** — `scripts/build-libraw.sh` |
| 4 | `LibRaw::capabilities()`로 RawSpeed/DNGSDK/GPRSDK 미포함을 기계적으로 검증 | **완료** — 빌드 스크립트에 내장, 위반 시 빌드 실패. CI 편입은 W2 잔여 |
| 5 | `photo-raw`에 LibRaw FFI 바인딩 추가 (아래 §7 참조) | W2 |
| 6 | 앱 내 라이선스 고지 화면 구현 | Phase 3~4 |
| 7 | 상용 배포 전 변호사 검토 | Phase 4 이전 |
| 8 | 릴리스 체크리스트에 "해당 버전 LibRaw 소스 보존" 항목 추가 | Phase 4 |

---

## 7. 실측 검증 결과 (2026-09-02, BENCH-A)

라이선스 판단이 이론에 그치지 않도록, D5의 구성으로 실제 빌드하고 결과를 확인했다.

### 7.1 빌드

릴리스 tarball에는 `configure`가 이미 생성되어 있어 autotools가 필요 없었다. 정적 라이브러리 빌드에 성공했다.

```
소스   : https://www.libraw.org/data/LibRaw-0.22.2.tar.gz
SHA256 : de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa
구성   : --disable-openmp --disable-lcms --disable-examples --enable-static --disable-shared
산출물 : libraw.a (10.9 MB)
```

이 체크섬은 CDDL 3.1의 소스 제공 의무 이행 시 배포한 바이너리와 소스의 동일성을 증명하는 값이므로 `scripts/build-libraw.sh`에 상수로 고정했다.

### 7.2 `LibRaw::capabilities()` 실측

```
LibRaw 0.22.2-Release / capabilities=0x00000050 / cameras=1274

  RAWSPEED       off   ← LGPL-2.1 유입 없음
  RAWSPEED3      off   ← LGPL-2.1 유입 없음
  RAWSPEED_BITS  off
  DNGSDK         off   ← Adobe 라이선스 유입 없음
  GPRSDK         off
  X3FTOOLS       ON    ← BSD 스타일 (허용, 표시 의무는 D6)
  ZLIB           ON    ← zlib License (허용)
  JPEG           off   ← libjpeg 미설치 상태
```

`capabilities`에 켜진 비트가 ZLIB과 X3FTOOLS뿐이라는 것은 **라이선스 위험 컴포넌트가 하나도 링크되지 않았음**을 바이너리 스스로 증명한 것이다. 문서나 기억이 아니라 산출물이 근거다.

지원 카메라 1274종은 이 구성만으로도 `project.md`가 요구하는 커버리지의 출발점이 된다는 뜻이다. 실제 디코딩 성공 여부는 [카메라 매트릭스](../validation/camera-matrix.md)에서 검증했다 — 11개 브랜드 13개 파일 중 10개가 센서 데이터까지 완주했다.

### 7.3 확인된 제약: libjpeg 부재

현재 `JPEG=off`다. 개발 머신에 `libjpeg-dev`가 없어 configure가 `libjpeg not found` 경고를 냈다. 이로 인해 **손실 압축 DNG를 디코딩할 수 없다.**

라이선스 문제는 아니다(IJG/BSD는 허용적). 그러나 W3 카메라 매트릭스의 필수 케이스에 "압축 DNG"가 포함되어 있어, W3 착수 전에 `libjpeg-dev`를 설치하고 재빌드해야 한다. 빌드 스크립트가 이 상태를 경고로 출력하도록 해 두었다.

### 7.4 빌드 스크립트

`scripts/build-libraw.sh`가 위 과정을 재현 가능하게 고정한다. 이 스크립트의 목적은 편의가 아니라 **준수**다.

1. 버전과 SHA256을 상수로 고정하고 다운로드 후 체크섬을 검증한다
2. D5의 configure 옵션을 적용한다 (RawSpeed/DNGSDK/GPRSDK 플래그는 아예 지정하지 않는다)
3. 빌드 후 `LibRaw::capabilities()`를 읽어 금지 컴포넌트가 켜져 있으면 **빌드를 실패시킨다**
4. CDDL 3.1 이행에 필요한 소스 경로와 체크섬을 출력한다

3번이 R10(빌드 구성 실수로 인한 라이선스 오염)에 대한 실질적 대응이다. 사람이 기억해야 하는 규칙을 기계가 검사하는 규칙으로 바꿨다.

---

## 8. 부록 — Rust 바인딩 후보 조사

W2의 다음 작업(FFI 바인딩)을 위해 crates.io를 조사한 결과다. **바인딩 크레이트의 라이선스는 LibRaw 자체의 라이선스와 별개**이므로 둘 다 확인해야 한다.

| 크레이트 | 최신 | 라이선스 | 최종 갱신 | 판단 |
|---|---|---|---|---|
| `libraw-rs` / `libraw-rs-sys` | 0.0.4 (LibRaw 0.20.1) | MIT / Apache-2.0 | 2021-02 | 다운로드 수는 가장 많으나 **5년간 미갱신**, LibRaw 0.20.1 기준으로 현재 0.22.2와 격차가 크다 |
| `rsraw` / `rsraw-sys` | 0.1.1 | MIT | 2026-03 | 가장 최근. 라이선스도 문제없으나 채택 사례가 적다 |
| `libraw_rs_vendor` | 1.0.0 (LibRaw 0.21.1) | LGPL-2.1-only OR CDDL-1.0 | 2023-08 | 벤더링 크레이트. **라이선스 표기가 LibRaw와 동일한 이중 라이선스**로 되어 있어 CDDL 선택이 그대로 가능 |

**권고**: 기존 크레이트에 의존하기보다 **`bindgen`으로 직접 바인딩을 생성**하는 방향을 우선 검토한다. 이유는 세 가지다.

1. 후보 크레이트 모두 LibRaw 버전이 뒤처져 있고(0.20.1 / 0.21.1), 우리는 최신 0.22.2의 카메라 커버리지가 필요하다.
2. 우리가 쓰는 API는 `open_file` / `unpack_thumb` / `unpack` 및 캘리브레이션 필드 접근으로 좁다. 전체 API를 감싼 크레이트의 표면은 오히려 부담이다.
3. `dcraw_process()`를 **의도적으로 노출하지 않는** 래핑이 필요하다(ADR-0004 예정). 남의 크레이트를 쓰면 이 제약을 강제할 수 없다.

빌드 구성(D5)을 우리가 통제해야 한다는 점도 직접 바인딩을 지지한다. 벤더링 크레이트는 자체 빌드 스크립트로 configure 옵션을 정하므로, 라이선스 오염 차단을 우리 손에 두기 어렵다.

최종 판단은 W2에서 실제 바인딩을 시도한 뒤 ADR-0004에 기록한다.
