//! 페이지 안의 안정 ID 커서. 사진 열기와 체크 선택은 별도 행동이다.
use crate::{Action, grid::Grid, library::PAGE_SIZE, workspace_keyboard as keys};
use egui::{Key, Modifiers};
use photo_catalog::PhotoId;

#[derive(Default)]
pub struct Cursor {
    pub id: Option<PhotoId>,
    pub reveal: bool,
    pub landing: Option<(u32, bool)>,
}

impl Grid {
    /// 새 페이지에서는 요청한 경계를, 같은 페이지 갱신에서는 살아 있는 ID를 보존한다.
    pub(crate) fn reconcile_cursor(&mut self) {
        let landing = self
            .keyboard
            .landing
            .take()
            .filter(|(offset, _)| *offset == self.offset);
        if let Some((_, last)) = landing {
            self.keyboard.id = if last {
                self.photos.last()
            } else {
                self.photos.first()
            }
            .map(|p| p.id.clone());
            self.keyboard.reveal = true;
        } else if !self
            .photos
            .iter()
            .any(|p| Some(&p.id) == self.keyboard.id.as_ref())
        {
            self.keyboard.id = self.photos.first().map(|p| p.id.clone());
        }
    }

    /// 가시 목록의 현재 위치만 옮긴다. 커서 이동은 저장·사진 디코딩을 시작하지 않는다.
    fn move_cursor(&mut self, index: usize) {
        self.keyboard.id = self.photos.get(index).map(|p| p.id.clone());
        self.keyboard.reveal = true;
    }

    /// 조회 완료 전에는 이전 행을 실행하지 않고 페이지 전환은 별도 요청으로 전달한다.
    pub(crate) fn keyboard_action(
        &mut self,
        ctx: &egui::Context,
        columns: usize,
        busy: bool,
    ) -> Action {
        if busy || self.query_pending || self.photos.is_empty() {
            return Action::None;
        }
        let index = self
            .photos
            .iter()
            .position(|p| Some(&p.id) == self.keyboard.id.as_ref())
            .unwrap_or(0);
        let last = self.photos.len() - 1;
        for (key, next) in [
            (Key::ArrowLeft, index.saturating_sub(1)),
            (Key::ArrowRight, (index + 1).min(last)),
            (Key::ArrowUp, index.saturating_sub(columns)),
            (Key::ArrowDown, (index + columns).min(last)),
            (Key::Home, 0),
            (Key::End, last),
        ] {
            if keys::pressed(ctx, key, Modifiers::NONE) {
                self.move_cursor(next);
                return Action::None;
            }
        }
        for (key, offset, allowed, last) in [
            (
                Key::PageUp,
                self.offset.saturating_sub(PAGE_SIZE),
                self.offset > 0,
                true,
            ),
            (
                Key::PageDown,
                self.offset.saturating_add(PAGE_SIZE),
                u64::from(self.offset) + u64::from(PAGE_SIZE) < self.total,
                false,
            ),
        ] {
            if keys::pressed(ctx, key, Modifiers::NONE) && allowed {
                self.keyboard.landing = Some((offset, last));
                return Action::Page(offset);
            }
        }
        let photo = &self.photos[index];
        if keys::pressed(ctx, Key::Enter, Modifiers::NONE) {
            return Action::OpenPath(photo.path.clone());
        }
        if keys::pressed(ctx, Key::Space, Modifiers::NONE) && !self.selected.remove(&photo.id) {
            self.selected.insert(photo.id.clone());
        }
        Action::None
    }

    /// 포커스를 가진 목록만 키를 소비하고 현재 절대 위치를 사용자에게 표시한다.
    pub(crate) fn keyboard_control(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        columns: usize,
    ) -> Action {
        let focused =
            keys::target(ui.ctx(), "library-list").is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        let action = if focused {
            self.keyboard_action(ui.ctx(), columns, busy)
        } else {
            Action::None
        };
        let index = self
            .photos
            .iter()
            .position(|p| Some(&p.id) == self.keyboard.id.as_ref());
        let label = index
            .map(|i| {
                format!(
                    "목록 키보드 탐색 · {} / {}",
                    u64::from(self.offset) + i as u64 + 1,
                    self.total
                )
            })
            .unwrap_or_else(|| "목록 키보드 탐색 · 결과 없음".into());
        let response = ui.add_enabled(
            !busy && !self.query_pending && index.is_some(),
            egui::Button::new(label),
        );
        keys::apply(&response, "library-list");
        keys::lock_arrows(&response);
        if response.clicked() {
            response.request_focus();
            self.keyboard.reveal = true;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SQLite의 실제 안정 ID와 다른 경로를 사용해 커서/선택 혼동을 검출한다.
    fn fixture() -> (tempfile::TempDir, Grid) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("catalog.db")).unwrap();
        for index in 0..101 {
            let path = dir.path().join(format!("긴 한글 사진 {index:03}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            catalog.register(&path, &Default::default()).unwrap();
        }
        let mut grid = Grid::default();
        grid.page(0, 101, catalog.list(0, 100).unwrap());
        (dir, grid)
    }

    /// 제품 Grid UI에 실제 키 누름·뗌을 보내 포커스와 이벤트 소비를 함께 검사한다.
    fn frame(
        grid: &mut Grid,
        ctx: &egui::Context,
        key: Option<(Key, Modifiers)>,
        busy: bool,
    ) -> Action {
        let events = key
            .map(|(key, modifiers)| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut action = Action::None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 700.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                action = grid.ui(ctx, None, busy);
            },
        );
        action
    }

    /// 검색 문자열과 체크 선택을 보존하며 목록 진입·이동·열기를 분리한다.
    #[test]
    fn actual_grid_keys_keep_selection_separate_and_reveal_end() {
        let (_dir, mut grid) = fixture();
        let ctx = egui::Context::default();
        grid.selected.insert(grid.photos[7].id.clone());
        keys::request(&ctx, "library-list");
        frame(&mut grid, &ctx, None, false);
        frame(&mut grid, &ctx, None, false);
        assert!(matches!(
            frame(
                &mut grid,
                &ctx,
                Some((Key::ArrowRight, Modifiers::NONE)),
                false
            ),
            Action::None
        ));
        assert_eq!(grid.keyboard.id, Some(grid.photos[1].id.clone()));
        assert_eq!(grid.selected.len(), 1);
        frame(&mut grid, &ctx, Some((Key::Space, Modifiers::NONE)), false);
        assert!(grid.selected.contains(&grid.photos[1].id));
        frame(&mut grid, &ctx, Some((Key::End, Modifiers::NONE)), false);
        assert_eq!(grid.keyboard.id, Some(grid.photos[99].id.clone()));
        assert!(!grid.keyboard.reveal);
        assert!(
            matches!(frame(&mut grid, &ctx, Some((Key::Enter, Modifiers::NONE)), false), Action::OpenPath(path) if path == grid.photos[99].path)
        );
    }

    /// 입력칸·작업 잠금·조회 중에는 목록의 이전 행을 열거나 체크하지 않는다.
    #[test]
    fn text_and_pending_frames_do_not_execute_photo_commands() {
        let (_dir, mut grid) = fixture();
        let ctx = egui::Context::default();
        keys::request(&ctx, "library-search");
        frame(&mut grid, &ctx, None, false);
        frame(&mut grid, &ctx, Some((Key::Space, Modifiers::NONE)), false);
        assert!(grid.selected.is_empty());
        keys::request(&ctx, "library-list");
        frame(&mut grid, &ctx, None, false);
        frame(&mut grid, &ctx, None, false);
        grid.query_pending = true;
        assert!(matches!(
            frame(&mut grid, &ctx, Some((Key::Enter, Modifiers::NONE)), false),
            Action::None
        ));
        grid.query_pending = false;
        assert!(matches!(
            frame(&mut grid, &ctx, Some((Key::Enter, Modifiers::NONE)), true),
            Action::None
        ));
    }

    /// 페이지 도착과 행 삭제는 안정 ID를 보존하거나 유효 위치로 옮긴다.
    #[test]
    fn page_landings_and_deleted_cursor_are_bounded() {
        let (_dir, mut grid) = fixture();
        let last = grid.photos.last().unwrap().clone();
        grid.keyboard.landing = Some((100, false));
        grid.page(100, 101, vec![last.clone()]);
        assert_eq!(grid.keyboard.id, Some(last.id));
        grid.page(0, 0, vec![]);
        assert!(grid.keyboard.id.is_none());
        assert!(grid.selected.is_empty());
    }
}
