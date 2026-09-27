//! 임베디드 프리뷰 디코딩 — 센서를 기다리지 않고 화면을 채운다.
//!
//! ## 왜 필요한가
//!
//! 열기 경로를 분해해 보면 **CPU 디코딩이 90%** 다 — 실측에서 Sony α1이 900ms,
//! Hasselblad가 903ms였다(roadmap_02 §4.4, `git show dd864b4:docs/roadmaps/roadmap_02.md`). GPU
//! 현상은 10ms 안쪽이므로 최적화할 곳이 아니다.
//!
//! 그런데 대부분의 RAW 파일은 **카메라가 만든 JPEG 프리뷰를 이미 품고 있다.** 그것을
//! 꺼내 먼저 보여주면 센서 디코딩을 기다리지 않아도 화면이 채워진다. 체감 열기 시간이
//! 바뀌는 지점이다.
//!
//! ## 중요한 한계 — 이것은 우리 현상 결과가 아니다
//!
//! 임베디드 프리뷰는 **카메라 제조사의 렌더링**이다. 우리 색 파이프라인을 거치지 않았고
//! 카메라의 색 취향과 톤 곡선이 들어 있다. 따라서 우리 현상이 준비되면 **화면의 색이
//! 바뀐다.**
//!
//! 이것을 숨기면 사용자가 혼란스러워하므로, 프리뷰를 보여주는 동안 그것이 임시임을
//! 알려야 한다. 상용 현상기들이 같은 방식을 쓰며 같은 전환을 보여 준다.
//!
//! 또 편집을 적용할 수 없다 — 편집은 센서 데이터에 걸리기 때문이다. 프리뷰는
//! **"파일이 무엇인지"** 를 즉시 보여줄 뿐이다.

use crate::DecodeError;

/// 디코딩된 프리뷰 이미지.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewImage {
    /// 픽셀 폭.
    pub width: u32,
    /// 픽셀 높이.
    pub height: u32,
    /// RGB8 픽셀. 길이는 `width * height * 3`이다.
    pub rgb: Vec<u8>,
}

impl PreviewImage {
    /// 픽셀 수.
    pub fn pixel_count(&self) -> usize {
        (self.width as usize) * (self.height as usize)
    }
}

/// 임베디드 JPEG 바이트를 RGB8로 디코딩한다.
///
/// 회색 JPEG(단일 채널)도 받아 회색을 세 채널로 펼친다 — 일부 카메라의 작은 썸네일이
/// 그 형태다. CMYK 같은 다른 색 공간은 카메라 프리뷰에 나타나지 않으므로 오류로 본다.
///
/// **방향은 적용하지 않는다.** 임베디드 프리뷰는 이미 방향이 적용된 상태로 저장되는
/// 경우가 많지만 보장되지 않으며, 그 판단은 호출 측이 메타데이터를 보고 해야 한다.
/// 여기서 임의로 돌리면 이중 회전이 될 수 있다.
pub fn decode_jpeg(bytes: &[u8]) -> Result<PreviewImage, DecodeError> {
    decode_jpeg_scaled(bytes, 0)
}

/// 임베디드 JPEG을 **목표 폭에 가깝게 축소해** 디코딩한다.
///
/// ## 왜 축소 디코딩인가
///
/// 파일이 담고 있는 프리뷰가 목표보다 훨씬 클 수 있다. 실측에서 Canon 5D Mark IV는
/// 6720x4480(2MB) 하나뿐이고, OM-3은 3200x2400, Apple은 4032x3024다. 프리뷰 목표가
/// 1600px인데 6720px를 전부 디코딩하는 것은 낭비다 — 실측 디코딩 시간이 122ms였다.
///
/// JPEG은 **DCT 블록 단위로 1/2·1/4·1/8 축소 디코딩**을 할 수 있다. 픽셀을 다 만든 뒤
/// 줄이는 것과 달리 만들지 않으므로 비용이 그만큼 준다.
///
/// `target_width`가 0이면 축소하지 않는다.
///
/// 반환 크기는 요청과 정확히 같지 않다 — 지원되는 축소 배율이 이산적이기 때문이다.
/// 호출 측이 목표보다 큰 결과를 받을 수 있으므로, 정확한 크기가 필요하면 이후에 다시
/// 줄여야 한다.
pub fn decode_jpeg_scaled(bytes: &[u8], target_width: u32) -> Result<PreviewImage, DecodeError> {
    let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));

    if target_width > 0 {
        // 헤더를 먼저 읽어야 원본 크기를 알 수 있다.
        decoder.read_info().map_err(|_| DecodeError::Corrupted)?;
        if let Some(info) = decoder.info() {
            let width = u32::from(info.width);
            if width > target_width {
                // 목표를 **덮는** 가장 작은 배율을 고른다. 목표보다 작게 줄이면 화질을
                // 잃고 되돌릴 수 없다.
                let height = u32::from(info.height);
                let mut divisor = 1u32;
                while divisor < 8 && width / (divisor * 2) >= target_width {
                    divisor *= 2;
                }
                if divisor > 1 {
                    let w = (width / divisor).max(1);
                    let h = (height / divisor).max(1);
                    // 요청이 받아들여지지 않아도 원본 크기로 디코딩되므로 오류가 아니다.
                    let _ = decoder.scale(w as u16, h as u16);
                }
            }
        }
    }

    let pixels = decoder.decode().map_err(|_| DecodeError::Corrupted)?;
    let info = decoder.info().ok_or(DecodeError::Corrupted)?;

    let width = u32::from(info.width);
    let height = u32::from(info.height);
    let expected = (width as usize) * (height as usize);

    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            if pixels.len() != expected * 3 {
                return Err(DecodeError::Corrupted);
            }
            pixels
        }
        jpeg_decoder::PixelFormat::L8 => {
            if pixels.len() != expected {
                return Err(DecodeError::Corrupted);
            }
            // 회색을 세 채널로 펼친다. 호출 측이 채널 수를 신경 쓰지 않게 한다.
            let mut out = Vec::with_capacity(expected * 3);
            for value in pixels {
                out.extend_from_slice(&[value, value, value]);
            }
            out
        }
        // 16비트 회색이나 CMYK는 카메라 프리뷰에 나타나지 않는다. 조용히 잘못된 색을
        // 내는 것보다 지원하지 않음을 알리는 편이 낫다.
        _ => return Err(DecodeError::Corrupted),
    };

    Ok(PreviewImage { width, height, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG이 아닌 바이트는 거부해야 한다.
    #[test]
    fn non_jpeg_bytes_are_rejected() {
        assert_eq!(decode_jpeg(&[0u8; 16]), Err(DecodeError::Corrupted));
        assert_eq!(decode_jpeg(&[]), Err(DecodeError::Corrupted));
    }

    /// JPEG 시작 마커만 있고 내용이 없으면 거부해야 한다.
    #[test]
    fn truncated_jpeg_is_rejected() {
        // SOI 마커만.
        assert_eq!(decode_jpeg(&[0xFF, 0xD8]), Err(DecodeError::Corrupted));
    }

    /// 픽셀 수 계산이 맞아야 한다.
    #[test]
    fn pixel_count_matches_dimensions() {
        let img = PreviewImage {
            width: 4,
            height: 3,
            rgb: vec![0u8; 36],
        };
        assert_eq!(img.pixel_count(), 12);
        assert_eq!(img.rgb.len(), img.pixel_count() * 3);
    }
}
