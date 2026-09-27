//! 사진 중심 공통 스타일과 보정/출력 컨트롤. 픽셀·저장 명세는 바꾸지 않는다.
use crate::{Action, export};
use egui::{Color32, RichText};

pub const CANVAS: Color32 = Color32::from_gray(22);
pub const PANEL: Color32 = Color32::from_gray(35);
pub const CARD: Color32 = Color32::from_gray(42);
pub const ACCENT: Color32 = Color32::from_rgb(151, 185, 210);
pub const TEXT: Color32 = Color32::from_gray(224);
pub const MUTED: Color32 = Color32::from_gray(159);
pub const ERROR: Color32 = Color32::from_rgb(255, 157, 142);
pub const BORDER: Color32 = Color32::from_gray(57);
pub const HOVER: Color32 = Color32::from_gray(55);
pub const SELECTED: Color32 = Color32::from_gray(62);
pub const PRIMARY: Color32 = Color32::from_rgb(63, 88, 108);
pub const WINDOW: Color32 = Color32::from_gray(38);
pub const RADIUS: u8 = 3;
pub const ROW_HEIGHT: f32 = 24.0;
pub const PANEL_WIDTH: f32 = 320.0;

/// 컨텍스트마다 공통 기준을 한 번 설치하고 사용자의 입력·패널 상태를 보존한다.
pub fn install(ctx: &egui::Context) {
    let id = egui::Id::new("studio-theme-installed");
    if ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        return;
    }
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(20.0));
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(28.0, 28.0);
    style.spacing.slider_width = 175.0;
    style.spacing.slider_rail_height = 3.0;
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.visuals = egui::Visuals::dark();
    style.visuals.handle_shape = egui::style::HandleShape::Circle;
    style.visuals.panel_fill = PANEL;
    style.visuals.window_fill = WINDOW;
    style.visuals.extreme_bg_color = CANVAS;
    style.visuals.text_edit_bg_color = Some(Color32::from_gray(29));
    style.visuals.faint_bg_color = CARD;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.weak_text_color = Some(MUTED);
    style.visuals.selection.bg_fill = SELECTED;
    style.visuals.selection.stroke = egui::Stroke::new(1.5_f32, ACCENT);
    style.visuals.widgets.inactive.bg_fill = CARD;
    style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.hovered.bg_fill = HOVER;
    style.visuals.widgets.hovered.weak_bg_fill = HOVER;
    style.visuals.widgets.active.bg_fill = SELECTED;
    style.visuals.widgets.active.weak_bg_fill = SELECTED;
    style.visuals.widgets.open.bg_fill = CARD;
    style.visuals.widgets.open.weak_bg_fill = CARD;
    style.visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(RADIUS);
    }
    style.visuals.window_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.error_fg_color = ERROR;
    style.visuals.striped = true;
    style.animation_time = 0.0;
    style.visuals.widgets.inactive.weak_bg_fill = CARD;
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.5_f32, ACCENT);
    style.visuals.window_corner_radius = egui::CornerRadius::same(6);
    style.spacing.window_margin = egui::Margin::same(16);
    ctx.set_style(style);
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// 네이티브 버튼의 키보드·비활성 처리를 유지하며 현재 작업을 밑줄로 표시한다.
pub fn tab(ui: &mut egui::Ui, label: &str, selected: bool, enabled: bool) -> egui::Response {
    let width = ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            TEXT,
        )
        .size()
        .x
        + 16.0;
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(if selected { TEXT } else { MUTED }))
            .frame(false)
            .min_size(egui::vec2(width, 30.0)),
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

/// 작업 막대의 공통 여백과 중성 배경을 제공한다.
pub fn toolbar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .inner_margin(egui::Margin::symmetric(12, 4))
}

/// 목적을 드러내는 라벨과 동일한 높이로 주 동작을 표시한다.
pub fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(if enabled && ui.is_enabled() {
            Color32::WHITE
        } else {
            MUTED
        }))
        .fill(if enabled && ui.is_enabled() {
            PRIMARY
        } else {
            CARD
        })
        .min_size(egui::vec2(0.0, 30.0)),
    )
}

/// 제목과 보조 설명을 같은 위계로 표시하며 창별 업무 상태는 호출자가 유지한다.
pub fn section(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.label(RichText::new(title).size(18.0).strong());
    if !detail.is_empty() {
        ui.add(egui::Label::new(RichText::new(detail).small().color(MUTED)).wrap());
    }
    ui.add_space(4.0);
}

/// 색상과 문구를 함께 제공하는 고정 높이 작업 상태 배지다.
pub fn status_badge(ui: &mut egui::Ui, label: &str, error: bool) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(RADIUS)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .small()
                    .color(if error { ERROR } else { MUTED }),
            );
        });
}

/// 라벨·고정폭 수치·초기화를 정렬하고 얇은 레일을 네이티브 슬라이더로 조작한다.
pub fn adjustment(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    neutral: f32,
) -> bool {
    ui.push_id(label, |ui| {
        let before = *value;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
        ui.horizontal(|ui| {
            // 긴 한글 라벨이 숫자 칸을 밀어내지 않도록 남은 폭에서 줄인다.
            let label_width = (ui.available_width() - 102.0).max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(label_width, ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(egui::Label::new(RichText::new(label).size(13.0)).truncate())
                        .on_hover_text(label);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("↺")
                    .on_hover_text(format!("{label} 초기화: {neutral}"))
                    .clicked()
                {
                    *value = neutral;
                }
                ui.add_sized(
                    egui::vec2(62.0, ROW_HEIGHT),
                    egui::DragValue::new(value)
                        .range(range.clone())
                        .speed(0.01)
                        .fixed_decimals(2),
                )
                .on_hover_text(format!("{label} · 클릭하여 숫자 입력"));
            });
        });
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = ui.available_width();
            ui.spacing_mut().interact_size.y = 18.0;
            let visuals = &mut ui.style_mut().visuals;
            visuals.widgets.inactive.bg_fill = BORDER;
            visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, MUTED);
            visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.5_f32, TEXT);
            visuals.widgets.active.fg_stroke = egui::Stroke::new(1.5_f32, ACCENT);
            ui.add(
                egui::Slider::new(value, range)
                    .show_value(false)
                    .handle_shape(egui::style::HandleShape::Circle)
                    .trailing_fill(false),
            )
            .on_hover_text(format!("{label} · 화살표 키로 조절"));
        });
        ui.add_space(2.0);
        before != *value
    })
    .inner
}

/// 편집 값과 DB 정본을 비교하고 XMP 상태를 별개로 표시한다.
pub fn save_state(
    photo: Option<&photo_catalog::Photo>,
    spec: &photo_core::edit::EditSpec,
    selection: &photo_catalog::Selection,
) -> &'static str {
    let Some(photo) = photo else {
        return "사진을 열어 시작하세요";
    };
    if photo.spec != *spec || photo.selection != *selection {
        return "미저장 변경 · Ctrl+S로 저장";
    }
    if let Some(warning) = xmp_save_warning(&photo.sync_state) {
        return warning;
    }
    match photo.sync_state.as_str() {
        "synced" => "앱과 보정 파일에 저장됨",
        _ => "앱에 저장됨 · 보정 파일 저장 대기",
    }
}

/// 앱에 저장된 편집과 보정 파일의 문제를 구분해 두 화면에 같은 문구를 제공한다.
pub fn xmp_save_warning(state: &str) -> Option<&'static str> {
    match state {
        "failed" => Some("앱에 저장됨 · 보정 파일 저장 실패"),
        "conflict" => Some("앱에 저장됨 · 보정 파일 검토 필요"),
        _ => None,
    }
}

/// 보정 파일의 뜻과 다음 조치를 먼저 설명하고 실제 오류를 덧붙인다.
pub fn xmp_save_help(photo: &photo_catalog::Photo) -> String {
    let mut help = String::from(
        "편집 내용은 앱 안에 저장되어 있습니다.\n보정 파일(XMP)은 사진 옆에 편집 내용을 따로 기록하는 파일입니다.\n이 파일에 최신 편집을 저장하지 못했습니다. 사진 메뉴의 ‘XMP 검토’에서 내용을 확인하세요.",
    );
    if let Some(error) = photo
        .sync_error
        .as_deref()
        .filter(|error| !error.is_empty())
    {
        help.push_str("\n\n자세한 원인: ");
        help.push_str(error);
    }
    help
}

/// 파일 접근 없이 이미 확인한 출력 계획과 최근 폴더를 화면에 제공한다.
#[derive(Default)]
pub struct ExportContext<'a> {
    pub from_checks: bool,
    pub directory: Option<&'a std::path::Path>,
    pub recent: Option<&'a std::path::Path>,
    pub plan: Option<&'a Result<export::Plan, String>>,
    pub pending: bool,
}

/// 출력 대상을 먼저 보여 주고 크기 프리셋과 실제 파일명 예시로 반복 입력을 줄인다.
pub fn export_dialog(
    ctx: &egui::Context,
    photos: &[photo_catalog::Photo],
    options: &mut export::Options,
    context: ExportContext<'_>,
    exporting: bool,
) -> Action {
    let mut action = Action::None;
    egui::Window::new("사진 내보내기").id(egui::Id::new("export-dialog"))
        .default_width(430.0).resizable(false).collapsible(false).vscroll(false)
        .anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).show(ctx,|ui| {
            egui::ScrollArea::vertical().id_salt("export-options")
                .max_height((ctx.content_rect().height()-150.0).max(180.0)).show(ui,|ui| {
            ui.spacing_mut().item_spacing.y=6.0;
            section(ui, &format!("{} · {}장 내보내기", if context.from_checks {"체크 사진"} else {"현재 사진"}, photos.len()), "저장된 현재 보정 · 새 파일");
            ui.label("sRGB · 원본 EXIF/GPS 제외 · 같은 이름 덮어쓰기 안 함");
            if let Some(photo)=photos.first() {
                ui.add(egui::Label::new(photo.path.file_name().unwrap_or_default().to_string_lossy()).truncate());
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label("빠른 설정");
                for (label,format,edge,quality) in [("웹 공유",export::Format::Jpeg,1600,90),("원본 크기 JPEG",export::Format::Jpeg,0,95),("고품질 TIFF",export::Format::Tiff16,0,95)] {
                    if ui.add_enabled(!exporting && !context.pending,egui::Button::new(label)).clicked() {options.format=format;options.long_edge=edge;options.quality=quality;}
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("형식");
                ui.selectable_value(&mut options.format,export::Format::Jpeg,"JPEG · 공유용");
                ui.selectable_value(&mut options.format,export::Format::Png,"PNG · 무손실");
                ui.selectable_value(&mut options.format,export::Format::Tiff16,"TIFF · 16-bit");
            });
            if options.format==export::Format::Tiff16 { ui.label("보정 결과를 16-bit TIFF로 저장합니다.").on_hover_text("RAW 원본·카탈로그·보정 이력 백업은 포함하지 않습니다. RGB 16-bit · sRGB ICC · 무압축 약 6바이트/픽셀"); }
            if options.format==export::Format::Jpeg { ui.add(egui::Slider::new(&mut options.quality,1..=100).text("품질")); }
            export_size_ui(ui, &mut options.long_edge);
            ui.horizontal(|ui| { ui.label("접미사");ui.add(egui::TextEdit::singleline(&mut options.suffix).desired_width(240.0)); });
            if let Some(photo)=photos.first() {
                let stem=photo.path.file_stem().unwrap_or_default().to_string_lossy();
                let ext=match options.format {export::Format::Jpeg=>"jpg",export::Format::Png=>"png",export::Format::Tiff16=>"tif"};
                ui.add(egui::Label::new(format!("예: {stem}{}.{ext}",options.suffix)).truncate());
            }
            ui.separator();
            if let Some(directory) = context.directory {
                ui.add(egui::Label::new(format!("폴더: {}", directory.display())).wrap());
            } else { ui.weak("출력 폴더를 선택하세요."); }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!exporting && !context.pending,egui::Button::new("폴더 선택…")).clicked() {action=Action::ExportFolder;}
                if let Some(recent) = context.recent
                    && ui.add_enabled(!exporting && !context.pending,egui::Button::new("최근 폴더 사용")).on_hover_text(recent.display().to_string()).clicked() {action=Action::ExportRecent;}
                if ui.add_enabled(!exporting && !context.pending && context.directory.is_some(),egui::Button::new("대상 다시 확인")).clicked() {action=Action::ExportPreview;}
            });
            if context.pending { ui.label("출력 대상 확인 중…"); }
            match context.plan {
                Some(Ok(plan)) => {
                    ui.label(format!("{}개 대상 · 이름 충돌 {}개",plan.items.len(),plan.conflicts.len()));
                    egui::ScrollArea::vertical().id_salt("export-targets").max_height(88.0).show(ui,|ui| {
                        for item in &plan.items {
                            let collision = plan.conflicts.contains(&item.destination);
                            ui.colored_label(if collision {ERROR} else {MUTED},format!("{}{}",if collision {"충돌 · "} else {""},item.destination.display()));
                        }
                    });
                    if !plan.conflicts.is_empty() {ui.colored_label(ERROR,"폴더나 접미사를 바꾼 뒤 대상을 다시 확인하세요.");}
                }
                Some(Err(error)) => {ui.colored_label(ERROR,error);}
                None if context.directory.is_some() && !context.pending => {ui.weak("설정이 바뀌면 대상을 다시 확인하세요.");}
                _ => {}
            }
            ui.collapsing("출력 안내",|ui| {ui.label("sRGB · 원본 EXIF/GPS 제외\n같은 이름은 덮어쓰지 않습니다.\n논리 출력 예산 768MiB · 실제 RAW 판독 후 검사합니다. 전체 RAM/VRAM 상한은 아닙니다.\n대형 사진에서 메모리가 부족하면 긴 변을 줄여 다시 시도하세요.");});
            });
            ui.separator();
            ui.horizontal(|ui| {
                if primary(ui,"내보내기",!exporting && !context.pending && matches!(context.plan,Some(Ok(plan)) if plan.conflicts.is_empty())).clicked() {action=Action::ExportStart;}
                if ui.button("취소").clicked() {action=Action::ExportClose;}
            });
        });
    action
}

/// 내부의 0 값은 원본 크기 선택으로 표현하고 제한 모드에서만 양수 크기를 편집한다.
fn export_size_ui(ui: &mut egui::Ui, long_edge: &mut u32) {
    ui.horizontal_wrapped(|ui| {
        ui.label("크기");
        if ui
            .selectable_label(*long_edge == 0, "원본 크기 유지")
            .clicked()
        {
            *long_edge = 0;
        }
        if ui.selectable_label(*long_edge > 0, "긴 변 제한").clicked() && *long_edge == 0 {
            *long_edge = 1600;
        }
        for (edge, label) in [(1600, "1600px"), (320, "320px")] {
            ui.selectable_value(long_edge, edge, label);
        }
    });
    // 모드를 바꿔도 아래 폴더 버튼이 움직이지 않도록 같은 한 줄 높이를 사용한다.
    ui.horizontal(|ui| {
        if *long_edge > 0 {
            ui.label("긴 변");
            ui.add(
                egui::DragValue::new(long_edge)
                    .range(1..=65535)
                    .suffix(" px"),
            );
            ui.weak("작은 사진은 확대하지 않음");
        } else {
            ui.weak("자르기·회전이 반영된 최대 크기로 저장");
        }
    });
}

#[cfg(test)]
mod size_mode_tests {
    /// 모드 전환은 양수 제한과 내부 원본 값으로 정확히 이어지며 다른 출력 설정은 보존한다.
    #[test]
    fn size_mode_pointer_roundtrip_preserves_output_settings() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            super::install(&ctx);
            ctx.set_pixels_per_point(scale);
            let mut options = crate::export::Options::default();
            let original = options.clone();
            for (label, expected) in [("긴 변 제한", 1600), ("320px", 320), ("원본 크기 유지", 0)]
            {
                let mut pos = None;
                for step in 0..5 {
                    let events = if step < 3 {
                        vec![]
                    } else {
                        let pos = pos.unwrap();
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed: step == 3,
                                modifiers: Default::default(),
                            },
                        ]
                    };
                    let output = ctx.run(
                        egui::RawInput {
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| super::export_size_ui(ui, &mut options.long_edge));
                        },
                    );
                    if step == 2 {
                        pos = output.shapes.iter().find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                Some(t.pos + t.galley.size() * 0.5)
                            }
                            _ => None,
                        });
                    }
                }
                assert_eq!(options.long_edge, expected);
                assert!(crate::export::valid_options(&options));
                assert_eq!(options.format, original.format);
                assert_eq!(options.quality, original.quality);
                assert_eq!(options.suffix, original.suffix);
            }
            assert_eq!(options, original);
        }
    }
}

/// 글꼴에 없는 되돌리기 기호 대신 선으로 아이콘을 그리고 접근성 라벨을 제공한다.
pub fn history_button(ui: &mut egui::Ui, redo: bool) -> egui::Response {
    let label = if redo {
        "다시 실행"
    } else {
        "되돌리기"
    };
    let response = ui.add(egui::Button::new("").min_size(egui::vec2(30.0, 28.0)));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let rect = response.rect.shrink(7.0);
    let point = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + if redo { 1.0 - x } else { x } * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let stroke = egui::Stroke::new(
        1.5_f32,
        if ui.is_enabled() {
            TEXT
        } else {
            Color32::from_gray(96)
        },
    );
    ui.painter().add(egui::Shape::line(
        vec![
            point(0.55, 0.95),
            point(0.85, 0.8),
            point(0.95, 0.5),
            point(0.75, 0.2),
            point(0.15, 0.2),
        ],
        stroke,
    ));
    ui.painter().add(egui::Shape::line(
        vec![point(0.4, 0.0), point(0.1, 0.2), point(0.4, 0.45)],
        stroke,
    ));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 긴 한글 보정명과 극값도 최소 패널 폭·세 배율에서 숫자/초기화 영역을 침범하지 않는다.
    #[test]
    fn adjustment_long_labels_fit_without_moving_numeric_controls() {
        for ppp in [1.0, 1.5, 2.0] {
            for width in [256.0, 296.0, 396.0] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                install(&ctx);
                let mut value = -1.0;
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width + 16.0, 240.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.set_width(width);
                                adjustment(
                                    ui,
                                    "색온도 · 차갑게 / 따뜻하게",
                                    &mut value,
                                    -1.0..=1.0,
                                    0.0,
                                );
                            });
                        },
                    );
                    // DPI 변경 후 egui가 재배치한 최종 프레임에서 실제 창 폭을 검사한다.
                    if pass < 2 {
                        continue;
                    }
                    let number = label_position(&output, "-1.00");
                    let reset = label_position(&output, "↺");
                    assert!(number.x < reset.x && (number.y - reset.y).abs() < 2.0);
                    assert!(reset.x <= width + 8.0, "{width}: {reset:?}");
                    for shape in &output.shapes {
                        if let egui::epaint::Shape::Text(text) = &shape.shape
                            && text.galley.text().starts_with("색온도")
                        {
                            assert!(text.pos.x + text.galley.size().x < number.x - 20.0);
                        }
                    }
                }
                assert_eq!(value, -1.0);
            }
        }
    }

    /// 비활성 작업 탭은 포인터를 무시하고 활성 탭은 Tab·Space로 전환할 수 있다.
    #[test]
    fn workspace_tabs_keep_disabled_and_keyboard_behavior() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut disabled = egui::Rect::NOTHING;
        let mut active = egui::Id::NULL;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    disabled = tab(ui, "잠긴 현상", true, false).rect;
                    active = tab(ui, "라이브러리", false, true).id;
                });
            });
        }
        for pressed in [true, false] {
            let _ = ctx.run(pointer(disabled.center(), pressed), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!tab(ui, "잠긴 현상", true, false).clicked());
                    tab(ui, "라이브러리", false, true);
                });
            });
        }
        let mut clicked = false;
        for (key, pressed) in [
            (egui::Key::Tab, true),
            (egui::Key::Tab, false),
            (egui::Key::Space, true),
            (egui::Key::Space, false),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        tab(ui, "잠긴 현상", true, false);
                        clicked |= tab(ui, "라이브러리", false, true).clicked();
                    });
                },
            );
            assert!(ctx.memory(|m| m.has_focus(active)));
        }
        assert!(clicked);
    }

    /// 비활성 주 행동은 클릭을 무시하고 Tab 포커스는 사용 가능한 행동에 도달한다.
    #[test]
    fn primary_disabled_and_keyboard_focus_preserve_action_boundary() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut disabled_rect = egui::Rect::NOTHING;
        let mut enabled_id = egui::Id::NULL;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    disabled_rect = primary(ui, "대상 없음", false).rect;
                    enabled_id = primary(ui, "계속", true).id;
                });
            });
        }
        for pressed in [true, false] {
            let _ = ctx.run(pointer(disabled_rect.center(), pressed), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!primary(ui, "대상 없음", false).clicked());
                    primary(ui, "계속", true);
                });
            });
        }
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    primary(ui, "대상 없음", false);
                    primary(ui, "계속", true);
                });
            },
        );
        assert!(ctx.memory(|m| m.has_focus(enabled_id)));
    }

    /// 긴 숫자로 바뀌어도 슬라이더와 다음 컨트롤의 세로 위치가 유지된다.
    #[test]
    fn adjustment_value_changes_keep_control_geometry() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut positions = Vec::new();
        for mut value in [0.0, -5.0, 5.0] {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(260.0);
                    adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                    ui.label("다음 보정");
                });
            });
            positions.push(label_position(&output, "다음 보정").y);
        }
        assert!(positions.windows(2).all(|p| p[0] == p[1]));
    }

    /// 실제 egui 출력에서 지정 라벨 중심을 찾아 후속 포인터 입력에 사용한다.
    fn label_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("라벨 없음: {label}"))
    }
    /// 실제 포인터의 누름/해제를 생성한다.
    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::RawInput {
        egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        }
    }
    /// 공통 초기화 버튼은 실제 입력으로 값을 중립으로 돌리고 변경을 반환한다.
    #[test]
    fn adjustment_reset_uses_pointer_and_reports_change() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut value = 1.25;
        let mut pos = None;
        for _ in 0..2 {
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                });
            });
            pos = Some(label_position(&out, "↺"));
        }
        let mut changed = false;
        for pressed in [true, false] {
            let _ = ctx.run(pointer(pos.unwrap(), pressed), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    changed |= adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                });
            });
        }
        assert!(changed);
        assert_eq!(value, 0.0);
    }
    /// 슬라이더 옆 숫자를 클릭하고 키보드로 입력하면 같은 값과 변경 신호를 전달한다.
    #[test]
    fn adjustment_numeric_input_accepts_keyboard_and_clamps_range() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut value = 1.25;
        let mut output = None;
        for _ in 0..2 {
            output = Some(ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                });
            }));
        }
        let pos = label_position(output.as_ref().unwrap(), "1.25");
        for pressed in [true, false] {
            let _ = ctx.run(pointer(pos, pressed), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                });
            });
        }
        let mut changed = false;
        for events in [
            vec![],
            vec![egui::Event::Text("99".into())],
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        changed |= adjustment(ui, "노출", &mut value, -5.0..=5.0, 0.0);
                    });
                },
            );
        }
        assert!(changed);
        assert_eq!(value, 5.0);
    }

    /// 출력 크기 프리셋과 시작 버튼이 실제 입력으로 Options와 Action을 연결한다.
    #[test]
    fn export_presets_and_start_are_reachable_at_minimum_window() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut options = export::Options::default();
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photos: Vec<_> = (0..2)
            .map(|i| {
                let path = dir.path().join(format!("긴 한글 사진 이름 {i}.raw"));
                std::fs::write(&path, b"raw").unwrap();
                catalog.register(&path, &Default::default()).unwrap()
            })
            .collect();
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    export_dialog(ctx, &photos, &mut options, ExportContext::default(), false);
                },
            ));
        }
        let tiff = label_position(output.as_ref().unwrap(), "TIFF · 16-bit");
        for pressed in [true, false] {
            let _ = ctx.run(pointer(tiff, pressed), |ctx| {
                export_dialog(ctx, &photos, &mut options, ExportContext::default(), false);
            });
        }
        assert_eq!(options.format, export::Format::Tiff16);
        for _ in 0..3 {
            output = Some(ctx.run(pointer(egui::pos2(0.0, 0.0), false), |ctx| {
                export_dialog(ctx, &photos, &mut options, ExportContext::default(), false);
            }));
        }
        let pos = label_position(output.as_ref().unwrap(), "1600px");
        for pressed in [true, false] {
            let _ = ctx.run(pointer(pos, pressed), |ctx| {
                export_dialog(ctx, &photos, &mut options, ExportContext::default(), false);
            });
        }
        assert_eq!(options.long_edge, 1600);
        let pos = label_position(output.as_ref().unwrap(), "폴더 선택…");
        assert!(pos.y < 600.0);
        let mut action = Action::None;
        for pressed in [true, false] {
            let _ = ctx.run(pointer(pos, pressed), |ctx| {
                action = export_dialog(ctx, &photos, &mut options, ExportContext::default(), false);
            });
        }
        assert!(matches!(action, Action::ExportFolder));
    }

    /// 긴 대상 목록이 있어도 최소 창에서 고정 실행 버튼에 실제 클릭으로 도달한다.
    #[test]
    fn confirmed_export_footer_stays_visible_with_long_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photos: Vec<_> = (0..12)
            .map(|i| {
                let path = dir.path().join(format!("긴 파일명 사진 {i}.DNG"));
                std::fs::write(&path, b"raw").unwrap();
                catalog.register(&path, &Default::default()).unwrap()
            })
            .collect();
        let mut options = export::Options::default();
        let plan = Ok(export::plan(photos.clone(), dir.path(), &options).unwrap());
        let ctx = egui::Context::default();
        let mut latest = None;
        for _ in 0..3 {
            latest = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    export_dialog(
                        ctx,
                        &photos,
                        &mut options,
                        ExportContext {
                            directory: Some(dir.path()),
                            recent: Some(dir.path()),
                            plan: Some(&plan),
                            pending: false,
                            from_checks: false,
                        },
                        false,
                    );
                },
            ));
        }
        let pos = label_position(latest.as_ref().unwrap(), "내보내기");
        assert!(pos.y < 580.0 && pos.y > 0.0);
        let mut action = Action::None;
        for pressed in [true, false] {
            let _ = ctx.run(pointer(pos, pressed), |ctx| {
                action = export_dialog(
                    ctx,
                    &photos,
                    &mut options,
                    ExportContext {
                        directory: Some(dir.path()),
                        recent: Some(dir.path()),
                        plan: Some(&plan),
                        pending: false,
                        from_checks: false,
                    },
                    false,
                );
            });
        }
        assert!(matches!(action, Action::ExportStart));
    }
}

#[cfg(test)]
mod export_workflow_tests {
    use super::*;

    /// 실제 빠른 설정 입력은 출력 옵션만 바꾸고 사진/폴더/접미사와 시작 전 정책 표시를 유지한다.
    #[test]
    fn quick_export_presets_preserve_target_and_require_new_plan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.raw");
        std::fs::write(&path, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photo = catalog.register(&path, &Default::default()).unwrap();
        for ppp in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            install(&ctx);
            let mut options = export::Options {
                suffix: "_chosen".into(),
                ..Default::default()
            };
            for (label, format, edge, quality) in [
                ("웹 공유", export::Format::Jpeg, 1600, 90),
                ("원본 크기 JPEG", export::Format::Jpeg, 0, 95),
                ("고품질 TIFF", export::Format::Tiff16, 0, 95),
            ] {
                let mut output = None;
                for _ in 0..3 {
                    output = Some(frame(&ctx, &photo, &mut options, vec![]).0);
                }
                let out = output.unwrap();
                let pos = out
                    .shapes
                    .iter()
                    .find_map(|s| text_position(&s.shape, label))
                    .unwrap();
                assert!(ctx.content_rect().contains(pos));
                assert!(
                    out.shapes
                        .iter()
                        .any(|s| text_position(&s.shape, "체크 사진 · 1장 내보내기").is_some())
                );
                assert!(out.shapes.iter().any(|s| {
                    text_position(
                        &s.shape,
                        "sRGB · 원본 EXIF/GPS 제외 · 같은 이름 덮어쓰기 안 함",
                    )
                    .is_some()
                }));
                for pressed in [true, false] {
                    let (_, action) = frame(
                        &ctx,
                        &photo,
                        &mut options,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                    assert!(!matches!(action, Action::ExportStart));
                }
                assert_eq!(
                    (options.format, options.long_edge, options.quality),
                    (format, edge, quality)
                );
                assert_eq!(options.suffix, "_chosen");
            }
            assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
        }
    }

    /// 출력 창의 한 프레임을 실제 최소 크기와 체크 대상 문맥으로 실행한다.
    fn frame(
        ctx: &egui::Context,
        photo: &photo_catalog::Photo,
        options: &mut export::Options,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Action) {
        let mut action = Action::None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                action = export_dialog(
                    ctx,
                    std::slice::from_ref(photo),
                    options,
                    ExportContext {
                        from_checks: true,
                        ..Default::default()
                    },
                    false,
                );
            },
        );
        (out, action)
    }

    /// 실제 글자 위치를 찾아 포인터를 버튼에 전달한다.
    fn text_position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(v) => v.iter().find_map(|s| text_position(s, label)),
            _ => None,
        }
    }
}
