//! Lightroom Basic 확장(흰색·검정 계열, 생동감·채도)의 GPU 결과를 CPU 기준 식과 대조한다.
use super::*;
use photo_core::basic::{Basic, Slot, vibrance_saturation, whites_blacks};

/// 모든 화소가 같은 선형 RGB인 3채널(비CFA) 프레임을 현상하고 가운데 화소를 읽는다.
fn render_rgb(rgb: [f32; 3], basic: Basic) -> [u8; 3] {
    let ctx = context().expect("GPU");
    let (w, h) = (8u32, 8u32);
    let raw = rgb.map(|c| (c.clamp(0.0, 1.0) * 60000.0).round() as u16);
    let data = (0..w * h).flat_map(|_| raw).collect();
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).expect("3채널 프레임");
    let out = pipeline(ctx)
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                basic,
                ..Default::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");
    let center = ((4 * w + 4) * 4) as usize;
    [out[center], out[center + 1], out[center + 2]]
}

/// 한 슬롯만 켠 Basic 확장.
fn with(slot: Slot, value: f32) -> Basic {
    let mut basic = Basic::default();
    basic.set(slot, value);
    basic
}

/// 흰색·검정 계열은 회색 계조에서 CPU 기준 식과 2 LSB 안으로 같고 단조를 지킨다.
#[test]
fn whites_blacks_match_cpu_reference_on_grey_ramp() {
    if context().is_none() {
        return;
    }
    for (slot, value) in [
        (Slot::Whites, 1.0),
        (Slot::Whites, -1.0),
        (Slot::Blacks, 1.0),
        (Slot::Blacks, -1.0),
    ] {
        let basic = with(slot, value);
        let (w, b) = (basic.get(Slot::Whites), basic.get(Slot::Blacks));
        let mut previous = 0u8;
        for level in [0.004f32, 0.02, 0.08, 0.18, 0.4, 0.7, 0.95] {
            let got = render_rgb([level; 3], basic);
            let expected = expected_byte(whites_blacks(level, w, b));
            assert_close(got[1], expected, 2, &format!("{slot:?} {value} @ {level}"));
            assert!(got[0] == got[1] && got[1] == got[2], "회색 유지");
            assert!(got[1] >= previous, "단조");
            previous = got[1];
        }
    }
}

/// 생동감·채도는 유채색에서 CPU 기준 식과 같고, 0이면 이전 결과와 바이트가 같다.
#[test]
fn vibrance_saturation_match_cpu_reference_and_neutral_is_identical() {
    if context().is_none() {
        return;
    }
    let color = [0.5f32, 0.25, 0.1];
    let neutral = render_rgb(color, Basic::default());
    let mut zero = Basic::default();
    zero.set(Slot::Texture, 0.0);
    assert_eq!(render_rgb(color, zero), neutral);
    for (slot, value) in [
        (Slot::Saturation, -1.0),
        (Slot::Saturation, 0.5),
        (Slot::Vibrance, 1.0),
        (Slot::Vibrance, -0.6),
    ] {
        let basic = with(slot, value);
        let expected = vibrance_saturation(
            color,
            basic.get(Slot::Vibrance),
            basic.get(Slot::Saturation),
        );
        let got = render_rgb(color, basic);
        for c in 0..3 {
            assert_close(
                got[c],
                expected_byte(expected[c]),
                2,
                &format!("{slot:?} {value} ch{c}"),
            );
        }
    }
    let mono = render_rgb(color, with(Slot::Saturation, -1.0));
    assert!(mono[0].abs_diff(mono[2]) <= 1, "채도 −100은 흑백");
}

/// 3채널 선형 영상(행 우선 [R,G,B] 0~1)을 현상해 RGBA8을 돌려준다. 국소 조절이면 안내 영상을 자동으로 만든다.
fn render_image(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [f32; 3], basic: Basic) -> Vec<u8> {
    let ctx = context().expect("GPU");
    let data = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y).map(|c| (c.clamp(0.0, 1.0) * 60000.0).round() as u16))
        .collect();
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).expect("3채널 프레임");
    pipeline(ctx)
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                basic,
                ..Default::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상")
}

/// (x, y) 화소의 녹색 바이트.
fn green(out: &[u8], w: u32, x: u32, y: u32) -> i32 {
    i32::from(out[((y * w + x) * 4 + 1) as usize])
}

/// 부분 대비 +는 밝기 경계 양쪽의 차이를 키우고 −는 줄인다. 경계에서 먼 평탄 영역은 거의 그대로다.
#[test]
fn clarity_increases_edge_contrast_and_keeps_flat_areas() {
    if context().is_none() {
        return;
    }
    // 실제 사진처럼 촘촘한 층(원본 폭)과 성긴 층(128칸)의 해상도가 달라야 부분 대비 대역이 생긴다.
    let (w, h) = (512u32, 64u32);
    let step = |x: u32, _y: u32| if x < w / 2 { [0.08; 3] } else { [0.35; 3] };
    let neutral = render_image(w, h, step, Basic::default());
    let plus = render_image(w, h, step, with(Slot::Clarity, 1.0));
    let minus = render_image(w, h, step, with(Slot::Clarity, -1.0));
    let (dark, bright) = (w / 2 - 4, w / 2 + 4);
    let gap = |out: &[u8]| green(out, w, bright, 32) - green(out, w, dark, 32);
    assert!(
        gap(&plus) > gap(&neutral) + 2,
        "경계 대비 증가: {} vs {}",
        gap(&plus),
        gap(&neutral)
    );
    assert!(gap(&minus) < gap(&neutral), "경계 대비 감소");
    for x in [2, w - 3] {
        assert!(
            (green(&plus, w, x, 16) - green(&neutral, w, x, 16)).abs() <= 3,
            "평탄 영역 {x}"
        );
    }
}

/// 텍스처 +는 촘촘한 무늬의 진폭을 키우고 −는 줄인다.
#[test]
fn texture_changes_fine_pattern_amplitude() {
    if context().is_none() {
        return;
    }
    let (w, h) = (64u32, 64u32);
    let checker = |x: u32, y: u32| {
        if (x / 2 + y / 2).is_multiple_of(2) {
            [0.12; 3]
        } else {
            [0.24; 3]
        }
    };
    let amplitude = |out: &[u8]| {
        (0..8)
            .map(|i| (green(out, w, 20 + i, 30) - green(out, w, 20 + i + 2, 30)).abs())
            .sum::<i32>()
    };
    let neutral = amplitude(&render_image(w, h, checker, Basic::default()));
    let plus = amplitude(&render_image(w, h, checker, with(Slot::Texture, 1.0)));
    let minus = amplitude(&render_image(w, h, checker, with(Slot::Texture, -1.0)));
    assert!(
        plus > neutral && neutral > minus,
        "{minus} < {neutral} < {plus}"
    );
}

/// 안개 제거 +는 밝은 대기광보다 어두운 영역을 더 어둡게(대비를 키워) 만들고, −는 대기광 쪽으로 띄운다.
#[test]
fn dehaze_moves_away_from_or_toward_atmosphere() {
    if context().is_none() {
        return;
    }
    let (w, h) = (96u32, 48u32);
    let scene = |x: u32, _y: u32| {
        if x < w / 2 {
            [0.2, 0.22, 0.25]
        } else {
            [0.7, 0.72, 0.75]
        }
    };
    let neutral = render_image(w, h, scene, Basic::default());
    let plus = render_image(w, h, scene, with(Slot::Dehaze, 1.0));
    let minus = render_image(w, h, scene, with(Slot::Dehaze, -1.0));
    let dark = |out: &[u8]| green(out, w, 8, 24);
    assert!(
        dark(&plus) < dark(&neutral) - 3,
        "{} vs {}",
        dark(&plus),
        dark(&neutral)
    );
    assert!(dark(&minus) > dark(&neutral) + 3);
}

/// 국소 조절을 켠 명세는 안내 영상 없이 렌더하지 않는다(조용히 빼고 그리지 않는다).
#[test]
fn local_adjustments_require_guide() {
    let Some(ctx) = context() else { return };
    let (w, h) = (16u32, 16u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, vec![30000; (w * h * 3) as usize], w * 3, 3).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let params = DevelopParams {
        basic: with(Slot::Clarity, 0.5),
        ..Default::default()
    };
    let p = pipeline(ctx);
    let upload = p.upload_for_params(ctx, &f, tile, params).unwrap();
    let targets = p
        .create_targets(ctx, &f.metadata, &[tile], &[upload])
        .unwrap();
    assert!(!targets.guide_ready());
    assert!(p.render_frame(ctx, &f.metadata, params, &targets).is_err());
    let guide = std::sync::Arc::new(photo_core::guide::Guide::from_frame(&f));
    p.set_guide(ctx, &targets, &guide).unwrap();
    assert!(targets.guide_ready());
    p.render_frame(ctx, &f.metadata, params, &targets).unwrap();
}

/// 센서에서 잘린 하이라이트(WB 뒤 자홍 비율)를 밝은 영역으로 눌러도 분홍빛이 아니라 무채색이 된다.
/// 누르기가 없으면 결과는 이전과 같다.
#[test]
fn compressed_clipped_highlights_stay_neutral() {
    let Some(ctx) = context() else { return };
    let (w, h) = (8u32, 8u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    meta.color.camera_multipliers = [2.0, 1.0, 1.6, 1.0];
    let f = RawFrame::new_interleaved(meta, vec![60000; (w * h * 3) as usize], w * 3, 3).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let render = |highlights: f32| {
        let out = pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    highlights,
                    ..Default::default()
                },
                tile,
            )
            .unwrap();
        let c = ((4 * w + 4) * 4) as usize;
        [out[c], out[c + 1], out[c + 2]]
    };
    let pressed = render(-1.0);
    let spread = pressed.iter().max().unwrap() - pressed.iter().min().unwrap();
    assert!(spread <= 2, "잘린 하이라이트는 무채색: {pressed:?}");
    let neutral = render(0.0);
    assert!(
        neutral.iter().all(|v| *v >= 250),
        "누르기 없음은 기존처럼 흰색: {neutral:?}"
    );
}

/// 흑백 처리는 휘도 회색을 내고, 색상 믹서 광도가 흑백 혼합으로 밝기를 바꾼다.
#[test]
fn monochrome_uses_luminance_and_hsl_mix() {
    let Some(ctx) = context() else { return };
    let mono = with(Slot::Monochrome, 1.0);
    let red = [0.5f32, 0.1, 0.08];
    let grey = render_rgb(red, mono);
    assert!(grey[0] == grey[1] && grey[1] == grey[2], "{grey:?}");
    // 색상 믹서 광도를 올리면 흑백 결과가 밝아진다(흑백 혼합).
    let (w, h) = (8u32, 8u32);
    let raw = red.map(|c| (c * 60000.0).round() as u16);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f =
        RawFrame::new_interleaved(meta, (0..w * h).flat_map(|_| raw).collect(), w * 3, 3).unwrap();
    // 모든 밴드의 광도를 올려 색상과 무관하게 흑백 혼합이 밝기를 바꾸는지 본다.
    let hsl = [[0.0, 0.0, 0.8]; 6];
    let out = pipeline(ctx)
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                basic: mono,
                hsl,
                ..Default::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .unwrap();
    let c = ((4 * w + 4) * 4) as usize;
    assert!(out[c] > grey[0] + 5, "{} vs {}", out[c], grey[0]);
    assert!(out[c] == out[c + 1] && out[c + 1] == out[c + 2]);
}

/// 색상 믹서의 빨강 밴드는 빨간 화소를, 파랑 밴드는 파란 화소를 움직인다(밴드 정렬 회귀 방지).
#[test]
fn hsl_bands_target_their_named_colors() {
    let Some(ctx) = context() else { return };
    let render = |rgb: [f32; 3], band: usize| {
        let (w, h) = (8u32, 8u32);
        let raw = rgb.map(|c| (c * 60000.0).round() as u16);
        let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
        meta.cfa = CfaPattern::NoCfa;
        meta.colors = 3;
        let f = RawFrame::new_interleaved(meta, (0..w * h).flat_map(|_| raw).collect(), w * 3, 3)
            .unwrap();
        let mut hsl = [[0.0; 3]; 6];
        hsl[band][1] = -1.0;
        let out = pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    hsl,
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap();
        let c = ((4 * w + 4) * 4) as usize;
        let px = [out[c], out[c + 1], out[c + 2]];
        px.iter().max().unwrap() - px.iter().min().unwrap()
    };
    let red = [0.5, 0.05, 0.05];
    let blue = [0.05, 0.08, 0.5];
    let green = [0.05, 0.4, 0.05];
    // 밴드 0 빨강, 2 초록, 4 파랑의 채도 −100은 그 색만 무채색으로 만든다.
    assert!(render(red, 0) < 10 && render(blue, 0) > 60, "빨강 밴드");
    assert!(render(blue, 4) < 10 && render(red, 4) > 60, "파랑 밴드");
    assert!(render(green, 2) < 10 && render(red, 2) > 60, "초록 밴드");
}

/// 클리핑 표시는 흰색에 닿은 화소를 빨강, 검정을 파랑으로 칠하고, 꺼져 있으면 그대로다.
#[test]
fn clip_overlay_paints_clipped_pixels_only_when_enabled() {
    let Some(ctx) = context() else { return };
    let (w, h) = (8u32, 8u32);
    let data: Vec<u16> = (0..w * h)
        .flat_map(|i| if i % 2 == 0 { [60000u16; 3] } else { [0u16; 3] })
        .collect();
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let render = |clip_overlay| {
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    clip_overlay,
                    ..Default::default()
                },
                tile,
            )
            .unwrap()
    };
    let on = render(true);
    assert_eq!(&on[0..3], &[255, 0, 0], "흰색 → 빨강");
    assert_eq!(on[6], 255, "검정 → 파랑");
    let off = render(false);
    assert_eq!(&off[0..3], &[255, 255, 255]);
    assert_eq!(&off[4..7], &[0, 0, 0]);
}

/// 균일한 회색 3채널 프레임 전체를 효과 값으로 현상한다.
fn render_effects(w: u32, h: u32, set: impl Fn(&mut Basic), geometry: [f32; 5]) -> Vec<u8> {
    let ctx = context().expect("GPU");
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, vec![12000; (w * h * 3) as usize], w * 3, 3).unwrap();
    let mut basic = Basic::default();
    set(&mut basic);
    pipeline(ctx)
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                basic,
                geometry,
                ..Default::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .unwrap()
}

/// 자르기 후 비네팅: 음수는 모서리를 어둡게, 양 0은 효과 없음과 바이트가 같다.
/// 자르기를 왼쪽 절반으로 좁히면 밝은 중심도 그 절반의 가운데로 옮겨 간다.
#[test]
fn post_crop_vignette_follows_crop() {
    use photo_core::basic::Effect;
    let (w, h) = (64u32, 32u32);
    let full = [0.0, 0.0, 1.0, 1.0, 0.0];
    let none = render_effects(w, h, |_| {}, full);
    let zero = render_effects(w, h, |b| b.set_effect(Effect::VignetteMidpoint, 0.2), full);
    assert_eq!(none, zero, "양이 0이면 항등");
    let dark = render_effects(w, h, |b| b.set_effect(Effect::VignetteAmount, -1.0), full);
    let px = |img: &[u8], x: u32, y: u32| img[((y * w + x) * 4) as usize];
    assert!(
        px(&dark, 0, 0) + 30 < px(&dark, w / 2, h / 2),
        "모서리가 어둡다"
    );
    assert!(
        px(&dark, w / 2, h / 2).abs_diff(px(&none, w / 2, h / 2)) <= 1,
        "가운데는 그대로"
    );
    let left = render_effects(
        w,
        h,
        |b| b.set_effect(Effect::VignetteAmount, -1.0),
        [0.0, 0.0, 0.5, 1.0, 0.0],
    );
    assert!(
        px(&left, w / 4, h / 2) > px(&left, w / 2, h / 2) + 20,
        "자른 사진의 가운데가 밝다"
    );
}

/// 그레인: 균일한 입력에 결정적인 알갱이를 더한다(같은 값은 두 번 현상해도 같다).
#[test]
fn grain_is_deterministic_noise() {
    use photo_core::basic::Effect;
    let (w, h) = (48u32, 32u32);
    let full = [0.0, 0.0, 1.0, 1.0, 0.0];
    let a = render_effects(w, h, |b| b.set_effect(Effect::GrainAmount, 0.8), full);
    let b = render_effects(w, h, |b| b.set_effect(Effect::GrainAmount, 0.8), full);
    assert_eq!(a, b);
    let values: std::collections::BTreeSet<u8> = a.chunks(4).map(|p| p[1]).collect();
    assert!(values.len() > 8, "알갱이가 보인다: {values:?}");
    let plain = render_effects(w, h, |_| {}, full);
    let plain_values: std::collections::BTreeSet<u8> = plain.chunks(4).map(|p| p[1]).collect();
    assert_eq!(plain_values.len(), 1);
}

/// 센서에서 잘린 흰색(채널이 1을 넘는 비율)은 비네팅으로 어두워져도 회색으로 남는다.
/// 효과를 색역 맞춤 앞에 걸면 자홍으로 드러났다(DJI 흰 벽).
#[test]
fn vignette_keeps_clipped_white_neutral() {
    use photo_core::basic::Effect;
    let ctx = context().expect("GPU");
    let (w, h) = (32u32, 16u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let data = (0..w * h).flat_map(|_| [40000u16, 30000, 38000]).collect();
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).unwrap();
    let mut basic = Basic::default();
    basic.set_effect(Effect::VignetteAmount, -1.0);
    let out = pipeline(ctx)
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                basic,
                exposure_ev: 1.0,
                ..Default::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .unwrap();
    let corner = &out[0..3];
    assert!(corner[0] < 200, "모서리가 어두워진다: {corner:?}");
    let spread = corner.iter().max().unwrap() - corner.iter().min().unwrap();
    assert!(spread <= 3, "잘린 흰색은 회색으로 어두워진다: {corner:?}");
}

/// 주황·보라 밴드: 0이면 항등, 주황 채도를 내리면 주황은 옅어지고 파랑은 그대로다.
#[test]
fn orange_band_targets_orange_only() {
    use photo_core::extension::{Extension, Slot};
    let render = |rgb: [f32; 3], ext: Extension| {
        let ctx = context().expect("GPU");
        let (w, h) = (4u32, 4u32);
        let raw = rgb.map(|c| (c * 60000.0).round() as u16);
        let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
        meta.cfa = CfaPattern::NoCfa;
        meta.colors = 3;
        let f = RawFrame::new_interleaved(meta, (0..w * h).flat_map(|_| raw).collect(), w * 3, 3)
            .unwrap();
        let out = pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    extension: ext,
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap();
        [out[0], out[1], out[2]]
    };
    let orange = [0.8, 0.3, 0.05];
    let blue = [0.05, 0.1, 0.6];
    let mut ext = Extension::default();
    assert_eq!(render(orange, ext), render(orange, Extension::default()));
    ext.set(Slot::OrangeSaturation, -1.0);
    let muted = render(orange, ext);
    let plain = render(orange, Extension::default());
    let spread = |p: [u8; 3]| i32::from(p[0]) - i32::from(p[2]);
    assert!(spread(muted) + 30 < spread(plain), "{muted:?} vs {plain:?}");
    assert_eq!(
        render(blue, ext),
        render(blue, Extension::default()),
        "파랑은 그대로"
    );
}

/// 파라메트릭 곡선: 어두운 영역을 올리면 어두운 회색이 밝아지고 흰색·검정은 그대로다.
#[test]
fn parametric_shadows_lift_dark_gray() {
    use photo_core::extension::{Extension, Slot};
    let render = |v: f32, ext: Extension| {
        let ctx = context().expect("GPU");
        let (w, h) = (4u32, 4u32);
        let raw = (v * 60000.0).round() as u16;
        let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
        meta.cfa = CfaPattern::NoCfa;
        meta.colors = 3;
        let f = RawFrame::new_interleaved(meta, vec![raw; (w * h * 3) as usize], w * 3, 3).unwrap();
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    extension: ext,
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap()[0]
    };
    let mut ext = Extension::default();
    ext.set(Slot::CurveShadows, 1.0);
    let dark = 0.01;
    assert!(render(dark, ext) > render(dark, Extension::default()) + 5);
    // CPU 기준 식과 2 LSB 안에서 같다.
    let perceptual = dark.powf(1.0 / 2.2);
    let expected = photo_core::extension::parametric(perceptual, &ext).powf(2.2);
    let byte = (linear_to_srgb(expected) * 255.0).round() as u8;
    assert!(
        render(dark, ext).abs_diff(byte) <= 2,
        "{} vs {byte}",
        render(dark, ext)
    );
    assert_eq!(render(1.0, ext), 255);
    assert_eq!(render(0.0, ext), 0);
}

/// 마스크 로컬 Basic(E5): 선형 그라디언트의 로컬 어두운 영역 +100은 마스크 쪽(오른쪽)만 밝히고,
/// 로컬 값이 0이면 로컬 층이 없는 결과와 바이트가 같다. 로컬 채도 −100은 그쪽만 무채색으로 만든다.
#[test]
fn mask_local_basic_follows_mask_weight() {
    use photo_core::mask_locals::{Local, MaskLocals};
    use photo_core::masks::{Mask, Masks};
    let ctx = context().expect("GPU");
    let (w, h) = (64u32, 8u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let data = (0..w * h).flat_map(|_| [900u16, 600, 400]).collect();
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).unwrap();
    let mut masks = Masks::default();
    masks.0[0] = Mask::new(1).unwrap();
    let render = |locals: MaskLocals| {
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    masks,
                    mask_locals: locals,
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap()
    };
    let plain = render(MaskLocals::default());
    let mut lift = MaskLocals::default();
    lift.set(0, Local::Shadows, 1.0);
    let lifted = render(lift);
    let px = |x: u32| ((4 * w + x) * 4) as usize;
    assert_eq!(lifted[px(2)], plain[px(2)], "마스크 밖은 그대로");
    assert!(lifted[px(60)] > plain[px(60)] + 5, "마스크 쪽은 밝아진다");
    let mut gray = MaskLocals::default();
    gray.set(0, Local::Saturation, -1.0);
    let muted = render(gray);
    let right = px(62);
    assert!(
        muted[right].abs_diff(muted[right + 2]) <= 2,
        "오른쪽은 무채색"
    );
    let left = px(1);
    assert!(muted[left] > muted[left + 2] + 3, "왼쪽 색은 그대로");
}

/// 범위 마스크(E6): 휘도 범위로 교차하면 어두운 화소만, 색 범위로 교차하면 목표 색 화소만
/// 로컬 보정을 받는다. CPU 기준 식(`range_weight`)과 결과가 맞는다.
#[test]
fn range_masks_intersect_by_luminance_and_color() {
    use photo_core::mask_locals::{Local, MaskLocals, Range, RangeMask};
    use photo_core::masks::{Mask, Masks};
    let ctx = context().expect("GPU");
    let (w, h) = (8u32, 2u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    // 위 줄: 어두운 회색·밝은 회색이 번갈아, 아래 줄: 빨강·파랑이 번갈아.
    let row0: Vec<[u16; 3]> = (0..w)
        .map(|x| if x % 2 == 0 { [1500; 3] } else { [40000; 3] })
        .collect();
    let row1: Vec<[u16; 3]> = (0..w)
        .map(|x| {
            if x % 2 == 0 {
                [30000, 3000, 3000]
            } else {
                [3000, 3000, 30000]
            }
        })
        .collect();
    let data = row0.iter().chain(row1.iter()).flatten().copied().collect();
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).unwrap();
    let mut masks = Masks::default();
    // 방사형 마스크를 크게 잡아 사진 전체가 가중치 1에 가깝게 한다.
    let mut v = Mask::new(2).unwrap().values();
    v[4..9].copy_from_slice(&[0.5, 0.5, 1.0, 0.5, 0.0]);
    masks.0[0] = Mask::from_values(&v).unwrap();
    let render = |locals: MaskLocals| {
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    masks,
                    mask_locals: locals,
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap()
    };
    let base = MaskLocals::default();
    let plain = render(base);
    let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
    let mut lum = base;
    lum.set(0, Local::Saturation, -1.0);
    lum.set(0, Local::Shadows, 1.0);
    lum.set_range(
        0,
        RangeMask {
            kind: Range::Luminance,
            low: 0.0,
            high: 0.4,
            ..RangeMask::default()
        },
    );
    let dark = render(lum);
    assert!(
        dark[at(2, 0)] > plain[at(2, 0)] + 5,
        "어두운 화소는 밝아진다"
    );
    assert!(
        dark[at(3, 0)].abs_diff(plain[at(3, 0)]) <= 2,
        "밝은 화소는 그대로"
    );
    let mut color = base;
    color.set(0, Local::Saturation, -1.0);
    let red_hue = photo_core::tat::hue_turns([0.5, 0.05, 0.05]).unwrap();
    color.set_range(
        0,
        RangeMask {
            kind: Range::Color,
            hue: red_hue,
            amount: 0.3,
            ..RangeMask::default()
        },
    );
    let only_red = render(color);
    let red = at(4, 1);
    let blue = at(5, 1);
    assert!(
        only_red[red].abs_diff(only_red[red + 2]) <= 3,
        "빨강은 무채색: {:?}",
        &only_red[red..red + 3]
    );
    assert_eq!(
        &only_red[blue..blue + 3],
        &plain[blue..blue + 3],
        "파랑은 그대로"
    );
    assert!(color.range_weight(0, [0.5, 0.05, 0.05]) > 0.99);
    assert!(color.range_weight(0, [0.05, 0.05, 0.5]) < 0.01);
}

/// 점 제거(E7): 먼지(밝은 점)를 복제로 덮으면 주변과 같아지고, 힐링은 원본이 어두워도 대상 주변
/// 밝기에 맞춘다. 원본이 다른 타일에 있어도 된다(프레임 전체에서 읽는다). 점이 없으면 바이트가 같다.
#[test]
fn spot_removal_clones_and_heals_across_tiles() {
    use photo_core::spots::{Spot, Spots};
    let ctx = context().expect("GPU");
    let (w, h) = (64u32, 32u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    // 왼쪽 절반 회색 12000, 오른쪽 절반 어두운 6000. 왼쪽 (16,16)에 먼지(50000).
    let mut data = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let dust = (x as i32 - 16).pow(2) + (y as i32 - 16).pow(2) <= 4;
            let v = if dust {
                50000
            } else if x < 32 {
                12000
            } else {
                6000
            };
            data.extend([v; 3]);
        }
    }
    let f = RawFrame::new_interleaved(meta, data, w * 3, 3).unwrap();
    let render = |spots: Spots, tile: Tile| {
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    spots,
                    ..Default::default()
                },
                tile,
            )
            .unwrap()
    };
    let left = Tile {
        x: 0,
        y: 0,
        width: 32,
        height: h,
    };
    let plain = render(Spots::default(), left);
    let at = |x: u32, y: u32| ((y * 32 + x) * 4) as usize;
    assert!(plain[at(16, 16)] > 200, "먼지");
    // 복제: 원본은 같은 절반의 깨끗한 곳.
    let mut clone = Spot::new([16.5 / 64.0, 16.5 / 32.0], 5.0 / 32.0, 0.5);
    clone.source = [8.0 / 64.0, 16.5 / 32.0];
    clone.heal = false;
    clone.feather = 0.0;
    let cloned = render(Spots::from_list(&[clone]).unwrap(), left);
    assert!(
        cloned[at(16, 16)].abs_diff(plain[at(8, 8)]) <= 2,
        "먼지가 주변과 같다"
    );
    // 힐링: 원본을 어두운 오른쪽 타일 밖(다른 타일)에 두어도 대상 주변 밝기로 맞춘다.
    let mut heal = clone;
    heal.source = [48.0 / 64.0, 16.5 / 32.0];
    heal.heal = true;
    let healed = render(Spots::from_list(&[heal]).unwrap(), left);
    assert!(
        healed[at(16, 16)].abs_diff(plain[at(8, 8)]) <= 3,
        "힐링이 밝기를 맞춘다: {}",
        healed[at(16, 16)]
    );
    let mut raw_clone = heal;
    raw_clone.heal = false;
    let dark = render(Spots::from_list(&[raw_clone]).unwrap(), left);
    assert!(
        dark[at(16, 16)] + 20 < plain[at(8, 8)],
        "복제는 원본의 어두운 값을 그대로 가져온다"
    );
    assert_eq!(render(Spots::default(), left), plain);
}

/// 두 번째 마스크 묶음(5~8, G2): 첫 묶음이 비어 있어도 5번 마스크의 로컬 보정·국소 노출이 적용된다.
#[test]
fn second_mask_bank_applies() {
    use photo_core::mask_locals::{Local, MaskLocals};
    use photo_core::masks::{Mask, Masks};
    let ctx = context().expect("GPU");
    let (w, h) = (64u32, 8u32);
    let mut meta = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 60000);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let f = RawFrame::new_interleaved(meta, vec![900u16; (w * h * 3) as usize], w * 3, 3).unwrap();
    let render = |extra: Masks, locals: MaskLocals| {
        pipeline(ctx)
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    extra_masks: extra,
                    extra_mask_locals: locals,
                    output_space: Default::default(),
                    ..Default::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .unwrap()
    };
    let plain = render(Masks::default(), MaskLocals::default());
    let mut extra = Masks::default();
    extra.0[0] = Mask::new(1).unwrap();
    let mut locals = MaskLocals::default();
    locals.set(0, Local::Shadows, 1.0);
    let lifted = render(extra, locals);
    let px = |x: u32| ((4 * w + x) * 4) as usize;
    assert_eq!(lifted[px(2)], plain[px(2)], "마스크 밖은 그대로");
    assert!(
        lifted[px(60)] > plain[px(60)] + 5,
        "5번 마스크 쪽이 밝아진다"
    );
}
