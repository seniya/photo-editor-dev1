//! 점 제거 도구(Lightroom Spot Removal Q, roadmap_131 E7).
//!
//! 도구를 켜고 사진을 누르면 그 자리에 힐링 점을 더한다(원본은 반지름 2.5배 옆). 오른쪽 패널에서
//! 고른 점의 크기·페더·불투명도·방식·원본 위치를 고친다. 켜져 있는 동안 사진 위에 대상(흰 원)과
//! 원본(회색 원)을 그린다.
use photo_core::edit::EditSpec;
use photo_core::spots::{SPOT_COUNT, Spot, Spots};

/// 도구가 켜져 있는가.
pub fn active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("spot-tool")))
        .unwrap_or(false)
}

/// 도구를 켜거나 끈다.
pub fn set_active(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("spot-tool"), on));
}

/// 먼지 찾기(Visualize Spots) 문턱값. 도구가 꺼져 있거나 표시를 끄면 0이다.
pub fn visualize(ctx: &egui::Context) -> f32 {
    let (on, level) = ctx.data(|d| {
        (
            d.get_temp::<bool>(egui::Id::new("spot-visualize"))
                .unwrap_or(false),
            d.get_temp::<f32>(egui::Id::new("spot-visualize-level"))
                .unwrap_or(0.5),
        )
    });
    if on && active(ctx) {
        // 단계가 높을수록 작은 차이도 드러난다(문턱 0.12 → 0.01).
        0.12 - 0.11 * level.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 먼지 찾기 표시를 켜거나 끈다(A).
pub fn toggle_visualize(ctx: &egui::Context) {
    let id = egui::Id::new("spot-visualize");
    let on = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    ctx.data_mut(|d| d.insert_temp(id, !on));
}

/// 고른 점 번호.
fn selected(ctx: &egui::Context) -> usize {
    ctx.data(|d| d.get_temp::<usize>(egui::Id::new("spot-selected")))
        .unwrap_or(0)
}

/// 새 점의 반지름(짧은 변 대비). 패널의 크기 슬라이더가 정한다.
fn brush(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(egui::Id::new("spot-radius")))
        .unwrap_or(0.02)
}

/// 원본 정규 좌표 `uv`에 점을 더한다. 상한이면 거짓이다. `aspect`는 짧은 변/폭이다.
pub fn add(ctx: &egui::Context, spec: &mut EditSpec, uv: [f32; 2], aspect: f32) -> bool {
    let mut list = spec.spots().list();
    if list.len() >= SPOT_COUNT {
        return false;
    }
    list.push(Spot::new(uv, brush(ctx), aspect));
    match Spots::from_list(&list) {
        Some(spots) => {
            spec.set_spots(spots);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("spot-selected"), list.len() - 1));
            true
        }
        None => false,
    }
}

/// 오른쪽 패널 내용. 바뀌었으면 참이다.
pub fn ui(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    let mut on = active(ui.ctx());
    if ui
        .toggle_value(&mut on, "점 제거 켜기 · Q")
        .on_hover_text("켜고 사진을 누르면 그 자리의 먼지·잡티를 지웁니다")
        .changed()
    {
        set_active(ui.ctx(), on);
    }
    if on {
        let mut visualize = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(egui::Id::new("spot-visualize")))
            .unwrap_or(false);
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut visualize, "먼지 찾기 · A")
                .on_hover_text(
                    "사진을 흑백 윤곽으로 보여 먼지·잡티를 흰 점으로 드러냅니다. 화면 전용입니다",
                )
                .changed()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("spot-visualize"), visualize));
            }
        });
        if visualize {
            let mut level = ui
                .ctx()
                .data(|d| d.get_temp::<f32>(egui::Id::new("spot-visualize-level")))
                .unwrap_or(0.5);
            if crate::theme::adjustment(ui, "감도", &mut level, 0.0..=1.0, 0.5) {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("spot-visualize-level"), level));
            }
        }
    }
    let mut radius = brush(ui.ctx());
    if crate::theme::adjustment(ui, "새 점 크기", &mut radius, 0.002..=0.2, 0.02) {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("spot-radius"), radius));
    }
    let mut list = spec.spots().list();
    if list.is_empty() {
        crate::theme::caption(ui, format!("점이 없습니다 · 최대 {SPOT_COUNT}개"));
        return false;
    }
    let mut current = selected(ui.ctx()).min(list.len() - 1);
    let numbers: Vec<(usize, String)> = (0..list.len()).map(|i| (i, (i + 1).to_string())).collect();
    crate::theme::choice_grid(ui, &mut current, &numbers, 8);
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("spot-selected"), current));
    let before = list.clone();
    let spot = &mut list[current];
    let mut mode = usize::from(!spot.heal);
    crate::theme::form_row(ui, "방식", |ui| {
        let width = ui.available_width();
        crate::theme::segmented(ui, &mut mode, &["힐링", "복제"], width)
    });
    spot.heal = mode == 0;
    crate::theme::adjustment(ui, "크기", &mut spot.radius, 0.002..=0.2, 0.02);
    crate::theme::adjustment(ui, "페더", &mut spot.feather, 0.0..=1.0, 0.5);
    crate::theme::adjustment(ui, "불투명도", &mut spot.opacity, 0.0..=1.0, 1.0);
    ui.collapsing("원본 위치", |ui| {
        crate::theme::adjustment(ui, "원본 X", &mut spot.source[0], 0.0..=1.0, spot.target[0]);
        crate::theme::adjustment(ui, "원본 Y", &mut spot.source[1], 0.0..=1.0, spot.target[1]);
    });
    let mut remove = false;
    let mut clear = false;
    crate::theme::fill_row(ui, 2, |ui, width| {
        remove = crate::theme::button_kind(
            ui,
            crate::theme::Kind::Secondary,
            "이 점 지우기",
            true,
            width,
        )
        .clicked();
        clear =
            crate::theme::button_kind(ui, crate::theme::Kind::Danger, "모두 지우기", true, width)
                .clicked();
    });
    if remove {
        list.remove(current);
    }
    if clear {
        list.clear();
    }
    if list != before
        && let Some(spots) = Spots::from_list(&list)
    {
        spec.set_spots(spots);
        return true;
    }
    false
}

/// 켜진 동안 사진 위에 점을 그린다. `to_screen`은 원본 정규 좌표를 화면 좌표로 보낸다.
pub fn overlay(
    ctx: &egui::Context,
    spec: &EditSpec,
    short_px: f32,
    to_screen: impl Fn([f32; 2]) -> Option<egui::Pos2>,
) {
    if !active(ctx) {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("spot-overlay"),
    ));
    let current = selected(ctx);
    for (i, spot) in spec.spots().list().iter().enumerate() {
        let (Some(t), Some(s)) = (to_screen(spot.target), to_screen(spot.source)) else {
            continue;
        };
        let r = (spot.radius * short_px).max(3.0);
        let strong = i == current;
        let white = egui::Color32::from_white_alpha(if strong { 230 } else { 140 });
        painter.circle_stroke(
            t,
            r,
            egui::Stroke::new(if strong { 2.0_f32 } else { 1.0_f32 }, white),
        );
        painter.circle_stroke(
            s,
            r,
            egui::Stroke::new(1.0_f32, egui::Color32::from_gray(150)),
        );
        painter.line_segment(
            [s, t],
            egui::Stroke::new(1.0_f32, egui::Color32::from_gray(120)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 사진을 누르면 점이 더해지고 그 점이 선택된다. 패널에서 지울 수 있다.
    #[test]
    fn add_select_and_remove() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut spec = EditSpec::neutral();
        assert!(add(&ctx, &mut spec, [0.3, 0.4], 0.66));
        assert!(add(&ctx, &mut spec, [0.6, 0.4], 0.66));
        assert_eq!(spec.spots().list().len(), 2);
        assert_eq!(selected(&ctx), 1);
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                super::ui(ui, &mut spec);
            });
        });
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "힐링"))
        );
    }

    /// 먼지 찾기는 도구가 켜져 있을 때만 문턱값을 내고, 감도가 높을수록 문턱이 낮다.
    #[test]
    fn visualize_threshold_follows_tool_and_level() {
        let ctx = egui::Context::default();
        toggle_visualize(&ctx);
        assert_eq!(visualize(&ctx), 0.0, "도구가 꺼져 있으면 표시하지 않는다");
        set_active(&ctx, true);
        assert!((visualize(&ctx) - 0.065).abs() < 1e-6);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("spot-visualize-level"), 1.0f32));
        assert!((visualize(&ctx) - 0.01).abs() < 1e-6);
        toggle_visualize(&ctx);
        assert_eq!(visualize(&ctx), 0.0);
    }
}
