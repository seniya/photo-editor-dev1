//! 제한된 현상 표본으로 구도 결과와 보수적인 수평 제안을 제공한다.
use photo_core::{edit::EditSpec, geometry::Geometry};

#[derive(Clone)]
pub struct Sample {
    pub image: crate::library::Pixels,
    pub angle: Option<f32>,
}

#[derive(Clone)]
struct Preview {
    texture: egui::TextureHandle,
    spec: EditSpec,
    size: (u32, u32),
    angle: Option<f32>,
}

/// 작업자에서 각도를 계산해 UI 스레드에는 작은 표본만 전달한다.
pub fn sample(image: crate::library::Pixels) -> Sample {
    let angle = estimate(&image.rgba, image.width as usize, image.height as usize);
    Sample { image, angle }
}

/// 방향이 이미 적용된 이미지의 긴 수평 부근 경계를 투표하며 모호한 장면은 거부한다.
fn estimate(rgba: &[u8], width: usize, height: usize) -> Option<f32> {
    if width < 32 || height < 32 || rgba.len() != width.checked_mul(height)?.checked_mul(4)? {
        return None;
    }
    let step = width.max(height).div_ceil(256);
    let (w, h) = (width / step, height / step);
    let luma = |x: usize, y: usize| {
        let p = ((y * step) * width + x * step) * 4;
        (f32::from(rgba[p]) * 54.0 + f32::from(rgba[p + 1]) * 183.0 + f32::from(rgba[p + 2]) * 19.0)
            / 256.0
    };
    let mut edges = Vec::new();
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let dy = luma(x, y + 1) - luma(x, y - 1);
            let dx = luma(x + 1, y) - luma(x - 1, y);
            if dy.abs() > 24.0 && dx.abs() < dy.abs() * 0.5 {
                edges.push((x as f32, y as f32));
            }
        }
    }
    if edges.len() < w / 2 {
        return None;
    }
    let mut scores = Vec::new();
    for index in 0..=60 {
        let slope = ((index as f32 * 0.5 - 15.0).to_radians()).tan();
        let mut rows = vec![0_u32; h + w + 4];
        for &(x, y) in &edges {
            let row = (y - slope * (x - w as f32 * 0.5) + w as f32 * 0.5).round() as usize;
            rows[row] += 1;
        }
        // 인접 두 줄을 묶어 표본의 계단화에 강하게 하되 짧은 경계는 배제한다.
        let peak = rows.windows(2).map(|r| r[0] + r[1]).max().unwrap_or(0);
        scores.push(peak);
    }
    let (best, &peak) = scores.iter().enumerate().max_by_key(|(_, value)| *value)?;
    let rival = scores
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(best) >= 6)
        .map(|(_, value)| *value)
        .max()
        .unwrap_or(0);
    if peak < w as u32 || (peak as f32) < rival as f32 * 1.2 || best == 0 || best == 60 {
        return None;
    }
    // Geometry.forward는 양의 각도로 시계 방향 회전하므로 관측 기울기의 부호를 뒤집는다.
    Some(15.0 - best as f32 * 0.5)
}

/// 현재 사진과 명세에 검증된 표본만 텍스처로 올린다. 사진 전환 시 clear가 해제한다.
pub fn publish(ctx: &egui::Context, spec: EditSpec, sample: Sample) {
    let image = sample.image;
    let size = (image.width, image.height);
    let texture = ctx.load_texture(
        "구도 결과 표본",
        egui::ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], &image.rgba),
        egui::TextureOptions::NEAREST,
    );
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("composition-preview"),
            Preview {
                texture,
                size,
                spec: crate::view::crop_display_spec(&spec),
                angle: sample.angle,
            },
        )
    });
}

/// 이전 사진의 결과와 제안을 다음 사진에 재사용하지 않는다.
pub fn clear(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Preview>(egui::Id::new("composition-preview")));
}

/// 출력과 같은 역변환 UV를 매 프레임 적용하여 드래그 중에도 결과를 보여 준다.
pub fn ui(ui: &mut egui::Ui, spec: &mut EditSpec, size: (u32, u32)) {
    let preview = ui
        .ctx()
        .data(|d| d.get_temp::<Preview>(egui::Id::new("composition-preview")))
        .filter(|p| p.spec == crate::view::crop_display_spec(spec));
    crate::theme::group_label(ui, "구도 결과 미리보기");
    let (area, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 126.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(area, 3.0, crate::theme::CANVAS);
    let geometry = Geometry::new(size.0, size.1, spec);
    if let Some(p) = &preview {
        let rect =
            crate::view::ViewState::default().rect(area.shrink(4.0), geometry.output_size(), 1.0);
        // 표본 비율의 반올림이 원본 구도와 달라지지 않도록 원본 크기의 Geometry를 쓴다.
        let mut mesh = egui::Mesh::with_texture(p.texture.id());
        for uv in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            let source = geometry.inverse(uv);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: rect.min + egui::vec2(uv[0] * rect.width(), uv[1] * rect.height()),
                uv: egui::pos2(source[0], source[1]),
                color: egui::Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));
    } else {
        ui.painter().text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            "미리보기 준비 중…",
            egui::FontId::proportional(12.0),
            crate::theme::MUTED,
        );
    }
    let (w, h) = geometry.output_size();
    crate::theme::caption(ui, format!("출력 {w} × {h} · 변경 즉시 반영"));
    let angle = preview.as_ref().and_then(|p| p.angle);
    if ui.add_enabled(angle.is_some(), egui::Button::new("자동 수평 맞추기"))
        .on_hover_text("사진의 긴 수평 부근 직선을 분석합니다. 적용 후 수평 값으로 미세 조정하거나 Ctrl+Z로 되돌릴 수 있습니다.")
        .clicked() && let Some(angle) = angle {
        let mut a = spec.adjustments();
        a[6] = angle;
        spec.set_adjustments(a);
    }
    ui.add(
        egui::Label::new(match (&preview, angle) {
            (None, _) => "수평 분석 준비 중".to_owned(),
            (Some(_), None) => "뚜렷한 수평선 없음 · 수동 조절".to_owned(),
            (Some(p), Some(angle)) => format!("제안 {angle:+.1}° · {}px 표본", p.size.0),
        })
        .wrap(),
    )
    .on_hover_text("±15° 부근의 직선 추정입니다. 대각선 피사체는 수동으로 확인하세요.");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기울기와 대비가 알려진 수평 경계의 합성 사진을 만든다.
    fn horizon(angle: f32, width: usize, height: usize) -> crate::library::Pixels {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let boundary = height as f32 * 0.5
                    + (x as f32 - width as f32 * 0.5) * angle.to_radians().tan();
                let value = if y as f32 > boundary { 200 } else { 40 };
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        crate::library::Pixels {
            width: width as u32,
            height: height as u32,
            rgba,
        }
    }

    /// 양/음 각도·가로/세로 표본에서 실제 회전 후 수평이 되는 부호와 오차를 확인한다.
    #[test]
    fn automatic_horizon_levels_known_lines_and_rejects_uninformative_images() {
        for (w, h) in [(256, 170), (170, 256), (512, 340)] {
            for angle in [-12.0_f32, -5.0, 0.0, 4.0, 11.0] {
                let image = horizon(angle, w, h);
                let found = estimate(&image.rgba, w, h).expect("명확한 수평 경계");
                assert!(
                    (found + angle).abs() <= 0.75,
                    "angle={angle} found={found} {w}x{h}"
                );
                let mut spec = EditSpec::neutral();
                spec.set_adjustments([0., 0., 0., 0., 1., 1., found]);
                let geometry = Geometry::new(w as u32, h as u32, &spec);
                let a = geometry.forward([
                    0.2,
                    0.5 - 0.3 * w as f32 / h as f32 * angle.to_radians().tan(),
                ]);
                let b = geometry.forward([
                    0.8,
                    0.5 + 0.3 * w as f32 / h as f32 * angle.to_radians().tan(),
                ]);
                assert!((a[1] - b[1]).abs() < 0.02);
            }
        }
        assert_eq!(estimate(&vec![128; 256 * 170 * 4], 256, 170), None);
        assert_eq!(estimate(&[0; 8], 256, 170), None);
        let steep = horizon(30., 256, 170);
        assert_eq!(estimate(&steep.rgba, 256, 170), None);
        // 두 개의 동등한 반대 기울기는 임의로 한쪽을 선택하지 않는다.
        let mut ambiguous = horizon(7., 256, 170);
        for y in 0..170 {
            for x in 0..256 {
                let boundary = 110.0 - (x as f32 - 128.) * 7.0_f32.to_radians().tan();
                if y as f32 > boundary {
                    ambiguous.rgba[(y * 256 + x) * 4..(y * 256 + x) * 4 + 3].fill(40);
                }
            }
        }
        assert_eq!(estimate(&ambiguous.rgba, 256, 170), None);
    }

    /// 표본 텍스처는 자르기 변경에 재사용되며 색 보정 변경·사진 전환에는 남지 않는다.
    #[test]
    fn live_result_uv_changes_and_auto_button_edits_only_angle() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut spec = EditSpec::neutral();
        publish(&ctx, spec, sample(horizon(5., 256, 170)));
        let output = frame(&ctx, &mut spec, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| text_position(&s.shape, "자동 수평 맞추기"))
            .unwrap();
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut spec,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert!((spec.adjustments()[6] + 5.).abs() <= 0.75);
        assert_eq!(
            &spec.adjustments()[..6],
            &EditSpec::neutral().adjustments()[..6]
        );
        let before = frame(&ctx, &mut spec, vec![]);
        spec.set_adjustments([0., 0., 0.1, 0.2, 0.9, 0.8, -5.]);
        let after = frame(&ctx, &mut spec, vec![]);
        assert_ne!(mesh_uv(&before), mesh_uv(&after));
        spec.set_exposure_ev(1.0);
        assert!(mesh_uv(&frame(&ctx, &mut spec, vec![])).is_empty());
        clear(&ctx);
        assert!(
            ctx.data(|d| d.get_temp::<Preview>(egui::Id::new("composition-preview")))
                .is_none()
        );
    }

    /// 구도 패널의 실제 입력 프레임을 렌더한다.
    fn frame(
        ctx: &egui::Context,
        spec: &mut EditSpec,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(280.);
                    super::ui(ui, spec, (256, 170));
                });
            },
        )
    }

    /// 실제 버튼의 텍스트 중심을 찾는다.
    fn text_position(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(v) => v.iter().find_map(|s| text_position(s, text)),
            _ => None,
        }
    }

    /// 미리보기의 UV 좌표를 추출해 픽셀 복사 없이 구도가 갱신되는지 확인한다.
    fn mesh_uv(output: &egui::FullOutput) -> Vec<egui::Pos2> {
        output
            .shapes
            .iter()
            .flat_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => mesh.vertices.iter().map(|v| v.uv).collect(),
                _ => Vec::new(),
            })
            .collect()
    }
}
