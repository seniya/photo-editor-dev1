/*
 * libraw_shim.h — LibRaw를 향한 좁은 C ABI 경계.
 *
 * 이 심(shim)이 존재하는 이유는 편의가 아니라 **제약**이다.
 *
 * 1. `dcraw_process()` 등 LibRaw의 후처리 API를 이 헤더에 노출하지 않는다. 노출되지
 *    않은 함수는 호출될 수 없으므로, "쓰지 않기로 했다"는 약속이 코드 구조가 된다
 *    (ADR-0004).
 * 2. LibRaw의 `libraw_data_t`는 매우 크고 버전마다 레이아웃이 바뀐다. Rust 측이 그
 *    구조체를 직접 읽으면 LibRaw 버전을 올릴 때마다 바인딩이 깨진다. 대신 우리가
 *    정의한 평평한 POD 구조체로 옮겨 담아, 버전 변화를 이 파일 안에 가둔다.
 * 3. 결과적으로 Rust 측 FFI 선언을 손으로 쓸 수 있을 만큼 작아져 `bindgen`과
 *    libclang 의존성이 불필요해진다. Windows(MSVC) 빌드도 단순해진다.
 *
 * 반환값 규약: 성공은 PR_OK(0), 실패는 아래 PR_ERR_* 중 하나. LibRaw의 세부 오류
 * 코드는 의도적으로 좁은 범주로 접어 넣는다 — 호출 측이 취할 행동이 범주 단위로만
 * 갈리기 때문이다.
 */

#ifndef PHOTO_LIBRAW_SHIM_H
#define PHOTO_LIBRAW_SHIM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ── 오류 코드 ─────────────────────────────────────────────────────────── */

#define PR_OK 0
/** 파일을 열거나 읽을 수 없다 (경로 오류, 권한 부족, I/O 오류). */
#define PR_ERR_UNREADABLE 1
/** 파일 형식을 인식하지 못했다. */
#define PR_ERR_UNSUPPORTED_FORMAT 2
/** 형식은 인식했으나 해당 카메라/변종을 지원하지 않는다. */
#define PR_ERR_UNSUPPORTED_CAMERA 3
/** 데이터가 손상되었다. */
#define PR_ERR_CORRUPTED 4
/** 메모리 부족. */
#define PR_ERR_OUT_OF_MEMORY 5
/** 임베디드 썸네일이 없다. */
#define PR_ERR_NO_THUMBNAIL 6
/** 호출 순서 오류 등 내부 오류. */
#define PR_ERR_INTERNAL 7

/** CFA 패턴이 X-Trans임을 나타내는 `filters` 값 (LIBRAW_XTRANS와 동일). */
#define PR_FILTERS_XTRANS 9

/* ── 데이터 모델 ───────────────────────────────────────────────────────── */

/**
 * RAW 파일에서 추출한 메타데이터와 캘리브레이션 정보.
 *
 * 모든 필드는 값 복사본이다. LibRaw 내부 버퍼를 가리키는 포인터를 두지 않으므로
 * `pr_close()` 이후에도 이 구조체는 유효하다.
 */
typedef struct pr_raw_metadata {
    /* 카메라 식별 */
    char make[64];   /**< 제조사 (정규화된 값). */
    char model[64];  /**< 모델명 (정규화된 값). */

    /* 치수 — 센서 전체와 유효 영역을 구분한다. 마진에는 광학 블랙 등이 들어 있다. */
    uint32_t raw_width;   /**< 센서 데이터 전체 폭. */
    uint32_t raw_height;  /**< 센서 데이터 전체 높이. */
    uint32_t width;       /**< 유효 이미지 폭. */
    uint32_t height;      /**< 유효 이미지 높이. */
    uint32_t top_margin;  /**< 유효 영역의 상단 오프셋. */
    uint32_t left_margin; /**< 유효 영역의 좌측 오프셋. */
    uint32_t raw_pitch;   /**< 센서 데이터 한 행의 바이트 수. */

    /* 컬러 필터 배열 */
    uint32_t filters;     /**< 베이어 패턴 코드. 0이면 필터 없음, 9면 X-Trans. */
    char cdesc[8];        /**< 채널 색 기술자 (예: "RGBG"). */
    uint8_t xtrans[36];   /**< X-Trans 6x6 패턴 (행 우선). filters==9일 때만 유효. */
    int32_t colors;       /**< 색 채널 수 (통상 3, 흑백은 1). */
    uint32_t is_foveon;   /**< Foveon 센서 여부. */
    uint32_t dng_version; /**< DNG 파일이면 버전, 아니면 0. */

    /* 캘리브레이션 — 자체 파이프라인이 현상에 사용할 값들 */
    uint32_t black;       /**< 전역 블랙 레벨. */
    uint32_t cblack[4];   /**< 채널별 블랙 레벨 보정값. */
    uint32_t maximum;     /**< 화이트 레벨 (센서 포화값). */
    uint32_t white_balance_applied; /**< 반환 픽셀에 촬영 WB 적용 완료. 계수 재적용 금지. */
    float cam_mul[4];     /**< 촬영 시 화이트밸런스 계수. */

    /** 카메라 기준(주광) 화이트밸런스 계수.
     *
     * LibRaw가 카메라 테이블에서 채우는 값이며, 파일에 촬영 시 계수가 없을 때의
     * 대안이다. 실측 결과 Sigma SD1 Merrill의 X3F는 `cam_mul`이 `[0, 1, 0, 0]`으로
     * 사실상 비어 있었다. Foveon은 층마다 감도가 3배까지 다르므로 계수 없이
     * 현상하면 색이 무너진다 — 층 평균이 107.6 / 208.5 / 326.4였다. */
    float pre_mul[4];
    float rgb_cam[12];    /**< 카메라 색공간 → sRGB 변환 행렬 (3x4, 행 우선). */

    /* 2D 블랙 레벨 패턴.
     *
     * LibRaw는 카메라가 블록 단위 블랙 레벨을 제공하면 `cblack[4]`x`cblack[5]` 크기의
     * 패턴을 `cblack[6..]`에 담고 스칼라 `black`은 0으로 둔다. 실측 결과 Leica SL2와
     * DJI FC6310의 DNG가 이 형태였다 — `black=0`이지만 2x2 패턴에 511, 3198이 있었고
     * 실제 센서값 바닥과 일치했다. 이 패턴을 읽지 않으면 해당 파일들의 검은 부분이
     * 전혀 차감되지 않는다. */
    uint32_t black_pattern_rows;    /**< 패턴 행 수. 0이면 패턴 없음. */
    uint32_t black_pattern_cols;    /**< 패턴 열 수. */
    uint32_t black_pattern[36];     /**< 패턴 값 (행 우선). 최대 6x6. */
    uint32_t black_pattern_truncated; /**< 패턴이 36칸을 넘어 담지 못했으면 1. */

    /* DNG 전용 레벨.
     *
     * DNG 파일은 블랙/화이트 레벨을 일반 필드가 아니라 별도 구조체에 담는다. 실측
     * 결과 Leica SL2와 DJI의 DNG는 `black`이 0으로 보고되지만 실제 데이터 바닥은
     * 각각 494, 3296이었다. 이 값을 쓰지 않으면 DNG 계열의 검은 부분이 들린다. */
    uint32_t dng_black;        /**< DNG 전역 블랙 레벨. */
    uint32_t dng_cblack[4];    /**< DNG 채널별 블랙 레벨. */
    uint32_t dng_whitelevel[4];/**< DNG 채널별 화이트 레벨. */
    uint32_t is_dng;           /**< DNG 레벨 필드가 채워졌으면 1. */

    /* 임베디드 썸네일 정보 — 실제 바이트는 pr_thumb_data()로 얻는다 */
    uint32_t thumb_width;
    uint32_t thumb_height;
    uint32_t thumb_length; /**< 썸네일 바이트 길이. */
    int32_t thumb_format;  /**< LibRaw_thumbnail_formats 값. 1 = JPEG. */
    /* 촬영 정보. timestamp는 OS/TZ의 mktime 영향을 받으므로 넘기지 않는다. */
    float iso_speed;
    float shutter_seconds;
    float aperture;
    float focal_length_mm;
    char lens[128];
    char datetime_original[64];
    char offset_original[32];
    uint32_t capture_flags; /**< seen=1/2, read error=4/8, duplicate conflict=16/32. */
} pr_raw_metadata;

/**
 * 파일에 담긴 임베디드 썸네일 목록의 한 항목.
 *
 * 카메라는 크기와 형식이 다른 썸네일을 여러 개 넣어 두는 경우가 많다. 기본
 * `unpack_thumb()`이 고르는 항목이 우리 용도에 맞지 않을 수 있어(실측: Canon
 * CR3에서 JPEG이 아닌 내부 박스가 선택됨) 목록을 직접 보고 고를 수 있게 한다.
 */
typedef struct pr_thumb_item {
    int32_t format;  /**< LibRaw_internal_thumbnail_formats 값. 4 = JPEG. */
    uint32_t width;
    uint32_t height;
    uint32_t length; /**< 바이트 길이. */
    uint32_t flip;   /**< EXIF 방향 코드. */
} pr_thumb_item;

/** `pr_thumb_item.format`이 JPEG임을 나타내는 값. */
#define PR_THUMB_FORMAT_JPEG 4

/** 열려 있는 RAW 파일 핸들. 내부 구현은 감춘다. */
typedef struct pr_processor pr_processor;

/* ── API ───────────────────────────────────────────────────────────────── */

/**
 * RAW 파일을 열고 메타데이터를 파싱한다.
 *
 * `path`는 UTF-8 문자열이어야 한다. Windows에서는 내부적으로 UTF-16으로 변환해
 * 와이드 문자 API를 사용하므로, 한글이나 비ASCII 경로도 처리된다.
 *
 * 성공 시 핸들을, 실패 시 NULL을 반환하고 `err`에 PR_ERR_* 를 기록한다.
 * 반환된 핸들은 반드시 `pr_close()`로 해제해야 한다.
 */
pr_processor *pr_open(const char *path, int32_t *err);

/** 핸들과 관련 리소스를 해제한다. NULL을 받으면 아무 일도 하지 않는다. */
void pr_close(pr_processor *proc);

/**
 * 파싱된 메타데이터를 `out`에 복사한다.
 *
 * `pr_open()` 직후 호출 가능하다. `pr_unpack()`을 먼저 호출할 필요는 없다 —
 * 라이브러리 그리드에서 수만 장의 메타데이터만 빠르게 읽는 경로를 위해서다.
 */
int32_t pr_metadata(const pr_processor *proc, pr_raw_metadata *out);

/** Rust/C 메타데이터 ABI 일치 검사에 사용하는 실제 구조체 크기다. */
uint32_t pr_metadata_size(void);

/**
 * 센서 원시 데이터를 메모리로 언팩한다.
 *
 * 데모자이킹은 수행하지 않는다. 반환되는 것은 CFA 배열 그대로의 16비트 값이다.
 */
int32_t pr_unpack(pr_processor *proc);

/**
 * 언팩된 센서 데이터 버퍼를 반환한다.
 *
 * `pr_unpack()` 성공 이후에만 유효하며, 포인터는 `pr_close()`까지 살아 있다.
 * 단일 채널 CFA 데이터가 아닌 경우(예: Foveon, 이미 디모자이크된 linear DNG)
 * NULL을 반환한다 — 그 경로는 별도 처리가 필요하다는 신호다.
 *
 * `out_len`에는 요소 개수(바이트가 아니라 uint16_t 개수)를 기록한다.
 */
const uint16_t *pr_raw_image(const pr_processor *proc, uint32_t *out_len);

/**
 * 본 이미지의 방향 코드를 반환한다.
 *
 * LibRaw가 EXIF에서 유도한 `sizes.flip` 값이며 dcraw와 같은 **비트필드**다.
 *
 * - 비트 2 (값 4): 행과 열을 교환한다 (90도 회전 계열)
 * - 비트 1 (값 2): 행 순서를 뒤집는다 (상하 반전)
 * - 비트 0 (값 1): 열 순서를 뒤집는다 (좌우 반전)
 *
 * 따라서 0은 회전 없음, 3은 180도, 5는 90도 반시계, 6은 90도 시계 방향이다.
 *
 * 언팩 없이 호출할 수 있다. 값을 읽을 수 없으면 0(회전 없음)을 반환한다 — 방향을
 * 모를 때 원본 그대로 두는 것이 임의로 회전시키는 것보다 안전하다.
 */
uint32_t pr_flip(const pr_processor *proc);

/**
 * 이미 색 분리된 다채널 버퍼를 반환한다.
 *
 * `pr_raw_image()`가 NULL을 주는 경우 중 **처리 가능한** 경로를 위한 것이다. Foveon
 * (3채널)과 linear DNG(4채널)가 여기에 해당하며, 둘 다 CFA가 아니라 이미 화소마다
 * 여러 채널을 갖고 있다.
 *
 * 값은 화소 단위로 인터리브되어 있다 — `[c0,c1,c2][c0,c1,c2]...` 순서다.
 *
 * `out_len`에는 요소 개수(uint16_t 개수)를, `out_channels`에는 채널 수(3 또는 4)를
 * 기록한다. 해당 버퍼가 없으면 NULL을 반환하고 두 값 모두 0으로 둔다.
 *
 * 길이는 `raw_width * raw_height * channels`로 계산한다. `raw_pitch`를 쓰지 않는
 * 이유는 그 필드가 단일 채널 경로를 위해 설정되며 다채널 버퍼에서 신뢰할 수 있다는
 * 보장이 없기 때문이다. 할당 크기를 넘겨 읽는 것보다 문서화된 최소 크기를 쓰는 편이
 * 안전하다.
 */
const uint16_t *pr_color_image(const pr_processor *proc, uint32_t *out_len,
                               int32_t *out_channels);

/* ── 언팩된 데이터의 레이아웃 ─────────────────────────────────────────── */

/** 언팩된 버퍼가 없다. */
#define PR_LAYOUT_NONE 0
/** 단일 채널 CFA 16비트. 우리 파이프라인이 기대하는 형태다. */
#define PR_LAYOUT_BAYER16 1
/** 3채널 16비트. 이미 색 분리된 데이터(linear DNG 등). */
#define PR_LAYOUT_COLOR3_16 2
/** 4채널 16비트. */
#define PR_LAYOUT_COLOR4_16 3
/** 단일 채널 부동소수. */
#define PR_LAYOUT_FLOAT 4
/** 3채널 부동소수. */
#define PR_LAYOUT_FLOAT3 5
/** 4채널 부동소수. */
#define PR_LAYOUT_FLOAT4 6

/**
 * 언팩된 데이터가 어떤 레이아웃인지 반환한다.
 *
 * `pr_unpack()`이 성공했는데 `pr_raw_image()`가 NULL을 주는 경우, 원인이 "디코딩
 * 실패"인지 "다른 레이아웃으로 디코딩됨"인지 구분해야 한다. 그 구분이 카메라
 * 호환성 매트릭스에서 '미지원'과 '별도 경로 필요'를 가른다.
 */
int32_t pr_raw_layout(const pr_processor *proc);

/** 임베디드 썸네일을 언팩한다. 그리드 표시 전용이며 풀 디코딩을 하지 않는다. */
int32_t pr_unpack_thumb(pr_processor *proc);

/** 파일에 담긴 썸네일 개수를 반환한다. 목록을 제공하지 않는 형식이면 0. */
int32_t pr_thumb_count(const pr_processor *proc);

/**
 * `index` 번째 썸네일의 정보를 조회한다.
 *
 * 언팩 없이 호출 가능하다. 어떤 항목을 꺼낼지 고르는 데 쓴다.
 */
int32_t pr_thumb_item_at(const pr_processor *proc, int32_t index,
                         pr_thumb_item *out);

/** `index` 번째 썸네일을 언팩한다. 이후 `pr_thumb_data()`로 바이트를 얻는다. */
int32_t pr_unpack_thumb_at(pr_processor *proc, int32_t index);

/**
 * 언팩된 썸네일 바이트를 반환한다.
 *
 * `pr_unpack_thumb()` 성공 이후에만 유효하다. JPEG 썸네일이면 그 바이트가 그대로
 * 나오므로 별도 디코딩 없이 이미지 뷰어에 넘길 수 있다.
 */
const uint8_t *pr_thumb_data(const pr_processor *proc, uint32_t *out_len,
                             int32_t *out_format);

/* ── 빌드 구성 확인 ─────────────────────────────────────────────────────── */

/** 링크된 LibRaw 버전 문자열. */
const char *pr_libraw_version(void);

/**
 * 링크된 LibRaw의 `capabilities()` 비트마스크.
 *
 * 라이선스 준수 검증에 쓴다. RawSpeed(LGPL)나 DNG SDK가 섞여 들어왔는지를
 * 런타임에 확인할 수 있다 (ADR-0003 D5).
 */
uint32_t pr_libraw_capabilities(void);

/** 링크된 LibRaw가 아는 카메라 모델 수. */
int32_t pr_camera_count(void);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* PHOTO_LIBRAW_SHIM_H */
