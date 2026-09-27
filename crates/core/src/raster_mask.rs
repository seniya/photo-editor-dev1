//! 원본 좌표 래스터 마스크의 정규 형식과 CPU 기준 표본화.
//!
//! 4×16 선분 분석 마스크([`crate::masks`])로는 자유 브러시나 모델이 낸 경계를 손실 없이
//! 담을 수 없다(로드맵114 기각 근거). 이 모듈은 그 저장 기반이다. 값은 활성 센서 영역
//! 전체를 덮는 8비트 불투명도 격자이며, 좌표 계약은 벡터 마스크와 같은 0..1 원본
//! 정규 좌표다. 해상도는 원본보다 낮을 수 있고 표본화는 쌍선형이다.
//!
//! 인코딩은 **결정적**이다. 같은 격자는 항상 같은 바이트가 되어, 카탈로그가 바이트
//! 해시를 내용 주소로 쓸 수 있다. 외부 압축 라이브러리 없이 PackBits 계열 RLE를 쓰며
//! 이 크레이트의 의존성 0개 원칙과 wasm 빌드를 유지한다.
//!
//! 편집 명세는 마스크 슬롯 종류4로 내용 주소를 참조한다([`crate::masks::Mask::raster`],
//! ADR-0114). 해상도와 보관 정책은 실제 수동/모델 마스크 자료로 다시 판단하며
//! (research-agenda 114), 여기서는 상한만 고정한다.

/// 한 변의 최대 칸 수. 60MP 원본의 약 1/2 해상도까지 담는다.
pub const MAX_EDGE: u32 = 4096;
/// 전체 칸 수 상한(16MiB 알파).
pub const MAX_CELLS: u64 = 4096 * 4096;
/// 인코딩 머리글 표지.
const MAGIC: &[u8; 4] = b"PRM1";
/// 머리글 길이: 표지 4 + 폭 4 + 높이 4.
const HEADER: usize = 12;

/// 원본 정규 좌표에 걸친 8비트 불투명도 격자. 0은 효과 없음, 255는 전부 적용이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RasterMask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

/// 래스터 마스크를 만들거나 해독할 수 없는 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RasterMaskError {
    /// 폭·높이가 0이거나 상한을 넘는다.
    Size,
    /// 알파 길이가 폭×높이와 다르다.
    Length,
    /// 인코딩이 손상되었거나 다른 형식이다.
    Corrupted,
}

impl std::fmt::Display for RasterMaskError {
    /// 사용자에게 보일 수 있는 짧은 설명.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Size => "래스터 마스크 크기가 허용 범위를 벗어났습니다.",
            Self::Length => "래스터 마스크 값의 개수가 크기와 맞지 않습니다.",
            Self::Corrupted => "래스터 마스크 데이터가 손상되었습니다.",
        })
    }
}

impl std::error::Error for RasterMaskError {}

/// 폭·높이가 상한 안인지 확인하고 칸 수를 돌려준다.
fn checked_cells(width: u32, height: u32) -> Result<usize, RasterMaskError> {
    if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
        return Err(RasterMaskError::Size);
    }
    let cells = u64::from(width) * u64::from(height);
    if cells > MAX_CELLS {
        return Err(RasterMaskError::Size);
    }
    Ok(cells as usize)
}

impl RasterMask {
    /// 모든 칸이 0인 격자를 만든다.
    pub fn empty(width: u32, height: u32) -> Result<Self, RasterMaskError> {
        let cells = checked_cells(width, height)?;
        Ok(Self {
            width,
            height,
            alpha: vec![0; cells],
        })
    }

    /// 행 우선 알파 값으로 만든다. 길이가 폭×높이와 달라야 할 이유가 없으므로 거부한다.
    pub fn from_alpha(width: u32, height: u32, alpha: Vec<u8>) -> Result<Self, RasterMaskError> {
        if alpha.len() != checked_cells(width, height)? {
            return Err(RasterMaskError::Length);
        }
        Ok(Self {
            width,
            height,
            alpha,
        })
    }

    /// 격자 폭.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// 격자 높이.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// 행 우선 알파 값.
    pub fn alpha(&self) -> &[u8] {
        &self.alpha
    }

    /// 칸 하나를 바꾼다. 범위 밖이면 아무것도 하지 않고 `false`다.
    pub fn set(&mut self, x: u32, y: u32, value: u8) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        self.alpha[(y * self.width + x) as usize] = value;
        true
    }

    /// 모든 칸이 0이면 참. 빈 마스크는 저장할 필요가 없다.
    pub fn is_empty(&self) -> bool {
        self.alpha.iter().all(|&a| a == 0)
    }

    /// 칸 중심 `((x+0.5)/폭, (y+0.5)/높이)`에서 0..1 값을 계산해 격자를 만든다.
    pub fn from_fn(
        width: u32,
        height: u32,
        f: impl Fn([f32; 2]) -> f32,
    ) -> Result<Self, RasterMaskError> {
        let mut mask = Self::empty(width, height)?;
        for y in 0..height {
            for x in 0..width {
                let p = [
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ];
                mask.alpha[(y * width + x) as usize] = quantize(f(p));
            }
        }
        Ok(mask)
    }

    /// 벡터 브러시 선분과 같은 규칙으로 한 선분을 칠한다: `[ax, ay, bx, by, 반경, 경도,
    /// 불투명도]`, 불투명도가 음수면 지운다. 거리는 벡터 브러시처럼 정규 좌표에서 잰다.
    /// 영향 범위(선분 경계 상자+반경) 밖 칸은 건드리지 않는다. 값이 유효하지 않으면 `false`.
    pub fn paint_segment(&mut self, segment: [f32; 7]) -> bool {
        let [ax, ay, bx, by, radius, hardness, opacity] = segment;
        if segment.iter().any(|v| !v.is_finite())
            || !(0.001..=1.0).contains(&radius)
            || !(0.0..=1.0).contains(&hardness)
            || !(-1.0..=1.0).contains(&opacity)
        {
            return false;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let x0 = ((ax.min(bx) - radius) * w - 0.5).floor().max(0.) as u32;
        let x1 = (((ax.max(bx) + radius) * w - 0.5).ceil().max(0.) as u32).min(self.width - 1);
        let y0 = ((ay.min(by) - radius) * h - 0.5).floor().max(0.) as u32;
        let y1 = (((ay.max(by) + radius) * h - 0.5).ceil().max(0.) as u32).min(self.height - 1);
        let (dx, dy) = (bx - ax, by - ay);
        let len = (dx * dx + dy * dy).max(1e-12);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = [(x as f32 + 0.5) / w, (y as f32 + 0.5) / h];
                let t = (((p[0] - ax) * dx + (p[1] - ay) * dy) / len).clamp(0., 1.);
                let distance = (p[0] - ax - t * dx).hypot(p[1] - ay - t * dy) / radius;
                if distance >= 1. {
                    continue;
                }
                let coverage = crate::masks::Mask::feather(distance, hardness) * opacity.abs();
                let cell = &mut self.alpha[(y * self.width + x) as usize];
                let old = f32::from(*cell) / 255.;
                let new = if opacity >= 0. {
                    old + coverage * (1. - old)
                } else {
                    old * (1. - coverage)
                };
                *cell = quantize(new);
            }
        }
        true
    }

    /// 원본 정규 좌표 `p`(0..1)의 불투명도를 0..1로 쌍선형 표본화한다.
    ///
    /// 칸 중심이 `(i+0.5)/폭`에 있고, 가장자리 밖은 가장자리 값을 유지한다. GPU 경로가
    /// 생기면 같은 규칙(하드웨어 선형 필터·clamp-to-edge)과 대조하는 기준이다.
    pub fn sample(&self, p: [f32; 2]) -> f32 {
        let fx = (p[0].clamp(0., 1.) * self.width as f32 - 0.5).clamp(0., (self.width - 1) as f32);
        let fy =
            (p[1].clamp(0., 1.) * self.height as f32 - 0.5).clamp(0., (self.height - 1) as f32);
        let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let at = |x: u32, y: u32| f32::from(self.alpha[(y * self.width + x) as usize]) / 255.;
        let top = at(x0, y0) * (1. - tx) + at(x1, y0) * tx;
        let bottom = at(x0, y1) * (1. - tx) + at(x1, y1) * tx;
        top * (1. - ty) + bottom * ty
    }

    /// 결정적 바이트로 인코딩한다: `PRM1`, 폭·높이(LE u32), PackBits RLE.
    ///
    /// RLE 블록은 제어 바이트 `n`으로 시작한다. `n < 128`이면 뒤따르는 `n+1`개의 원값,
    /// `n >= 128`이면 다음 한 바이트를 `n-126`번(2..=129) 반복한다. 반복은 3개 이상일 때만
    /// 쓰고 원값 묶음은 가능한 길게 쓰므로, 같은 입력에 대해 출력이 하나로 정해진다.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + self.alpha.len() / 4 + 16);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        let data = &self.alpha;
        let mut i = 0;
        let mut literal_start = 0;
        // 모아 둔 원값을 최대 128개 단위로 내보낸다.
        let flush = |out: &mut Vec<u8>, from: usize, to: usize| {
            let mut s = from;
            while s < to {
                let n = (to - s).min(128);
                out.push((n - 1) as u8);
                out.extend_from_slice(&data[s..s + n]);
                s += n;
            }
        };
        while i < data.len() {
            let mut run = 1;
            while i + run < data.len() && data[i + run] == data[i] && run < 129 {
                run += 1;
            }
            if run >= 3 {
                flush(&mut out, literal_start, i);
                out.push((run + 126) as u8);
                out.push(data[i]);
                i += run;
                literal_start = i;
            } else {
                i += run;
            }
        }
        flush(&mut out, literal_start, data.len());
        out
    }

    /// [`Self::encode`]의 역. 크기 상한을 먼저 확인해 손상된 머리글로 큰 할당을 하지 않는다.
    pub fn decode(bytes: &[u8]) -> Result<Self, RasterMaskError> {
        if bytes.len() < HEADER || &bytes[..4] != MAGIC {
            return Err(RasterMaskError::Corrupted);
        }
        let width = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let cells = checked_cells(width, height).map_err(|_| RasterMaskError::Corrupted)?;
        let mut alpha = Vec::with_capacity(cells);
        let mut i = HEADER;
        while i < bytes.len() {
            let n = bytes[i] as usize;
            i += 1;
            if n < 128 {
                let end = i + n + 1;
                if end > bytes.len() || alpha.len() + n + 1 > cells {
                    return Err(RasterMaskError::Corrupted);
                }
                alpha.extend_from_slice(&bytes[i..end]);
                i = end;
            } else {
                let count = n - 126;
                if i >= bytes.len() || alpha.len() + count > cells {
                    return Err(RasterMaskError::Corrupted);
                }
                alpha.resize(alpha.len() + count, bytes[i]);
                i += 1;
            }
        }
        if alpha.len() != cells {
            return Err(RasterMaskError::Corrupted);
        }
        let decoded = Self {
            width,
            height,
            alpha,
        };
        // 비정규 인코딩(같은 격자의 다른 바이트)을 거부해 내용 주소가 하나로 유지되게 한다.
        if decoded.encode() != bytes {
            return Err(RasterMaskError::Corrupted);
        }
        Ok(decoded)
    }
}

/// 0..1 값을 반올림한 8비트 칸 값으로 바꾼다(범위 밖은 자른다).
fn quantize(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 재현 가능한 의사 난수 격자. 반복 구간과 원값 구간이 섞이게 한다.
    fn fixture(width: u32, height: u32) -> RasterMask {
        let mut state = 0x2545_f491_u32;
        let alpha = (0..width * height)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                if (i / 37) % 3 == 0 {
                    0
                } else {
                    (state >> 24) as u8
                }
            })
            .collect();
        RasterMask::from_alpha(width, height, alpha).unwrap()
    }

    /// 인코딩 왕복이 같은 격자를 돌려주고, 같은 격자는 같은 바이트를 낸다.
    #[test]
    fn encode_roundtrip_is_deterministic() {
        for (w, h) in [(1, 1), (3, 2), (129, 1), (130, 3), (257, 64)] {
            let mask = fixture(w, h);
            let bytes = mask.encode();
            assert_eq!(RasterMask::decode(&bytes).unwrap(), mask);
            assert_eq!(mask.clone().encode(), bytes);
        }
        let empty = RasterMask::empty(4096, 4096).unwrap();
        let bytes = empty.encode();
        // 16M칸의 0은 129칸 반복 블록으로 압축된다.
        assert!(bytes.len() < 300_000, "{}", bytes.len());
        assert!(RasterMask::decode(&bytes).unwrap().is_empty());
    }

    /// 경계 길이의 반복/원값 구간(2, 3, 128, 129, 130)을 정확히 나눈다.
    #[test]
    fn run_boundaries_roundtrip() {
        for run in [1usize, 2, 3, 127, 128, 129, 130, 258, 259] {
            let mut alpha = vec![7u8; run];
            alpha.extend((0..run).map(|i| i as u8));
            let mask = RasterMask::from_alpha(alpha.len() as u32, 1, alpha).unwrap();
            assert_eq!(
                RasterMask::decode(&mask.encode()).unwrap(),
                mask,
                "run {run}"
            );
        }
    }

    /// 크기 상한·길이 불일치·손상/잘림/비정규 인코딩을 거부한다.
    #[test]
    fn rejects_invalid_sizes_and_corruption() {
        assert_eq!(RasterMask::empty(0, 1), Err(RasterMaskError::Size));
        assert_eq!(
            RasterMask::empty(MAX_EDGE + 1, 1),
            Err(RasterMaskError::Size)
        );
        assert_eq!(
            RasterMask::from_alpha(2, 2, vec![0; 3]),
            Err(RasterMaskError::Length)
        );
        let bytes = fixture(40, 5).encode();
        assert!(RasterMask::decode(&bytes[..bytes.len() - 1]).is_err());
        let mut extra = bytes.clone();
        extra.extend_from_slice(&[0, 1]);
        assert!(RasterMask::decode(&extra).is_err());
        let mut magic = bytes.clone();
        magic[0] = b'X';
        assert!(RasterMask::decode(&magic).is_err());
        // 폭 65536×65536을 주장하는 머리글은 할당 전에 거부한다.
        let mut huge = bytes.clone();
        huge[4..8].copy_from_slice(&65536u32.to_le_bytes());
        huge[8..12].copy_from_slice(&65536u32.to_le_bytes());
        assert_eq!(RasterMask::decode(&huge), Err(RasterMaskError::Corrupted));
        // 같은 격자 [5,5,5]를 원값 블록으로 쓴 비정규 인코딩.
        let mut noncanonical = MAGIC.to_vec();
        noncanonical.extend_from_slice(&3u32.to_le_bytes());
        noncanonical.extend_from_slice(&1u32.to_le_bytes());
        noncanonical.extend_from_slice(&[2, 5, 5, 5]);
        assert_eq!(
            RasterMask::decode(&noncanonical),
            Err(RasterMaskError::Corrupted)
        );
    }

    /// 칸 중심에서 원값, 칸 사이에서 선형 보간, 가장자리 밖은 가장자리 값을 낸다.
    #[test]
    fn bilinear_sampling_uses_cell_centers() {
        let mut mask = RasterMask::empty(2, 1).unwrap();
        mask.set(1, 0, 255);
        assert_eq!(mask.sample([0.25, 0.5]), 0.);
        assert_eq!(mask.sample([0.75, 0.5]), 1.);
        assert!((mask.sample([0.5, 0.5]) - 0.5).abs() < 1e-6);
        assert_eq!(mask.sample([-1., 0.5]), 0.);
        assert_eq!(mask.sample([2., 0.5]), 1.);
        assert!(!mask.set(2, 0, 1));
        let single = RasterMask::from_alpha(1, 1, vec![51]).unwrap();
        assert!((single.sample([0.9, 0.1]) - 0.2).abs() < 1e-6);
    }
}
