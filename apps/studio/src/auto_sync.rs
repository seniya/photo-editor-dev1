//! Auto Sync(roadmap_132 G5): 켜져 있는 동안 활성 사진에서 바꾼 값을 선택한 다른 사진에
//! 바로 저장한다(Lightroom Auto Sync).
//!
//! 실수 비용이 크므로 (1) 패널 단추와 상태 줄이 켜짐을 늘 보여 주고, (2) 켠 뒤 바뀐 모든 사진을
//! 기존 "일괄 되돌리기" 한 번으로 켜기 전 값에 되돌린다. 값마다 바뀐 것만 옮긴다
//! ([`photo_core::copy_edits::sync_changes`]). 활성 사진 자체는 평소 자동 저장을 따른다.
use crate::{App, library};
use photo_catalog::PhotoId;
use photo_core::edit::EditSpec;

/// 조작이 멈춘 뒤 옮기기까지 기다리는 시간.
pub const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

/// Auto Sync 상태.
#[derive(Default)]
pub struct State {
    /// 켜짐.
    pub on: bool,
    /// 마지막으로 옮긴 기준(사진·명세). 사진이 바뀌면 새 기준으로 시작한다.
    base: Option<(PhotoId, EditSpec)>,
    /// 지금 보고 있는 명세와 처음 본 시각(조작이 멈췄는지 판단).
    seen: Option<(EditSpec, std::time::Instant)>,
    /// 작업자에 보낸 요청이 끝나지 않았다.
    pub pending: bool,
    /// 켠 뒤 바뀐 사진마다 켜기 전 값(최신 버전으로 갱신). 일괄 되돌리기에 쓴다.
    undo: Vec<library::Save>,
}

impl State {
    /// 일괄 저장 결과의 되돌리기 항목을 누적한다. 같은 사진은 처음 값을 지키고 버전만 갱신한다.
    pub fn merge_undo(&mut self, undo: Vec<library::Save>) -> Vec<library::Save> {
        for save in undo {
            match self.undo.iter_mut().find(|s| s.photo.id == save.photo.id) {
                Some(kept) => kept.photo = save.photo,
                None => self.undo.push(save),
            }
        }
        self.undo.clone()
    }

    /// 다른 일괄 작업이 되돌리기 목록을 바꾸면 누적을 버린다.
    pub fn forget_undo(&mut self) {
        self.undo.clear();
    }
}

impl App {
    /// 켜기/끄기. 켤 때 지금 값을 기준으로 잡아 이전 조작은 옮기지 않는다.
    pub(crate) fn toggle_auto_sync(&mut self) {
        let state = &mut self.auto_sync;
        state.on = !state.on;
        state.seen = None;
        state.base = self.current.as_ref().map(|p| (p.id.clone(), self.spec));
        if state.on {
            let targets = self.auto_sync_targets().len();
            if targets == 0 {
                self.info("자동 동기화를 켰습니다. 필름스트립에서 다른 사진을 함께 선택하면 바꾸는 값이 그 사진들에 바로 저장됩니다.".into());
            } else {
                self.info(format!(
                    "자동 동기화를 켰습니다. 바꾸는 값이 선택한 {targets}장에 바로 저장됩니다. 카탈로그 ▸ 마지막 일괄 적용 되돌리기로 모두 되돌립니다."
                ));
            }
        } else {
            self.info("자동 동기화를 껐습니다.".into());
        }
    }

    /// 활성 사진을 뺀 선택 사진(최대 100장).
    fn auto_sync_targets(&self) -> Vec<PhotoId> {
        let current = self.current.as_ref().map(|p| &p.id);
        self.grid
            .photos
            .iter()
            .filter(|p| self.grid.selected.contains(&p.id) && Some(&p.id) != current)
            .map(|p| p.id.clone())
            .take(100)
            .collect()
    }

    /// 매 프레임: 조작이 멈추면 기준에서 바뀐 값을 대상 사진에 저장하도록 작업자에 보낸다.
    pub(crate) fn auto_sync_tick(&mut self, now: std::time::Instant) {
        if let Some(live) = &self.live {
            // 패널 단추가 켜짐을 그리도록 알린다.
            let on = self.auto_sync.on;
            live.egui_ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("auto-sync-on"), on));
        }
        if !self.auto_sync.on || self.auto_sync.pending {
            return;
        }
        let Some(id) = self.current.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        let spec = self.spec;
        let state = &mut self.auto_sync;
        let Some((base_id, base)) = state.base.clone().filter(|(b, _)| *b == id) else {
            // 다른 사진을 열면 그 사진의 지금 값부터 기준으로 삼는다.
            state.base = Some((id, spec));
            state.seen = None;
            return;
        };
        if base == spec {
            state.seen = None;
            return;
        }
        match state.seen {
            Some((seen, since)) if seen == spec => {
                if now.duration_since(since) < SETTLE {
                    return;
                }
            }
            _ => {
                state.seen = Some((spec, now));
                return;
            }
        }
        let dragging = self
            .live
            .as_ref()
            .is_some_and(|l| l.egui_ctx.input(|i| i.pointer.any_down()));
        if dragging {
            return;
        }
        let ids = self.auto_sync_targets();
        // 대상이 없어도 기준은 옮겨 둔다. 나중에 고른 사진에 지난 조작을 몰아 넣지 않는다.
        self.auto_sync.base = Some((base_id, spec));
        self.auto_sync.seen = None;
        if ids.is_empty() {
            return;
        }
        if self.request(library::Command::AutoSync {
            ids,
            before: Box::new(base),
            after: Box::new(spec),
        }) {
            self.auto_sync.pending = true;
        }
    }

    /// 작업자 결과: 되돌리기를 누적하고 결과를 알린다.
    pub(crate) fn receive_auto_sync(
        &mut self,
        photos: usize,
        failed: Vec<String>,
        undo: Vec<library::Save>,
    ) {
        self.auto_sync.pending = false;
        self.batch_undo = self.auto_sync.merge_undo(undo);
        if let Some(first) = failed.first() {
            self.fail(format!(
                "자동 동기화: {photos}장 저장, {}장 실패 — {first}",
                failed.len()
            ));
        } else if photos > 0 {
            self.info(format!(
                "자동 동기화: {photos}장에 저장했습니다 · 일괄 되돌리기 {}장",
                self.batch_undo.len()
            ));
        }
    }
}

/// 작업자: 대상마다 최신 값을 읽어 바뀐 값만 옮기고, 실제로 달라진 사진만 저장한다.
pub(crate) fn save(
    catalog: &mut photo_catalog::Catalog,
    ids: Vec<PhotoId>,
    before: &EditSpec,
    after: &EditSpec,
) -> (Vec<photo_catalog::Photo>, Vec<String>, Vec<library::Save>) {
    let mut saves = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        match catalog.load(&id) {
            Ok(photo) => {
                let spec = photo_core::copy_edits::sync_changes(before, after, &photo.spec);
                if spec != photo.spec {
                    saves.push(library::Save {
                        journal: None,
                        operation: None,
                        selection: photo.selection.clone(),
                        photo,
                        spec,
                    });
                }
            }
            Err(error) => failed.push(error.to_string()),
        }
    }
    let (photos, save_failed, undo) = library::batch_save(catalog, saves, false);
    failed.extend(save_failed.iter().map(ToString::to_string));
    (photos, failed, undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, library::Worker};
    use photo_catalog::{Catalog, PhotoMetadata, Selection};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    /// 비동기 결과를 제한 시간 안에서 소비한다.
    fn until(app: &mut App, ready: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready(app) {
            assert!(Instant::now() < deadline, "{}", app.status);
            app.poll_worker();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 켜면 멈춘 조작의 바뀐 값만 다른 선택 사진에 저장하고, 일괄 되돌리기 한 번으로 켜기 전 값이 된다.
    #[test]
    fn auto_sync_saves_changes_and_undoes_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let mut catalog = Catalog::open(&db).unwrap();
        for i in 0..3 {
            let path = dir.path().join(format!("사진{i}.ARW"));
            std::fs::write(&path, b"source, not decoded").unwrap();
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            let mut spec = EditSpec::neutral();
            spec.set_contrast(1.0 + i as f32 * 0.1);
            catalog
                .initialize_state(&photo.id, &spec, &Selection::default(), None, None)
                .unwrap();
        }
        let mut app = App::new(None);
        app.worker = Some(Worker::start(db, Arc::new(|| {})));
        until(&mut app, |a| a.grid.photos.len() == 3);
        let ids: Vec<_> = app.grid.photos.iter().map(|p| p.id.clone()).collect();
        app.current = Some(app.grid.photos[0].clone());
        app.spec = app.grid.photos[0].spec;
        app.grid.selected = ids.iter().cloned().collect();
        let contrast = |catalog: &Catalog, i: usize| catalog.load(&ids[i]).unwrap().spec;
        let original = [contrast(&catalog, 1), contrast(&catalog, 2)];

        app.handle(Action::ToggleAutoSync);
        assert!(app.auto_sync.on);
        let start = Instant::now();
        app.spec.set_exposure_ev(0.5);
        app.auto_sync_tick(start);
        assert!(!app.auto_sync.pending, "조작이 멈추기 전에는 보내지 않는다");
        app.auto_sync_tick(start + SETTLE);
        assert!(app.auto_sync.pending);
        until(&mut app, |a| !a.auto_sync.pending);
        for i in 1..3 {
            let spec = contrast(&catalog, i);
            assert_eq!(spec.exposure_ev(), 0.5);
            assert_eq!(
                spec.contrast(),
                original[i - 1].contrast(),
                "바뀌지 않은 값은 지킨다"
            );
        }
        // 두 번째 조작도 같은 되돌리기 묶음에 쌓인다.
        app.spec.set_shadows(0.3);
        let next = start + SETTLE * 3;
        app.auto_sync_tick(next);
        app.auto_sync_tick(next + SETTLE);
        until(&mut app, |a| !a.auto_sync.pending);
        assert_eq!(contrast(&catalog, 2).shadows(), 0.3);
        assert_eq!(app.batch_undo.len(), 2);

        app.handle(Action::ToggleAutoSync);
        app.undo_batch();
        until(&mut app, |a| !a.busy);
        assert_eq!(contrast(&catalog, 1), original[0]);
        assert_eq!(contrast(&catalog, 2), original[1]);
    }
}
