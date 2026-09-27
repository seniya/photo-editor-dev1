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
