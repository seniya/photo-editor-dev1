# ADR-0120 — 소스 컴파일 경로의 vendor libjpeg 연결

- 날짜: 2026-09-24
- 상태: 채택 (개발 빌드) · Windows 실행 확인 대기
- 관련: [roadmap_121](../roadmaps/roadmap_121.md) B1, [ADR-0109](ADR-0109-sudo-없는-libjpeg-빌드와-손실-DNG-검증.md),
  [ADR-0003](ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)

## 배경

Windows는 autotools를 쓸 수 없어 `crates/raw/build.rs`가 `cc`로 LibRaw를 소스에서 컴파일한다
(미리 빌드된 설치본이 없는 모든 환경이 같은 경로다). 이 경로는 libjpeg를 전혀 보지 않아 손실 압축
DNG를 풀 수 없었다. Linux는 ADR-0109로 해결했지만 그 방법(configure에 경로 전달)은 autotools 전용이다.

조사 중 기존 검사의 잘못된 가정도 드러났다. libjpeg 없는 LibRaw는 `identify` 단계에서 손실 DNG를
RAW가 아닌 것으로 표시한다(`NO_JPEG` → `is_raw = 0`, `LIBRAW_WARN_NO_JPEGLIB`). 그래서 **열기부터**
형식 미지원으로 거부된다. 그런데 photo-raw의 코퍼스 검사 셋(corpus 2·capture 1)과 studio 가져오기 검사 둘은 "메타데이터는
열린다", "15장이 모두 등록된다"를 전제했다. Windows 소스 빌드에 코퍼스를 두고 검사하면 다섯 개가 실패했을 것이다.

## 결정

- 소스 컴파일 경로는 `LIBJPEG_INSTALL_DIR`(기본 `vendor/libjpeg-install`)에 `include/jpeglib.h`와 정적
  라이브러리(`jpeg-static.lib`, `jpeg.lib`, `libjpeg.a` 중 하나)가 **모두 있을 때만** LibRaw에 `USE_JPEG`를
  정의하고 헤더 경로를 넘기며, LibRaw 다음 순서로 정적 링크한다. 시스템 경로는 보지 않는다 — 기계의 설치
  상태에 따라 산출물이 조용히 달라지면 배포 고지와 어긋난다. 빌드 경고에 `libjpeg 켬/끔`을 출력한다.
- 설치본의 생성·삭제를 감지하도록 가장 가까운 존재하는 조상을 `rerun-if-changed`로 감시한다(없는 경로
  감시가 매번 재빌드를 부르는 기존 함정 회피).
- Windows용 `scripts/build-libjpeg.ps1`: Linux와 같은 libjpeg-turbo 3.1.2(SHA-256 고정), 정적·SIMD 끔·
  TurboJPEG 끔. **`WITH_CRT_DLL=ON` 필수** — libjpeg-turbo 기본값은 정적 CRT(/MT)이고 Rust/cc는 /MD라 섞이면
  LNK2038로 깨진다. cmake는 PATH, 없으면 vswhere로 Visual Studio 내장 cmake를 찾는다. DLL 설치를 거부한다.
- v1 오너 시험 패키지(`package-studio.ps1`)는 `LIBJPEG_INSTALL_DIR`을 빈 폴더로 두어 **명시적으로 끈다.**
  손실 DNG는 v1 지원 범위 밖이고 고지 목록에 libjpeg가 없으므로 배포물을 바꾸지 않는다.
- 검사는 빌드 능력(`BuildInfo::supports_lossy_dng`)에 따라 기대를 나눈다. 없는 빌드는 손실 DNG가 열기에서
  `UnsupportedFormat`으로 거부됨을 확인하고, 코퍼스 전체 검사·가져오기 검사는 그 1장을 제외한 14장을 본다.

## 검토한 대안

- `cc`로 libjpeg-turbo 소스를 직접 컴파일: 3.x는 cmake가 생성하는 `jconfig.h`·`jconfigint.h`와 8/12/16비트
  변형 다중 컴파일이 필요해 build.rs가 상류 구성을 흉내 내야 한다. 버전마다 깨질 위험이 커 기각.
- `cmake` 크레이트 의존성 추가로 build.rs에서 빌드: 모든 LibRaw 빌드가 cmake를 요구하게 되어 기각.
  설치본이 없으면 이전 동작을 유지하는 선택형이 낫다.
- 시스템 libjpeg 자동 탐색: 산출물 재현성과 고지 일치를 해쳐 기각(ADR-0109와 같은 이유).
- 패키지에서도 켜기: 고지·지원 표·W6 판정 범위가 바뀌므로 v1에서는 기각. 켤 때는 고지 원문 추가와 지원 결정이 선행.

## 결과

Linux에서 Windows와 같은 소스 컴파일 경로를 강제해(미리 빌드된 LibRaw를 빈 폴더로 가림) 두 구성을 확인했다.
libjpeg 켬: 실제 Adobe 손실 DNG 해독, photo-raw 54개·studio 코퍼스 4개 통과. libjpeg 끔: 열기 거부 확인 후
같은 검사 통과. 기존 Linux 구성(autotools + vendor libjpeg)과 기본 구성도 통과했다.
Windows에서 스크립트 실행·MSVC 링크·해독은 아직 확인하지 않았다(오너 확인 항목). `pwsh`가 개발 머신에
없어 PowerShell 스크립트는 정적 검토만 했다.
