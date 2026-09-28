//! EXIF 방향 적용 후 수평·자르기의 공통 좌표 변환.
use crate::edit::EditSpec;

/// 회전으로 생기는 빈 모서리를 제외한 중앙 영역과 정규화 자르기.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    width: f32,
    height: f32,
    crop: [f32; 4],
    sin: f32,
    cos: f32,
    scale: f32,
    /// 원근 변형(Upright 수동, roadmap_131 E8) 호모그래피와 역행렬(행 우선 3×3). 없으면 `None`.
    perspective: Option<([f32; 9], [f32; 9])>,
}

/// 3×3 행렬(행 우선)로 정규 좌표를 사영한다. 반환값은 좌표와 동차 w다.
fn project(m: &[f32; 9], p: [f32; 2]) -> ([f32; 2], f32) {
    let w = m[6] * p[0] + m[7] * p[1] + m[8];
    let w = if w.abs() < 1e-6 { 1e-6 } else { w };
    (
        [
            (m[0] * p[0] + m[1] * p[1] + m[2]) / w,
            (m[3] * p[0] + m[4] * p[1] + m[5]) / w,
        ],
        w,
    )
}

/// 3×3 역행렬. 특이하면 `None`.
fn invert3(m: &[f32; 9]) -> Option<[f32; 9]> {
    let m: [f64; 9] = m.map(f64::from);
    let c = [
        m[4] * m[8] - m[5] * m[7],
        m[5] * m[6] - m[3] * m[8],
        m[3] * m[7] - m[4] * m[6],
    ];
    let det = m[0] * c[0] + m[1] * c[1] + m[2] * c[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = [
        c[0],
        m[2] * m[7] - m[1] * m[8],
        m[1] * m[5] - m[2] * m[4],
        c[1],
        m[0] * m[8] - m[2] * m[6],
        m[2] * m[3] - m[0] * m[5],
        c[2],
        m[1] * m[6] - m[0] * m[7],
        m[0] * m[4] - m[1] * m[3],
    ];
    Some(inv.map(|v| (v / det) as f32))
}

/// 단위 정사각형을 사각형 `q`(TL·TR·BR·BL)로 보내는 호모그래피(Heckbert).
fn square_to_quad(q: [[f32; 2]; 4]) -> [f32; 9] {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = q;
    let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let (g, h) = if dx3.abs() < 1e-9 && dy3.abs() < 1e-9 {
        (0.0, 0.0)
    } else {
        let den = dx1 * dy2 - dx2 * dy1;
        ((dx3 * dy2 - dx2 * dy3) / den, (dx1 * dy3 - dx3 * dy1) / den)
    };
    [
        x1 - x0 + g * x1,
        x3 - x0 + h * x3,
        x0,
        y1 - y0 + g * y1,
        y3 - y0 + h * y3,
        y0,
        g,
        h,
        1.0,
    ]
}

/// 편집의 원근 변형 호모그래피(방향 적용 이미지 정규 좌표 → 변형 좌표). 값이 없으면 `None`.
///
/// 수직 +는 위쪽 모서리를 넓히고 아래쪽을 좁혀 위로 모이는 세로선을 세운다. 수평도 같은 방식으로
/// 좌우 모서리를 바꾼다. 모서리 이동은 변 길이의 20%까지라 사각형이 항상 볼록이다.
/// 가로세로비는 가로 2^(a/2)·세로 2^(−a/2), 배율은 1 + s/2배로 가운데 기준 늘인다.
pub fn perspective(spec: &EditSpec) -> Option<[f32; 9]> {
    use crate::extension::Slot;
    let ext = spec.extension();
    if !ext.has_transform() {
        return None;
    }
    let v = 0.2 * ext.get(Slot::TransformVertical);
    let h = 0.2 * ext.get(Slot::TransformHorizontal);
    let a = ext.get(Slot::TransformAspect);
    let s = 1.0 + 0.5 * ext.get(Slot::TransformScale);
    let (sx, sy) = (s * 2f32.powf(0.5 * a), s * 2f32.powf(-0.5 * a));
    let scale = |p: [f32; 2]| [0.5 + (p[0] - 0.5) * sx, 0.5 + (p[1] - 0.5) * sy];
    Some(square_to_quad([
        scale([-v, h]),
        scale([1.0 + v, -h]),
        scale([1.0 - v, 1.0 + h]),
        scale([v, 1.0 - h]),
    ]))
}

impl Geometry {
    /// 유효한 편집 명세로 방향 적용 후 이미지의 변환을 만든다.
    pub fn new(width: u32, height: u32, spec: &EditSpec) -> Self {
        let [_, _, l, t, r, b, angle] = spec.adjustments();
        let (width, height) = (width.max(1) as f32, height.max(1) as f32);
        let (sin, cos) = angle.to_radians().sin_cos();
        let scale = (width / (cos.abs() * width + sin.abs() * height))
            .min(height / (sin.abs() * width + cos.abs() * height));
        Self {
            width,
            height,
            crop: [l, t, r, b],
            sin,
            cos,
            scale,
            perspective: perspective(spec).and_then(|m| Some((m, invert3(&m)?))),
        }
    }

    /// 최종 픽셀 크기를 반환한다. 최소 1픽셀이고 확대하지 않는다.
    pub fn output_size(&self) -> (u32, u32) {
        (
            (self.width * self.scale * (self.crop[2] - self.crop[0]))
                .round()
                .max(1.0) as u32,
            (self.height * self.scale * (self.crop[3] - self.crop[1]))
                .round()
                .max(1.0) as u32,
        )
    }

    /// 방향 적용 이미지의 정규화 좌표를 최종 자르기 영역 좌표로 옮긴다.
    pub fn forward(&self, point: [f32; 2]) -> [f32; 2] {
        self.forward_homogeneous(point).0
    }

    /// [`forward`](Self::forward)와 원근 변형의 동차 w. 화면 표시가 원근 보정 보간에 쓴다(없으면 1).
    pub fn forward_homogeneous(&self, point: [f32; 2]) -> ([f32; 2], f32) {
        let (point, w) = match &self.perspective {
            Some((m, _)) => project(m, point),
            None => (point, 1.0),
        };
        (self.forward_affine(point), w)
    }

    /// 원근 변형 뒤 좌표에 수평 회전·자르기를 적용한다.
    fn forward_affine(&self, point: [f32; 2]) -> [f32; 2] {
        let x = (point[0] - 0.5) * self.width;
        let y = (point[1] - 0.5) * self.height;
        let u = (self.cos * x - self.sin * y) / (self.width * self.scale) + 0.5;
        let v = (self.sin * x + self.cos * y) / (self.height * self.scale) + 0.5;
        [
            (u - self.crop[0]) / (self.crop[2] - self.crop[0]),
            (v - self.crop[1]) / (self.crop[3] - self.crop[1]),
        ]
    }

    /// 최종 이미지의 정규화 좌표에서 원래 방향 적용 이미지 좌표를 찾는다.
    pub fn inverse(&self, point: [f32; 2]) -> [f32; 2] {
        let x = (self.crop[0] + point[0] * (self.crop[2] - self.crop[0]) - 0.5)
            * self.width
            * self.scale;
        let y = (self.crop[1] + point[1] * (self.crop[3] - self.crop[1]) - 0.5)
            * self.height
            * self.scale;
        let p = [
            (self.cos * x + self.sin * y) / self.width + 0.5,
            (-self.sin * x + self.cos * y) / self.height + 0.5,
        ];
        match &self.perspective {
            Some((_, inverse)) => project(inverse, p).0,
            None => p,
        }
    }

    /// 원근 변형이 있는가.
    pub fn has_perspective(&self) -> bool {
        self.perspective.is_some()
    }

    /// 공유 역변환과 최근접 표본으로 RGBA를 만든다. GPU 표시의 표본 방식과 같다.
    pub fn apply(&self, rgba: Vec<u8>, width: u32, height: u32) -> Option<(Vec<u8>, u32, u32)> {
        if width == 0 || height == 0 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
            return None;
        }
        if self.crop == [0.0, 0.0, 1.0, 1.0] && self.sin == 0.0 && self.perspective.is_none() {
            return Some((rgba, width, height));
        }
        let (w, h) = self.output_size();
        let mut output = vec![0; w as usize * h as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let uv = self.inverse([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]);
                let to = (y as usize * w as usize + x as usize) * 4;
                // 원근 변형이 원본 밖을 가리키면 검정으로 둔다(가장자리 번짐 대신).
                if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
                    output[to..to + 4].copy_from_slice(&[0, 0, 0, 255]);
                    continue;
                }
                let sx = (uv[0] * width as f32)
                    .floor()
                    .clamp(0.0, (width - 1) as f32) as usize;
                let sy = (uv[1] * height as f32)
                    .floor()
                    .clamp(0.0, (height - 1) as f32) as usize;
                let from = (sy * width as usize + sx) * 4;
                output[to..to + 4].copy_from_slice(&rgba[from..from + 4]);
            }
        }
        Some((output, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 비정방형·회전·자르기의 역변환과 유효 모서리를 확인한다.
    #[test]
    fn rotated_crop_is_invertible_and_inside_source() {
        for angle in [-45.0, -12.0, 0.0, 37.0, 45.0] {
            let mut spec = EditSpec::neutral();
            spec.set_adjustments([0.0, 0.0, 0.1, 0.2, 0.9, 0.8, angle]);
            let geometry = Geometry::new(120, 80, &spec);
            for point in [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0], [0.3, 0.4]] {
                let src = geometry.inverse(point);
                assert!(src.iter().all(|v| (0.0..=1.0).contains(v)));
                let dst = geometry.forward(src);
                assert!((dst[0] - point[0]).abs() < 0.00001 && (dst[1] - point[1]).abs() < 0.00001);
            }
        }
    }

    /// 구획가 분명한 입력에서 자르기 결과를 독립적으로 확인한다.
    #[test]
    fn crop_pixels_and_neutral_identity() {
        let data: Vec<u8> = (0..16).flat_map(|v| [v, v, v, 255]).collect();
        let mut spec = EditSpec::neutral();
        assert_eq!(
            Geometry::new(4, 4, &spec)
                .apply(data.clone(), 4, 4)
                .unwrap()
                .0,
            data
        );
        spec.set_adjustments([0.0, 0.0, 0.25, 0.25, 0.75, 0.75, 0.0]);
        let (cropped, w, h) = Geometry::new(4, 4, &spec).apply(data, 4, 4).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(
            cropped
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            vec![5, 6, 9, 10]
        );
    }

    /// 원근 변형: 값이 0이면 없음, 켜면 순방향·역방향이 서로 역이고, 수직 +는 위 모서리를 넓힌다.
    #[test]
    fn perspective_is_invertible_and_widens_top() {
        use crate::extension::{Extension, Slot};
        let mut spec = EditSpec::neutral();
        assert!(!Geometry::new(120, 80, &spec).has_perspective());
        let mut ext = Extension::default();
        ext.set(Slot::TransformVertical, 0.8);
        ext.set(Slot::TransformHorizontal, -0.3);
        ext.set(Slot::TransformAspect, 0.2);
        spec.set_extension(ext);
        spec.set_adjustments([0.0, 0.0, 0.1, 0.1, 0.9, 0.9, 3.0]);
        let g = Geometry::new(120, 80, &spec);
        assert!(g.has_perspective());
        for p in [[0.2, 0.3], [0.5, 0.5], [0.9, 0.1]] {
            let back = g.forward(g.inverse(p));
            assert!(
                (back[0] - p[0]).abs() < 1e-4 && (back[1] - p[1]).abs() < 1e-4,
                "{back:?}"
            );
        }
        let mut only_v = EditSpec::neutral();
        let mut e = Extension::default();
        e.set(Slot::TransformVertical, 1.0);
        only_v.set_extension(e);
        let m = perspective(&only_v).unwrap();
        let (top_left, _) = project(&m, [0.0, 0.0]);
        let (bottom_left, _) = project(&m, [0.0, 1.0]);
        assert!(
            top_left[0] < 0.0 && bottom_left[0] > 0.0,
            "{top_left:?} {bottom_left:?}"
        );
    }
}
