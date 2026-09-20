//! 카메라 JPEG와 중립 현상의 대응 픽셀에서 추정하는 선택적 RGB 곡선.
//! 제조사 프로파일이나 색 정확도 보정이 아닌 장면별 외관 근사다.

/// sRGB 부호값 축을 균등 분할한 곡선 점 수.
pub const LOOK_POINTS: usize = 33;

/// 저장 후에도 같은 결과를 내는 16비트 고정점 RGB 곡선. 축과 값은 sRGB 부호값이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraLook {
    samples: [[u16; 3]; LOOK_POINTS],
}

impl CameraLook {
    /// 끝점과 단조성을 검증한다. 손상된 저장값을 조용히 보정하지 않는다.
    pub fn new(samples: [[u16; 3]; LOOK_POINTS]) -> Option<Self> {
        if samples[0] != [0; 3]
            || samples[LOOK_POINTS - 1] != [u16::MAX; 3]
            || samples
                .windows(2)
                .any(|p| (0..3).any(|c| p[0][c] > p[1][c]))
        {
            return None;
        }
        Some(Self { samples })
    }

    /// XMP 저장과 GPU 업로드에 같은 고정점 값을 제공한다.
    pub fn samples(&self) -> &[[u16; 3]; LOOK_POINTS] {
        &self.samples
    }

    /// 부호화된 RGB 채널을 보간한다. 범위 밖 값은 원래 값으로 보존한다.
    pub fn map(&self, value: f32, channel: usize) -> f32 {
        if channel >= 3 || !(0.0..1.0).contains(&value) {
            return value;
        }
        let pos = value * (LOOK_POINTS - 1) as f32;
        let index = pos.floor() as usize;
        let t = pos - index as f32;
        let a = f32::from(self.samples[index][channel]);
        let b = f32::from(self.samples[index + 1][channel]);
        (a + (b - a) * t) / f32::from(u16::MAX)
    }
}

/// 학습에 쓰지 않은 격자 블록의 RGB 평균 절대차(0~255)를 함께 반환한다.
#[derive(Debug, Clone, Copy)]
pub struct LookEstimate {
    /// 사용자가 선택해 저장할 곡선.
    pub look: CameraLook,
    /// 중립 현상과 참조의 차이.
    pub error_before: f32,
    /// 곡선을 적용한 결과와 참조의 차이.
    pub error_after: f32,
    /// 검증 블록의 밝기별 진단. 채택 임계값이나 최종 렌더 판정이 아니다.
    pub diagnostics: LookDiagnostics,
}

/// 참조의 최대 RGB 값으로 나눈 네 구간의 표본 오차와 포화 관측.
#[derive(Debug, Clone, Copy, Default)]
pub struct LookBand {
    /// 이 구간의 검증 픽셀 수.
    pub pixels: usize,
    /// 중립과 참조의 RGB 평균 절대차.
    pub mae_before: f32,
    /// 후보와 참조의 RGB 평균 절대차.
    pub mae_after: f32,
    /// 중립에서 한 채널 이상 255인 픽셀 수.
    pub clipped_before: usize,
    /// 후보에서 한 채널 이상 255인 픽셀 수.
    pub clipped_after: usize,
    /// 참조에서 한 채널 이상 255인 픽셀 수.
    pub clipped_reference: usize,
}

/// 원본의 관측 범위와 검증 블록 통계. 빈 구간은 표본 0으로 명시한다.
#[derive(Debug, Clone, Copy, Default)]
pub struct LookDiagnostics {
    /// 참조 최대 RGB 값의 64단계별 구간.
    pub bands: [LookBand; 4],
    /// 검증 원본의 채널별 최소값.
    pub observed_min: [u8; 3],
    /// 검증 원본의 채널별 최대값.
    pub observed_max: [u8; 3],
}

/// 같은 ROI의 검증 블록만 비교한다. 최종 GPU 출력에도 같은 입력 계약으로 사용할 수 있다.
pub fn diagnose(
    source: &[[u8; 3]],
    candidate: &[[u8; 3]],
    reference: &[[u8; 3]],
    width: usize,
) -> Option<LookDiagnostics> {
    if width == 0
        || source.is_empty()
        || source.len() > 65536
        || !source.len().is_multiple_of(width)
        || source.len() != candidate.len()
        || source.len() != reference.len()
    {
        return None;
    }
    let mut result = LookDiagnostics {
        observed_min: [255; 3],
        ..Default::default()
    };
    for (i, ((s, a), r)) in source.iter().zip(candidate).zip(reference).enumerate() {
        if ((i % width) / 8 + (i / width) / 8).is_multiple_of(2) {
            continue;
        }
        for (c, value) in s.iter().copied().enumerate() {
            result.observed_min[c] = result.observed_min[c].min(value);
            result.observed_max[c] = result.observed_max[c].max(value);
        }
        let band = &mut result.bands[usize::from(*r.iter().max()?) / 64];
        band.pixels += 1;
        band.clipped_before += usize::from(s.contains(&255));
        band.clipped_after += usize::from(a.contains(&255));
        band.clipped_reference += usize::from(r.contains(&255));
        for c in 0..3 {
            band.mae_before += f32::from(s[c].abs_diff(r[c]));
            band.mae_after += f32::from(a[c].abs_diff(r[c]));
        }
    }
    if result.bands.iter().all(|b| b.pixels == 0) {
        return None;
    }
    for band in &mut result.bands {
        if band.pixels > 0 {
            band.mae_before /= (band.pixels * 3) as f32;
            band.mae_after /= (band.pixels * 3) as f32;
        }
    }
    Some(result)
}

impl LookDiagnostics {
    /// 사용자 복사용 비식별 보고서에 표본 수와 계산 경계를 포함한다.
    pub fn report(&self) -> String {
        let mut text = format!(
            "검증 블록 RGB8 진단 · 최종 GPU 출력/E2c 판정 아님\n관측 범위 {:?}..{:?}\n",
            self.observed_min, self.observed_max
        );
        for (i, b) in self.bands.iter().enumerate() {
            text.push_str(&format!(
                "참조 최대 RGB {}..{}: n={}, MAE {:.3}→{:.3}, 포화 픽셀 {}/{}/{} (전/후/참조)\n",
                i * 64,
                i * 64 + 63,
                b.pixels,
                b.mae_before,
                b.mae_after,
                b.clipped_before,
                b.clipped_after,
                b.clipped_reference
            ));
        }
        text
    }
}

/// 같은 방향·구도의 두 작은 RGB 이미지로 곡선을 추정한다.
/// 8×8 체크무늬 블록을 학습/검증으로 나누며, 부족한 계조나 개선 없는 결과는 거부한다.
pub fn estimate(source: &[[u8; 3]], reference: &[[u8; 3]], width: usize) -> Option<LookEstimate> {
    if width < 16
        || source.len() != reference.len()
        || source.len() < 1024
        || source.len() > 65536
        || !source.len().is_multiple_of(width)
        || source.len() / width < 16
    {
        return None;
    }
    let training = |i: usize| ((i % width) / 8 + (i / width) / 8).is_multiple_of(2);
    let mut samples = [[0u16; 3]; LOOK_POINTS];
    samples[LOOK_POINTS - 1] = [u16::MAX; 3];
    for c in 0..3 {
        // 평탄한 참조나 서로 대응하지 않는 이미지를 곡선으로 억지로 맞추지 않는다.
        let mut reference_values: Vec<_> = reference.iter().map(|p| p[c]).collect();
        reference_values.sort_unstable();
        if reference_values[reference_values.len() * 95 / 100]
            - reference_values[reference_values.len() * 5 / 100]
            < 24
        {
            return None;
        }
        let n = source.len() as f64;
        let (mut sx, mut sy, mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (s, r) in source.iter().zip(reference) {
            let (x, y) = (f64::from(s[c]), f64::from(r[c]));
            sx += x;
            sy += y;
            xx += x * x;
            yy += y * y;
            xy += x * y;
        }
        let covariance = xy - sx * sy / n;
        if covariance <= 0.0
            || covariance * covariance < 0.5 * (xx - sx * sx / n) * (yy - sy * sy / n)
        {
            return None;
        }
        let mut bins: [Vec<u8>; LOOK_POINTS] = std::array::from_fn(|_| Vec::new());
        for (i, (s, r)) in source.iter().zip(reference).enumerate() {
            let bin = (usize::from(s[c]) * 32 + 127) / 255;
            if training(i) && bin > 0 && bin < 32 {
                bins[bin].push(r[c]);
            }
        }
        let mut points = vec![(0usize, 0.0f32)];
        for (bin, values) in bins.iter_mut().enumerate().take(32).skip(1) {
            if values.len() < 8 {
                continue;
            }
            values.sort_unstable();
            points.push((bin, f32::from(values[values.len() / 2]) / 255.0));
        }
        // 관측한 색·계조가 부족하면 외삽에 의존하므로 거부한다.
        if points.len() < 7 || points.last()?.0 - points[1].0 < 6 {
            return None;
        }
        points.push((32, 1.0));
        // 인접한 역전 구간을 합쳐 단조 회귀한다. 끝점은 0/1이므로 유지된다.
        let mut blocks: Vec<(usize, usize, f32)> = Vec::new();
        for (i, (_, y)) in points.iter().enumerate() {
            blocks.push((i, 1, *y));
            while blocks.len() > 1 && blocks[blocks.len() - 2].2 > blocks[blocks.len() - 1].2 {
                let (_, n2, y2) = blocks.pop()?;
                let (start, n1, y1) = blocks.pop()?;
                blocks.push((
                    start,
                    n1 + n2,
                    (y1 * n1 as f32 + y2 * n2 as f32) / (n1 + n2) as f32,
                ));
            }
        }
        for (start, len, y) in blocks {
            for point in &mut points[start..start + len] {
                point.1 = y;
            }
        }
        for pair in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            for (x, sample) in samples.iter_mut().enumerate().take(x1 + 1).skip(x0) {
                let t = (x - x0) as f32 / (x1 - x0) as f32;
                sample[c] = ((y0 + (y1 - y0) * t) * f32::from(u16::MAX)).round() as u16;
            }
        }
    }
    let look = CameraLook::new(samples)?;
    let (mut before, mut after, mut count) = (0.0, 0.0, 0usize);
    for (i, (s, r)) in source.iter().zip(reference).enumerate() {
        if training(i) {
            continue;
        }
        for c in 0..3 {
            before += (f32::from(s[c]) - f32::from(r[c])).abs();
            after += (look.map(f32::from(s[c]) / 255.0, c) * 255.0 - f32::from(r[c])).abs();
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let (before, after) = (before / count as f32, after / count as f32);
    // 단순한 전체 곡선으로 재현할 수 없는 국소 처리나 다른 사진을 자동 채택하지 않는다.
    if before < 2.0 || after > 15.0 || after > before * 0.8 {
        return None;
    }
    let candidate: Vec<_> = source
        .iter()
        .map(|p| {
            std::array::from_fn(|c| (look.map(f32::from(p[c]) / 255.0, c) * 255.0).round() as u8)
        })
        .collect();
    let diagnostics = diagnose(source, &candidate, reference, width)?;
    Some(LookEstimate {
        diagnostics,
        look,
        error_before: before,
        error_after: after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 회색에 공통 톤을 적용한 참조를 복원하고 RGB 중성과 단조성을 지킨다.
    #[test]
    fn recovers_neutral_tone_on_unseen_blocks() {
        let source: Vec<_> = (0..128 * 96)
            .map(|i| [((i * 37 + i / 128 * 11) % 240 + 8) as u8; 3])
            .collect();
        let reference: Vec<_> = source
            .iter()
            .map(|p| [((f32::from(p[0]) / 255.0).sqrt() * 255.0).round() as u8; 3])
            .collect();
        let result = estimate(&source, &reference, 128).unwrap();
        assert!(result.error_after < 2.0, "{result:?}");
        assert!(result.error_after < result.error_before * 0.2);
        for samples in result.look.samples() {
            assert_eq!(samples[0], samples[1]);
            assert_eq!(samples[1], samples[2]);
        }
        let mut previous = 0.0;
        for i in 0..=1024 {
            let v = result.look.map(i as f32 / 1024.0, 0);
            assert!(v >= previous);
            previous = v;
        }
        assert_eq!(result.look.map(1.25, 0), 1.25);
        assert_eq!(result.look.map(-0.1, 0), -0.1);
    }

    /// 잘못된 크기, 단색, 변경이 필요 없는 참조에서 보정을 만들어 내지 않는다.
    #[test]
    fn rejects_missing_flat_and_identical_reference() {
        assert!(estimate(&[], &[], 0).is_none());
        assert!(estimate(&[[30; 3]; 1024], &[[90; 3]; 1024], 32).is_none());
        let source: Vec<_> = (0..4096).map(|i| [(i % 256) as u8; 3]).collect();
        assert!(estimate(&source, &source, 64).is_none());
        assert!(estimate(&source, &source[..1024], 64).is_none());
        assert!(estimate(&source, &[[90; 3]; 4096], 64).is_none());
        let reversed: Vec<_> = source.iter().map(|p| [255 - p[0]; 3]).collect();
        assert!(estimate(&source, &reversed, 64).is_none());
    }

    /// 전체 개선에 가려진 밝은 영역 악화와 새 포화를 독립적으로 드러낸다.
    #[test]
    fn diagnostics_exposes_bright_regression_and_empty_bands() {
        let source: Vec<_> = (0..4096)
            .map(|i| if i % 5 == 0 { [240; 3] } else { [20; 3] })
            .collect();
        let reference: Vec<_> = source
            .iter()
            .map(|p| if p[0] == 240 { *p } else { [60; 3] })
            .collect();
        let candidate: Vec<_> = source
            .iter()
            .map(|p| if p[0] == 240 { [255; 3] } else { [60; 3] })
            .collect();
        let report = diagnose(&source, &candidate, &reference, 64).unwrap();
        assert_eq!(report.bands[0].mae_after, 0.);
        assert_eq!(report.bands[3].mae_before, 0.);
        assert_eq!(report.bands[3].mae_after, 15.);
        assert_eq!(report.bands[3].clipped_after, report.bands[3].pixels);
        assert_eq!(report.bands[1].pixels, 0);
        assert_eq!(report.observed_min, [20; 3]);
        assert_eq!(report.observed_max, [240; 3]);
        assert!(diagnose(&source, &candidate[..20], &reference, 64).is_none());
        assert!(diagnose(&source, &candidate, &reference, 0).is_none());
        assert!(report.report().contains("E2c 판정 아님"));
    }

    /// 저장된 역전 곡선이나 끝점 손상을 거부한다.
    #[test]
    fn rejects_corrupt_curve() {
        let mut samples = std::array::from_fn(|i| [((i as u32 * 65535 + 16) / 32) as u16; 3]);
        assert!(CameraLook::new(samples).is_some());
        samples[8][0] = 0;
        assert!(CameraLook::new(samples).is_none());
    }
}
