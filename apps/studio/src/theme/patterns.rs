//! 조합 패턴(ADR-0154 3층): 기본 컴포넌트를 묶은 패널 묶음·이름-값 줄·같은 폭 단추 줄·창 바닥.
//!
//! 화면(4층)은 이 패턴으로 짠다. 같은 역할의 영역은 어느 화면에서든 같은 모양·간격을 가진다.
use super::tokens::*;
use egui::RichText;

/// 작업 막대의 공통 여백과 중성 배경을 제공한다.
pub fn toolbar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .inner_margin(egui::Margin::symmetric(SPACE_L as i8, SPACE_S as i8))
}

/// 왼쪽·오른쪽 패널의 바탕과 안쪽 여백.
pub fn side_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .inner_margin(egui::Margin::symmetric(SPACE_L as i8, SPACE_M as i8))
}

/// 제목과 보조 설명을 같은 위계로 표시하며 창별 업무 상태는 호출자가 유지한다.
pub fn section(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.label(RichText::new(title).size(FONT_SECTION).strong().color(TEXT));
    if !detail.is_empty() {
        ui.add(egui::Label::new(RichText::new(detail).size(FONT_CAPTION).color(MUTED)).wrap());
    }
    ui.add_space(SPACE_S);
}

/// Lightroom 패널 묶음: 폭 전체가 눌리는 머리줄(▸/▾·제목)과 접히는 본문.
///
/// `forced`가 있으면 그 상태로 맞춘다(도구 찾기·Solo). 머리줄 응답을 돌려줘 호출자가 Solo를 처리한다.
pub fn panel_section<R>(
    ui: &mut egui::Ui,
    title: &str,
    default_open: bool,
    forced: Option<bool>,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    panel_section_id(ui, title, title, default_open, forced, body)
}

/// [`panel_section`]과 같지만 펼침 상태를 `id`로 기억한다. 제목에 개수처럼 바뀌는 값이 있을 때 쓴다.
pub fn panel_section_id<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_open: bool,
    forced: Option<bool>,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    let id = ui.make_persistent_id(("panel-section", id));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    if let Some(open) = forced {
        state.set_open(open);
    }
    let width = ui.available_width();
    let (rect, header) =
        ui.allocate_exact_size(egui::vec2(width, SECTION_HEIGHT), egui::Sense::click());
    if header.clicked() {
        state.toggle(ui);
    }
    let open = state.is_open();
    header.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, ui.is_enabled(), title)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if header.hovered() || header.has_focus() {
            HOVER
        } else {
            CARD
        };
        painter.rect_filled(rect, RADIUS, fill);
        if header.has_focus() {
            painter.rect_stroke(
                rect,
                RADIUS,
                egui::Stroke::new(1.0_f32, ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        // 펼침 표시는 글꼴 글리프 대신 직접 그린다(한글 글꼴에 없는 기호가 네모로 보이는 것을 막는다).
        let center = egui::pos2(rect.left() + SPACE_L + 4.0, rect.center().y);
        let points = if open {
            vec![
                center + egui::vec2(-4.0, -2.0),
                center + egui::vec2(4.0, -2.0),
                center + egui::vec2(0.0, 3.0),
            ]
        } else {
            vec![
                center + egui::vec2(-2.0, -4.0),
                center + egui::vec2(3.0, 0.0),
                center + egui::vec2(-2.0, 4.0),
            ]
        };
        let color = if ui.is_enabled() { MUTED } else { DISABLED };
        painter.add(egui::Shape::convex_polygon(
            points,
            color,
            egui::Stroke::NONE,
        ));
        let galley = painter.layout_no_wrap(
            title.to_owned(),
            egui::FontId::proportional(FONT_SECTION),
            if ui.is_enabled() { TEXT } else { DISABLED },
        );
        painter.galley(
            egui::pos2(
                rect.left() + SPACE_L + SPACE_XL + SPACE_XS,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            TEXT,
        );
    }
    state.store(ui.ctx());
    if open {
        ui.add_space(SPACE_S);
        body(ui);
        ui.add_space(SPACE_M);
    }
    header
}

/// 같은 폭 선택지 격자: 한 줄에 `columns`개씩 놓고 고른 것을 선택 바탕으로 보인다.
/// 이번 프레임에 누른 선택지를 돌려준다(이미 고른 것을 다시 눌러도 돌려준다).
/// 색 밴드(8개)·자르기 비율·점 번호처럼 선택지가 많아 한 줄 분할 선택에 다 들지 않을 때 쓴다.
pub fn choice_grid<T: PartialEq + Copy, S: AsRef<str>>(
    ui: &mut egui::Ui,
    selected: &mut T,
    options: &[(T, S)],
    columns: usize,
) -> Option<T> {
    let mut clicked = None;
    for row in options.chunks(columns.max(1)) {
        fill_row(ui, columns, |ui, width| {
            for (value, label) in row {
                let on = *selected == *value;
                // 정확한 크기로 놓아 긴 이름은 말줄임한다(줄이 패널 폭을 넘지 않는다).
                if ui
                    .add_sized(
                        egui::vec2(width, CONTROL_HEIGHT),
                        egui::Button::new(
                            RichText::new(label.as_ref()).size(FONT_BODY).color(if on {
                                TEXT
                            } else {
                                MUTED
                            }),
                        )
                        .fill(if on { SELECTED } else { BUTTON })
                        .truncate(),
                    )
                    .on_hover_text(label.as_ref())
                    .clicked()
                {
                    *selected = *value;
                    clicked = Some(*value);
                }
            }
        });
    }
    clicked
}

/// 목록 한 줄: 폭 전체가 눌리고 오른쪽에 개수 같은 보조 값을 흐리게 둔다. 긴 이름은 말줄임한다.
pub fn list_row(ui: &mut egui::Ui, selected: bool, label: &str, trailing: &str) -> egui::Response {
    ui.add(
        egui::Button::selectable(selected, RichText::new(label).size(FONT_BODY))
            .right_text(RichText::new(trailing).size(FONT_CAPTION).color(MUTED))
            .truncate()
            .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT)),
    )
}

/// 접히지 않는 패널 묶음 머리: [`panel_section`]과 같은 띠·글자에 펼침 표시만 없다.
/// `action`이 있으면 오른쪽 끝에 작은 단추를 두고, 눌렸으면 참을 돌려준다.
pub fn panel_header(ui: &mut egui::Ui, title: &str, action: Option<(&str, &str, bool)>) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, SECTION_HEIGHT), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS, CARD);
    let galley = painter.layout_no_wrap(
        title.to_owned(),
        egui::FontId::proportional(FONT_SECTION),
        TEXT,
    );
    painter.galley(
        egui::pos2(
            rect.left() + SPACE_L,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        TEXT,
    );
    let Some((label, tooltip, enabled)) = action else {
        return false;
    };
    let size = egui::vec2(CONTROL_COMPACT, CONTROL_COMPACT);
    let button = egui::Rect::from_center_size(
        egui::pos2(rect.right() - SPACE_S - size.x / 2.0, rect.center().y),
        size,
    );
    ui.add_enabled_ui(enabled, |ui| {
        ui.put(
            button,
            egui::Button::new(RichText::new(label).size(FONT_BODY)).frame(false),
        )
        .on_hover_text(tooltip)
        .clicked()
    })
    .inner
}

/// 묶음 안의 작은 소제목(Lightroom의 "톤"·"외관" 같은 구분). 글자 오른쪽으로 가는 선을 긋는다.
pub fn group_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(SPACE_XS);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(FONT_CAPTION).color(MUTED));
        let rest = ui.available_rect_before_wrap();
        ui.painter().hline(
            rest.x_range(),
            rest.center().y,
            egui::Stroke::new(1.0_f32, BORDER),
        );
    });
}

/// 오른쪽 끝에 글자 단추 하나를 둔 소제목(예: "톤 · 자동"). 단추가 눌리면 참.
pub fn group_label_action(ui: &mut egui::Ui, text: &str, action: &str, tooltip: &str) -> bool {
    ui.add_space(SPACE_XS);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(FONT_CAPTION).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clicked = ui
                .add(
                    egui::Button::new(RichText::new(action).size(FONT_CAPTION).color(TEXT))
                        .fill(BUTTON)
                        .min_size(egui::vec2(0.0, CONTROL_COMPACT - SPACE_S)),
                )
                .on_hover_text(tooltip)
                .clicked();
            let rest = ui.available_rect_before_wrap();
            ui.painter().hline(
                rest.x_range(),
                rest.center().y,
                egui::Stroke::new(1.0_f32, BORDER),
            );
            clicked
        })
        .inner
    })
    .inner
}

/// 슬라이더·이름-값 줄이 공유하는 이름 칸 폭. 패널 폭의 약 1/4이다.
pub fn label_width(ui: &egui::Ui) -> f32 {
    (ui.available_width() * 0.26).clamp(LABEL_MIN, LABEL_MAX)
}

/// 이름 칸에 글자를 그린다. 칸보다 길면 말줄임하고 전문은 툴팁으로 보인다.
pub fn row_label(ui: &mut egui::Ui, text: &str, width: f32, height: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    // 이름은 할당한 칸 안에 직접 그린다. 하위 Ui를 쓰면 칸을 한 번 더 차지해 막대 위치가 어긋난다.
    let galley = egui::WidgetText::from(RichText::new(text).size(FONT_BODY)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        width - SPACE_S,
        egui::TextStyle::Body,
    );
    let top = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(
        egui::pos2(rect.left(), top),
        galley,
        if ui.is_enabled() { MUTED } else { DISABLED },
    );
    response
}

/// 이름-컨트롤 한 줄. 이름 칸이 슬라이더와 같은 폭이라 패널 안 모든 컨트롤이 같은 x에서 시작한다.
pub fn form_row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    form_row_tip(ui, label, label, add)
}

/// [`form_row`]과 같지만 이름에 마우스를 올리면 `tip` 설명을 보인다.
pub fn form_row_tip<R>(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        let width = label_width(ui);
        row_label(ui, label, width, CONTROL_HEIGHT).on_hover_text(tip);
        add(ui)
    })
    .inner
}

/// 한 줄에 `count`개를 같은 폭으로 놓을 때 하나의 폭.
pub fn equal_width(ui: &egui::Ui, count: usize) -> f32 {
    let count = count.max(1) as f32;
    ((ui.available_width() - SPACE_S * (count - 1.0)) / count)
        .floor()
        .max(40.0)
}

/// 같은 폭 단추 줄. `add`는 단추 하나의 폭을 받는다.
pub fn fill_row<R>(
    ui: &mut egui::Ui,
    count: usize,
    add: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_S;
        ui.spacing_mut().button_padding.x = SPACE_S;
        let width = equal_width(ui, count);
        add(ui, width)
    })
    .inner
}

/// 창 바닥의 실행 줄. 오른쪽부터 놓으므로 주 동작을 먼저 넣고 취소를 다음에 넣는다(Windows 순서).
pub fn footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(SPACE_S);
    super::divider(ui);
    ui.add_space(SPACE_S);
    // 한 줄 높이만 차지하게 크기를 정해 둔다. 그냥 오른쪽 정렬 배치를 쓰면 창의 남은 높이를 모두 먹는다.
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), CONTROL_HEIGHT),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_M;
            add(ui)
        },
    )
    .inner
}

/// 공통 창. 폭은 [`DIALOG_S`]~[`DIALOG_XL`] 단계 중 하나를 쓴다.
pub fn dialog(title: &str, width: f32) -> egui::Window<'_> {
    egui::Window::new(RichText::new(title).size(FONT_TITLE).strong())
        .default_width(width)
        .min_width(width.min(DIALOG_S))
        .collapsible(false)
}

/// 내용이 없을 때의 안내: 큰 한 줄, 다음 행동 설명, 그리고 그 행동 단추(`add`).
pub fn empty_state(ui: &mut egui::Ui, title: &str, detail: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space(SPACE_XXL * 2.0);
        ui.label(RichText::new(title).size(FONT_DISPLAY).color(TEXT));
        ui.add_space(SPACE_S);
        ui.add(egui::Label::new(RichText::new(detail).size(FONT_BODY).color(MUTED)).wrap());
        ui.add_space(SPACE_L);
        add(ui);
        ui.add_space(SPACE_XXL);
    });
}
