//! 자동 Upright(G6): 직선을 찾아 수평 각도·원근(수직·수평) 값을 정한다.
//!
//! 1. [`detect`]가 밝기 영상에서 기울기 방향이 비슷한 이웃 화소를 묶어(선 지지 영역) 긴 영역만
//!    선분으로 남긴다(LSD 방식을 줄인 것).
//! 2. [`solve`]가 선분을 거의 가로·거의 세로로 나누고, 편집 명세의 구도 변환([`Geometry`])을
//!    그대로 적용했을 때 가로선은 수평, 세로선은 수직에 가깝도록 값을 탐색한다. 변환 식을 다시
//!    유도하지 않고 실제 표시·출력과 같은 변환을 평가하므로 부호·축 약속이 어긋날 수 없다.
use crate::edit::EditSpec;
use crate::extension::Slot;
use crate::geometry::Geometry;

/// 선분(정규 좌표 0~1, 끝점 둘).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// 한쪽 끝.
    pub a: [f32; 2],
    /// 다른 끝.
    pub b: [f32; 2],
}

/// Lightroom Upright 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 균형: 전체와 같되 원근 값이 커질수록 벌점을 준다.
    Auto,
    /// 수평만(회전).
    Level,
    /// 수평 + 세로선 평행(수직 원근).
    Vertical,
    /// 수평 + 수직·수평 원근.
    Full,
}

/// 찾은 보정 값. 편집 명세의 범위(각도 ±45°, 원근 −1~1) 안이다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Correction {
    /// 수평 각도(도).
    pub angle: f32,
    /// 수직 원근.
    pub vertical: f32,
    /// 수평 원근.
    pub horizontal: f32,
}

impl Correction {
    /// 명세에 적용한다. 자르기와 가로세로비·배율은 그대로 둔다.
    pub fn apply(self, spec: &mut EditSpec) {
        let mut adjustments = spec.adjustments();
        adjustments[6] = self.angle;
        spec.set_adjustments(adjustments);
        let mut ext = spec.extension();
        ext.set(Slot::TransformVertical, self.vertical);
        ext.set(Slot::TransformHorizontal, self.horizontal);
        spec.set_extension(ext);
    }
}

/// 이웃 화소를 같은 선으로 묶는 기울기 방향 허용 오차(라디안, 22.5°).
const ANGLE_TOLERANCE: f32 = std::f32::consts::PI / 8.0;

/// 밝기 영상(행 우선, `width × height`)에서 선분을 찾는다. 좌표는 이 영상의 정규 좌표다.
pub fn detect(luma: &[f32], width: u32, height: u32) -> Vec<Segment> {
    let (w, h) = (width as usize, height as usize);
    if w < 8 || h < 8 || luma.len() != w * h {
        return Vec::new();
    }
    // 선형 광량은 밝은 쪽 기울기가 지나치게 크므로 제곱근으로 고르게 한다. 계단(에일리어싱)이
    // 선을 끊지 않도록 [1 2 1] 흐림을 가로·세로로 한 번씩 건다.
    let root: Vec<f32> = luma.iter().map(|x| x.max(0.0).sqrt()).collect();
    let blur = |src: &[f32], dx: usize, dy: usize| -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let prev = src[(y.saturating_sub(dy)) * w + x.saturating_sub(dx)];
                let next = src[(y + dy).min(h - 1) * w + (x + dx).min(w - 1)];
                0.25 * prev + 0.5 * src[i] + 0.25 * next
            })
            .collect()
    };
    let v = blur(&blur(&root, 1, 0), 0, 1);
    let mut magnitude = vec![0f32; w * h];
    let mut direction = vec![0f32; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let at = |dx: isize, dy: isize| {
                v[(y as isize + dy) as usize * w + (x as isize + dx) as usize]
            };
            let gx =
                at(1, -1) + 2.0 * at(1, 0) + at(1, 1) - at(-1, -1) - 2.0 * at(-1, 0) - at(-1, 1);
            let gy =
                at(-1, 1) + 2.0 * at(0, 1) + at(1, 1) - at(-1, -1) - 2.0 * at(0, -1) - at(1, -1);
            magnitude[y * w + x] = (gx * gx + gy * gy).sqrt();
            direction[y * w + x] = gy.atan2(gx);
        }
    }
    // 문턱값: 전체 화소 기울기의 상위 10%와 절대 하한 중 큰 값.
    let mut sorted = magnitude.clone();
    sorted.sort_by(f32::total_cmp);
    let threshold = sorted[sorted.len() * 90 / 100].max(0.02);
    let mut seeds: Vec<usize> = (0..w * h).filter(|&i| magnitude[i] > threshold).collect();
    seeds.sort_by(|&a, &b| magnitude[b].total_cmp(&magnitude[a]));
    let mut used = vec![false; w * h];
    let min_length = (0.03 * w.max(h) as f32).max(12.0);
    let mut segments = Vec::new();
    for seed in seeds {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        // 방향은 π 주기이므로 두 배 각의 평균으로 누적한다.
        let (mut c2, mut s2) = ((2.0 * direction[seed]).cos(), (2.0 * direction[seed]).sin());
        let mut region = vec![seed];
        let mut next = 0;
        while next < region.len() {
            let i = region[next];
            next += 1;
            let (x, y) = (i % w, i / w);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let (nx, ny) = (x as isize + dx, y as isize + dy);
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if used[j] || magnitude[j] <= threshold {
                        continue;
                    }
                    let mean = 0.5 * s2.atan2(c2);
                    let mut diff = (direction[j] - mean).rem_euclid(std::f32::consts::PI);
                    if diff > std::f32::consts::FRAC_PI_2 {
                        diff = std::f32::consts::PI - diff;
                    }
                    if diff > ANGLE_TOLERANCE {
                        continue;
                    }
                    used[j] = true;
                    c2 += (2.0 * direction[j]).cos();
                    s2 += (2.0 * direction[j]).sin();
                    region.push(j);
                }
            }
        }
        if region.len() < 10 {
            continue;
        }
        if let Some(segment) = fit(&region, w, h, min_length) {
            segments.push(segment);
        }
    }
    segments
}

/// 영역의 주축으로 선분을 만든다. 짧거나 두꺼우면 `None`.
fn fit(region: &[usize], w: usize, h: usize, min_length: f32) -> Option<Segment> {
    let n = region.len() as f64;
    let (mut mx, mut my) = (0.0, 0.0);
    for &i in region {
        mx += (i % w) as f64 + 0.5;
        my += (i / w) as f64 + 0.5;
    }
    let (mx, my) = (mx / n, my / n);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &i in region {
        let (dx, dy) = ((i % w) as f64 + 0.5 - mx, (i / w) as f64 + 0.5 - my);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (ex, ey) = (theta.cos(), theta.sin());
    let (mut lo, mut hi, mut wlo, mut whi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &i in region {
        let (dx, dy) = ((i % w) as f64 + 0.5 - mx, (i / w) as f64 + 0.5 - my);
        let along = dx * ex + dy * ey;
        let across = -dx * ey + dy * ex;
        lo = lo.min(along);
        hi = hi.max(along);
        wlo = wlo.min(across);
        whi = whi.max(across);
    }
    let length = (hi - lo) as f32;
    let thickness = ((whi - wlo) as f32).max(1.0);
    if length < min_length || length < 5.0 * thickness {
        return None;
    }
    let point = |t: f64| {
        [
            ((mx + ex * t) / w as f64) as f32,
            ((my + ey * t) / h as f64) as f32,
        ]
    };
    Some(Segment {
        a: point(lo),
        b: point(hi),
    })
}

/// 분류한 선분. 길이는 가중치다.
struct Line {
    segment: Segment,
    vertical: bool,
    weight: f32,
}

/// 선을 가로(±30°)·세로(±30°)로 나눈다. `size`는 방향 적용 이미지 픽셀 크기다.
fn classify(segments: &[Segment], size: (u32, u32)) -> Vec<Line> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    segments
        .iter()
        .filter_map(|s| {
            let (dx, dy) = ((s.b[0] - s.a[0]) * w, (s.b[1] - s.a[1]) * h);
            let length = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
            let from_horizontal = angle.min(180.0 - angle);
            let from_vertical = (angle - 90.0).abs();
            if from_horizontal <= 30.0 {
                Some(Line {
                    segment: *s,
                    vertical: false,
                    weight: length,
                })
            } else if from_vertical <= 30.0 {
                Some(Line {
                    segment: *s,
                    vertical: true,
                    weight: length,
                })
            } else {
                None
            }
        })
        .collect()
}

/// 후보 보정의 비용: 선마다 축에서 벗어난 각의 강건 비용(Geman–McClure, σ = 2°) × 길이.
fn cost(lines: &[Line], size: (u32, u32), base: &EditSpec, c: Correction, mode: Mode) -> f32 {
    let mut spec = *base;
    c.apply(&mut spec);
    let geometry = Geometry::new(size.0, size.1, &spec);
    let (gw, gh) = geometry.output_size();
    let sigma2 = 4.0;
    let mut total = 0.0;
    let mut weight = 0.0;
    for line in lines {
        let a = geometry.forward(line.segment.a);
        let b = geometry.forward(line.segment.b);
        let (dx, dy) = ((b[0] - a[0]) * gw as f32, (b[1] - a[1]) * gh as f32);
        let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
        let deviation = if line.vertical {
            angle - 90.0
        } else {
            angle.min(180.0 - angle)
        };
        let d2 = deviation * deviation;
        total += line.weight * d2 / (d2 + sigma2);
        weight += line.weight;
    }
    if weight > 0.0 {
        total /= weight;
    }
    if mode == Mode::Auto {
        // 원근 값 0.5에서 약 5°짜리 오차 하나와 같은 벌점이다.
        total += 0.3 * (c.vertical * c.vertical + c.horizontal * c.horizontal);
    }
    total
}

/// 선분(방향 적용 이미지의 정규 좌표)과 이미지 픽셀 크기로 보정 값을 찾는다.
/// 쓸 만한 선이 없으면 `None`이다. `base`의 자르기·가로세로비·배율은 그대로 쓴다.
pub fn solve(
    segments: &[Segment],
    size: (u32, u32),
    base: &EditSpec,
    mode: Mode,
) -> Option<Correction> {
    let lines = classify(segments, size);
    let has_vertical = lines.iter().any(|l| l.vertical);
    let has_horizontal = lines.iter().any(|l| !l.vertical);
    if lines.is_empty() {
        return None;
    }
    let use_vertical = matches!(mode, Mode::Vertical | Mode::Full | Mode::Auto) && has_vertical;
    let use_horizontal = matches!(mode, Mode::Full | Mode::Auto) && has_horizontal;
    let eval = |c: Correction| cost(&lines, size, base, c, mode);
    // 1) 거친 격자.
    let mut best = Correction {
        angle: 0.0,
        vertical: 0.0,
        horizontal: 0.0,
    };
    let mut best_cost = eval(best);
    let angles: Vec<f32> = (-20..=20).map(|i| i as f32).collect();
    let perspective: Vec<f32> = (-10..=10).map(|i| i as f32 / 10.0).collect();
    let verticals: &[f32] = if use_vertical { &perspective } else { &[0.0] };
    let horizontals: Vec<f32> = if use_horizontal {
        (-5..=5).map(|i| i as f32 / 5.0).collect()
    } else {
        vec![0.0]
    };
    for &angle in &angles {
        for &vertical in verticals {
            for &horizontal in &horizontals {
                let c = Correction {
                    angle,
                    vertical,
                    horizontal,
                };
                let value = eval(c);
                if value < best_cost {
                    best = c;
                    best_cost = value;
                }
            }
        }
    }
    // 2) 좌표 하강으로 다듬는다.
    let mut steps = [0.5f32, 0.05, 0.05];
    while steps[0] > 0.01 {
        let mut improved = false;
        for (k, step) in steps.iter().enumerate() {
            if (k == 1 && !use_vertical) || (k == 2 && !use_horizontal) {
                continue;
            }
            for sign in [-1.0, 1.0] {
                let mut c = best;
                match k {
                    0 => c.angle = (c.angle + sign * step).clamp(-45.0, 45.0),
                    1 => c.vertical = (c.vertical + sign * step).clamp(-1.0, 1.0),
                    _ => c.horizontal = (c.horizontal + sign * step).clamp(-1.0, 1.0),
                }
                let value = eval(c);
                if value < best_cost {
                    best = c;
                    best_cost = value;
                    improved = true;
                }
            }
        }
        if !improved {
            for s in &mut steps {
                *s *= 0.5;
            }
        }
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 보정된 공간의 가로·세로 선분을 정해 둔 보정의 역변환으로 관측 선분을 만든다.
    fn observed(truth: Correction, size: (u32, u32)) -> Vec<Segment> {
        let mut spec = EditSpec::neutral();
        truth.apply(&mut spec);
        let geometry = Geometry::new(size.0, size.1, &spec);
        let mut out = Vec::new();
        for i in 1..6 {
            let x = i as f32 / 6.0;
            out.push(Segment {
                a: geometry.inverse([x, 0.2]),
                b: geometry.inverse([x, 0.8]),
            });
            let y = 0.15 + i as f32 / 8.0;
            out.push(Segment {
                a: geometry.inverse([0.2, y]),
                b: geometry.inverse([0.8, y]),
            });
        }
        out
    }

    /// 각 방식이 알려진 기울기·원근을 되찾는다.
    #[test]
    fn solver_recovers_known_correction() {
        let size = (1200, 800);
        let neutral = EditSpec::neutral();
        let tilted = observed(
            Correction {
                angle: 3.0,
                vertical: 0.0,
                horizontal: 0.0,
            },
            size,
        );
        let level = solve(&tilted, size, &neutral, Mode::Level).unwrap();
        assert!((level.angle - 3.0).abs() < 0.1, "{level:?}");
        assert_eq!((level.vertical, level.horizontal), (0.0, 0.0));

        let truth = Correction {
            angle: -2.0,
            vertical: 0.4,
            horizontal: 0.0,
        };
        let keystone = observed(truth, size);
        let vertical = solve(&keystone, size, &neutral, Mode::Vertical).unwrap();
        assert!((vertical.angle - truth.angle).abs() < 0.2, "{vertical:?}");
        assert!(
            (vertical.vertical - truth.vertical).abs() < 0.03,
            "{vertical:?}"
        );
        // 수평만 고치면 세로선 수렴은 남는다.
        let only_level = solve(&keystone, size, &neutral, Mode::Level).unwrap();
        assert_eq!(only_level.vertical, 0.0);

        let truth = Correction {
            angle: 1.0,
            vertical: -0.3,
            horizontal: 0.35,
        };
        let full = solve(&observed(truth, size), size, &neutral, Mode::Full).unwrap();
        assert!((full.angle - truth.angle).abs() < 0.3, "{full:?}");
        assert!((full.vertical - truth.vertical).abs() < 0.05, "{full:?}");
        assert!(
            (full.horizontal - truth.horizontal).abs() < 0.05,
            "{full:?}"
        );
        // 자동은 벌점 때문에 값이 조금 작거나 같다.
        let auto = solve(&observed(truth, size), size, &neutral, Mode::Auto).unwrap();
        assert!(auto.vertical.abs() <= full.vertical.abs() + 1e-3);
        assert!(solve(&[], size, &neutral, Mode::Auto).is_none());
    }

    /// 기울어진 막대 영상에서 선분을 찾고, 수평 방식이 그 기울기를 되돌린다.
    #[test]
    fn detector_finds_tilted_lines() {
        let (w, h) = (240u32, 160u32);
        let tilt = 4f32.to_radians();
        let mut luma = vec![0.1f32; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                // 기울어진 좌표계에서 가로 띠(40px 간격, 두께 6px).
                let (cx, cy) = (x as f32 - 120.0, y as f32 - 80.0);
                let v = (-cx * tilt.sin() + cy * tilt.cos()).rem_euclid(40.0);
                // 가장자리 1px을 부분 덮임으로 칠한다(렌즈 흐림이 있는 실제 영상처럼).
                let cover = (v + 0.5).min(6.5 - v).clamp(0.0, 1.0);
                luma[(y * w + x) as usize] = 0.1 + 0.7 * cover;
            }
        }
        let segments = detect(&luma, w, h);
        assert!(segments.len() >= 4, "{}", segments.len());
        // 길이 가중으로 90% 이상이 4° 근처다(모서리에서 잘린 짧은 선은 계단 때문에 조금 벗어난다).
        let (mut good, mut total) = (0.0, 0.0);
        for s in &segments {
            let (dx, dy) = ((s.b[0] - s.a[0]) * w as f32, (s.b[1] - s.a[1]) * h as f32);
            let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
            let off = angle.min(180.0 - angle);
            let length = (dx * dx + dy * dy).sqrt();
            total += length;
            if (off - 4.0).abs() < 0.5 {
                good += length;
            }
        }
        assert!(good > 0.9 * total, "{good}/{total}");
        let c = solve(&segments, (w, h), &EditSpec::neutral(), Mode::Level).unwrap();
        let mut spec = EditSpec::neutral();
        c.apply(&mut spec);
        // 보정 뒤에는 선이 수평에 가깝다.
        let geometry = Geometry::new(w, h, &spec);
        let (gw, gh) = geometry.output_size();
        assert!(
            (c.angle + 4.0).abs() < 0.3 || (c.angle - 4.0).abs() < 0.3,
            "{c:?}"
        );
        let longest = segments
            .iter()
            .max_by(|p, q| {
                let len = |s: &Segment| {
                    ((s.b[0] - s.a[0]) * w as f32).hypot((s.b[1] - s.a[1]) * h as f32)
                };
                len(p).total_cmp(&len(q))
            })
            .unwrap();
        let (a, b) = (geometry.forward(longest.a), geometry.forward(longest.b));
        let angle = ((b[1] - a[1]) * gh as f32)
            .atan2((b[0] - a[0]) * gw as f32)
            .to_degrees();
        assert!(angle.abs() < 0.3, "{angle} {c:?}");
        assert!(detect(&vec![0.5; 64 * 64], 64, 64).is_empty());
    }
}
