//! Linux 오프스크린 실제 egui/Vulkan 화면 기록. Windows 창·DPI 실기 판정을 대체하지 않는다.
use crate::*;

/// 렌더러의 실제 UI 도형·폰트·사진 텍스처를 RGBA 타깃으로 그려 PNG에 보관한다.
fn save_screen(
    ctx: &GpuContext,
    egui_ctx: &egui::Context,
    renderer: &mut egui_wgpu::Renderer,
    output: egui::FullOutput,
    size: [u32; 2],
    path: &std::path::Path,
) {
    let device = ctx.device();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("UI screenshot"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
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
    for (id, delta) in &output.textures_delta.set {
        renderer.update_texture(device, ctx.queue(), *id, delta);
    }
    let jobs = egui_ctx.tessellate(output.shapes, output.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: output.pixels_per_point,
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    let extra = renderer.update_buffers(device, ctx.queue(), &mut encoder, &jobs, &screen);
    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("UI screenshot pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.07,
                            g: 0.07,
                            b: 0.07,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            })
            .forget_lifetime();
        renderer.render(&mut pass, &jobs, &screen);
    }
    let row = (size[0] * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("UI readback"),
        size: row as u64 * size[1] as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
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
                bytes_per_row: Some(row),
                rows_per_image: Some(size[1]),
            },
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
    ctx.queue()
        .submit(extra.into_iter().chain(Some(encoder.finish())));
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
    let mapped = buffer.slice(..).get_mapped_range();
    let rgba = mapped
        .chunks(row as usize)
        .flat_map(|r| r[..size[0] as usize * 4].iter().copied())
        .collect();
    drop(mapped);
    buffer.unmap();
    export::write(
        path,
        library::Pixels {
            width: size[0],
            height: size[1],
            rgba,
        },
        &export::Options {
            format: export::Format::Png,
            ..Default::default()
        },
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    for id in output.textures_delta.free {
        renderer.free_texture(&id);
    }
}

/// 캡처할 (논리 폭, 논리 높이, 배율) 목록. `PHOTO_UI_CAPTURE_SIZES=ref`는 기준 화면 행렬
/// ([`theme::REFERENCE_SCREENS`], ADR-0154)을, `1920x1080@1.25,…`는 Windows식 물리 해상도·배율 목록을 쓴다.
fn capture_sizes(default: &[(u32, u32, f32)]) -> Vec<(u32, u32, f32)> {
    let Ok(sizes) = std::env::var("PHOTO_UI_CAPTURE_SIZES") else {
        return default.to_vec();
    };
    if sizes.trim() == "ref" {
        return theme::REFERENCE_SCREENS
            .iter()
            .map(|screen| screen.logical())
            .collect();
    }
    sizes
        .split(',')
        .map(|item| {
            let (size, scale) = item.trim().split_once('@').unwrap_or((item.trim(), "1"));
            let (width, height) = size.split_once('x').expect("WxH@배율 형식");
            let scale: f32 = scale.parse().expect("배율 숫자");
            theme::Screen {
                name: "",
                width: width.parse().expect("폭 숫자"),
                height: height.parse().expect("높이 숫자"),
                scale,
            }
            .logical()
        })
        .collect()
}

/// 같은 DJI 사진·12장 fixture·화면 크기를 전후 비교한다. 경로가 지정된 명시 실행만 파일을 쓴다.
#[test]
#[ignore = "PHOTO_UI_CAPTURE_DIR를 지정해 Linux Vulkan 오프스크린 화면 기록"]
fn capture_workspaces() {
    let directory =
        PathBuf::from(std::env::var("PHOTO_UI_CAPTURE_DIR").expect("화면 출력 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let gpu = GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = DevelopPipeline::new(&gpu);
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    let frame = Arc::new(decode(&source).unwrap());
    let mut photo = OpenPhoto::build(&gpu, &pipeline, source, frame.clone(), 1000).unwrap();
    let mut spec = EditSpec::neutral();
    if std::env::var("PHOTO_UI_CAPTURE_WORKSPACE").is_ok_and(|name| name.starts_with("lens")) {
        spec.set_lens(photo_core::lens::Lens::new([0.2, 0.4, 0.6, 1.0, 1.0, 0.5]).unwrap());
    }
    if std::env::var("PHOTO_UI_CAPTURE_WORKSPACE").is_ok_and(|name| name.starts_with("sharpen")) {
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 2.0, 0.01]).unwrap());
    }
    if std::env::var("PHOTO_UI_CAPTURE_WORKSPACE").is_ok_and(|name| name.starts_with("denoise")) {
        spec.set_denoise(photo_core::denoise::Denoise::new([0.65, 0.8, 0.4]).unwrap());
    }
    let pixels = render::preview(&gpu, &pipeline, &frame, &spec, 1600).unwrap();
    // 캡처는 아래 CPU 표시 픽셀을 별도로 준비했으므로 그 성공 명세를 패널에도 전달한다.
    photo.rendered_spec = Some(spec);
    photo.histogram = Some((
        spec,
        photo_core::histogram::Histogram::from_rgba(&pixels.rgba).unwrap(),
    ));
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = photo_catalog::Catalog::open(&dir.path().join("fixture.sqlite")).unwrap();
    let count = if std::env::var("PHOTO_UI_CAPTURE_WORKSPACE")
        .is_ok_and(|names| names.contains("library-page"))
    {
        101
    } else {
        12
    };
    let photos: Vec<_> = (0..count)
        .map(|i| {
            let path = dir.path().join(format!("IMG_{i:03}.DNG"));
            std::fs::write(&path, b"fixture").unwrap();
            catalog
                .register(
                    &path,
                    &photo_catalog::PhotoMetadata {
                        make: "DJI".into(),
                        model: "FC6310".into(),
                        width: 5472,
                        height: 3648,
                        ..Default::default()
                    },
                )
                .unwrap()
        })
        .collect();
    for (width, height, ppp) in capture_sizes(&[
        (1920, 1080, 1.0),
        (1440, 900, 1.0),
        (800, 600, 1.0),
        (800, 600, 1.5),
        (800, 600, 2.0),
    ]) {
        for workspace in [
            "library",
            "keyboard-help",
            "commands",
            "library-empty",
            "library-search",
            "library-importing",
            "library-scale",
            "library-page",
            "library-compare",
            "mask",
            "library-resume",
            "library-sources",
            "library-loupe",
            "develop",
            "crop",
            "lens",
            "lens-precision",
            "denoise",
            "sharpen",
            "sharpen-precision",
            "denoise-precision",
            "export",
            "export-tiff",
            "source-preparing",
            "source-failure",
            "export-results",
            "export-retry",
            "presets",
            "preset-recent",
            "preset-user",
            "preset-user-recent",
            "preset-user-empty",
            "batch-review",
            "batch-user-review",
            "batch-copy-review",
            "batch-result",
            "batch-history",
            "bundle-backup",
            "bundle-restore",
            "relink-mapping",
            "relink-review",
            "xmp-review",
            "xmp-result",
            "xmp-rebuild-review",
            "xmp-rebuild-result",
            "integrity-review",
            "preset-transfer",
            "preset-transfer-import",
            "precision",
            "curve",
            "replay",
            "replay-before",
        ] {
            // 같은 RAW·명세를 사용하는 화면 목록은 쉼표로 묶어 GPU 준비를 재사용한다.
            if std::env::var("PHOTO_UI_CAPTURE_WORKSPACE")
                .is_ok_and(|names| !names.split(',').any(|name| name.trim() == workspace))
            {
                continue;
            }
            let strength = if workspace == "preset-user-recent" {
                37
            } else {
                65
            };
            let candidate = photo_core::preset::BUILT_INS[3]
                .apply(&spec, strength)
                .unwrap();
            let shown = if workspace.starts_with("preset") || workspace == "replay" {
                candidate
            } else {
                spec
            };
            let pixels = render::preview(&gpu, &pipeline, &frame, &shown, 1600).unwrap();
            let mut batch_state = crate::batch_review::State::default();
            if workspace.starts_with("batch") && workspace != "batch-history" {
                let source = if workspace == "batch-user-review" {
                    crate::batch_review::Source::User {
                        definition: crate::user_presets::Definition::capture(
                            "나의 촬영 색감".into(),
                            [true; 3],
                            &candidate,
                        ),
                        strength: 37,
                    }
                } else if workspace == "batch-copy-review" {
                    crate::batch_review::Source::Clipboard {
                        spec: Box::new({
                            let mut copied = candidate;
                            assert!(copied.set_adjustments([0.2, -0.1, 0.05, 0.1, 0.95, 0.9, 2.5]));
                            copied
                        }),
                        name: "IMG_000.DNG".into(),
                        groups: photo_core::copy_edits::CopyGroups {
                            crop: true,
                            ..Default::default()
                        },
                    }
                } else {
                    crate::batch_review::Source::BuiltIn {
                        index: 3,
                        strength: 37,
                    }
                };
                let saves: Vec<_> = photos
                    .iter()
                    .take(2)
                    .map(|photo| crate::library::Save {
                        journal: None,
                        operation: None,
                        photo: photo.clone(),
                        spec: source.apply(&photo.spec).unwrap(),
                        selection: photo.selection.clone(),
                    })
                    .collect();
                batch_state.shown = true;
                if workspace == "batch-result" {
                    batch_state.report=Some(crate::batch_review::Report {source:Some(source),photos:vec![photos[0].clone()],failed:vec![crate::batch_review::Failure {photo:photos[1].clone(),error:"검토 뒤 다른 저장이 있어 적용하지 않았습니다. 최신 기준으로 다시 검토하세요.".into()}]});
                } else {
                    batch_state.review = Some(crate::batch_review::Review {
                        source,
                        saves,
                        includes_unsaved: workspace == "batch-user-review",
                    });
                }
            }
            let mut history_state = crate::batch_history::State::default();
            if workspace == "batch-history" {
                history_state.shown = true;
                history_state.entries = vec![crate::batch_history::Entry {
                    id: "capture-history".into(),
                    created_unix_ms: 1_788_710_400_000,
                    source: crate::batch_history::Source::Clipboard {
                        name: "IMG_000.DNG".into(),
                        groups: [true, true, true, false],
                        lens: false,
                        denoise: false,
                        sharpen: false,
                        masks: false,
                    },
                    items: vec![
                        crate::batch_history::Item {
                            photo_id: photos[0].id.as_str().into(),
                            outcome: crate::batch_history::Outcome::Success,
                            before_revision: 0,
                            after_revision: Some(1),
                            error: None,
                        },
                        crate::batch_history::Item {
                            photo_id: photos[1].id.as_str().into(),
                            outcome: crate::batch_history::Outcome::Failure,
                            before_revision: 0,
                            after_revision: None,
                            error: Some(
                                "다른 실행의 저장과 충돌했습니다. 최신 기준으로 다시 검토하세요."
                                    .into(),
                            ),
                        },
                    ],
                }];
                history_state.locations.insert(
                    photos[0].id.as_str().into(),
                    crate::batch_history::Location::CurrentPage(1),
                );
                history_state.locations.insert(
                    photos[1].id.as_str().into(),
                    crate::batch_history::Location::OutsidePage(2),
                );
                history_state
                    .retry_selected
                    .insert(photos[1].id.as_str().into());
            }
            let mut preset_state = presets::State::default();
            if workspace.starts_with("preset") {
                preset_state.open(photos[0].id.clone(), spec);
                preset_state.preferences.toggle(3);
                preset_state.preferences.applied(3, 65);
                if workspace == "preset-recent" {
                    preset_state.tab = crate::preset_browser::Tab::Recent;
                }
                let draft = preset_state.draft.as_mut().unwrap();
                draft.choice = Some(3);
                draft.strength = 65;
                if workspace.starts_with("preset-user") || workspace.starts_with("preset-transfer")
                {
                    let definition = crate::user_presets::Definition::capture(
                        "나의 촬영 색감".into(),
                        [true; 3],
                        &photo_core::preset::BUILT_INS[3].apply(&spec, 100).unwrap(),
                    );
                    draft.choice = None;
                    draft.user = Some(definition.clone());
                    preset_state.users.open = true;
                    preset_state.users.groups = [true; 3];
                    preset_state.users.name = "나의 촬영 색감".into();
                    preset_state.users.preferences.toggle(&definition);
                    preset_state.users.preferences.applied(&definition, 37);
                    preset_state.users.definitions = vec![definition];
                    if workspace == "preset-user-recent" {
                        preset_state.users.search.tab = crate::preset_browser::Tab::Recent;
                        draft.strength = 37;
                    }
                    if workspace == "preset-user-empty" {
                        preset_state.users.search.text = "검색 결과 없음".into();
                    }
                    if workspace.starts_with("preset-transfer") {
                        preset_state.users.transfer = Some(if workspace.ends_with("import") {
                            crate::preset_transfer::Review::import(
                                crate::preset_transfer::Package::from_definitions(
                                    &preset_state.users.definitions,
                                ),
                            )
                        } else {
                            crate::preset_transfer::Review::export(&preset_state.users.definitions)
                        });
                    }
                }
            }
            let mut bundle_state = crate::catalog_bundle::State::default();
            if workspace == "bundle-backup" {
                bundle_state.begin_backup("촬영작업.sqlite".into(), 64, 100);
            } else if workspace == "bundle-restore" {
                bundle_state.begin_inspect();
                bundle_state.inspected(
                    PathBuf::from("D:/백업/catalog-work.pewb"),
                    Ok(crate::catalog_bundle::Preview {
                        created_unix_ms: 1_788_710_400_000,
                        source_catalog_name: "촬영작업.sqlite".into(),
                        files: vec![
                            (crate::catalog_bundle::Role::Catalog, 10_240_000),
                            (crate::catalog_bundle::Role::Workspace, 3_200),
                            (crate::catalog_bundle::Role::UserPresets, 12_400),
                            (crate::catalog_bundle::Role::BatchHistory, 88_000),
                        ],
                        total_bytes: 10_343_600,
                    }),
                );
            }
            let mut relink_state = crate::batch_relink::State::default();
            if workspace.starts_with("relink-") {
                let relink_rows = photos
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(index, photo)| crate::batch_relink::InventoryRow {
                        source: photo_catalog::RelinkSource {
                            id: photo.id.clone(),
                            path: PathBuf::from(format!(
                                "D:/사진 보관/2024/긴 촬영 폴더/IMG_{index:03}.DNG"
                            )),
                            byte_size: 32_000_000 + index as i64,
                            modified_stamp: "1788710400000000000".into(),
                            sha256: Some([index as u8; 32]),
                            online: false,
                        },
                        availability: crate::batch_relink::Availability::Missing,
                    })
                    .collect::<Vec<_>>();
                let inventory = crate::batch_relink::Inventory {
                    rows: relink_rows.clone(),
                    suggested_root: "D:/사진 보관".into(),
                    online: 0,
                    missing: 3,
                    changed: 0,
                    unhashed: 0,
                    ambiguous_root: false,
                };
                relink_state.open(
                    photos
                        .iter()
                        .take(2)
                        .map(|photo| photo.id.clone())
                        .collect(),
                );
                relink_state.inventoried(Ok(inventory));
                relink_state.set_new_root(PathBuf::from("E:/이동한 사진 보관"));
                if workspace == "relink-review" {
                    relink_state.reviewed(Ok(crate::batch_relink::Review {
                        mapping: crate::batch_relink::Mapping {
                            old_root: "D:/사진 보관".into(),
                            new_root: PathBuf::from("E:/이동한 사진 보관"),
                            case_sensitive: false,
                        },
                        rows: relink_rows
                            .into_iter()
                            .enumerate()
                            .map(|(index, row)| crate::batch_relink::ReviewRow {
                                source: row.source,
                                candidate: Some(PathBuf::from(format!(
                                    "E:/이동한 사진 보관/2024/긴 촬영 폴더/IMG_{index:03}.DNG"
                                ))),
                                status: match index {
                                    0 => crate::batch_relink::RowStatus::Ready,
                                    1 => crate::batch_relink::RowStatus::Missing,
                                    _ => crate::batch_relink::RowStatus::Failed,
                                },
                                detail: match index {
                                    0 => "크기와 SHA-256이 저장된 원본과 같습니다.",
                                    1 => "새 루트에 대응 파일이 없습니다.",
                                    _ => "후보 파일 읽기 권한이 없습니다.",
                                }
                                .into(),
                                proof: None,
                            })
                            .collect(),
                        verified: true,
                    }));
                }
            }
            let mut xmp_state = crate::batch_xmp::State::default();
            if matches!(workspace, "xmp-review" | "xmp-result") {
                let external = photo_catalog::xmp::State {
                    spec: candidate,
                    selection: photo_catalog::Selection {
                        rating: 5,
                        flag: 1,
                        label: "외부 선별".into(),
                    },
                    info: None,
                };
                let rows = photos
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(index, source)| {
                        let mut photo = source.clone();
                        photo.path = PathBuf::from(format!(
                            "E:/이동한 사진 보관/2024/매우 긴 촬영 폴더/IMG_{index:03}.DNG"
                        ));
                        let result = workspace == "xmp-result";
                        crate::batch_xmp::Row {
                            source: photo_catalog::XmpReviewSource { photo },
                            bytes: (index != 1).then(|| b"reviewed XMP".as_slice().into()),
                            external: (index == 0).then(|| external.clone()),
                            status: if result {
                                match index {
                                    0 => crate::batch_xmp::RowStatus::Applied,
                                    1 => crate::batch_xmp::RowStatus::Failed,
                                    _ => crate::batch_xmp::RowStatus::Damaged,
                                }
                            } else {
                                match index {
                                    0 => crate::batch_xmp::RowStatus::Different,
                                    1 => crate::batch_xmp::RowStatus::Missing,
                                    _ => crate::batch_xmp::RowStatus::Damaged,
                                }
                            },
                            differences: if index == 0 {
                                vec!["화이트 밸런스", "노출·톤", "구도", "선별"]
                            } else {
                                Vec::new()
                            },
                            choice: crate::batch_xmp::Choice::Skip,
                            detail: match (result, index) {
                                (true, 0) => "외부 소유 값을 카탈로그 정본으로 반영했고 XMP 원문은 바꾸지 않았습니다.",
                                (true, 1) => "XMP가 읽기 전용입니다. 최신 기준으로 다시 검토하세요.",
                                (_, 0) => "표시한 소유 그룹 중 사진 전체 한쪽을 선택하세요.",
                                (_, 1) => "카탈로그 유지를 선택하면 새 sidecar를 만듭니다.",
                                _ => "XMP XML 오류: 문서가 닫히지 않았습니다.",
                            }
                            .into(),
                            backup: None,
                        }
                    })
                    .collect();
                xmp_state.inventoried(Ok(crate::batch_xmp::Review { page: None, rows }));
            }
            let mut rebuild_state = crate::xmp_rebuild::State::default();
            if workspace.starts_with("xmp-rebuild-") {
                let result = workspace == "xmp-rebuild-result";
                let rows = photos
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(index, source)| {
                        let mut photo = source.clone();
                        photo.path = PathBuf::from(format!(
                            "E:/이동한 사진 보관/2024/매우 긴 촬영 폴더/IMG_{index:03}.DNG"
                        ));
                        crate::xmp_rebuild::Row {
                            source: photo_catalog::XmpRebuildSource {
                                photo,
                                baseline: None,
                                synced_revision: None,
                                raw_byte_size: 32_000_000 + index as i64,
                                raw_modified_stamp: "1788710400000000000".into(),
                            },
                            reviewed: None,
                            status: if result {
                                match index {
                                    0 => crate::xmp_rebuild::RowStatus::Rebuilt,
                                    1 => crate::xmp_rebuild::RowStatus::Failed,
                                    _ => crate::xmp_rebuild::RowStatus::Cancelled,
                                }
                            } else {
                                match index {
                                    0 => crate::xmp_rebuild::RowStatus::Missing,
                                    1 => crate::xmp_rebuild::RowStatus::Pending,
                                    _ => crate::xmp_rebuild::RowStatus::Conflict,
                                }
                            },
                            plan: match index {
                                0 => crate::xmp_rebuild::WritePlan::Create,
                                1 => crate::xmp_rebuild::WritePlan::UpdateOwned,
                                _ => crate::xmp_rebuild::WritePlan::Excluded,
                            },
                            included: !result && index < 2,
                            detail: match (result, index) {
                                (true, 0) => "공개 파일을 재파싱해 DB 소유 값과 정확히 대조했습니다.",
                                (true, 1) => "검토 뒤 외부 writer가 XMP를 변경했습니다. 최신 기준으로 재계획하세요.",
                                (true, _) => "취소 전에 시작하지 않아 DB와 XMP를 바꾸지 않았습니다.",
                                (false, 0) => "저장된 기준 원문의 비소유 속성을 보존해 새 sidecar를 만듭니다.",
                                (false, 1) => "현재 원문의 비소유 범위를 보존하고 DB 소유 값만 갱신합니다.",
                                _ => "기존 XMP 충돌은 사진별 일괄 검토에서 승자를 선택해야 합니다.",
                            }
                            .into(),
                            backup: None,
                        }
                    })
                    .collect();
                rebuild_state.inventoried(Ok(crate::xmp_rebuild::Review { page: None, rows }));
            }
            let mut integrity_state = crate::integrity::State::default();
            if workspace == "integrity-review" {
                integrity_state.open(Vec::new());
                integrity_state.inspected(Ok(crate::integrity::Report {
                    version: 1,
                    generated_unix_ms: 0,
                    scope: "all".into(),
                    database: crate::integrity::DatabaseSummary {
                        check: "quick".into(),
                        healthy: false,
                        schema_version: 6,
                        photos: 50_000,
                        missing_required_rows: 0,
                        foreign_key_errors: 0,
                        mask_raster_rows: 0,
                        mask_raster_invalid: 0,
                        mask_raster_unreferenced: 0,
                        mask_raster_unreferenced_bytes: 0,
                        mask_raster_cleanup_blocked: false,
                        issues: Vec::new(),
                        issues_truncated: false,
                        scope_token: "0123456789abcdef".repeat(4),
                    },
                    raw_counts: [9_970, 12, 5, 11, 2],
                    xmp_counts: [9_940, 20, 18, 17, 5],
                    attachments: vec![crate::integrity::Attachment {
                        role: "thumbnail_cache".into(),
                        present: true,
                        healthy: false,
                        bytes: 58_720_256,
                        entries: 0,
                        detail: "체크섬이 손상된 캐시 행 · 정본은 정상".into(),
                    }],
                    findings: photos
                        .iter()
                        .enumerate()
                        .map(|(index, photo)| crate::integrity::Finding {
                            photo_id: photo.id.as_str().into(),
                            raw: if index % 2 == 0 {
                                crate::integrity::RawStatus::Missing
                            } else {
                                crate::integrity::RawStatus::StampChanged
                            },
                            xmp: if index % 2 == 0 {
                                crate::integrity::XmpStatus::Missing
                            } else {
                                crate::integrity::XmpStatus::Conflict
                            },
                            detail: "경로 없이 안정 ID로 기록한 제한 경고".into(),
                        })
                        .collect(),
                    findings_omitted: 35,
                    next_actions: vec![
                        "2. 원본 연결 확인 또는 원본 루트 일괄 재연결".into(),
                        "3. 충돌·손상 XMP를 사진별 검토".into(),
                        "4. 카탈로그 정본에서 XMP 재구축".into(),
                    ],
                }));
            }
            if workspace == "precision"
                || workspace == "curve"
                || workspace.starts_with("replay")
                || workspace == "lens-precision"
                || workspace == "denoise-precision"
                || workspace == "sharpen-precision"
            {
                preset_state.precision(photos[0].id.clone(), spec);
                let edit = preset_state.precision.as_mut().unwrap();
                edit.values = photo_core::preset::Field::all()
                    .map(|f| f.value(&candidate).unwrap().to_string())
                    .collect();
                edit.changes_only = true;
                if workspace == "sharpen-precision" {
                    edit.group = crate::precision::Group::Sharpen;
                    edit.changes_only = false;
                }
                if workspace == "denoise-precision" {
                    edit.group = crate::precision::Group::Denoise;
                    edit.changes_only = false;
                }
                if workspace == "lens-precision" {
                    edit.group = crate::precision::Group::Lens;
                    edit.changes_only = false;
                }
                if workspace.starts_with("replay") {
                    edit.preview = true;
                    edit.before = workspace == "replay-before";
                    edit.replay = Some(crate::replay::Proof {
                        photo: photos[0].clone(),
                        record: crate::replay::Record::new(
                            &candidate,
                            &gpu.summary(),
                            &export::Options {
                                format: export::Format::Png,
                                long_edge: 320,
                                ..Default::default()
                            },
                        ),
                    });
                    edit.replay_note = Some(
                        "원본 SHA-256 일치 · 별도 카탈로그
기록: NVIDIA GeForce GTX 1070 / Vulkan · Png / 품질 90 / 긴 변 320
현재: NVIDIA GeForce GTX 1070 / Vulkan · Jpeg / 품질 90 / 긴 변 0
출력 조건 재사용을 선택하면 반영·저장 뒤 출력 창이 열립니다."
                            .into(),
                    );
                }
                if workspace == "curve" {
                    edit.group = precision::Group::Curve;
                    edit.changes_only = false;
                    edit.curve.enabled = true;
                    edit.curve.values[16][0] = "33000".into();
                }
            }
            let egui_ctx = egui::Context::default();
            fonts::install_korean(&egui_ctx).expect("한글 폰트 필요");
            egui_ctx.set_pixels_per_point(ppp);
            if std::env::var_os("PHOTO_UI_CAPTURE_RESUME").is_some() {
                crate::workspace_ui::Preferences {
                    panel_width: 400.0,
                    filmstrip: false,
                    category: 2,
                    batch_tools: false,
                    ..Default::default()
                }
                .apply(&egui_ctx);
                egui_ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("workspace-status-details"), true);
                    d.insert_temp(egui::Id::new("preview-recovery-enabled"), true);
                });
            }
            let texture = egui_ctx.load_texture(
                "photo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [pixels.width as usize, pixels.height as usize],
                    &pixels.rgba,
                ),
                egui::TextureOptions::LINEAR,
            );
            let mut renderer = egui_wgpu::Renderer::new(
                gpu.device(),
                wgpu::TextureFormat::Rgba8Unorm,
                egui_wgpu::RendererOptions::default(),
            );
            let mut grid = grid::Grid::default();
            grid.page(0, 12, photos.clone());
            grid.selected = photos.iter().take(2).map(|p| p.id.clone()).collect();
            let plan = export::plan(
                photos.iter().take(2).cloned().collect(),
                dir.path(),
                &export::Options {
                    format: if workspace == "export-tiff" {
                        export::Format::Tiff16
                    } else {
                        export::Format::Jpeg
                    },
                    ..Default::default()
                },
            )
            .unwrap();
            for p in &photos {
                grid.thumbnail(
                    &egui_ctx,
                    p.id.clone(),
                    p.revision,
                    Ok((
                        library::Pixels {
                            width: pixels.width,
                            height: pixels.height,
                            rgba: pixels.rgba.clone(),
                        },
                        false,
                    )),
                );
            }
            if matches!(
                workspace,
                "library-empty" | "library-search" | "library-importing"
            ) {
                grid.page(0, 0, vec![]);
                if workspace == "library-search" {
                    grid.restore_filter(photo_catalog::Filter {
                        rating_min: 5,
                        ..Default::default()
                    });
                }
                grid.importing = workspace == "library-importing";
            }
            if workspace == "library-scale" {
                grid.total = 50_000;
                grid.restore_filter(photo_catalog::Filter {
                    sort: photo_catalog::SortKey::Captured,
                    descending: true,
                    text: "가을 촬영 긴 검색어".into(),
                    rating_min: 3,
                    flag: Some(1),
                    label: Some("검토".into()),
                    date_from: "2024-09-01".into(),
                    date_to: "2024-11-30".into(),
                    iso_min: 400,
                    iso_max: 3200,
                    lens: "Prime 35mm".into(),
                    source: photo_catalog::Source::All,
                });
            }
            if workspace.starts_with("library") {
                let root = dir.path().to_string_lossy().into_owned();
                let sep = std::path::MAIN_SEPARATOR;
                let folder = |tail: &str| format!("{root}{sep}{tail}");
                let sources = photo_catalog::Sources {
                    total: 1_284,
                    imports: vec![
                        photo_catalog::ImportSummary {
                            id: 3,
                            root: dir.path().join("2026-09-25 제주"),
                            started_ms: 1_790_300_000_000,
                            finished_ms: Some(1_790_300_060_000),
                            legacy: false,
                            photos: 12,
                        },
                        photo_catalog::ImportSummary {
                            id: 2,
                            root: dir.path().join("2026-08 여름휴가"),
                            started_ms: 1_787_000_000_000,
                            finished_ms: Some(1_787_000_300_000),
                            legacy: false,
                            photos: 842,
                        },
                        photo_catalog::ImportSummary {
                            id: 1,
                            root: PathBuf::new(),
                            started_ms: 1_780_000_000_000,
                            finished_ms: Some(1_780_000_000_000),
                            legacy: true,
                            photos: 430,
                        },
                    ],
                    folders: vec![
                        photo_catalog::FolderSummary {
                            path: folder(&format!("2026-08 여름휴가{sep}")),
                            photos: 402,
                        },
                        photo_catalog::FolderSummary {
                            path: folder(&format!("2026-08 여름휴가{sep}둘째날{sep}")),
                            photos: 440,
                        },
                        photo_catalog::FolderSummary {
                            path: folder(&format!("2026-09-25 제주{sep}")),
                            photos: 12,
                        },
                        photo_catalog::FolderSummary {
                            path: folder(&format!("예전 사진{sep}")),
                            photos: 430,
                        },
                    ],
                    folders_truncated: false,
                    collections: vec![
                        photo_catalog::CollectionSummary {
                            id: 3,
                            name: photo_catalog::QUICK_COLLECTION_NAME.into(),
                            photos: 5,
                            quick: true,
                        },
                        photo_catalog::CollectionSummary {
                            id: 1,
                            name: "인화할 사진".into(),
                            photos: 24,
                            quick: false,
                        },
                        photo_catalog::CollectionSummary {
                            id: 2,
                            name: "포트폴리오".into(),
                            photos: 61,
                            quick: false,
                        },
                    ],
                    smart: vec![photo_catalog::SmartCollectionSummary {
                        id: 1,
                        name: "별 4개 이상 · 선택".into(),
                        filter: crate::workspace::encode_smart_filter(&photo_catalog::Filter {
                            rating_min: 4,
                            flag: Some(1),
                            ..Default::default()
                        }),
                    }],
                };
                if workspace == "library-sources" {
                    grid.sources_open = Some(true);
                    grid.restore_filter(photo_catalog::Filter {
                        source: photo_catalog::Source::Import(3),
                        ..Default::default()
                    });
                }
                let current = grid.filter.source.clone();
                grid.sources.receive(Ok(sources), &current);
            }
            if workspace == "library-resume" {
                grid.total = 50_000;
                grid.resume_import = Some(photo_catalog::ImportCheckpoint {
                    root: dir.path().to_path_buf(),
                    attempt: 2,
                    processed: 18_432,
                    imported: 18_420,
                    failed: 12,
                    discovered: Some(50_000),
                    last_error: Some("읽을 수 없는 RAW 12장".into()),
                    completed: false,
                    import_id: None,
                });
                grid.progress = "가져오기 중단 · 1차 시도 · 확인 18432장 · 남음 31568장".into();
            }
            if workspace == "library-page" {
                grid.page(0, 101, photos.iter().take(100).cloned().collect());
            }
            if workspace == "library-loupe" {
                grid.query_pending = false;
                grid.captured_loupe(
                    &egui_ctx,
                    &photo_catalog::cache::Image {
                        width: pixels.width,
                        height: pixels.height,
                        rgba: pixels.rgba.clone(),
                        camera: false,
                    },
                );
            }
            let mut comparison = if workspace == "library-compare" {
                let mut alternate = spec;
                alternate.set_exposure_ev(-1.0);
                let candidate = render::preview(&gpu, &pipeline, &frame, &alternate, 1600).unwrap();
                Some(crate::photo_compare::Compare::captured(
                    &egui_ctx,
                    photos[0].clone(),
                    photos[1].clone(),
                    [
                        photo_catalog::cache::Image {
                            width: pixels.width,
                            height: pixels.height,
                            rgba: pixels.rgba.clone(),
                            camera: false,
                        },
                        photo_catalog::cache::Image {
                            width: candidate.width,
                            height: candidate.height,
                            rgba: candidate.rgba,
                            camera: false,
                        },
                    ],
                ))
            } else {
                None
            };
            let mut spec = spec;
            if workspace == "mask" {
                let mut masks = spec.masks();
                masks.0[0] = photo_core::masks::Mask::new(1).unwrap();
                spec.set_masks(masks);
                let a = &frame.metadata.active_area;
                mask_editor::set_sensor_size(&egui_ctx, (a.width, a.height));
                develop_tools::open(&egui_ctx, 5);
            }
            if workspace == "crop" {
                composition::publish(
                    &egui_ctx,
                    spec,
                    composition::sample(library::Pixels {
                        width: pixels.width,
                        height: pixels.height,
                        rgba: pixels.rgba.clone(),
                    }),
                );
                spec.set_adjustments([0.0, 0.0, 0.1, 0.1, 0.9, 0.9, 12.0]);
            }
            let mut selection = photo_catalog::Selection::default();
            let mut path = String::new();
            let mut band = 0;
            if ["sharpen", "denoise"].contains(&workspace) {
                egui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("adjustment-category"), 2usize));
            } else if workspace == "lens" || workspace == "crop" {
                egui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("adjustment-category"), 3usize));
            }
            let lens_scroll = std::env::var("PHOTO_UI_CAPTURE_SCROLL")
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(if workspace == "sharpen" { 250.0 } else { 0.0 });
            for pass in 0..6 {
                let output = egui_ctx.run(
                    egui::RawInput {
                        time: Some(pass as f64 * 0.25),
                        events: if pass == 2
                            && (workspace.starts_with("lens")
                                || workspace.starts_with("denoise")
                                || workspace.starts_with("sharpen"))
                            && lens_scroll > 0.0
                        {
                            vec![
                                egui::Event::PointerMoved(egui::pos2(
                                    if workspace.ends_with("-precision") {
                                        width as f32 / 2.0
                                    } else {
                                        width as f32 - 140.0
                                    },
                                    300.0,
                                )),
                                egui::Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    delta: egui::vec2(0.0, -lens_scroll),
                                    modifiers: egui::Modifiers::default(),
                                },
                            ]
                        } else {
                            vec![]
                        },
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32, height as f32),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        if workspace == "source-preparing" {
                            ctx.data_mut(|data| {
                                data.insert_temp(egui::Id::new("source-preparing"), true);
                                data.insert_temp(egui::Id::new("source-navigation"), true);
                                data.insert_temp(egui::Id::new("workspace-activity"), "작업 처리 중".to_owned());
                            });
                        }
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("preset-panel-open"),
                                workspace.starts_with("preset") || workspace.starts_with("replay"),
                            )
                        });
                        ui(
                            ctx,
                            &mut spec,
                            &mut path,
                            if grid.photos.is_empty() {
                                None
                            } else {
                                Some(&photo)
                            },
                            if workspace == "source-preparing" { "RAW 디코딩 · 0.8초 · 기존 사진 유지" }
                            else if workspace == "source-failure" { "원본 파일을 읽을 수 없습니다. 연결을 확인하고 다시 열어 주세요." }
                            else if grid.photos.is_empty() {
                                "사진을 열어 시작하세요"
                            } else {
                                "저장됨"
                            },
                            workspace == "source-failure",
                            &mut band,
                            workspace == "source-preparing",
                            !workspace.starts_with("library"),
                            &mut selection,
                            None,
                        );
                        preset_state.panel(ctx, 2, false);
                        preset_state.precision_ui(ctx, false);
                        if !grid.selected.is_empty() {
                            workflow::bar(
                                ctx,
                                "IMG_000.DNG",
                                &mut photo_core::copy_edits::CopyGroups::default(),
                                workflow::BarContext {
                                    selected: grid.selected.len(),
                                    can_paste: true,
                                    undo_count: 1,
                                    has_result: batch_state.report.is_some(),
                                    has_history: workspace == "batch-history",
                                    busy: workspace == "export",
                                },
                            );
                        }
                        if workspace.starts_with("library") {
                            grid.ui(ctx, None, false);
                        } else {
                            if crate::workspace_ui::filmstrip_visible(ctx) {
                                grid.filmstrip(ctx, None, workspace == "source-preparing", Some(&photos[0].id));
                            }
                            if workspace == "crop" {
                                let painter = ctx.layer_painter(egui::LayerId::background());
                                let image = painter.add(egui::Shape::Noop);
                                view::crop_canvas(ctx, &mut spec, (pixels.width, pixels.height), "capture", true);
                                painter.set(image, egui::Shape::image(texture.id(), view::crop_image_rect(ctx).unwrap(),
                                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE));
                            } else {
                            egui::CentralPanel::default().frame(egui::Frame::NONE).show(
                                ctx,
                                |ui| {
                                    let area = ui.available_rect_before_wrap();
                                    let rect = view::ViewState::default().rect(
                                        area,
                                        (pixels.width, pixels.height),
                                        1.0,
                                    );
                                    ui.painter().image(
                                        texture.id(),
                                        rect,
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                },
                            );
                        }
                        }
                        if workspace == "keyboard-help" {
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("keyboard-help"), true));
                            workspace_keyboard::begin(ctx, false);
                            workspace_keyboard::help(ctx, true);
                        }
                        if workspace == "commands" {
                            command_palette::open(ctx);
                            command_palette::ui(ctx, command_palette::Availability { photo: true, developing: true, selected: true, ..Default::default() });
                        }
                        if let Some(compare)=comparison.as_mut() {egui::CentralPanel::default().show(ctx,|ui| {compare.ui(ui,&photos,None,false);});}
                        batch_state.ui(ctx, false, 1);
                        history_state.ui(ctx, false);
                        bundle_state.ui(ctx);
                        relink_state.ui(ctx);
                        xmp_state.ui(ctx);
                        rebuild_state.ui(ctx);
                        integrity_state.ui(ctx);
                        if workspace == "source-failure" {
                            let mut source = crate::source_navigation::State::default();
                            source.begin(PathBuf::from("Sony_A4_owner_sample.ARW"), None, false);
                            source.fail("원본 파일을 읽을 수 없습니다. 드라이브 연결을 확인한 뒤 다시 열어 주세요.".into());
                            source.ui(ctx, false);
                        }
                        if workspace == "export-results" || workspace == "export-retry" {
                            let rows: Vec<_> = (0..100).map(|index| {
                                crate::export_queue::Row {
                                    item: export::Item { photo: photos[index % photos.len()].clone(), destination: dir.path().join(format!("IMG_{index:03}_edited.png")), options: export::Options { format: export::Format::Png, long_edge: 1600, ..Default::default() } },
                                    status: match index % 3 { 0 => crate::export_queue::Status::Succeeded, 1 => crate::export_queue::Status::Failed("같은 이름의 파일이 있습니다. 새 출력에서 파일명/폴더를 바꾸세요.".into()), _ => crate::export_queue::Status::Canceled },
                                }
                            }).collect();
                            egui::Window::new(if workspace == "export-results" { "출력 진행" } else { "출력 재시도 검토" }).default_pos(egui::pos2(20.,50.)).default_width(440.).max_width(520.).show(ctx, |ui| {
                                if workspace == "export-results" {
                                    ui.label("출력 67/100 · 실패33 · 취소33 · 종료");
                                    let _ = ui.button("실패·취소 항목 재검토");
                                    let _ = ui.button("기록 닫기");
                                    crate::export_queue::results_ui(ui, &rows);
                                } else {
                                    let mut review: Vec<_> = rows.into_iter().filter(|row| row.status.retryable()).map(|row| crate::export_queue::RetryRow { ready: Some(row.item.clone()), original: row.item, selected: true, note: "현재 저장된 보정·원본·목적지 확인 완료".into() }).collect();
                                    crate::export_queue::review_ui(ui, &mut review);
                                }
                            });
                        }
                        if workspace == "export" || workspace == "export-tiff" {
                            theme::export_dialog(
                                ctx,
                                &photos[..2],
                                &mut export::Options {
                                    format: if workspace == "export-tiff" {
                                        export::Format::Tiff16
                                    } else {
                                        export::Format::Jpeg
                                    },
                                    ..Default::default()
                                },
                                theme::ExportContext {
                                    presets: &[],
                                    directory: Some(dir.path()),
                                    recent: Some(dir.path()),
                                    plan: Some(&Ok(export::Plan {
                                        items: plan.items.clone(),
                                        conflicts: Vec::new(),
                                    })),
                                    pending: false,
                                    from_checks: true,
                                },
                                false,
                            );
                        }
                    },
                );
                if pass == 5 {
                    println!(
                        "capture {workspace} {width}x{height}@{ppp}: available={:?}",
                        egui_ctx.available_rect()
                    );
                }
                let path = directory.join(format!("{workspace}-{width}x{height}-{ppp}.png"));
                let temp = dir
                    .path()
                    .join(format!("warm-{workspace}-{width}-{ppp}-{pass}.png"));
                save_screen(
                    &gpu,
                    &egui_ctx,
                    &mut renderer,
                    output,
                    [(width as f32 * ppp) as u32, (height as f32 * ppp) as u32],
                    if pass == 5 { &path } else { &temp },
                );
            }
        }
    }
}

/// 새 비모달 분석 창과 고정 오류 행을 최소 창/배율별 실제 Vulkan 화면으로 보관한다.
#[test]
#[ignore = "PHOTO_UI_CAPTURE_DIR 지정 분석 검토 화면 기록"]
fn capture_analysis_review() {
    let directory =
        PathBuf::from(std::env::var("PHOTO_UI_CAPTURE_DIR").expect("화면 출력 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let gpu = GpuContext::for_tests().expect("실제 GPU 필요");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.raw");
    std::fs::write(&path, b"raw").unwrap();
    let photo = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite"))
        .unwrap()
        .register(&path, &Default::default())
        .unwrap();
    let look = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
        [((i as f32 / 32.).sqrt() * 65535.).round() as u16; 3]
    }))
    .unwrap();
    for (width, height, ppp) in [(800, 600, 1.), (1280, 800, 1.), (800, 600, 2.)] {
        for mode in ["pending", "review", "failed"] {
            let ctx = egui::Context::default();
            fonts::install_korean(&ctx).unwrap();
            ctx.set_pixels_per_point(ppp);
            let mut state = camera_analysis::State::default();
            let generation = state.begin(photo.clone(), photo.spec, photo.selection.clone());
            if mode != "pending" {
                state.receive(
                    generation,
                    Some(&photo),
                    photo.spec,
                    &photo.selection,
                    if mode == "review" {
                        Ok(photo_core::camera_look::LookEstimate {
                            look,
                            error_before: 25.,
                            error_after: 4.,
                            diagnostics: Default::default(),
                        })
                    } else {
                        Err("카메라 JPEG를 읽을 수 없습니다. 기존 편집은 유지했습니다.".into())
                    },
                );
            }
            let mut renderer = egui_wgpu::Renderer::new(
                gpu.device(),
                wgpu::TextureFormat::Rgba8Unorm,
                Default::default(),
            );
            for pass in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        time: Some(pass as f64 * 0.25),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32, height as f32),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.heading("분석 중에도 편집·저장 가능");
                            let (plot, _) = histogram_ui(ui, None);
                            histogram_status_ui(
                                ui,
                                (mode == "failed")
                                    .then_some("히스토그램 계산 실패 · 다시 계산할 수 있습니다."),
                                plot.rect,
                            );
                            ui.label("노출 · 현재 편집값은 유지됩니다.");
                        });
                        let _ = state.ui(ctx);
                    },
                );
                let file = if pass == 2 {
                    directory.join(format!("analysis-{mode}-{width}x{height}-{ppp}.png"))
                } else {
                    dir.path()
                        .join(format!("warm-{mode}-{width}-{height}-{ppp}-{pass}.png"))
                };
                save_screen(
                    &gpu,
                    &ctx,
                    &mut renderer,
                    output,
                    [(width as f32 * ppp) as u32, (height as f32 * ppp) as u32],
                    &file,
                );
            }
        }
    }
}

/// 일괄 XMP의 실제 진행/부분 결과를 최소 창과 배율별 Vulkan 화면으로 보관한다.
#[test]
#[ignore = "PHOTO_UI_CAPTURE_DIR 지정 일괄 XMP 화면 기록"]
fn capture_incremental_xmp() {
    let directory = PathBuf::from(std::env::var("PHOTO_UI_CAPTURE_DIR").expect("화면 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let gpu = GpuContext::for_tests().expect("실제 GPU 필요");
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
    let mut ids = Vec::new();
    for i in 0..3 {
        let raw = dir.path().join(format!("IMG_{i}.DNG"));
        std::fs::write(&raw, format!("raw-{i}")).unwrap();
        ids.push(catalog.register(&raw, &Default::default()).unwrap().id);
    }
    for (width, height, ppp) in [(800, 600, 1.), (1280, 800, 1.5), (800, 600, 2.)] {
        for mode in [
            "rebuild-pending",
            "rebuild-result",
            "reconcile-pending",
            "reconcile-result",
        ] {
            let ctx = egui::Context::default();
            fonts::install_korean(&ctx).unwrap();
            theme::install(&ctx);
            ctx.set_pixels_per_point(ppp);
            let pending = mode.ends_with("pending");
            let rebuilding = mode.starts_with("rebuild");
            let mut rebuild = xmp_rebuild::State::default();
            let mut reconcile = batch_xmp::State::default();
            if rebuilding {
                let mut review =
                    xmp_rebuild::inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false)
                        .unwrap();
                for (i, row) in review.rows.iter_mut().enumerate() {
                    row.status = [
                        xmp_rebuild::RowStatus::Rebuilt,
                        xmp_rebuild::RowStatus::Failed,
                        xmp_rebuild::RowStatus::Cancelled,
                    ][i];
                    row.detail = [
                        "공개 파일과 정본 대조 완료",
                        "외부 XMP 변경: 최신 기준으로 다시 검토하세요.",
                        "시작 전에 취소하여 원본과 편집을 유지했습니다.",
                    ][i]
                        .into();
                }
                review.page = Some(photo_catalog::XmpReviewPage {
                    change_token: [0, 0],
                    after: None,
                    next: review.rows.last().map(|row| row.source.photo.id.clone()),
                    total: 103,
                    remaining: 100,
                    limit: 100,
                });
                rebuild.open(Vec::new());
                rebuild.inventoried(Ok(review.clone()));
                if !pending {
                    rebuild.finished(Ok(xmp_rebuild::Outcome {
                        review,
                        photos: Vec::new(),
                    }));
                }
                rebuild.pending = pending;
                rebuild.progress = pending.then_some(library::XmpApplyProgress {
                    rebuild: true,
                    total: 10_000,
                    completed: 38,
                    succeeded: 36,
                    failed: 1,
                    cancelled: 1,
                    preparing: true,
                });
            } else {
                let mut review =
                    batch_xmp::inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| {
                        false
                    })
                    .unwrap();
                for (i, row) in review.rows.iter_mut().enumerate() {
                    row.status = [
                        batch_xmp::RowStatus::Applied,
                        batch_xmp::RowStatus::Failed,
                        batch_xmp::RowStatus::Cancelled,
                    ][i];
                    row.detail = [
                        "사진별 DB와 XMP 반영 완료",
                        "외부 변경을 보존했습니다. 다시 검토하세요.",
                        "취소: DB 선택 뒤 미공개 XMP는 pending으로 복구합니다.",
                    ][i]
                        .into();
                }
                review.page = Some(photo_catalog::XmpReviewPage {
                    change_token: [0, 0],
                    after: None,
                    next: review.rows.last().map(|row| row.source.photo.id.clone()),
                    total: 103,
                    remaining: 100,
                    limit: 100,
                });
                reconcile.open(Vec::new());
                reconcile.inventoried(Ok(review.clone()));
                if !pending {
                    reconcile.finished(Ok(batch_xmp::Outcome {
                        review,
                        photos: Vec::new(),
                    }));
                }
                reconcile.pending = pending;
                reconcile.progress = pending.then_some(library::XmpApplyProgress {
                    rebuild: false,
                    total: 10_000,
                    completed: 38,
                    succeeded: 36,
                    failed: 1,
                    cancelled: 1,
                    preparing: true,
                });
            }
            let mut renderer = egui_wgpu::Renderer::new(
                gpu.device(),
                wgpu::TextureFormat::Rgba8Unorm,
                Default::default(),
            );
            for pass in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        time: Some(pass as f64 * 0.25),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32, height as f32),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.heading("XMP 사진별 적용 · 완료한 사진은 유지됩니다");
                        });
                        if rebuilding {
                            let _ = rebuild.ui(ctx);
                        } else {
                            let _ = reconcile.ui(ctx);
                        }
                    },
                );
                let path = if pass == 2 {
                    directory.join(format!("xmp-{mode}-{width}x{height}-{ppp}.png"))
                } else {
                    dir.path()
                        .join(format!("warm-{mode}-{width}-{height}-{ppp}-{pass}.png"))
                };
                save_screen(
                    &gpu,
                    &ctx,
                    &mut renderer,
                    output,
                    [(width as f32 * ppp) as u32, (height as f32 * ppp) as u32],
                    &path,
                );
            }
        }
    }
}

/// 일반 현상 A/B를 실제 UI 패널·RAW 픽셀과 세 배율로 기록한다.
#[test]
#[ignore = "PHOTO_UI_CAPTURE_DIR와 실제 LibRaw/Vulkan으로 실행"]
fn capture_snapshots() {
    let directory =
        PathBuf::from(std::env::var("PHOTO_UI_CAPTURE_DIR").expect("화면 출력 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let gpu = GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = DevelopPipeline::new(&gpu);
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    let frame = Arc::new(decode(&source).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let current = photo_catalog::Catalog::open(&dir.path().join("db"))
        .unwrap()
        .register(&source, &Default::default())
        .unwrap();
    let mut app = App::new(None);
    app.current = Some(current);
    app.grid.shown = false;
    app.photo = Some(OpenPhoto::build(&gpu, &pipeline, source, frame.clone(), 800).unwrap());
    app.history
        .observe(&app.current.as_ref().unwrap().id, app.spec, false);
    app.handle(Action::SnapshotCapture);
    app.spec.set_exposure_ev(0.75);
    if std::env::var_os("PHOTO_SNAPSHOT_RESTORE_CAPTURE").is_some() {
        app.handle(
            if std::env::var_os("PHOTO_SNAPSHOT_INITIAL_CAPTURE").is_some() {
                Action::SnapshotInitialReview
            } else {
                Action::SnapshotRestoreReview
            },
        );
        app.snapshot
            .select_restore_groups([true, false, false, false]);
        app.snapshot
            .set_restore_collapsed(std::env::var_os("PHOTO_SNAPSHOT_FOLDED_CAPTURE").is_some());
    } else {
        app.handle(Action::SnapshotReview);
    }
    let history_page = std::env::var("PHOTO_HISTORY_PAGE").ok();
    if std::env::var_os("PHOTO_HISTORY_CANDIDATE").is_some() {
        app.handle(Action::SnapshotInitialReview);
        app.snapshot.select_restore_groups([true; 4]);
        app.handle(Action::SnapshotPreview);
        app.snapshot.set_restore_collapsed(true);
    }
    for baseline in [false, true] {
        if baseline && history_page.is_some() {
            continue;
        }
        app.handle(Action::HistoryClose);
        if baseline {
            app.handle(
                if std::env::var_os("PHOTO_SNAPSHOT_CANDIDATE_CAPTURE").is_some() {
                    Action::SnapshotPreview
                } else {
                    Action::SnapshotToggle
                },
            );
        }
        if std::env::var_os("PHOTO_HISTORY_CAPTURE").is_some() {
            app.history
                .observe(&app.current.as_ref().unwrap().id, app.spec, false);
            app.handle(Action::HistoryOpen);
            if let Some(page) = &history_page {
                app.history_review.capture_mode(page);
            }
        }
        let visible = app.display_spec();
        app.photo
            .as_mut()
            .unwrap()
            .render(&gpu, &pipeline, &visible)
            .unwrap();
        let pixels = render::preview(&gpu, &pipeline, &frame, &visible, 1600).unwrap();
        for (width, height) in [(800, 600), (1440, 900)] {
            for ppp in [1., 1.5, 2.] {
                let ctx = egui::Context::default();
                fonts::install_korean(&ctx);
                ctx.set_pixels_per_point(ppp);
                let texture = ctx.load_texture(
                    "snapshot-photo",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [pixels.width as usize, pixels.height as usize],
                        &pixels.rgba,
                    ),
                    Default::default(),
                );
                let mut renderer = egui_wgpu::Renderer::new(
                    gpu.device(),
                    wgpu::TextureFormat::Rgba8Unorm,
                    Default::default(),
                );
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width as f32, height as f32),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            ui(
                                ctx,
                                &mut app.spec,
                                &mut app.path_input,
                                app.photo.as_ref(),
                                "저장·출력은 현재 보정",
                                false,
                                &mut app.hsl_band,
                                app.history_review.shown,
                                true,
                                &mut app.selection,
                                None,
                            );
                            app.snapshot.bar(
                                ctx,
                                app.current.as_ref().map(|p| &p.id),
                                app.spec,
                                Some(visible),
                                app.history_review.shown,
                            );
                            egui::CentralPanel::default().show(ctx, |ui| {
                                if pass == 2 {
                                    eprintln!("snapshot-layout view={} folded={} size={width}x{height} ppp={ppp} canvas={:?}",
                                        if baseline { "comparison" } else { "current" },
                                        std::env::var_os("PHOTO_SNAPSHOT_FOLDED_CAPTURE").is_some(), ui.available_size());
                                }
                                ui.add(egui::Image::new(&texture).max_size(ui.available_size()));
                            });
                            app.history_review.ui(ctx);
                        },
                    );
                    if pass == 2 && history_page.is_some() {
                        let labels = [
                            "이력 닫기",
                            "검토 비우고 닫기",
                            "이력 목록",
                            "선택 상세",
                            "보고서",
                        ];
                        for label in labels {
                            assert!(
                                output.shapes.iter().any(|shape| match &shape.shape {
                                    egui::epaint::Shape::Text(t) if t.galley.text() == label =>
                                        shape.clip_rect.contains_rect(egui::Rect::from_min_size(
                                            t.pos,
                                            t.galley.size()
                                        )),
                                    _ => false,
                                }),
                                "history control clipped: {label}, {width}x{height}, {ppp}"
                            );
                        }
                    }
                    if pass == 2 && std::env::var_os("PHOTO_SNAPSHOT_RESTORE_CAPTURE").is_some() {
                        for label in [
                            "복원 검토 취소",
                            if baseline
                                && std::env::var_os("PHOTO_SNAPSHOT_CANDIDATE_CAPTURE").is_some()
                            {
                                "현재 보기"
                            } else {
                                "후보 미리보기"
                            },
                        ] {
                            let visible = output.shapes.iter().any(|shape| match &shape.shape {
                                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                                    shape.clip_rect.contains_rect(egui::Rect::from_min_size(
                                        t.pos,
                                        t.galley.size(),
                                    ))
                                }
                                _ => false,
                            });
                            assert!(visible, "footer clipped: {label}, {width}x{height}, {ppp}");
                        }
                    }
                    let name = format!(
                        "snapshot-{}-{width}x{height}-{ppp}.png",
                        if baseline {
                            if std::env::var_os("PHOTO_SNAPSHOT_CANDIDATE_CAPTURE").is_some() {
                                "C"
                            } else {
                                "A"
                            }
                        } else {
                            "B"
                        }
                    );
                    save_screen(
                        &gpu,
                        &ctx,
                        &mut renderer,
                        output,
                        [(width as f32 * ppp) as u32, (height as f32 * ppp) as u32],
                        &if pass == 2 {
                            directory.join(name)
                        } else {
                            dir.path()
                                .join(format!("warm-{baseline}-{width}-{height}-{ppp}-{pass}.png"))
                        },
                    );
                }
            }
        }
    }
}

/// 컴포넌트 견본(ADR-0154)을 기준 화면 행렬로 기록한다. 사진·카탈로그 없이 부품만 그린다.
#[test]
#[ignore = "PHOTO_UI_CAPTURE_DIR 지정 컴포넌트 견본 기록"]
fn capture_ui_kit() {
    let directory =
        PathBuf::from(std::env::var("PHOTO_UI_CAPTURE_DIR").expect("화면 출력 폴더 필요"));
    std::fs::create_dir_all(&directory).unwrap();
    let gpu = GpuContext::for_tests().expect("실제 GPU 필요");
    let screens: Vec<_> = theme::REFERENCE_SCREENS
        .iter()
        .map(|screen| screen.logical())
        .collect();
    for (width, height, ppp) in capture_sizes(&screens) {
        let egui_ctx = egui::Context::default();
        fonts::install_korean(&egui_ctx).expect("한글 폰트 필요");
        egui_ctx.set_pixels_per_point(ppp);
        let mut renderer = egui_wgpu::Renderer::new(
            gpu.device(),
            wgpu::TextureFormat::Rgba8Unorm,
            egui_wgpu::RendererOptions::default(),
        );
        let mut state = theme::GalleryState::default();
        let dir = tempfile::tempdir().unwrap();
        for pass in 0..4 {
            let output = egui_ctx.run(
                egui::RawInput {
                    time: Some(pass as f64 * 0.25),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width as f32, height as f32),
                    )),
                    ..Default::default()
                },
                |ctx| theme::gallery(ctx, &mut state),
            );
            let path = if pass == 3 {
                directory.join(format!("ui-kit-{width}x{height}-{ppp}.png"))
            } else {
                dir.path().join(format!("warm-{pass}.png"))
            };
            save_screen(
                &gpu,
                &egui_ctx,
                &mut renderer,
                output,
                [(width as f32 * ppp) as u32, (height as f32 * ppp) as u32],
                &path,
            );
        }
    }
}
