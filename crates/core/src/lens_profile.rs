//! 렌즈 프로필 자동 보정(roadmap_132 G8): 프로필의 왜곡·비네팅 곡선을 수동 렌즈 값([`Lens`])에 맞춘다.
//!
//! 프로필 출처는 둘이다. 앱은 렌즈 자료를 배포하지 않는다(ADR-0153).
//! - DNG 내장 보정(OpcodeList3의 `WarpRectilinear`·`FixVignetteRadial`): [`parse_opcode_list`]
//! - 사용자가 지정한 lensfun 자료 폴더: [`LensfunDistortion`]·[`LensfunVignetting`]
//!
//! 우리 모델은 왜곡 p = c + (q−c)(1 + k r²), 비네팅 2^(EV·smoothstep)이고 반지름 1은 중심에서
//! 가장 먼 모서리다. 프로필 곡선을 반지름 0~1에서 면적 가중 최소제곱으로 맞춘다.
use crate::lens::Lens;

/// 왜곡 계수 범위(수동 슬라이더와 같다).
const K_RANGE: (f64, f64) = (-0.25, 0.5);

/// 반지름 표본 수.
const SAMPLES: usize = 64;

/// 보정된 반지름 r(0~1)에서 원본을 찾을 배율 f(r) = 원본 반지름 / 보정 반지름을 k로 맞춘다.
/// f는 f(0)으로 나눠 중심 배율을 1로 둔다(전체 배율은 무시한다).
pub fn fit_distortion(factor: impl Fn(f64) -> f64) -> f32 {
    let f0 = factor(0.0);
    if !f0.is_finite() || f0 <= 0.0 {
        return 0.0;
    }
    let (mut num, mut den) = (0.0, 0.0);
    for i in 1..=SAMPLES {
        let r = i as f64 / SAMPLES as f64;
        let y = factor(r) / f0 - 1.0;
        // 면적 가중(r)으로 1 + k r² 와 맞춘다.
        num += r * r * r * y;
        den += r * r.powi(4);
    }
    (num / den).clamp(K_RANGE.0, K_RANGE.1) as f32
}

/// 반지름 r(0~1)의 밝기 보정 배율(1 이상이 밝힘)을 (EV, 반경, 중간점)으로 맞춘다.
/// 어둡게 하는 프로필(배율 < 1)은 우리 모델이 표현하지 못해 0 EV가 된다.
pub fn fit_vignette(gain: impl Fn(f64) -> f64) -> (f32, f32, f32) {
    let target: Vec<(f64, f64)> = (1..=SAMPLES)
        .map(|i| {
            let r = i as f64 / SAMPLES as f64;
            (r, gain(r).max(1e-6).log2())
        })
        .collect();
    let mut best = (0.0f64, 1.0f64, 0.5f64, f64::MAX);
    for radius_step in 0..=30 {
        let radius = 0.5 + radius_step as f64 * 0.05;
        for mid_step in 0..=40 {
            let mid = 0.1 + mid_step as f64 * 0.02;
            let shape = |r: f64| {
                let t = ((r / radius - mid) / (1.0 - mid)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let (mut num, mut den) = (0.0, 0.0);
            for &(r, y) in &target {
                let s = shape(r);
                num += r * s * y;
                den += r * s * s;
            }
            if den <= 0.0 {
                continue;
            }
            let ev = (num / den).clamp(0.0, 3.0);
            let error: f64 = target
                .iter()
                .map(|&(r, y)| r * (ev * shape(r) - y).powi(2))
                .sum();
            if error < best.3 {
                best = (ev, radius, mid, error);
            }
        }
    }
    (best.0 as f32, best.1 as f32, best.2 as f32)
}

/// 맞춘 값을 렌즈 값으로 묶는다. 중심은 방향 적용 후 정규 좌표(0.25~0.75로 자른다).
pub fn lens_values(
    distortion: Option<f32>,
    vignette: Option<(f32, f32, f32)>,
    center: [f32; 2],
) -> Option<Lens> {
    let mut values = crate::lens::NEUTRAL;
    values[1] = center[0].clamp(0.25, 0.75);
    values[2] = center[1].clamp(0.25, 0.75);
    if let Some(k) = distortion {
        values[0] = k;
    }
    if let Some((ev, radius, mid)) = vignette {
        values[3] = ev;
        values[4] = radius.clamp(0.25, 2.0);
        values[5] = mid.clamp(0.1, 0.9);
    }
    Lens::new(values)
}

/// DNG `WarpRectilinear`(opcode 1): 보정 좌표에서 원본을 찾는 반경·접선 다항식.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DngWarp {
    /// kr0~kr3: f(r) = kr0 + kr1 r² + kr2 r⁴ + kr3 r⁶ (첫 평면).
    pub radial: [f64; 4],
    /// 광학 중심(원본 그림 정규 좌표).
    pub center: [f64; 2],
}

/// DNG `FixVignetteRadial`(opcode 3): 배율 g(r) = 1 + k0 r² + … + k4 r¹⁰.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DngVignette {
    /// k0~k4.
    pub k: [f64; 5],
    /// 광학 중심(원본 그림 정규 좌표).
    pub center: [f64; 2],
}

/// DNG OpcodeList에서 읽은 렌즈 보정.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DngOpcodes {
    /// 왜곡.
    pub warp: Option<DngWarp>,
    /// 비네팅.
    pub vignette: Option<DngVignette>,
}

impl DngWarp {
    /// 반지름(DNG와 우리 모두 중심에서 가장 먼 모서리가 1)의 배율.
    pub fn factor(&self, r: f64) -> f64 {
        let r2 = r * r;
        let [a, b, c, d] = self.radial;
        a + r2 * (b + r2 * (c + r2 * d))
    }
}

impl DngVignette {
    /// 반지름의 밝기 배율.
    pub fn gain(&self, r: f64) -> f64 {
        let r2 = r * r;
        let mut power = r2;
        let mut g = 1.0;
        for k in self.k {
            g += k * power;
            power *= r2;
        }
        g
    }
}

/// OpcodeList(DNG 1.3+, 항상 큰 끝)에서 왜곡·비네팅만 읽는다. 다른 opcode는 건너뛴다.
pub fn parse_opcode_list(bytes: &[u8]) -> DngOpcodes {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let f64_at = |at: usize| -> Option<f64> {
        Some(f64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?)).filter(|v| v.is_finite())
    };
    let mut out = DngOpcodes::default();
    let Some(count) = u32_at(0) else {
        return out;
    };
    let mut at = 4usize;
    for _ in 0..count.min(64) {
        let (Some(id), Some(size)) = (u32_at(at), u32_at(at + 12)) else {
            break;
        };
        let body = at + 16;
        match id {
            1 => {
                // 평면 수, 평면마다 kr0..kr3·kt0·kt1, 그 뒤 중심 x·y.
                if let Some(planes) = u32_at(body).filter(|&n| (1..=4).contains(&n)) {
                    let read = |i: usize| f64_at(body + 4 + i * 8);
                    let centre = body + 4 + planes as usize * 48;
                    if let (Some(a), Some(b), Some(c), Some(d), Some(cx), Some(cy)) = (
                        read(0),
                        read(1),
                        read(2),
                        read(3),
                        f64_at(centre),
                        f64_at(centre + 8),
                    ) {
                        out.warp = Some(DngWarp {
                            radial: [a, b, c, d],
                            center: [cx, cy],
                        });
                    }
                }
            }
            3 => {
                let read = |i: usize| f64_at(body + i * 8);
                if let (Some(k0), Some(k1), Some(k2), Some(k3), Some(k4), Some(cx), Some(cy)) = (
                    read(0),
                    read(1),
                    read(2),
                    read(3),
                    read(4),
                    read(5),
                    read(6),
                ) {
                    out.vignette = Some(DngVignette {
                        k: [k0, k1, k2, k3, k4],
                        center: [cx, cy],
                    });
                }
            }
            _ => {}
        }
        let Some(next) = body.checked_add(size as usize) else {
            break;
        };
        at = next;
    }
    out
}

/// 풀 프레임 대각선(mm).
const FULL_FRAME_DIAGONAL: f64 = 43.266_615_305_567_87;

/// lensfun 보정 센서(렌즈 항목의 크롭 팩터·가로세로비).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensor {
    /// 크롭 팩터.
    pub crop: f64,
    /// 가로세로비(긴 변 / 짧은 변, 1 이상).
    pub aspect: f64,
}

impl Sensor {
    /// 대각선 절반(mm).
    pub fn half_diagonal(self) -> f64 {
        FULL_FRAME_DIAGONAL / self.crop / 2.0
    }
    /// 짧은 변 절반(mm).
    pub fn half_short(self) -> f64 {
        self.half_diagonal() / self.aspect.max(1.0).hypot(1.0)
    }
}

/// lensfun 왜곡 모델(Hugin 좌표: 반지름 1 = 보정 센서 짧은 변 절반). 값은 원본 반지름 / 보정 반지름.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LensfunDistortion {
    /// r_d = r_u (1 − k1 + k1 r_u²).
    Poly3(f64),
    /// r_d = r_u (1 + k1 r_u² + k2 r_u⁴).
    Poly5(f64, f64),
    /// r_d = r_u (a r_u³ + b r_u² + c r_u + 1 − a − b − c).
    PtLens(f64, f64, f64),
}

impl LensfunDistortion {
    /// Hugin 반지름의 배율.
    pub fn factor(self, r: f64) -> f64 {
        match self {
            Self::Poly3(k1) => 1.0 - k1 + k1 * r * r,
            Self::Poly5(k1, k2) => 1.0 + k1 * r * r + k2 * r.powi(4),
            Self::PtLens(a, b, c) => a * r.powi(3) + b * r * r + c * r + 1.0 - a - b - c,
        }
    }

    /// 두 초점거리 사이를 선형 보간한다(같은 모델일 때만).
    pub fn lerp(self, other: Self, t: f64) -> Self {
        let l = |a: f64, b: f64| a + (b - a) * t;
        match (self, other) {
            (Self::Poly3(a), Self::Poly3(b)) => Self::Poly3(l(a, b)),
            (Self::Poly5(a1, a2), Self::Poly5(b1, b2)) => Self::Poly5(l(a1, b1), l(a2, b2)),
            (Self::PtLens(a1, a2, a3), Self::PtLens(b1, b2, b3)) => {
                Self::PtLens(l(a1, b1), l(a2, b2), l(a3, b3))
            }
            _ => self,
        }
    }

    /// 우리 반지름(이 사진 대각선 절반 = 1)의 배율. `camera`는 이 사진의 센서다.
    pub fn factor_for(self, calibration: Sensor, camera: Sensor) -> impl Fn(f64) -> f64 {
        let scale = camera.half_diagonal() / calibration.half_short();
        move |r| self.factor(r * scale)
    }
}

/// lensfun 비네팅 `pa`(반지름 1 = 보정 센서 대각선 절반): 보정 배율 = 1 / (1 + k1 r² + k2 r⁴ + k3 r⁶).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensfunVignetting {
    /// k1~k3.
    pub k: [f64; 3],
}

impl LensfunVignetting {
    /// 우리 반지름의 밝기 보정 배율.
    pub fn gain_for(self, calibration: Sensor, camera: Sensor) -> impl Fn(f64) -> f64 {
        let scale = camera.half_diagonal() / calibration.half_diagonal();
        move |r| {
            let r2 = (r * scale).powi(2);
            let c = 1.0 + r2 * (self.k[0] + r2 * (self.k[1] + r2 * self.k[2]));
            if c > 1e-3 { 1.0 / c } else { 1.0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 우리 모델 자체의 곡선은 그대로 되찾는다.
    #[test]
    fn fits_recover_own_model() {
        let k = fit_distortion(|r| 1.0 + 0.12 * r * r);
        assert!((k - 0.12).abs() < 1e-4, "{k}");
        assert!((fit_distortion(|r| 2.0 * (1.0 - 0.05 * r * r)) + 0.05).abs() < 1e-4);
        let (ev, radius, mid) = fit_vignette(|r| {
            let t = ((r - 0.4) / 0.6).clamp(0.0, 1.0);
            (1.2 * t * t * (3.0 - 2.0 * t)).exp2()
        });
        assert!((ev - 1.2).abs() < 0.05, "{ev}");
        assert!(
            (radius - 1.0).abs() < 0.06 && (mid - 0.4).abs() < 0.05,
            "{radius} {mid}"
        );
        // 어둡게 하는 곡선은 표현하지 못해 0 EV.
        assert_eq!(fit_vignette(|r| 1.0 - 0.3 * r * r).0, 0.0);
        let lens = lens_values(Some(0.1), Some((1.0, 1.0, 0.5)), [0.5, 0.52]).unwrap();
        assert_eq!(lens.values(), [0.1, 0.5, 0.52, 1.0, 1.0, 0.5]);
    }

    /// DNG OpcodeList 바이트에서 왜곡·비네팅을 읽고 모르는 opcode는 건너뛴다.
    #[test]
    fn parses_dng_opcode_list() {
        let mut bytes = 3u32.to_be_bytes().to_vec();
        let mut opcode = |id: u32, body: Vec<u8>| {
            bytes.extend(id.to_be_bytes());
            bytes.extend(0x0103_0000u32.to_be_bytes());
            bytes.extend(1u32.to_be_bytes());
            bytes.extend((body.len() as u32).to_be_bytes());
            bytes.extend(body);
        };
        let f = |v: &[f64]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        opcode(9, vec![0; 12]);
        let mut warp = 1u32.to_be_bytes().to_vec();
        warp.extend(f(&[1.0, -0.02, 0.01, 0.0, 0.0, 0.0, 0.5, 0.49]));
        opcode(1, warp);
        opcode(3, f(&[0.3, 0.1, 0.0, 0.0, 0.0, 0.5, 0.5]));
        let parsed = parse_opcode_list(&bytes);
        let warp = parsed.warp.unwrap();
        assert_eq!(warp.radial, [1.0, -0.02, 0.01, 0.0]);
        assert_eq!(warp.center, [0.5, 0.49]);
        assert!((warp.factor(1.0) - 0.99).abs() < 1e-12);
        let vignette = parsed.vignette.unwrap();
        assert!((vignette.gain(1.0) - 1.4).abs() < 1e-12);
        assert_eq!(parse_opcode_list(&[0, 0]), DngOpcodes::default());
    }

    /// lensfun 좌표 환산: 같은 센서면 우리 반지름 1(모서리)은 Hugin 반지름 √(1+aspect²)이다.
    #[test]
    fn lensfun_scales_follow_sensor_geometry() {
        let sensor = Sensor {
            crop: 1.5,
            aspect: 1.5,
        };
        let poly = LensfunDistortion::Poly5(0.1, 0.0);
        let f = poly.factor_for(sensor, sensor);
        let corner = 1.5f64.hypot(1.0);
        assert!((f(1.0) - (1.0 + 0.1 * corner * corner)).abs() < 1e-9);
        // 더 작은 센서(크롭이 큰 카메라)는 같은 렌즈의 가운데만 본다.
        let small = Sensor {
            crop: 2.0,
            aspect: 1.5,
        };
        assert!(poly.factor_for(sensor, small)(1.0) < f(1.0));
        let vignette = LensfunVignetting {
            k: [-0.3, 0.0, 0.0],
        };
        assert!((vignette.gain_for(sensor, sensor)(1.0) - 1.0 / 0.7).abs() < 1e-9);
        let gain = vignette.gain_for(sensor, sensor);
        let (ev, radius, mid) = fit_vignette(&gain);
        // 맞춘 곡선이 가운데·모서리에서 프로필과 0.05 EV 안이다.
        for r in [0.5f64, 0.8, 1.0] {
            let t = ((r / radius as f64 - mid as f64) / (1.0 - mid as f64)).clamp(0.0, 1.0);
            let fitted = ev as f64 * t * t * (3.0 - 2.0 * t);
            assert!(
                (fitted - gain(r).log2()).abs() < 0.05,
                "{r}: {fitted} {}",
                gain(r).log2()
            );
        }
        assert_eq!(
            LensfunDistortion::Poly3(0.0).lerp(LensfunDistortion::Poly3(0.02), 0.5),
            LensfunDistortion::Poly3(0.01)
        );
    }
}
