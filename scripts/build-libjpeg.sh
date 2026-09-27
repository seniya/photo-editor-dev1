#!/usr/bin/env bash
#
# libjpeg-turbo 빌드 스크립트 — 손실 압축 DNG 디코딩에 필요한 libjpeg를
# **sudo 없이** 저장소의 vendor/ 아래에 정적 라이브러리로 설치한다.
#
# 개발 머신은 시스템 패키지(libjpeg-turbo8-dev)를 설치할 수 없으므로
# (OWNER-ACTIONS #2), LibRaw와 같은 방식으로 소스에서 빌드한다.
# 이후 ./scripts/build-libraw.sh 를 다시 실행하면 이 설치본을 찾아 jpeg=on으로 빌드한다.
#
# 라이선스: libjpeg-turbo는 IJG + 수정 BSD-3 + zlib 라이선스다. ADR-0003 D5에서
# libjpeg는 "활성" 허용 대상으로 승인했다. 배포 고지는 LICENSE.md/README.ijg를 따른다.
#
# 사용법:
#   ./scripts/build-libjpeg.sh [설치_경로]
#
# 기본 설치 경로: ./vendor/libjpeg-install

set -euo pipefail

# ─── 설정 ───────────────────────────────────────────────────────────────────
# 버전과 체크섬을 고정한다. 체크섬은 2026-09-23 GitHub 릴리스 tarball에서 처음 받은 값이다.
readonly JPEG_VERSION="3.1.2"
readonly JPEG_SHA256="8f0012234b464ce50890c490f18194f913a7b1f4e6a03d6644179fa0f867d0cf"
readonly JPEG_URL="https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/${JPEG_VERSION}/libjpeg-turbo-${JPEG_VERSION}.tar.gz"

readonly REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly PREFIX="${1:-${REPO_ROOT}/vendor/libjpeg-install}"
readonly WORK_DIR="${REPO_ROOT}/vendor/build"
readonly TARBALL="${WORK_DIR}/libjpeg-turbo-${JPEG_VERSION}.tar.gz"
readonly SRC_DIR="${WORK_DIR}/libjpeg-turbo-${JPEG_VERSION}"
readonly BUILD_DIR="${WORK_DIR}/libjpeg-turbo-build"

# 진행 상황을 눈에 띄게 출력한다.
log() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }

# 오류 메시지를 출력하고 종료한다.
die() { printf '\n\033[1;31m오류: %s\033[0m\n' "$*" >&2; exit 1; }

command -v cmake > /dev/null || die "cmake가 필요합니다"

# ─── 1. 소스 확보 ───────────────────────────────────────────────────────────
log "libjpeg-turbo ${JPEG_VERSION} 소스 확보"
mkdir -p "${WORK_DIR}"
if [[ ! -f "${TARBALL}" ]]; then
    curl -sSfL -o "${TARBALL}" "${JPEG_URL}" || die "다운로드 실패: ${JPEG_URL}"
fi
actual_sha="$(sha256sum "${TARBALL}" | cut -d' ' -f1)"
[[ "${actual_sha}" == "${JPEG_SHA256}" ]] \
    || die "체크섬 불일치. 기대=${JPEG_SHA256} 실제=${actual_sha}"
echo "체크섬 확인: ${actual_sha}"

rm -rf "${SRC_DIR}" "${BUILD_DIR}"
tar xzf "${TARBALL}" -C "${WORK_DIR}"

# ─── 2. 정적 라이브러리로 빌드 ──────────────────────────────────────────────
#
#   ENABLE_SHARED=OFF  공유 라이브러리를 만들지 않아 링커가 항상 정적 .a를 고른다
#   WITH_SIMD=OFF      nasm/yasm이 개발 머신에 없다. 손실 DNG 타일 해제는 원본 로드의
#                      일부이므로 SIMD 부재의 속도 영향은 측정 후 판단한다
#   WITH_TURBOJPEG=OFF LibRaw는 libjpeg API만 쓴다
#   CMAKE_POSITION_INDEPENDENT_CODE=ON  Rust 실행 파일(PIE)에 정적 링크하기 위해 필요
#   CMAKE_INSTALL_LIBDIR=lib  LibRaw configure와 build.rs가 lib/ 를 본다
log "cmake 구성"
cmake -S "${SRC_DIR}" -B "${BUILD_DIR}" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="${PREFIX}" \
    -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DENABLE_SHARED=OFF \
    -DENABLE_STATIC=ON \
    -DWITH_SIMD=OFF \
    -DWITH_TURBOJPEG=OFF \
    > "${WORK_DIR}/libjpeg-cmake.log" \
    || die "cmake 실패 — ${WORK_DIR}/libjpeg-cmake.log"

log "빌드·설치 → ${PREFIX}"
cmake --build "${BUILD_DIR}" -j"$(nproc 2>/dev/null || echo 4)" > "${WORK_DIR}/libjpeg-build.log" \
    || die "빌드 실패 — ${WORK_DIR}/libjpeg-build.log"
cmake --install "${BUILD_DIR}" > /dev/null

[[ -f "${PREFIX}/lib/libjpeg.a" ]] || die "libjpeg.a가 설치되지 않았습니다"
[[ -f "${PREFIX}/lib/pkgconfig/libjpeg.pc" ]] || die "libjpeg.pc가 설치되지 않았습니다"
# 공유 라이브러리가 섞이면 실행 시 LD_LIBRARY_PATH에 의존하게 되므로 거부한다.
if compgen -G "${PREFIX}/lib/libjpeg.so*" > /dev/null; then
    die "공유 libjpeg가 설치되었습니다. 정적 설치만 허용합니다"
fi

log "완료"
cat <<INFOEOF
설치 경로 : ${PREFIX}
정적 라이브러리: ${PREFIX}/lib/libjpeg.a
다음 단계 : ./scripts/build-libraw.sh   (jpeg=on 확인)
고지 원문 : ${SRC_DIR}/LICENSE.md, README.ijg
INFOEOF
