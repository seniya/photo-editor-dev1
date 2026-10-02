//! 화면의 미저장 상태·비동기 저장 응답·종료 동작 회귀 테스트.
use super::*;
use photo_catalog::{Catalog, PhotoMetadata, Selection};
use std::time::{Duration, Instant};

/// GPU·창 없이 실제 DB 작업 창구를 연결한다.
fn fixture() -> (tempfile::TempDir, PathBuf, App) {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("원본.raw");
    std::fs::write(&raw, b"raw fixture").unwrap();
    let db = dir.path().join("catalog.sqlite");
    let photo = Catalog::open(&db)
        .unwrap()
        .register(&raw, &PhotoMetadata::default())
        .unwrap();
    let mut app = App::new(None);
    app.current = Some(photo);
    app.worker = Some(library::Worker::start(db.clone(), Arc::new(|| {})));
    (dir, db, app)
}

/// 비동기 저장 완료 또는 실패를 제한 시간 안에 소비한다.
fn wait_for_edit(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.busy && Instant::now() < deadline {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.busy, "비동기 편집 작업 시간 초과");
}

/// 종료를 누른 순간에는 창을 유지하고 FULL 커밋 응답 후에만 종료한다.
#[test]
fn normal_close_waits_for_durable_edit() {
    let (_dir, db, mut app) = fixture();
    app.spec.set_exposure_ev(1.25);
    app.save(AfterSave::Close);
    assert!(app.busy);
    assert!(!app.close_ready);
    wait_for_edit(&mut app);
    assert!(app.close_ready);
    let photo = app.current.as_ref().unwrap();
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
        app.spec
    );
}

/// 다른 연결이 먼저 저장하면 정상 종료를 보류하고 사용자의 미저장 값을 유지한다.
#[test]
fn save_conflict_keeps_window_and_unsaved_values() {
    let (_dir, db, mut app) = fixture();
    let photo = app.current.as_ref().unwrap().clone();
    let mut newer = EditSpec::neutral();
    newer.set_exposure_ev(2.0);
    Catalog::open(&db)
        .unwrap()
        .save(&photo.id, photo.revision, &newer, &Selection::default())
        .unwrap();
    app.spec.set_exposure_ev(-1.5);
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
    assert!(!app.close_ready);
    assert!(app.status_is_error);
    assert_eq!(app.spec.exposure_ev(), -1.5);
    assert!(app.pending_edit().is_some());
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
        newer
    );
}

/// 가져오기 오류가 진행 중인 사진 전환의 잠금을 풀지 않는다.
#[test]
fn unrelated_import_error_cannot_unlock_photo_transition() {
    let mut app = App::new(None);
    app.busy = true;
    app.after_save = AfterSave::Opening;
    app.grid.importing = true;
    app.receive(library::Event::Error {
        message: "폴더 읽기 실패".into(),
        operation: library::Operation::Import,
    });
    assert!(app.busy);
    assert!(!app.grid.importing);
    assert!(app.after_save == AfterSave::Opening);
}

/// 새 사진 디코딩 전에 도착한 이전 사진 저장 응답만으로 편집 잠금을 풀지 않는다.
#[test]
fn save_before_open_keeps_transition_locked() {
    let (_dir, _db, mut app) = fixture();
    app.busy = true;
    app.after_save = AfterSave::Opening;
    let mut saved = app.current.clone().unwrap();
    saved.spec.set_exposure_ev(0.5);
    saved.revision += 1;
    app.receive(library::Event::Saved(saved));
    assert!(app.busy);
    assert_eq!(app.current.as_ref().unwrap().revision, 1);
}

/// GPU 렌더 여부와 별개로 실제 편집 값이 달라졌을 때만 저장 요청을 만든다.
#[test]
fn render_dirty_does_not_mean_unsaved_edit() {
    let (_dir, _db, mut app) = fixture();
    app.dirty = true;
    assert!(app.pending_edit().is_none());
    app.spec.set_exposure_ev(0.25);
    assert!(app.pending_edit().is_some());
    app.spec = EditSpec::neutral();
    assert!(app.pending_edit().is_none());
}

/// 미저장 선별도 종료 시 커밋하고 남은 XMP는 새 작업자가 재시작에서 완성한다.
#[test]
fn close_commits_selection_and_resumes_pending_xmp_after_restart() {
    let (_dir, db, mut app) = fixture();
    app.selection = Selection {
        rating: 5,
        flag: -1,
        label: "선별 결과".into(),
    };
    let path = app.current.as_ref().unwrap().path.with_extension("xmp");
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
    assert!(app.close_ready);
    let id = &app.current.as_ref().unwrap().id;
    let stored = Catalog::open(&db).unwrap().load(id).unwrap();
    assert_eq!(stored.sync_state, "pending");
    assert_eq!(stored.selection, app.selection);
    let restarted = library::Worker::start(db.clone(), Arc::new(|| {}));
    loop {
        if let library::Event::Synced(report) = restarted
            .events
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
        {
            assert_eq!(report.id, *id);
            assert_eq!(report.status, photo_catalog::SyncStatus::Synced);
            break;
        }
    }
    assert_eq!(
        photo_catalog::xmp::parse(&std::fs::read(path).unwrap())
            .unwrap()
            .selection,
        app.selection
    );
}

/// 실제 egui 텍스트 위치를 눌러 플래그 조작이 선별 상태에 반영되는지 확인한다.
#[test]
fn selection_controls_handle_real_pointer_input() {
    let ctx = egui::Context::default();
    let mut selection = Selection::default();
    let mut output = None;
    for _ in 0..2 {
        output = Some(ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                selection_bar(ui, &mut selection);
            });
        }));
    }
    let point = output
        .unwrap()
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == "⚑" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("채택 깃발");
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    selection_bar(ui, &mut selection);
                });
            },
        );
    }
    assert_eq!(selection.flag, 1);
}

/// 오래된 결과는 현재 보정을 바꾸지 않으며 선택 곡선은 저장/재열기와 해제를 거친다.
#[test]
fn camera_match_result_is_scoped_and_durable() {
    use photo_core::camera_look::{CameraLook, LookEstimate};
    let (_dir, db, mut app) = fixture();
    let photo = app.current.clone().unwrap();
    let look = CameraLook::new(std::array::from_fn(|i| {
        [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
    }))
    .unwrap();
    let estimate = LookEstimate {
        look,
        error_before: 30.0,
        error_after: 4.0,
        diagnostics: Default::default(),
    };
    app.spec.set_exposure_ev(0.75);
    let generation = app
        .camera_analysis
        .begin(photo.clone(), app.spec, app.selection.clone());
    app.receive(library::Event::CameraMatched {
        generation,
        id: photo.id.clone(),
        revision: photo.revision + 1,
        result: Ok(estimate),
    });
    assert!(!app.busy);
    assert!(app.spec.camera_look().is_none());
    app.receive(library::Event::CameraMatched {
        generation,
        id: photo.id.clone(),
        revision: photo.revision,
        result: Ok(estimate),
    });
    assert!(!app.busy);
    assert!(app.spec.camera_look().is_none());
    app.handle(Action::ApplyCamera);
    assert_eq!(app.spec.exposure_ev(), 0.75);
    assert_eq!(app.spec.camera_look(), Some(look));
    let applied = app.spec;
    app.handle(Action::Undo);
    assert!(app.spec.camera_look().is_none());
    app.handle(Action::Redo);
    assert_eq!(app.spec, applied);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
        app.spec
    );
    app.spec.set_camera_look(None);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let restored = Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec;
    assert!(restored.camera_look().is_none());
    assert_eq!(restored.exposure_ev(), 0.75);
}

/// 원본 확인·이동·재연결·백업·새 DB 복원은 작업 스레드에서 완료하고 이전 편집을 보존한다.
#[test]
fn worker_verification_relink_backup_and_restore_are_durable() {
    let (dir, db, mut app) = fixture();
    app.spec.set_exposure_ev(1.75);
    app.save(AfterSave::Library);
    wait_for_edit(&mut app);
    let before = app.current.clone().unwrap();
    app.handle(Action::VerifySources);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.grid.preparing && Instant::now() < deadline {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.grid.preparing);
    assert!(app.grid.preparation_error.is_none());
    let moved = dir.path().join("이동 사진.raw");
    std::fs::rename(&before.path, &moved).unwrap();
    app.request(library::Command::Relink {
        photo: before.clone(),
        candidate: moved.clone(),
    });
    app.busy = true;
    wait_for_edit(&mut app);
    assert_eq!(
        Catalog::open(&db).unwrap().load(&before.id).unwrap().path,
        std::fs::canonicalize(&moved).unwrap()
    );
    let backup = dir.path().join("backup.sqlite");
    app.request(library::Command::Backup(backup.clone()));
    app.busy = true;
    wait_for_edit(&mut app);
    assert!(backup.exists());
    let restored = dir.path().join("restored.sqlite");
    app.request(library::Command::Restore {
        source: backup,
        destination: restored.clone(),
    });
    app.busy = true;
    wait_for_edit(&mut app);
    assert!(app.current.is_none());
    assert!(app.photo.is_none());
    assert!(app.grid.shown);
    assert_eq!(
        Catalog::open(&restored)
            .unwrap()
            .load(&before.id)
            .unwrap()
            .spec,
        before.spec
    );
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
    assert!(app.close_ready);
}

/// 복원 사본의 명시적 경로는 RAW 인자와 독립적이며 알 수 없는 옵션을 파일로 열지 않는다.
#[test]
fn startup_supports_explicit_catalog_and_rejects_missing_values() {
    let args = [
        "--catalog",
        "C:\\사진 DB\\restored.sqlite",
        "D:\\사진\\a.ARW",
    ]
    .map(str::to_owned);
    let (raw, catalog) = startup_arguments(args.into_iter()).unwrap();
    assert_eq!(raw.unwrap(), PathBuf::from("D:\\사진\\a.ARW"));
    assert_eq!(
        catalog.unwrap(),
        PathBuf::from("C:\\사진 DB\\restored.sqlite")
    );
    assert!(startup_arguments(["--catalog".into()].into_iter()).is_err());
    assert!(startup_arguments(["--unknown".into()].into_iter()).is_err());
}

/// 가져오기·출력 부분 실패·취소 요청을 다른 상태 메시지가 덮어도 진단에는 보존한다.
#[test]
fn diagnostics_preserve_operation_results_and_cancel_requests() {
    let mut app = App::new(None);
    app.receive(library::Event::Progress {
        imported: 2,
        failed: 1,
        processed: 3,
        attempt: 1,
        root: std::env::temp_dir(),
        discovered: Some(3),
        canceled: false,
        elapsed_ms: 12.0,
        wal_busy: 0,
        wal_pending_frames: 0,
        done: true,
        last_error: Some("손상된 RAW".into()),
        import_id: None,
    });
    app.receive(library::Event::Export {
        completed: 2,
        total: 3,
        failed: vec![],
        finished: true,
        canceled: 1,
    });
    app.handle(Action::CancelImport);
    app.info("다음 작업".into());
    let report = app.diagnostics.report(&app.environment);
    assert!(report.contains("손상된 RAW"));
    assert!(report.contains("출력 2/3"));
    assert!(report.contains("취소 1"));
    assert!(report.contains("취소 요청"));
    assert!(report.contains("다음 작업"));
}

/// 사진 전환 중 반복된 열기 요청은 최초 요청과 저장 상태를 바꾸지 않는다.
#[test]
fn repeated_open_cannot_replace_pending_transition() {
    let mut app = App::new(None);
    app.busy = true;
    app.after_save = AfterSave::Opening;
    app.spec.set_exposure_ev(1.25);
    let status = app.status.clone();
    app.handle(Action::OpenPath(PathBuf::from("second.RAW")));
    assert_eq!(app.status, status);
    assert_eq!(app.spec.exposure_ev(), 1.25);
    assert!(app.after_save == AfterSave::Opening);
}

/// 최소 창과 큰 창의 빈 라이브러리에서 안내와 Tab 버튼 포커스가 유지된다.
#[test]
fn empty_layout_and_keyboard_focus_at_supported_sizes() {
    for size in [egui::vec2(800.0, 600.0), egui::vec2(1600.0, 1000.0)] {
        let ctx = egui::Context::default();
        let mut app = App::new(None);
        for frame in 0..3 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: if frame == 2 {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        }]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                |ctx| {
                    ui(
                        ctx,
                        &mut app.spec,
                        &mut app.path_input,
                        None,
                        &app.status,
                        false,
                        &mut app.hsl_band,
                        false,
                        false,
                        &mut app.selection,
                        None,
                    );
                    app.grid.ui(ctx, None, false);
                },
            );
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::epaint::Shape::Text(t) if t.galley.text().contains("사진으로 작업을 시작하세요"))));
        }
        assert!(
            ctx.memory(|m| m.focused().is_some()),
            "Tab focus at {size:?}"
        );
    }
}

/// 사진 이동은 기존 저장 트랜잭션을 거쳐 새 사진이 열리지 않아도 이전 변경을 보존한다.
#[test]
fn filmstrip_navigation_commits_previous_photo_before_open() {
    let (dir, db, mut app) = fixture();
    let mut catalog = Catalog::open(&db).unwrap();
    let next_path = dir.path().join("다음.raw");
    std::fs::write(&next_path, b"invalid RAW fixture").unwrap();
    let next = catalog
        .register(&next_path, &PhotoMetadata::default())
        .unwrap();
    let first = app.current.clone().unwrap();
    app.grid.photos = vec![first.clone(), next];
    app.spec.set_exposure_ev(0.75);
    app.selection.rating = 4;
    app.handle(Action::Navigate(1));
    assert!(app.busy);
    wait_for_edit(&mut app);
    let stored = catalog.load(&first.id).unwrap();
    assert_eq!(stored.spec.exposure_ev(), 0.75);
    assert_eq!(stored.selection.rating, 4);
    assert_eq!(std::fs::read(&first.path).unwrap(), b"raw fixture");
    assert_eq!(std::fs::read(next_path).unwrap(), b"invalid RAW fixture");
    assert!(
        app.status_is_error,
        "다음 RAW의 디코더 실패는 숨기지 않는다"
    );
    assert!(
        app.pending_edit().is_none(),
        "이미 저장한 첫 사진을 미저장으로 표시하지 않는다"
    );
}

/// 미저장 선별/보정이 파일 경고보다 우선하고 저장 대상과 실패 종류를 구분한다.
#[test]
fn workspace_save_badge_distinguishes_db_and_xmp() {
    let (_dir, _db, mut app) = fixture();
    let photo = app.current.as_mut().unwrap();
    assert_eq!(
        theme::save_state(None, &app.spec, &app.selection),
        "사진을 열어 시작하세요"
    );
    for (state, expected, warning) in [
        ("synced", "앱과 보정 파일에 저장됨", false),
        ("pending", "앱에 저장됨 · 보정 파일 저장 대기", false),
        ("failed", "앱에 저장됨 · 보정 파일 저장 실패", true),
        ("conflict", "앱에 저장됨 · 보정 파일 검토 필요", true),
    ] {
        photo.sync_state = state.into();
        assert_eq!(
            theme::save_state(Some(photo), &app.spec, &app.selection),
            expected
        );
        assert_eq!(theme::xmp_save_warning(state), warning.then_some(expected));
        let mut selection = app.selection.clone();
        selection.rating = 3;
        assert_eq!(
            theme::save_state(Some(photo), &app.spec, &selection),
            "변경됨 · 자동 저장 대기"
        );
        let mut spec = app.spec;
        spec.set_exposure_ev(1.0);
        assert_eq!(
            theme::save_state(Some(photo), &spec, &app.selection),
            "변경됨 · 자동 저장 대기"
        );
    }
}

/// 오류 상세가 없어도 보존 여부·파일 의미·조치를 설명하고 있으면 원문을 보존한다.
#[test]
fn workspace_xmp_save_help_explains_action_without_error() {
    let (_dir, _db, mut app) = fixture();
    let photo = app.current.as_mut().unwrap();
    for error in [None, Some(""), Some("XMP가 읽기 전용입니다.")] {
        photo.sync_error = error.map(str::to_owned);
        let help = theme::xmp_save_help(photo);
        assert!(help.contains("편집 내용은 앱 안에 저장되어 있습니다."));
        assert!(help.contains("보정 파일(XMP)은 사진 옆에"));
        assert!(help.contains("사진 메뉴의 ‘XMP 검토’"));
        if let Some(error) = error.filter(|error| !error.is_empty()) {
            assert!(help.ends_with(error));
            assert!(help.contains("자세한 원인:"));
        } else {
            assert!(!help.contains("자세한 원인:"));
        }
    }
}

/// 실제 패널 배치가 정한 캔버스를 팬 입력과 공유하고 패널 접기로 최소 창 사진 영역이 넓어진다.
#[test]
fn canvas_layout_and_panel_toggle_at_three_dpi_scales() {
    for ppp in [1.0, 1.5, 2.0] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(ppp);
        // 실제 창은 첫 프레임부터 창 크기를 알린다. 시험 컨텍스트도 배율을 바꾼 뒤 창 크기를 먼저 받게 한다
        // (패널 기본 폭이 창 폭에 맞춰 정해지므로, roadmap_133 U1).
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                ..Default::default()
            },
            |_| {},
        );
        let mut app = App::new(None);
        let mut out = workspace_layout_frame(&ctx, &mut app, vec![]);
        for _ in 0..5 {
            out = workspace_layout_frame(&ctx, &mut app, vec![]);
        }
        let canvas = view::canvas(&ctx).unwrap();
        assert!(
            canvas.width() >= 470. && canvas.width() <= 481.,
            "{canvas:?}"
        );
        assert!(
            canvas.top() >= 80. && canvas.bottom() <= 470. && canvas.height() > 250.,
            "{canvas:?}"
        );
        for label in ["보기", "보정 패널 · F8"] {
            let pos = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect(label);
            for pressed in [true, false] {
                let _ = workspace_layout_frame(
                    &ctx,
                    &mut app,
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
            }
            out = workspace_layout_frame(&ctx, &mut app, vec![]);
        }
        assert!(
            view::canvas(&ctx).unwrap().width() > 790.,
            "접힌 패널의 사진 영역"
        );
    }
}

/// 실제 앱 구성으로 최소창 메뉴 클릭 뒤 사진 영역을 측정한다.
fn workspace_layout_frame(
    ctx: &egui::Context,
    app: &mut App,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800., 600.),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            ui(
                ctx,
                &mut app.spec,
                &mut app.path_input,
                None,
                "저장됨",
                false,
                &mut app.hsl_band,
                false,
                true,
                &mut app.selection,
                None,
            );
            app.grid.filmstrip(ctx, None, false, None);
            app.view.ui(ctx, true);
        },
    )
}

/// 최소 창에서도 통합 상단 줄의 탐색·파일 작업·창 버튼이 두 작업 화면에서 잘리지 않는다.
#[test]
fn merged_header_controls_fit_minimum_window_at_three_dpi_scales() {
    for ppp in [1.0, 1.5, 2.0] {
        for developing in [false, true] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let mut app = App::new(None);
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
                        ui(
                            ctx,
                            &mut app.spec,
                            &mut app.path_input,
                            None,
                            "준비됨",
                            false,
                            &mut app.hsl_band,
                            false,
                            developing,
                            &mut app.selection,
                            None,
                        );
                    },
                ));
            }
            let output = output.unwrap();
            for label in [
                "studio",
                "라이브러리",
                "현상",
                "도움말",
                "＋ 가져오기",
                "─",
                "□",
                "×",
            ] {
                let drawn = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some((
                        shape.clip_rect,
                        egui::Rect::from_min_size(text.pos, text.galley.size()),
                    )),
                    _ => None,
                });
                assert!(
                    drawn.is_some_and(|(clip, rect)| clip.contains_rect(rect)),
                    "{ppp}x developing={developing} {label}: {drawn:?}"
                );
            }
        }
    }
}

/// 통합 상단 줄의 닫기 버튼이 사용할 종료 경로는 작업 중이면 대기하고 유휴 상태면 닫는다.
#[test]
fn window_close_request_uses_existing_save_path() {
    let mut idle = App::new(None);
    idle.request_close();
    assert!(idle.close_ready);

    let mut busy = App::new(None);
    busy.busy = true;
    busy.request_close();
    assert!(busy.close_requested);
    assert!(!busy.close_ready);
}

/// 현상 중 일괄 검토는 미저장 WB·선별을 저장하지 않고 확정 뒤 선택한 톤만 바꾼다.
#[test]
fn filmstrip_batch_preserves_unsaved_excluded_groups() {
    let (_dir, db, mut app) = fixture();
    let photo = app.current.clone().unwrap();
    app.grid.page(0, 1, vec![photo.clone()]);
    app.grid.selected.insert(photo.id.clone());
    app.grid.shown = false;
    app.spec.set_wb(0.4, -0.2);
    app.selection.rating = 5;
    let mut source = EditSpec::neutral();
    source.set_exposure_ev(1.25);
    app.clipboard = Some(source);
    app.copy_groups.wb = false;
    app.handle(Action::PasteBatch);
    wait_for_edit(&mut app);
    let before = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
    assert_eq!(before.revision, photo.revision);
    assert!(app.batch_review.review.as_ref().unwrap().includes_unsaved);
    app.handle(Action::BatchConfirm);
    wait_for_edit(&mut app);
    let stored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
    assert_eq!(stored.spec.adjustments()[..2], [0.4, -0.2]);
    assert_eq!(stored.spec.exposure_ev(), 1.25);
    assert_eq!(stored.selection.rating, 5);
    assert_eq!(app.spec, stored.spec);
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
}

/// 선택 출력의 스냅숏도 현상 화면의 마지막 미저장 보정을 포함한다.
#[test]
fn selected_export_saves_current_before_snapshot() {
    for candidate in [false, true] {
        let (_dir, _db, mut app) = fixture();
        let photo = app.current.clone().unwrap();
        app.grid.page(0, 1, vec![photo.clone()]);
        app.grid.selected.insert(photo.id);
        app.grid.shown = false;
        app.handle(Action::SnapshotCapture);
        app.spec.set_exposure_ev(0.75);
        if candidate {
            app.handle(Action::SnapshotRestoreReview);
            app.snapshot
                .select_restore_groups([true, false, false, false]);
            app.handle(Action::SnapshotPreview);
        } else {
            app.handle(Action::SnapshotToggle);
        }
        assert_ne!(app.display_spec(), app.spec);
        app.handle(Action::ExportBatch);
        wait_for_edit(&mut app);
        assert_eq!(app.export_selection.as_ref().unwrap()[0].spec, app.spec);
        assert!(app.export_from_checks);
        app.finish_save(AfterSave::Export);
        assert!(!app.export_from_checks);
        app.save(AfterSave::Close);
        wait_for_edit(&mut app);
    }
}

/// 작업 묶음은 미저장 편집을 먼저 커밋하고 그 revision과 현재 workspace를 함께 고정한다.
#[test]
fn bundle_backup_waits_for_edit_and_restores_through_worker() {
    let (dir, db, mut app) = fixture();
    app.catalog_path = Some(db.clone());
    app.workspace_enabled = true;
    app.spec.set_exposure_ev(1.5);
    app.grid.shown = false;
    app.export_options.long_edge = 2048;
    let photo_id = app.current.as_ref().unwrap().id.clone();
    let package = dir.path().join("작업.pewb");
    app.pending_bundle = Some((package.clone(), catalog_bundle::Selection::default()));
    app.save(AfterSave::BundleBackup);
    wait_for_edit(&mut app);
    assert!(package.is_file(), "편집 커밋 뒤 묶음이 공개되어야 함");
    assert!(app.pending_edit().is_none());
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&photo_id)
            .unwrap()
            .spec
            .exposure_ev(),
        1.5
    );

    let destination = dir.path().join("복원 작업");
    app.catalog_bundle.begin_inspect();
    app.busy = true;
    app.worker
        .as_ref()
        .unwrap()
        .request(library::Command::BundleRestore {
            source: package,
            destination: destination.clone(),
            selection: catalog_bundle::Selection::default(),
        })
        .unwrap();
    wait_for_edit(&mut app);
    let restored = destination.join("catalog.sqlite");
    let stored_history = Catalog::open(&db).unwrap().load(&photo_id).unwrap().history;
    assert!(stored_history.is_some());
    assert_eq!(
        Catalog::open(&restored)
            .unwrap()
            .load(&photo_id)
            .unwrap()
            .history,
        stored_history
    );
    assert_eq!(app.catalog_path.as_deref(), Some(restored.as_path()));
    assert_eq!(
        Catalog::open(&restored)
            .unwrap()
            .load(&photo_id)
            .unwrap()
            .spec
            .exposure_ev(),
        1.5
    );
    assert_eq!(
        workspace::Store::open(&restored)
            .1
            .unwrap()
            .unwrap()
            .export
            .long_edge,
        2048
    );
}

/// 세션 초기 로드와 DB 복원 이벤트 순서가 각각의 카탈로그 정의를 정확히 표시한다.
#[test]
fn user_definitions_follow_session_and_restored_catalog() {
    use crate::user_presets::{Change, Definition, Store};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("original.sqlite");
    let catalog = Catalog::open(&db).unwrap();
    let backup = dir.path().join("backup.sqlite");
    catalog.backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite");
    for (path, name) in [(&db, "original"), (&restored, "restored")] {
        let (mut store, _) = Store::open(path);
        store
            .change(Change::Add(Definition::capture(
                name.into(),
                [true; 3],
                &EditSpec::neutral(),
            )))
            .unwrap();
    }
    let mut app = App::new(None);
    app.worker = Some(library::Worker::start_session(db.clone(), Arc::new(|| {})));
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.presets.users.definitions.is_empty() && Instant::now() < deadline {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.presets.users.definitions[0].name, "original");
    app.presets
        .users
        .preferences
        .toggle(&app.presets.users.definitions[0]);
    app.presets
        .users
        .preferences
        .applied(&app.presets.users.definitions[0], 37);
    app.request(library::Command::Restore {
        source: backup,
        destination: restored,
    });
    app.busy = true;
    wait_for_edit(&mut app);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app
        .presets
        .users
        .definitions
        .iter()
        .any(|d| d.name == "restored")
        && Instant::now() < deadline
    {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.presets.users.definitions[0].name, "restored");
    assert!(app.presets.users.preferences.favorites.is_empty());
    assert!(app.presets.users.preferences.recent.is_empty());
    assert_eq!(Store::open(&db).1.unwrap().definitions[0].name, "original");
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
    assert!(app.close_ready);
}

/// 실제 worker 읽기/검토/가져오기/내보내기는 미저장 사진과 기존 DB 보정을 바꾸지 않는다.
#[test]
fn preset_transfer_worker_preserves_photo_and_review_on_failure() {
    use crate::preset_transfer::{Package, Task};
    use crate::user_presets::{Definition, Store};
    let (dir, db, mut app) = fixture();
    // 시작 시 목록 이벤트를 먼저 소비하여 실제 사용자 조작 시점과 맞춘다.
    app.request(library::Command::UserPresets(
        crate::user_presets::Change::Reload,
    ));
    app.busy = true;
    wait_for_edit(&mut app);
    app.spec.set_exposure_ev(-0.75);
    app.handle(Action::Presets);
    let before = app.spec;
    let photo_before = Catalog::open(&db)
        .unwrap()
        .load(&app.current.as_ref().unwrap().id)
        .unwrap();
    let mut source = EditSpec::neutral();
    source.set_exposure_ev(1.25);
    let package = Package::from_definitions(&[Definition::capture(
        "이동한 정의".into(),
        [true; 3],
        &source,
    )]);
    let path = dir.path().join("styles.json");
    crate::preset_transfer::write(&path, &package, || false).unwrap();
    assert!(app.request(library::Command::PresetTransfer(Task::Read(path.clone()))));
    app.busy = true;
    wait_for_edit(&mut app);
    assert!(app.presets.users.transfer.is_some());
    assert!(Store::open(&db).1.unwrap().definitions.is_empty());
    app.handle(Action::TransferUserPresets(Task::Import(package.clone())));
    wait_for_edit(&mut app);
    assert_eq!(app.presets.users.definitions.len(), 1);
    assert!(app.presets.users.transfer.is_none());
    assert_eq!(app.spec, before);
    app.presets.users.transfer = Some(crate::preset_transfer::Review::import(package.clone()));
    app.handle(Action::TransferUserPresets(Task::Import(package.clone())));
    wait_for_edit(&mut app);
    assert!(app.status_is_error);
    assert!(app.presets.users.transfer.as_ref().unwrap().error.is_some());
    assert_eq!(Store::open(&db).1.unwrap().definitions.len(), 1);
    let exported = dir.path().join("new-backup.json");
    assert!(app.request(library::Command::PresetTransfer(Task::Export(
        exported.clone(),
        package
    ))));
    app.busy = true;
    wait_for_edit(&mut app);
    assert!(crate::preset_transfer::read(&exported).is_ok());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        std::fs::read(&exported).unwrap()
    );
    assert_eq!(app.spec, before);
    let after = Catalog::open(&db).unwrap().load(&photo_before.id).unwrap();
    assert_eq!(after.spec, photo_before.spec);
    assert_eq!(after.revision, photo_before.revision);
    app.handle(Action::PresetCancel);
    assert!(app.presets.users.transfer.is_none());
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
}

/// GPU 준비 중 저장은 최신 편집값을 사용하고 이전 사진/세대 결과는 현재 사진을 덮지 않는다.
#[test]
fn async_preview_save_switch_and_restore_keep_latest_state() {
    let Some(ctx) = GpuContext::for_tests() else {
        return;
    };
    let (_dir, db, mut app) = fixture();
    let frame = crate::detail_tests::frame(96, 64);
    let first = app.current.as_ref().unwrap().clone();
    app.preview_worker = Some(crate::preview_worker::Worker::start(ctx, Arc::new(|| {})));
    app.receive(library::Event::Opened {
        generation: 0,
        photo: first.clone(),
        frame: frame.clone(),
    });
    assert!(
        app.photo.is_none(),
        "RAW 수신에서 GPU 준비를 기다리지 않는다"
    );
    app.render_if_dirty();
    app.spec.set_exposure_ev(1.25);
    app.dirty = true;
    app.render_if_dirty();
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&first.id)
            .unwrap()
            .spec
            .exposure_ev(),
        1.25
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    // 입력이 계속 바뀌어도 진행 중 결과를 취소하지 않아 첫 사진이 실제로 공개되어야 한다.
    while app.preview_pending {
        app.dirty = true;
        app.render_if_dirty();
        app.poll_preview();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(first.spec));
    assert!(app.dirty, "중간 결과 공개 뒤에도 최신 입력을 잃지 않는다");
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(app.spec));
    let path = db.with_file_name("next.raw");
    std::fs::write(&path, b"second photo").unwrap();
    let second = Catalog::open(&db)
        .unwrap()
        .register(&path, &PhotoMetadata::default())
        .unwrap();
    app.spec.set_exposure_ev(-1.0);
    app.dirty = true;
    app.render_if_dirty();
    app.receive(library::Event::Opened {
        generation: 0,
        photo: second.clone(),
        frame: crate::detail_tests::frame(128, 96),
    });
    app.render_if_dirty();
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().path, path);
    assert_eq!(app.spec, second.spec);
    app.receive(library::Event::Restored(db));
    app.poll_preview();
    assert!(app.photo.is_none());
    assert!(app.preview_source.is_none());
    let worker = app.preview_worker.as_ref().unwrap();
    worker.stop();
    while !worker.stopped() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 작업 경과는 4Hz로 갱신하고 완료 상태에서는 이벤트를 기다린다.
#[test]
fn preview_progress_timer_stops_when_work_finishes() {
    let now = Instant::now();
    assert_eq!(
        crate::preview_wait_policy(false, now),
        winit::event_loop::ControlFlow::Wait
    );
    assert_eq!(
        crate::preview_wait_policy(true, now),
        winit::event_loop::ControlFlow::WaitUntil(now + Duration::from_millis(250))
    );
}

/// 취소 응답은 현재 세대만 수용하며 이전 미저장 보정과 사진을 버리지 않는다.
#[test]
fn cancelled_source_preserves_edit_and_ignores_stale_reply() {
    let (_dir, _db, mut app) = fixture();
    app.spec.set_exposure_ev(0.8);
    let id = app.current.as_ref().unwrap().id.clone();
    app.busy = true;
    app.after_save = AfterSave::Opening;
    let generation = app.worker.as_ref().unwrap().source_generation();
    app.receive(library::Event::OpenCancelled(generation.wrapping_add(1)));
    assert!(app.busy);
    app.receive(library::Event::OpenCancelled(generation));
    assert!(!app.busy);
    assert_eq!(app.current.as_ref().unwrap().id, id);
    assert_eq!(app.spec.exposure_ev(), 0.8);
}

/// 열기 준비 중 선행 저장이 확인됐을 때만 종료를 허용하고 미저장 값은 보존한다.
#[test]
fn close_during_source_prepare_requires_acknowledged_edit() {
    let (_dir, _db, mut app) = fixture();
    app.busy = true;
    app.after_save = AfterSave::Opening;
    app.spec.set_exposure_ev(0.9);
    app.save(AfterSave::Close);
    assert!(matches!(app.after_save, AfterSave::Opening));
    assert!(!app.close_ready);
    app.spec = app.current.as_ref().unwrap().spec;
    app.save(AfterSave::Close);
    assert!(matches!(app.after_save, AfterSave::Close));
    wait_for_edit(&mut app);
    assert!(app.close_ready);
}

/// 선행 저장 응답 전에는 새 선택을 거부하고 취소/실패가 이전 보기와 편집을 보존한다.
#[test]
fn source_navigation_waits_for_save_and_preserves_previous_view() {
    let (dir, _db, mut app) = fixture();
    app.view.zoom = 2.5;
    app.spec.set_exposure_ev(1.2);
    let first = dir.path().join("missing-first.raw");
    app.open(first.clone(), 1600);
    assert!(app.source_navigation.awaiting_save);
    assert!(!app.source_can_navigate());
    let generation = app.worker.as_ref().unwrap().source_generation();
    app.open(dir.path().join("missing-second.raw"), 1600);
    assert_eq!(app.worker.as_ref().unwrap().source_generation(), generation);
    assert_eq!(app.source_navigation.path, Some(first.clone()));
    wait_for_edit(&mut app);
    assert_eq!(app.spec.exposure_ev(), 1.2);
    assert_eq!(app.current.as_ref().unwrap().spec, app.spec);
    assert_eq!(app.view.zoom, 2.5);
    assert!(app.source_navigation.failure.is_some());
    app.open(first, 1600);
    assert!(!app.source_navigation.awaiting_save);
    assert!(app.source_can_navigate());
    let next = dir.path().join("latest.raw");
    app.handle(Action::OpenPath(next.clone()));
    assert_eq!(app.source_navigation.path, Some(next));
    assert!(app.worker.as_ref().unwrap().source_generation() > generation);
    wait_for_edit(&mut app);
    assert_eq!(app.view.zoom, 2.5);
}

/// 이전 세대의 원본 실패/진행이 최신 선택의 상태와 재시도 목적지를 덮지 않는다.
#[test]
fn stale_source_failure_and_progress_do_not_replace_latest_status() {
    let (dir, _db, mut app) = fixture();
    app.open(dir.path().join("latest.raw"), 1600);
    let generation = app.worker.as_ref().unwrap().source_generation();
    let status = app.status.clone();
    app.receive(library::Event::OpenFailed {
        generation: generation.wrapping_sub(1),
        message: "old failure".into(),
    });
    app.receive(library::Event::SourceProgress(source_worker::Progress {
        generation: generation.wrapping_sub(1),
        phase: "old",
        started: Instant::now(),
        pending: false,
    }));
    assert_eq!(app.status, status);
    assert!(app.busy);
    assert!(app.source_navigation.failure.is_none());
    app.receive(library::Event::OpenFailed {
        generation,
        message: "current failure".into(),
    });
    assert!(!app.busy);
    assert_eq!(
        app.source_navigation.failure.as_deref(),
        Some("current failure")
    );
}

/// 준비 중 목록 이동은 가능하지만 정본 편집/일괄 명령은 잠근다.
#[test]
fn source_navigation_only_unlocks_navigation_actions() {
    let (_dir, _db, mut app) = fixture();
    app.busy = true;
    app.after_save = AfterSave::Opening;
    app.grid.shown = false;
    let original = app.spec;
    app.handle(Action::Library);
    assert!(app.grid.shown);
    assert!(app.busy);
    app.handle(Action::Save);
    assert!(matches!(app.after_save, AfterSave::Opening));
    app.handle(Action::Undo);
    assert_eq!(app.spec, original);
}

/// 긴 원본 준비의 진행 갱신은 이전 오류 이력을 밀어내지 않는다.
#[test]
fn source_progress_does_not_flood_diagnostic_history() {
    let (_dir, _db, mut app) = fixture();
    app.busy = true;
    app.after_save = AfterSave::Opening;
    app.diagnostics.record("오류", "retained-before-source");
    let generation = app.worker.as_ref().unwrap().source_generation();
    for _ in 0..300 {
        app.receive(library::Event::SourceProgress(source_worker::Progress {
            generation,
            phase: "RAW 디코딩",
            started: Instant::now(),
            pending: false,
        }));
    }
    assert!(app.status.contains("RAW 디코딩"));
    assert!(
        app.diagnostics
            .report("test")
            .contains("retained-before-source")
    );
}

/// 입력 준비 수와 실제 등록 수를 분리해 미등록 chunk를 완료로 표시하지 않는다.
#[test]
fn folder_input_progress_distinguishes_pending_registration() {
    let mut app = App::new(None);
    app.receive(library::Event::Progress {
        imported: 0,
        failed: 1,
        processed: 9,
        attempt: 1,
        root: std::env::temp_dir(),
        discovered: Some(40),
        canceled: false,
        elapsed_ms: 10.0,
        wal_busy: 0,
        wal_pending_frames: 0,
        done: false,
        last_error: None,
        import_id: None,
    });
    assert!(app.grid.importing);
    assert!(app.grid.progress.contains("입력 준비·등록 중"));
    assert!(app.grid.progress.contains("등록/재확인 0장"));
    assert!(app.grid.progress.contains("등록 대기 8장"));
    assert!(app.grid.progress.contains("남음 39장"));
}

/// 과거 revision의 XMP 실패는 최신 사진의 저장 상태와 안내를 바꾸지 않는다.
#[test]
fn stale_xmp_failure_does_not_replace_current_status() {
    let (_dir, _db, mut app) = fixture();
    let photo = app.current.as_mut().unwrap();
    photo.revision = 2;
    photo.sync_state = "pending".into();
    let id = photo.id.clone();
    app.info("최신 편집 저장 완료".into());
    app.receive(library::Event::SyncFailed {
        id: id.clone(),
        revision: 1,
        message: "late".into(),
    });
    assert!(!app.status_is_error);
    assert_eq!(app.current.as_ref().unwrap().sync_state, "pending");
    app.receive(library::Event::SyncFailed {
        id,
        revision: 2,
        message: "offline".into(),
    });
    assert!(app.status_is_error);
    assert_eq!(app.current.as_ref().unwrap().sync_state, "failed");
    assert_eq!(
        app.current.as_ref().unwrap().sync_error.as_deref(),
        Some("offline")
    );
}

/// 저장 후 추가 편집 중 도착한 XMP 성공은 미저장 안내를 저장 완료로 바꾸지 않는다.
#[test]
fn xmp_completion_during_new_edit_preserves_unsaved_message() {
    let (_dir, _db, mut app) = fixture();
    app.spec.set_exposure_ev(1.5);
    app.info("새 보정 미저장".into());
    let photo = app.current.clone().unwrap();
    app.receive(library::Event::Synced(photo_catalog::SyncReport {
        id: photo.id,
        revision: photo.revision,
        path: photo.path.with_extension("xmp"),
        status: photo_catalog::SyncStatus::Synced,
        message: None,
        backup: None,
    }));
    assert!(app.pending_edit().is_some());
    assert_eq!(app.status, "새 보정 미저장");
    assert_eq!(app.current.as_ref().unwrap().sync_state, "synced");
}

/// 오래된 히스토그램 응답은 최신 대기를 해제하지 않으며 명시 재시도는 같은 키를 다시 연다.
#[test]
fn histogram_generation_and_explicit_retry_preserve_latest_pending() {
    let mut app = App::new(None);
    app.histogram_generation = 8;
    app.histogram_pending = true;
    app.receive(library::Event::Histogram {
        sample: None,
        generation: 7,
        path: "old.raw".into(),
        spec: EditSpec::neutral(),
        result: Err("late".into()),
    });
    assert!(app.histogram_pending);
    app.histogram_requested = Some(("same.raw".into(), EditSpec::neutral()));
    app.histogram_error = Some("GPU error".into());
    app.handle(Action::RetryHistogram);
    assert!(app.histogram_requested.is_none());
    assert!(app.histogram_error.is_none());
}

/// 오류와 재시도 표시가 생겨도 다음 컨트롤의 위치를 바꾸지 않는다.
#[test]
fn histogram_error_row_has_stable_height() {
    let ctx = egui::Context::default();
    let mut positions = Vec::new();
    for error in [
        None,
        Some("아주 긴 GPU 분석 오류 메시지는 한 줄로 제한하고 툴팁으로 확인합니다."),
        None,
    ] {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let plot = ui
                    .allocate_exact_size(egui::vec2(200.0, 64.0), egui::Sense::hover())
                    .0;
                histogram_status_ui(ui, error, plot);
                positions.push(ui.button("next adjustment").rect);
            });
        });
    }
    assert_eq!(positions[0], positions[1]);
    assert_eq!(positions[1], positions[2]);
}

/// 검토 창은 배경 보정을 막지 않고 숨겨진 준비도 전역 저장 잠금을 해제하지 않는다.
#[test]
fn nonmodal_xmp_preserves_foreground_lock_and_background_edit() {
    let (_dir, _db, mut app) = fixture();
    app.batch_xmp.open(Vec::new());
    app.handle(Action::Changed);
    assert!(app.dirty);
    app.batch_xmp.pending = true;
    app.handle(Action::BatchXmpClose);
    assert!(app.batch_xmp.pending);
    app.busy = true;
    app.receive(library::Event::BatchXmpInventory(Ok(batch_xmp::Review {
        page: None,
        rows: Vec::new(),
    })));
    assert!(app.busy);
    assert!(!app.batch_xmp.pending);
    app.xmp_rebuild.pending = true;
    app.receive(library::Event::XmpRebuildInventory(Err(
        "input failed".into()
    )));
    assert!(app.busy);
}

/// 미저장 값과 다른 XMP 작업이 있으면 명령을 보내지 않고 값을 보존한다.
#[test]
fn nonmodal_xmp_rejects_unsaved_apply_and_duplicate_requests() {
    let (_dir, _db, mut app) = fixture();
    app.spec.set_exposure_ev(1.25);
    app.handle(Action::BatchXmpApply(batch_xmp::Review {
        page: None,
        rows: Vec::new(),
    }));
    assert!(!app.batch_xmp.pending);
    assert!(app.status_is_error);
    assert_eq!(app.spec.exposure_ev(), 1.25);
    app.handle(Action::XmpRebuildApply(xmp_rebuild::Review {
        page: None,
        rows: Vec::new(),
    }));
    assert!(!app.xmp_rebuild.pending);
    app.batch_xmp.pending = true;
    app.handle(Action::XmpRebuildInventory(xmp_rebuild::Scope::Batch {
        after: None,
        limit: 100,
    }));
    assert!(!app.xmp_rebuild.pending);
    assert!(app.batch_xmp.pending);
}

/// 외부 선택 완료는 새 저장 기준선을 제공하되 후속 명세와 선별을 덮지 않는다.
#[test]
fn nonmodal_xmp_result_preserves_later_edit_and_selection() {
    let (_dir, _db, mut app) = fixture();
    let mut updated = app.current.clone().unwrap();
    updated.revision += 1;
    updated.spec.set_exposure_ev(2.0);
    app.spec.set_exposure_ev(-1.5);
    app.selection.rating = 5;
    app.batch_xmp.pending = true;
    app.receive(library::Event::BatchXmpApplied(Ok(batch_xmp::Outcome {
        review: batch_xmp::Review {
            page: None,
            rows: Vec::new(),
        },
        photos: vec![updated.clone()],
    })));
    assert_eq!(app.current.as_ref().unwrap().revision, updated.revision);
    assert_eq!(app.spec.exposure_ev(), -1.5);
    assert_eq!(app.selection.rating, 5);
}

/// 정합으로 공개한 편집은 undo/redo에 연결하며 이전 revision 결과는 무시한다.
#[test]
fn nonmodal_xmp_acceptance_has_undo_and_rejects_older_revision() {
    let (_dir, _db, mut app) = fixture();
    let original = app.current.clone().unwrap();
    let mut updated = original.clone();
    updated.revision += 1;
    updated.spec.set_exposure_ev(2.0);
    app.accept_xmp_photo(updated.clone());
    assert_eq!(app.history.undo(&original.id), Some(original.spec));
    assert_eq!(app.history.redo(&original.id), Some(updated.spec));
    app.accept_xmp_photo(original);
    assert_eq!(app.spec, updated.spec);
    assert_eq!(app.current.as_ref().unwrap().revision, updated.revision);
}

/// 카탈로그 복원은 두 검토 수명을 끝내고 이전 완료 결과를 화면에 공개하지 않는다.
#[test]
fn nonmodal_xmp_restore_discards_both_sessions_and_late_results() {
    let (_dir, db, mut app) = fixture();
    let photo = app.current.clone().unwrap();
    app.batch_xmp.pending = true;
    app.xmp_rebuild.open(Vec::new());
    app.receive(library::Event::Restored(db));
    assert!(!app.batch_xmp.pending);
    assert!(app.batch_xmp.summary().is_none());
    assert!(app.xmp_rebuild.summary().is_none());
    app.receive(library::Event::BatchXmpApplied(Ok(batch_xmp::Outcome {
        review: batch_xmp::Review {
            page: None,
            rows: Vec::new(),
        },
        photos: vec![photo],
    })));
    assert!(app.current.is_none());
    assert!(app.batch_xmp.summary().is_none());
}

/// 실제 writer의 비모달 인벤토리 중 별도 저장을 끝내도 검토가 저장을 덮지 않는다.
#[test]
fn nonmodal_xmp_worker_inventory_allows_durable_save() {
    let (_dir, db, mut app) = fixture();
    let id = app.current.as_ref().unwrap().id.clone();
    app.handle(Action::BatchXmpInventory(batch_xmp::Scope::Selected(vec![
        id.clone(),
    ])));
    assert!(app.batch_xmp.pending);
    assert!(!app.busy);
    app.spec.set_exposure_ev(0.75);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.batch_xmp.pending && Instant::now() < deadline {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.batch_xmp.pending);
    assert_eq!(
        Catalog::open(&db).unwrap().load(&id).unwrap().spec,
        app.spec
    );
    assert_eq!(app.spec.exposure_ev(), 0.75);
}

/// 실제 외부 정합 적용 중 만든 편집은 완료 뒤에도 남고 다음 저장으로 영속화된다.
#[test]
fn nonmodal_xmp_apply_then_later_edit_saves_against_new_revision() {
    let (_dir, db, mut app) = fixture();
    let original = app.current.clone().unwrap();
    let mut external = original.spec;
    external.set_exposure_ev(2.0);
    std::fs::write(
        original.path.with_extension("xmp"),
        photo_catalog::xmp::merge(None, &external, &Selection::default()).unwrap(),
    )
    .unwrap();
    let catalog = Catalog::open(&db).unwrap();
    let mut review = batch_xmp::inventory(
        catalog
            .xmp_review_sources(Some(std::slice::from_ref(&original.id)))
            .unwrap(),
        &|| false,
    )
    .unwrap();
    review.rows[0].choice = batch_xmp::Choice::External;
    app.handle(Action::BatchXmpApply(review));
    assert!(app.batch_xmp.pending);
    assert!(!app.busy);
    app.spec.set_exposure_ev(-1.25);
    app.selection.rating = 4;
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.batch_xmp.pending && Instant::now() < deadline {
        app.poll_worker();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.batch_xmp.pending);
    assert_eq!(catalog.load(&original.id).unwrap().spec, external);
    assert_eq!(app.spec.exposure_ev(), -1.25);
    assert_eq!(app.selection.rating, 4);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert!(!app.status_is_error);
    assert_eq!(catalog.load(&original.id).unwrap().spec, app.spec);
    assert_eq!(catalog.load(&original.id).unwrap().selection, app.selection);
}

/// 다른 사진의 완료는 현재 명세·선별·undo 이력을 바꾸지 않는다.
#[test]
fn nonmodal_xmp_other_photo_result_is_isolated() {
    let (_dir, _db, mut app) = fixture();
    let current = app.current.clone().unwrap();
    let mut other = current.clone();
    other.id = photo_catalog::PhotoId::parse("1234567890abcdef1234567890abcdef").unwrap();
    other.revision += 10;
    other.spec.set_exposure_ev(3.0);
    app.accept_xmp_photo(other);
    assert_eq!(app.spec, current.spec);
    assert_eq!(app.current.as_ref().unwrap().id, current.id);
    assert!(app.history.undo(&current.id).is_none());
}

/// 늦은 준비·적용 알림이 저장 실패 또는 전경 진행 문구를 가리지 않는다.
#[test]
fn nonmodal_xmp_notice_preserves_save_failure_and_foreground_status() {
    let (_dir, _db, mut app) = fixture();
    app.fail("저장 실패: 입력은 보존됩니다.".into());
    app.batch_xmp.pending = true;
    app.receive(library::Event::BatchXmpInventory(Ok(batch_xmp::Review {
        page: None,
        rows: Vec::new(),
    })));
    assert!(app.status_is_error);
    assert!(app.status.contains("저장 실패"));
    app.info("사진을 여는 중".into());
    app.busy = true;
    app.xmp_rebuild.pending = true;
    app.receive(library::Event::XmpRebuildApplied(Err("file error".into())));
    assert_eq!(app.status, "사진을 여는 중");
    assert!(app.busy);
    assert_eq!(app.xmp_rebuild.error.as_deref(), Some("file error"));
}

/// 공유 파일 취소 세대를 쓰는 가져오기/관리 작업은 XMP와 겹치지 않되 배경 보정은 허용한다.
#[test]
fn nonmodal_xmp_keeps_shared_file_cancellation_isolated() {
    let (_dir, _db, mut app) = fixture();
    app.batch_xmp.pending = true;
    app.handle(Action::Prepare);
    assert!(app.status_is_error);
    assert!(!app.grid.preparing);
    app.handle(Action::Changed);
    assert!(app.dirty);
    app.batch_xmp.pending = false;
    app.grid.importing = true;
    app.handle(Action::BatchXmpInventory(batch_xmp::Scope::Batch {
        after: None,
        limit: 100,
    }));
    assert!(!app.batch_xmp.pending);
    assert!(app.status.contains("가져오기"));
}

/// 일반 A/B 캡처·교체·복원은 현재 저장과 분리하고 복원만 undo/redo에 추가한다.
#[test]
fn snapshot_save_restore_undo_and_session_isolation() {
    let (_dir, db, mut app) = fixture();
    app.spec.set_exposure_ev(0.5);
    let baseline = app.spec;
    app.handle(Action::SnapshotCapture);
    app.spec.set_exposure_ev(1.75);
    let current = app.spec;
    let selection = app.selection.clone();
    app.handle(Action::SnapshotToggle);
    assert_eq!(app.display_spec(), baseline);
    assert_eq!(app.pending_edit().unwrap().spec, current);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let id = app.current.as_ref().unwrap().id.clone();
    assert_eq!(Catalog::open(&db).unwrap().load(&id).unwrap().spec, current);
    assert_eq!(app.display_spec(), baseline);
    app.handle(Action::SnapshotRestore);
    assert_eq!(app.spec, baseline);
    assert_eq!(app.selection, selection);
    app.handle(Action::Undo);
    assert_eq!(app.spec, current);
    app.handle(Action::Redo);
    assert_eq!(app.spec, baseline);
    app.handle(Action::SnapshotToggle);
    app.spec.set_exposure_ev(-1.);
    app.snapshot_edit_changed();
    assert_eq!(app.display_spec(), app.spec);
    app.spec = baseline;
    app.handle(Action::SnapshotCapture);
    app.handle(Action::SnapshotClear);
    assert!(app.snapshot.baseline(Some(&id)).is_none());
    app.handle(Action::SnapshotCapture);
    let photo = app.current.clone().unwrap();
    app.accept_opened(photo, None);
    assert!(app.snapshot.baseline(Some(&id)).is_none());
    app.handle(Action::SnapshotCapture);
    app.receive(library::Event::Restored(db));
    assert!(app.snapshot.baseline(Some(&id)).is_none());
}

/// 초안/잠금·다른 ID·오류와 비동기 저장 실패가 기준으로 현재 값을 덮지 않는다.
#[test]
fn snapshot_guards_drafts_identity_and_errors() {
    let (_dir, db, mut app) = fixture();
    let photo = app.current.clone().unwrap();
    app.handle(Action::SnapshotCapture);
    let baseline = app.spec;
    app.spec.set_exposure_ev(2.);
    let current = app.spec;
    app.presets.open(photo.id.clone(), current);
    app.handle(Action::SnapshotCapture);
    assert_eq!(app.snapshot.baseline(Some(&photo.id)), Some(baseline));
    app.handle(Action::PresetCancel);
    app.busy = true;
    app.handle(Action::SnapshotRestore);
    assert_eq!(app.spec, current);
    app.busy = false;
    app.handle(Action::SnapshotToggle);
    assert_eq!(app.display_spec(), baseline);
    let other = photo_catalog::PhotoId::parse("00000000000000000000000000000000").unwrap();
    assert_eq!(app.snapshot.visible(Some(&other), current), current);
    Catalog::open(&db)
        .unwrap()
        .save(&photo.id, photo.revision, &baseline, &photo.selection)
        .unwrap();
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert!(app.status_is_error);
    assert_eq!(app.display_spec(), current);
    assert_eq!(app.spec, current);
    assert_eq!(app.snapshot.baseline(Some(&photo.id)), Some(baseline));
}

/// A/B 연속 전환의 늦은 GPU 응답을 폐기하고 마지막 보기와 저장 명세를 확인한다.
#[test]
fn snapshot_async_latest_view_and_save() {
    let Some(gpu) = GpuContext::for_tests() else {
        return;
    };
    let (_dir, db, mut app) = fixture();
    let photo = app.current.clone().unwrap();
    app.preview_worker = Some(preview_worker::Worker::start(gpu, Arc::new(|| {})));
    app.receive(library::Event::Opened {
        generation: 0,
        photo,
        frame: detail_tests::frame(96, 64),
    });
    app.handle(Action::SnapshotCapture);
    let baseline = app.spec;
    app.spec.set_exposure_ev(1.5);
    app.handle(Action::SnapshotToggle);
    app.render_if_dirty();
    let old = app.preview_generation;
    app.handle(Action::SnapshotToggle);
    assert!(app.preview_generation > old);
    app.render_if_dirty();
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(app.spec));
    app.handle(Action::SnapshotToggle);
    app.render_if_dirty();
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(baseline));
    app.handle(Action::SnapshotRestoreReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    app.handle(Action::SnapshotPreview);
    app.render_if_dirty();
    let previous = app.preview_generation;
    app.snapshot.select_restore_groups([false; 4]);
    app.handle(Action::SnapshotRefresh);
    assert!(app.preview_generation > previous);
    app.render_if_dirty();
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    app.handle(Action::SnapshotRefresh);
    app.render_if_dirty();
    let generation = app.preview_generation;
    app.handle(Action::SnapshotRestoreApply);
    assert!(app.preview_generation > generation);
    app.render_if_dirty();
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.spec, baseline);
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(baseline));
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&app.current.as_ref().unwrap().id)
            .unwrap()
            .spec,
        app.spec
    );
}

/// 검토 열기/닫기는 표시 세대·저장값·undo를 건드리지 않으며 기존 전체 복원을 유지한다.
#[test]
fn snapshot_review_is_read_only_across_edit_restore_and_clear() {
    let (_dir, db, mut app) = fixture();
    app.handle(Action::SnapshotCapture);
    let base = app.spec;
    app.spec.set_exposure_ev(1.25);
    let current = app.spec;
    app.handle(Action::SnapshotToggle);
    let generation = app.preview_generation;
    for _ in 0..3 {
        app.handle(Action::SnapshotReview);
    }
    assert_eq!(app.preview_generation, generation);
    assert_eq!(app.display_spec(), base);
    assert_eq!(app.pending_edit().unwrap().spec, current);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let id = app.current.as_ref().unwrap().id.clone();
    assert_eq!(Catalog::open(&db).unwrap().load(&id).unwrap().spec, current);
    app.handle(Action::SnapshotRestore);
    assert_eq!(app.spec, base);
    app.handle(Action::Undo);
    assert_eq!(app.spec, current);
    app.handle(Action::SnapshotClear);
    let generation = app.preview_generation;
    app.handle(Action::SnapshotReview);
    assert_eq!(app.preview_generation, generation);
    assert!(app.snapshot.baseline(Some(&id)).is_none());
}

/// 그룹 검토는 저장/표시를 바꾸지 않고 명시 적용만 한 번의 undo와 최종 저장을 만든다.
#[test]
fn snapshot_group_restore_save_undo_and_stale_guards() {
    let (_dir, db, mut app) = fixture();
    app.handle(Action::SnapshotCapture);
    app.spec.set_exposure_ev(1.5);
    app.spec.set_wb(0.3, 0.2);
    let before = app.spec;
    let selection = app.selection.clone();
    app.handle(Action::SnapshotToggle);
    let generation = app.preview_generation;
    app.handle(Action::SnapshotRestoreReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    assert_eq!(app.preview_generation, generation);
    assert_eq!(app.pending_edit().unwrap().spec, before);
    app.handle(Action::SnapshotRestoreApply);
    let restored = app.spec;
    assert_eq!(restored.exposure_ev(), 0.);
    assert_eq!(restored.adjustments(), before.adjustments());
    assert_eq!(app.selection, selection);
    assert_eq!(app.display_spec(), restored);
    assert!(app.preview_generation > generation);
    app.handle(Action::Undo);
    assert_eq!(app.spec, before);
    app.handle(Action::Redo);
    assert_eq!(app.spec, restored);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let id = app.current.as_ref().unwrap().id.clone();
    assert_eq!(
        Catalog::open(&db).unwrap().load(&id).unwrap().spec,
        restored
    );
    for reason in 0..7 {
        app.spec = EditSpec::neutral();
        app.handle(Action::SnapshotCapture);
        app.spec = restored;
        app.handle(Action::SnapshotRestoreReview);
        app.snapshot.select_restore_groups([true; 4]);
        match reason {
            0 => {
                app.spec.set_exposure_ev(2.);
                app.snapshot_edit_changed();
                app.spec = restored;
            }
            1 => app.handle(Action::SnapshotCapture),
            2 => app.handle(Action::SnapshotRestoreCancel),
            3 => {
                app.busy = true;
            }
            5 => {
                app.spec.set_exposure_ev(3.);
            }
            6 => app.handle(Action::SnapshotClear),
            _ => {
                let photo = app.current.clone().unwrap();
                app.accept_opened(photo, None);
            }
        }
        let expected = app.spec;
        let generation = app.preview_generation;
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, expected);
        assert_eq!(app.preview_generation, generation);
        app.busy = false;
    }
}

/// 선택 없음·같은 값은 편집과 GPU 요청을 만들지 않는다.
#[test]
fn snapshot_group_restore_noop_and_empty() {
    let (_dir, _db, mut app) = fixture();
    app.handle(Action::SnapshotCapture);
    for selected in [[false; 4], [true; 4]] {
        app.handle(Action::SnapshotRestoreReview);
        app.snapshot.select_restore_groups(selected);
        let spec = app.spec;
        let generation = app.preview_generation;
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, spec);
        assert_eq!(app.preview_generation, generation);
    }
}

/// 후보는 표시/히스토그램 세대만 바꾸고 저장 정본·undo와 후속 편집을 보존한다.
#[test]
fn snapshot_candidate_save_cancel_edit_and_apply() {
    let (_dir, db, mut app) = fixture();
    let id = app.current.as_ref().unwrap().id.clone();
    app.handle(Action::SnapshotCapture);
    let base = app.spec;
    app.spec.set_exposure_ev(1.25);
    app.spec.set_wb(0.2, -0.1);
    let current = app.spec;
    let mut candidate = current;
    candidate.set_exposure_ev(base.exposure_ev());
    app.handle(Action::SnapshotRestoreReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    let generation = app.histogram_generation;
    app.handle(Action::SnapshotPreview);
    app.snapshot.set_restore_collapsed(true);
    assert_eq!(app.display_spec(), candidate);
    assert_eq!(app.spec, current);
    assert!(app.histogram_generation > generation);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(Catalog::open(&db).unwrap().load(&id).unwrap().spec, current);
    app.handle(Action::SnapshotRestoreCancel);
    assert_eq!(app.display_spec(), current);
    app.handle(Action::SnapshotRestoreReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    app.handle(Action::SnapshotPreview);
    app.snapshot.set_restore_collapsed(true);
    app.handle(Action::SnapshotRestoreApply);
    assert_eq!(app.spec, candidate);
    app.handle(Action::Undo);
    assert_eq!(app.spec, current);
    app.handle(Action::SnapshotRestoreReview);
    app.snapshot.select_restore_groups([true; 4]);
    app.handle(Action::SnapshotPreview);
    app.snapshot.set_restore_collapsed(true);
    app.spec.set_exposure_ev(2.);
    app.snapshot_edit_changed();
    app.spec = current;
    assert_eq!(app.display_spec(), current);
    app.handle(Action::SnapshotPreview);
    app.snapshot.set_restore_collapsed(true);
    assert_eq!(app.display_spec(), current);
}

/// 초기값 후보는 기준 없이 동작하며 저장/출력은 현재, 적용은 한 번의 undo로 복구한다.
#[test]
fn snapshot_initial_save_export_undo_and_baseline_preservation() {
    for collapsed in [false, true] {
        for captured in [false, true] {
            let (_dir, db, mut app) = fixture();
            let photo = app.current.clone().unwrap();
            app.spec.set_exposure_ev(0.5);
            if captured {
                app.handle(Action::SnapshotCapture);
            }
            let baseline = app.snapshot.baseline(Some(&photo.id));
            app.spec.set_exposure_ev(1.25);
            app.spec.set_wb(0.2, -0.1);
            let current = app.spec;
            let selection = app.selection.clone();
            let mut expected = current;
            expected.set_exposure_ev(0.);
            app.handle(Action::SnapshotInitialReview);
            app.snapshot
                .select_restore_groups([true, false, false, false]);
            app.handle(Action::SnapshotPreview);
            app.snapshot.set_restore_collapsed(collapsed);
            assert_eq!(app.display_spec(), expected);
            assert_eq!(app.pending_edit().unwrap().spec, current);
            app.grid.page(0, 1, vec![photo.clone()]);
            app.grid.selected.insert(photo.id.clone());
            app.grid.shown = false;
            app.handle(Action::ExportBatch);
            wait_for_edit(&mut app);
            assert_eq!(app.export_selection.as_ref().unwrap()[0].spec, current);
            assert_eq!(
                Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
                current
            );
            app.export_selection = None;
            app.handle(Action::SnapshotRestoreApply);
            assert_eq!(app.spec, expected);
            assert_eq!(app.selection, selection);
            assert_eq!(app.snapshot.baseline(Some(&photo.id)), baseline);
            app.handle(Action::Undo);
            assert_eq!(app.spec, current);
            app.handle(Action::Redo);
            assert_eq!(app.spec, expected);
            app.save(AfterSave::None);
            wait_for_edit(&mut app);
            let saved = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
            assert_eq!(saved.spec, expected);
            assert_eq!(saved.selection, selection);
        }
    }
}

/// 편집·수명·기준 변경·취소·작업 잠금은 초기값 후보의 오래된 적용을 막는다.
#[test]
fn snapshot_initial_stale_and_empty_guards() {
    for reason in 0..8 {
        let (_dir, _db, mut app) = fixture();
        app.spec.set_exposure_ev(1.);
        app.handle(Action::SnapshotInitialReview);
        app.snapshot.select_restore_groups([true; 4]);
        app.handle(Action::SnapshotPreview);
        match reason {
            0 => {
                app.spec.set_exposure_ev(2.);
                app.snapshot_edit_changed();
                app.spec.set_exposure_ev(1.);
            }
            1 => app.handle(Action::SnapshotCapture),
            2 => app.handle(Action::SnapshotRestoreCancel),
            3 => app.busy = true,
            4 => app.accept_opened(app.current.clone().unwrap(), None),
            5 => app.spec.set_wb(0.3, 0.1),
            6 => app.handle(Action::SnapshotClear),
            _ => {
                app.presets.precision = Some(precision::Precision::new(
                    app.current.as_ref().unwrap().id.clone(),
                    app.spec,
                ))
            }
        }
        let current = app.spec;
        let generation = app.preview_generation;
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, current, "reason={reason}");
        assert_eq!(app.preview_generation, generation, "reason={reason}");
    }
    let (_dir, _db, mut app) = fixture();
    for selected in [[false; 4], [true; 4]] {
        app.handle(Action::SnapshotInitialReview);
        app.snapshot.select_restore_groups(selected);
        let generation = app.preview_generation;
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, EditSpec::neutral());
        assert_eq!(app.preview_generation, generation);
    }
}

/// 이력 탐색이 후보·저장·선별을 보존하며 닫은 뒤 기존 복원 undo가 한 단계다.
#[test]
fn history_review_preserves_candidate_save_and_single_undo() {
    let (_dir, db, mut app) = fixture();
    app.grid.shown = false;
    let id = app.current.as_ref().unwrap().id.clone();
    app.history.observe(&id, app.spec, false);
    app.spec.set_exposure_ev(1.25);
    app.history.observe(&id, app.spec, false);
    let before = app.spec;
    app.handle(Action::SnapshotInitialReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    app.handle(Action::SnapshotPreview);
    let visible = app.display_spec();
    let selection = app.selection.clone();
    app.handle(Action::HistoryOpen);
    assert!(app.history_review.shown);
    let timeline = app.history.timeline(&id, app.spec).unwrap();
    for action in [
        Action::Undo,
        Action::Redo,
        Action::Paste,
        Action::SnapshotRestoreApply,
    ] {
        app.handle(action);
        assert_eq!(app.spec, before);
    }
    assert_eq!(app.display_spec(), visible);
    assert_eq!(app.selection, selection);
    assert_eq!(app.pending_edit().unwrap().spec, before);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(Catalog::open(&db).unwrap().load(&id).unwrap().spec, before);
    assert_eq!(app.history.timeline(&id, before).unwrap(), timeline);
    app.handle(Action::HistoryClose);
    app.handle(Action::SnapshotRestoreApply);
    assert_eq!(app.spec.exposure_ev(), 0.);
    app.handle(Action::Undo);
    assert_eq!(app.spec, before);
    app.handle(Action::Redo);
    assert_eq!(app.spec.exposure_ev(), 0.);
    app.history.observe(&id, app.spec, false);
    app.handle(Action::HistoryOpen);
    app.accept_opened(app.current.clone().unwrap(), None);
    assert!(!app.history_review.shown);
    app.handle(Action::HistoryOpen);
    app.suspend_snapshot();
    assert!(!app.history_review.shown);
}

/// 열린 적 없는/닫힌 조회는 자동 할당하지 않고 비우기는 undo·후보·저장을 보존한다.
#[test]
fn history_lazy_cache_forget_and_restart_preserve_edit() {
    let (_dir, db, mut app) = fixture();
    app.grid.shown = false;
    let id = app.current.as_ref().unwrap().id.clone();
    app.history.observe(&id, app.spec, false);
    app.spec.set_exposure_ev(0.8);
    app.history.observe(&id, app.spec, false);
    assert!(app.run_ui().is_none());
    assert_eq!(app.history_review.logical_bytes(), 0);
    app.handle(Action::HistoryOpen);
    assert!(app.history_review.shown);
    let bytes = app.history_review.logical_bytes();
    assert!(bytes > 0);
    app.handle(Action::HistoryClose);
    app.spec.set_wb(0.2, -0.1);
    app.history.observe(&id, app.spec, false);
    app.run_ui();
    assert_eq!(app.history_review.logical_bytes(), bytes);
    app.handle(Action::HistoryOpen);
    let timeline = app.history.timeline(&id, app.spec).unwrap();
    let current = app.spec;
    app.handle(Action::HistoryForget);
    assert_eq!(app.history_review.logical_bytes(), 0);
    assert!(!app.history_review.shown);
    assert_eq!(app.history.timeline(&id, app.spec).unwrap(), timeline);
    assert_eq!(app.spec, current);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    drop(app.worker.take());
    let stored = Catalog::open(&db).unwrap().load(&id).unwrap();
    assert_eq!(stored.spec, current);
    let mut resumed = App::new(None);
    resumed.accept_opened(stored, None);
    assert_eq!(resumed.history_review.logical_bytes(), 0);
    assert_eq!(resumed.history.undo(&id).unwrap().exposure_ev(), 0.8);
    app.handle(Action::HistoryOpen);
    assert!(app.history_review.shown);
    app.handle(Action::HistoryClose);
    app.handle(Action::Undo);
    assert_eq!(app.spec.exposure_ev(), 0.8);
    app.handle(Action::Redo);
    assert_eq!(app.spec, current);
}

/// 비활성 이력 진입 요청이 사전 설정 후보를 취소하거나 새 읽기 창을 열지 않는다.
#[test]
fn history_entry_preserves_other_review_tools() {
    let (_dir, _db, mut app) = fixture();
    app.grid.shown = false;
    app.handle(Action::Presets);
    assert!(app.presets.draft.is_some());
    let visible = app.display_spec();
    let current = app.spec;
    app.handle(Action::HistoryOpen);
    assert!(app.presets.draft.is_some());
    assert!(!app.history_review.shown);
    assert_eq!(app.display_spec(), visible);
    assert_eq!(app.spec, current);
}

/// 두 사진 출력 명세·후보 적용의 undo/redo·재시작이 사진별 편집과 원본을 보존한다.
#[test]
fn release_candidate_export_and_restart_preserve_two_photos() {
    let (dir, db, mut app) = fixture();
    let first = app.current.clone().unwrap();
    let second_path = dir.path().join("두 번째.raw");
    std::fs::write(&second_path, b"second raw fixture").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let second = catalog
        .register(&second_path, &PhotoMetadata::default())
        .unwrap();
    let mut other_spec = EditSpec::neutral();
    other_spec.set_exposure_ev(-0.75);
    let other_selection = Selection {
        rating: 2,
        ..Default::default()
    };
    catalog
        .save(&second.id, second.revision, &other_spec, &other_selection)
        .unwrap();
    let second = catalog.load(&second.id).unwrap();
    app.spec.set_exposure_ev(1.25);
    app.spec.set_wb(0.2, -0.1);
    app.selection.rating = 5;
    let current = app.spec;
    app.grid.page(0, 2, vec![first.clone(), second.clone()]);
    app.grid
        .selected
        .extend([first.id.clone(), second.id.clone()]);
    app.grid.shown = false;
    app.handle(Action::SnapshotInitialReview);
    app.snapshot
        .select_restore_groups([true, false, false, false]);
    app.handle(Action::SnapshotPreview);
    assert_ne!(app.display_spec(), current);
    app.handle(Action::ExportBatch);
    wait_for_edit(&mut app);
    let queue = app.export_selection.take().unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(
        queue.iter().find(|p| p.id == first.id).unwrap().spec,
        current
    );
    assert_eq!(
        queue.iter().find(|p| p.id == second.id).unwrap().spec,
        other_spec
    );
    app.handle(Action::SnapshotRestoreApply);
    let applied = app.spec;
    assert_eq!(applied.exposure_ev(), 0.);
    app.handle(Action::Undo);
    assert_eq!(app.spec, current);
    app.handle(Action::Redo);
    assert_eq!(app.spec, applied);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    drop(app.worker.take());
    drop(catalog);
    let reopened = Catalog::open(&db).unwrap();
    let saved_first = reopened.load(&first.id).unwrap();
    let saved_second = reopened.load(&second.id).unwrap();
    assert_eq!(saved_first.spec, applied);
    assert_eq!(saved_first.selection.rating, 5);
    assert_eq!(saved_second.spec, other_spec);
    assert_eq!(saved_second.selection, other_selection);
    assert_eq!(saved_second.revision, second.revision);
    assert_eq!(std::fs::read(&first.path).unwrap(), b"raw fixture");
    assert_eq!(std::fs::read(&second_path).unwrap(), b"second raw fixture");
}

/// 히스토그램 대기/완료 전환은 분석 아래의 컨트롤 위치나 패널 폭을 바꾸지 않는다.
#[test]
fn histogram_pending_and_ready_keep_plot_geometry() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let histogram = photo_core::histogram::Histogram::from_rgba(&[128, 128, 128, 255]).unwrap();
    let mut positions = Vec::new();
    for data in [None, Some(&histogram), None] {
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(256.0);
                histogram_ui(ui, data);
                positions.push(ui.button("다음 보정").rect);
            });
        });
    }
    assert!(positions.windows(2).all(|pair| pair[0] == pair[1]));
}

/// 정상 저장/재열기에서 redo 위치와 사진별 undo를 복원하고 새 분기는 redo를 자른다.
#[test]
fn persistent_history_reopens_cursor_and_branches() {
    let (_dir, db, mut app) = fixture();
    app.grid.shown = false;
    let id = app.current.as_ref().unwrap().id.clone();
    app.history.observe(&id, app.spec, false);
    app.spec.set_exposure_ev(0.8);
    app.history.observe(&id, app.spec, false);
    let middle = app.spec;
    app.spec.set_contrast(0.25);
    app.history.observe(&id, app.spec, false);
    app.handle(Action::Undo);
    assert_eq!(app.spec, middle);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    let photo = Catalog::open(&db).unwrap().load(&id).unwrap();
    assert_eq!(photo.history.as_ref().unwrap().cursor, 1);
    app.history = Default::default();
    app.accept_opened(photo, None);
    assert!(app.history_availability(true).reason.is_none());
    app.handle(Action::Redo);
    assert_eq!(app.spec.contrast(), 0.25);
    app.handle(Action::Undo);
    app.spec.set_exposure_ev(1.2);
    app.history.observe(&id, app.spec, false);
    assert!(app.history_availability(true).reason.is_some());
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&id)
            .unwrap()
            .history
            .unwrap()
            .specs
            .len(),
        3
    );
}

/// 도구 잠금/사진 없음/새 입력 직후 공통 undo 상태와 실행이 일치한다.
#[test]
fn undo_availability_rechecks_latest_input_and_candidate() {
    let (_dir, _db, mut app) = fixture();
    app.grid.shown = false;
    assert!(app.history_availability(false).reason.is_some());
    let id = app.current.as_ref().unwrap().id.clone();
    app.history.observe(&id, app.spec, false);
    app.spec.set_exposure_ev(0.6);
    assert!(app.history_availability(false).reason.is_none());
    app.handle(Action::Undo);
    assert_eq!(app.spec, EditSpec::neutral());
    app.busy = true;
    assert!(app.history_availability(true).reason.is_some());
    app.handle(Action::Redo);
    assert_eq!(app.spec, EditSpec::neutral());
    app.busy = false;
    app.handle(Action::Redo);
    assert_eq!(app.spec.exposure_ev(), 0.6);
}

/// 사진 간 저장 작업은 명시 확인 뒤 실행되고 재시작 이력과 현재 편집을 갱신한다.
#[test]
fn global_history_review_is_explicit_and_durable() {
    let (_dir, db, mut app) = fixture();
    app.grid.shown = false;
    let original = app.spec;
    app.spec.set_exposure_ev(1.);
    app.save(AfterSave::None);
    wait_for_edit(&mut app);
    // 실제 draw가 없는 fixture도 저장된 이력으로 맞춘다.
    let photo = Catalog::open(&db)
        .unwrap()
        .load(&app.current.as_ref().unwrap().id)
        .unwrap();
    app.accept_opened(photo, None);
    app.handle(Action::GlobalHistoryOpen);
    wait_for_edit(&mut app);
    assert!(app.global_history.shown);
    assert_eq!(app.global_history.rows.len(), 1);
    assert_eq!(app.spec.exposure_ev(), 1.);
    app.handle(Action::GlobalHistoryApply);
    wait_for_edit(&mut app);
    assert_eq!(app.spec, original);
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&app.current.as_ref().unwrap().id)
            .unwrap()
            .spec,
        original
    );
}

/// 현상 화면에 열린 사진은 카탈로그 제거를 요청하지 않고 이유를 오류로 보인다. 다른 사진만이면 요청한다.
#[test]
fn removing_the_open_photo_is_refused_before_the_worker() {
    let (_dir, db, mut app) = fixture();
    let open = app.current.clone().unwrap();
    app.handle(Action::RemovePhotos(vec![open.id.clone()]));
    assert!(!app.busy);
    assert!(app.status_is_error && app.status.contains("열린 사진"));
    assert_eq!(Catalog::open(&db).unwrap().count().unwrap(), 1);
    let other = photo_catalog::PhotoId::parse("ffffffffffffffffffffffffffffffff").unwrap();
    app.handle(Action::RemovePhotos(vec![other]));
    assert!(app.busy);
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.busy && Instant::now() < deadline {
        if let Ok(event) = app
            .worker
            .as_ref()
            .unwrap()
            .events
            .recv_timeout(Duration::from_millis(100))
        {
            app.receive(event);
        }
    }
    assert!(!app.busy && !app.status_is_error, "{}", app.status);
    assert!(app.status.contains("0장"));
}

/// 현재 A·체크 B/C·채택 D를 분리해 저장/출력과 체크 집합의 실제 요청 대상을 확인한다.
#[test]
fn current_checked_and_picked_targets_are_independent() {
    let (dir, db, mut app) = fixture();
    let current = app.current.clone().unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let mut photos = vec![current.clone()];
    for name in ["B.raw", "C.raw", "D.raw"] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"fixture").unwrap();
        photos.push(catalog.register(&path, &Default::default()).unwrap());
    }
    let mut picked = photos[3].selection.clone();
    picked.flag = 1;
    catalog
        .save(&photos[3].id, photos[3].revision, &photos[3].spec, &picked)
        .unwrap();
    photos[3] = catalog.load(&photos[3].id).unwrap();
    app.grid.page(0, 4, photos.clone());
    app.grid.shown = false;
    app.grid.selected = [photos[1].id.clone(), photos[2].id.clone()]
        .into_iter()
        .collect();
    let checked = app.grid.selected.clone();
    app.spec.set_exposure_ev(0.75);
    app.handle(Action::Export);
    wait_for_edit(&mut app);
    let single = app.export_selection.as_ref().unwrap();
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].id, current.id);
    assert_eq!(single[0].spec, app.spec);
    assert!(!app.export_from_checks);
    app.handle(Action::ExportClose);
    app.handle(Action::ExportBatch);
    wait_for_edit(&mut app);
    let selected = app.export_selection.as_ref().unwrap();
    assert_eq!(
        selected
            .iter()
            .map(|p| p.id.clone())
            .collect::<std::collections::HashSet<_>>(),
        checked
    );
    assert!(app.export_from_checks);
    assert_eq!(app.grid.selected, checked);
    for photo in &photos[1..] {
        assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
    }
    assert_eq!(catalog.load(&photos[3].id).unwrap().selection.flag, 1);
    app.save(AfterSave::Close);
    wait_for_edit(&mut app);
}

/// 편집이 멈춘 뒤 대기 시간이 지나면 Ctrl+S 없이 카탈로그에 저장하고, 값이 바뀌면 대기를 다시 센다.
#[test]
fn autosave_commits_after_idle_and_restarts_on_change() {
    let (_dir, db, mut app) = fixture();
    let start = Instant::now();
    app.spec.set_exposure_ev(0.5);
    app.autosave_tick(start);
    assert!(!app.busy, "첫 변경은 대기만 시작한다");
    app.spec.set_exposure_ev(0.75);
    app.autosave_tick(start + App::AUTOSAVE_DELAY);
    assert!(!app.busy, "값이 바뀌면 대기를 새로 센다");
    app.autosave_tick(start + App::AUTOSAVE_DELAY * 2 + Duration::from_millis(1));
    assert!(app.busy, "같은 값이 대기 시간 동안 유지되면 저장한다");
    wait_for_edit(&mut app);
    let photo = app.current.as_ref().unwrap();
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&photo.id)
            .unwrap()
            .spec
            .exposure_ev(),
        0.75
    );
    assert!(app.pending_edit().is_none());
    app.autosave_tick(Instant::now());
    assert!(app.autosave.is_none(), "저장된 뒤에는 대기가 없다");
}

/// 현상 화면의 P/X/0~5는 현재 사진 선별을 바꾸고 Shift는 다음 사진으로 넘어간다(Lightroom).
#[test]
fn develop_cull_keys_change_current_selection_and_advance() {
    let (dir, db, mut app) = fixture();
    let next_path = dir.path().join("다음.raw");
    std::fs::write(&next_path, b"invalid RAW fixture").unwrap();
    let next = Catalog::open(&db)
        .unwrap()
        .register(&next_path, &PhotoMetadata::default())
        .unwrap();
    let first = app.current.clone().unwrap();
    app.grid.photos = vec![first.clone(), next];
    app.grid.shown = false;
    app.handle(Action::Cull(lr_keys::Cull {
        flag: Some(1),
        rating: None,
        label: None,
        advance: false,
    }));
    assert_eq!(app.selection.flag, 1);
    assert!(!app.busy, "자동 다음이 없으면 이동하지 않는다");
    app.handle(Action::Cull(lr_keys::Cull {
        flag: None,
        rating: Some(3),
        label: None,
        advance: true,
    }));
    assert!(app.busy, "Shift 판정은 저장 뒤 다음 사진을 연다");
    wait_for_edit(&mut app);
    let stored = Catalog::open(&db).unwrap().load(&first.id).unwrap();
    assert_eq!((stored.selection.flag, stored.selection.rating), (1, 3));
}
