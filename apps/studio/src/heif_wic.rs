//! Windows: WIC로 HEIF 화소를 해독한다. Microsoft Store의 "HEIF 이미지 확장"과
//! "HEVC 비디오 확장"이 설치되어 있어야 한다(앱이 코덱을 배포하지 않는다, ADR-0152).
//!
//! 8비트 sRGB 부호화 RGB(`GUID_WICPixelFormat24bppRGB`)로 받는다. 10비트 HEIC도 8비트로 줄어든다.
//! 색 변환은 하지 않으므로 내장 ICC는 JPEG처럼 앱이 적용한다.
use super::Decoded;
use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat24bppRGB, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
    },
    core::PCWSTR,
};

/// WIC가 코덱을 찾지 못할 때의 HRESULT(WINCODEC_ERR_COMPONENTNOTFOUND).
const COMPONENT_NOT_FOUND: i32 = 0x8898_2F50_u32 as i32;

/// 이 스레드에서 COM을 연 경우에만 닫는다.
struct Com(bool);

impl Drop for Com {
    /// 짝을 맞춰 COM을 닫는다.
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// WIC 오류를 사용자 문구로 바꾼다.
fn message(error: windows::core::Error) -> String {
    if error.code().0 == COMPONENT_NOT_FOUND {
        "HEIC를 열 수 없습니다. Microsoft Store에서 'HEIF 이미지 확장'과 'HEVC 비디오 확장'을 설치하세요.".into()
    } else {
        format!("HEIC 해독 오류(WIC): {error}")
    }
}

/// 첫 프레임을 8비트 RGB로 해독한다.
pub fn decode(path: &std::path::Path) -> Result<Decoded, String> {
    // SAFETY: COM 객체는 이 함수 안에서만 쓰고, 버퍼 크기는 stride × 높이로 맞춘다.
    unsafe {
        // 이미 다른 방식으로 열린 스레드(RPC_E_CHANGED_MODE)여도 WIC는 쓸 수 있다.
        let _com = Com(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(message)?;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(message)?;
        let frame = decoder.GetFrame(0).map_err(message)?;
        let converter = factory.CreateFormatConverter().map_err(message)?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat24bppRGB,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(message)?;
        let (mut width, mut height) = (0u32, 0u32);
        converter
            .GetSize(&mut width, &mut height)
            .map_err(message)?;
        if width == 0 || height == 0 {
            return Err("HEIC 크기가 없습니다.".into());
        }
        let stride = width.checked_mul(3).ok_or("HEIC 크기 오류")?;
        let mut bytes = vec![0u8; stride as usize * height as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bytes)
            .map_err(message)?;
        Ok(Decoded {
            width,
            height,
            rgb: bytes.iter().map(|&b| u16::from(b) * 257).collect(),
            // 회전 적용 여부는 호출 측이 컨테이너 크기와 비교해 정한다.
            rotated: true,
        })
    }
}
