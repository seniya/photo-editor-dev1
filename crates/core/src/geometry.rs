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
        [
            (self.cos * x + self.sin * y) / self.width + 0.5,
            (-self.sin * x + self.cos * y) / self.height + 0.5,
        ]
    }

    /// 공유 역변환과 최근접 표본으로 RGBA를 만든다. GPU 표시의 표본 방식과 같다.
    pub fn apply(&self, rgba: Vec<u8>, width: u32, height: u32) -> Option<(Vec<u8>, u32, u32)> {
        if width == 0 || height == 0 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
            return None;
        }
        if self.crop == [0.0, 0.0, 1.0, 1.0] && self.sin == 0.0 {
            return Some((rgba, width, height));
        }
        let (w, h) = self.output_size();
        let mut output = vec![0; w as usize * h as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let uv = self.inverse([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]);
                let sx = (uv[0] * width as f32)
                    .floor()
                    .clamp(0.0, (width - 1) as f32) as usize;
                let sy = (uv[1] * height as f32)
                    .floor()
                    .clamp(0.0, (height - 1) as f32) as usize;
                let from = (sy * width as usize + sx) * 4;
                let to = (y as usize * w as usize + x as usize) * 4;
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
}
