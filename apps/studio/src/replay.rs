//! 원본 내용 확인을 거친 구조화 재현 파일. 경로를 기록에서 가져오지 않고 현재 사진만 검증한다.
use crate::{Action, App, diagnostics, export, library, precision::Precision};
use photo_catalog::{Catalog, Photo};
use photo_core::{
    camera_look::CameraLook,
    edit::EditSpec,
    preset::{self, Field},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const LIMIT: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    format: export::Format,
    quality: u8,
    long_edge: u32,
}

impl Output {
    /// 출력 형식/품질/크기만 복사하고 사용자의 파일명 접미사·템플릿 등 나머지는 유지한다.
    pub(crate) fn options(self, current: &export::Options) -> export::Options {
        export::Options {
            format: self.format,
            quality: self.quality,
            long_edge: self.long_edge,
            ..current.clone()
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    format: String,
    version: u32,
    sha256: String,
    byte_size: u64,
    engine: String,
    environment: String,
    output: Output,
    values: Vec<f32>,
    #[serde(default)]
    color_edit: Vec<f32>,
    #[serde(default)]
    masks: Vec<f32>,
    #[serde(deserialize_with = "required_curve")]
    camera_curve: Option<Vec<[u16; 3]>>,
}

/// 누락된 곡선 필드를 명시적인 해제(null)로 해석하지 않는다.
fn required_curve<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<[u16; 3]>>, D::Error> {
    Option::<Vec<[u16; 3]>>::deserialize(d)
}

impl Record {
    /// 현재 보정과 실제 실행 조건만 기록한다. 해시와 크기는 worker가 확인한 뒤 채운다.
    pub fn new(spec: &EditSpec, environment: &str, options: &export::Options) -> Self {
        Self {
            format: "studio-reproduction".into(),
            // v8은 Basic 확장(52개 값)을 담는다. 확장이 없으면 이전 버전·44개 값 그대로다.
            version: if !spec.basic().is_identity() {
                8
            } else if !spec.masks().is_empty() {
                7
            } else if spec.color_edit().is_identity() {
                5
            } else {
                6
            },
            masks: if spec.masks().is_empty() {
                vec![]
            } else {
                spec.masks().values().to_vec()
            },
            color_edit: if spec.color_edit().is_identity() && spec.masks().is_empty() {
                vec![]
            } else {
                spec.color_edit().values().to_vec()
            },
            sha256: String::new(),
            byte_size: 0,
            engine: diagnostics::version(),
            environment: environment
                .lines()
                .next()
                .unwrap_or("GPU 정보 없음")
                .chars()
                .take(1024)
                .collect(),
            output: Output {
                format: options.format,
                quality: options.quality,
                long_edge: options.long_edge,
            },
            values: Field::all()
                .map(|f| f.value(spec).unwrap())
                .take(if spec.basic().is_identity() {
                    44
                } else {
                    photo_core::preset::FULL
                })
                .collect(),
            camera_curve: spec.camera_look().map(|c| c.samples().to_vec()),
        }
    }

    /// 형식/실행본/해시/출력/모든 보정을 검사하며 미지원 데이터는 추정하거나 버리지 않는다.
    pub fn spec(&self) -> Result<EditSpec, String> {
        if self.format != "studio-reproduction"
            || ![1, 2, 3, 4, 5, 6, 7, 8].contains(&self.version)
            || self.values.len()
                != if self.version >= 8 {
                    photo_core::preset::FULL
                } else if self.version >= 5 {
                    44
                } else if self.version == 4 {
                    41
                } else if self.version >= 2 {
                    38
                } else {
                    32
                }
            || (self.version < 3 && self.output.format == export::Format::Tiff16)
            || self.engine != diagnostics::version()
        {
            return Err(
                "재현 형식 또는 실행본 버전이 다릅니다. 같은 실행본의 기록을 사용하세요.".into(),
            );
        }
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || self.byte_size == 0
            || self.environment.len() > 4096
            || !(1..=100).contains(&self.output.quality)
            || self.output.long_edge > 65535
        {
            return Err("원본 해시·크기 또는 출력 조건이 잘못되었습니다.".into());
        }
        let mut spec = preset::from_values(&EditSpec::neutral(), &self.values)?;
        let curve = match &self.camera_curve {
            None => None,
            Some(points) => Some(
                CameraLook::new(
                    points
                        .clone()
                        .try_into()
                        .map_err(|_| "곡선은 RGB 33점이어야 합니다.")?,
                )
                .ok_or("곡선 끝점/단조성을 확인하세요.")?,
            ),
        };
        if self.version == 8 {
            // v8은 색 편집·마스크가 없으면 빈 목록으로 둔다.
            if !self.color_edit.is_empty() {
                spec.set_color_edit(
                    photo_core::color_edit::ColorEdit::from_values(&self.color_edit)
                        .ok_or("색 편집 payload가 잘못되었습니다.")?,
                );
            }
            if !self.masks.is_empty() {
                spec.set_masks(
                    photo_core::masks::Masks::from_values(&self.masks)
                        .ok_or("마스크 payload가 잘못되었습니다.")?,
                );
            }
            spec.set_camera_look(curve);
            return Ok(spec);
        }
        if self.version >= 6 {
            spec.set_color_edit(
                photo_core::color_edit::ColorEdit::from_values(&self.color_edit)
                    .ok_or("색 편집 payload가 잘못되었습니다.")?,
            );
        } else if !self.color_edit.is_empty() {
            return Err("구버전 재현 기록에 새 색 편집이 있습니다.".into());
        }
        if self.version == 7 {
            spec.set_masks(
                photo_core::masks::Masks::from_values(&self.masks)
                    .ok_or("마스크 payload가 잘못되었습니다.")?,
            );
        } else if !self.masks.is_empty() {
            return Err("구버전 재현 기록에 마스크가 있습니다.".into());
        }
        spec.set_camera_look(curve);
        Ok(spec)
    }

    /// 경로와 사진 ID를 믿지 않는 별도 JSON 형식을 제한된 크기로 판독한다.
    pub fn read(path: &Path) -> Result<Self, String> {
        let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return Err("재현 기록은 64KiB 이하의 일반 파일이어야 합니다.".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > LIMIT {
            return Err("재현 기록이 64KiB를 넘습니다.".into());
        }
        let record: Self = serde_json::from_slice(&bytes)
            .map_err(|_| "지원하는 재현 JSON 파일이 아닙니다. Markdown/숫자 묶음과 구분하세요.")?;
        record.spec()?;
        Ok(record)
    }

    /// 명시적 선택에 앞서 경로를 제외한 재사용 조건을 고정 영역에 보여준다.
    pub fn output_label(&self) -> String {
        format!(
            "기록 조건: {:?} · 품질 {} · 긴 변 {} (0=원본)",
            self.output.format, self.output.quality, self.output.long_edge
        )
    }

    /// 접미사를 보존하며 기록의 검증된 세 출력 값만 가져온다.
    pub fn output_options(&self, current: &export::Options) -> Result<export::Options, String> {
        self.spec()?;
        Ok(self.output.options(current))
    }

    /// 기록의 GPU/출력 조건은 검토 정보이며 앱 출력 설정을 자동 덮지 않는다.
    pub fn describe(&self, environment: &str, options: &export::Options) -> String {
        format!(
            "원본 SHA-256 일치 · {}바이트\n기록: {} · {:?} / 품질 {} / 긴 변 {}\n현재: {} · {:?} / 품질 {} / 긴 변 {}\n출력 조건은 아래에서 명시적으로 선택해 가져올 수 있습니다. 목적지와 파일명은 출력 창에서 확인하세요. GPU/드라이버가 다르면 픽셀 일치를 보장하지 않습니다.",
            self.byte_size,
            self.environment,
            self.output.format,
            self.output.quality,
            self.output.long_edge,
            environment.lines().next().unwrap_or("GPU 정보 없음"),
            options.format,
            options.quality,
            options.long_edge
        )
    }
}

pub struct Proof {
    pub photo: Photo,
    pub record: Record,
}

pub enum Task {
    Save {
        destination: PathBuf,
        record: Record,
    },
    Read(PathBuf),
    Verify(Record),
}

pub struct Job {
    pub id: u64,
    pub photo: Photo,
    pub cancel: Arc<AtomicBool>,
    pub task: Task,
}

/// worker 시작/해시 완료 시 DB revision과 경로·정본을 확인한다.
fn check(catalog: &Catalog, photo: &Photo) -> Result<(), String> {
    let current = catalog.load(&photo.id).map_err(|e| e.to_string())?;
    if current.path != photo.path
        || current.revision != photo.revision
        || current.spec != photo.spec
    {
        return Err("검토 중 사진 또는 저장된 보정이 바뀌었습니다. 다시 불러오세요.".into());
    }
    Ok(())
}

/// 임시 기록을 동기화한 뒤 취소를 다시 확인하고 기존 파일을 덮지 않는 공개를 수행한다.
fn publish(path: &Path, text: &str, cancelled: impl Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        return Err("재현 저장을 취소했습니다.".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("재현 저장을 취소했습니다.".into());
    }
    file.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

/// 각 검토와 명시적 반영 요청마다 전체 RAW 해시를 다시 읽고 취소/변경을 확인한다.
pub fn run(catalog: &mut Catalog, job: Job, stop: &AtomicBool) -> Result<Option<Record>, String> {
    let cancelled = || job.cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed);
    if cancelled() {
        return Err("재현 작업을 취소했습니다.".into());
    }
    check(catalog, &job.photo)?;
    let saving = matches!(job.task, Task::Save { .. });
    let (mut record, destination) = match job.task {
        Task::Read(path) => (Record::read(&path)?, None),
        Task::Verify(record) => {
            record.spec()?;
            (record, None)
        }
        Task::Save {
            destination,
            record,
        } => (record, Some(destination)),
    };
    #[cfg(test)]
    let start = std::time::Instant::now();
    let hash = catalog
        .verified_source_hash(&job.photo.id, cancelled)
        .map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&job.photo.path)
        .map_err(|e| e.to_string())?
        .len();
    #[cfg(test)]
    eprintln!(
        "replay_hash_ms={:.3} bytes={size}",
        start.elapsed().as_secs_f64() * 1000.0
    );
    check(catalog, &job.photo)?;
    if cancelled() {
        return Err("재현 작업을 취소했습니다.".into());
    }
    if saving {
        record.sha256 = hash;
        record.byte_size = size;
    } else if record.sha256 != hash || record.byte_size != size {
        return Err("기록과 현재 RAW의 내용이 다릅니다. 기존 편집을 유지했습니다.".into());
    }
    let spec = record.spec()?;
    if saving && spec != job.photo.spec {
        return Err("저장된 보정과 재현 값이 다릅니다. 먼저 편집을 저장하세요.".into());
    }
    if let Some(destination) = destination {
        let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
        if text.len() as u64 > LIMIT {
            return Err("재현 기록이 너무 큽니다.".into());
        }
        publish(&destination, &text, cancelled)?;
        Ok(None)
    } else {
        Ok(Some(record))
    }
}

struct Pending {
    id: u64,
    photo: Photo,
    base: EditSpec,
    apply: Option<EditSpec>,
    output: Option<Output>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct State {
    next: u64,
    pending: Option<Pending>,
}
impl State {
    /// worker 중단에서는 대기 토큰과 늦은 응답을 함께 폐기한다.
    pub fn abort(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 처리 중에도 취소 버튼은 활성으로 두되 다른 편집은 기존 busy 잠금을 사용한다.
    pub fn ui(&self, ctx: &egui::Context) -> Action {
        let mut action = Action::None;
        if self.pending.is_some() {
            crate::theme::dialog("재현 원본 확인 중", crate::theme::DIALOG_M)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("RAW 전체 내용을 확인하고 있습니다.");
                    if ui.button("재현 작업 취소").clicked() {
                        action = Action::ReplayCancel;
                    }
                });
        }
        action
    }
}

impl App {
    /// 파일 선택 취소는 기존 초안/보정을 유지하며 실제 파일 작업은 worker로 보낸다.
    pub(crate) fn browse_replay(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("재현 JSON", &["json"])
            .pick_file()
        {
            self.start_replay(Task::Read(path), None);
        }
    }

    /// 저장을 마친 현재 보정만 독립된 새 재현 파일로 내보낸다.
    pub(crate) fn export_replay(&mut self) {
        if let Some(destination) = rfd::FileDialog::new()
            .set_file_name("photo-reproduction.json")
            .save_file()
        {
            let record = Record::new(&self.spec, &self.environment, &self.export_options);
            self.start_replay(
                Task::Save {
                    destination,
                    record,
                },
                None,
            );
        }
    }

    /// 요청이 수락된 뒤에만 고정 대상·초안·취소 토큰을 기억한다.
    pub(crate) fn start_replay(&mut self, task: Task, apply: Option<EditSpec>) {
        if self.busy || self.replay.pending.is_some() {
            return;
        }
        let Some(photo) = self.current.clone() else {
            return;
        };
        let output = apply.and_then(|_| {
            self.presets
                .precision
                .as_ref()
                .filter(|e| e.reuse_output)
                .and_then(|e| e.replay.as_ref())
                .and_then(|p| {
                    p.record.output_options(&self.export_options).ok()?;
                    Some(p.record.output)
                })
        });
        let id = self.replay.next.wrapping_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        if self.request(library::Command::Replay(Box::new(Job {
            id,
            photo: photo.clone(),
            cancel: cancel.clone(),
            task,
        }))) {
            self.suspend_precision_preview();
            self.replay.next = id;
            self.replay.pending = Some(Pending {
                id,
                photo,
                base: self.spec,
                apply,
                output,
                cancel,
            });
            self.busy = true;
        }
    }

    /// UI 결과 도착 직전에도 같은 대상/편집인지 확인하며 취소·오래된 응답은 적용하지 않는다.
    pub(crate) fn receive_replay(&mut self, id: u64, result: Result<Option<Record>, String>) {
        if !self.replay.pending.as_ref().is_some_and(|p| p.id == id) {
            return;
        }
        let pending = self.replay.pending.take().unwrap();
        self.busy = false;
        if pending.cancel.load(Ordering::Relaxed) && !matches!(&result, Ok(None)) {
            self.info("재현 작업을 취소했습니다. 기존 편집은 유지됩니다.".into());
            return;
        }
        if self.spec != pending.base
            || !self.current.as_ref().is_some_and(|p| {
                p.id == pending.photo.id
                    && p.path == pending.photo.path
                    && p.revision == pending.photo.revision
            })
        {
            self.fail("재현 확인 중 대상 또는 보정이 바뀌었습니다. 다시 불러오세요.".into());
            return;
        }
        match result {
            Err(error) => {
                if let Some(edit) = &mut self.presets.precision {
                    edit.error = Some(error.clone());
                }
                self.fail(error);
            }
            Ok(None) => self.info("재현 JSON을 새 파일로 저장했습니다.".into()),
            Ok(Some(record)) => {
                if let Some(spec) = pending.apply {
                    self.history.observe(&pending.photo.id, self.spec, false);
                    self.spec = spec;
                    self.history.observe(&pending.photo.id, self.spec, false);
                    self.presets.precision = None;
                    self.dirty = true;
                    self.info("원본을 다시 확인하고 보정을 반영했습니다.".into());
                    if let Some(output) = pending.output {
                        self.save(crate::AfterSave::ReplayOutput(output));
                    }
                } else {
                    let mut edit = Precision::new(pending.photo.id.clone(), pending.base);
                    let spec = record.spec().expect("worker에서 검증한 기록");
                    edit.values = Field::all()
                        .map(|f| f.value(&spec).unwrap().to_string())
                        .collect();
                    edit.masks = spec.masks();
                    edit.color_edit = spec.color_edit();
                    edit.curve = crate::curve_editor::CurveEditor::new(spec.camera_look());
                    edit.changes_only = true;
                    edit.replay_note =
                        Some(record.describe(&self.environment, &self.export_options));
                    edit.replay = Some(Proof {
                        photo: pending.photo,
                        record,
                    });
                    self.presets.precision = Some(edit);
                    self.dirty = true;
                    self.info("원본이 같습니다. 차이를 검토한 뒤 ‘반영’을 누르세요.".into());
                }
            }
        }
    }

    /// 작업마다 독립된 토큰을 취소해 늦게 도착하는 성공 응답도 무효화한다.
    pub(crate) fn cancel_replay(&mut self) {
        if let Some(pending) = &self.replay.pending {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 서로 다른 카탈로그 ID와 같은 바이트의 원본 복사본을 준비한다.
    fn fixture() -> (tempfile::TempDir, Catalog, Photo, Catalog, Photo) {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Catalog::open(&dir.path().join("a.db")).unwrap();
        let mut b = Catalog::open(&dir.path().join("b.db")).unwrap();
        let first = dir.path().join("first.raw");
        let second = dir.path().join("second.raw");
        std::fs::write(&first, b"same source bytes").unwrap();
        std::fs::copy(&first, &second).unwrap();
        let mut photo = a.register(&first, &Default::default()).unwrap();
        let target = b.register(&second, &Default::default()).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.12345679);
        let mut curve = crate::curve_editor::CurveEditor::new(None);
        curve.enabled = true;
        curve.values[16][1] = "33000".into();
        spec.set_camera_look(curve.result().unwrap());
        a.save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        photo = a.load(&photo.id).unwrap();
        (dir, a, photo, b, target)
    }

    /// 독립 취소 토큰을 가진 작업을 만들며 외부 경로나 토큰을 공유하지 않는다.
    fn job(photo: &Photo, task: Task) -> Job {
        Job {
            id: 1,
            photo: photo.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
            task,
        }
    }

    /// 실제 해시/새 파일 공개를 거쳐 재현 기록을 준비한다.
    fn save(catalog: &mut Catalog, photo: &Photo, path: &Path) -> Record {
        run(
            catalog,
            job(
                photo,
                Task::Save {
                    destination: path.into(),
                    record: Record::new(&photo.spec, "GPU test", &Default::default()),
                },
            ),
            &AtomicBool::new(false),
        )
        .unwrap();
        Record::read(path).unwrap()
    }

    /// Basic 확장이 있으면 v8·52개 값으로 기록하고 정확히 되읽는다. 없으면 이전 버전 그대로다.
    #[test]
    fn basic_extension_record_is_v8_and_exact() {
        use photo_core::basic::{Basic, Slot};
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.25);
        let legacy = Record::new(&spec, "GPU", &Default::default());
        assert_eq!((legacy.version, legacy.values.len()), (5, 44));
        let mut basic = Basic::default();
        basic.set(Slot::Whites, 0.6);
        basic.set(Slot::Vibrance, -0.4);
        spec.set_basic(basic);
        let mut record = Record::new(&spec, "GPU", &Default::default());
        assert_eq!((record.version, record.values.len()), (8, preset::FULL));
        record.sha256 = "0".repeat(64);
        record.byte_size = 1;
        assert_eq!(record.spec().unwrap(), spec);
        record.values.truncate(44);
        assert!(record.spec().is_err(), "v8은 52개 값이 필요하다");
    }

    /// 다른 ID의 같은 RAW를 검토/재확인하고 DB 재개·XMP의 정확한 곡선/숫자를 복원한다.
    #[test]
    fn cross_catalog_replay_preserves_exact_edits() {
        let (dir, mut a, source, mut b, target) = fixture();
        assert_ne!(source.id, target.id);
        let path = dir.path().join("record.json");
        let record = save(&mut a, &source, &path);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("first.raw"));
        assert!(!text.contains(source.id.as_str()));
        let verified = run(
            &mut b,
            job(&target, Task::Read(path)),
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
        assert_eq!(verified.spec().unwrap(), source.spec);
        assert_eq!(b.load(&target.id).unwrap().spec, target.spec);
        let reviewed = run(
            &mut b,
            job(&target, Task::Verify(record)),
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
        let spec = reviewed.spec().unwrap();
        b.save(&target.id, target.revision, &spec, &target.selection)
            .unwrap();
        assert_eq!(
            Catalog::open(&dir.path().join("b.db"))
                .unwrap()
                .load(&target.id)
                .unwrap()
                .spec,
            source.spec
        );
        assert_eq!(
            photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&spec)).unwrap(),
            source.spec
        );
        assert_eq!(
            std::fs::read(source.path).unwrap(),
            std::fs::read(target.path).unwrap()
        );
    }

    /// 같은 크기/mtime로 바뀐 원본도 전체 해시로 거부하고 늦은 DB 변경·취소를 보존한다.
    #[test]
    fn changed_raw_revision_cancellation_and_destination_preserve_state() {
        let (dir, mut a, source, mut b, target) = fixture();
        let path = dir.path().join("record.json");
        let record = save(&mut a, &source, &path);
        let original = std::fs::read(&path).unwrap();
        let calls = std::cell::Cell::new(0);
        let cancelled_path = dir.path().join("cancelled.json");
        assert!(
            publish(&cancelled_path, "{}", || {
                calls.set(calls.get() + 1);
                calls.get() == 2
            })
            .is_err()
        );
        assert!(!cancelled_path.exists());
        assert!(
            run(
                &mut a,
                job(
                    &source,
                    Task::Save {
                        destination: path.clone(),
                        record: record.clone()
                    }
                ),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let cancelled = job(&target, Task::Read(path.clone()));
        cancelled.cancel.store(true, Ordering::Relaxed);
        assert!(run(&mut b, cancelled, &AtomicBool::new(false)).is_err());
        run(
            &mut b,
            job(&target, Task::Read(path)),
            &AtomicBool::new(false),
        )
        .unwrap();
        let modified = std::fs::metadata(&target.path).unwrap().modified().unwrap();
        std::fs::write(&target.path, b"DIFF source bytes").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&target.path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        assert!(
            run(
                &mut b,
                job(&target, Task::Verify(record.clone())),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(b.load(&target.id).unwrap().spec, target.spec);
        let mut changed = source.spec;
        changed.set_exposure_ev(1.0);
        a.save(&source.id, source.revision, &changed, &source.selection)
            .unwrap();
        assert!(
            run(
                &mut a,
                job(&source, Task::Verify(record)),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(a.load(&source.id).unwrap().spec, changed);
    }

    /// 잘못된 스키마/실행본/숫자/곡선/출력/해시와 큰 입력을 일괄 거부한다.
    #[test]
    fn rejects_invalid_and_unsupported_records() {
        let (dir, mut a, source, mut b, target) = fixture();
        let path = dir.path().join("record.json");
        let record = save(&mut a, &source, &path);
        let good = serde_json::to_value(&record).unwrap();
        let bad_path = dir.path().join("bad.json");
        for (key, value) in [
            ("engine", serde_json::json!("another")),
            ("version", serde_json::json!(99)),
            ("format", serde_json::json!("studio-precision")),
            ("sha256", serde_json::json!("xyz")),
            ("extra", serde_json::json!(true)),
            ("camera_curve", serde_json::json!([[0, 0, 0]])),
            ("byte_size", serde_json::json!(0)),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            std::fs::write(&bad_path, bad.to_string()).unwrap();
            assert!(Record::read(&bad_path).is_err(), "{key}");
        }
        for key in ["camera_curve", "values", "output", "sha256"] {
            let mut bad = good.clone();
            bad.as_object_mut().unwrap().remove(key);
            std::fs::write(&bad_path, bad.to_string()).unwrap();
            assert!(Record::read(&bad_path).is_err());
        }
        for (key, value) in [
            ("quality", serde_json::json!(0)),
            ("long_edge", serde_json::json!(65536)),
            ("path", serde_json::json!("arbitrary")),
        ] {
            let mut bad = good.clone();
            bad["output"][key] = value;
            std::fs::write(&bad_path, bad.to_string()).unwrap();
            assert!(Record::read(&bad_path).is_err());
        }
        let mut bad = good.clone();
        bad["values"][0] = serde_json::json!(1000);
        std::fs::write(&bad_path, bad.to_string()).unwrap();
        assert!(Record::read(&bad_path).is_err());
        let mut bad = good.clone();
        bad["camera_curve"][16][0] = serde_json::json!(0);
        std::fs::write(&bad_path, bad.to_string()).unwrap();
        assert!(Record::read(&bad_path).is_err());
        std::fs::write(&bad_path, vec![b' '; LIMIT as usize + 1]).unwrap();
        assert!(Record::read(&bad_path).is_err());
        let mut wrong = record.clone();
        wrong.sha256 = "0".repeat(64);
        assert!(
            run(
                &mut b,
                job(&target, Task::Verify(wrong)),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        let mut wrong_size = record;
        wrong_size.byte_size += 1;
        assert!(
            run(
                &mut b,
                job(&target, Task::Verify(wrong_size)),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(b.load(&target.id).unwrap().spec, target.spec);
    }

    /// 실제 검증한 기록을 App 초안으로 열고 출력/선별/기존 파일 보존을 검사할 준비를 한다.
    fn review_app() -> (tempfile::TempDir, App, Photo, Record) {
        let (dir, mut a, source, _b, target) = fixture();
        let path = dir.path().join("record.json");
        let mut record = save(&mut a, &source, &path);
        record.output = Output {
            format: export::Format::Png,
            quality: 83,
            long_edge: 320,
        };
        std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        let mut app = App::new(None);
        app.current = Some(target.clone());
        app.spec = target.spec;
        app.selection = target.selection.clone();
        app.export_options.suffix = "_owner".into();
        app.worker = Some(library::Worker::start(
            dir.path().join("b.db"),
            Arc::new(|| {}),
        ));
        app.start_replay(Task::Read(path), None);
        wait(&mut app);
        (dir, app, source, record)
    }

    /// 비교 중 수정/구도/오류·취소·기준 변경과 닫기는 정본/이력/출력 조건을 바꾸지 않는다.
    #[test]
    fn comparison_tracks_draft_and_restores_current_without_committing() {
        let (_dir, mut app, source, _record) = review_app();
        let base = app.spec;
        let options = app.export_options.clone();
        assert_eq!(app.display_spec(), base);
        app.presets.precision.as_mut().unwrap().preview = true;
        app.handle(Action::PrecisionPreview);
        assert!(app.dirty);
        assert_eq!(app.display_spec(), source.spec);
        app.presets.precision.as_mut().unwrap().before = true;
        assert_eq!(app.display_spec(), base);
        let edit = app.presets.precision.as_mut().unwrap();
        edit.before = false;
        edit.values[0] = "0.75".into();
        edit.values[9] = "0.15".into();
        let revised = edit.result().unwrap();
        assert_eq!(app.display_spec(), revised);
        app.presets.precision.as_mut().unwrap().values[31] = "invalid".into();
        assert_eq!(app.display_spec(), base);
        app.presets.precision.as_mut().unwrap().values[31] = "0".into();
        app.presets.precision.as_mut().unwrap().curve.values[16][0] = "0".into();
        assert_eq!(app.display_spec(), base);
        app.presets.precision.as_mut().unwrap().curve =
            crate::curve_editor::CurveEditor::new(source.spec.camera_look());
        app.current.as_mut().unwrap().revision += 1;
        assert_eq!(app.display_spec(), base);
        app.current.as_mut().unwrap().revision -= 1;
        assert_eq!(app.display_spec(), revised);
        assert!(app.pending_edit().is_none());
        assert_eq!(app.export_options, options);
        app.dirty = false;
        app.handle(Action::PrecisionClose);
        assert!(app.dirty);
        assert_eq!(app.display_spec(), base);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
    }

    /// 출력 재사용은 기본 해제이며 선택한 경우만 원본 재검사·저장 뒤 현재 사진으로 출력 창을 연다.
    #[test]
    fn explicit_output_reuse_waits_for_save_and_preserves_paths_and_history() {
        for reuse in [false, true] {
            let (dir, mut app, source, record) = review_app();
            let base = app.spec;
            let options = app.export_options.clone();
            let selection = app.selection.clone();
            let target = app.current.clone().unwrap();
            let preserved = dir.path().join("second_owner.png");
            std::fs::write(&preserved, b"owner output").unwrap();
            app.export_directory = Some(dir.path().into());
            app.recent_directory = Some(dir.path().into());
            app.export_plan_pending = true;
            let generation = app.export_plan_generation;
            let edit = app.presets.precision.as_mut().unwrap();
            assert!(!edit.reuse_output);
            edit.preview = true;
            edit.before = true;
            edit.reuse_output = reuse;
            app.handle(Action::PrecisionApply);
            assert_eq!(app.display_spec(), base);
            assert_eq!(app.export_options, options);
            assert!(app.export_selection.is_none());
            wait(&mut app);
            assert_eq!(app.spec, source.spec);
            assert_eq!(app.selection, selection);
            assert!(!app.exporting);
            if reuse {
                assert_eq!(app.export_options, record.output_options(&options).unwrap());
                assert_eq!(app.export_options.suffix, "_owner");
                assert!(app.export_directory.is_none());
                assert_eq!(app.recent_directory.as_deref(), Some(dir.path()));
                assert!(!app.export_plan_pending);
                assert!(app.export_plan_generation > generation);
                let photos = app.export_selection.as_ref().unwrap();
                assert_eq!(photos.len(), 1);
                assert_eq!(photos[0].id, target.id);
                assert_eq!(photos[0].spec, source.spec);
                assert_eq!(
                    Catalog::open(&dir.path().join("b.db"))
                        .unwrap()
                        .load(&target.id)
                        .unwrap()
                        .spec,
                    source.spec
                );
                app.export_directory = Some(dir.path().into());
                app.plan_export();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while app.export_plan_pending && std::time::Instant::now() < deadline {
                    app.poll_worker();
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                assert_eq!(
                    app.export_plan
                        .as_ref()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .conflicts,
                    vec![preserved.clone()]
                );
                app.handle(Action::ExportStart);
                assert!(!app.exporting);
                app.handle(Action::ExportClose);
            } else {
                assert_eq!(app.export_options, options);
                assert!(app.export_selection.is_none());
            }
            assert_eq!(std::fs::read(preserved).unwrap(), b"owner output");
            let output_after = app.export_options.clone();
            app.handle(Action::Undo);
            assert_eq!(app.spec, base);
            assert_eq!(app.export_options, output_after);
            app.handle(Action::Redo);
            assert_eq!(app.spec, source.spec);
        }
    }

    /// 해시 취소/원본 교체/저장 실패는 출력 설정과 기존 파일을 유지하고 출력 창을 열지 않는다.
    #[test]
    fn comparison_cancel_hash_failure_and_save_failure_do_not_reuse_output() {
        for failure in [0, 1, 2] {
            let (dir, mut app, _source, _record) = review_app();
            let base = app.spec;
            let options = app.export_options.clone();
            let edit = app.presets.precision.as_mut().unwrap();
            edit.preview = true;
            edit.reuse_output = true;
            if failure == 1 {
                let path = app.current.as_ref().unwrap().path.clone();
                std::fs::write(path, b"changed source").unwrap();
            }
            app.handle(Action::PrecisionApply);
            if failure == 0 {
                app.cancel_replay();
            }
            if failure == 2 {
                // UI 검증 성공을 받기 직전에 저장 CAS 충돌을 만들어 후속 저장만 실패시킨다.
                let pending = app.replay.pending.take().unwrap();
                let mut catalog = Catalog::open(&dir.path().join("b.db")).unwrap();
                let proof = app
                    .presets
                    .precision
                    .as_ref()
                    .unwrap()
                    .replay
                    .as_ref()
                    .unwrap()
                    .record
                    .clone();
                let mut newer = base;
                newer.set_exposure_ev(-0.25);
                catalog
                    .save(
                        &pending.photo.id,
                        pending.photo.revision,
                        &newer,
                        &pending.photo.selection,
                    )
                    .unwrap();
                let id = pending.id;
                app.replay.pending = Some(pending);
                app.receive_replay(id, Ok(Some(proof)));
            }
            wait(&mut app);
            assert_eq!(app.export_options, options);
            assert!(app.export_selection.is_none());
            assert!(!app.exporting);
            if failure != 2 {
                assert_eq!(app.spec, base);
                assert_eq!(app.display_spec(), base);
            } else {
                assert!(app.status_is_error);
                assert!(app.pending_edit().is_some());
            }
        }
    }

    /// worker 결과를 실시간으로 수집하며 큐가 끝나지 않으면 테스트가 명시적으로 실패한다.
    fn wait(app: &mut App) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.busy && std::time::Instant::now() < until {
            app.poll_worker();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!app.busy);
    }

    /// 실제 앱의 검토/재검사/취소·undo/redo는 원자적이며 늦은 성공을 받아도 덮지 않는다.
    #[test]
    fn app_review_apply_cancel_and_stale_result() {
        let (dir, mut a, source, _b, target) = fixture();
        let path = dir.path().join("record.json");
        let record = save(&mut a, &source, &path);
        let mut app = App::new(None);
        app.current = Some(target.clone());
        app.spec = target.spec;
        app.worker = Some(library::Worker::start(
            dir.path().join("b.db"),
            Arc::new(|| {}),
        ));
        app.poll_worker();
        app.start_replay(Task::Read(path.clone()), None);
        wait(&mut app);
        assert_eq!(app.spec, target.spec);
        assert_eq!(
            app.presets.precision.as_ref().unwrap().result().unwrap(),
            source.spec
        );
        app.handle(Action::PrecisionClose);
        assert_eq!(app.spec, target.spec);
        app.start_replay(Task::Read(path.clone()), None);
        wait(&mut app);
        app.handle(Action::PrecisionApply);
        assert!(app.busy);
        wait(&mut app);
        assert_eq!(app.spec, source.spec);
        app.handle(Action::Undo);
        assert_eq!(app.spec, target.spec);
        app.handle(Action::Redo);
        assert_eq!(app.spec, source.spec);
        app.start_replay(Task::Read(path.clone()), None);
        let id = app.replay.pending.as_ref().unwrap().id;
        app.receive_replay(id + 1, Ok(Some(record.clone())));
        assert!(app.busy);
        app.cancel_replay();
        app.receive_replay(id, Ok(Some(record.clone())));
        assert!(app.replay.pending.is_none());
        wait(&mut app);
        assert_eq!(app.spec, source.spec);
        app.start_replay(Task::Read(path), None);
        app.spec.set_exposure_ev(-0.5);
        let newer = app.spec;
        wait(&mut app);
        assert_eq!(app.spec, newer);
        assert!(app.status_is_error);
        app.start_replay(Task::Read(dir.path().join("record.json")), None);
        let id = app.replay.pending.as_ref().unwrap().id;
        app.receive(library::Event::Error {
            message: "worker stopped".into(),
            operation: library::Operation::Fatal,
        });
        assert!(app.replay.pending.is_none());
        app.receive_replay(id, Ok(Some(record)));
        assert_eq!(app.spec, newer);
    }

    /// 최소 창/배율별 실제 포인터로 비교·전후·출력 선택을 누르고 고정 버튼과 사진 영역을 확인한다.
    #[test]
    fn comparison_panel_pointer_footer_and_photo_space() {
        for ppp in [1.0, 1.5, 2.0] {
            let (_dir, mut app, source, _record) = review_app();
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx).unwrap();
            ctx.set_pixels_per_point(ppp);
            crate::theme::install(&ctx);
            let mut frame = |events: Vec<egui::Event>| {
                let mut action = Action::None;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("header")
                            .exact_height(95.0)
                            .show(ctx, |_| {});
                        egui::TopBottomPanel::bottom("status")
                            .exact_height(30.0)
                            .show(ctx, |_| {});
                        action = app.presets.precision_ui(ctx, false);
                        crate::view::ViewState::default().ui(ctx, false);
                    },
                );
                app.handle(action);
                assert!(crate::view::canvas(&ctx).unwrap().width() >= 350.0);
                (output, app.display_spec())
            };
            for _ in 0..4 {
                frame(vec![]);
            }
            for (label, expected) in [
                ("사진 비교", source.spec),
                ("적용 전 보기", EditSpec::neutral()),
                ("반영·저장 후 이 조건으로 출력 창 열기", EditSpec::neutral()),
            ] {
                let (output, _) = frame(vec![]);
                let position = |label: &str| {
                    output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                                let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                                assert!(s.clip_rect.contains_rect(rect), "{label} 잘림 ppp={ppp}");
                                assert!(rect.bottom() <= 600.0);
                                Some(rect.center())
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("{label} 없음"))
                };
                for footer in ["반영", "닫기", "재현 JSON 불러오기…"] {
                    position(footer);
                }
                let pos = position(label);
                for pressed in [true, false] {
                    let (_, shown) = frame(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ]);
                    if !pressed {
                        assert_eq!(shown, expected);
                    }
                }
            }
            assert!(app.presets.precision.as_ref().unwrap().reuse_output);
            assert!(app.export_selection.is_none());
            assert_eq!(app.spec, EditSpec::neutral());
        }
    }

    /// 취소 버튼은 busy 상태와 별개로 실제 포인터에서 동작하고 원래 편집을 보존한다.
    #[test]
    fn cancel_button_is_reachable() {
        let (_dir, _a, _source, _b, target) = fixture();
        let mut state = State::default();
        let cancel = Arc::new(AtomicBool::new(false));
        state.pending = Some(Pending {
            id: 1,
            photo: target.clone(),
            base: target.spec,
            apply: None,
            output: None,
            cancel,
        });
        let ctx = egui::Context::default();
        let mut action = Action::None;
        let mut output = egui::FullOutput::default();
        for _ in 0..4 {
            output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    action = state.ui(ctx);
                },
            );
        }
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "재현 작업 취소" => {
                    assert!(
                        s.clip_rect
                            .contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    );
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap();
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
                    action = state.ui(ctx);
                },
            );
        }
        assert!(matches!(action, Action::ReplayCancel));
    }
}

#[cfg(test)]
mod tiff_tests {
    use super::*;
    /// v3는 TIFF16을 재사용하며 구버전의 새 형식과 알 수 없는 비트 깊이를 추정하지 않는다.
    #[test]
    fn tiff_replay_version_and_format_validation() {
        let options = export::Options {
            format: export::Format::Tiff16,
            ..Default::default()
        };
        let mut record = Record::new(&EditSpec::neutral(), "test", &options);
        record.sha256 = "0".repeat(64);
        record.byte_size = 1;
        assert!(record.spec().is_ok());
        assert_eq!(
            record.output.options(&export::Options::default()).format,
            export::Format::Tiff16
        );
        record.version = 2;
        record.values.truncate(38);
        assert!(record.spec().is_err());
        record.output.format = export::Format::Png;
        assert!(record.spec().is_ok());
        let mut json = serde_json::to_value(record).unwrap();
        json["output"]["format"] = "Tiff8".into();
        assert!(serde_json::from_value::<Record>(json).is_err());
    }
}
