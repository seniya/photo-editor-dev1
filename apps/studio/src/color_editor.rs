//! 제한 자유 곡선과 세 영역 RGB EV의 공통 정밀 편집 UI.
use photo_core::{
    color_edit::{ColorEdit, Curve, MAX_POINTS},
    edit::EditSpec,
};

/// 숫자/그래프 조작을 같은 검증된 명세에 적용하며 잘못된 점 이동은 보존한다.
pub fn ui(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    let before = spec.color_edit();
    let mut curves = before.curves();
    let mut grading = before.grading();
    crate::develop_tools::section(ui, "자유 곡선 · RGB 그레이딩", false, |ui| {
        if ui
            .button("자유 곡선·그레이딩 초기화")
            .on_hover_text("선형 sRGB · 마스터 → RGB → 영역별 색 보정")
            .clicked()
        {
            curves = [Curve::default(); 4];
            grading = [[0.; 3]; 3];
        }
        for (channel, name) in ["마스터", "빨강", "녹색", "파랑"].iter().enumerate() {
            ui.push_id(channel, |ui| {
                ui.collapsing(*name, |ui| {
                    let mut points = curves[channel].points().to_vec();
                    if points.is_empty() && ui.button("곡선 켜기").clicked() {
                        points = vec![[0., 0.], [1., 1.]];
                    }
                    if !points.is_empty() {
                        let (response, painter) = ui.allocate_painter(
                            egui::vec2(ui.available_width().min(240.), 120.),
                            egui::Sense::click_and_drag(),
                        );
                        let rect = response.rect.shrink(5.);
                        let screen = |p: [f32; 2]| {
                            egui::pos2(
                                rect.left() + p[0] * rect.width(),
                                rect.bottom() - p[1] * rect.height(),
                            )
                        };
                        painter.rect_stroke(
                            rect,
                            0.,
                            egui::Stroke::new(1_f32, egui::Color32::GRAY),
                            egui::StrokeKind::Inside,
                        );
                        for pair in points.windows(2) {
                            painter.line_segment(
                                [screen(pair[0]), screen(pair[1])],
                                egui::Stroke::new(1.5_f32, crate::theme::ACCENT),
                            );
                        }
                        for p in &points {
                            painter.circle_filled(screen(*p), 3., crate::theme::ACCENT);
                        }
                        let id = response.id.with("point");
                        if response.drag_started()
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let index = points
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    screen(**a)
                                        .distance_sq(pos)
                                        .total_cmp(&screen(**b).distance_sq(pos))
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            ui.ctx().data_mut(|data| data.insert_temp(id, index));
                        }
                        if response.dragged()
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let index = ui
                                .ctx()
                                .data(|data| data.get_temp::<usize>(id))
                                .unwrap_or(0)
                                .min(points.len() - 1);
                            let x = ((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
                            let y = ((rect.bottom() - pos.y) / rect.height()).clamp(0., 1.);
                            if index > 0 && index + 1 < points.len() {
                                points[index][0] = x;
                            }
                            points[index][1] = y;
                        }
                        if response.double_clicked()
                            && points.len() < MAX_POINTS
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            points.push([
                                ((pos.x - rect.left()) / rect.width()).clamp(0., 1.),
                                ((rect.bottom() - pos.y) / rect.height()).clamp(0., 1.),
                            ]);
                            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                        }
                        let mut remove = None;
                        let count = points.len();
                        for (i, p) in points.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{}", i + 1));
                                    ui.add_enabled(
                                        i > 0 && i + 1 < count,
                                        egui::DragValue::new(&mut p[0])
                                            .range(0.0..=1.0)
                                            .speed(0.001)
                                            .max_decimals(7),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut p[1])
                                            .range(0.0..=1.0)
                                            .speed(0.001)
                                            .max_decimals(7),
                                    );
                                    if i > 0 && i + 1 < count && ui.small_button("삭제").clicked()
                                    {
                                        remove = Some(i);
                                    }
                                });
                            });
                        }
                        if let Some(i) = remove {
                            points.remove(i);
                        }
                        if ui
                            .add_enabled(points.len() < MAX_POINTS, egui::Button::new("점 추가"))
                            .clicked()
                        {
                            let i = points
                                .windows(2)
                                .enumerate()
                                .max_by(|(_, a), (_, b)| {
                                    (a[1][0] - a[0][0]).total_cmp(&(b[1][0] - b[0][0]))
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            points.insert(
                                i + 1,
                                [
                                    (points[i][0] + points[i + 1][0]) * 0.5,
                                    (points[i][1] + points[i + 1][1]) * 0.5,
                                ],
                            );
                        }
                        if ui.button("곡선 해제").clicked() {
                            points.clear();
                        }
                        if let Some(curve) = Curve::new(&points) {
                            curves[channel] = curve;
                        } else {
                            ui.colored_label(
                                crate::theme::ERROR,
                                "점 순서·간격을 확인하세요. 이전 곡선을 유지합니다.",
                            );
                        }
                    }
                });
            });
        }
        for (region, name) in ["섀도", "중간", "하이라이트"].iter().enumerate() {
            ui.push_id(("grading", region), |ui| {
                ui.collapsing(*name, |ui| {
                    for (c, label) in ["빨강 EV", "녹색 EV", "파랑 EV"].iter().enumerate() {
                        crate::theme::adjustment(
                            ui,
                            label,
                            &mut grading[region][c],
                            -2.0..=2.0,
                            0.0,
                        );
                    }
                });
            });
        }
    });
    if let Some(edit) = ColorEdit::new(curves, grading) {
        spec.set_color_edit(edit);
    }
    before != spec.color_edit()
}
