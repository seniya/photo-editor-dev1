//! 세션당 마지막100개 출력 결과와 현재 정본을 명시적으로 검토하는 재시도.
use crate::export::Item;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Running,
    Succeeded,
    Failed(String),
    Canceled,
}
impl Status {
    /// 재시도 가능한 미완료만 고른다. 성공 파일은 재시도 후보가 아니다.
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Canceled)
    }

    /// 상태를 사용자가 읽을 수 있는 짧은 한국어로 표현한다.
    pub fn label(&self) -> &str {
        match self {
            Self::Pending => "대기",
            Self::Running => "출력 중",
            Self::Succeeded => "완료",
            Self::Failed(_) => "실패",
            Self::Canceled => "취소",
        }
    }
}

#[derive(Clone)]
pub struct Row {
    pub item: Item,
    pub status: Status,
}

/// 큐의 실행/종료를 항목 상태에서 한 번씩 집계한다.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Summary {
    pub succeeded: usize,
    pub failed: usize,
    pub canceled: usize,
    pub pending: usize,
    pub running: usize,
}

/// 중복 경로도 별도 요청 행으로 세며 합계가 원래 큐 길이와 일치한다.
pub fn summary(rows: &[Row]) -> Summary {
    let mut result = Summary::default();
    for row in rows {
        match row.status {
            Status::Pending => result.pending += 1,
            Status::Running => result.running += 1,
            Status::Succeeded => result.succeeded += 1,
            Status::Failed(_) => result.failed += 1,
            Status::Canceled => result.canceled += 1,
        }
    }
    result
}

#[derive(Clone)]
pub struct RetryRow {
    pub original: Item,
    pub ready: Option<Item>,
    pub selected: bool,
    pub note: String,
}

/// 현재 정본·연결·목적지를 다시 확인한다. 바뀐 편집은 기본 선택하지 않는다.
pub fn review(
    catalog: &mut photo_catalog::Catalog,
    items: Vec<Item>,
) -> Result<Vec<RetryRow>, String> {
    if items.is_empty() || items.len() > 100 {
        return Err("재시도는 미완료1~100개만 검토할 수 있습니다.".into());
    }
    Ok(items
        .into_iter()
        .map(|original| {
            let checked = retry_item(catalog, &original);
            let (ready, selected, note) = match checked {
                Ok(item) => {
                    let changed = item.photo.revision != original.photo.revision;
                    let note = if changed {
                        format!(
                            "저장된 보정이 바뀜: 버전{} → {}. 현재 보정으로 출력하려면 선택하세요.",
                            original.photo.revision, item.photo.revision
                        )
                    } else {
                        "원본·저장된 보정·목적지 확인 완료".into()
                    };
                    (Some(item), !changed, note)
                }
                Err(error) => (None, false, error),
            };
            RetryRow {
                original,
                ready,
                selected,
                note,
            }
        })
        .collect())
}

/// 검토할 당시의 경로/파일명/옵션을 유지하고 현재 편집만 명시적 선택 대상으로 반환한다.
fn retry_item(catalog: &mut photo_catalog::Catalog, item: &Item) -> Result<Item, String> {
    if !crate::export::valid_options(&item.options) {
        return Err("출력 설정이 유효하지 않습니다.".into());
    }
    if item.destination.exists() {
        return Err("같은 이름의 파일이 있습니다. 새 출력에서 파일명/폴더를 바꾸세요.".into());
    }
    if !item
        .destination
        .parent()
        .is_some_and(|parent| parent.is_dir())
    {
        return Err("출력 폴더가 연결되어 있지 않습니다.".into());
    }
    let current = catalog.load(&item.photo.id).map_err(|e| e.to_string())?;
    if current.path != item.photo.path {
        return Err("원본 연결 위치가 바뀌었습니다. 새 출력을 검토하세요.".into());
    }
    if !current.path.is_file() {
        return Err("원본 파일이 연결되어 있지 않습니다.".into());
    }
    let current = catalog
        .register(&current.path, &current.metadata)
        .map_err(|e| e.to_string())?;
    Ok(Item {
        photo: current,
        destination: item.destination.clone(),
        options: item.options.clone(),
    })
}

/// 사용자가 선택한 유효한 현재 명세만 실행 입력으로 복사한다.
pub fn selected(rows: &[RetryRow]) -> Vec<Item> {
    rows.iter()
        .filter(|row| row.selected)
        .filter_map(|row| row.ready.clone())
        .collect()
}

/// 긴 경로를 전체 창 폭으로 밀어내지 않고 파일명·명세·상태를 수직 목록에 표시한다.
pub fn results_ui(ui: &mut egui::Ui, rows: &[Row]) {
    egui::ScrollArea::vertical()
        .id_salt("export-results")
        .max_height(240.)
        .show(ui, |ui| {
            for row in rows {
                ui.separator();
                ui.label(format!(
                    "{} · {}",
                    row.status.label(),
                    row.item
                        .destination
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ));
                let format = match row.item.options.format {
                    crate::export::Format::Jpeg => "JPEG",
                    crate::export::Format::Png => "PNG",
                    crate::export::Format::Tiff16 => "TIFF 16비트",
                };
                let size = if row.item.options.long_edge == 0 {
                    "원본 크기".into()
                } else {
                    format!("긴 변 {}px", row.item.options.long_edge)
                };
                ui.label(format!(
                    "{format} · {size} · 요청 보정 버전 {}",
                    row.item.photo.revision
                ));
                ui.add(
                    egui::Label::new(format!("저장 위치: {}", row.item.destination.display()))
                        .wrap(),
                );
                if row.status == Status::Succeeded && ui.small_button("저장 경로 복사").clicked()
                {
                    ui.ctx()
                        .copy_text(row.item.destination.display().to_string());
                }
                if let Status::Failed(error) = &row.status {
                    ui.label(error);
                }
            }
        });
}

/// 실행 버튼 위에 검토 의미를 고정하고 긴 결과만 스크롤한다. 변경 보정은 개별 선택한다.
pub fn review_ui(ui: &mut egui::Ui, rows: &mut [RetryRow]) -> bool {
    ui.label("현재 저장된 보정으로 재시도합니다. 변경된 보정은 직접 선택하세요.");
    ui.label("동명 파일은 보존합니다. 권한·용량·이후 변경은 실행 중 다시 실패할 수 있습니다.");
    let count = rows
        .iter()
        .filter(|row| row.selected && row.ready.is_some())
        .count();
    let execute = ui
        .add_enabled(
            count > 0,
            egui::Button::new(format!("선택 {count}개 재시도")),
        )
        .clicked();
    egui::ScrollArea::vertical()
        .id_salt("export-retry-review")
        .max_height(240.)
        .show(ui, |ui| {
            for row in rows {
                ui.separator();
                ui.add_enabled(
                    row.ready.is_some(),
                    egui::Checkbox::new(
                        &mut row.selected,
                        row.original
                            .destination
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                    ),
                );
                ui.label(&row.note);
            }
        });
    execute
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 읽기 전용 원본처럼 취급하는 작은 파일과 독립 카탈로그를 만든다.
    fn fixture() -> (tempfile::TempDir, photo_catalog::Catalog, Item) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("사진.raw");
        std::fs::write(&path, b"source").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog.register(&path, &Default::default()).unwrap();
        let item = Item {
            photo,
            destination: dir.path().join("edited.png"),
            options: Default::default(),
        };
        (dir, catalog, item)
    }

    /// 완료한 파일의 실제 경로를 복사하며 실패한 대상에는 완료 조작을 노출하지 않는다.
    #[test]
    fn completed_output_copies_actual_destination_only() {
        let (_dir, _catalog, item) = fixture();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut rows = vec![Row {
            item: item.clone(),
            status: Status::Succeeded,
        }];
        let mut pos = None;
        for step in 0..5 {
            let events = if step < 3 {
                vec![]
            } else {
                let pos = pos.unwrap();
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: step == 3,
                        modifiers: Default::default(),
                    },
                ]
            };
            let out = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| results_ui(ui, &rows));
                },
            );
            if step == 2 {
                pos = out
                    .shapes
                    .iter()
                    .find_map(|s| text_center(&s.shape, "저장 경로 복사"));
            }
            if step == 4 {
                assert!(out.platform_output.commands.iter().any(|c| matches!(c,
                    egui::OutputCommand::CopyText(text) if text == &item.destination.display().to_string())));
            }
        }
        rows[0].status = Status::Failed("쓰기 실패".into());
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| results_ui(ui, &rows));
        });
        assert!(
            !out.shapes
                .iter()
                .any(|s| text_center(&s.shape, "저장 경로 복사").is_some())
        );
    }

    /// 파일명/오류 원문은 혼합 진단에 포함하지 않고 완료 시 예약 슬롯을0으로 표시한다.
    #[test]
    fn workload_omits_paths_and_returns_reservation() {
        let (_dir, _catalog, item) = fixture();
        let rows = vec![Row {
            item,
            status: Status::Failed("secret-path.raw".into()),
        }];
        let active = workload(&rows, 3., 1024, true, "phase=Render");
        assert!(active.contains("export_sensor_reserved_bytes=402653184"));
        let done = workload(&rows, 4., 0, false, "phase=None");
        assert!(done.contains("export_sensor_reserved_bytes=0"));
        assert!(done.contains("failed=1"));
        assert!(!done.contains("secret-path"));
        assert!(!done.contains("edited.png"));
        assert!(!done.contains("사진.raw"));
    }

    /// 실패 시간도 계측하고 종료 후 현재 단계 경과를0으로 고정한다.
    #[test]
    fn telemetry_tracks_failure_and_finishes_current_phase() {
        let state = std::sync::Mutex::new(Telemetry::default());
        let result: Result<(), String> = measure(&state, Phase::Write, || Err("failure".into()));
        assert!(result.is_err());
        assert!(state.lock().unwrap().report().contains("phase=Some(Write)"));
        state.lock().unwrap().finish("test GPU".into());
        let report = state.lock().unwrap().report();
        assert!(report.contains("phase=None phase_elapsed_ms=0.000"));
    }

    /// 같은 목적지의 여러 요청도 각각 세며 성공 파일은 재시도에 포함하지 않는다.
    #[test]
    fn statuses_count_each_request_and_retry_only_unfinished() {
        let (_dir, _catalog, item) = fixture();
        let rows: Vec<_> = [
            Status::Pending,
            Status::Running,
            Status::Succeeded,
            Status::Failed("권한".into()),
            Status::Canceled,
        ]
        .into_iter()
        .map(|status| Row {
            item: item.clone(),
            status,
        })
        .collect();
        assert_eq!(
            summary(&rows),
            Summary {
                pending: 1,
                running: 1,
                succeeded: 1,
                failed: 1,
                canceled: 1
            }
        );
        assert_eq!(rows.iter().filter(|row| row.status.retryable()).count(), 2);
    }

    /// 바뀐 편집은 사용자가 고르기 전에는 재시도하지 않고 검토 자체는 DB를 수정하지 않는다.
    #[test]
    fn retry_requires_explicit_selection_of_changed_edit() {
        let (_dir, mut catalog, item) = fixture();
        let mut spec = item.photo.spec;
        spec.set_exposure_ev(1.);
        catalog
            .save(
                &item.photo.id,
                item.photo.revision,
                &spec,
                &item.photo.selection,
            )
            .unwrap();
        let mut rows = review(&mut catalog, vec![item.clone()]).unwrap();
        assert!(selected(&rows).is_empty());
        assert!(rows[0].note.contains("바뀜"));
        rows[0].selected = true;
        let ready = selected(&rows);
        assert_eq!(ready[0].photo.spec, spec);
        assert_eq!(ready[0].destination, item.destination);
        assert_eq!(
            catalog.load(&item.photo.id).unwrap().revision,
            ready[0].photo.revision
        );
    }

    /// 충돌/오프라인/변경을 검토에서 제외하며 기존 출력과 원본을 보존한다.
    #[test]
    fn retry_blocks_collision_offline_and_changed_source() {
        let (_dir, mut catalog, item) = fixture();
        assert_eq!(
            selected(&review(&mut catalog, vec![item.clone()]).unwrap()).len(),
            1
        );
        std::fs::write(&item.destination, b"existing").unwrap();
        assert!(selected(&review(&mut catalog, vec![item.clone()]).unwrap()).is_empty());
        assert_eq!(std::fs::read(&item.destination).unwrap(), b"existing");
        std::fs::remove_file(&item.destination).unwrap();
        std::fs::write(&item.photo.path, b"changed size").unwrap();
        assert!(selected(&review(&mut catalog, vec![item.clone()]).unwrap()).is_empty());
        std::fs::remove_file(&item.photo.path).unwrap();
        assert!(selected(&review(&mut catalog, vec![item]).unwrap()).is_empty());
    }

    /// 빈 입력/상한 초과를 거부하고 무효 후보를 선택해도 실행에 넘기지 않는다.
    #[test]
    fn retry_bounds_and_invalid_selection() {
        let (_dir, mut catalog, item) = fixture();
        assert!(review(&mut catalog, vec![]).is_err());
        assert!(review(&mut catalog, vec![item.clone(); 101]).is_err());
        let row = RetryRow {
            original: item,
            ready: None,
            selected: true,
            note: "invalid".into(),
        };
        assert!(selected(&[row]).is_empty());
    }

    /// 그려진 버튼의 중심을 찾아 실제 포인터 입력에 사용한다.
    fn text_center(shape: &egui::epaint::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(value) if value.galley.text().contains(text) => {
                Some(value.pos + value.galley.rect.center().to_vec2())
            }
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| text_center(shape, text))
            }
            _ => None,
        }
    }

    /// 100행과 긴 이름에도 최소 창의 실행 조작을 스크롤 밖에 유지한다.
    #[test]
    fn long_retry_review_keeps_pointer_action_visible() {
        let (_dir, mut catalog, mut item) = fixture();
        item.destination
            .set_file_name(format!("{}.png", "long-name".repeat(20)));
        let template = review(&mut catalog, vec![item]).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let mut rows = vec![template[0].clone(); 100];
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.set_max_width(420.);
                            review_ui(ui, &mut rows);
                        });
                    },
                ));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| text_center(&shape.shape, "선택 100개 재시도"))
                .unwrap();
            assert!(screen.contains(point));
            let mut execute = false;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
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
                            ui.set_max_width(420.);
                            execute |= review_ui(ui, &mut rows);
                        });
                    },
                );
            }
            assert!(execute);
            // 포인터 클릭이 키보드 포커스를 준다고 가정하지 않고 Tab으로 이동한다.
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_max_width(420.);
                        review_ui(ui, &mut rows);
                    });
                },
            );
            execute = false;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: Default::default(),
                        }],
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.set_max_width(420.);
                            execute |= review_ui(ui, &mut rows);
                        });
                    },
                );
            }
            assert!(execute, "포커스된 실행 버튼의 Enter 동작");
        }
    }
}

/// 출력 단계는 CPU 경과 시간이며 GPU 타임스탬프나 전체 창 지연이 아니다.
#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Verify,
    Decode,
    Render,
    Write,
}
impl Phase {
    /// 고정 길이 계측 배열의 인덱스를 반환한다.
    fn index(self) -> usize {
        self as usize
    }
}

/// 출력 작업자만 시간을 기록하고 라이브러리는 짧은 잠금으로 마지막 관측을 읽는다.
pub struct Telemetry {
    phase: Option<Phase>,
    phase_started: std::time::Instant,
    elapsed_ms: [f64; 4],
    environment: String,
}
impl Default for Telemetry {
    /// 새 파일의 경과와 단계별 누적 시간을 초기화한다.
    fn default() -> Self {
        Self {
            phase: None,
            phase_started: std::time::Instant::now(),
            elapsed_ms: [0.; 4],
            environment: "GPU 미준비".into(),
        }
    }
}
impl Telemetry {
    /// 완료 뒤 현재 단계 대기 시간이 계속 늘지 않게 명시적으로 닫는다.
    pub fn finish(&mut self, environment: String) {
        self.phase = None;
        self.environment = environment;
    }

    /// 경로 없이 단계·현재 대기·완료 구간 시간을 공개한다.
    pub fn report(&self) -> String {
        format!(
            "phase={:?} phase_elapsed_ms={:.3} verify_ms={:.3} decode_ms={:.3} render_ms={:.3} write_ms={:.3}; output_gpu={}; CPU elapsed includes GPU/IO waits",
            self.phase,
            if self.phase.is_some() {
                self.phase_started.elapsed().as_secs_f64() * 1000.
            } else {
                0.
            },
            self.elapsed_ms[0],
            self.elapsed_ms[1],
            self.elapsed_ms[2],
            self.elapsed_ms[3],
            self.environment
        )
    }
}

/// 성공/오류 모두 실제 단계 시간을 기록한다. 작업 실행 중 계측 mutex는 잡지 않는다.
pub fn measure<T>(
    telemetry: &std::sync::Mutex<Telemetry>,
    phase: Phase,
    action: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let started = std::time::Instant::now();
    {
        let mut state = telemetry.lock().unwrap();
        state.phase = Some(phase);
        state.phase_started = started;
    }
    let result = action();
    telemetry.lock().unwrap().elapsed_ms[phase.index()] += started.elapsed().as_secs_f64() * 1000.;
    result
}

/// 같은 합계표와 단일 출력 슬롯으로 경로 없는 논리 자원 보고서를 만든다.
pub fn workload(
    rows: &[Row],
    elapsed_ms: f64,
    source_bytes: u64,
    active: bool,
    detail: &str,
) -> String {
    let counts = summary(rows);
    format!(
        "export_queue total={} succeeded={} failed={} canceled={} pending={} running={} elapsed_ms={:.3} source_live_sensor_bytes={} export_sensor_reserved_bytes={} export_gpu_ceiling_bytes={} concurrent_sensor_ceiling_bytes=805306368; {} ; logical payload/slot ceilings, excludes decoder scratch/encoder/driver/RSS/thumbnail; no forced GPU or decoder recovery",
        rows.len(),
        counts.succeeded,
        counts.failed,
        counts.canceled,
        counts.pending,
        counts.running,
        elapsed_ms,
        source_bytes,
        if active {
            crate::source_cache::LIVE_BUDGET
        } else {
            0
        },
        if active { 805306368u64 } else { 0 },
        detail
    )
}
