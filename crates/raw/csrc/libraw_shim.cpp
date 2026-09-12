/*
 * libraw_shim.cpp — libraw_shim.h 구현.
 *
 * LibRaw의 C++ API를 직접 쓴다. C API(`libraw_c_api`)를 쓰지 않는 이유는, 어차피
 * 이 파일이 C++로 컴파일되며 C++ API가 더 직접적이기 때문이다.
 *
 * 이 파일은 **추출만 한다.** `dcraw_process()`, `dcraw_make_mem_image()`,
 * `dcraw_ppm_tiff_writer()` 등 후처리·출력 API는 호출하지 않는다. 데모자이킹과
 * 톤매핑은 전량 photo-gpu의 자체 파이프라인 책임이다 (project.md §5, ADR-0004).
 */

#include "libraw_shim.h"

#include <cstring>
#include <new>

#include "libraw/libraw.h"

#ifdef _WIN32
#include <windows.h>
#include <vector>
#endif

/* 내부 핸들. LibRaw 인스턴스와 언팩 상태를 함께 들고 있다. */
struct pr_processor {
    LibRaw raw;
    bool unpacked = false;
    bool thumb_unpacked = false;
    char datetime_original[64] = {};
    char offset_original[32] = {};
    uint32_t capture_flags = 0;
};

namespace {

/**
 * LibRaw 오류 코드를 PR_ERR_* 범주로 접는다.
 *
 * 세부 코드를 그대로 넘기지 않는 이유는 호출 측이 취할 행동이 범주 단위로만
 * 갈리기 때문이다. 예를 들어 I/O 오류와 파일 부재는 사용자에게 같은 의미다.
 */
int32_t map_error(int code) {
    switch (code) {
    case LIBRAW_SUCCESS:
        return PR_OK;

    case LIBRAW_IO_ERROR:
    case LIBRAW_INPUT_CLOSED:
        return PR_ERR_UNREADABLE;

    case LIBRAW_FILE_UNSUPPORTED:
        return PR_ERR_UNSUPPORTED_FORMAT;

    case LIBRAW_NOT_IMPLEMENTED:
    case LIBRAW_UNSUPPORTED_THUMBNAIL:
        return PR_ERR_UNSUPPORTED_CAMERA;

    case LIBRAW_DATA_ERROR:
    case LIBRAW_BAD_CROP:
    case LIBRAW_TOO_BIG:
        return PR_ERR_CORRUPTED;

    case LIBRAW_UNSUFFICIENT_MEMORY:
    case LIBRAW_MEMPOOL_OVERFLOW:
        return PR_ERR_OUT_OF_MEMORY;

    case LIBRAW_NO_THUMBNAIL:
    case LIBRAW_REQUEST_FOR_NONEXISTENT_THUMBNAIL:
        return PR_ERR_NO_THUMBNAIL;

    default:
        // LIBRAW_UNSPECIFIED_ERROR, LIBRAW_OUT_OF_ORDER_CALL 등
        return PR_ERR_INTERNAL;
    }
}

/**
 * 고정 크기 배열에 문자열을 안전하게 복사한다.
 *
 * `strncpy`는 원본이 길면 널 종료를 보장하지 않으므로 직접 처리한다.
 */
void copy_str(char *dst, size_t dst_size, const char *src) {
    if (dst_size == 0) {
        return;
    }
    if (src == nullptr) {
        dst[0] = '\0';
        return;
    }
    size_t n = std::strlen(src);
    if (n >= dst_size) {
        n = dst_size - 1;
    }
    std::memcpy(dst, src, n);
    dst[n] = '\0';
}

/** EXIF 시각 ASCII를 mktime 전에 보관한다. LibRaw가 콜백 뒤 스트림 위치를 복원한다. */
void capture_exif(void *context, int tag, int type, int len, unsigned int, void *input, INT64) {
    if (!context || !input || (tag != 0x9003 && tag != 0x9011)) return;
    auto *proc = static_cast<pr_processor *>(context);
    const bool date = tag == 0x9003;
    char *dst = date ? proc->datetime_original : proc->offset_original;
    const size_t capacity = date ? sizeof(proc->datetime_original) : sizeof(proc->offset_original);
    const uint32_t seen = date ? 1u : 2u, error = date ? 4u : 8u, conflict = date ? 16u : 32u;
    const bool previously_seen = (proc->capture_flags & seen) != 0;
    proc->capture_flags |= seen;
    if (type != 2 || len <= 0 || static_cast<size_t>(len) >= capacity) { proc->capture_flags |= error; return; }
    char value[64] = {};
    auto *stream = static_cast<LibRaw_abstract_datastream *>(input);
    if (stream->read(value, 1, static_cast<size_t>(len)) != len) { proc->capture_flags |= error; return; }
    if (value[len - 1] != '\0' || std::memchr(value, '\0', static_cast<size_t>(len - 1))) { proc->capture_flags |= error; }
    if (previously_seen && std::strcmp(dst, value) != 0) { proc->capture_flags |= conflict; return; }
    std::memcpy(dst, value, static_cast<size_t>(len));
}

} // namespace

extern "C" {

/** RAW를 열고 EXIF 원문 수집 콜백을 연결한다. */
pr_processor *pr_open(const char *path, int32_t *err) {
    // 호출 측이 err를 무시할 수 있으므로 널 검사를 한다.
    auto set_err = [err](int32_t code) {
        if (err != nullptr) {
            *err = code;
        }
    };

    if (path == nullptr) {
        set_err(PR_ERR_UNREADABLE);
        return nullptr;
    }

    auto *proc = new (std::nothrow) pr_processor();
    if (proc == nullptr) {
        set_err(PR_ERR_OUT_OF_MEMORY);
        return nullptr;
    }

    proc->raw.set_exifparser_handler(capture_exif, proc);
    int rc;
#ifdef _WIN32
    // Windows에서 비ASCII 경로를 열려면 와이드 문자 API가 필요하다. 출시 타겟이
    // Windows이므로(ADR-0001) 한글 경로가 실패하는 것은 용납할 수 없다.
    const int wide_len = MultiByteToWideChar(CP_UTF8, 0, path, -1, nullptr, 0);
    if (wide_len <= 0) {
        delete proc;
        set_err(PR_ERR_UNREADABLE);
        return nullptr;
    }
    std::vector<wchar_t> wide(static_cast<size_t>(wide_len));
    MultiByteToWideChar(CP_UTF8, 0, path, -1, wide.data(), wide_len);
    rc = proc->raw.open_file(wide.data());
#else
    rc = proc->raw.open_file(path);
#endif

    if (rc != LIBRAW_SUCCESS) {
        delete proc;
        set_err(map_error(rc));
        return nullptr;
    }

    set_err(PR_OK);
    return proc;
}

void pr_close(pr_processor *proc) {
    // LibRaw 소멸자가 내부 버퍼를 모두 해제한다.
    delete proc;
}

/** 실제 C ABI 구조체 크기를 반환한다. */
uint32_t pr_metadata_size(void) { return static_cast<uint32_t>(sizeof(pr_raw_metadata)); }

/** 정규화 카메라 정보·캘리브레이션·변환 전 촬영 정보를 C ABI로 복사한다. */
int32_t pr_metadata(const pr_processor *proc, pr_raw_metadata *out) {
    if (proc == nullptr || out == nullptr) {
        return PR_ERR_INTERNAL;
    }

    // const 핸들이지만 LibRaw의 imgdata 접근자는 비const다. 읽기만 하므로 안전하다.
    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;

    std::memset(out, 0, sizeof(*out));

    // 정규화된 make/model을 우선 쓴다. LibRaw가 제조사 표기 차이를 흡수해 주므로
    // "NIKON CORPORATION" 같은 값이 "Nikon"으로 통일된다.
    const char *make = d.idata.normalized_make[0] != '\0' ? d.idata.normalized_make
                                                          : d.idata.make;
    const char *model = d.idata.normalized_model[0] != '\0'
                            ? d.idata.normalized_model
                            : d.idata.model;
    copy_str(out->make, sizeof(out->make), make);
    copy_str(out->model, sizeof(out->model), model);

    out->raw_width = d.sizes.raw_width;
    out->raw_height = d.sizes.raw_height;
    out->width = d.sizes.width;
    out->height = d.sizes.height;
    out->top_margin = d.sizes.top_margin;
    out->left_margin = d.sizes.left_margin;
    out->raw_pitch = d.sizes.raw_pitch;

    out->filters = d.idata.filters;
    copy_str(out->cdesc, sizeof(out->cdesc), d.idata.cdesc);
    out->colors = d.idata.colors;
    out->is_foveon = d.idata.is_foveon;
    out->dng_version = d.idata.dng_version;

    // X-Trans는 6x6 패턴을 행 우선으로 평탄화해 넘긴다.
    if (d.idata.filters == PR_FILTERS_XTRANS) {
        for (int y = 0; y < 6; ++y) {
            for (int x = 0; x < 6; ++x) {
                out->xtrans[y * 6 + x] = static_cast<uint8_t>(d.idata.xtrans[y][x]);
            }
        }
    }

    out->black = d.color.black;
    // cblack의 앞 4개만 노출한다. LIBRAW_CBLACK_SIZE는 4104이지만 5번째 이후는
    // 채널별 2D 블랙 레벨 맵 용도이며, 우리 파이프라인은 아직 사용하지 않는다.
    for (int i = 0; i < 4; ++i) {
        out->cblack[i] = d.color.cblack[i];
    }
    out->maximum = d.color.maximum;
    // Sony YCC 등은 촬영 WB를 이미 적용한 픽셀을 반환한다. 모델명으로 추측하지
    // 않고 LibRaw의 의미 플래그를 전달해 자체 현상에서 두 번 곱하지 않게 한다.
    out->white_balance_applied =
        (d.color.as_shot_wb_applied & LIBRAW_ASWB_APPLIED) != 0 ? 1u : 0u;
    for (int i = 0; i < 4; ++i) {
        out->cam_mul[i] = d.color.cam_mul[i];
        out->pre_mul[i] = d.color.pre_mul[i];
    }
    for (int r = 0; r < 3; ++r) {
        for (int c = 0; c < 4; ++c) {
            out->rgb_cam[r * 4 + c] = d.color.rgb_cam[r][c];
        }
    }

    // 2D 블랙 패턴. cblack[4], cblack[5]가 크기이고 값은 cblack[6]부터다.
    {
        const uint32_t rows = d.color.cblack[4];
        const uint32_t cols = d.color.cblack[5];
        const uint64_t count = static_cast<uint64_t>(rows) * cols;

        if (count > 0 && count <= 36) {
            out->black_pattern_rows = rows;
            out->black_pattern_cols = cols;
            for (uint64_t i = 0; i < count; ++i) {
                out->black_pattern[i] = d.color.cblack[6 + i];
            }
        } else if (count > 36) {
            // 담을 수 없는 크기다. 부분만 넘기면 잘못된 값을 쓰게 되므로 크기만
            // 알리고 값은 넘기지 않는다.
            out->black_pattern_rows = rows;
            out->black_pattern_cols = cols;
            out->black_pattern_truncated = 1;
        }
    }

    // DNG 전용 레벨. dng_version이 0이 아니면 DNG이며, 이 값들이 일반 필드보다
    // 정확할 수 있다. 어느 쪽을 쓸지는 Rust 측이 판단하도록 둘 다 넘긴다.
    out->is_dng = d.idata.dng_version != 0 ? 1u : 0u;
    out->dng_black = d.color.dng_levels.dng_black;
    for (int i = 0; i < 4; ++i) {
        out->dng_cblack[i] = d.color.dng_levels.dng_cblack[i];
        out->dng_whitelevel[i] = d.color.dng_levels.dng_whitelevel[i];
    }

    out->thumb_width = d.thumbnail.twidth;
    out->thumb_height = d.thumbnail.theight;
    out->thumb_length = d.thumbnail.tlength;
    out->thumb_format = static_cast<int32_t>(d.thumbnail.tformat);
    out->iso_speed = d.other.iso_speed;
    out->shutter_seconds = d.other.shutter;
    out->aperture = d.other.aperture;
    out->focal_length_mm = d.other.focal_len;
    copy_str(out->lens, sizeof(out->lens), d.lens.Lens);
    copy_str(out->datetime_original, sizeof(out->datetime_original), proc->datetime_original);
    copy_str(out->offset_original, sizeof(out->offset_original), proc->offset_original);
    out->capture_flags = proc->capture_flags;

    return PR_OK;
}

/** 센서 unpack의 LibRaw 자체 할당 검사를 512MiB로 제한한다. 모든 임시 할당/RSS 보장은 아니다. */
int32_t pr_unpack(pr_processor *proc) {
    if (proc == nullptr) {
        return PR_ERR_INTERNAL;
    }
    proc->raw.imgdata.rawparams.max_raw_memory_mb = 512;
    const int rc = proc->raw.unpack();
    if (rc != LIBRAW_SUCCESS) {
        return map_error(rc);
    }
    proc->unpacked = true;
    return PR_OK;
}

const uint16_t *pr_raw_image(const pr_processor *proc, uint32_t *out_len) {
    if (out_len != nullptr) {
        *out_len = 0;
    }
    if (proc == nullptr || !proc->unpacked) {
        return nullptr;
    }

    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;
    if (d.rawdata.raw_image == nullptr) {
        // 단일 채널 CFA가 아닌 경로(Foveon, linear DNG, RawSpeed 3채널 등).
        // 별도 처리가 필요하다는 신호로 NULL을 돌려준다.
        return nullptr;
    }

    if (out_len != nullptr) {
        // raw_pitch는 바이트 단위이므로 uint16_t 개수로 환산한다.
        const uint32_t stride = d.sizes.raw_pitch / sizeof(uint16_t);
        *out_len = stride * d.sizes.raw_height;
    }
    return d.rawdata.raw_image;
}

uint32_t pr_flip(const pr_processor *proc) {
    if (proc == nullptr) {
        return 0;
    }
    const int flip = const_cast<pr_processor *>(proc)->raw.imgdata.sizes.flip;
    // 음수나 비트필드 범위를 벗어난 값은 신뢰하지 않는다. 방향을 모를 때 원본 그대로
    // 두는 것이 임의로 회전시키는 것보다 안전하다.
    if (flip < 0 || flip > 7) {
        return 0;
    }
    return static_cast<uint32_t>(flip);
}

const uint16_t *pr_color_image(const pr_processor *proc, uint32_t *out_len,
                               int32_t *out_channels) {
    if (out_len != nullptr) {
        *out_len = 0;
    }
    if (out_channels != nullptr) {
        *out_channels = 0;
    }
    if (proc == nullptr || !proc->unpacked) {
        return nullptr;
    }

    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;
    const libraw_rawdata_t &r = d.rawdata;

    const uint16_t *base = nullptr;
    int32_t channels = 0;
    // 순서가 중요하다. LibRaw는 여러 별칭 포인터를 같은 할당에 걸어 두므로,
    // pr_raw_layout()과 같은 순서로 확인해 두 함수가 같은 버퍼를 가리키게 한다.
    if (r.color3_image != nullptr) {
        base = reinterpret_cast<const uint16_t *>(r.color3_image);
        channels = 3;
    } else if (r.color4_image != nullptr) {
        base = reinterpret_cast<const uint16_t *>(r.color4_image);
        channels = 4;
    } else {
        return nullptr;
    }

    if (d.sizes.raw_width <= 0 || d.sizes.raw_height <= 0) {
        return nullptr;
    }

    // raw_pitch를 쓰지 않는다. 그 필드는 단일 채널 경로를 위해 설정되며 다채널
    // 버퍼에서 신뢰할 수 있다는 보장이 없다. 할당 크기를 넘겨 읽는 것보다 문서화된
    // 최소 크기를 쓰는 편이 안전하다.
    if (out_len != nullptr) {
        *out_len = static_cast<uint32_t>(d.sizes.raw_width) *
                   static_cast<uint32_t>(d.sizes.raw_height) *
                   static_cast<uint32_t>(channels);
    }
    if (out_channels != nullptr) {
        *out_channels = channels;
    }
    return base;
}

int32_t pr_raw_layout(const pr_processor *proc) {
    if (proc == nullptr || !proc->unpacked) {
        return PR_LAYOUT_NONE;
    }
    const libraw_rawdata_t &r = const_cast<pr_processor *>(proc)->raw.imgdata.rawdata;

    // 순서가 중요하다. LibRaw는 여러 별칭 포인터를 같은 할당에 걸어 두므로,
    // 우리가 원하는 단일 채널부터 확인한다.
    if (r.raw_image != nullptr) {
        return PR_LAYOUT_BAYER16;
    }
    if (r.color3_image != nullptr) {
        return PR_LAYOUT_COLOR3_16;
    }
    if (r.color4_image != nullptr) {
        return PR_LAYOUT_COLOR4_16;
    }
    if (r.float_image != nullptr) {
        return PR_LAYOUT_FLOAT;
    }
    if (r.float3_image != nullptr) {
        return PR_LAYOUT_FLOAT3;
    }
    if (r.float4_image != nullptr) {
        return PR_LAYOUT_FLOAT4;
    }
    return PR_LAYOUT_NONE;
}

int32_t pr_unpack_thumb(pr_processor *proc) {
    if (proc == nullptr) {
        return PR_ERR_INTERNAL;
    }
    const int rc = proc->raw.unpack_thumb();
    if (rc != LIBRAW_SUCCESS) {
        return map_error(rc);
    }
    proc->thumb_unpacked = true;
    return PR_OK;
}

const uint8_t *pr_thumb_data(const pr_processor *proc, uint32_t *out_len,
                             int32_t *out_format) {
    if (out_len != nullptr) {
        *out_len = 0;
    }
    if (out_format != nullptr) {
        *out_format = 0;
    }
    if (proc == nullptr || !proc->thumb_unpacked) {
        return nullptr;
    }

    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;
    if (d.thumbnail.thumb == nullptr || d.thumbnail.tlength == 0) {
        return nullptr;
    }

    if (out_len != nullptr) {
        *out_len = d.thumbnail.tlength;
    }
    if (out_format != nullptr) {
        *out_format = static_cast<int32_t>(d.thumbnail.tformat);
    }
    return reinterpret_cast<const uint8_t *>(d.thumbnail.thumb);
}

int32_t pr_thumb_count(const pr_processor *proc) {
    if (proc == nullptr) {
        return 0;
    }
    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;
    const int count = d.thumbs_list.thumbcount;
    return count > 0 ? count : 0;
}

int32_t pr_thumb_item_at(const pr_processor *proc, int32_t index,
                         pr_thumb_item *out) {
    if (proc == nullptr || out == nullptr) {
        return PR_ERR_INTERNAL;
    }
    const libraw_data_t &d = const_cast<pr_processor *>(proc)->raw.imgdata;
    if (index < 0 || index >= d.thumbs_list.thumbcount ||
        index >= LIBRAW_THUMBNAIL_MAXCOUNT) {
        return PR_ERR_INTERNAL;
    }

    const libraw_thumbnail_item_t &item = d.thumbs_list.thumblist[index];
    out->format = static_cast<int32_t>(item.tformat);
    out->width = item.twidth;
    out->height = item.theight;
    out->length = item.tlength;
    out->flip = item.tflip;
    return PR_OK;
}

int32_t pr_unpack_thumb_at(pr_processor *proc, int32_t index) {
    if (proc == nullptr) {
        return PR_ERR_INTERNAL;
    }
    const int rc = proc->raw.unpack_thumb_ex(index);
    if (rc != LIBRAW_SUCCESS) {
        return map_error(rc);
    }
    proc->thumb_unpacked = true;
    return PR_OK;
}

const char *pr_libraw_version(void) { return LibRaw::version(); }

uint32_t pr_libraw_capabilities(void) {
    return static_cast<uint32_t>(LibRaw::capabilities());
}

int32_t pr_camera_count(void) { return LibRaw::cameraCount(); }

} // extern "C"
