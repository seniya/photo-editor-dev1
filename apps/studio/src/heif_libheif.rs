//! 시스템 libheif(`libheif.so.1`)를 실행 중에 불러와 HEIF 화소를 해독한다(Windows 밖).
//!
//! 빌드·배포에 libheif를 넣지 않는다. 함수 서명과 열거 값은 libheif 1.17 `heif.h`를 따른다.
//! libheif는 HEIF 변환(irot·imir)을 해독할 때 적용한다.
use super::Decoded;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

/// `struct heif_error`(값으로 돌려받는다).
#[repr(C)]
#[derive(Clone, Copy)]
struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

/// heif_colorspace_RGB.
const COLORSPACE_RGB: c_int = 1;
/// heif_chroma_interleaved_RGB.
const CHROMA_RGB: c_int = 10;
/// heif_chroma_interleaved_RRGGBB_LE.
const CHROMA_RRGGBB_LE: c_int = 14;
/// heif_channel_interleaved.
const CHANNEL_INTERLEAVED: c_int = 10;

/// 불러온 libheif 함수들.
struct Api {
    _lib: libloading::Library,
    init: unsafe extern "C" fn(*mut c_void) -> HeifError,
    alloc: unsafe extern "C" fn() -> *mut c_void,
    free: unsafe extern "C" fn(*mut c_void),
    read_file: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_void) -> HeifError,
    primary: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> HeifError,
    handle_release: unsafe extern "C" fn(*const c_void),
    luma_bits: unsafe extern "C" fn(*const c_void) -> c_int,
    decode: unsafe extern "C" fn(
        *const c_void,
        *mut *mut c_void,
        c_int,
        c_int,
        *const c_void,
    ) -> HeifError,
    plane: unsafe extern "C" fn(*const c_void, c_int, *mut c_int) -> *const u8,
    width: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    height: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    bits: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    image_release: unsafe extern "C" fn(*const c_void),
}

impl Api {
    /// 라이브러리를 찾아 함수를 묶는다.
    fn load() -> Result<Self, String> {
        let names = [
            "libheif.so.1",
            "libheif.so",
            "libheif.1.dylib",
            "libheif.dylib",
        ];
        let lib = names
            .iter()
            .find_map(|n| unsafe { libloading::Library::new(n) }.ok())
            .ok_or("HEIC를 열려면 시스템 libheif가 필요합니다(예: Ubuntu `libheif1`, `libheif-plugin-libde265`).")?;
        // SAFETY: 서명은 libheif 1.17 heif.h와 같다. 라이브러리는 구조체 안에 함께 보관한다.
        unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get($name).map_err(|e| {
                        format!("libheif 함수 없음 {}: {e}", String::from_utf8_lossy($name))
                    })?
                };
            }
            Ok(Self {
                init: sym!(b"heif_init\0"),
                alloc: sym!(b"heif_context_alloc\0"),
                free: sym!(b"heif_context_free\0"),
                read_file: sym!(b"heif_context_read_from_file\0"),
                primary: sym!(b"heif_context_get_primary_image_handle\0"),
                handle_release: sym!(b"heif_image_handle_release\0"),
                luma_bits: sym!(b"heif_image_handle_get_luma_bits_per_pixel\0"),
                decode: sym!(b"heif_decode_image\0"),
                plane: sym!(b"heif_image_get_plane_readonly\0"),
                width: sym!(b"heif_image_get_width\0"),
                height: sym!(b"heif_image_get_height\0"),
                bits: sym!(b"heif_image_get_bits_per_pixel_range\0"),
                image_release: sym!(b"heif_image_release\0"),
                _lib: lib,
            })
        }
    }
}

/// 한 번만 불러온다.
fn api() -> Result<&'static Api, String> {
    static API: std::sync::OnceLock<Result<Api, String>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        let api = Api::load()?;
        // 플러그인(libde265 등)을 불러오려면 초기화가 필요하다. 끝까지 해제하지 않는다.
        check(unsafe { (api.init)(std::ptr::null_mut()) })?;
        Ok(api)
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// 오류를 문구로.
fn check(error: HeifError) -> Result<(), String> {
    if error.code == 0 {
        return Ok(());
    }
    let message = if error.message.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(error.message) }
            .to_string_lossy()
            .into_owned()
    };
    Err(format!(
        "HEIF 해독 오류({}/{}): {message}",
        error.code, error.subcode
    ))
}

/// 해제를 보장하는 포인터.
struct Owned<'a> {
    ptr: *mut c_void,
    release: &'a dyn Fn(*mut c_void),
}

impl Drop for Owned<'_> {
    /// 해제 함수를 부른다.
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            (self.release)(self.ptr);
        }
    }
}

/// 주 그림을 회전 적용한 RGB로 해독한다.
pub fn decode(path: &std::path::Path) -> Result<Decoded, String> {
    let api = api()?;
    let name = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: 각 포인터는 libheif가 만든 것이고 Owned가 한 번만 해제한다. 평면은 그림이 살아 있는 동안만 읽는다.
    unsafe {
        let free_ctx = |p: *mut c_void| (api.free)(p);
        let ctx = Owned {
            ptr: (api.alloc)(),
            release: &free_ctx,
        };
        if ctx.ptr.is_null() {
            return Err("libheif 문맥을 만들 수 없습니다.".into());
        }
        check((api.read_file)(ctx.ptr, name.as_ptr(), std::ptr::null()))?;
        let mut handle = std::ptr::null_mut();
        check((api.primary)(ctx.ptr, &mut handle))?;
        let release_handle = |p: *mut c_void| (api.handle_release)(p);
        let handle = Owned {
            ptr: handle,
            release: &release_handle,
        };
        let deep = (api.luma_bits)(handle.ptr) > 8;
        let chroma = if deep { CHROMA_RRGGBB_LE } else { CHROMA_RGB };
        let mut image = std::ptr::null_mut();
        check((api.decode)(
            handle.ptr,
            &mut image,
            COLORSPACE_RGB,
            chroma,
            std::ptr::null(),
        ))?;
        let release_image = |p: *mut c_void| (api.image_release)(p);
        let image = Owned {
            ptr: image,
            release: &release_image,
        };
        let width = (api.width)(image.ptr, CHANNEL_INTERLEAVED);
        let height = (api.height)(image.ptr, CHANNEL_INTERLEAVED);
        if width <= 0 || height <= 0 {
            return Err("HEIF 해독 결과 크기가 없습니다.".into());
        }
        let (width, height) = (width as u32, height as u32);
        let mut stride: c_int = 0;
        let plane = (api.plane)(image.ptr, CHANNEL_INTERLEAVED, &mut stride);
        if plane.is_null() || stride <= 0 {
            return Err("HEIF 화소 평면을 읽을 수 없습니다.".into());
        }
        let bytes_per = if deep { 6 } else { 3 };
        let row = width as usize * bytes_per;
        if (stride as usize) < row {
            return Err("HEIF 행 길이가 맞지 않습니다.".into());
        }
        let data = std::slice::from_raw_parts(plane, stride as usize * height as usize);
        let bits = (api.bits)(image.ptr, CHANNEL_INTERLEAVED).clamp(1, 16) as u32;
        let max = ((1u32 << bits) - 1) as f32;
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height as usize {
            let line = &data[y * stride as usize..y * stride as usize + row];
            if deep {
                rgb.extend(line.as_chunks::<2>().0.iter().map(|c| {
                    let v = u16::from_le_bytes(*c) as f32;
                    ((v / max).clamp(0.0, 1.0) * 65535.0).round() as u16
                }));
            } else {
                rgb.extend(line.iter().map(|&b| u16::from(b) * 257));
            }
        }
        Ok(Decoded {
            width,
            height,
            rgb,
            rotated: true,
        })
    }
}
