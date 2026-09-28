//! 점 제거(E7)의 센서 원본 패치. 업로드할 영역 사본에서 대상 원 안의 화소를 원본 원의 같은
//! CFA 위상 화소로 바꾼다. 원본은 프레임 전체에서 읽으므로 다른 타일에 있어도 된다.
use photo_core::raw_frame::{CfaPattern, RawFrame};
use photo_core::spots::{Spot, Spots};

/// 업로드 영역(센서 좌표)에 걸치는 점 하나의 화소 단위 설정.
pub(crate) struct Patch {
    spot: Spot,
    /// 대상 중심(센서 px).
    center: [f32; 2],
    /// 반지름(px).
    radius: f32,
    /// 원본 이동량(CFA 주기의 배수, px).
    offset: [i64; 2],
    /// 힐링 보정: 위상(주기² 칸) × 채널의 평균 차이(대상 둘레 − 원본 둘레).
    delta: Vec<[f32; 4]>,
    period: u32,
}

/// CFA 주기(베이어 2, X-Trans 6, 그 밖 1).
fn period(cfa: &CfaPattern) -> u32 {
    match cfa {
        CfaPattern::Bayer(_) => 2,
        CfaPattern::XTrans(_) => 6,
        _ => 1,
    }
}

/// 영역 `(x, y, w, h)`(센서 px)에 걸치는 점의 패치 목록.
pub(crate) fn patches(frame: &RawFrame, spots: &Spots, region: (u32, u32, u32, u32)) -> Vec<Patch> {
    let meta = &frame.metadata;
    let a = meta.active_area;
    let short = a.width.min(a.height) as f32;
    let p = period(&meta.cfa);
    let (rx, ry, rw, rh) = region;
    spots
        .list()
        .into_iter()
        .filter_map(|spot| {
            let center = [
                a.left as f32 + spot.target[0] * a.width as f32,
                a.top as f32 + spot.target[1] * a.height as f32,
            ];
            let radius = spot.radius * short;
            let inside = center[0] + radius >= rx as f32
                && center[0] - radius <= (rx + rw) as f32
                && center[1] + radius >= ry as f32
                && center[1] - radius <= (ry + rh) as f32;
            if !inside {
                return None;
            }
            let step = |d: f32| ((d / p as f32).round() as i64) * i64::from(p);
            let offset = [
                step((spot.source[0] - spot.target[0]) * a.width as f32),
                step((spot.source[1] - spot.target[1]) * a.height as f32),
            ];
            let delta = if spot.heal {
                ring_delta(frame, center, radius, offset, p)
            } else {
                vec![[0.0; 4]; (p * p) as usize]
            };
            Some(Patch {
                spot,
                center,
                radius,
                offset,
                delta,
                period: p,
            })
        })
        .collect()
}

/// 대상·원본 둘레(반지름 1.05~1.35배)의 위상별 채널 평균 차이. 표본은 최대 약 2만 개다.
fn ring_delta(
    frame: &RawFrame,
    center: [f32; 2],
    radius: f32,
    offset: [i64; 2],
    p: u32,
) -> Vec<[f32; 4]> {
    let channels = frame.channels() as usize;
    let (w, h) = (
        frame.metadata.sensor_width as i64,
        frame.metadata.sensor_height as i64,
    );
    let phases = (p * p) as usize;
    let mut sums = vec![([0.0f64; 4], [0.0f64; 4], 0u32); phases];
    let outer = radius * 1.35;
    let area = std::f32::consts::PI * outer * outer;
    let stride = ((area / 20000.0).sqrt().ceil() as i64).max(1);
    // 위상을 유지하려고 주기의 배수로 건너뛴다.
    let stride = (stride + i64::from(p) - 1) / i64::from(p) * i64::from(p);
    let x0 = (center[0] - outer).floor() as i64;
    let y0 = (center[1] - outer).floor() as i64;
    for oy in 0..p as i64 {
        for ox in 0..p as i64 {
            let mut y = y0 + oy;
            while y as f32 <= center[1] + outer {
                let mut x = x0 + ox;
                while x as f32 <= center[0] + outer {
                    let d = ((x as f32 - center[0]).hypot(y as f32 - center[1])) / radius;
                    let (sx, sy) = (x + offset[0], y + offset[1]);
                    if (1.05..=1.35).contains(&d)
                        && (0..w).contains(&x)
                        && (0..h).contains(&y)
                        && (0..w).contains(&sx)
                        && (0..h).contains(&sy)
                    {
                        let phase = ((y.rem_euclid(i64::from(p))) * i64::from(p)
                            + x.rem_euclid(i64::from(p)))
                            as usize;
                        let t = frame.row(y as u32).unwrap();
                        let s = frame.row(sy as u32).unwrap();
                        for c in 0..channels.min(4) {
                            sums[phase].0[c] += f64::from(t[x as usize * channels + c]);
                            sums[phase].1[c] += f64::from(s[sx as usize * channels + c]);
                        }
                        sums[phase].2 += 1;
                    }
                    x += stride;
                }
                y += stride;
            }
        }
    }
    sums.into_iter()
        .map(|(t, s, n)| {
            if n == 0 {
                [0.0; 4]
            } else {
                std::array::from_fn(|c| ((t[c] - s[c]) / f64::from(n)) as f32)
            }
        })
        .collect()
}

/// 영역 사본 `packed`(원점 `origin`, 폭 `width`, 화소당 `stride`개 성분)에 패치를 적용한다.
pub(crate) fn apply(
    frame: &RawFrame,
    patches: &[Patch],
    packed: &mut [u16],
    origin: (u32, u32),
    size: (u32, u32),
    stride: usize,
) {
    let channels = frame.channels() as usize;
    let (w, h) = (
        frame.metadata.sensor_width as i64,
        frame.metadata.sensor_height as i64,
    );
    let white = f32::from(u16::MAX);
    for patch in patches {
        let x0 = ((patch.center[0] - patch.radius).floor() as i64).max(i64::from(origin.0));
        let x1 =
            ((patch.center[0] + patch.radius).ceil() as i64).min(i64::from(origin.0 + size.0) - 1);
        let y0 = ((patch.center[1] - patch.radius).floor() as i64).max(i64::from(origin.1));
        let y1 =
            ((patch.center[1] + patch.radius).ceil() as i64).min(i64::from(origin.1 + size.1) - 1);
        let p = i64::from(patch.period);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f32 + 0.5 - patch.center[0])
                    .hypot(y as f32 + 0.5 - patch.center[1]))
                    / patch.radius;
                let weight = patch.spot.weight(d);
                if weight <= 0.0 {
                    continue;
                }
                let (sx, sy) = (x + patch.offset[0], y + patch.offset[1]);
                if !(0..w).contains(&sx) || !(0..h).contains(&sy) {
                    continue;
                }
                let phase = (y.rem_euclid(p) * p + x.rem_euclid(p)) as usize;
                let source = frame.row(sy as u32).unwrap();
                let at = ((y as u32 - origin.1) as usize * size.0 as usize
                    + (x as u32 - origin.0) as usize)
                    * stride;
                for c in 0..channels.min(stride) {
                    let target = f32::from(packed[at + c]);
                    let value =
                        f32::from(source[sx as usize * channels + c]) + patch.delta[phase][c];
                    packed[at + c] = (target + weight * (value - target))
                        .round()
                        .clamp(0.0, white) as u16;
                }
            }
        }
    }
}
