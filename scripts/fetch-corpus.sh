#!/usr/bin/env bash
#
# 테스트 RAW 코퍼스를 내려받는다.
#
# 파일 자체는 저장소에 커밋하지 않으므로(용량·저작권, roadmap_01 R7) 새 개발 환경이나
# CI에서는 이 스크립트로 확보한다. 모든 샘플은 raw.pixls.us의 CC0 파일이라 재배포·
# 사용 조건에 제약이 없다.

set -euo pipefail

readonly REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly DEST="${REPO_ROOT}/assets/test-raw"
readonly BASE="https://raw.pixls.us/data"

log() { printf '\033[1;34m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31m오류: %s\033[0m\n' "$*" >&2; exit 1; }

# 파일명|원격 경로|기대 SHA256
#
# 목록은 roadmap_01 W3의 필수 난이도 케이스를 덮도록 골랐다. 각 항목이 왜 필요한지는
# docs/plan/camera-matrix.md 에 적혀 있다.
readonly SAMPLES=(
  "Canon_EOS_R5m2_CRAW.CR3|Canon/Canon%20EOS%20R5m2/CRAW.CR3|b3c08a5c7a97299dfd58896a12b939e7b43ec78682761812524825e6e5d087be"
  "Nikon_Z8_high_efficiency.NEF|Nikon/Z%208/Nikon_Z8_high_efficiency_low.NEF|82df041542b8d328738443bb5ff3373b396e406ecc8cbe7dc3b35252790c53e7"
  "Nikon_Z8_lossless_14bit.NEF|Nikon/Z%208/Nikon_Z8_raw_14_bit_lossless_compression.NEF|c13a8675294456b9c979e6c1e556951654f35377b2870af2874bfb556f21ce40"
  "Sony_A1_lossless_compressed.ARW|Sony/ILCE-1/A1_full_lossless_compressed.ARW|4012536ee0f938d8c5c5e932bb7953a03134abbd9f3f4c664cb2526c1903d492"
  "Fujifilm_X-T50_xtrans.RAF|FUJIFILM/X-T50/DSCF0118.RAF|65c7c0972a040ff0cda02f9307cc4ca9e015c18abbeb7a6b564e3a57b62e8800"
  "Apple_iPhone12Pro.DNG|Apple/iPhone%2012%20Pro/IMG_1361.DNG|e91e77a4533ed7cce551d83330676ea5c47dd5e55fb38adda7819366afdbdfc2"
)

mkdir -p "${DEST}"

for entry in "${SAMPLES[@]}"; do
    IFS='|' read -r name path expected <<< "${entry}"
    target="${DEST}/${name}"

    if [[ -f "${target}" ]]; then
        log "이미 있음: ${name}"
    else
        log "다운로드: ${name}"
        curl -sSfL -o "${target}" "${BASE}/${path}" || die "다운로드 실패: ${name}"
    fi

    # 체크섬은 manifest.toml이 정본이다. 여기 값이 비어 있으면 검증을 건너뛴다.
    if [[ -n "${expected}" ]]; then
        actual="$(sha256sum "${target}" | cut -d' ' -f1)"
        [[ "${actual}" == "${expected}" ]] \
            || die "체크섬 불일치 ${name}: 기대=${expected} 실제=${actual}"
    fi
done

log "완료 — $(ls -1 "${DEST}"/*.{CR3,NEF,ARW,RAF,DNG} 2>/dev/null | wc -l)개 파일"
echo "전체 목록과 체크섬: ${DEST}/manifest.toml"
