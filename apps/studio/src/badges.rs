//! 선별 배지(별점·깃발·색 라벨)와 색 라벨 규약(roadmap_131 C1·C2).
//!
//! Lightroom처럼 **값이 있을 때만** 배지를 그린다. 아무 값도 없는 사진은 마우스를 올렸을 때만
//! 빈 별과 깃발을 흐리게 보인다. 색 라벨은 Lightroom XMP 규약(`xmp:Label` = Red·Yellow·Green·
//! Blue·Purple)을 그대로 저장하므로 DB·XMP 형식을 바꾸지 않는다. 그 밖의 자유 라벨도 유지한다.
use egui::{Color32, Response, RichText, Ui};

/// Lightroom 기본 색 라벨: 저장 문자열, 표시 이름, 색, 단축키 숫자(보라는 없음).
pub const COLOR_LABELS: [(&str, &str, Color32, Option<u8>); 5] = [
    ("Red", "빨강", Color32::from_rgb(214, 72, 72), Some(6)),
    ("Yellow", "노랑", Color32::from_rgb(222, 190, 64), Some(7)),
    ("Green", "초록", Color32::from_rgb(92, 168, 88), Some(8)),
    ("Blue", "파랑", Color32::from_rgb(78, 128, 214), Some(9)),
    ("Purple", "보라", Color32::from_rgb(150, 100, 196), None),
];

/// 라벨 문자열이 색 라벨이면 그 색과 표시 이름.
pub fn color_label(label: &str) -> Option<(Color32, &'static str)> {
    COLOR_LABELS
        .iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(label))
        .map(|(_, korean, color, _)| (*color, *korean))
}

/// 숫자 키(6~9)의 색 라벨 저장 문자열.
pub fn label_for_key(digit: u8) -> Option<&'static str> {
    COLOR_LABELS
        .iter()
        .find(|(.., key)| *key == Some(digit))
        .map(|(name, ..)| *name)
}

/// 배지를 누른 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// 별점을 이 값으로(같은 별을 다시 누르면 0).
    Rating(u8),
    /// 채택 토글.
    Pick,
    /// 거부 토글.
    Reject,
}

/// 한 줄 배지. `hovered`가 참이면 값이 없어도 빈 별·깃발을 흐리게 보인다.
///
/// 높이는 값 유무와 관계없이 같아 격자 행이 흔들리지 않는다. `enabled`가 거짓이면 눌러도 무시한다.
pub fn row(
    ui: &mut Ui,
    selection: &photo_catalog::Selection,
    hovered: bool,
    enabled: bool,
) -> Option<Click> {
    let mut click = None;
    let blank = selection.rating == 0 && selection.flag == 0 && selection.label.is_empty();
    // 높이를 고정해 값 유무·마우스 위치와 무관하게 행이 같은 높이를 차지한다.
    // 폭은 내용만큼만 차지한다(같은 줄의 메뉴 버튼과 카드 폭을 밀어내지 않는다).
    let size = egui::vec2(0.0, 18.0);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(size);
            ui.set_max_height(18.0);
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.spacing_mut().button_padding = egui::vec2(1.0, 0.0);
            ui.spacing_mut().interact_size.y = 16.0;
            if blank && !hovered {
                return;
            }
            let dim = crate::theme::MUTED.gamma_multiply(0.6);
            for star in 1..=5u8 {
                let lit = star <= selection.rating;
                if !lit && !hovered {
                    continue;
                }
                let text = RichText::new(if lit { "★" } else { "☆" })
                    .size(crate::theme::FONT_CAPTION)
                    .color(if lit { crate::theme::TEXT } else { dim });
                if badge(ui, text, enabled)
                    .on_hover_text(format!("별점 {star} · {star} 키"))
                    .clicked()
                {
                    click = Some(Click::Rating(if selection.rating == star {
                        0
                    } else {
                        star
                    }));
                }
            }
            ui.add_space(crate::theme::SPACE_S);
            let (pick, reject) = (selection.flag == 1, selection.flag == -1);
            if pick || hovered {
                let text = RichText::new("⚑")
                    .size(crate::theme::FONT_CAPTION)
                    .color(if pick { crate::theme::TEXT } else { dim });
                if badge(ui, text, enabled).on_hover_text("채택 · P").clicked() {
                    click = Some(Click::Pick);
                }
            }
            if reject || hovered {
                let color = if reject { crate::theme::ERROR } else { dim };
                if cross_button(ui, egui::vec2(14.0, 16.0), color, enabled, "거부")
                    .on_hover_text("거부 · X")
                    .clicked()
                {
                    click = Some(Click::Reject);
                }
            }
            if !selection.label.is_empty() {
                ui.add_space(crate::theme::SPACE_S);
                match color_label(&selection.label) {
                    Some((color, name)) => {
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, color);
                        response.on_hover_text(format!("색 라벨 {name}"));
                    }
                    None => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&selection.label)
                                    .size(crate::theme::FONT_CAPTION)
                                    .weak(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!("라벨 {}", selection.label));
                    }
                }
            }
        },
    );
    click
}

/// 그린 × 표시 단추. 글꼴(특히 Windows 맑은 고딕)에 없는 기호 대신 선 두 개로 그린다.
pub fn cross_button(
    ui: &mut Ui,
    size: egui::Vec2,
    color: Color32,
    enabled: bool,
    label: &str,
) -> Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let color = if response.hovered() && enabled {
        crate::theme::TEXT
    } else {
        color
    };
    let half = size.min_elem() * 0.24;
    let c = rect.center();
    let stroke = egui::Stroke::new(1.6_f32, color);
    ui.painter().line_segment(
        [c + egui::vec2(-half, -half), c + egui::vec2(half, half)],
        stroke,
    );
    ui.painter().line_segment(
        [c + egui::vec2(-half, half), c + egui::vec2(half, -half)],
        stroke,
    );
    response
}

/// 테두리 없는 작은 누름 영역.
fn badge(ui: &mut Ui, text: RichText, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(text).frame(false).small())
}

/// 눌린 배지를 선별 값에 적용한다. 바뀌었으면 참이다.
pub fn apply(selection: &mut photo_catalog::Selection, click: Click) -> bool {
    let before = selection.clone();
    match click {
        Click::Rating(rating) => selection.rating = rating,
        Click::Pick => selection.flag = if selection.flag == 1 { 0 } else { 1 },
        Click::Reject => selection.flag = if selection.flag == -1 { 0 } else { -1 },
    }
    *selection != before
}

/// 거부한 사진의 썸네일을 흐리게 덮는다(Lightroom처럼 거부는 어둡게 보인다).
pub fn dim_rejected(ui: &Ui, rect: egui::Rect, selection: &photo_catalog::Selection) {
    if selection.flag == -1 {
        ui.painter()
            .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 색 라벨은 Lightroom 저장 문자열로 식별하고, 숫자 키 6~9에 대응한다.
    #[test]
    fn color_labels_follow_lightroom_names_and_keys() {
        assert_eq!(color_label("Red").map(|(_, n)| n), Some("빨강"));
        assert_eq!(color_label("blue").map(|(_, n)| n), Some("파랑"));
        assert!(color_label("고객 전달").is_none());
        assert_eq!(label_for_key(6), Some("Red"));
        assert_eq!(label_for_key(9), Some("Blue"));
        assert_eq!(label_for_key(5), None);
    }

    /// 깃발은 토글이다. 같은 별을 다시 누르면 0이 되는 것은 `row`가 `Rating(0)`을 돌려주어 처리한다.
    #[test]
    fn clicks_toggle_like_lightroom() {
        let mut s = photo_catalog::Selection::default();
        assert!(apply(&mut s, Click::Rating(3)));
        assert!(!apply(&mut s, Click::Rating(3)), "같은 값은 변경이 아니다");
        assert!(apply(&mut s, Click::Rating(0)));
        assert_eq!(s.rating, 0);
        assert!(apply(&mut s, Click::Pick));
        assert_eq!(s.flag, 1);
        assert!(apply(&mut s, Click::Reject));
        assert_eq!(s.flag, -1);
        assert!(apply(&mut s, Click::Reject));
        assert_eq!(s.flag, 0);
    }

    /// 값이 없는 사진은 마우스를 올리지 않으면 배지 글자를 그리지 않는다. 행 높이는 같다.
    #[test]
    fn blank_selection_draws_nothing_until_hovered() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let blank = photo_catalog::Selection::default();
        let texts = |hovered: bool| {
            let mut height = 0.0;
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let top = ui.cursor().top();
                    row(ui, &blank, hovered, true);
                    height = ui.cursor().top() - top;
                });
            });
            // 거부 표시는 글자 대신 선 두 개로 그리므로 글자와 선분을 함께 센다.
            let count = out
                .shapes
                .iter()
                .filter(|s| {
                    matches!(
                        &s.shape,
                        egui::Shape::Text(_) | egui::Shape::LineSegment { .. }
                    )
                })
                .count();
            (count, height)
        };
        let (quiet, h1) = texts(false);
        let (shown, h2) = texts(true);
        assert_eq!(quiet, 0);
        assert!(shown >= 8, "빈 별 5개 · 채택 깃발 · 거부 × 선 두 개");
        assert!((h1 - h2).abs() < 0.5);
    }
}
