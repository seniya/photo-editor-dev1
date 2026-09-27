//! 국소 대비(텍스처·부분 대비)와 안개 제거가 쓰는 저해상도 안내 영상(roadmap_131 B2).
//!
//! 현상 셰이더는 타일마다 몇 픽셀의 이웃만 볼 수 있다. 부분 대비·안개 제거는 사진 크기의
//! 수 % 반경을 봐야 하므로, RAW 전체를 한 번 훑어 **카메라 RGB 평균** 격자를 만든다.
//! 값은 블랙 차감·정규화만 한 카메라 공간이라 WB·노출 같은 편집과 무관하다. 셰이더가
//! 표본마다 WB·색 행렬을 적용하므로 편집을 바꿔도 다시 만들 필요가 없다.
//!
//! 층은 둘이다. 촘촘한 층(긴 변 [`FINE_EDGE`])은 텍스처 대역의 기준, 성긴 층(긴 변
//! [`COARSE_EDGE`], 추가로 흐림)은 부분 대비와 안개 제거의 기준이다. 좌표는 활성 영역
//! 기준 정규화 좌표이며 칸 중심 표본이다.
use crate::raw_frame::{CfaColor, CfaPattern, RawFrame};

/// 촘촘한 층의 긴 변 칸 수.
pub const FINE_EDGE: u32 = 1024;
/// 성긴 층의 긴 변 칸 수.
pub const COARSE_EDGE: u32 = 128;

/// 한 층: 행 우선 카메라 RGB 평균(0~1). 네 번째 값은 칸의 표본 비율(0이면 빈 칸)이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// 칸 수(가로).
    pub width: u32,
    /// 칸 수(세로).
    pub height: u32,
    /// `width * height`개의 [R, G, B, 세 색 중 표본이 있던 비율].
    pub cells: Vec<[f32; 4]>,
}

impl Layer {
    /// 정규화 좌표(칸 중심 기준, 가장자리 유지)의 쌍선형 표본 카메라 RGB.
    pub fn sample(&self, p: [f32; 2]) -> [f32; 3] {
        let x =
            (p[0].clamp(0.0, 1.0) * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y =
            (p[1].clamp(0.0, 1.0) * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: u32, y: u32| self.cells[(y * self.width + x) as usize];
        std::array::from_fn(|c| {
            let top = at(x0, y0)[c] * (1.0 - fx) + at(x1, y0)[c] * fx;
            let bottom = at(x0, y1)[c] * (1.0 - fx) + at(x1, y1)[c] * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// 두 층과 대기광(안개 제거용, 카메라 RGB).
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    /// 텍스처 대역 기준.
    pub fine: Layer,
    /// 부분 대비·안개 제거 기준.
    pub coarse: Layer,
    /// 가장 밝은 성긴 칸 0.5%의 평균. 안개의 색과 밝기로 쓴다.
    pub atmosphere: [f32; 3],
}

impl Guide {
    /// RAW 프레임에서 두 층을 만든다. 활성 영역 밖과 CFA 네 번째 색은 무시한다.
    pub fn from_frame(frame: &RawFrame) -> Self {
        let meta = &frame.metadata;
        let area = meta.active_area;
        // 칸 하나가 CFA 주기 이상을 덮어야 모든 칸에 세 색이 들어간다.
        let period = match meta.cfa {
            CfaPattern::Bayer(_) => 2,
            CfaPattern::XTrans(_) => 6,
            CfaPattern::Monochrome | CfaPattern::NoCfa => 1,
        };
        let (fw, fh) = grid_size(area.width / period, area.height / period, FINE_EDGE);
        let mut sums = vec![[0f64; 3]; (fw * fh) as usize];
        let mut counts = vec![[0u32; 3]; (fw * fh) as usize];
        let channels = frame.channels();
        let stride = frame.stride() as usize;
        let data = frame.data();
        let white = meta.white_level as f64;
        for y in 0..area.height {
            let row = area.top + y;
            let cy = (u64::from(y) * u64::from(fh) / u64::from(area.height)) as u32;
            let base = row as usize * stride;
            for x in 0..area.width {
                let col = area.left + x;
                let cx = (u64::from(x) * u64::from(fw) / u64::from(area.width)) as u32;
                let cell = (cy * fw + cx) as usize;
                let mut add = |channel: usize, raw: u16| {
                    let black = f64::from(meta.black_level.at(row, col, channel));
                    let span = (white - black).max(1.0);
                    sums[cell][channel] += ((f64::from(raw) - black) / span).clamp(0.0, 1.0);
                    counts[cell][channel] += 1;
                };
                if channels >= 3 {
                    let at = base + col as usize * channels as usize;
                    for c in 0..3 {
                        add(c, data[at + c]);
                    }
                } else {
                    let raw = data[base + col as usize];
                    match color_at(&meta.cfa, row, col) {
                        Some(c) => add(c, raw),
                        None => {
                            for c in 0..3 {
                                add(c, raw);
                            }
                        }
                    }
                }
            }
        }
        let fine = Layer {
            width: fw,
            height: fh,
            cells: sums
                .iter()
                .zip(&counts)
                .map(|(s, n)| {
                    let mean = |c: usize| {
                        if n[c] == 0 {
                            0.0
                        } else {
                            (s[c] / f64::from(n[c])) as f32
                        }
                    };
                    let filled = n.iter().filter(|v| **v > 0).count() as f32 / 3.0;
                    [mean(0), mean(1), mean(2), filled]
                })
                .collect(),
        };
        let fine = blur(&fine);
        let (cw, ch) = grid_size(fw, fh, COARSE_EDGE);
        let mut coarse = downsample(&fine, cw, ch);
        for _ in 0..2 {
            coarse = blur(&coarse);
        }
        let atmosphere = atmosphere(&coarse);
        Self {
            fine,
            coarse,
            atmosphere,
        }
    }
}

/// 긴 변을 `edge`칸으로 두고 종횡비를 지키는 격자 크기. 입력 크기보다 크게 만들지 않는다.
fn grid_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let long = width.max(height);
    let scale = f64::from(edge.min(long)) / f64::from(long);
    (
        ((f64::from(width) * scale).floor() as u32).clamp(1, width),
        ((f64::from(height) * scale).floor() as u32).clamp(1, height),
    )
}

/// CFA 칸의 색 채널(0~2). 흑백·네 번째 색은 `None`이며 호출자가 회색으로 쓴다.
fn color_at(cfa: &CfaPattern, row: u32, col: u32) -> Option<usize> {
    let color = match cfa {
        CfaPattern::Bayer(p) => p[((row % 2) * 2 + col % 2) as usize],
        CfaPattern::XTrans(p) => p[((row % 6) * 6 + col % 6) as usize],
        CfaPattern::Monochrome | CfaPattern::NoCfa => return None,
    };
    match color {
        CfaColor::Red => Some(0),
        CfaColor::Green => Some(1),
        CfaColor::Blue => Some(2),
        CfaColor::Emerald => None,
    }
}

/// 가장자리를 복제하는 3×3 이항(1-2-1) 흐림.
fn blur(layer: &Layer) -> Layer {
    let (w, h) = (layer.width as i64, layer.height as i64);
    let at = |x: i64, y: i64| layer.cells[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let mut cells = Vec::with_capacity(layer.cells.len());
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0f32; 4];
            for (dy, wy) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                for (dx, wx) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                    let c = at(x + dx, y + dy);
                    for k in 0..4 {
                        sum[k] += c[k] * wx * wy;
                    }
                }
            }
            cells.push(sum.map(|v| v / 16.0));
        }
    }
    Layer {
        width: layer.width,
        height: layer.height,
        cells,
    }
}

/// 칸 영역 평균으로 줄인다.
fn downsample(layer: &Layer, width: u32, height: u32) -> Layer {
    let mut sums = vec![[0f32; 4]; (width * height) as usize];
    let mut counts = vec![0f32; (width * height) as usize];
    for y in 0..layer.height {
        let cy = (u64::from(y) * u64::from(height) / u64::from(layer.height)) as u32;
        for x in 0..layer.width {
            let cx = (u64::from(x) * u64::from(width) / u64::from(layer.width)) as u32;
            let i = (cy * width + cx) as usize;
            let c = layer.cells[(y * layer.width + x) as usize];
            for k in 0..4 {
                sums[i][k] += c[k];
            }
            counts[i] += 1.0;
        }
    }
    Layer {
        width,
        height,
        cells: sums
            .iter()
            .zip(&counts)
            .map(|(s, n)| s.map(|v| v / n.max(1.0)))
            .collect(),
    }
}

/// 가장 밝은(녹색 기준) 칸 0.5%의 평균 카메라 RGB.
fn atmosphere(layer: &Layer) -> [f32; 3] {
    let mut order: Vec<_> = layer.cells.iter().collect();
    order.sort_by(|a, b| b[1].total_cmp(&a[1]));
    let take = (order.len() / 200).max(1);
    let mut sum = [0f32; 3];
    for c in &order[..take] {
        for k in 0..3 {
            sum[k] += c[k];
        }
    }
    sum.map(|v| (v / take as f32).max(1e-4))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw_frame::{
        ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawFrame, RawMetadata,
    };

    /// 왼쪽 절반이 어둡고 오른쪽 절반이 밝은 RGGB 합성 프레임.
    fn frame(width: u32, height: u32) -> RawFrame {
        let metadata = RawMetadata {
            make: "Test".into(),
            model: "Guide".into(),
            orientation: crate::orientation::Orientation::NORMAL,
            sensor_width: width + 2,
            sensor_height: height,
            active_area: ActiveArea {
                left: 2,
                top: 0,
                width,
                height,
            },
            cfa: CfaPattern::Bayer([
                CfaColor::Red,
                CfaColor::Green,
                CfaColor::Green,
                CfaColor::Blue,
            ]),
            colors: 3,
            black_level: BlackLevel::uniform(100, [0; 4]),
            white_level: 1100,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [1.0; 4],
                reference_multipliers: [1.0; 4],
                rgb_from_camera: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            },
            thumbnail: None,
        };
        let data = (0..height)
            .flat_map(|_| {
                (0..width + 2).map(move |x| {
                    if x < 2 {
                        60000
                    } else if x < 2 + width / 2 {
                        200
                    } else {
                        900
                    }
                })
            })
            .collect();
        RawFrame::new(metadata, data, width + 2).unwrap()
    }

    /// 격자는 종횡비를 지키고 원본보다 크지 않으며, 마진을 무시하고 밝기 경계를 담는다.
    #[test]
    fn guide_layers_follow_active_area_and_brightness() {
        let guide = Guide::from_frame(&frame(64, 32));
        // 베이어는 칸이 2×2 이상이므로 32×16 칸이다.
        assert_eq!((guide.fine.width, guide.fine.height), (32, 16));
        assert_eq!((guide.coarse.width, guide.coarse.height), (32, 16));
        let left = guide.fine.cells[8 * 32 + 2];
        let right = guide.fine.cells[8 * 32 + 30];
        assert!((left[1] - 0.1).abs() < 1e-3, "블랙 차감·정규화: {left:?}");
        assert!((right[1] - 0.8).abs() < 1e-3, "{right:?}");
        assert!(
            left.iter().take(3).all(|v| *v < 0.2),
            "마진(60000)을 섞지 않는다"
        );
        assert!((guide.atmosphere[1] - 0.8).abs() < 0.05);
        let (w, h) = grid_size(6000, 4000, FINE_EDGE);
        assert_eq!((w, h), (1024, 682));
        assert_eq!(grid_size(682, 1024, COARSE_EDGE), (85, 128));
    }
}
