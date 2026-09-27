//! 실제 RAW에서 사전 설정/정밀 수동 재현/XMP 출력 픽셀과 반복 자원 재사용을 검사한다.
use crate::*;
use photo_core::preset::{BUILT_INS, Field};

/// 수동 숫자와 사진별 복사/검토 묶음을 거쳐 중립에서 최종 명세를 정확히 복원한다.
fn manual(spec: &EditSpec, id: &photo_catalog::PhotoId) -> EditSpec {
    let values: Vec<_> = Field::all()
        .map(|f| f.value(spec).unwrap().to_string().parse().unwrap())
        .collect();
    let mut input = precision::Precision::new(id.clone(), EditSpec::neutral());
    input.values = values.iter().map(f32::to_string).collect();
    input.curve.enabled = spec.camera_look().is_some();
    if let Some(curve) = spec.camera_look() {
        input.curve.values = curve.samples().map(|p| p.map(|v| v.to_string()));
    }
    let exact = input.result().unwrap();
    let source = precision::Precision::new(id.clone(), exact);
    let mut target = precision::Precision::new(id.clone(), EditSpec::neutral());
    target.paste = source.copy().unwrap();
    target.review().unwrap();
    assert_eq!(target.base, EditSpec::neutral());
    target.result().unwrap()
}

/// 렌더 결과의 클리핑과 흑백 채널 간격을 정량화한다. 미적 선호 판정은 하지 않는다.
fn stats(pixels: &library::Pixels) -> (usize, usize, u8) {
    pixels
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .fold((0, 0, 0), |(black, white, spread), p| {
            let min = *p[..3].iter().min().unwrap();
            let max = *p[..3].iter().max().unwrap();
            (
                black + usize::from(min == 0),
                white + usize::from(max == 255),
                spread.max(max - min),
            )
        })
}

/// 실제 창과 같은 성공 명세/방향/구도 blit을 오프스크린으로 읽어 전후 복원 픽셀을 대조한다.
fn displayed_pixels(gpu: &GpuContext, blit: &BlitPipeline, photo: &OpenPhoto) -> Vec<u8> {
    let spec = photo.rendered_spec.as_ref().unwrap();
    let device = gpu.device();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("replay display probe"),
        size: wgpu::Extent3d {
            width: 320,
            height: 240,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let (ow, oh) = photo.orientation.output_size(
        photo.frame.metadata.active_area.width,
        photo.frame.metadata.active_area.height,
    );
    let dimensions = photo_core::geometry::Geometry::new(ow, oh, spec).output_size();
    let rect = view::ViewState::default().rect(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 240.0)),
        dimensions,
        1.0,
    );
    blit.draw_edited(
        gpu,
        &photo.targets,
        &target,
        (320, 240),
        &photo.plan.placements(),
        (
            (photo.plan.out_width(), photo.plan.out_height()),
            (rect.left(), rect.top(), rect.width(), rect.height()),
        ),
        photo.orientation,
        spec,
        (0, 0, 320, 240),
    )
    .unwrap();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("replay display readback"),
        size: 320 * 240 * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1280),
                rows_per_image: Some(240),
            },
        },
        wgpu::Extent3d {
            width: 320,
            height: 240,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue().submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    rx.recv().unwrap().unwrap();
    let pixels = buffer.slice(..).get_mapped_range().to_vec();
    buffer.unmap();
    pixels
}

/// 보유 14 RAW의 13 성공/HE 거부, 6개 정의의 수동·XMP 픽셀 동일성 및 전환 비용을 기록한다.
#[test]
#[ignore = "실제 전체 RAW 사전 설정 비교: PHOTO_PRESET_ARTIFACTS 폴더를 지정해 실행"]
fn real_corpus_manual_replay_and_repeat_probe() {
    let directory = PathBuf::from(std::env::var("PHOTO_PRESET_ARTIFACTS").expect("결과 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let gpu = GpuContext::for_tests().expect("GPU 필수");
    let pipeline = DevelopPipeline::new(&gpu);
    println!("GPU {}", gpu.summary());
    let start = std::time::Instant::now();
    let mut completed = 0;
    let names = [
        "DJI_FC6310.DNG",
        "Sony_A4_owner_sample.ARW",
        "Apple_iPhone12Pro.DNG",
        "Canon_5D_Mark_IV.CR2",
        "Canon_EOS_R5m2_CRAW.CR3",
        "Fujifilm_X-T50_xtrans.RAF",
        "Hasselblad_CFV-50c.3FR",
        "Leica_SL2.DNG",
        "Nikon_Z8_lossless_14bit.NEF",
        "OM_System_OM-3.ORF",
        "Panasonic_S5M2.RW2",
        "Sigma_SD1_Merrill_foveon.X3F",
        "Sony_A1_lossless_compressed.ARW",
    ];
    let database = tempfile::tempdir().unwrap();
    let mut catalog = photo_catalog::Catalog::open(&database.path().join("corpus.sqlite")).unwrap();
    let second_db = database.path().join("replay.sqlite");
    let mut second_catalog = photo_catalog::Catalog::open(&second_db).unwrap();
    for name in names {
        let raw = root.join(name);
        let id = catalog.register(&raw, &Default::default()).unwrap().id;
        let mut second = second_catalog.register(&raw, &Default::default()).unwrap();
        assert_ne!(id, second.id);
        let source = std::fs::metadata(&raw).unwrap();
        let frame = Arc::new(decode(&raw).unwrap());
        let mut base = EditSpec::neutral();
        base.set_exposure_ev(0.13);
        base.set_wb(-0.07, 0.03);
        let baseline = render::preview(&gpu, &pipeline, &frame, &base, 256).unwrap();
        // 실제 RAW 위에서 수동 곡선의 생성·점 수정·해제와 DB/XMP/숫자 묶음 픽셀을 비교한다.
        let curve_start = std::time::Instant::now();
        let mut curve_input = precision::Precision::new(id.clone(), base);
        curve_input.curve.enabled = true;
        curve_input.curve.values = std::array::from_fn(|i| {
            [0.85_f32, 0.9, 0.95].map(|gamma| {
                ((i as f32 / 32.0).powf(gamma) * 65535.0)
                    .round()
                    .to_string()
            })
        });
        let curve_spec = curve_input.result().unwrap();
        let mut photo = catalog.load(&id).unwrap();
        let mut curve_renders = vec![];
        for phase in 0..3 {
            if phase == 1 {
                curve_input.curve.values[16][0] = curve_input.curve.values[15][0].clone();
            }
            if phase == 2 {
                curve_input.curve.enabled = false;
            }
            let spec = curve_input.result().unwrap();
            let exact = manual(&spec, &id);
            assert_eq!(exact, spec);
            photo.revision = catalog
                .save(&id, photo.revision, &spec, &photo.selection)
                .unwrap();
            let restored = photo_catalog::Catalog::open(&database.path().join("corpus.sqlite"))
                .unwrap()
                .load(&id)
                .unwrap()
                .spec;
            assert_eq!(restored, spec);
            let xmp = photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&spec)).unwrap();
            assert_eq!(xmp, spec);
            let replay_start = std::time::Instant::now();
            let snapshot = catalog.load(&id).unwrap();
            let record_path = directory.join(format!("{name}-{phase}.json"));
            let options = export::Options {
                format: export::Format::Png,
                long_edge: 320,
                ..Default::default()
            };
            let stop = std::sync::atomic::AtomicBool::new(false);
            let job = |photo: &photo_catalog::Photo, task| crate::replay::Job {
                id: 1,
                photo: photo.clone(),
                cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                task,
            };
            crate::replay::run(
                &mut catalog,
                job(
                    &snapshot,
                    crate::replay::Task::Save {
                        destination: record_path.clone(),
                        record: crate::replay::Record::new(&spec, &gpu.summary(), &options),
                    },
                ),
                &stop,
            )
            .unwrap();
            let record = crate::replay::run(
                &mut second_catalog,
                job(&second, crate::replay::Task::Read(record_path)),
                &stop,
            )
            .unwrap()
            .unwrap();
            // 원본 검증 결과로 만든 초안의 전후/잘못된 입력/닫기를 실제 RAW 픽셀과 대조한다.
            let compare_start = std::time::Instant::now();
            let mut state = presets::State::default();
            state.precision(second.id.clone(), second.spec);
            let edit = state.precision.as_mut().unwrap();
            edit.values = Field::all()
                .map(|f| f.value(&spec).unwrap().to_string())
                .collect();
            edit.curve = crate::curve_editor::CurveEditor::new(spec.camera_look());
            edit.replay = Some(crate::replay::Proof {
                photo: second.clone(),
                record: record.clone(),
            });
            edit.preview = true;
            for before in [false, true, false] {
                state.precision.as_mut().unwrap().before = before;
                let shown = state.visible(Some(&second.id), second.spec);
                let expected = if before { second.spec } else { spec };
                assert_eq!(shown, expected);
                let actual = render::preview(&gpu, &pipeline, &frame, &shown, 256).unwrap();
                let reference = render::preview(&gpu, &pipeline, &frame, &expected, 256).unwrap();
                assert_eq!(
                    (actual.width, actual.height, actual.rgba),
                    (reference.width, reference.height, reference.rgba)
                );
            }
            state.precision.as_mut().unwrap().values[0] = "invalid".into();
            assert_eq!(state.visible(Some(&second.id), second.spec), second.spec);
            state.precision = None;
            assert_eq!(state.visible(Some(&second.id), second.spec), second.spec);
            let imported_options = record
                .output_options(&export::Options {
                    suffix: "_owner".into(),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(imported_options.format, options.format);
            assert_eq!(imported_options.long_edge, options.long_edge);
            assert_eq!(imported_options.suffix, "_owner");
            println!(
                "comparison={name} phase={phase} preview_roundtrip_ms={:.3}",
                compare_start.elapsed().as_secs_f64() * 1000.0
            );
            let record = crate::replay::run(
                &mut second_catalog,
                job(&second, crate::replay::Task::Verify(record)),
                &stop,
            )
            .unwrap()
            .unwrap();
            let replayed = record.spec().unwrap();
            assert_eq!(replayed, spec);
            second.revision = second_catalog
                .save(&second.id, second.revision, &replayed, &second.selection)
                .unwrap();
            second = photo_catalog::Catalog::open(&second_db)
                .unwrap()
                .load(&second.id)
                .unwrap();
            assert_eq!(second.spec, spec);
            assert_eq!(
                photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&second.spec)).unwrap(),
                spec
            );
            println!(
                "structured={name} phase={phase} verify_and_save_ms={:.3}",
                replay_start.elapsed().as_secs_f64() * 1000.0
            );
            if name == "DJI_FC6310.DNG" {
                let mut renderer = render::ThumbnailRenderer::default();
                for (label, output_spec) in [("source", spec), ("imported", replayed)] {
                    let image = renderer.export(&frame, &output_spec, 320, &stop).unwrap();
                    export::write(
                        &directory.join(format!("structured-{phase}-{label}.png")),
                        image,
                        if label == "imported" {
                            &imported_options
                        } else {
                            &options
                        },
                        &stop,
                    )
                    .unwrap();
                }
                assert_eq!(
                    std::fs::read(directory.join(format!("structured-{phase}-source.png")))
                        .unwrap(),
                    std::fs::read(directory.join(format!("structured-{phase}-imported.png")))
                        .unwrap()
                );
            }
            let pixels = render::preview(&gpu, &pipeline, &frame, &spec, 256).unwrap();
            for replay in [exact, restored, xmp, replayed] {
                assert_eq!(
                    pixels.rgba,
                    render::preview(&gpu, &pipeline, &frame, &replay, 256)
                        .unwrap()
                        .rgba,
                    "{name} curve phase {phase}"
                );
            }
            if phase == 2 {
                assert_eq!(pixels.rgba, baseline.rgba);
            }
            let (black, white, spread) = stats(&pixels);
            println!("curve={name} phase={phase} black={black} white={white} spread={spread}");
            curve_renders.push(pixels);
        }
        println!(
            "curve={name} generation_edit_clear_ms={:.3}",
            curve_start.elapsed().as_secs_f64() * 1000.0
        );
        if name == "DJI_FC6310.DNG" {
            let options = export::Options {
                format: export::Format::Png,
                long_edge: 320,
                ..Default::default()
            };
            let stop = std::sync::atomic::AtomicBool::new(false);
            let mut renderer = render::ThumbnailRenderer::default();
            for (file, spec) in [
                ("curve-output.png", curve_spec),
                ("curve-replay.png", manual(&curve_spec, &id)),
            ] {
                let pixels = renderer.export(&frame, &spec, 320, &stop).unwrap();
                export::write(&directory.join(file), pixels, &options, &stop).unwrap();
            }
            assert_eq!(
                std::fs::read(directory.join("curve-output.png")).unwrap(),
                std::fs::read(directory.join("curve-replay.png")).unwrap()
            );
        }
        let width = baseline.width;
        let height = baseline.height;
        let mut curve_sheet = vec![0; (width * 4 * height * 4) as usize];
        for (index, pixels) in std::iter::once(&baseline)
            .chain(curve_renders.iter())
            .enumerate()
        {
            for y in 0..height as usize {
                let from = y * width as usize * 4;
                let to = (y * width as usize * 4 + index * width as usize) * 4;
                curve_sheet[to..to + width as usize * 4]
                    .copy_from_slice(&pixels.rgba[from..from + width as usize * 4]);
            }
        }
        export::write(
            &directory.join(format!("curve-{name}.png")),
            library::Pixels {
                width: width * 4,
                height,
                rgba: curve_sheet,
            },
            &export::Options {
                format: export::Format::Png,
                ..Default::default()
            },
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let user_db = database.path().join(format!("{name}.user-db"));
        std::fs::write(&user_db, b"catalog identity fixture").unwrap();
        let (mut user_store, _) = crate::user_presets::Store::open(&user_db);
        let mut sheet = vec![0; (width * 7 * height * 4) as usize];
        let mut copies = vec![baseline];
        for preset in BUILT_INS {
            let spec = preset.apply(&base, 100).unwrap();
            let exact = manual(&spec, &id);
            assert_eq!(exact, spec);
            let restored = photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&spec)).unwrap();
            assert_eq!(restored, spec);
            let actual = render::preview(&gpu, &pipeline, &frame, &spec, 256).unwrap();
            assert_eq!(
                actual.rgba,
                render::preview(&gpu, &pipeline, &frame, &exact, 256)
                    .unwrap()
                    .rgba,
                "{name} {} manual",
                preset.id
            );
            assert_eq!(
                actual.rgba,
                render::preview(&gpu, &pipeline, &frame, &restored, 256)
                    .unwrap()
                    .rgba,
                "{name} {} XMP",
                preset.id
            );
            // 실제 디스크 재개 정의를 대상 기준에 적용한 결과를 공개 수동 입력/GPU와 대조한다.
            let collection = user_store
                .change(crate::user_presets::Change::Add(
                    crate::user_presets::Definition::capture(preset.name.into(), [true; 3], &spec),
                ))
                .unwrap();
            let loaded = crate::user_presets::Store::open(&user_db).1.unwrap();
            assert_eq!(loaded, collection);
            let definition = loaded.definitions.last().unwrap();
            // 이동 파일을 다른 카탈로그에 추가하고 재개한 정의를 실제 RAW/GPU와 비교한다.
            let transfer_path = database
                .path()
                .join(format!("{name}-{}.style.json", preset.id));
            crate::preset_transfer::write(
                &transfer_path,
                &crate::preset_transfer::Package::from_definitions(std::slice::from_ref(
                    definition,
                )),
                || false,
            )
            .unwrap();
            let transfer_bytes = std::fs::read(&transfer_path).unwrap();
            let target_db = database
                .path()
                .join(format!("{name}-{}.target-db", preset.id));
            std::fs::write(&target_db, b"other catalog identity").unwrap();
            let (mut target_store, _) = crate::user_presets::Store::open(&target_db);
            let package = crate::preset_transfer::read(&transfer_path).unwrap();
            crate::preset_transfer::run(
                &mut target_store,
                crate::preset_transfer::Task::Import(package),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            let moved = crate::user_presets::Store::open(&target_db).1.unwrap();
            assert_eq!(std::fs::read(&transfer_path).unwrap(), transfer_bytes);
            assert_eq!(moved.definitions[0].values, definition.values);
            let definition = &moved.definitions[0];
            for strength in [0, 37, 100] {
                // 최근 기록을 디스크에서 재개하고 검색으로 선택한 정의/강도로 같은 GPU 값을 재현한다.
                let (mut workspace, _) = crate::workspace::Store::open(&target_db);
                let mut state = crate::workspace::State::default();
                state.user_preset_browser.toggle(definition);
                state.user_preset_browser.applied(definition, strength);
                workspace.save(&state).unwrap();
                let resumed = crate::workspace::Store::open(&target_db)
                    .1
                    .unwrap()
                    .unwrap();
                let search = crate::user_preset_browser::Search {
                    text: definition.name.clone(),
                    group: Some(0),
                    tab: crate::preset_browser::Tab::Recent,
                };
                let rows = search.rows(&moved.definitions, &resumed.user_preset_browser);
                assert_eq!(rows.len(), 1);
                let selected = rows[0].0.resolve(&moved.definitions).unwrap();
                let applied = selected.apply(&base, rows[0].1.unwrap()).unwrap();
                let manual_target = preset.apply(&base, strength).unwrap();
                assert_eq!(applied, manual_target);
                assert_eq!(
                    render::preview(&gpu, &pipeline, &frame, &applied, 256)
                        .unwrap()
                        .rgba,
                    render::preview(&gpu, &pipeline, &frame, &manual_target, 256)
                        .unwrap()
                        .rgba,
                    "{name} {} user {strength}%",
                    preset.id
                );
            }
            println!(
                "user_definition={name} preset={} strengths=0,37,100 transfer_other_catalog_recent_search_restart_and_GPU=equal",
                preset.id
            );
            let (black, white, spread) = stats(&actual);
            println!(
                "corpus={name} preset={} pixels={} black={black} white={white} channel_spread={spread}",
                preset.id,
                width * height
            );
            // 기존 HSL은 선형 색차 <0.001을 보존한다. sRGB 암부 증폭까지 채널 차이 12 이내다.
            if preset.id.ends_with("mono") {
                assert!(spread <= 12, "흑백 채널 차이 {name}: {spread}");
            }
            copies.push(actual);
        }
        for (index, pixels) in copies.into_iter().enumerate() {
            for y in 0..height as usize {
                let from = y * width as usize * 4;
                let to = (y * width as usize * 7 + index * width as usize) * 4;
                sheet[to..to + width as usize * 4]
                    .copy_from_slice(&pixels.rgba[from..from + width as usize * 4]);
            }
        }
        export::write(
            &directory.join(format!("{name}.png")),
            library::Pixels {
                width: width * 7,
                height,
                rgba: sheet,
            },
            &export::Options {
                format: export::Format::Png,
                ..Default::default()
            },
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        if name == "DJI_FC6310.DNG" {
            let mut photo =
                OpenPhoto::build(&gpu, &pipeline, raw.clone(), frame.clone(), 512).unwrap();
            let tiles = photo.plan.tiles().len();
            let mut times = Vec::new();
            for i in 0..120 {
                let spec = BUILT_INS[i % 6].apply(&base, (i % 101) as u8).unwrap();
                photo.render(&gpu, &pipeline, &spec).unwrap();
                assert_eq!(photo.rendered_spec, Some(spec));
                times.push(photo.last_render_ms);
                assert_eq!(photo.plan.tiles().len(), tiles);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "repeat=120 reused_targets_tiles={tiles} gpu_render_p95_ms={:.3} scale={} out={}x{}",
                times[113],
                photo.plan.scale(),
                photo.plan.out_width(),
                photo.plan.out_height()
            );
            let temp = tempfile::tempdir().unwrap();
            let current = photo_catalog::Catalog::open(&temp.path().join("histogram.sqlite"))
                .unwrap()
                .register(&raw, &Default::default())
                .unwrap();
            let mut app = App::new(None);
            app.current = Some(current.clone());
            app.spec = base;
            app.photo = Some(photo);
            app.presets.open(current.id.clone(), base);
            app.presets.draft.as_mut().unwrap().choice = Some(0);
            let stale = app.display_spec();
            app.presets.draft.as_mut().unwrap().choice = Some(3);
            let latest = app.display_spec();
            let histogram =
                photo_core::histogram::Histogram::from_rgba(&[10, 20, 30, 255]).unwrap();
            app.receive(library::Event::Histogram {
                sample: None,
                path: raw.clone(),
                spec: stale,
                result: Ok(Box::new(histogram.clone())),
                generation: app.histogram_generation,
            });
            assert!(app.photo.as_ref().unwrap().histogram.is_none());
            app.receive(library::Event::Histogram {
                sample: None,
                path: raw.clone(),
                spec: latest,
                result: Ok(Box::new(histogram.clone())),
                generation: app.histogram_generation,
            });
            assert_eq!(
                app.photo.as_ref().unwrap().histogram.as_ref().unwrap().0,
                latest
            );
            app.cancel_preset();
            app.receive(library::Event::Histogram {
                sample: None,
                path: raw.clone(),
                spec: latest,
                result: Ok(Box::new(histogram)),
                generation: app.histogram_generation,
            });
            assert_eq!(app.display_spec(), base);
            let blit = BlitPipeline::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
            app.photo
                .as_mut()
                .unwrap()
                .render(&gpu, &pipeline, &base)
                .unwrap();
            let before_pixels = displayed_pixels(&gpu, &blit, app.photo.as_ref().unwrap());
            app.presets.precision(current.id.clone(), base);
            let edit = app.presets.precision.as_mut().unwrap();
            edit.replay = Some(replay::Proof {
                photo: current.clone(),
                record: replay::Record::new(&base, &gpu.summary(), &Default::default()),
            });
            edit.preview = true;
            edit.curve = crate::curve_editor::CurveEditor::new(curve_spec.camera_look());
            let mut crop = base;
            crop.set_adjustments([0.0, 0.0, 0.12, 0.08, 0.85, 0.92, 7.5]);
            edit.values = Field::all()
                .map(|f| f.value(&crop).unwrap().to_string())
                .collect();
            let mut compare_times = Vec::new();
            for i in 0..120 {
                let edit = app.presets.precision.as_mut().unwrap();
                edit.before = i % 2 == 0;
                edit.values[0] = ((i % 10) as f32 / 10.0).to_string();
                let shown = app.display_spec();
                app.photo
                    .as_mut()
                    .unwrap()
                    .render(&gpu, &pipeline, &shown)
                    .unwrap();
                let photo = app.photo.as_ref().unwrap();
                assert_eq!(photo.rendered_spec, Some(shown));
                assert_eq!(photo.plan.tiles().len(), tiles);
                compare_times.push(photo.last_render_ms);
                if i == 0 {
                    assert_eq!(displayed_pixels(&gpu, &blit, photo), before_pixels);
                }
                if i == 119 {
                    assert_ne!(displayed_pixels(&gpu, &blit, photo), before_pixels);
                }
            }
            app.handle(Action::PrecisionClose);
            let restored = app.display_spec();
            assert_eq!(restored, base);
            app.photo
                .as_mut()
                .unwrap()
                .render(&gpu, &pipeline, &restored)
                .unwrap();
            assert_eq!(
                displayed_pixels(&gpu, &blit, app.photo.as_ref().unwrap()),
                before_pixels
            );
            compare_times.sort_by(f64::total_cmp);
            println!(
                "replay_repeat=120 reused_targets_tiles={tiles} preview_gpu_p95_ms={:.3} display_restore=equal",
                compare_times[113]
            );
            let spec = BUILT_INS[2].apply(&base, 33).unwrap();
            let options = export::Options {
                format: export::Format::Png,
                long_edge: 320,
                ..Default::default()
            };
            let a = directory.join("precise-output.png");
            let b = directory.join("manual-output.png");
            let mut renderer = render::ThumbnailRenderer::default();
            let stop = std::sync::atomic::AtomicBool::new(false);
            for (dest, spec) in [(&a, spec), (&b, manual(&spec, &id))] {
                let pixels = renderer
                    .export(&frame, &spec, options.long_edge, &stop)
                    .unwrap();
                export::write(dest, pixels, &options, &stop).unwrap();
            }
            assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap());
        }
        let after = std::fs::metadata(raw).unwrap();
        assert_eq!(source.len(), after.len());
        assert_eq!(source.modified().unwrap(), after.modified().unwrap());
        completed += 1;
    }
    assert!(decode(&root.join("Nikon_Z8_high_efficiency.NEF")).is_err());
    println!(
        "completed={completed} refused=1 elapsed_seconds={:.3}",
        start.elapsed().as_secs_f64()
    );
}

/// 실제 Sony/DJI RAW에서 일반 A/B의 화면 픽셀 왕복과 정밀 명세 복원을 확인한다.
#[test]
#[ignore = "LibRaw와 실제 RAW 및 Vulkan GPU로 명시 실행"]
fn snapshot_real_raw_pixels() {
    let gpu = GpuContext::for_tests().expect("GPU 필수");
    let pipeline = DevelopPipeline::new(&gpu);
    let blit = BlitPipeline::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
    for name in ["DJI_FC6310.DNG", "Sony_A4_owner_sample.ARW"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw")
            .join(name);
        let frame = Arc::new(decode(&path).unwrap());
        let current = catalog.register(&path, &Default::default()).unwrap();
        let mut app = App::new(None);
        app.current = Some(current);
        app.grid.shown = false;
        app.spec = BUILT_INS[3].apply(&EditSpec::neutral(), 70).unwrap();
        let base = app.spec;
        app.handle(Action::SnapshotCapture);
        app.spec.set_exposure_ev(1.25);
        let changed = app.spec;
        let mut photo = OpenPhoto::build(&gpu, &pipeline, path, frame, 320).unwrap();
        photo.render(&gpu, &pipeline, &base).unwrap();
        let baseline = displayed_pixels(&gpu, &blit, &photo);
        photo.render(&gpu, &pipeline, &changed).unwrap();
        let edited = displayed_pixels(&gpu, &blit, &photo);
        assert_ne!(baseline, edited);
        for index in 0..6 {
            app.handle(Action::SnapshotToggle);
            photo.render(&gpu, &pipeline, &app.display_spec()).unwrap();
            assert_eq!(
                displayed_pixels(&gpu, &blit, &photo),
                if index % 2 == 0 {
                    baseline.clone()
                } else {
                    edited.clone()
                }
            );
            assert_eq!(app.spec, changed);
        }
        app.handle(Action::SnapshotRestore);
        assert_eq!(app.spec, base);
        app.handle(Action::Undo);
        assert_eq!(app.spec, changed);
        app.spec.set_wb(0.3, -0.2);
        let before_group = app.spec;
        let mut expected = before_group;
        expected.set_exposure_ev(base.exposure_ev());
        photo.render(&gpu, &pipeline, &expected).unwrap();
        let expected_pixels = displayed_pixels(&gpu, &blit, &photo);
        app.handle(Action::SnapshotRestoreReview);
        app.snapshot
            .select_restore_groups([true, false, false, false]);
        app.handle(Action::SnapshotPreview);
        assert_eq!(app.spec, before_group);
        photo.render(&gpu, &pipeline, &app.display_spec()).unwrap();
        assert_eq!(displayed_pixels(&gpu, &blit, &photo), expected_pixels);
        app.handle(Action::SnapshotPreview);
        assert_eq!(app.display_spec(), before_group);
        app.handle(Action::SnapshotPreview);
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, expected);
        photo.render(&gpu, &pipeline, &app.display_spec()).unwrap();
        assert_eq!(displayed_pixels(&gpu, &blit, &photo), expected_pixels);
        app.handle(Action::Undo);
        assert_eq!(app.spec, before_group);
        app.handle(Action::Redo);
        assert_eq!(app.spec, expected);
        let before_initial = app.spec;
        app.handle(Action::SnapshotInitialReview);
        app.snapshot.select_restore_groups([true; 4]);
        app.handle(Action::SnapshotPreview);
        assert_eq!(app.display_spec(), EditSpec::neutral());
        assert_eq!(app.spec, before_initial);
        photo.render(&gpu, &pipeline, &EditSpec::neutral()).unwrap();
        let initial_pixels = displayed_pixels(&gpu, &blit, &photo);
        photo.render(&gpu, &pipeline, &app.display_spec()).unwrap();
        assert_eq!(displayed_pixels(&gpu, &blit, &photo), initial_pixels);
        app.handle(Action::HistoryOpen);
        assert!(app.history_review.shown);
        let history = app
            .history
            .timeline(&app.current.as_ref().unwrap().id, app.spec)
            .unwrap();
        for mode in ["browse", "detail", "report", "browse", "detail", "report"] {
            app.history_review.capture_mode(mode);
            app.history_review
                .sync(&app.history, app.current.as_ref().map(|p| &p.id), app.spec);
            photo.render(&gpu, &pipeline, &app.display_spec()).unwrap();
            assert_eq!(displayed_pixels(&gpu, &blit, &photo), initial_pixels);
            assert_eq!(app.spec, before_initial);
        }
        assert_eq!(
            app.history
                .timeline(&app.current.as_ref().unwrap().id, app.spec)
                .unwrap(),
            history
        );
        app.handle(Action::HistoryForget);
        assert_eq!(app.history_review.logical_bytes(), 0);
        assert_eq!(app.spec, before_initial);
        assert_eq!(app.display_spec(), EditSpec::neutral());
        app.handle(Action::SnapshotRestoreApply);
        assert_eq!(app.spec, EditSpec::neutral());
        assert_eq!(
            app.snapshot.baseline(app.current.as_ref().map(|p| &p.id)),
            Some(base)
        );
        app.handle(Action::Undo);
        assert_eq!(app.spec, before_initial);
        println!(
            "snapshot RAW={name} six GPU display roundtrips and selective restore exact; {}",
            gpu.summary()
        );
    }
}
