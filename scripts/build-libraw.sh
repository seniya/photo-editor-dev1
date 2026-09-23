#!/usr/bin/env bash
#
# LibRaw 빌드 스크립트 — ADR-0003 D5의 라이선스 안전 구성을 코드로 고정한다.
#
# 이 스크립트의 목적은 편의가 아니라 **준수**다. 누군가 편의를 위해 OpenMP나 RawSpeed를
# 켜면 그 순간 제품의 라이선스 상태가 바뀐다(roadmap_01 R10). 그래서 빌드 후
# LibRaw::capabilities()를 실제로 읽어 금지 컴포넌트가 꺼져 있는지 검증하고,
# 하나라도 켜져 있으면 실패로 종료한다.
#
# 사용법:
#   ./scripts/build-libraw.sh [설치_경로]
#
# 기본 설치 경로: ./vendor/libraw-install

set -euo pipefail

# ─── 설정 ───────────────────────────────────────────────────────────────────
# 버전을 고정한다. CDDL 3.1은 "배포한 바이너리에 들어간 정확한 버전의 소스"를
# 입수 가능하게 할 것을 요구하므로, 버전과 체크섬을 여기서 관리한다.
readonly LIBRAW_VERSION="0.22.2"
readonly LIBRAW_SHA256="de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa"
readonly LIBRAW_URL="https://www.libraw.org/data/LibRaw-${LIBRAW_VERSION}.tar.gz"

readonly REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly PREFIX="${1:-${REPO_ROOT}/vendor/libraw-install}"
readonly WORK_DIR="${REPO_ROOT}/vendor/build"
readonly TARBALL="${WORK_DIR}/LibRaw-${LIBRAW_VERSION}.tar.gz"
readonly SRC_DIR="${WORK_DIR}/LibRaw-${LIBRAW_VERSION}"
# sudo 없이 소스 빌드한 libjpeg (scripts/build-libjpeg.sh). 있으면 손실 압축 DNG를 켠다.
readonly JPEG_PREFIX="${LIBJPEG_INSTALL_DIR:-${REPO_ROOT}/vendor/libjpeg-install}"

# ─── 유틸 ───────────────────────────────────────────────────────────────────

# 진행 상황을 눈에 띄게 출력한다.
log() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }

# 오류 메시지를 출력하고 종료한다.
die() { printf '\n\033[1;31m오류: %s\033[0m\n' "$*" >&2; exit 1; }

# ─── 1. 소스 확보 ───────────────────────────────────────────────────────────

log "LibRaw ${LIBRAW_VERSION} 소스 확보"
mkdir -p "${WORK_DIR}"

if [[ ! -f "${TARBALL}" ]]; then
    curl -sSfL -o "${TARBALL}" "${LIBRAW_URL}" || die "다운로드 실패: ${LIBRAW_URL}"
fi

# 체크섬 검증 — 공급망 무결성과 CDDL 소스 보존 의무를 위해 반드시 확인한다.
actual_sha="$(sha256sum "${TARBALL}" | cut -d' ' -f1)"
[[ "${actual_sha}" == "${LIBRAW_SHA256}" ]] \
    || die "체크섬 불일치. 기대=${LIBRAW_SHA256} 실제=${actual_sha}"
echo "체크섬 확인: ${actual_sha}"

rm -rf "${SRC_DIR}"
tar xzf "${TARBALL}" -C "${WORK_DIR}"

# ─── 2. 라이선스 안전 구성으로 빌드 ─────────────────────────────────────────
#
# 각 플래그의 근거는 ADR-0003 D5 표에 있다. 요약하면:
#   --disable-openmp    libgomp(GPLv3+예외) 회피. 후처리를 쓰지 않으므로 이득 없음
#   --disable-lcms      색 관리는 자체 GPU 파이프라인 담당
#   --disable-examples  배포물에 불필요
#   RawSpeed/DNGSDK/GPRSDK 관련 플래그는 **일절 지정하지 않는다**

log "configure (라이선스 안전 구성)"
pushd "${SRC_DIR}" > /dev/null

# USE_X3FTOOLS: Foveon(X3F) 파일 지원. 내장 X3F 라이브러리는 BSD 스타일 라이선스라
# CDDL 선택과 충돌하지 않는다(ADR-0003 D6에 저작자 표시 의무 기재). 켜지 않으면
# Sigma 카메라 파일을 아예 열 수 없다.
# vendor/ 의 정적 libjpeg가 있으면 헤더/라이브러리 경로를 넘긴다. 없으면 시스템 libjpeg를
# configure가 스스로 찾는다(없으면 jpeg=off로 빌드되고 아래 검증기가 경고한다).
EXTRA_CPPFLAGS=""
EXTRA_LDFLAGS=""
if [[ -f "${JPEG_PREFIX}/lib/libjpeg.a" ]]; then
    echo "vendor libjpeg 사용: ${JPEG_PREFIX}"
    EXTRA_CPPFLAGS="-I${JPEG_PREFIX}/include"
    EXTRA_LDFLAGS="-L${JPEG_PREFIX}/lib"
fi

./configure \
    --prefix="${PREFIX}" \
    --disable-openmp \
    --disable-lcms \
    --disable-examples \
    --enable-static \
    --disable-shared \
    CPPFLAGS="-DUSE_X3FTOOLS ${EXTRA_CPPFLAGS}" \
    LDFLAGS="${EXTRA_LDFLAGS}"

log "빌드"
make -j"$(nproc 2>/dev/null || echo 4)"

log "설치 → ${PREFIX}"
make install

popd > /dev/null

# ─── 3. 빌드 구성 검증 (R10 대응) ───────────────────────────────────────────
#
# LibRaw::capabilities()를 실제로 읽는다. 문서나 사람의 기억이 아니라 바이너리가
# 근거다. 금지 컴포넌트가 하나라도 켜져 있으면 실패로 종료한다.

log "빌드 구성 검증 (ADR-0003 D5 / R10)"

readonly VERIFY_SRC="${WORK_DIR}/verify_caps.cpp"
cat > "${VERIFY_SRC}" <<'CPPEOF'
// LibRaw 빌드 구성 검증기. 금지 컴포넌트가 켜져 있으면 1을 반환한다.
#include <cstdio>
#include "libraw/libraw.h"

int main() {
    const unsigned caps = LibRaw::capabilities();
    std::printf("LibRaw %s / capabilities=0x%08x / cameras=%d\n",
                LibRaw::version(), caps, LibRaw::cameraCount());

    // 활성화되면 라이선스 상태가 바뀌는 컴포넌트들.
    struct Forbidden { const char *name; unsigned bit; const char *why; };
    const Forbidden forbidden[] = {
        {"RAWSPEED",      LIBRAW_CAPS_RAWSPEED,      "LGPL-2.1 유입"},
        {"RAWSPEED3",     LIBRAW_CAPS_RAWSPEED3,     "LGPL-2.1 유입 (darktable-org/rawspeed)"},
        {"RAWSPEED_BITS", LIBRAW_CAPS_RAWSPEED_BITS, "RawSpeed 관련"},
        {"DNGSDK",        LIBRAW_CAPS_DNGSDK,        "Adobe 자체 라이선스 미검토"},
        {"GPRSDK",        LIBRAW_CAPS_GPRSDK,        "혼합 라이선스, DNGSDK 선행 요구"},
    };

    int violations = 0;
    for (const auto &f : forbidden) {
        if (caps & f.bit) {
            std::printf("  [위반] %s 활성 — %s\n", f.name, f.why);
            ++violations;
        }
    }

    // 허용 컴포넌트는 상태만 보고한다.
    std::printf("  zlib=%s jpeg=%s x3f=%s\n",
                (caps & LIBRAW_CAPS_ZLIB)  ? "on" : "off",
                (caps & LIBRAW_CAPS_JPEG)  ? "on" : "off",
                (caps & LIBRAW_CAPS_X3FTOOLS) ? "on" : "off");

    // libjpeg가 없으면 손실 압축 DNG를 디코딩할 수 없다. 치명적이지는 않으나
    // W3 카메라 매트릭스의 '압축 DNG' 필수 케이스에 영향을 준다.
    if (!(caps & LIBRAW_CAPS_JPEG)) {
        std::printf("  [경고] libjpeg 미포함 — 손실 압축 DNG 디코딩 불가\n");
        std::printf("          해결: ./scripts/build-libjpeg.sh 후 재빌드 (sudo 불필요)\n");
    }

    if (violations > 0) {
        std::printf("\n검증 실패: 금지 컴포넌트 %d개 활성\n", violations);
        return 1;
    }
    std::printf("\n검증 통과: 금지 컴포넌트 없음\n");
    return 0;
}
CPPEOF

# 링크 플래그는 LibRaw가 설치한 pkg-config 파일에서 가져온다. libjpeg 유무에 따라
# 필요한 라이브러리가 달라지므로 손으로 나열하면 환경이 바뀔 때마다 깨진다.
LINK_FLAGS="$(PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig" \
    pkg-config --static --libs libraw 2>/dev/null || true)"
if [[ -z "${LINK_FLAGS}" ]]; then
    # pkg-config가 없거나 실패하면 최소 조합으로 되돌아간다.
    LINK_FLAGS="-L${PREFIX}/lib -lraw -lz -lm"
    echo "참고: pkg-config를 쓰지 못해 기본 링크 플래그를 사용합니다"
fi

# shellcheck disable=SC2086  # LINK_FLAGS는 여러 인자로 분리되어야 한다
g++ -O2 -I "${PREFIX}/include" "${VERIFY_SRC}" -o "${WORK_DIR}/verify_caps" \
    -L"${PREFIX}/lib" ${EXTRA_LDFLAGS} ${LINK_FLAGS} -lstdc++ -lm \
    || die "검증기 컴파일 실패"

"${WORK_DIR}/verify_caps" || die "빌드 구성 검증 실패 — ADR-0003 D5 위반"

# ─── 4. CDDL 소스 보존 안내 ─────────────────────────────────────────────────

log "완료"
cat <<INFOEOF
설치 경로 : ${PREFIX}
정적 라이브러리: ${PREFIX}/lib/libraw.a
헤더      : ${PREFIX}/include/libraw/

CDDL 3.1 이행 참고:
  이 바이너리를 배포하려면 아래 소스를 CDDL-1.0 조건으로 입수 가능하게 해야 한다.
    파일   : ${TARBALL}
    SHA256 : ${LIBRAW_SHA256}
  자세한 의무는 docs/adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md 참조.
INFOEOF
