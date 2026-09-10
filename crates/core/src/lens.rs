//! 수동 렌즈 보정의 CPU 기준 수학. 저장·GPU·정밀 입력이 같은 여섯 값을 사용한다.
//!
//! EXIF 방향 적용 후 전체 사진의 경계가 [0, 1]인 좌표를 사용한다. 자르기/수평의
//! 역변환 뒤 이 모듈로 원본 표본을 찾는다. 계약은 ADR-0055에 기록한다.

/// 왜곡·중심 x/y·비네팅 EV·반경·중간점의 고정 저장 순서와 기본값.
pub const NEUTRAL: [f32; 6] = [0.0, 0.5, 0.5, 0.0, 1.0, 0.5];

/// 검증된 수동 렌즈 값. 자동 프로파일 또는 제조사 opcode를 표현하지 않는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    values: [f32; 6],
}

impl Default for Lens {
    /// 기존 픽셀을 그대로 유지하는 기본값을 만든다.
    fn default() -> Self {
        Self { values: NEUTRAL }
    }
}

impl Lens {
    /// 여섯 값을 한 번에 검증하고 비유한 수와 범위 밖 입력을 클램프 없이 거부한다.
    pub fn new(values: [f32; 6]) -> Option<Self> {
        let bounds = [
            (-0.25, 0.5),
            (0.25, 0.75),
            (0.25, 0.75),
            (0.0, 3.0),
            (0.25, 2.0),
            (0.1, 0.9),
        ];
        values
            .iter()
            .zip(bounds)
            .all(|(&v, (min, max))| v.is_finite() && (min..=max).contains(&v))
            .then_some(Self { values })
    }

    /// 정밀 입력과 향후 버전 저장에 사용할 원래 값을 반환한다.
    pub fn values(self) -> [f32; 6] {
        self.values
    }

    /// 중심·반경 설정과 관계없이 실제로 픽셀 보정이 없는지 판정한다.
    pub fn is_identity(self) -> bool {
        self.values[0] == 0.0 && self.values[3] == 0.0
    }
}

/// 전체 사진의 종횡비를 고정한 역매핑. 타일/미리보기 크기로 다시 정규화하지 않는다.
#[derive(Clone, Copy, Debug)]
pub struct LensTransform {
    lens: Lens,
    aspect: [f32; 2],
    radius_squared: f32,
}

/// 선형 RGB의 bilinear 표본 네 개와 가중치. 범위 밖 영역은 표본 없이 검정으로 처리한다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    /// 왼쪽 위, 오른쪽 위, 왼쪽 아래, 오른쪽 아래의 픽셀 좌표.
    pub pixels: [[u32; 2]; 4],
    /// 각 표본의 가중치. 합은 부동소수점 오차 범위에서 1이다.
    pub weights: [f32; 4],
}

impl LensTransform {
    /// 방향 적용 후 원본 전체 크기로 만든다. 빈 사진은 거부하고 극단적 종횡비도 유한하다.
    pub fn new(width: u32, height: u32, lens: Lens) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let longest = width.max(height) as f32;
        let aspect = [width as f32 / longest, height as f32 / longest];
        let [_, cx, cy, ..] = lens.values;
        let far_x = cx.max(1.0 - cx) * aspect[0];
        let far_y = cy.max(1.0 - cy) * aspect[1];
        Some(Self {
            lens,
            aspect,
            radius_squared: far_x * far_x + far_y * far_y,
        })
    }

    /// 선택한 중심에서 가장 먼 모서리를 반경 1로 하는 픽셀 등방성 거리 제곱이다.
    fn radius_squared_at(self, point: [f32; 2]) -> f32 {
        let dx = (point[0] - self.lens.values[1]) * self.aspect[0];
        let dy = (point[1] - self.lens.values[2]) * self.aspect[1];
        (dx * dx + dy * dy) / self.radius_squared
    }

    /// 보정된 전체 사진 좌표 q에서 원본 p = c + (q-c)(1+k r²)를 찾는다.
    ///
    /// q는 사진 내부여야 하지만 반환 p는 밖일 수 있다. 양의 k는 원본 바깥을 요구하며
    /// 빈 경계를 만든다. k=0에서는 정확히 같은 좌표를 반환한다.
    pub fn source_coordinates(self, point: [f32; 2]) -> Option<[f32; 2]> {
        if !inside(point) {
            return None;
        }
        let [k, cx, cy, ..] = self.lens.values;
        if k == 0.0 {
            return Some(point);
        }
        let factor = 1.0 + k * self.radius_squared_at(point);
        Some([cx + (point[0] - cx) * factor, cy + (point[1] - cy) * factor])
    }

    /// 원본 표본 위치의 선형 RGB에 노출/톤보다 먼저 곱할 무채색 승수를 반환한다.
    ///
    /// r/반경이 중간점 이하일 때 1, 반경 이상일 때 2^EV다. 중간은 cubic smoothstep으로
    /// 연결한다. 중심과 반경은 왜곡과 같은 전체 사진 기준이며 RGB 클리핑은 여기서 하지 않는다.
    pub fn vignette_gain(self, source: [f32; 2]) -> Option<f32> {
        if !inside(source) {
            return None;
        }
        let [_, _, _, ev, radius, midpoint] = self.lens.values;
        if ev == 0.0 {
            return Some(1.0);
        }
        let r = self.radius_squared_at(source).sqrt() / radius;
        let t = ((r - midpoint) / (1.0 - midpoint)).clamp(0.0, 1.0);
        Some((ev * t * t * (3.0 - 2.0 * t)).exp2())
    }

    /// 역매핑한 좌표를 지정한 표본 해상도의 픽셀 중심과 bilinear 가중치로 옮긴다.
    ///
    /// 사진 경계 [0,1] 안의 반 픽셀은 가장자리 표본을 복제한다. 경계 밖은 None이며
    /// 호출자는 불투명 검정을 사용한다. 표본 해상도는 전체 사진 종횡비 계약을 바꾸지 않는다.
    pub fn footprint(self, point: [f32; 2], width: u32, height: u32) -> Option<Footprint> {
        let source = self.source_coordinates(point)?;
        if width == 0 || height == 0 || !inside(source) {
            return None;
        }
        let x = (source[0] * width as f32 - 0.5).clamp(0.0, (width - 1) as f32);
        let y = (source[1] * height as f32 - 0.5).clamp(0.0, (height - 1) as f32);
        // f32는 큰 u32의 마지막 두 픽셀을 구분하지 못하므로 정수 변환 뒤에도 제한한다.
        let x0 = (x.floor() as u32).min(width - 1);
        let y0 = (y.floor() as u32).min(height - 1);
        let x1 = x0.saturating_add(1).min(width - 1);
        let y1 = y0.saturating_add(1).min(height - 1);
        let dx = x - x.floor();
        let dy = y - y.floor();
        Some(Footprint {
            pixels: [[x0, y0], [x1, y0], [x0, y1], [x1, y1]],
            weights: [
                (1.0 - dx) * (1.0 - dy),
                dx * (1.0 - dy),
                (1.0 - dx) * dy,
                dx * dy,
            ],
        })
    }
}

/// 비유한 좌표를 포함해 닫힌 전체 사진 영역 밖을 거부한다.
fn inside(point: [f32; 2]) -> bool {
    point
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}
