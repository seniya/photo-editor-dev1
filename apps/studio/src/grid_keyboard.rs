//! 페이지 안의 안정 ID 커서. 사진 열기와 체크 선택은 별도 행동이다.
use crate::{Action, grid::Grid, library::PAGE_SIZE, workspace_keyboard as keys};
use egui::{Key, Modifiers};
use photo_catalog::PhotoId;

#[derive(Default)]
pub struct Cursor {
    pub id: Option<PhotoId>,
    pub reveal: bool,
    pub landing: Option<(u32, bool)>,
    anchor: Option<PhotoId>,
    range_base: Option<std::collections::HashSet<PhotoId>>,
    range_result: std::collections::HashSet<PhotoId>,
}

impl Cursor {
    /// 마우스로 가리킨 사진을 새 키보드 탐색·범위 체크의 기준점으로 삼는다.
    pub(crate) fn point_to(&mut self, id: PhotoId) {
        self.anchor = Some(id.clone());
        self.range_base = None;
        self.id = Some(id);
    }
}

impl Grid {
    /// 사진 클릭의 선택 규칙(Lightroom). 수정키 없음: 그 한 장만 선택 · Ctrl/Cmd: 추가/해제 ·
    /// Shift: 기준점부터 그 사진까지 범위. 어느 경우든 탐색 커서는 누른 사진으로 옮긴다.
    pub(crate) fn click_select(&mut self, id: &PhotoId, modifiers: Modifiers) {
        if modifiers.shift
            && let Some(anchor) = self.keyboard.anchor.clone()
            && let (Some(a), Some(b)) = (
                self.photos.iter().position(|p| p.id == anchor),
                self.photos.iter().position(|p| &p.id == id),
            )
        {
            let (lo, hi) = (a.min(b), a.max(b));
            if !modifiers.command {
                self.selected.clear();
            }
            self.selected
                .extend(self.photos[lo..=hi].iter().map(|p| p.id.clone()));
            self.keyboard.id = Some(id.clone());
            return;
        }
        if modifiers.command {
            if !self.selected.remove(id) {
                self.selected.insert(id.clone());
            }
        } else {
            self.selected = std::iter::once(id.clone()).collect();
        }
        self.keyboard.point_to(id.clone());
    }

    /// 새 페이지에서는 요청한 경계를, 같은 페이지 갱신에서는 살아 있는 ID를 보존한다.
    pub(crate) fn reconcile_cursor(&mut self) {
        if !self
            .photos
            .iter()
            .any(|p| Some(&p.id) == self.keyboard.anchor.as_ref())
        {
            self.keyboard.anchor = None;
            self.keyboard.range_base = None;
        }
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
                // Lightroom처럼 화살표는 그 한 장을 선택한다. Shift+화살표가 범위를 넓힌다.
                self.keyboard.range_base = None;
                self.keyboard.anchor = self.photos.get(next).map(|p| p.id.clone());
                self.move_cursor(next);
                self.selected = self.keyboard.anchor.iter().cloned().collect();
                return Action::None;
            }
        }
        for (key, next) in [
            (Key::ArrowLeft, index.saturating_sub(1)),
            (Key::ArrowRight, (index + 1).min(last)),
            (Key::ArrowUp, index.saturating_sub(columns)),
            (Key::ArrowDown, (index + columns).min(last)),
            (Key::Home, 0),
            (Key::End, last),
        ] {
            if keys::pressed(ctx, key, Modifiers::SHIFT) {
                self.extend_range(index, next);
                return Action::None;
            }
        }
        for (key, modifiers, mode) in [
            (Key::A, Modifiers::COMMAND, 0),
            (
                Key::A,
                Modifiers {
                    shift: true,
                    ..Modifiers::COMMAND
                },
                1,
            ),
            (Key::I, Modifiers::COMMAND, 2),
            // Lightroom 선택 해제(Select None).
            (Key::D, Modifiers::COMMAND, 1),
        ] {
            if keys::pressed(ctx, key, modifiers) {
                self.select_page(mode);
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
        let photo = &self.photos[index].clone();
        let mut selection = photo.selection.clone();
        // Lightroom처럼 Shift를 함께 누르면 판정 뒤 커서를 다음 사진으로 옮긴다(ADR-0136).
        let cull = crate::lr_keys::cull(ctx);
        let changed = cull.is_some_and(|c| crate::lr_keys::apply_cull(&mut selection, c));
        if cull.is_some_and(|c| c.advance) {
            self.keyboard.range_base = None;
            self.keyboard.anchor = self.photos.get((index + 1).min(last)).map(|p| p.id.clone());
            self.move_cursor((index + 1).min(last));
        }
        // 라이트룸처럼 B는 초점 사진을 빠른 컬렉션에 넣거나 뺀다.
        if let Some(quick) = self.sources.quick_id()
            && keys::pressed(ctx, Key::B, Modifiers::NONE)
        {
            return Action::Collection(crate::library::CollectionChange::Toggle {
                id: quick,
                photos: vec![photo.id.clone()],
            });
        }
        if changed && selection != photo.selection {
            return Action::Select(Box::new(crate::library::Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec: photo.spec,
                selection,
            }));
        }

        if keys::pressed(ctx, Key::Enter, Modifiers::NONE) {
            return Action::OpenPath(photo.path.clone());
        }
        if keys::pressed(ctx, Key::Space, Modifiers::NONE) {
            self.keyboard.anchor = Some(photo.id.clone());
            self.keyboard.range_base = None;
            if !self.selected.remove(&photo.id) {
                self.selected.insert(photo.id.clone());
            }
        }
        Action::None
    }

    /// Shift 범위는 시작 전 체크 집합에 합쳐지며 반대 방향 이동 때 이전 범위를 제거한다.
    fn extend_range(&mut self, current: usize, next: usize) {
        if self.keyboard.range_base.is_some() && self.selected != self.keyboard.range_result {
            self.keyboard.range_base = None;
            self.keyboard.anchor = self.keyboard.id.clone();
        }
        let anchor = self
            .keyboard
            .anchor
            .as_ref()
            .and_then(|id| self.photos.iter().position(|p| &p.id == id))
            .unwrap_or(current);
        self.keyboard.anchor = Some(self.photos[anchor].id.clone());
        let base = self
            .keyboard
            .range_base
            .get_or_insert_with(|| self.selected.clone());
        self.selected = base.clone();
        for photo in &self.photos[anchor.min(next)..=anchor.max(next)] {
            self.selected.insert(photo.id.clone());
        }
        self.keyboard.range_result = self.selected.clone();
        self.move_cursor(next);
    }

    /// 전체 카탈로그를 읽지 않고 현재 페이지 체크만 전체/해제/반전한다.
    fn select_page(&mut self, mode: u8) {
        self.keyboard.range_base = None;
        self.keyboard.anchor = self.keyboard.id.clone();
        for photo in &self.photos {
            match mode {
                0 => {
                    self.selected.insert(photo.id.clone());
                }
                1 => {
                    self.selected.remove(&photo.id);
                }
                _ => {
                    if !self.selected.remove(&photo.id) {
                        self.selected.insert(photo.id.clone());
                    }
                }
            }
        }
    }

    /// 키보드와 같은 범위를 사용하는 마우스 체크 도구와 현재 기준점을 보여준다.
    pub(crate) fn selection_tools(&mut self, ui: &mut egui::Ui, busy: bool) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [(0, "모두 선택"), (1, "선택 해제"), (2, "선택 반전")]
            {
                if ui
                    .add_enabled(
                        !busy && !self.query_pending && !self.photos.is_empty(),
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    self.select_page(mode);
                }
            }
            if let Some(index) = self
                .keyboard
                .anchor
                .as_ref()
                .and_then(|id| self.photos.iter().position(|p| &p.id == id))
            {
                ui.weak(format!("범위 기준 {}번째 · Shift+화살표", index + 1));
            }
        });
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
    fn actual_grid_keys_select_like_lightroom_and_reveal_end() {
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
        // Lightroom처럼 화살표는 그 한 장을 선택한다(이전 선택은 풀린다).
        assert_eq!(
            grid.selected,
            std::iter::once(grid.photos[1].id.clone()).collect()
        );
        frame(&mut grid, &ctx, Some((Key::Space, Modifiers::NONE)), false);
        assert!(
            grid.selected.is_empty(),
            "Space는 현재 사진을 선택에서 뺀다"
        );
        frame(&mut grid, &ctx, Some((Key::Space, Modifiers::NONE)), false);
        assert!(grid.selected.contains(&grid.photos[1].id));
        frame(&mut grid, &ctx, Some((Key::End, Modifiers::NONE)), false);
        assert_eq!(grid.keyboard.id, Some(grid.photos[99].id.clone()));
        assert!(!grid.keyboard.reveal);
        assert!(
            matches!(frame(&mut grid, &ctx, Some((Key::Enter, Modifiers::NONE)), false), Action::OpenPath(path) if path == grid.photos[99].path)
        );
    }

    /// 클릭은 한 장, Ctrl+클릭은 추가/해제, Shift+클릭은 기준점부터 범위(Ctrl+Shift는 기존에 더함).
    #[test]
    fn click_selection_follows_lightroom_modifiers() {
        let (_dir, mut grid) = fixture();
        let id = |grid: &Grid, i: usize| grid.photos[i].id.clone();
        grid.click_select(&id(&grid, 2), Modifiers::NONE);
        assert_eq!(grid.selected, [id(&grid, 2)].into());
        grid.click_select(&id(&grid, 5), Modifiers::COMMAND);
        assert_eq!(grid.selected, [id(&grid, 2), id(&grid, 5)].into());
        grid.click_select(&id(&grid, 2), Modifiers::COMMAND);
        assert_eq!(grid.selected, [id(&grid, 5)].into(), "Ctrl+클릭은 해제");
        grid.click_select(&id(&grid, 8), Modifiers::SHIFT);
        assert_eq!(grid.selected.len(), 7, "기준점(2)부터 8까지");
        assert!(!grid.selected.contains(&id(&grid, 1)));
        assert_eq!(grid.keyboard.id, Some(id(&grid, 8)));
        grid.click_select(&id(&grid, 20), Modifiers::NONE);
        grid.click_select(
            &id(&grid, 22),
            Modifiers {
                shift: true,
                ..Modifiers::COMMAND
            },
        );
        assert_eq!(
            grid.selected.len(),
            3,
            "Ctrl+Shift는 범위를 더한다(여기서는 새 기준점 20)"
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
    /// 범위 축소는 기존 체크를 지키고 마우스로 바꾼 체크는 다음 범위의 기준이 된다.
    #[test]
    fn shift_range_shrinks_and_preserves_independent_checks() {
        let (_dir, mut grid) = fixture();
        let ctx = egui::Context::default();
        grid.selected.insert(grid.photos[8].id.clone());
        keys::request(&ctx, "library-list");
        frame(&mut grid, &ctx, None, false);
        frame(&mut grid, &ctx, None, false);
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowRight, Modifiers::SHIFT)),
            false,
        );
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowRight, Modifiers::SHIFT)),
            false,
        );
        assert_eq!(grid.selected.len(), 4);
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowLeft, Modifiers::SHIFT)),
            false,
        );
        assert_eq!(grid.selected.len(), 3);
        assert!(!grid.selected.contains(&grid.photos[2].id));
        grid.selected.insert(grid.photos[9].id.clone());
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowRight, Modifiers::SHIFT)),
            false,
        );
        assert!(grid.selected.contains(&grid.photos[9].id));
    }

    /// 실제 Windows 수정키 형태에서도 현재 페이지 체크와 선별 스냅숏만 실행한다.
    #[test]
    fn page_selection_and_culling_use_current_id_and_windows_modifiers() {
        let (_dir, mut grid) = fixture();
        let ctx = egui::Context::default();
        keys::request(&ctx, "library-list");
        frame(&mut grid, &ctx, None, false);
        frame(&mut grid, &ctx, None, false);
        let command = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        frame(&mut grid, &ctx, Some((Key::A, command)), false);
        assert_eq!(grid.selected.len(), 100);
        frame(&mut grid, &ctx, Some((Key::I, command)), false);
        assert!(grid.selected.is_empty());
        frame(&mut grid, &ctx, Some((Key::A, command)), false);
        frame(
            &mut grid,
            &ctx,
            Some((
                Key::A,
                Modifiers {
                    shift: true,
                    ..command
                },
            )),
            false,
        );
        assert!(grid.selected.is_empty());
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowRight, Modifiers::NONE)),
            false,
        );
        let Action::Select(save) =
            frame(&mut grid, &ctx, Some((Key::Num4, Modifiers::NONE)), false)
        else {
            panic!("rating request");
        };
        assert_eq!(save.photo.id, grid.photos[1].id);
        assert_eq!(save.selection.rating, 4);
        assert_eq!(save.spec, grid.photos[1].spec);
        assert_eq!(grid.photos[1].selection.rating, 0);
        let Action::Select(save) = frame(&mut grid, &ctx, Some((Key::X, Modifiers::NONE)), false)
        else {
            panic!("flag request");
        };
        assert_eq!(save.selection.flag, -1);
        // Shift+P는 초점 사진을 판정하고 커서를 다음 사진으로 옮긴다(Lightroom 자동 다음).
        let Action::Select(save) = frame(&mut grid, &ctx, Some((Key::P, Modifiers::SHIFT)), false)
        else {
            panic!("advance request");
        };
        assert_eq!(save.photo.id, grid.photos[1].id);
        assert_eq!(save.selection.flag, 1);
        assert_eq!(grid.keyboard.id.as_ref(), Some(&grid.photos[2].id));
        frame(
            &mut grid,
            &ctx,
            Some((Key::ArrowLeft, Modifiers::NONE)),
            false,
        );
        // B는 빠른 컬렉션이 목록에 있을 때만 초점 사진의 넣기/빼기 요청을 만든다.
        assert!(matches!(
            frame(&mut grid, &ctx, Some((Key::B, Modifiers::NONE)), false),
            Action::None
        ));
        grid.sources.receive(
            Ok(photo_catalog::Sources {
                collections: vec![photo_catalog::CollectionSummary {
                    id: 9,
                    name: photo_catalog::QUICK_COLLECTION_NAME.into(),
                    photos: 0,
                    quick: true,
                }],
                ..Default::default()
            }),
            &photo_catalog::Source::All,
        );
        let focused = grid.photos[1].id.clone();
        assert!(matches!(
            frame(&mut grid, &ctx, Some((Key::B, Modifiers::NONE)), false),
            Action::Collection(crate::library::CollectionChange::Toggle { id: 9, photos })
                if photos == vec![focused]
        ));
        grid.query_pending = true;
        assert!(matches!(
            frame(&mut grid, &ctx, Some((Key::P, Modifiers::NONE)), false),
            Action::None
        ));
    }
    /// 제품 상단·검색·사진 영역에서 F6을 실제로 순환하고 숨김/대화상자 경계를 검사한다.
    #[test]
    fn f6_cycles_actual_regions_at_all_scales() {
        let (_dir, mut grid) = fixture();
        for scale in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            keys::request(&ctx, "library-search");
            for step in 0..8 {
                let key = match step {
                    2 | 6 => Some((Key::F6, Modifiers::COMMAND)),
                    4 => Some((
                        Key::F6,
                        Modifiers {
                            shift: true,
                            ..Modifiers::COMMAND
                        },
                    )),
                    _ => None,
                };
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
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        keys::start_regions(ctx);
                        crate::ui(
                            ctx,
                            &mut Default::default(),
                            &mut String::new(),
                            None,
                            "",
                            false,
                            &mut 0,
                            false,
                            false,
                            &mut Default::default(),
                            None,
                        );
                        grid.ui(ctx, None, false);
                        keys::cycle(ctx, step >= 6);
                    },
                );
                let expected = if (3..5).contains(&step) {
                    "library-list"
                } else {
                    "library-search"
                };
                if step == 3 || step == 5 || step == 7 {
                    assert_eq!(
                        ctx.memory(|m| m.focused()),
                        keys::target(&ctx, expected),
                        "step {step}, scale {scale}"
                    );
                }
            }
        }
    }
}
