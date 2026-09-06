//! 표시 sRGB 표본의 RGB·휘도 분포. 입력 표본의 크기와 전체 원본을 구분한다.

/// RGB 세 채널과 표시 휘도의 256개 빈.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    /// 적·녹·청·휘도 순서의 표본 개수.
    pub bins: [[u32; 256]; 4],
    /// 집계한 픽셀 수. 원본 전체 크기와 다를 수 있다.
    pub samples: usize,
}

impl Histogram {
    /// 정수 가중치 휘도와 RGB를 집계하며 불완전한 RGBA 입력은 거부한다.
    pub fn from_rgba(rgba: &[u8]) -> Option<Self> {
        if !rgba.len().is_multiple_of(4) {
            return None;
        }
        let mut result = Self {
            bins: [[0; 256]; 4],
            samples: rgba.len() / 4,
        };
        for pixel in rgba.as_chunks::<4>().0.iter() {
            for (channel, value) in pixel[..3].iter().enumerate() {
                result.bins[channel][*value as usize] += 1;
            }
            let y =
                (54 * pixel[0] as usize + 183 * pixel[1] as usize + 19 * pixel[2] as usize + 128)
                    / 256;
            result.bins[3][y] += 1;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 검정·흰색·원색의 빈과 총 표본수를 독립 기대값으로 확인한다.
    #[test]
    fn primaries_and_totals() {
        let h = Histogram::from_rgba(&[0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255]).unwrap();
        assert_eq!(h.samples, 3);
        assert_eq!(h.bins[0][255], 2);
        assert_eq!(h.bins[3][54], 1);
        for row in &h.bins {
            assert_eq!(row.iter().sum::<u32>(), 3);
        }
        assert!(Histogram::from_rgba(&[0; 3]).is_none());
    }
}
