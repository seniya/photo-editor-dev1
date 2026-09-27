//! 라이브러리 비교 보기(Lightroom Compare, C). roadmap_131 C5.
//!
//! 모달이 아니라 라이브러리 가운데 영역을 쓰는 보기다. 기준(Select)과 후보(Candidate)를
//! 나란히 두고 ←/→로 후보를, ↑로 후보를 기준으로 올린다. 프리뷰는 기존 두 슬롯 직렬 요청을 쓴다.
use super::*;

impl Grid {
    /// 비교를 연다. 선택이 두 장 이상이면 목록 순서의 앞 두 장, 아니면 커서 사진과 그다음 사진이다.
    pub(super) fn open_compare(&mut self, worker: Option<&Worker>) {
        let chosen: Vec<_> = self
            .photos
            .iter()
            .filter(|p| self.selected.contains(&p.id))
            .cloned()
            .collect();
        let pair = if chosen.len() >= 2 {
            Some((chosen[0].clone(), chosen[1].clone()))
        } else {
            let index = self
                .keyboard
                .id
                .as_ref()
                .and_then(|id| self.photos.iter().position(|p| &p.id == id))
                .unwrap_or(0);
            let next = if index + 1 < self.photos.len() {
                index + 1
            } else {
                index.saturating_sub(1)
            };
            (index != next && next < self.photos.len())
                .then(|| (self.photos[index].clone(), self.photos[next].clone()))
        };
        let Some((base, candidate)) = pair else {
            return;
        };
        self.preview = None;
        if let Some(worker) = worker {
            worker.cancel_preview();
        }
        self.comparison = Some(crate::photo_compare::Compare::new(base, candidate));
    }

    /// 비교 보기를 그린다. 격자·Esc·G로 닫으면 프리뷰 요청을 취소한다.
    pub(super) fn compare_ui(
        &mut self,
        ctx: &egui::Context,
        worker: Option<&Worker>,
        busy: bool,
    ) -> Action {
        let mut action = Action::None;
        let mut close = false;
        if let (Some(compare), Some(worker)) = (self.comparison.as_mut(), worker) {
            compare.pump(worker);
        }
        let photos = std::mem::take(&mut self.photos);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::CANVAS)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                if let Some(compare) = self.comparison.as_mut() {
                    let (closed, next) = compare.ui(ui, &photos, worker, busy);
                    close = closed;
                    action = next;
                }
            });
        self.photos = photos;
        if !ctx.wants_keyboard_input()
            && crate::workspace_keyboard::pressed(ctx, egui::Key::G, egui::Modifiers::NONE)
        {
            close = true;
        }
        if close {
            self.comparison = None;
            if let Some(worker) = worker {
                worker.cancel_preview();
            }
        } else if let Some(compare) = &self.comparison {
            // 탐색 커서는 후보를 따라가 비교를 닫은 뒤 그 사진에서 계속한다.
            self.keyboard.id = Some(compare.ids()[1].clone());
        }
        action
    }
}
