//! 사용성 피드백의 실제 입력과 공개 데이터 경계를 검증한다.
use crate::*;

/// 최소창에서도 노출과 WB가 처음부터 보이고, 1920×1080에서는 Basic 전체가 보인다.
#[test]
fn review_basic_controls_are_visible_before_analysis_at_all_sizes() {
    for (width, height) in [(800., 600.), (1366., 768.), (1920., 1080.)] {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            fonts::install_korean(&ctx).unwrap();
            ctx.set_pixels_per_point(scale);
            let mut spec = EditSpec::neutral();
            for _ in 0..3 {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        ui(
                            ctx,
                            &mut spec,
                            &mut String::new(),
                            None,
                            "",
                            false,
                            &mut 0,
                            false,
                            true,
                            &mut Default::default(),
                            None,
                        );
                    },
                );
                // 1920×1080에서는 Basic 전체가 스크롤 없이 보여야 한다(roadmap_131 A2).
                let full = width >= 1920.0 && scale == 1.0;
                let labels: &[&str] = if full {
                    &[
                        "색온도",
                        "색조",
                        "노출",
                        "대비",
                        "밝은 영역",
                        "어두운 영역",
                        "흰색 계열",
                        "검정 계열",
                        "텍스처",
                        "부분 대비",
                        "안개 제거",
                        "생동감",
                        "채도",
                    ]
                } else {
                    &["색온도", "색조", "노출"]
                };
                for &label in labels {
                    let shape = out.shapes.iter().find(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label))
                        .unwrap_or_else(|| panic!("missing {label} at {width}x{height}/{scale}"));
                    let egui::Shape::Text(text) = &shape.shape else {
                        unreachable!()
                    };
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    assert!(
                        shape.clip_rect.contains_rect(rect),
                        "{label}: {rect:?} clipped at {width}x{height}/{scale}"
                    );
                }
                assert!(!out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("sRGB 표본"))));
            }
            assert_eq!(spec, EditSpec::neutral());
        }
    }
}

/// 채널 요약은 표본에 대한 값 0/255의 비율이며 센서 클리핑과 구분한다.
#[test]
fn histogram_channel_statistics_handle_empty_and_colored_samples() {
    let h =
        photo_core::histogram::Histogram::from_rgba(&[0, 10, 20, 255, 255, 30, 40, 255]).unwrap();
    assert_eq!(histogram_summary(&h, 0), [127.5, 50., 50.]);
    assert_eq!(histogram_summary(&h, 1), [20., 0., 0.]);
    let empty = photo_core::histogram::Histogram::from_rgba(&[]).unwrap();
    assert_eq!(histogram_summary(&empty, 3), [0.; 3]);
}

/// 히스토그램의 채널 선택은 편집을 바꾸지 않고 톤 숫자 입력은 같은 EditSpec을 변경한다.
#[test]
fn histogram_controls_accept_numeric_edit_and_channel_selection() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.style_mut(|s| s.animation_time = 0.);
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(1.25);
    let before = spec;
    click(&ctx, &mut spec, "R");
    assert_eq!(
        ctx.data(|d| d.get_temp::<usize>(egui::Id::new("histogram-channel"))),
        Some(1)
    );
    assert_eq!(spec, before);
    click(&ctx, &mut spec, "히스토그램에서 톤 조절");
    click(&ctx, &mut spec, "1.25");
    frame(&ctx, &mut spec, vec![]);
    let (_, typed) = frame(&ctx, &mut spec, vec![egui::Event::Text("2.5".into())]);
    let (_, changed) = frame(
        &ctx,
        &mut spec,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    assert!(changed || typed);
    assert_eq!(spec.exposure_ev(), 2.5);
    assert_eq!(spec.adjustments(), before.adjustments());
    assert_eq!(spec.black_point(), before.black_point());
}

/// 실제 히스토그램·톤 패널을 렌더하고 변경 여부를 수집한다.
fn frame(
    ctx: &egui::Context,
    spec: &mut EditSpec,
    events: Vec<egui::Event>,
) -> (egui::FullOutput, bool) {
    let mut changed = false;
    let output = ctx.run(
        egui::RawInput {
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(280.);
                histogram_ui(ui, None);
                changed = histogram_controls(ui, spec);
            });
        },
    );
    (output, changed)
}

/// 안 잘린 텍스트 중심을 찾아 실제 클릭을 보낸다.
fn click(ctx: &egui::Context, spec: &mut EditSpec, label: &str) {
    let (output, _) = frame(ctx, spec, vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    for pressed in [true, false] {
        frame(
            ctx,
            spec,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}

/// 우측 패널의 사전 설정 진입은 실제 작업 행동을 반환하고 작업 중에는 편집하지 않는다.
#[test]
fn right_panel_preset_entry_routes_and_respects_busy_state() {
    let Some(gpu) = photo_gpu::GpuContext::for_tests() else {
        return;
    };
    let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
    let photo = OpenPhoto::build(
        &gpu,
        &pipeline,
        "sample.raw".into(),
        gpu_check::sample_frame(32, 24),
        128,
    )
    .unwrap();
    for busy in [false, true] {
        let ctx = egui::Context::default();
        let mut spec = EditSpec::neutral();
        let mut path = String::new();
        let mut band = 0;
        let mut selection = photo_catalog::Selection::default();
        let mut action = Action::None;
        let output = ctx.run(Default::default(), |ctx| {
            action = ui(
                ctx,
                &mut spec,
                &mut path,
                Some(&photo),
                "",
                false,
                &mut band,
                busy,
                true,
                &mut selection,
                None,
            );
        });
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "사전 설정…" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("우측 사전 설정");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    action = ui(
                        ctx,
                        &mut spec,
                        &mut path,
                        Some(&photo),
                        "",
                        false,
                        &mut band,
                        busy,
                        true,
                        &mut selection,
                        None,
                    );
                },
            );
        }
        assert!(if busy {
            matches!(action, Action::None)
        } else {
            matches!(action, Action::Presets)
        });
        assert_eq!(spec, EditSpec::neutral());
    }
}

/// 색 자료가 있으면 WB를 켈빈·색조로 보이고, 켈빈을 바꾸면 같은 켈빈이 되는 상대 값을 저장한다.
#[test]
fn white_balance_panel_shows_kelvin_and_applies_it() {
    let color = photo_core::raw_frame::ColorCalibration {
        white_balance_applied: false,
        camera_multipliers: [2.0, 1.0, 1.5, 1.0],
        reference_multipliers: [2.0, 1.0, 1.5, 1.0],
        rgb_from_camera: [
            1.6, -0.5, -0.1, 0.0, -0.2, 1.4, -0.2, 0.0, 0.0, -0.4, 1.4, 0.0,
        ],
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut spec = EditSpec::neutral();
    let mut texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut action = Action::None;
                white_balance_panel(ui, &mut spec, &mut action, Some(&color));
            });
        });
        texts = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
    }
    let kelvin: f32 = texts
        .iter()
        .filter_map(|t| t.parse::<f32>().ok())
        .find(|v| *v > 2000.0)
        .expect("켈빈 숫자");
    assert!((6000.0..7000.0).contains(&kelvin), "{kelvin}");
    assert!(texts.iter().any(|t| t == "촬영 설정"));
    let [w, t] = photo_core::white_balance::adjust_for(&color, 3200.0, 0.0).unwrap();
    spec.set_wb(w, t);
    let (k, _) = photo_core::white_balance::kelvin_tint(
        &color,
        [spec.adjustments()[0], spec.adjustments()[1]],
    )
    .unwrap();
    assert!((k - 3200.0).abs() < 40.0, "{k}");
    // 색 자료가 없으면 상대 값(−100~+100)으로 되돌아간다.
    let out = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut action = Action::None;
            white_balance_panel(ui, &mut spec, &mut action, None);
        });
    });
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "사용자 지정"))
    );
}

/// 히스토그램 오른쪽 끝을 끌면 흰색 계열, 가운데를 끌면 노출이 바뀐다. 삼각형은 클리핑 표시를 켠다.
#[test]
fn histogram_drag_adjusts_zone_and_triangle_toggles_overlay() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut spec = EditSpec::neutral();
    let mut plot = egui::Rect::NOTHING;
    let run = |ctx: &egui::Context,
               spec: &mut EditSpec,
               plot: &mut egui::Rect,
               events: Vec<egui::Event>| {
        let mut result = (false, false);
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(300.0);
                    let (response, rect) = histogram_ui(ui, None);
                    *plot = rect;
                    result = histogram_interact(ui, &response, rect, None, spec);
                });
            },
        );
        result
    };
    run(&ctx, &mut spec, &mut plot, vec![]);
    let drag = |from: egui::Pos2, to: egui::Pos2| {
        vec![
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            vec![egui::Event::PointerMoved(from + (to - from) * 0.5)],
            vec![egui::Event::PointerMoved(to)],
            vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        ]
    };
    let y = plot.center().y + 10.0;
    let start = egui::pos2(plot.left() + plot.width() * 0.5, y);
    for events in drag(start, start + egui::vec2(plot.width() * 0.25, 0.0)) {
        run(&ctx, &mut spec, &mut plot, events);
    }
    assert!(
        spec.exposure_ev() > 0.3,
        "가운데 드래그는 노출: {}",
        spec.exposure_ev()
    );
    let start = egui::pos2(plot.left() + plot.width() * 0.95, y);
    for events in drag(start, start - egui::vec2(plot.width() * 0.2, 0.0)) {
        run(&ctx, &mut spec, &mut plot, events);
    }
    assert!(
        spec.basic().get(photo_core::basic::Slot::Whites) < -0.2,
        "오른쪽 끝 드래그는 흰색 계열"
    );
    let corner = plot.right_top() + egui::vec2(-5.0, 5.0);
    let mut toggled = false;
    for pressed in [true, false] {
        toggled |= run(
            &ctx,
            &mut spec,
            &mut plot,
            vec![
                egui::Event::PointerMoved(corner),
                egui::Event::PointerButton {
                    pos: corner,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        )
        .1;
    }
    assert!(
        toggled && clip_overlay_on(&ctx),
        "삼각형 클릭은 클리핑 표시를 켠다"
    );
}

/// 가져오기 창은 추가/복사/이동을 고르고, 복사·이동은 목적지가 없으면 시작할 수 없으며 계획을 미리 보인다.
#[test]
fn import_window_requires_destination_for_copy_and_previews_plan() {
    let dir = tempfile::tempdir().unwrap();
    let card = dir.path().join("card");
    std::fs::create_dir_all(&card).unwrap();
    std::fs::write(card.join("DSC001.ARW"), b"a").unwrap();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut options = import_plan::Options {
        source: card.clone(),
        mode: import_plan::Mode::Copy,
        ..Default::default()
    };
    let texts = |ctx: &egui::Context, options: &mut import_plan::Options| {
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(Default::default(), |ctx| {
                import_window(ctx, options, false);
            });
            texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>();
        }
        texts
    };
    let shown = texts(&ctx, &mut options);
    for label in ["추가", "복사", "이동", "목적지를 고르세요", "1장 가져오기"] {
        assert!(shown.iter().any(|t| t == label), "{label}: {shown:?}");
    }
    options.destination = Some(dir.path().join("photos"));
    options.rename = "trip_{seq}".into();
    let shown = texts(&ctx, &mut options);
    assert!(
        shown.iter().any(|t| t.contains("trip_0001.ARW")),
        "{shown:?}"
    );
}
