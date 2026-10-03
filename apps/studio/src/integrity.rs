//! DB·RAW·XMP·캐시·부속 파일을 읽기 전용으로 점검하고 제한 보고서로 내보낸다.
use crate::{Action, batch_history, user_presets, workspace, xmp_rebuild};
use photo_catalog::{Catalog, DatabaseCheck, PhotoId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const REPORT_VERSION: u32 = 1;
const REPORT_LIMIT: usize = 1024 * 1024;
const FINDING_LIMIT: usize = 1_000;

/// 전체 카탈로그와 현재 페이지 체크 사진을 구분한다.
#[derive(Clone, Debug)]
pub enum Scope {
    All,
    Selected(Vec<PhotoId>),
}

/// RAW 연결의 파일 상태와 저장된 내용 증거 상태다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawStatus {
    Online,
    Missing,
    StampChanged,
    HashMissing,
    Unreadable,
}

/// XMP 재구축 계약과 같은 병기 상태다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XmpStatus {
    Current,
    Missing,
    Pending,
    Conflict,
    Damaged,
}

/// 보고서에 경로나 원문 없이 포함할 비정상 사진 한 건이다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub photo_id: String,
    pub raw: RawStatus,
    pub xmp: XmpStatus,
    pub detail: String,
}

/// 파생 캐시 또는 선택 부속 파일의 정본과 구분된 상태다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub role: String,
    pub present: bool,
    pub healthy: bool,
    pub bytes: u64,
    pub entries: u64,
    pub detail: String,
}

/// 정본 검사 집계다. SQLite 세부 메시지는 제한된 수만 유지한다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseSummary {
    pub check: String,
    pub healthy: bool,
    pub schema_version: i64,
    pub photos: u64,
    pub missing_required_rows: u64,
    pub foreign_key_errors: u64,
    /// 전체 검사의 래스터 마스크 행/손상 수. 이전 보고서에는 없으므로 기본값 0이다.
    #[serde(default)]
    pub mask_raster_rows: u64,
    #[serde(default)]
    pub mask_raster_invalid: u64,
    /// 편집·이력·사전 설정·현재 세션 어디에도 없는 격자 행 수와 인코딩 바이트 합.
    #[serde(default)]
    pub mask_raster_unreferenced: u64,
    #[serde(default)]
    pub mask_raster_unreferenced_bytes: u64,
    /// 사전 설정 파일을 읽지 못해 미사용 여부를 판단하지 않았다(정리 금지).
    #[serde(default)]
    pub mask_raster_cleanup_blocked: bool,
    pub issues: Vec<String>,
    pub issues_truncated: bool,
    pub scope_token: String,
}

/// 점검 범위 전체 집계와 제한된 비정상 행이다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub version: u32,
    pub generated_unix_ms: u64,
    pub scope: String,
    pub database: DatabaseSummary,
    pub raw_counts: [u64; 5],
    pub xmp_counts: [u64; 5],
    pub attachments: Vec<Attachment>,
    pub findings: Vec<Finding>,
    pub findings_omitted: u64,
    pub next_actions: Vec<String>,
}

impl Report {
    /// 경로 없는 정상/경고 집계를 UI와 진단 기록용 한 줄로 만든다.
    pub fn summary(&self) -> String {
        format!(
            "DB {} · RAW 정상 {} / 경고 {} · XMP 최신 {} / 조치 {} · 부속 경고 {}",
            if self.database.healthy {
                "정상"
            } else {
                "경고"
            },
            self.raw_counts[0],
            self.raw_counts[1..].iter().sum::<u64>(),
            self.xmp_counts[0],
            self.xmp_counts[1..].iter().sum::<u64>(),
            self.attachments.iter().filter(|item| !item.healthy).count()
        )
    }

    /// 실패·변경 사진만 최신 기준으로 다시 점검할 안정 ID를 반환한다.
    pub fn retry_ids(&self) -> Vec<PhotoId> {
        self.findings
            .iter()
            .filter_map(|finding| PhotoId::parse(&finding.photo_id))
            .collect()
    }

    /// XMP 충돌·손상 상세만 기존 사진별 검토 범위로 전달한다.
    pub fn xmp_review_ids(&self) -> Vec<PhotoId> {
        self.findings
            .iter()
            .filter(|finding| matches!(finding.xmp, XmpStatus::Conflict | XmpStatus::Damaged))
            .filter_map(|finding| PhotoId::parse(&finding.photo_id))
            .collect()
    }
}

/// payload 해시를 포함해 저장 후 절단·변경을 검증하는 JSON 봉투다.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    payload_sha256: String,
    report: Report,
}

/// 모달의 범위·결과·저장 후 검증 상태다.
#[derive(Default)]
pub struct State {
    shown: bool,
    selected: Vec<PhotoId>,
    selected_only: bool,
    full_check: bool,
    pub pending: bool,
    pub report: Option<Report>,
    error: Option<String>,
    pub saved_path: Option<PathBuf>,
    verified: Option<String>,
}

impl State {
    /// 현재 체크 사진을 복사하고 새 읽기 전용 점검 화면을 연다.
    pub fn open(&mut self, selected: Vec<PhotoId>) {
        *self = Self {
            shown: true,
            selected,
            ..Self::default()
        };
    }

    /// 작업 중이거나 결과를 검토 중이면 다른 화면을 막는다.
    pub fn modal(&self) -> bool {
        self.shown
    }

    /// worker 결과를 현재 화면에 반영하고 이전 저장 검증을 폐기한다.
    pub fn inspected(&mut self, result: Result<Report, String>) {
        self.pending = false;
        self.saved_path = None;
        self.verified = None;
        match result {
            Ok(report) => {
                self.report = Some(report);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// 저장 후 worker가 확인한 해시·현재 스냅숏 결과를 표시한다.
    pub fn verified(&mut self, result: Result<String, String>) {
        self.pending = false;
        match result {
            Ok(message) => {
                self.verified = Some(message);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// 격자 정리 결과를 반영한다. 성공하면 표시 중인 미사용 수를 비운다.
    pub fn pruned(&mut self, result: Result<usize, String>) {
        self.pending = false;
        match result {
            Ok(removed) => {
                if let Some(report) = &mut self.report {
                    report.database.mask_raster_unreferenced = 0;
                    report.database.mask_raster_unreferenced_bytes = 0;
                    report.next_actions.retain(|a| !a.starts_with("6. "));
                }
                self.verified = Some(format!(
                    "사용되지 않는 마스크 격자 {removed}개를 정리했습니다."
                ));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// 최소 창에서도 목록만 스크롤하고 취소·저장·복구 행동은 아래에 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        if !self.shown {
            return Action::None;
        }
        let mut action = Action::None;
        crate::theme::dialog("카탈로그 무결성 점검", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(true)
            .default_width(crate::theme::DIALOG_XL)
            .max_height(ctx.content_rect().height() - 36.0)
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    crate::theme::error_text(ui, error);
                }
                if self.pending {
                    ui.spinner();
                    ui.label("DB·RAW·XMP·캐시 범위를 읽고 있습니다. 현재 파일 경계에서 취소합니다.");
                } else if let Some(report) = &self.report {
                    ui.heading("읽기 전용 점검 결과");
                    ui.label(report.summary());
                    ui.weak(format!("범위 토큰: {}", &report.database.scope_token[..16]));
                    egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                        for action_name in &report.next_actions {
                            ui.label(format!("다음 행동 · {action_name}"));
                        }
                        for item in &report.attachments {
                            ui.label(format!(
                                "{} · {} · {} bytes · {}",
                                item.role,
                                if item.healthy { "정상" } else { "경고" },
                                item.bytes,
                                item.detail
                            ));
                        }
                        for finding in &report.findings {
                            ui.label(format!(
                                "{} · RAW {:?} · XMP {:?} · {}",
                                finding.photo_id, finding.raw, finding.xmp, finding.detail
                            ));
                        }
                        if report.findings_omitted > 0 {
                            ui.weak(format!("비정상 상세 {}건은 보고서 상한으로 생략", report.findings_omitted));
                        }
                    });
                } else {
                    ui.heading("점검 범위");
                    ui.radio_value(&mut self.selected_only, false, "전체 카탈로그");
                    ui.add_enabled_ui(!self.selected.is_empty(), |ui| {
                        ui.radio_value(
                            &mut self.selected_only,
                            true,
                            format!("선택한 사진 {}장", self.selected.len()),
                        );
                    });
                    ui.checkbox(&mut self.full_check, "SQLite 전체 페이지 검사 (느림)");
                    ui.label("기본 검사는 quick_check입니다. 점검은 DB·RAW·XMP·캐시를 수정하지 않습니다.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.pending {
                        if crate::theme::button(ui, "취소").clicked() {
                            action = Action::IntegrityCancel;
                        }
                    } else if self.report.is_none() {
                        if ui.button("점검 시작").clicked() {
                            action = Action::IntegrityInspect {
                                scope: if self.selected_only {
                                    Scope::Selected(self.selected.clone())
                                } else {
                                    Scope::All
                                },
                                full: self.full_check,
                            };
                        }
                    } else {
                        if ui.button("제한 보고서 저장…").clicked() {
                            action = Action::IntegritySave;
                        }
                        if let Some(path) = &self.saved_path
                            && ui.button("저장 보고서·현재 범위 재검증").clicked()
                        {
                            action = Action::IntegrityVerify(path.clone());
                        }
                        if !self.report.as_ref().unwrap().retry_ids().is_empty()
                            && ui.button("표시된 경고만 재검사").clicked()
                        {
                            action = Action::IntegrityInspect {
                                scope: Scope::Selected(self.report.as_ref().unwrap().retry_ids()),
                                full: false,
                            };
                        }
                        let database = &self.report.as_ref().unwrap().database;
                        if database.mask_raster_unreferenced > 0
                            && !database.mask_raster_cleanup_blocked
                            && ui
                                .button(format!(
                                    "사용되지 않는 마스크 격자 {}개 정리",
                                    database.mask_raster_unreferenced
                                ))
                                .on_hover_text(
                                    "편집·이력·작업 되돌리기·복구·XMP 기준·사전 설정·현재 세션에서 \
                                     참조하지 않는 격자만 지웁니다. 되돌릴 수 없습니다.",
                                )
                                .clicked()
                        {
                            action = Action::IntegrityPruneMasks;
                        }
                        if !self.report.as_ref().unwrap().database.healthy
                            && ui.button("백업 복원으로 이동").clicked()
                        {
                            action = Action::IntegrityRestore;
                        }
                        if self.report.as_ref().unwrap().raw_counts[1..].iter().sum::<u64>() > 0
                            && ui.button("원본 재연결로 이동").clicked()
                        {
                            action = Action::IntegrityRelink;
                        }
                        if self.report.as_ref().unwrap().xmp_counts[3..].iter().sum::<u64>() > 0
                            && ui.button("XMP 검토로 이동").clicked()
                        {
                            action = Action::IntegrityXmpReview;
                        }
                        if self.report.as_ref().unwrap().xmp_counts[1..3].iter().sum::<u64>() > 0
                            && ui.button("XMP 재구축으로 이동").clicked()
                        {
                            action = Action::IntegrityXmpRebuild;
                        }
                    }
                    if !self.pending && crate::theme::button(ui, "닫기").clicked() {
                        action = Action::IntegrityClose;
                    }
                });
                if let Some(message) = &self.verified {
                    ui.label(message);
                }
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            action = if self.pending {
                Action::IntegrityCancel
            } else {
                Action::IntegrityClose
            };
        }
        action
    }
}

/// 카탈로그와 파일 경계를 한 worker에서 읽되 정본과 부속 파일을 변경하지 않는다.
pub fn inspect(
    catalog: &Catalog,
    catalog_path: &Path,
    scope: Scope,
    full: bool,
    cancelled: &(impl Fn() -> bool + Sync),
) -> Result<Report, String> {
    let ids = match &scope {
        Scope::All => None,
        Scope::Selected(ids) => Some(ids.as_slice()),
    };
    let db = catalog
        .integrity_snapshot(if full {
            DatabaseCheck::Full
        } else {
            DatabaseCheck::Quick
        })
        .map_err(|error| error.to_string())?;
    if cancelled() {
        return Err("카탈로그 무결성 점검을 취소했습니다.".into());
    }
    let relink = catalog
        .relink_sources(ids)
        .map_err(|error| error.to_string())?;
    let xmp_sources = catalog
        .xmp_rebuild_sources(ids)
        .map_err(|error| error.to_string())?;
    let xmp = xmp_rebuild::inventory(xmp_sources, cancelled)?;
    let raw_by_id: HashMap<_, _> = relink
        .iter()
        .map(|source| (source.id.as_str().to_owned(), raw_status(source)))
        .collect();
    let mut raw_counts = [0_u64; 5];
    let mut xmp_counts = [0_u64; 5];
    let mut findings = Vec::new();
    let mut finding_total = 0_u64;
    for row in xmp.rows {
        if cancelled() {
            return Err("카탈로그 무결성 점검을 취소했습니다.".into());
        }
        let raw = raw_by_id
            .get(row.source.photo.id.as_str())
            .copied()
            .unwrap_or(RawStatus::Unreadable);
        let xmp = xmp_status(row.status);
        raw_counts[raw_index(raw)] += 1;
        xmp_counts[xmp_index(xmp)] += 1;
        if raw != RawStatus::Online || xmp != XmpStatus::Current {
            finding_total += 1;
            if findings.len() < FINDING_LIMIT {
                findings.push(Finding {
                    photo_id: row.source.photo.id.as_str().to_owned(),
                    raw,
                    xmp,
                    detail: bounded_detail(&row.detail),
                });
            }
        }
    }
    let attachments = inspect_attachments(catalog_path);
    let database = DatabaseSummary {
        check: if full { "full" } else { "quick" }.into(),
        healthy: db.healthy(),
        schema_version: db.schema_version,
        photos: db.photo_count,
        missing_required_rows: db.missing_required_rows,
        foreign_key_errors: db.foreign_key_errors,
        mask_raster_rows: db.mask_raster_rows,
        mask_raster_invalid: db.mask_raster_invalid,
        mask_raster_unreferenced: 0,
        mask_raster_unreferenced_bytes: 0,
        mask_raster_cleanup_blocked: false,
        issues: db.issues,
        issues_truncated: db.issues_truncated,
        scope_token: db.scope_token,
    };
    let next_actions = recovery_actions(&database, &raw_counts, &xmp_counts, &attachments);
    Ok(Report {
        version: REPORT_VERSION,
        generated_unix_ms: now_ms(),
        scope: match scope {
            Scope::All => "all".into(),
            Scope::Selected(_) => "selected".into(),
        },
        database,
        raw_counts,
        xmp_counts,
        attachments,
        findings,
        findings_omitted: finding_total.saturating_sub(FINDING_LIMIT as u64),
        next_actions,
    })
}

/// 미사용 래스터 마스크 격자 현황을 보고서에 붙인다. `keep`은 사전 설정·현재 세션이
/// 참조하는 주소이며, 그것을 모으지 못했으면(`Err`) 판단을 막고 정리 버튼을 숨긴다.
pub fn attach_mask_usage(
    report: &mut Report,
    catalog: &Catalog,
    keep: Result<std::collections::HashSet<photo_catalog::MaskRasterId>, String>,
) -> Result<(), String> {
    let database = &mut report.database;
    match keep {
        Ok(keep) => {
            let usage = catalog
                .mask_raster_usage(&keep)
                .map_err(|error| error.to_string())?;
            database.mask_raster_unreferenced = usage.unreferenced;
            database.mask_raster_unreferenced_bytes = usage.unreferenced_bytes;
            database.mask_raster_cleanup_blocked = false;
            if usage.unreferenced > 0 {
                report.next_actions.push(format!(
                    "6. 사용되지 않는 마스크 격자 {}개({} bytes) 정리 가능",
                    usage.unreferenced, usage.unreferenced_bytes
                ));
            }
        }
        Err(error) => {
            database.mask_raster_unreferenced = 0;
            database.mask_raster_unreferenced_bytes = 0;
            database.mask_raster_cleanup_blocked = true;
            report.next_actions.push(format!(
                "6. 사전 설정을 읽지 못해 마스크 격자 정리를 막았습니다: {}",
                bounded_detail(&error)
            ));
        }
    }
    if report.next_actions.len() > 1 {
        report.next_actions.retain(|a| a != "추가 복구 필요 없음");
    }
    Ok(())
}

/// 저장 RAW stamp와 현재 파일 메타데이터를 비교하며 해시 부재도 별도 경고한다.
fn raw_status(source: &photo_catalog::RelinkSource) -> RawStatus {
    let metadata = match fs::metadata(&source.path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return RawStatus::Unreadable,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return RawStatus::Missing,
        Err(_) => return RawStatus::Unreadable,
    };
    let stamp = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos().to_string());
    if metadata.len() != source.byte_size as u64
        || stamp.as_deref() != Some(source.modified_stamp.as_str())
    {
        RawStatus::StampChanged
    } else if source.sha256.is_none() {
        RawStatus::HashMissing
    } else {
        RawStatus::Online
    }
}

/// 재구축 인벤토리 상태를 보고서의 다섯 상태로 접는다.
fn xmp_status(status: xmp_rebuild::RowStatus) -> XmpStatus {
    match status {
        xmp_rebuild::RowStatus::Current | xmp_rebuild::RowStatus::Rebuilt => XmpStatus::Current,
        xmp_rebuild::RowStatus::Missing => XmpStatus::Missing,
        xmp_rebuild::RowStatus::Pending => XmpStatus::Pending,
        xmp_rebuild::RowStatus::Conflict => XmpStatus::Conflict,
        xmp_rebuild::RowStatus::Damaged
        | xmp_rebuild::RowStatus::Failed
        | xmp_rebuild::RowStatus::Cancelled => XmpStatus::Damaged,
    }
}

/// RAW 상태를 고정 배열 집계 위치로 바꾼다.
fn raw_index(status: RawStatus) -> usize {
    match status {
        RawStatus::Online => 0,
        RawStatus::Missing => 1,
        RawStatus::StampChanged => 2,
        RawStatus::HashMissing => 3,
        RawStatus::Unreadable => 4,
    }
}

/// XMP 상태를 고정 배열 집계 위치로 바꾼다.
fn xmp_index(status: XmpStatus) -> usize {
    match status {
        XmpStatus::Current => 0,
        XmpStatus::Missing => 1,
        XmpStatus::Pending => 2,
        XmpStatus::Conflict => 3,
        XmpStatus::Damaged => 4,
    }
}

/// 캐시와 세 부속 파일을 정본 손상과 분리해 읽기 전용으로 검사한다.
fn inspect_attachments(catalog_path: &Path) -> Vec<Attachment> {
    let thumb = suffixed(catalog_path, ".thumb-cache.sqlite");
    let preview = suffixed(catalog_path, ".preview-cache.sqlite");
    let thumb_result = photo_catalog::cache::inspect(&thumb, false);
    let preview_result = photo_catalog::cache::inspect(&preview, true);
    let workspace_path = adjacent(catalog_path, ".workspace.json");
    let preset_path = adjacent(catalog_path, ".presets.json");
    let history_path = adjacent(catalog_path, ".batch-history.json");
    let (_, workspace_result) = workspace::Store::open(catalog_path);
    let (_, preset_result) = user_presets::Store::open(catalog_path);
    let (_, history_result) = batch_history::Store::open(catalog_path);
    vec![
        cache_attachment("thumbnail_cache", thumb_result),
        cache_attachment("preview_cache", preview_result),
        file_attachment("workspace", &workspace_path, workspace_result.map(|_| ())),
        file_attachment("user_presets", &preset_path, preset_result.map(|_| ())),
        file_attachment("batch_history", &history_path, history_result.map(|_| ())),
    ]
}

/// DB 경로 문자열 뒤에 캐시 접미사를 붙인다.
fn suffixed(catalog: &Path, suffix: &str) -> PathBuf {
    let mut value = catalog.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

/// DB 파일명 옆 부속 JSON 경로를 만든다.
fn adjacent(catalog: &Path, suffix: &str) -> PathBuf {
    catalog.with_file_name(format!(
        "{}{}",
        catalog.file_name().unwrap_or_default().to_string_lossy(),
        suffix
    ))
}

/// 캐시 검사 결과를 공통 부속 파일 표현으로 바꾼다.
fn cache_attachment(role: &str, item: photo_catalog::cache::Integrity) -> Attachment {
    Attachment {
        role: role.into(),
        present: item.present,
        healthy: item.healthy,
        bytes: item.bytes,
        entries: item.entries,
        detail: bounded_detail(&item.detail),
    }
}

/// 선택 부속 JSON의 누락은 정상 선택 상태로, 손상은 경고로 분류한다.
fn file_attachment(role: &str, path: &Path, result: Result<(), String>) -> Attachment {
    let metadata = fs::metadata(path).ok();
    let present = metadata.is_some();
    let bytes = metadata.map_or(0, |metadata| metadata.len());
    let (healthy, detail) = match result {
        Ok(()) if present => (true, "형식·상한 정상".into()),
        Ok(()) => (true, "없음 · 선택 부속 파일".into()),
        Err(error) => (false, bounded_detail(&error)),
    };
    Attachment {
        role: role.into(),
        present,
        healthy,
        bytes,
        entries: 0,
        detail,
    }
}

/// 보고서와 진단에 들어갈 상세를 512자로 제한하고 경로는 넣지 않는다.
fn bounded_detail(detail: &str) -> String {
    let mut value: String = detail.chars().take(512).collect();
    if detail.chars().count() > 512 {
        value.push_str(" [잘림]");
    }
    value
}

/// 경고 범위에 따라 자동 실행 없는 안전한 복구 순서를 만든다.
fn recovery_actions(
    database: &DatabaseSummary,
    raw: &[u64; 5],
    xmp: &[u64; 5],
    attachments: &[Attachment],
) -> Vec<String> {
    let mut actions = Vec::new();
    if !database.healthy {
        actions.push("1. 검증된 카탈로그 백업을 새 파일로 복원".into());
    }
    if raw[1..].iter().sum::<u64>() > 0 {
        actions.push("2. 원본 연결 확인 또는 원본 루트 일괄 재연결".into());
    }
    if xmp[3] + xmp[4] > 0 {
        actions.push("3. 충돌·손상 XMP를 사진별 검토".into());
    }
    if xmp[1] + xmp[2] > 0 {
        actions.push("4. 카탈로그 정본에서 XMP 재구축".into());
    }
    if attachments.iter().any(|item| !item.healthy) {
        actions.push("5. 캐시는 재생성하고 부속 JSON 원문은 보존한 채 확인".into());
    }
    if actions.is_empty() {
        actions.push("추가 복구 필요 없음".into());
    }
    actions
}

/// 보고서 생성 시각을 Unix 밀리초로 제한 변환한다.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

/// 경로 확장자에 따라 JSON 또는 사람이 읽는 제한 텍스트를 새 파일로 저장한다.
pub fn save(path: &Path, report: &Report) -> Result<(), String> {
    let payload = serde_json::to_vec(report).map_err(|error| error.to_string())?;
    let hash = format!("{:x}", Sha256::digest(&payload));
    let bytes = if path.extension().is_some_and(|extension| extension == "txt") {
        text_report(report, &hash).into_bytes()
    } else {
        serde_json::to_vec_pretty(&Envelope {
            version: REPORT_VERSION,
            payload_sha256: hash,
            report: report.clone(),
        })
        .map_err(|error| error.to_string())?
    };
    if bytes.len() > REPORT_LIMIT {
        return Err("무결성 보고서가 1MiB 상한을 넘습니다.".into());
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    temp.write_all(&bytes).map_err(|error| error.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temp.persist_noclobber(path)
        .map_err(|error| error.error.to_string())?;
    Ok(())
}

/// JSON과 같은 집계·안정 ID만 포함하는 사람이 읽는 텍스트를 만든다.
fn text_report(report: &Report, hash: &str) -> String {
    let mut text = format!(
        "Photo Editor 카탈로그 무결성 보고서 v{}\npayload_sha256: {hash}\n{}\nscope: {}\n경로·XMP 원문·사진 픽셀 비포함 · 자동 전송 없음\n\n",
        report.version,
        report.summary(),
        report.scope
    );
    text.push_str(&format!(
        "database_check: {} healthy={} photos={} missing_required={} foreign_keys={} mask_rasters={} mask_rasters_invalid={}\nscope_token: {}\nraw_counts: {:?}\nxmp_counts: {:?}\nfindings_omitted: {}\n\n",
        report.database.check,
        report.database.healthy,
        report.database.photos,
        report.database.missing_required_rows,
        report.database.foreign_key_errors,
        report.database.mask_raster_rows,
        report.database.mask_raster_invalid,
        report.database.scope_token,
        report.raw_counts,
        report.xmp_counts,
        report.findings_omitted
    ));
    for action in &report.next_actions {
        text.push_str(&format!("{action}\n"));
    }
    for item in &report.attachments {
        text.push_str(&format!(
            "attachment={} present={} healthy={} bytes={} entries={} {}\n",
            item.role, item.present, item.healthy, item.bytes, item.entries, item.detail
        ));
    }
    for finding in &report.findings {
        text.push_str(&format!(
            "{} raw={:?} xmp={:?} {}\n",
            finding.photo_id, finding.raw, finding.xmp, finding.detail
        ));
    }
    text
}

/// 저장한 JSON의 버전·payload 해시와 현재 DB 범위 토큰을 다시 확인한다.
pub fn verify_saved(path: &Path, catalog: &Catalog) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(REPORT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > REPORT_LIMIT {
        return Err("저장 보고서가 1MiB 상한을 넘습니다.".into());
    }
    let envelope: Envelope = serde_json::from_slice(&bytes)
        .map_err(|_| "재검증은 JSON 무결성 보고서만 지원합니다.".to_owned())?;
    if envelope.version != REPORT_VERSION || envelope.report.version != REPORT_VERSION {
        return Err("지원하지 않는 무결성 보고서 버전입니다.".into());
    }
    let payload = serde_json::to_vec(&envelope.report).map_err(|error| error.to_string())?;
    let hash = format!("{:x}", Sha256::digest(&payload));
    if hash != envelope.payload_sha256 {
        return Err("저장 보고서 payload SHA-256이 일치하지 않습니다.".into());
    }
    let current = catalog
        .integrity_snapshot(DatabaseCheck::Quick)
        .map_err(|error| error.to_string())?;
    if current.scope_token != envelope.report.database.scope_token
        || current.photo_count != envelope.report.database.photos
    {
        return Err("보고서 저장 뒤 카탈로그 범위가 변경되었습니다. 다시 점검하세요.".into());
    }
    Ok(format!(
        "보고서 SHA-256·버전·현재 {}장 범위 일치",
        current.photo_count
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::PhotoMetadata;

    /// 정상·누락·stamp 변경·해시 없음과 XMP 상태를 경로 없이 집계한다.
    #[test]
    fn inspection_classifies_boundaries_without_paths() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut ids = Vec::new();
        for index in 0..3 {
            let raw = dir.path().join(format!("private-{index}.dng"));
            fs::write(&raw, format!("raw-{index}")).unwrap();
            ids.push(
                catalog
                    .register(&raw, &PhotoMetadata::default())
                    .unwrap()
                    .id,
            );
        }
        for id in &ids {
            catalog.verify_source(id, || false).unwrap();
        }
        fs::remove_file(dir.path().join("private-1.dng")).unwrap();
        fs::write(dir.path().join("private-2.dng"), b"changed-content").unwrap();
        let report = inspect(&catalog, &db, Scope::All, false, &|| false).unwrap();
        assert!(report.database.healthy);
        assert_eq!(report.raw_counts[0], 1);
        assert_eq!(report.raw_counts[1], 1);
        assert_eq!(report.raw_counts[2], 1);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("private-"));
        assert!(ids.iter().all(|id| json.contains(id.as_str())));
    }

    /// JSON 보고서는 새 파일에만 저장되고 해시·현재 범위를 다시 확인한다.
    #[test]
    fn report_round_trip_detects_catalog_change_and_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let raw = dir.path().join("raw.dng");
        fs::write(&raw, b"raw").unwrap();
        catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let report = inspect(&catalog, &db, Scope::All, false, &|| false).unwrap();
        let path = dir.path().join("report.json");
        save(&path, &report).unwrap();
        assert!(verify_saved(&path, &catalog).unwrap().contains("1장"));
        assert!(save(&path, &report).is_err());
        let text_path = dir.path().join("report.txt");
        save(&text_path, &report).unwrap();
        let text = fs::read_to_string(&text_path).unwrap();
        assert!(text.contains("payload_sha256:"));
        assert!(text.contains("database_check: quick"));
        assert!(!text.contains(raw.to_string_lossy().as_ref()));
        assert!(verify_saved(&text_path, &catalog).is_err());
        let tampered = dir.path().join("tampered.json");
        let mut envelope: Envelope = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        envelope.report.scope = "tampered".into();
        fs::write(&tampered, serde_json::to_vec_pretty(&envelope).unwrap()).unwrap();
        assert!(verify_saved(&tampered, &catalog).is_err());
        let second = dir.path().join("second.dng");
        fs::write(&second, b"second").unwrap();
        let mut concurrent = Catalog::open(&db).unwrap();
        concurrent
            .register(&second, &PhotoMetadata::default())
            .unwrap();
        assert!(verify_saved(&path, &catalog).is_err());
    }

    /// 취소는 보고서 일부를 정상 결과로 공개하지 않는다.
    #[test]
    fn cancelled_inspection_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let catalog = Catalog::open(&db).unwrap();
        assert!(inspect(&catalog, &db, Scope::All, false, &|| true).is_err());
    }

    /// 중첩 도형에서 고정 행동 버튼의 논리 중심을 찾는다.
    fn shape_text_center(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::epaint::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| shape_text_center(shape, label)),
            _ => None,
        }
    }

    /// 최소 창과 세 DPI에서 긴 경고 목록 아래 보고서 저장 행동이 고정 영역에 남는다.
    #[test]
    fn long_findings_keep_report_action_reachable_at_minimum_window() {
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.open(Vec::new());
            state.report = Some(Report {
                version: 1,
                generated_unix_ms: 0,
                scope: "all".into(),
                database: DatabaseSummary {
                    check: "quick".into(),
                    healthy: false,
                    schema_version: 5,
                    photos: 100,
                    missing_required_rows: 1,
                    foreign_key_errors: 0,
                    mask_raster_rows: 0,
                    mask_raster_invalid: 0,
                    mask_raster_unreferenced: 3,
                    mask_raster_unreferenced_bytes: 30,
                    mask_raster_cleanup_blocked: false,
                    issues: vec!["긴 DB 경고".repeat(20)],
                    issues_truncated: false,
                    scope_token: "0".repeat(64),
                },
                raw_counts: [0, 100, 0, 0, 0],
                xmp_counts: [0, 0, 0, 100, 0],
                attachments: Vec::new(),
                findings: (0..100)
                    .map(|index| Finding {
                        photo_id: format!("{index:032x}"),
                        raw: RawStatus::Missing,
                        xmp: XmpStatus::Conflict,
                        detail: "긴 경고 설명".repeat(20),
                    })
                    .collect(),
                findings_omitted: 0,
                next_actions: vec!["1. 백업 복원".into()],
            });
            assert_eq!(state.report.as_ref().unwrap().xmp_review_ids().len(), 100);
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let input = || egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(input(), |ctx| {
                    state.ui(ctx);
                }));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "제한 보고서 저장…"))
                .expect("고정 보고서 저장 버튼");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: input().screen_rect,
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
                    |ctx| action = state.ui(ctx),
                );
            }
            assert!(matches!(action, Action::IntegritySave));
        }
    }

    /// 편집·사전 설정·세션 참조 격자는 남기고 미사용만 지우며, 사전 설정을 못 읽으면 거부한다.
    #[test]
    fn mask_grid_cleanup_keeps_edits_presets_and_session() {
        use photo_catalog::MaskRasterId;
        use photo_core::{masks, raster_mask::RasterMask};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let raw = dir.path().join("raw.dng");
        fs::write(&raw, b"raw").unwrap();
        let grid = |v: u8| RasterMask::from_alpha(4, 4, vec![v; 16]).unwrap();
        let raster_masks = |id: MaskRasterId| {
            let mut m = masks::Masks::default();
            m.0[0] = masks::Mask::raster(id.0);
            m
        };
        let (edited, preset, session, orphan) = {
            let mut catalog = Catalog::open(&db).unwrap();
            let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
            let ids: Vec<_> = (1..=4)
                .map(|v| catalog.put_mask_raster(&grid(v)).unwrap())
                .collect();
            let mut spec = photo_core::edit::EditSpec::neutral();
            spec.set_masks(raster_masks(ids[0]));
            catalog
                .save(&photo.id, photo.revision, &spec, &photo.selection)
                .unwrap();
            (ids[0], ids[1], ids[2], ids[3])
        };
        let (mut store, _) = crate::user_presets::Store::open(&db);
        let mut definition = crate::user_presets::Definition::capture(
            "격자".into(),
            [true, false, false],
            &photo_core::edit::EditSpec::neutral(),
        );
        definition.masks = Some(raster_masks(preset).values().to_vec());
        store
            .change(crate::user_presets::Change::Add(definition))
            .unwrap();
        let worker = crate::library::Worker::start(db.clone(), std::sync::Arc::new(|| {}));
        let keep = std::collections::HashSet::from([session]);
        let receive = |pick: &dyn Fn(crate::library::Event) -> Option<Result<u64, String>>| loop {
            let event = worker
                .events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            if let Some(result) = pick(event) {
                break result;
            }
        };
        let inspected = |event| match event {
            crate::library::Event::IntegrityInspected(result) => Some(result.map(|report| {
                assert!(!report.database.mask_raster_cleanup_blocked);
                report.database.mask_raster_unreferenced
            })),
            _ => None,
        };
        let pruned = |event| match event {
            crate::library::Event::MaskRastersPruned(result) => Some(result.map(|n| n as u64)),
            _ => None,
        };
        worker
            .request(crate::library::Command::IntegrityInspect {
                scope: Scope::All,
                full: false,
                keep: keep.clone(),
            })
            .unwrap();
        assert_eq!(receive(&inspected), Ok(1));
        worker
            .request(crate::library::Command::MaskRasterPrune { keep: keep.clone() })
            .unwrap();
        assert_eq!(receive(&pruned), Ok(1));
        {
            let catalog = Catalog::open(&db).unwrap();
            for id in [edited, preset, session] {
                assert!(catalog.mask_raster(&id).unwrap().is_some());
            }
            assert!(catalog.mask_raster(&orphan).unwrap().is_none());
        }
        // 사전 설정 파일을 읽지 못하면 판단·정리를 모두 막는다.
        drop(worker);
        let presets = dir.path().join("catalog.sqlite.presets.json");
        fs::write(&presets, b"{broken").unwrap();
        let worker = crate::library::Worker::start(db.clone(), std::sync::Arc::new(|| {}));
        worker
            .request(crate::library::Command::MaskRasterPrune {
                keep: Default::default(),
            })
            .unwrap();
        let receive = |pick: &dyn Fn(crate::library::Event) -> Option<Result<u64, String>>| loop {
            let event = worker
                .events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            if let Some(result) = pick(event) {
                break result;
            }
        };
        assert!(receive(&pruned).is_err());
        let catalog = Catalog::open(&db).unwrap();
        assert!(catalog.mask_raster(&preset).unwrap().is_some());
        assert!(catalog.mask_raster(&session).unwrap().is_some());
    }

    /// 사전 설정을 읽지 못한 보고서는 정리를 막고 이유를 다음 행동에 남긴다.
    #[test]
    fn blocked_mask_usage_hides_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        catalog
            .put_mask_raster(
                &photo_core::raster_mask::RasterMask::from_alpha(1, 1, vec![5]).unwrap(),
            )
            .unwrap();
        let mut report = inspect(&catalog, &db, Scope::All, false, &|| false).unwrap();
        attach_mask_usage(&mut report, &catalog, Ok(Default::default())).unwrap();
        assert_eq!(report.database.mask_raster_unreferenced, 1);
        assert!(report.next_actions.iter().any(|a| a.starts_with("6. ")));
        assert!(
            !report
                .next_actions
                .iter()
                .any(|a| a == "추가 복구 필요 없음")
        );
        attach_mask_usage(&mut report, &catalog, Err("x".into())).unwrap();
        assert!(report.database.mask_raster_cleanup_blocked);
        assert_eq!(report.database.mask_raster_unreferenced, 0);
        let mut state = State::default();
        state.inspected(Ok(report));
        state.pruned(Ok(0));
        assert!(state.verified.is_some());
    }

    /// worker 명령은 점검과 저장 보고서 재검증 결과를 비차단 이벤트로 돌려준다.
    #[test]
    fn worker_inspection_and_verification_pipeline() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let raw = dir.path().join("raw.dng");
        fs::write(&raw, b"raw").unwrap();
        Catalog::open(&db)
            .unwrap()
            .register(&raw, &PhotoMetadata::default())
            .unwrap();
        let worker = crate::library::Worker::start(db.clone(), std::sync::Arc::new(|| {}));
        worker
            .request(crate::library::Command::IntegrityInspect {
                scope: Scope::All,
                full: false,
                keep: Default::default(),
            })
            .unwrap();
        let report = loop {
            match worker
                .events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
            {
                crate::library::Event::IntegrityInspected(Ok(report)) => break report,
                _ => continue,
            }
        };
        let path = dir.path().join("integrity.json");
        save(&path, &report).unwrap();
        worker
            .request(crate::library::Command::IntegrityVerify(path))
            .unwrap();
        loop {
            match worker
                .events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
            {
                crate::library::Event::IntegrityVerified(Ok(message)) => {
                    assert!(message.contains("1장"));
                    break;
                }
                _ => continue,
            }
        }
    }

    /// 1만 사진 점검의 제한 상세와 시간·메모리를 release에서 명시적으로 잰다.
    #[test]
    #[ignore = "로드맵 25 1만 사진 무결성 release 측정: 명시적으로 실행"]
    fn ten_thousand_integrity_probe() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let seeded = std::time::Instant::now();
        for index in 0usize..10_000 {
            let folder = dir.path().join(format!("{:03}", index / 100));
            fs::create_dir_all(&folder).unwrap();
            let raw = folder.join(format!("IMG_{index:05}.DNG"));
            fs::write(&raw, index.to_le_bytes()).unwrap();
            catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        }
        let seed_seconds = seeded.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let report = inspect(&catalog, &db, Scope::All, false, &|| false).unwrap();
        let inspect_seconds = started.elapsed().as_secs_f64();
        assert_eq!(report.database.photos, 10_000);
        assert_eq!(report.findings.len(), FINDING_LIMIT);
        assert_eq!(report.findings_omitted, 9_000);
        assert!(serde_json::to_vec(&report).unwrap().len() < REPORT_LIMIT);
        println!(
            "catalog_integrity_10k seed_s={seed_seconds:.3} inspect_s={inspect_seconds:.3} findings={} omitted={}",
            report.findings.len(),
            report.findings_omitted
        );
    }

    /// 실제 RAW는 점검 전후 바이트가 같고 저장 해시·XMP 상태가 보고서에만 반영된다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_integrity_preserves_source_and_catalog() {
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        assert!(corpus.is_file(), "실제 RAW 코퍼스 필요");
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("DJI_FC6310.DNG");
        fs::copy(&corpus, &raw).unwrap();
        let original = Sha256::digest(fs::read(&raw).unwrap());
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        let token = catalog
            .integrity_snapshot(DatabaseCheck::Quick)
            .unwrap()
            .scope_token;
        let report = inspect(&catalog, &db, Scope::All, true, &|| false).unwrap();
        assert_eq!(report.raw_counts[0], 1);
        assert_eq!(Sha256::digest(fs::read(&raw).unwrap()), original);
        assert_eq!(report.database.scope_token, token);
    }
}
