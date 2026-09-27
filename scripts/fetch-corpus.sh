#!/usr/bin/env bash
#
# 테스트 RAW 코퍼스를 내려받는다.
#
# 파일 자체는 저장소에 커밋하지 않으므로(용량·저작권, roadmap_01 R7) 새 개발 환경이나
# Linux 개발 검증에서는 이 스크립트로 확보한다. 모든 샘플은 raw.pixls.us의 CC0 파일이라 재배포·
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
# docs/validation/camera-matrix.md 에 적혀 있다.
readonly SAMPLES=(
  # 구형 CR2 경로 — CR3와 다른 디코더를 탄다
  "Canon_5D_Mark_IV.CR2|Canon/EOS%205D%20Mark%20IV/B13A0729.CR2|85bfec149261ffbae90797e45caae5e204e1e61ac62b92783925b5ee0f267d76"
  # 신형 CR3 압축. 프리뷰가 H.265라 그리드 경로 제약을 드러낸다
  "Canon_EOS_R5m2_CRAW.CR3|Canon/Canon%20EOS%20R5m2/CRAW.CR3|b3c08a5c7a97299dfd58896a12b939e7b43ec78682761812524825e6e5d087be"
  # HE 압축 — 디코딩 불가를 고정하는 회귀 케이스
  "Nikon_Z8_high_efficiency.NEF|Nikon/Z%208/Nikon_Z8_high_efficiency_low.NEF|82df041542b8d328738443bb5ff3373b396e406ecc8cbe7dc3b35252790c53e7"
  # HE와 비교할 무손실 기준선
  "Nikon_Z8_lossless_14bit.NEF|Nikon/Z%208/Nikon_Z8_raw_14_bit_lossless_compression.NEF|c13a8675294456b9c979e6c1e556951654f35377b2870af2874bfb556f21ce40"
  # Sony 최신 무손실 압축. 세대별 스킴 차이가 큰 지점
  "Sony_A1_lossless_compressed.ARW|Sony/ILCE-1/A1_full_lossless_compressed.ARW|4012536ee0f938d8c5c5e932bb7953a03134abbd9f3f4c664cb2526c1903d492"
  # X-Trans 6x6 CFA + 6x6 블랙 패턴
  "Fujifilm_X-T50_xtrans.RAF|FUJIFILM/X-T50/DSCF0118.RAF|65c7c0972a040ff0cda02f9307cc4ca9e015c18abbeb7a6b564e3a57b62e8800"
  # RW2 경로. 화이트 레벨이 16383이 아닌 16319
  "Panasonic_S5M2.RW2|Panasonic/DC-S5M2/P1126458_mechanical.RW2|53a171521a7f9af6910b4ab61c5a4a42de0cceb24166e15b07eee1e00675028f"
  # 12비트 센서(화이트 4095) + 채널별 블랙 보정
  "OM_System_OM-3.ORF|OM%20Digital%20Solutions/OM-3/P5048182.ORF|1cee7deb661e45101ab3ca6c4240d24ed949b167ed423703fca15c09dd8ec176"
  # linear DNG — 4채널로 디코딩되어 CFA 경로를 못 탄다
  "Apple_iPhone12Pro.DNG|Apple/iPhone%2012%20Pro/IMG_1361.DNG|e91e77a4533ed7cce551d83330676ea5c47dd5e55fb38adda7819366afdbdfc2"
  # 2D 블랙 패턴(2x2, 3198/3193) + 16비트 스케일 DNG
  "DJI_FC6310.DNG|DJI/FC6310/DJI_0220.DNG|6d10b59405200c84d0a7f1e317bfc2ef5a592f042ba3072b7208dc10da611bda"
  # 2D 블랙 패턴(2x2, 511) + GB/RG 베이어 배열
  "Leica_SL2.DNG|LEICA%20CAMERA%20AG/LEICA%20SL2/L1020010.DNG|d00f05468793e4509b53230e90dcdc078e823b254eee95f1c68b29e217df99bf"
  # Foveon — 3채널 레이아웃. X3FTOOLS 빌드 옵션 검증도 겸한다
  "Sigma_SD1_Merrill_foveon.X3F|Sigma/SIGMA%20SD1%20Merrill/SDIM0042.X3F|74c0421f53e82b6a37a9ed63c7963f7cf34e49b5a51e70ff0ea7b41f726b2141"
  # 중형 포맷. 썸네일이 Bitmap이라 그리드에서 쓸 수 없다
  "Hasselblad_CFV-50c.3FR|Hasselblad/CFV-50c/20200215_BERLIN_OldNew_WestHafen_B0000420.3FR|e27ff177519298fe7bae64506b975190789dc0e6ad70bea58be7c78fd094eae0"
  # Adobe DNG Converter 손실 압축(JPEG 타일, 색 분리). libjpeg가 켜진 LibRaw에서만 열린다
  "Adobe_5D3_lossy.DNG|Adobe%20DNG%20Converter/Canon%20EOS%205D%20Mark%20III/5G4A9394-compressed-lossy.DNG|159326856c29073e845c3c5a9ecf98c6474f43ca15798a88ad5e2baecd0664b7"
  # 같은 원본의 무손실 압축 DNG. 손실판과 같은 장면·치수 대조 기준선
  "Adobe_5D3_lossless.DNG|Adobe%20DNG%20Converter/Canon%20EOS%205D%20Mark%20III/5G4A9394-compressed-lossless.DNG|3118116735d4f6dd01fd9d6a80ee9aac52a2c2debdc6dcd112bd5e3059044a55"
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

log "완료 — $(ls -1 "${DEST}"/*.{CR2,CR3,NEF,ARW,RAF,RW2,ORF,DNG,X3F,3FR} 2>/dev/null | wc -l)개 파일"
echo "전체 목록과 체크섬: ${DEST}/manifest.toml"
