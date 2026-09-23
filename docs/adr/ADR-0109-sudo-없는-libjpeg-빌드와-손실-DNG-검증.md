# ADR-0109 — sudo 없는 libjpeg 빌드와 손실 DNG 검증

- 날짜: 2026-09-23
- 상태: 채택 (Linux 개발 빌드)
- 관련: [117](../roadmaps/roadmap_117.md), [ADR-0003](ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md), [OWNER-ACTIONS #2](../OWNER-ACTIONS.md#2-libjpeg-개발-패키지-설치)

## 배경

LibRaw는 libjpeg가 있어야 손실 압축 DNG(JPEG 타일)를 해독한다. 개발 머신에는 libjpeg 개발
패키지가 없고 `sudo apt`는 오너만 실행할 수 있어 손실 DNG가 "미검증"으로 남아 있었다.
코퍼스에도 손실 DNG 표본이 없었다.

## 결정

- `scripts/build-libjpeg.sh`가 libjpeg-turbo 3.1.2(버전·SHA-256 고정)를 `vendor/libjpeg-install`에
  **정적 라이브러리만** 설치한다. nasm이 없으므로 `WITH_SIMD=OFF`, Rust PIE 링크를 위해 PIC로 빌드한다.
- `build-libraw.sh`는 그 설치본이 있으면 헤더/라이브러리 경로를 configure에 넘긴다.
  검증기는 capabilities `0xd0`(zlib+jpeg+x3f), 금지 컴포넌트 없음을 확인했다.
- `crates/raw/build.rs`는 `libraw.pc`에 `-ljpeg`가 있으면 vendor 경로를 링크 검색 경로에 추가한다.
- raw.pixls.us(CC0)의 Adobe DNG Converter Canon 5D Mark III 손실/무손실 DNG를 코퍼스에 추가했다.
  회귀 검사는 libjpeg 빌드에서 해독·장면 범위를, 미포함 빌드에서 **오류 거부**를 확인한다.

## 검토한 대안

- 오너의 `sudo apt install libjpeg-turbo8-dev`를 계속 기다리기: 개발 검증이 막히므로 기각. 오너 조치는 선택으로 남긴다.
- 시스템 공유 라이브러리 링크: 실행 환경에 따라 LD 경로가 달라져 기각. 정적만 허용한다.
- 합성 손실 DNG 생성기: 실제 변환기 출력이 있어 불필요.

## 결과

Linux 개발 빌드는 실제 손실 DNG를 해독한다(5760×3840, 해독 402.6ms, SIMD 없음). 라이선스는
ADR-0003 D5에서 허용한 libjpeg이며 배포 고지 목록에 libjpeg-turbo(IJG/BSD-3/zlib)를 추가해야 한다.
Windows `cc` 소스 컴파일 경로는 아직 libjpeg를 링크하지 않으므로 Windows 빌드의 손실 DNG 지원은
미완료다. v1 지원 표는 바꾸지 않는다.
