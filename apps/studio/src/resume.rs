//! UI 상태의 읽기·적용. 사진 편집 값은 항상 worker가 반환한 DB 정본에서 가져온다.
use crate::{App, library, workspace};

impl App {
    /// 종료 시 확정된 화면 상태만 저장하고 편집·클립보드·진행 중인 출력은 포함하지 않는다.
    pub(crate) fn workspace_snapshot(&self) -> workspace::State {
        let panel_open = self
            .live
            .as_ref()
            .map(|live| {
                live.egui_ctx.data(|d| {
                    d.get_temp::<bool>(egui::Id::new("develop-panel-visible"))
                        .unwrap_or(true)
                })
            })
            .unwrap_or(true);
        workspace::State {
            preset_browser: self.presets.preferences.clone(),
            user_preset_browser: self.presets.users.preferences.clone(),
            current: self.current.as_ref().map(|p| p.id.as_str().to_owned()),
            library: self.grid.shown,
            filter: self.grid.filter.clone(),
            offset: self.grid.offset,
            selected: self
                .grid
                .selected
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
            panel_open,
            layout: self
                .live
                .as_ref()
                .map(|live| crate::workspace_ui::Preferences::capture(&live.egui_ctx))
                .unwrap_or_else(|| self.layout_preferences.clone()),
            hsl_band: self.hsl_band,
            zoom: self.view.zoom,
            pan: [self.view.pan.x, self.view.pan.y],
            native: self.view.native,
            export: self.export_options.clone(),
            export_presets: self.export_presets.clone(),
            lensfun_folder: self.lensfun_folder.clone(),
            recent_directory: self.recent_directory.clone(),
            copy_groups: [
                self.copy_groups.wb,
                self.copy_groups.tone,
                self.copy_groups.hsl,
                self.copy_groups.crop,
            ],
            copy_lens: self.copy_groups.lens,
            copy_denoise: self.copy_groups.denoise,
            copy_sharpen: self.copy_groups.sharpen,
            copy_masks: self.copy_groups.masks,
            ..Default::default()
        }
    }

    /// 명시적 RAW 인자가 우선하며 실패한 설정은 실행·편집 저장을 막지 않는다.
    pub(crate) fn restore_workspace(
        &mut self,
        result: Result<Option<Box<workspace::State>>, String>,
    ) {
        if self.workspace_restore_allowed {
            self.layout_preferences = Default::default();
            if let Some(live) = &self.live {
                crate::workspace_ui::reset_layout(&live.egui_ctx);
            }
        }
        let state = match result {
            Ok(Some(state)) => *state,
            Ok(None) => return,
            Err(error) => {
                self.fail(format!("작업 공간 설정: {error} · 편집 DB는 유지됩니다."));
                return;
            }
        };
        if !self.workspace_restore_allowed {
            self.request_page(self.grid.offset, self.grid.filter.clone());
            return;
        }
        self.layout_preferences = state.layout.clone();
        self.presets.preferences = state.preset_browser.clone();
        self.presets.users.preferences = state.user_preset_browser.clone();
        self.export_options = state.export.clone();
        self.export_presets = state.export_presets.clone();
        self.lensfun_folder = state.lensfun_folder.clone();
        self.recent_directory = state.recent_directory.clone();
        [
            self.copy_groups.wb,
            self.copy_groups.tone,
            self.copy_groups.hsl,
            self.copy_groups.crop,
        ] = state.copy_groups;
        self.copy_groups.lens = state.copy_lens;
        self.copy_groups.denoise = state.copy_denoise;
        self.copy_groups.sharpen = state.copy_sharpen;
        self.copy_groups.masks = state.copy_masks;
        self.grid.restore_filter(state.filter.clone());
        self.grid.offset = state.offset;
        self.grid.selected = state
            .selected
            .iter()
            .filter_map(|id| photo_catalog::PhotoId::parse(id))
            .collect();
        self.hsl_band = state.hsl_band;
        if let Some(live) = &self.live {
            state.layout.apply(&live.egui_ctx);
            live.egui_ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("develop-panel-visible"), state.panel_open)
            });
        }
        self.request_page(state.offset, state.filter.clone());
        // CLI 파일 또는 이미 시작한 사용자 작업을 저장된 사진으로 바꾸지 않는다.
        if self.path_input.is_empty()
            && !self.busy
            && let Some(id) = state.current.clone()
            && self.request(library::Command::Resume(id))
        {
            self.busy = true;
            self.after_save = crate::AfterSave::Opening;
            self.resume_state = Some(state);
            self.info("마지막 작업 사진을 불러오는 중…".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{Catalog, PhotoMetadata};
    use std::{
        path::Path,
        sync::Arc,
        time::{Duration, Instant},
    };

    /// 실제 작업 스레드에 설정을 연결하며 창을 만들지 않는다.
    fn session(db: &Path) -> App {
        let mut app = App::new(None);
        app.workspace_enabled = true;
        app.worker = Some(library::Worker::start_session(
            db.to_path_buf(),
            Arc::new(|| {}),
        ));
        app
    }

    /// 비동기 상태가 조건에 도달할 때까지 제한 시간 안에서 응답을 소비한다.
    fn until(app: &mut App, condition: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !condition(app) {
            assert!(
                Instant::now() < deadline,
                "작업 응답 시간 초과: {}",
                app.status
            );
            app.poll_worker();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 정상 종료는 worker 해제와 설정 저장을 모두 확인한다.
    fn close(app: &mut App) {
        app.save(crate::AfterSave::Close);
        until(app, |a| a.close_ready);
    }

    /// 같은 필터의 초기 페이지가 복원할 선택을 지우지 않으며 오래된 페이지는 마지막으로 보정한다.
    #[test]
    fn selection_filter_page_and_settings_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("서울.raw");
        std::fs::write(&raw, b"source").unwrap();
        let photo = Catalog::open(&db)
            .unwrap()
            .register(&raw, &PhotoMetadata::default())
            .unwrap();
        let mut first = session(&db);
        until(&mut first, |a| a.grid.total == 1);
        first.grid.selected.insert(photo.id.clone());
        first.grid.offset = 900;
        first.export_options.long_edge = 1600;
        first.layout_preferences = crate::workspace_ui::Preferences {
            panel_width: 390.0,
            filmstrip: false,
            category: 3,
            batch_tools: true,
            ..Default::default()
        };
        first.copy_groups.crop = true;
        first.copy_groups.lens = true;
        first.copy_groups.denoise = true;
        first.copy_groups.sharpen = true;
        first.copy_groups.masks = true;
        first.presets.preferences.toggle(3);
        first.presets.preferences.applied(1, 37);
        let d = crate::user_presets::Definition::capture("반복".into(), [true; 3], &first.spec);
        first.presets.users.preferences.toggle(&d);
        first.presets.users.preferences.applied(&d, 42);
        first.recent_directory = Some(dir.path().to_path_buf());
        close(&mut first);
        let mut next = session(&db);
        until(&mut next, |a| a.grid.total == 1);
        assert_eq!(next.grid.offset, 0);
        assert!(next.grid.selected.contains(&photo.id));
        assert_eq!(next.export_options.long_edge, 1600);
        assert_eq!(next.layout_preferences, first.layout_preferences);
        assert_eq!(next.workspace_snapshot().layout, first.layout_preferences);
        assert!(next.copy_groups.crop);
        assert!(next.copy_groups.lens);
        assert!(next.copy_groups.denoise);
        assert!(next.copy_groups.sharpen);
        assert!(next.copy_groups.masks);
        assert_eq!(next.presets.preferences, first.presets.preferences);
        assert_eq!(
            next.presets.users.preferences,
            first.presets.users.preferences
        );
        assert_eq!(next.recent_directory.as_deref(), Some(dir.path()));
        assert!(
            next.export_directory.is_none(),
            "최근 폴더 사용은 명시적으로 선택해야 함"
        );
        close(&mut next);
    }

    /// 오프라인·삭제된 ID·설정 손상과 다른 카탈로그에서도 기존 편집은 그대로 남는다.
    #[test]
    fn missing_photo_corruption_and_other_catalog_preserve_edits() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("서울.raw");
        std::fs::write(&raw, b"source").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let mut spec = photo.spec;
        spec.set_exposure_ev(1.75);
        catalog
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        drop(catalog);
        std::fs::remove_file(&raw).unwrap();
        for id in [photo.id.as_str(), "00000000000000000000000000000000"] {
            let (mut store, _) = workspace::Store::open(&db);
            store
                .save(&workspace::State {
                    current: Some(id.into()),
                    library: false,
                    ..Default::default()
                })
                .unwrap();
            let mut app = session(&db);
            until(&mut app, |a| a.status_is_error && !a.busy);
            assert!(app.grid.shown && app.current.is_none());
            assert_eq!(
                Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
                spec
            );
            close(&mut app);
        }
        let settings = db.with_file_name("db.workspace.json");
        std::fs::write(&settings, b"broken").unwrap();
        let mut app = session(&db);
        until(&mut app, |a| a.grid.total == 1);
        assert!(app.status_is_error);
        close(&mut app);
        assert_eq!(std::fs::read(&settings).unwrap(), b"broken");
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            spec
        );
        let other = dir.path().join("other.sqlite");
        Catalog::open(&other).unwrap();
        let mut app = session(&other);
        // 명시적 Page 요청 뒤 종료 요청으로 시작 이벤트를 모두 소비한다.
        app.handle(crate::Action::Search(Default::default()));
        close(&mut app);
        assert!(app.current.is_none());
        assert!(app.grid.selected.is_empty());
    }

    /// 편집 충돌이 발생한 종료 요청은 UI 설정도 이전 성공 상태로 유지한다.
    #[test]
    fn failed_edit_close_does_not_publish_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("photo.raw");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let (mut store, _) = workspace::Store::open(&db);
        store.save(&workspace::State::default()).unwrap();
        let before = std::fs::read(db.with_file_name("db.workspace.json")).unwrap();
        let mut app = session(&db);
        until(&mut app, |a| a.grid.total == 1);
        app.current = Some(photo.clone());
        app.spec.set_exposure_ev(2.0);
        catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        app.save(crate::AfterSave::Close);
        until(&mut app, |a| !a.busy);
        assert!(!app.close_ready);
        assert_eq!(
            std::fs::read(db.with_file_name("db.workspace.json")).unwrap(),
            before
        );
        assert_eq!(app.spec.exposure_ev(), 2.0);
        // 충돌 회귀 확인 뒤 최신 정본으로 닫아 검사 작업 스레드를 정리한다.
        app.current = Some(catalog.load(&photo.id).unwrap());
        app.spec = photo.spec;
        close(&mut app);
    }

    /// 읽기 거부된 설정을 보존하면서 편집 DB의 정상 저장·종료는 계속 허용한다.
    #[cfg(unix)]
    #[test]
    fn unreadable_settings_do_not_block_durable_edit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("raw.DNG");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = Catalog::open(&db)
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let settings = dir.path().join("db.workspace.json");
        std::fs::write(&settings, b"owner protected settings").unwrap();
        std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut app = session(&db);
        until(&mut app, |a| a.grid.total == 1);
        assert!(app.status_is_error);
        app.current = Some(photo.clone());
        app.spec.set_exposure_ev(1.0);
        close(&mut app);
        std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            std::fs::read(settings).unwrap(),
            b"owner protected settings"
        );
        assert_eq!(
            Catalog::open(&db)
                .unwrap()
                .load(&photo.id)
                .unwrap()
                .spec
                .exposure_ev(),
            1.0
        );
    }

    /// 명시적인 RAW 인자가 있으면 저장된 사진은 자동으로 요청하지 않는다.
    #[test]
    fn explicit_raw_precedes_saved_photo_and_stale_export_plan_is_discarded() {
        let mut app = App::new(Some("explicit.ARW".into()));
        app.restore_workspace(Ok(Some(Box::new(workspace::State {
            current: Some("00000000000000000000000000000000".into()),
            ..Default::default()
        }))));
        assert!(app.resume_state.is_none());
        assert_eq!(app.path_input, "explicit.ARW");
        app.export_selection = Some(Vec::new());
        app.invalidate_export_plan();
        app.receive(library::Event::ExportPlan {
            generation: app.export_plan_generation - 1,
            result: Err("stale".into()),
        });
        assert!(app.export_plan.is_none());
    }

    /// 늦게 읽은 시작 설정이 사용자의 검색을 덮지 않으며 초기 페이지도 누락하지 않는다.
    #[test]
    fn user_search_precedes_delayed_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("서울.raw");
        std::fs::write(&raw, b"raw").unwrap();
        Catalog::open(&db)
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let (mut store, _) = workspace::Store::open(&db);
        let mut saved = workspace::State::default();
        saved.filter.text = "부산".into();
        store.save(&saved).unwrap();
        let mut app = session(&db);
        app.handle(crate::Action::Search(photo_catalog::Filter {
            text: "서울".into(),
            ..Default::default()
        }));
        until(&mut app, |a| a.grid.total == 1);
        assert_eq!(app.grid.filter.text, "서울");
        close(&mut app);
    }

    /// 실제 RAW를 복원해 GPU 표시 명세·확대/팬·사진 ID와 최신 정본을 확인한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_resumes_latest_edit_and_view() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let raw = dir.path().join("작업.DNG");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG"),
            &raw,
        )
        .unwrap();
        let photo = Catalog::open(&db)
            .unwrap()
            .register(&raw, &PhotoMetadata::default())
            .unwrap();
        let (mut store, _) = workspace::Store::open(&db);
        store
            .save(&workspace::State {
                current: Some(photo.id.as_str().into()),
                library: false,
                zoom: 2.0,
                pan: [15.0, -8.0],
                native: true,
                ..Default::default()
            })
            .unwrap();
        let mut spec = photo.spec;
        spec.set_exposure_ev(0.5);
        Catalog::open(&db)
            .unwrap()
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        let ctx = photo_gpu::GpuContext::new().unwrap();
        let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
        let mut app = session(&db);
        app.ctx = Some(ctx);
        app.pipeline = Some(pipeline);
        until(&mut app, |a| a.photo.is_some() || a.status_is_error);
        assert!(!app.status_is_error, "{}", app.status);
        assert_eq!(app.current.as_ref().unwrap().id, photo.id);
        assert_eq!(app.spec, spec);
        assert_eq!(app.view.zoom, 2.0);
        assert_eq!(app.view.pan, egui::vec2(15.0, -8.0));
        assert!(app.view.native && !app.grid.shown);
        close(&mut app);
    }

    /// 실제 RAW 가져오기부터 비연속 선택 보정·취소/충돌·출력·정상 재개까지 같은 App 경로로 검사한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn workflow_import_selected_edit_export_and_resume() {
        use crate::Action;
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("workflow.sqlite");
        let folder = dir.path().join("촬영분");
        std::fs::create_dir(&folder).unwrap();
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        let original = std::fs::read(&source).unwrap();
        for i in 0..3 {
            std::fs::write(folder.join(format!("사진 {i}.DNG")), &original).unwrap();
        }
        let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
        let mut app = session(&db);
        app.ctx = Some(gpu);
        app.pipeline = Some(pipeline);
        app.grid.importing = true;
        app.request(library::Command::Import(folder));
        until(&mut app, |a| !a.grid.importing && a.grid.photos.len() == 3);
        let photos = app.grid.photos.clone();
        app.grid.selected = [photos[0].id.clone(), photos[2].id.clone()].into();
        app.handle(Action::OpenPath(photos[0].path.clone()));
        until(&mut app, |a| !a.busy);
        assert!(!app.status_is_error, "{}", app.status);
        app.spec.set_exposure_ev(0.5);
        app.selection.rating = 4;
        let first_spec = app.spec;
        let next = app.grid.adjacent_selected_id(&photos[0].id, 1).unwrap();
        assert_eq!(next, photos[2].id);
        app.handle(Action::OpenPhoto(next));
        until(&mut app, |a| !a.busy);
        assert!(!app.status_is_error, "{}", app.status);
        assert_eq!(app.current.as_ref().unwrap().id, photos[2].id);
        app.spec.set_exposure_ev(-0.25);
        app.selection.rating = 5;
        let last_spec = app.spec;
        app.handle(Action::ExportBatch);
        until(&mut app, |a| !a.busy);
        let selected = app.export_selection.as_ref().unwrap();
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].spec, first_spec);
        assert_eq!(selected[1].spec, last_spec);
        assert!(!app.exporting);
        app.handle(Action::ExportClose);
        assert!(app.export_selection.is_none());
        assert_eq!(app.spec, last_spec);
        assert!(
            app.pending_edit().is_none(),
            "저장된 이력을 다시 미저장으로 표시하지 않는다"
        );
        app.handle(Action::ExportBatch);
        app.export_options.format = crate::export::Format::Png;
        app.export_options.long_edge = 320;
        app.recent_directory = Some(dir.path().into());
        app.handle(Action::ExportRecent);
        until(&mut app, |a| a.export_plan.is_some());
        let paths: Vec<_> = app
            .export_plan
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|i| i.destination.clone())
            .collect();
        // 확인 이후 새로 생긴 파일도 worker가 거부하며 기존 바이트를 보존한다.
        std::fs::write(&paths[0], b"existing output").unwrap();
        app.handle(Action::ExportStart);
        until(&mut app, |a| !a.exporting);
        assert_eq!(app.export_failed.len(), 1);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"existing output");
        let png = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(&paths[1]).unwrap(),
        ))
        .read_info()
        .unwrap();
        assert_eq!(png.info().width, 320);
        let successful = std::fs::read(&paths[1]).unwrap();
        app.handle(Action::ExportRetry);
        until(&mut app, |a| !a.exporting);
        assert_eq!(app.export_failed.len(), 1);
        assert_eq!(std::fs::read(&paths[1]).unwrap(), successful);
        app.handle(Action::ExportBatch);
        app.export_options.suffix = "_새출력".into();
        app.handle(Action::ExportRecent);
        until(&mut app, |a| a.export_plan.is_some());
        let plan = app.export_plan.as_ref().unwrap().as_ref().unwrap();
        assert!(plan.conflicts.is_empty());
        let clean_paths: Vec<_> = plan.items.iter().map(|i| i.destination.clone()).collect();
        app.handle(Action::ExportStart);
        until(&mut app, |a| !a.exporting);
        assert!(app.export_failed.is_empty());
        for path in clean_paths {
            let png =
                png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
                    .read_info()
                    .unwrap();
            assert_eq!(png.info().width, 320);
        }
        close(&mut app);
        let gpu = app.ctx.take().unwrap();
        let pipeline = app.pipeline.take().unwrap();
        drop(app);
        let mut resumed = session(&db);
        resumed.ctx = Some(gpu);
        resumed.pipeline = Some(pipeline);
        until(&mut resumed, |a| {
            a.photo.is_some() && a.grid.selected.len() == 2
        });
        assert_eq!(resumed.current.as_ref().unwrap().id, photos[2].id);
        assert_eq!(resumed.spec, last_spec);
        assert_eq!(resumed.selection.rating, 5);
        assert!(resumed.export_directory.is_none() && resumed.export_selection.is_none());
        assert_eq!(resumed.recent_directory.as_deref(), Some(dir.path()));
        let catalog = Catalog::open(&db).unwrap();
        assert_eq!(catalog.load(&photos[0].id).unwrap().selection.rating, 4);
        assert_eq!(catalog.load(&photos[0].id).unwrap().spec, first_spec);
        assert_eq!(catalog.load(&photos[1].id).unwrap().spec, photos[1].spec);
        assert_eq!(
            catalog.load(&photos[1].id).unwrap().selection,
            photos[1].selection
        );
        for photo in &photos {
            assert_eq!(std::fs::read(&photo.path).unwrap(), original);
        }
        close(&mut resumed);
    }

    /// 실제 화면 구성 함수와 키 입력을 실행하되 OS 창/present 지연으로 해석하지 않는다.
    #[cfg(feature = "libraw")]
    fn probe_frame(app: &mut App, ctx: &egui::Context, input: egui::RawInput) {
        let mut action = crate::Action::None;
        let _ = ctx.run(input, |ctx| {
            crate::ui(
                ctx,
                &mut app.spec,
                &mut app.path_input,
                app.photo.as_ref(),
                &app.status,
                app.status_is_error,
                &mut app.hsl_band,
                app.busy,
                !app.grid.shown,
                &mut app.selection,
                None,
            );
            crate::workflow::bar(
                ctx,
                &app.clipboard_source,
                &mut app.copy_groups,
                crate::workflow::BarContext {
                    selected: app.grid.selected.len(),
                    can_paste: app.clipboard.is_some(),
                    undo_count: app.batch_undo.len(),
                    has_result: app.batch_review.report.is_some(),
                    has_history: !app.batch_history.entries.is_empty(),
                    busy: app.busy,
                },
            );
            app.grid
                .filmstrip(ctx, None, app.busy, app.current.as_ref().map(|p| &p.id));
            app.view.ui(ctx, !app.busy);
            action = crate::shortcuts::action(ctx, app.busy, false, true);
        });
        app.handle(action);
    }

    /// 실제 RAW 두 장의 재개/저장/출력을 8회 반복하고 worker 대기·헤드리스 입력·RSS를 분리한다.
    #[cfg(feature = "libraw")]
    #[test]
    #[ignore = "로드맵 08 재개 반복 비용: release에서 명시 실행"]
    fn resume_workflow_probe() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("repeat.sqlite");
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut photos = Vec::new();
        for i in 0..2 {
            let raw = dir.path().join(format!("반복{i}.DNG"));
            std::fs::copy(&source, &raw).unwrap();
            photos.push(catalog.register(&raw, &PhotoMetadata::default()).unwrap());
        }
        drop(catalog);
        let (mut store, _) = workspace::Store::open(&db);
        store
            .save(&workspace::State {
                current: Some(photos[0].id.as_str().into()),
                library: false,
                selected: photos.iter().map(|p| p.id.as_str().into()).collect(),
                recent_directory: Some(dir.path().into()),
                ..Default::default()
            })
            .unwrap();
        let mut rss = Vec::new();
        let mut frames = Vec::new();
        for cycle in 0..8 {
            let start = Instant::now();
            let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
            let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
            let gpu_ms = start.elapsed().as_secs_f64() * 1000.0;
            let load = Instant::now();
            let (_, loaded) = workspace::Store::open(&db);
            assert!(loaded.unwrap().is_some());
            let settings_ms = load.elapsed().as_secs_f64() * 1000.0;
            let resume = Instant::now();
            let mut app = session(&db);
            app.ctx = Some(gpu);
            app.pipeline = Some(pipeline);
            until(&mut app, |a| a.photo.is_some() || a.status_is_error);
            assert!(!app.status_is_error, "{}", app.status);
            let resume_ms = resume.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(app.grid.selected.len(), 2);
            assert_eq!(app.current.as_ref().unwrap().id, photos[0].id);
            let expected = if cycle == 0 {
                0.0
            } else {
                (cycle - 1) as f32 / 8.0
            };
            assert_eq!(app.spec.exposure_ev(), expected);
            let egui = egui::Context::default();
            for _ in 0..3 {
                probe_frame(&mut app, &egui, Default::default());
            }
            let input = Instant::now();
            probe_frame(
                &mut app,
                &egui,
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::C,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers {
                            shift: true,
                            ..egui::Modifiers::COMMAND
                        },
                    }],
                    ..Default::default()
                },
            );
            let input_ms = input.elapsed().as_secs_f64() * 1000.0;
            assert!(app.clipboard.is_some());
            for _ in 0..20 {
                let frame = Instant::now();
                probe_frame(&mut app, &egui, Default::default());
                frames.push(frame.elapsed().as_secs_f64() * 1000.0);
            }
            app.spec.set_exposure_ev(cycle as f32 / 8.0);
            let export = Instant::now();
            app.handle(crate::Action::ExportBatch);
            until(&mut app, |a| a.export_selection.is_some());
            app.export_options.long_edge = 320;
            app.export_options.suffix = format!("_{cycle}");
            app.handle(crate::Action::ExportRecent);
            until(&mut app, |a| a.export_plan.is_some());
            assert!(
                app.export_plan
                    .as_ref()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .conflicts
                    .is_empty()
            );
            let destinations: Vec<_> = app
                .export_plan
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .items
                .iter()
                .map(|i| i.destination.clone())
                .collect();
            app.handle(crate::Action::ExportStart);
            until(&mut app, |a| !a.exporting);
            assert!(app.export_failed.is_empty());
            let export_ms = export.elapsed().as_secs_f64() * 1000.0;
            for path in destinations {
                let mut decoder = jpeg_decoder::Decoder::new(std::fs::File::open(path).unwrap());
                decoder.decode().unwrap();
                assert_eq!(decoder.info().unwrap().width, 320);
            }
            let stop = Instant::now();
            close(&mut app);
            let close_ms = stop.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(
                Catalog::open(&db)
                    .unwrap()
                    .load(&photos[0].id)
                    .unwrap()
                    .spec,
                app.spec
            );
            drop(app);
            let sample = crate::export_tests::current_rss_mib();
            if let Some(value) = sample {
                rss.push(value);
            }
            println!(
                "resume cycle={cycle} gpu_init_ms={gpu_ms:.3} settings_read_ms={settings_ms:.3} resume_worker_and_upload_ms={resume_ms:.3} headless_key_frame_ms={input_ms:.3} save_plan_export_ms={export_ms:.3} close_ms={close_ms:.3} rss_mib={sample:?}"
            );
        }
        frames.sort_by(f64::total_cmp);
        println!(
            "resume egui_frames={} p95_ms={:.3} rss={rss:?}",
            frames.len(),
            frames[(frames.len() * 95 / 100).min(frames.len() - 1)]
        );
        assert!(rss.iter().all(|v| *v < 1024.0));
        if rss.len() == 8 {
            assert!(rss[7] - rss[1] < 128.0);
        }
        let original = std::fs::read(source).unwrap();
        for photo in photos {
            assert_eq!(std::fs::read(photo.path).unwrap(), original);
        }
    }
}
