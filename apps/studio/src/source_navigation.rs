//! 원본 요청의 UI 상태. 이전 사진·편집 데이터는 App에 그대로 둔다.
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    pub path: Option<PathBuf>,
    /// 여는 사진 ID(가상 사본은 마스터와 경로가 같아 ID로 구분한다). 경로만 아는 열기는 없음.
    pub photo: Option<photo_catalog::PhotoId>,
    pub awaiting_save: bool,
    pub failure: Option<String>,
}

impl State {
    /// 요청 접수에 성공했을 때만 새 목적지와 저장 대기를 기록한다.
    pub fn begin(
        &mut self,
        path: PathBuf,
        photo: Option<photo_catalog::PhotoId>,
        awaiting_save: bool,
    ) {
        self.path = Some(path);
        self.photo = photo;
        self.awaiting_save = awaiting_save;
        self.failure = None;
    }

    /// 저장 성공 응답이 도착한 뒤 다음 선택과 취소를 허용한다.
    pub fn saved(&mut self) {
        self.awaiting_save = false;
    }

    /// 완료·취소·카탈로그 교체는 재시도 목적지를 함께 폐기한다.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// 원본 준비 오류만 재시도에 보관한다. 정본 저장 오류는 이 경로로 보내지 않는다.
    pub fn fail(&mut self, message: String) {
        self.awaiting_save = false;
        self.failure = Some(message);
    }

    /// 작은 창에서도 재시도·닫기를 긴 오류 메시지보다 먼저 배치한다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool) {
        crate::workspace_keyboard::surface(ctx, "source-error", self.failure.is_some());
        let Some(message) = &self.failure else {
            return;
        };
        let mut dismiss = false;
        crate::theme::dialog("원본 열기 확인", crate::theme::DIALOG_M)
            .default_width(crate::theme::DIALOG_S)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy && self.path.is_some(), egui::Button::new("다시 열기"))
                        .clicked()
                    {
                        ctx.data_mut(|data| data.insert_temp(egui::Id::new("source-retry"), true));
                    }
                    let close = crate::theme::button(ui, "닫기");
                    crate::workspace_keyboard::entry(&close, "source-error");
                    dismiss = close.clicked();
                });
                ui.weak("기존 사진과 보정은 유지됩니다. 원본 연결을 확인한 뒤 다시 여세요.");
                if let Some(path) = &self.path {
                    ui.add(
                        egui::Label::new(path.file_name().unwrap_or_default().to_string_lossy())
                            .truncate(),
                    )
                    .on_hover_text(path.display().to_string());
                }
                egui::ScrollArea::vertical()
                    .max_height(180.)
                    .show(ui, |ui| {
                        crate::theme::error_text(ui, message);
                    });
            });
        if dismiss {
            self.clear();
        }
    }
}

/// 파일 작업/편집 제어와 별개로 허용한 탐색 상태만 읽는다.
pub fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::new("source-navigation"))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 포인터로 최소 창의 재시도와 닫기를 누르고 긴 오류를 독립 스크롤에 제한한다.
    #[test]
    fn retry_and_dismiss_are_reachable_with_long_failure() {
        for scale in [1., 1.5, 2.] {
            for label in ["다시 열기", "닫기"] {
                let ctx = egui::Context::default();
                crate::theme::install(&ctx);
                ctx.set_pixels_per_point(scale);
                let mut state = State::default();
                state.begin(PathBuf::from("사진.ARW"), None, false);
                state.fail("연결을 확인하세요.\n".repeat(300));
                let mut position = None;
                for _ in 0..4 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800., 600.) / scale,
                            )),
                            ..Default::default()
                        },
                        |ctx| state.ui(ctx, false),
                    );
                    position = output.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.pos + text.galley.size() / 2.)
                        }
                        _ => None,
                    });
                }
                let pos = position.unwrap();
                assert!(pos.y < 600. / scale);
                for pressed in [true, false] {
                    let _ = ctx.run(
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
                        },
                        |ctx| state.ui(ctx, false),
                    );
                }
                if label == "다시 열기" {
                    assert!(
                        ctx.data(|data| data.get_temp::<bool>(egui::Id::new("source-retry")))
                            .unwrap_or(false)
                    );
                    assert!(state.path.is_some());
                } else {
                    assert!(state.path.is_none());
                    assert!(state.failure.is_none());
                }
            }
        }
    }
}
