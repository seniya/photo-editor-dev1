# 서드파티 고지 (Third-Party Notices) — 초안

> 상태: **초안** · 최종 갱신: 2026-09-05 · 근거: [ADR-0003](../adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)
>
> 이 문서는 배포물에 포함될 고지문의 원본이다. 앱 내 라이선스 화면과 배포 패키지의
> 고지 파일은 이 내용을 반영해야 한다. 의존성이 추가·변경될 때마다 갱신한다.
>
> `libraw` 피처를 켠 앱은 이미 LibRaw를 링크한다. 아래는 배포 고지 **초안**이며,
> 타깃별 전이 의존성 원문·소스 수집 도구를 구현했다. Linux의 Windows 계획 목록은
> 08 재수집 기준 외부 160개이며 실제 Windows 배포물 대조와 법률 판정은 미완료다. [수집 범위](notice-inventory.md).
> 문서 정리는 법률 검토나 배포 준비 완료 판정을 대체하지 않는다.
> 미완료 조치는 [OWNER-ACTIONS #5·#6](../OWNER-ACTIONS.md)에 유지한다.

---

## 1. LibRaw

**사용 버전**: 0.22.2
**저작권**: Copyright (C) 2008-2025 LibRaw LLC (https://www.libraw.org, info@libraw.org)
**수령 라이선스**: **COMMON DEVELOPMENT AND DISTRIBUTION LICENSE (CDDL) Version 1.0**

LibRaw는 LGPL-2.1과 CDDL-1.0 중 하나를 선택해 사용할 수 있으며, 본 제품은 **CDDL-1.0을
선택하여** 수령·사용한다.

### 소스 코드 입수 안내 (CDDL 3.1 이행)

CDDL-1.0 제3.1조에 따라, 본 제품에 포함된 LibRaw의 소스 코드를 CDDL-1.0 조건으로
입수할 수 있다.

- 소스 입수 URL: `(배포 전 확정 — ADR-0003 후속 조치 #2)`
- 제공되는 것: 본 제품 빌드에 사용한 정확한 버전의 LibRaw 소스 전체 및 CDDL-1.0 사본
- 수정 사항: `(LibRaw 파일을 수정한 경우 패치 목록을 여기에 기재. 수정하지 않는 것이 원칙 — ADR-0003 D4)`

### 본 제품의 LibRaw 사용 범위

LibRaw는 RAW 파일에서 다음을 추출하는 용도로만 사용한다.

- 메타데이터 (카메라 모델, CFA 패턴, 프리뷰 목록. 촬영일·ISO·렌즈 등 EXIF 중립 모델 확장은 Phase 2 예정)
- 임베디드 썸네일 JPEG
- 센서 원시 데이터 및 캘리브레이션 정보 (black/white level, 화이트밸런스 계수, 컬러 매트릭스)

데모자이킹·톤매핑 등 현상 처리는 본 제품의 자체 GPU 파이프라인이 수행하며, LibRaw의
후처리 기능(`dcraw_process()`)은 사용하지 않는다.

### 빌드 구성

라이선스 정합성을 위해 아래 선택 컴포넌트를 **비활성**으로 빌드한다 (ADR-0003 D5).

| 컴포넌트 | 상태 | 비활성 이유 |
|---|---|---|
| RawSpeed | 비활성 | LGPL-2.1 유입 방지 |
| demosaic packs (GPL2/GPL3) | 비활성 | GPL 유입 방지 (0.19 이후 업스트림에서 폐기됨) |
| Adobe DNG SDK | 비활성 | 별도 라이선스 검토 필요 |
| GoPro GPR SDK | 비활성 | 제품 범위 밖, DNG SDK 선행 요구 |
| OpenMP | 비활성 | 후처리 미사용으로 불필요 |
| LCMS | 비활성 | 색 관리는 자체 파이프라인이 담당 |

선택 기능은 빌드 경로마다 다르다. 소스 직접 컴파일 구성(Windows 기본 경로)은
`capabilities=0x10`(X3F)이고, vendor libjpeg 설치본(`scripts/build-libjpeg.sh`·`.ps1`)이
있으면 libjpeg 비트(`0x80`)가 더해진다. Linux 개발 머신의 autotools 산출물은 vendor
libjpeg로 빌드한 `0xd0`(zlib + X3F + libjpeg)이다(ADR-0109). **v1 오너 시험 패키지
(`package-studio.ps1`)는 libjpeg를 명시적으로 끄고 빌드하므로 `0x10`이다.** 실제 배포
산출물에서 다시 확인한다.
Rust의 `jpeg-decoder`로 임베디드 JPEG을 읽는 것과 LibRaw의 libjpeg 기능은 별개다.

---

## 2. LibRaw에 포함된 서드파티 코드

LibRaw 배포물 자체가 아래 코드를 포함한다. 본 제품이 해당 기능을 호출하지 않더라도
바이너리에 포함되어 배포되므로 저작자 표시 의무가 발생한다.

### 2.1 dcraw

LibRaw uses code from dcraw.c — Dave Coffin's raw photo decoder.
dcraw.c is copyright 1997-2018 by Dave Coffin, dcoffin a cybercom o net.

LibRaw는 dcraw.c의 RESTRICTED 코드를 사용하지 않는다.

### 2.2 DCB demosaic / FBDD denoise

Copyright (C) 2010, Jacek Gozdz (cuniek@kft.umcs.lublin.pl)
Licensed under a BSD-like 3-clause license.

### 2.3 X3F library (Foveon 파일 언팩)

Copyright (c) 2010, Roland Karlsson (roland@proxel.se)
All rights reserved.
Licensed under a BSD-style license.

### 2.4 Adobe DNG SDK 1.4 (일부 코드)

Copyright (c) 2005 Adobe Systems Incorporated
Licensed under the MIT license.

---

## 3. 압축 라이브러리

### 3.1 zlib

zlib License. 활성화한 빌드에서 압축 DNG의 deflate 해제에 사용.
`(배포 시 실제 사용 버전과 저작권 문구를 원문에서 확인해 기재)`

### 3.2 libjpeg / libjpeg-turbo

IJG License (libjpeg-turbo는 추가로 BSD-3-Clause). 활성화한 빌드에서 손실 압축 DNG 디코딩에 사용.
개발 빌드는 vendor 설치본(libjpeg-turbo 3.1.2 정적)이 있을 때만 켜지며, v1 오너 시험 패키지는
끈 채로 빌드하므로 이 고지가 적용되지 않는다. 배포 빌드에 켜려면 `LICENSE.md`·`README.ijg` 원문과
IJG 요구 문구("based in part on the work of the Independent JPEG Group")를 고지에 추가한다.
`(배포 시 실제 사용 버전과 저작권 문구를 원문에서 확인해 기재)`

---

## 4. Rust 크레이트

이미 외부 크레이트를 사용한다. 주요 직접 의존성은 `wgpu` 27, `pollster` 0.4,
`egui`/`egui-wgpu`/`egui-winit` 0.33, `winit` 0.30, `png` 0.18, `rfd` 0.15,
`jpeg-decoder` 0.3 및 빌드 의존성 `cc` 1.2다. 이는 버전 요구 범위이며 정확한
해결 버전은 `Cargo.lock`, 활성 피처는 각 `Cargo.toml`을 기준으로 한다.

이 목록은 완전한 배포 고지가 아니다. 배포 타깃·피처별 전이 의존성까지 수집하고
각 라이선스 원문·저작권 문구를 포함해야 한다. 기존 계획의 `cargo about` 또는
`cargo deny` 활용은 아직 수행하지 않았다.

---

## 5. 배포 전 체크리스트

배포 패키지를 만들기 전 아래를 확인한다.

- [ ] 본 문서의 내용이 실제 빌드 구성과 일치하는가
- [ ] LibRaw 소스 입수 URL이 실제로 접근 가능한가 (CDDL 3.1)
- [ ] 해당 릴리스에 사용한 LibRaw 소스 tarball을 보존했는가
- [ ] 소스 배포물에 `LICENSE.CDDL` 사본이 포함되어 있는가
- [ ] LibRaw 파일을 수정했다면 패치가 소스 배포에 포함되고 기여자 고지가 삽입되었는가 (CDDL 3.2, 3.3)
- [ ] 앱 내 고지 화면에서 본 문서의 내용을 볼 수 있는가
- [ ] `LibRaw::capabilities()` 확인 결과에 RawSpeed / DNGSDK / GPRSDK가 없는가
- [ ] 새로 추가된 의존성 중 CDDL과 비호환(특히 GPL)인 것이 없는가
- [ ] EULA 문구가 CDDL 3.4·3.5와 충돌하지 않는가 (변호사 검토 항목)

## 6. 카탈로그 의존성 (03-A 추가)

`photo-catalog`은 `rusqlite` 0.40.2(bundled, backup)와 `tempfile` 3을 사용한다.
정확한 해결 버전은 Cargo.lock에 고정한다. rusqlite는 MIT, tempfile은 MIT 또는 Apache-2.0이며
bundled SQLite 소스는 libsqlite3-sys에 포함된다. Windows/Linux에 같은 소스를 빌드한다.
새 의존성을 포함한 타깃별 전체 고지와 SQLite 원문 포함은 기존 배포 전 체크리스트 대상이다.


03-C의 XML 구조/원문 범위 검증은 roxmltree 0.21.1(MIT 또는 Apache-2.0)을 사용한다.
정확한 버전은 Cargo.lock, 고지 원문은 해당 크레이트의 LICENSE-MIT/LICENSE-APACHE를 기준으로 한다.


03-D/E의 원본 내용 지문은 sha2 0.10.9를 사용한다. Cargo.lock에 새로 고정된 sha2,
digest 0.10.7, crypto-common 0.1.7, block-buffer 0.10.4, cpufeatures 0.2.17,
typenum 1.20.1은 각 Cargo.toml의 `MIT OR Apache-2.0`, generic-array 0.14.7은 `MIT`로
확인했다. 해당 라이선스/고지 원문은 배포물 전체 고지에 함께 포함한다. 원문 근거는 로컬
Cargo 레지스트리의 각 크레이트 LICENSE 파일이며 이 추가가 배포 검토 완료를 뜻하지 않는다.


## 7. JPEG 출력 (로드맵 04)

`jpeg-encoder` 0.7.1의 Cargo.toml은 `(MIT OR Apache-2.0) AND IJG`를 선언한다.
[MIT 원문](licenses/jpeg-encoder-0.7.1-mit.txt), [Apache 원문](licenses/jpeg-encoder-0.7.1-apache.txt),
[패키지 IJG 고지](licenses/jpeg-encoder-0.7.1-ijg.txt)를 수령한 크레이트에서 그대로 보존했다.
IJG 파일에는 Chromium에서 정리한 유래 설명도 포함되어 있으며 원문을 수정하지 않았다.

This software is based in part on the work of the Independent JPEG Group.

이 고지는 배포물에도 포함한다. JPEG 인코더는 로컬 CPU에서 실행하며 RAW·메타데이터를
외부로 전송하지 않는다. tempfile 3은 기존 의존성을 출력 파일의 안전한 공개에도 사용한다.
독립 JPEG 디코더는 테스트 의존성이다. 앱 내 전체 고지와 배포 검토는 기존 후속 범위를 유지한다.


## 8. 로드맵 06 타깃별 고지 묶음

실제 패키지는 `notices/inventory.json`, 패키지별 원문, 원본 `.crate`, Rust 라이브러리
저작권과 고지를 포함한다. egui 내장 폰트의 OFL/UFL 등도 수집하며 시스템 한글 폰트를
실행본에 새로 번들하지 않는다. [수집/보완/검증 범위](notice-inventory.md)와
[고정 원문 출처](notice-supplements.json)를 따른다. 기존 외부 배포 체크리스트는 별도 판정이다.
