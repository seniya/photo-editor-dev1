# ADR-0057: 선형 float 현상과 16-bit sRGB TIFF

- 날짜: 2026-09-10
- 상태: 채택 · 로드맵 29 개발·Linux 검증 완료

## 배경

RGBA8 출력은 센서 계조를 TIFF 컨테이너로 옮겨도 복원하지 못한다. 기존 JPEG/PNG 수학과
픽셀을 유지하면서 렌즈·구도·축소와 고정밀 출력의 저장/실패 경계를 연결해야 한다.

## 결정

공통 WGSL의 렌즈/외관/노출/톤/HSL/하이라이트/색역 맞춤 뒤 선형 RGB를 RGBA32Float에
기록한다. TIFF 경로만 마지막 전달 함수를 생략한다. CPU 원본 RGB32에 타일을 합성하고,
EXIF/구도 gather·선형 면적 평균(f64 누산) 뒤 sRGB 전달 함수와 round/clamp로 RGB16을 만든다.
색역·화이트는 sRGB/Rec.709 D65, 값은 SDR 0~1이다. 렌즈 밖은 불투명 검정,
기존 구도 표본 정책을 유지한다. alpha/HDR/광색역/인쇄 proof 지원으로 해석하지 않는다.

무압축 Classic TIFF RGB16 unsigned, chunky, orientation=1, 행 단위 strip과 고정 sRGB ICC를
기록한다. tiff 0.11.3(MIT), 기본 압축 의존성 비활성화를 채택한다. 새 quick-error는 MIT/Apache-2.0 선택이며 MIT로 고지한다.
프로파일은 Little CMS의 표준 생성 API로 만들었고 내부 copyright는 자유 사용을 명시한다.
원본 메타/GPS는 추가하지 않는다. workspace v5/재현 v3에서 `Tiff16`을 허용하고 이전
버전에서는 거부한다. 비트 깊이/색 표현을 형식에 고정해 모순된 옵션 조합을 없앤다.

논리 작업 예산은 TIFF 전용 1GiB(센서+RGB32+64MiB scratch)이며 기존 8-bit의 768MiB와
구분한다. 512 이하 타일, upload 중복/texture/readback 사전 검사와 한 행 인코딩을 사용한다.
한 변 65535, Classic TIFF 4GiB 제한을 사전 검사한다. 임시 파일·sync·noclobber 공개로
취소/저장 실패/동명 경합에서 기존 파일을 유지하며 기존 일괄 worker/retry 스냅숏을 재사용한다.

## 검토한 대안

- RGBA8→RGB16 확대: 이미 잃은 계조를 보존하지 못해 기각.
- RGBA16Float: 16-bit 정수 전 범위 정밀도에 못 미치는 mantissa로 기각.
- 전체 출력 RGB16 추가 할당: 대형 입력의 peak 증가. 행 스트리밍 선택.
- libtiff C 바인딩: 별도 native 배포/빌드 의존성이 필요하여 Rust tiff 선택.
- 자체 TIFF writer: 작은 포맷이어도 offset/IFD 유지보수 부담 때문에 채택하지 않음.
- 임의 ICC/광색역: 정본 수학·색역 검증 확대가 필요하여 이번 범위에서 보류.

## 결과와 검증

60MP CFA는 논리 예산 안에서 출력 가능하지만 더 큰 원본/다채널 센서는 축소 요청이어도
거부할 수 있다. 논리 예산은 프로세스 RSS 또는 전체 GPU 메모리 상한이 아니다.
독립 디코더·CPU 계조/면적 기준·GPU 기존 출력 대조·실제 RAW 저장/재현·Linux 화면을 검증하고,
Windows 외부 앱 ICC/16-bit 인식과 D3D12 결과는 오너 검증으로 구분한다.

## 근거

- [tiff strip encoder API](https://docs.rs/tiff/0.11.3/tiff/encoder/struct.ImageEncoder.html)
- [ICC sRGB 명세](https://registry.color.org/rgb-registry/files/sRGB.pdf)
- [Little CMS 공개 구현](https://github.com/mm2/Little-CMS)

실제 결과는 [29 검증](../validation/tiff-export.md)에 기록했다.
