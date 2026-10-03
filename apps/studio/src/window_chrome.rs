//! 운영체제 제목 표시줄을 대신하는 작업 도구 줄의 창 조작.

use egui::{Context, Id, Sense, Ui};
use winit::{dpi::PhysicalPosition, window::ResizeDirection};

const COMMAND_ID: &str = "window-chrome-command";

/// UI 프레임이 요청한 창 조작. 실제 창 조작은 winit 이벤트 루프에서 수행한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Drag,
    Minimize,
    ToggleMaximize,
    Close,
}

/// 작업 도구 줄 왼쪽의 앱 이름을 창 이동·두 번 클릭 최대화 영역으로 만든다.
pub fn title(ui: &mut Ui) {
    let response = ui.add_sized(
        [64.0, 32.0],
        egui::Label::new(
            egui::RichText::new("studio")
                .size(crate::theme::FONT_DISPLAY)
                .strong(),
        )
        .sense(Sense::click_and_drag()),
    );
    interact_drag(ui, &response);
    response.on_hover_text("끌어서 창 이동 · 두 번 클릭해서 최대화");
}

/// 작업 버튼 사이에 남은 빈 상단 영역을 창 이동 영역으로 쓴다.
pub fn drag_area(ui: &mut Ui) {
    let width = ui.available_width();
    if width > 0.0 {
        let response = ui.allocate_response(egui::vec2(width, 32.0), Sense::click_and_drag());
        interact_drag(ui, &response);
        response.on_hover_text("끌어서 창 이동 · 두 번 클릭해서 최대화");
    }
}

/// 제목과 빈 영역의 누르기·두 번 클릭을 같은 창 조작으로 보낸다.
fn interact_drag(ui: &Ui, response: &egui::Response) {
    if response.double_clicked() {
        request(ui.ctx(), Command::ToggleMaximize);
    } else if response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.primary_pressed())
    {
        request(ui.ctx(), Command::Drag);
    }
}

/// 작업 도구 줄 오른쪽에 최소화·최대화·닫기 버튼을 그린다.
pub fn controls(ui: &mut Ui, maximized: bool) {
    for (label, help, command) in [
        ("×", "창 닫기", Command::Close),
        (
            if maximized { "❐" } else { "□" },
            if maximized {
                "창 복원"
            } else {
                "창 최대화"
            },
            Command::ToggleMaximize,
        ),
        ("─", "창 최소화", Command::Minimize),
    ] {
        if ui
            .add_sized([30.0, 30.0], egui::Button::new(label).frame(false))
            .on_hover_text(help)
            .clicked()
        {
            request(ui.ctx(), command);
        }
    }
}

/// UI 프레임의 창 조작 요청을 다음 winit 처리 단계로 전달한다.
fn request(ctx: &Context, command: Command) {
    ctx.data_mut(|data| data.insert_temp(Id::new(COMMAND_ID), Some(command)));
}

/// 이번 UI 프레임의 창 조작 요청을 한 번만 가져온다.
pub fn take(ctx: &Context) -> Option<Command> {
    ctx.data_mut(|data| data.remove_temp::<Option<Command>>(Id::new(COMMAND_ID)))
        .flatten()
}

/// 테두리 없는 창의 가장자리에서 마우스 크기 변경 방향을 결정한다.
pub fn resize_direction(
    position: PhysicalPosition<f64>,
    width: u32,
    height: u32,
    scale_factor: f64,
    maximized: bool,
) -> Option<ResizeDirection> {
    if maximized
        || width == 0
        || height == 0
        || position.x < 0.0
        || position.y < 0.0
        || position.x > f64::from(width)
        || position.y > f64::from(height)
    {
        return None;
    }
    let edge = (6.0 * scale_factor).max(6.0);
    let left = position.x >= 0.0 && position.x < edge;
    let right = position.x <= f64::from(width) && position.x > f64::from(width) - edge;
    let top = position.y >= 0.0 && position.y < edge;
    let bottom = position.y <= f64::from(height) && position.y > f64::from(height) - edge;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::West),
        (_, true, _, _) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 창 가장자리와 모서리는 크기 조절되고 내부·최대화 상태는 제외한다.
    #[test]
    fn resize_hit_regions_cover_edges_and_corners() {
        for (position, expected) in [
            ((2.0, 2.0), Some(ResizeDirection::NorthWest)),
            ((798.0, 2.0), Some(ResizeDirection::NorthEast)),
            ((2.0, 598.0), Some(ResizeDirection::SouthWest)),
            ((798.0, 598.0), Some(ResizeDirection::SouthEast)),
            ((400.0, 2.0), Some(ResizeDirection::North)),
            ((400.0, 300.0), None),
        ] {
            assert_eq!(
                resize_direction(
                    PhysicalPosition::new(position.0, position.1),
                    800,
                    600,
                    1.0,
                    false
                ),
                expected
            );
        }
        assert_eq!(
            resize_direction(PhysicalPosition::new(1.0, 1.0), 800, 600, 2.0, true),
            None
        );
        assert_eq!(
            resize_direction(PhysicalPosition::new(10.0, 300.0), 800, 600, 2.0, false),
            Some(ResizeDirection::West)
        );
        assert_eq!(
            resize_direction(PhysicalPosition::new(-1.0, 1.0), 800, 600, 1.0, false),
            None
        );
    }

    /// 통합 작업 도구 줄의 세 창 버튼은 각각의 창 조작 명령을 만든다.
    #[test]
    fn window_buttons_emit_commands() {
        for (label, command) in [
            ("×", Command::Close),
            ("□", Command::ToggleMaximize),
            ("─", Command::Minimize),
        ] {
            let ctx = Context::default();
            let mut point = egui::Pos2::ZERO;
            for pass in 0..3 {
                let events = if pass == 0 {
                    Vec::new()
                } else {
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed: pass == 1,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]
                };
                let output = ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.horizontal(|ui| controls(ui, false));
                        });
                    },
                );
                if pass == 0 {
                    point = output
                        .shapes
                        .iter()
                        .find_map(|shape| match &shape.shape {
                            egui::Shape::Text(text) if text.galley.text() == label => {
                                Some(text.pos + text.galley.size() / 2.0)
                            }
                            _ => None,
                        })
                        .expect("창 버튼");
                }
            }
            assert_eq!(take(&ctx), Some(command));
            assert_eq!(take(&ctx), None);
        }
    }

    /// 앱 이름을 누르는 즉시 창 이동 명령을 요청해 운영체제의 드래그 시작 조건을 지킨다.
    #[test]
    fn title_press_emits_drag_command() {
        let ctx = Context::default();
        let point = egui::pos2(40.0, 24.0);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                title(ui);
            });
        });
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    title(ui);
                });
            },
        );
        assert_eq!(take(&ctx), Some(Command::Drag));
    }
}
