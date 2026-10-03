//! 기본 컴포넌트(ADR-0154 2층): 버튼·탭·토글·입력·글자. 화면 코드는 egui 위젯 대신 이것을 쓴다.
//!
//! 모든 컨트롤은 [`CONTROL_HEIGHT`] 높이, 같은 모서리·색 역할을 쓴다. 키보드 포커스와
//! 비활성 처리는 egui 기본 동작을 그대로 유지한다.
use super::tokens::*;
use egui::{Color32, RichText};

/// 버튼 종류. 한 창에 [`Kind::Primary`]는 하나만 둔다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 창의 주 동작(내보내기·적용).
    Primary,
    /// 일반 동작.
    Secondary,
    /// 테두리·바탕 없는 글자 단추(도구 막대·목록 안 보조 동작).
    Quiet,
    /// 되돌릴 수 없는 동작(삭제·제거).
    Danger,
}

/// 종류·크기를 정한 버튼. `width`가 0이면 글자 폭에 맞춘다.
pub fn button_kind(
    ui: &mut egui::Ui,
    kind: Kind,
    label: &str,
    enabled: bool,
    width: f32,
) -> egui::Response {
    let on = enabled && ui.is_enabled();
    let text = RichText::new(label)
        .size(FONT_BODY)
        .color(match (kind, on) {
            (_, false) => DISABLED,
            (Kind::Primary, true) => Color32::WHITE,
            (Kind::Danger, true) => ERROR,
            (Kind::Quiet, true) => MUTED,
            (Kind::Secondary, true) => TEXT,
        });
    let mut button = egui::Button::new(text).min_size(egui::vec2(width, CONTROL_HEIGHT));
    button = match kind {
        Kind::Primary if on => button.fill(PRIMARY),
        Kind::Quiet => button.frame(false),
        _ => button.fill(BUTTON),
    };
    ui.add_enabled(enabled, button)
}

/// 본문 크기 글자의 한 줄 폭. 글자에 맞춰 단추 폭을 미리 정할 때 쓴다.
pub fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), egui::FontId::proportional(FONT_BODY), TEXT)
        .size()
        .x
}

/// 일반 버튼.
pub fn button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    button_kind(ui, Kind::Secondary, label, true, 0.0)
}

/// 목적을 드러내는 라벨과 동일한 높이로 주 동작을 표시한다.
pub fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    button_kind(ui, Kind::Primary, label, enabled, 0.0)
}

/// 되돌릴 수 없는 동작 버튼.
pub fn danger(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    button_kind(ui, Kind::Danger, label, enabled, 0.0)
}

/// 글리프 하나를 담는 정사각 단추. 뜻은 반드시 `tooltip`으로 알린다.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, tooltip: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(glyph).size(FONT_BODY))
            .frame(false)
            .min_size(egui::vec2(CONTROL_COMPACT, CONTROL_COMPACT)),
    )
    .on_hover_text(tooltip)
}

/// 켜고 끄는 단추. 켜짐은 선택 바탕으로, `warn`이면 경고색 글자로 넓은 영향을 알린다.
pub fn toggle_button(
    ui: &mut egui::Ui,
    label: &str,
    on: bool,
    warn: bool,
    width: f32,
) -> egui::Response {
    let color = match (on, warn) {
        (true, true) => WARNING,
        (true, false) => TEXT,
        (false, _) => MUTED,
    };
    let mut text = RichText::new(label).size(FONT_BODY).color(color);
    if on {
        text = text.strong();
    }
    let response = ui.add(
        egui::Button::new(text)
            .fill(if on { SELECTED } else { BUTTON })
            .stroke(if on && warn {
                egui::Stroke::new(1.0_f32, WARNING)
            } else {
                egui::Stroke::NONE
            })
            .min_size(egui::vec2(width, CONTROL_HEIGHT)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, response.enabled(), on, label)
    });
    response
}

/// 같은 폭으로 붙은 선택지(예: 컬러/흑백). 바뀌면 참을 돌려준다.
pub fn segmented(ui: &mut egui::Ui, selected: &mut usize, options: &[&str], width: f32) -> bool {
    let before = *selected;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let each = (width / options.len().max(1) as f32).floor();
        for (index, option) in options.iter().enumerate() {
            let on = *selected == index;
            if ui
                .add(
                    egui::Button::new(RichText::new(*option).size(FONT_BODY).color(if on {
                        TEXT
                    } else {
                        MUTED
                    }))
                    .fill(if on { SELECTED } else { BUTTON })
                    .corner_radius(0)
                    .min_size(egui::vec2(each, CONTROL_HEIGHT)),
                )
                .clicked()
            {
                *selected = index;
            }
        }
    });
    before != *selected
}

/// 한 줄 입력의 공통 모양: 높이를 버튼과 맞추고 위아래 여백으로 글자를 가운데에 둔다.
/// (egui의 세로 가운데 정렬은 힌트 글자를 칸 밖에 그려 쓰지 않는다.) 힌트·글자 수 제한은 호출자가 붙인다.
pub fn field(edit: egui::TextEdit<'_>) -> egui::TextEdit<'_> {
    edit.min_size(egui::vec2(0.0, CONTROL_HEIGHT))
        .margin(egui::Margin::symmetric(SPACE_S as i8 + 2, FIELD_PAD_Y))
}

/// 선택 상자. 폭을 넘는 글자는 말줄임해 패널을 밀어내지 않는다(egui 선택 상자는 글자 폭만큼 커진다).
pub fn select(id: &str, selected: impl Into<egui::WidgetText>, width: f32) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(width)
        .wrap_mode(egui::TextWrapMode::Truncate)
}

/// 네이티브 버튼의 키보드·비활성 처리를 유지하며 현재 작업을 밑줄로 표시한다.
pub fn tab(ui: &mut egui::Ui, label: &str, selected: bool, enabled: bool) -> egui::Response {
    tab_sized(ui, label, selected, enabled, 0.0)
}

/// `tab`과 같지만 최소 폭을 받아 한 줄의 탭들이 같은 크기로 보이게 한다.
pub fn tab_sized(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    enabled: bool,
    min_width: f32,
) -> egui::Response {
    let width = (ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            TEXT,
        )
        .size()
        .x
        // 같은 폭으로 나눈 탭은 좁은 패널에서도 한 줄에 들도록 여백을 줄인다.
        + if min_width > 0.0 { SPACE_M } else { SPACE_XL })
    .max(min_width);
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(if selected { TEXT } else { MUTED }))
            .frame(false)
            .min_size(egui::vec2(width, CONTROL_HEIGHT)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            response.enabled(),
            selected,
            label,
        )
    });
    if selected || response.has_focus() || response.hovered() {
        ui.painter().line_segment(
            [response.rect.left_bottom(), response.rect.right_bottom()],
            egui::Stroke::new(
                2.0_f32,
                if response.enabled() && (selected || response.has_focus()) {
                    ACCENT
                } else {
                    MUTED
                },
            ),
        );
    }
    response
}

/// 긴 설명을 패널에 늘어놓지 않고 작은 `?` 표시에 담는다. 마우스를 올리면 전문이 보인다.
pub fn help(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(RichText::new("?").size(FONT_CAPTION).color(MUTED))
            .sense(egui::Sense::hover()),
    )
    .on_hover_text(text);
}

/// 화면·창 제목. 한 줄로 두고 넘치면 말줄임하며 전문은 툴팁으로 보인다.
pub fn title(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    ui.add(egui::Label::new(RichText::new(&text).size(FONT_TITLE).strong().color(TEXT)).truncate())
        .on_hover_text(text)
}

/// 작은 보조 설명. 폭이 모자라면 줄을 바꾼다.
pub fn caption(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(FONT_CAPTION).color(MUTED)).wrap())
}

/// 오류 문장. 색만이 아니라 문구로도 실패를 알린다.
pub fn error_text(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(FONT_BODY).color(ERROR)).wrap())
}

/// 얇은 구분선. 위아래 간격은 기본 줄 간격을 쓴다.
pub fn divider(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        egui::Stroke::new(1.0_f32, BORDER),
    );
}

/// 색상과 문구를 함께 제공하는 고정 높이 작업 상태 배지다.
pub fn status_badge(ui: &mut egui::Ui, label: &str, error: bool) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(RADIUS)
        .inner_margin(egui::Margin::symmetric(SPACE_M as i8 - 2, SPACE_XS as i8))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(FONT_CAPTION).color(if error {
                ERROR
            } else {
                MUTED
            }));
        });
}
