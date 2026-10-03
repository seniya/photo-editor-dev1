//! 라이브러리 소스 패널: 모든 사진·최근 가져오기·가져오기 기록·폴더·컬렉션(ADR-0125).
//!
//! 라이트룸 라이브러리의 왼쪽 패널(카탈로그/폴더/컬렉션)을 따른다. 패널은 범위만 고르며
//! 실제 조회는 기존 검색(`Filter::source`)이 한다. 목록은 worker가 보낸 `Sources`만 쓴다.
use crate::library::CollectionChange;
use photo_catalog::{Filter, FolderSummary, ImportSummary, PhotoId, Source, Sources};

/// 패널에서 사용자가 고른 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceAction {
    /// 이 범위로 목록을 다시 조회한다.
    Select(Source),
    /// 컬렉션을 바꾼다.
    Collection(CollectionChange),
    /// 스마트 컬렉션의 검색 조건 전체를 적용한다(입력 폼도 함께 바뀐다).
    Apply(Filter),
    /// 이 폴더를 다시 가져와 아직 없는 사진만 새 가져오기로 등록한다(폴더 동기화의 추가 부분).
    Import(std::path::PathBuf),
}

/// 소스 패널 상태. 카탈로그를 바꾸면 기본값으로 돌아간다.
pub struct Panel {
    /// worker가 마지막으로 보낸 목록.
    pub sources: Option<Sources>,
    /// 마지막 목록 조회 오류.
    pub error: Option<String>,
    /// 마지막 컬렉션 변경 결과 문구.
    pub message: Option<Result<String, String>>,
    /// 폴더 선택 시 하위 폴더 포함 여부(라이트룸 "하위 폴더의 사진 표시").
    pub recursive: bool,
    /// 새 컬렉션 이름 입력.
    new_name: String,
    /// 이름을 바꾸는 중인 컬렉션과 입력.
    renaming: Option<(i64, String)>,
    /// 사진 추가·자동 전환을 이미 따라간 가져오기.
    followed_import: Option<i64>,
    /// 스마트 컬렉션 조건을 목록을 받을 때 한 번만 해석해 둔 값(ID·이름·조건).
    smart: Vec<(i64, String, Result<Filter, String>)>,
    /// 새 스마트 컬렉션 이름 입력.
    smart_name: String,
}

impl Default for Panel {
    /// 목록 없이 시작하고 폴더는 하위 포함으로 고른다.
    fn default() -> Self {
        Self {
            sources: None,
            error: None,
            message: None,
            recursive: true,
            new_name: String::new(),
            renaming: None,
            followed_import: None,
            smart: Vec::new(),
            smart_name: String::new(),
        }
    }
}

impl Panel {
    /// 새 목록을 받는다. 현재 범위가 사라졌으면(지운 컬렉션 등) 전체로 돌아갈 범위를 반환한다.
    pub fn receive(&mut self, result: Result<Sources, String>, current: &Source) -> Option<Source> {
        match result {
            Ok(sources) => {
                let reset = (!sources.contains(current)).then_some(Source::All);
                self.smart = sources
                    .smart
                    .iter()
                    .map(|s| {
                        (
                            s.id,
                            s.name.clone(),
                            crate::workspace::decode_smart_filter(&s.filter),
                        )
                    })
                    .collect();
                self.sources = Some(sources);
                self.error = None;
                reset
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// 진행 중 가져오기를 처음 보면 그 범위(현재 가져오기)로 전환할 값을 반환한다.
    pub fn follow_import(&mut self, import: Option<i64>, done: bool) -> Option<Source> {
        let id = import?;
        if done || self.followed_import == Some(id) {
            return None;
        }
        self.followed_import = Some(id);
        Some(Source::Import(id))
    }

    /// 현재 범위의 제목. 목록이 아직 없으면 종류만 표시한다.
    pub fn title(&self, source: &Source) -> String {
        match source {
            Source::All => "모든 사진".into(),
            Source::Import(id) => {
                let found = self
                    .sources
                    .as_ref()
                    .and_then(|s| s.imports.iter().find(|i| i.id == *id));
                match found {
                    Some(import) if self.is_latest(import.id) => {
                        format!("최근 가져오기 · {}", import_label(import))
                    }
                    Some(import) => format!("가져오기 · {}", import_label(import)),
                    None => "가져오기".into(),
                }
            }
            Source::Folder { path, recursive } => format!(
                "폴더 · {}{}",
                display_path(trim_separator(path)),
                if *recursive { " (하위 포함)" } else { "" }
            ),
            Source::Collection(id) => match self
                .sources
                .as_ref()
                .and_then(|s| s.collections.iter().find(|c| c.id == *id))
            {
                Some(collection) if collection.quick => collection.name.clone(),
                Some(collection) => format!("컬렉션 · {}", collection.name),
                None => "컬렉션".into(),
            },
        }
    }

    /// 현재 검색 조건과 정확히 같은 스마트 컬렉션 이름.
    pub fn smart_title(&self, filter: &Filter) -> Option<&str> {
        self.smart
            .iter()
            .find(|(_, _, f)| f.as_ref() == Ok(filter))
            .map(|(_, name, _)| name.as_str())
    }

    /// 선택 막대의 "컬렉션에 추가" 메뉴 항목(이름 순).
    pub fn collections(&self) -> Vec<(i64, String)> {
        self.sources
            .as_ref()
            .map(|s| {
                s.collections
                    .iter()
                    .map(|c| (c.id, c.name.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 빠른 컬렉션 ID(B 키 대상).
    pub fn quick_id(&self) -> Option<i64> {
        self.sources
            .as_ref()
            .and_then(Sources::quick_collection)
            .map(|c| c.id)
    }

    /// 가장 최근 가져오기인지 확인한다.
    fn is_latest(&self, id: i64) -> bool {
        self.sources
            .as_ref()
            .and_then(Sources::latest_import)
            .is_some_and(|latest| latest.id == id)
    }

    /// 패널을 그린다. `selected`는 새 컬렉션에 바로 넣을 체크 사진이다.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        filter: &Filter,
        selected: &[PhotoId],
        enabled: bool,
    ) -> Option<SourceAction> {
        let current = &filter.source;
        let mut action = None;
        crate::theme::section(ui, "라이브러리", "");
        if let Some(error) = &self.error {
            crate::theme::error_text(ui, error);
        }
        let Some(sources) = self.sources.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("목록 읽는 중");
            });
            return None;
        };
        ui.add_enabled_ui(enabled, |ui| {
            if row(ui, *current == Source::All, "모든 사진", sources.total).clicked() {
                action = Some(SourceAction::Select(Source::All));
            }
            if let Some(latest) = sources.latest_import() {
                let live = latest.finished_ms.is_none();
                let label = if live {
                    "현재 가져오기"
                } else {
                    "최근 가져오기"
                };
                if row(
                    ui,
                    *current == Source::Import(latest.id),
                    label,
                    latest.photos,
                )
                .on_hover_text(import_label(latest))
                .clicked()
                {
                    action = Some(SourceAction::Select(Source::Import(latest.id)));
                }
            }
            if let Some(quick) = sources.quick_collection() {
                let response = row(
                    ui,
                    *current == Source::Collection(quick.id),
                    &quick.name,
                    quick.photos,
                )
                .on_hover_text("라이브러리에서 B: 초점 사진을 넣거나 뺍니다. 우클릭: 비우기");
                if response.clicked() {
                    action = Some(SourceAction::Select(Source::Collection(quick.id)));
                }
                response.context_menu(|ui| {
                    if ui
                        .add_enabled(quick.photos > 0, egui::Button::new("빠른 컬렉션 비우기"))
                        .on_hover_text("사진과 보정은 카탈로그에 남습니다.")
                        .clicked()
                    {
                        action = Some(SourceAction::Collection(CollectionChange::Clear(quick.id)));
                        ui.close();
                    }
                });
            }
            ui.add_space(crate::theme::SPACE_M);
            crate::theme::panel_section_id(
                ui,
                "sources-imports",
                &format!("가져오기 기록 ({})", sources.imports.len()),
                true,
                None,
                |ui| {
                    if sources.imports.is_empty() {
                        ui.weak("아직 가져온 폴더가 없습니다.");
                    }
                    for import in &sources.imports {
                        let chosen = *current == Source::Import(import.id);
                        let response = row(ui, chosen, &import_label(import), import.photos)
                            .on_hover_text(import_hover(import));
                        if response.clicked() {
                            action = Some(SourceAction::Select(Source::Import(import.id)));
                        }
                        if !import.legacy && !import.root.as_os_str().is_empty() {
                            response.context_menu(|ui| {
                                if refresh_button(ui) {
                                    action = Some(SourceAction::Import(import.root.clone()));
                                    ui.close();
                                }
                            });
                        }
                    }
                },
            );
            crate::theme::panel_section_id(
                ui,
                "sources-folders",
                &format!("폴더 ({})", sources.folders.len()),
                true,
                None,
                |ui| {
                    let mut recursive = self.recursive;
                    if ui
                        .checkbox(&mut recursive, "하위 폴더 포함")
                        .on_hover_text("폴더를 고를 때 그 아래 폴더의 사진도 함께 표시합니다.")
                        .changed()
                    {
                        self.recursive = recursive;
                        if let Source::Folder { path, .. } = current {
                            action = Some(SourceAction::Select(Source::Folder {
                                path: path.clone(),
                                recursive,
                            }));
                        }
                    }
                    if sources.folders_truncated {
                        ui.weak(format!(
                            "폴더가 많아 처음 {}개만 표시합니다.",
                            sources.folders.len()
                        ));
                    }
                    let tree = FolderTree::build(&sources.folders);
                    for root in tree.roots() {
                        if let Some(next) = self.folder_ui(ui, &tree, root, current) {
                            action = Some(next);
                        }
                    }
                },
            );
            crate::theme::panel_section_id(
                ui,
                "sources-collections",
                &format!(
                    "컬렉션 ({})",
                    sources.collections.iter().filter(|c| !c.quick).count()
                ),
                true,
                None,
                |ui| {
                    for collection in sources.collections.iter().filter(|c| !c.quick) {
                        if let Some((id, name)) = &mut self.renaming
                            && *id == collection.id
                        {
                            let mut done = None;
                            ui.horizontal(|ui| {
                                let input = ui.add(
                                    crate::theme::field(egui::TextEdit::singleline(name))
                                        .desired_width(120.0)
                                        .char_limit(photo_catalog::COLLECTION_NAME_LIMIT),
                                );
                                crate::workspace_keyboard::apply(&input, "collection-rename");
                                if ui.button("확인").clicked()
                                    || (input.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                {
                                    done = Some(true);
                                }
                                if crate::theme::button(ui, "취소").clicked() {
                                    done = Some(false);
                                }
                            });
                            match done {
                                Some(true) => {
                                    action =
                                        Some(SourceAction::Collection(CollectionChange::Rename {
                                            id: *id,
                                            name: name.clone(),
                                        }));
                                    self.renaming = None;
                                }
                                Some(false) => self.renaming = None,
                                None => {}
                            }
                            continue;
                        }
                        let chosen = *current == Source::Collection(collection.id);
                        let response = row(ui, chosen, &collection.name, collection.photos);
                        if response.clicked() {
                            action = Some(SourceAction::Select(Source::Collection(collection.id)));
                        }
                        response.context_menu(|ui| {
                            if ui.button("이름 바꾸기").clicked() {
                                self.renaming = Some((collection.id, collection.name.clone()));
                                ui.close();
                            }
                            if ui
                                .button("컬렉션 지우기")
                                .on_hover_text("사진과 보정은 지우지 않습니다.")
                                .clicked()
                            {
                                action = Some(SourceAction::Collection(CollectionChange::Delete(
                                    collection.id,
                                )));
                                ui.close();
                            }
                        });
                    }
                    // 만들기 입력은 `＋ 새 컬렉션`을 눌렀거나 이름을 입력 중일 때만 펼친다.
                    let open_id = egui::Id::new("collection-create-open");
                    let mut open = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false))
                        || !self.new_name.is_empty();
                    if !open
                        && ui
                            .add(egui::Button::new("＋ 새 컬렉션").frame(false))
                            .on_hover_text("컬렉션 우클릭: 이름 바꾸기 · 지우기")
                            .clicked()
                    {
                        open = true;
                        ui.ctx().data_mut(|d| d.insert_temp(open_id, true));
                    }
                    if open {
                        ui.horizontal_wrapped(|ui| {
                            let input = ui.add(
                                crate::theme::field(egui::TextEdit::singleline(&mut self.new_name))
                                    .desired_width(120.0)
                                    .char_limit(photo_catalog::COLLECTION_NAME_LIMIT)
                                    .hint_text("새 컬렉션 이름"),
                            );
                            crate::workspace_keyboard::apply(&input, "collection-name");
                            let label = if selected.is_empty() {
                                "만들기".to_string()
                            } else {
                                format!("만들기 · 선택 {}장", selected.len())
                            };
                            if ui
                                .add_enabled(
                                    !self.new_name.trim().is_empty(),
                                    egui::Button::new(label),
                                )
                                .clicked()
                            {
                                action = Some(SourceAction::Collection(CollectionChange::Create {
                                    name: std::mem::take(&mut self.new_name),
                                    photos: selected.to_vec(),
                                }));
                                ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                            }
                            if crate::theme::button(ui, "취소").clicked() {
                                self.new_name.clear();
                                ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                            }
                        });
                    }
                },
            );
            if let Some(next) = self.smart_ui(ui, filter) {
                action = Some(next);
            }
            match &self.message {
                Some(Ok(text)) => {
                    ui.weak(text);
                }
                Some(Err(text)) => {
                    crate::theme::error_text(ui, text);
                }
                None => {}
            }
        });
        action
    }

    /// 스마트 컬렉션 절: 저장한 검색 조건 목록과 현재 조건 저장 입력.
    fn smart_ui(&mut self, ui: &mut egui::Ui, filter: &Filter) -> Option<SourceAction> {
        let mut action = None;
        crate::theme::panel_section_id(
            ui,
            "sources-smart",
            &format!("스마트 컬렉션 ({})", self.smart.len()),
            true,
            None,
            |ui| {
                for (id, name, saved) in &self.smart {
                    let chosen = saved.as_ref() == Ok(filter);
                    let response = ui.add_enabled(
                        saved.is_ok(),
                        egui::Button::selectable(chosen, name.as_str())
                            .truncate()
                            .min_size(egui::vec2(ui.available_width(), 0.0)),
                    );
                    let response = match saved {
                        Err(error) => response.on_disabled_hover_text(error),
                        Ok(_) => response
                            .on_hover_text("저장한 검색 조건(범위 포함)을 그대로 적용합니다."),
                    };
                    if response.clicked()
                        && let Ok(saved) = saved
                    {
                        action = Some(SourceAction::Apply(saved.clone()));
                    }
                    response.context_menu(|ui| {
                        if ui.button("스마트 컬렉션 지우기").clicked() {
                            action =
                                Some(SourceAction::Collection(CollectionChange::DeleteSmart(*id)));
                            ui.close();
                        }
                    });
                }
                let open_id = egui::Id::new("smart-create-open");
                let mut open = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false))
                    || !self.smart_name.is_empty();
                if !open
                    && ui
                        .add(egui::Button::new("＋ 현재 검색 저장").frame(false))
                        .on_hover_text("지금 적용된 범위·검색·정렬 조건을 이름 붙여 저장합니다.")
                        .clicked()
                {
                    open = true;
                    ui.ctx().data_mut(|d| d.insert_temp(open_id, true));
                }
                if open {
                    ui.horizontal_wrapped(|ui| {
                        let input = ui.add(
                            crate::theme::field(egui::TextEdit::singleline(&mut self.smart_name))
                                .desired_width(120.0)
                                .char_limit(photo_catalog::COLLECTION_NAME_LIMIT)
                                .hint_text("현재 검색 이름"),
                        );
                        crate::workspace_keyboard::apply(&input, "smart-name");
                        if ui
                            .add_enabled(
                                !self.smart_name.trim().is_empty(),
                                egui::Button::new("저장"),
                            )
                            .on_hover_text(
                                "지금 적용된 범위·검색·정렬 조건을 이름 붙여 저장합니다.",
                            )
                            .clicked()
                        {
                            action =
                                Some(SourceAction::Collection(CollectionChange::CreateSmart {
                                    name: std::mem::take(&mut self.smart_name),
                                    filter: crate::workspace::encode_smart_filter(filter),
                                }));
                            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                        }
                        if crate::theme::button(ui, "취소").clicked() {
                            self.smart_name.clear();
                            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                        }
                    });
                }
            },
        );
        action
    }

    /// 폴더 한 개와 하위 폴더를 접을 수 있는 줄로 그린다.
    fn folder_ui(
        &mut self,
        ui: &mut egui::Ui,
        tree: &FolderTree,
        index: usize,
        current: &Source,
    ) -> Option<SourceAction> {
        let node = &tree.nodes[index];
        let chosen = matches!(current, Source::Folder { path, .. } if *path == node.path);
        let count = if self.recursive { node.total } else { node.own };
        let mut action = None;
        let pick = |response: egui::Response, action: &mut Option<SourceAction>| {
            let response = response.on_hover_text(display_path(trim_separator(&node.path)));
            if response.clicked() {
                *action = Some(SourceAction::Select(Source::Folder {
                    path: node.path.clone(),
                    recursive: self.recursive,
                }));
            }
            response.context_menu(|ui| {
                if refresh_button(ui) {
                    *action = Some(SourceAction::Import(trim_separator(&node.path).into()));
                    ui.close();
                }
            });
        };
        if node.children.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(crate::theme::SPACE_XL);
                pick(row(ui, chosen, &node.label, count), &mut action);
            });
            return action;
        }
        let id = ui.make_persistent_id(("source-folder", &node.path));
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                pick(row(ui, chosen, &node.label, count), &mut action);
            })
            .body(|ui| {
                for &child in &node.children {
                    if let Some(next) = self.folder_ui(ui, tree, child, current) {
                        action = Some(next);
                    }
                }
            });
        action
    }
}

/// 폴더·가져오기 항목 우클릭 메뉴의 다시 읽기 단추.
fn refresh_button(ui: &mut egui::Ui) -> bool {
    ui.button("새 사진 가져오기")
        .on_hover_text(
            "이 폴더(하위 포함)를 다시 읽어 아직 카탈로그에 없는 사진만 새 가져오기로 등록합니다.",
        )
        .clicked()
}

/// 이름은 왼쪽(넘치면 말줄임), 사진 수는 오른쪽에 둔 패널 폭 선택 항목.
fn row(ui: &mut egui::Ui, chosen: bool, label: &str, count: u64) -> egui::Response {
    crate::theme::list_row(ui, chosen, label, &count.to_string())
}

/// 가져오기 한 번의 짧은 이름: 폴더 이름과 시작 시각(좁으면 시각부터 잘린다).
pub fn import_label(import: &ImportSummary) -> String {
    if import.legacy {
        return "이전 버전에서 가져온 사진".into();
    }
    let root = import.root.to_string_lossy();
    let readable = display_path(&root);
    let folder = last_component(&readable);
    format!("{folder} · {}", minute_label(import.started_ms))
}

/// 가져오기 항목 도움말: 전체 경로·상태.
fn import_hover(import: &ImportSummary) -> String {
    if import.legacy {
        return "가져오기 기록을 남기기 전 버전에서 등록한 사진입니다.".into();
    }
    format!(
        "{}\n{}\n{}",
        display_path(&import.root.to_string_lossy()),
        minute_label(import.started_ms),
        if import.finished_ms.is_some() {
            "완료"
        } else {
            "진행 중 또는 중단됨 — 재개하면 같은 묶음에 이어집니다"
        }
    )
}

/// Windows 확장 경로의 구현용 접두사만 표시에서 감춘다. 실제 조회·열기 경로는 보존한다.
fn display_path(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}").into();
    }
    if let Some(drive) = path.strip_prefix(r"\\?\")
        && drive.as_bytes().get(1) == Some(&b':')
    {
        return drive.into();
    }
    path.into()
}

/// 표시용으로 폴더 끝 구분자를 뗀다. 루트("/", "C:\")는 그대로 둔다.
fn trim_separator(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        path
    } else {
        trimmed
    }
}

/// 최상위 폴더의 표시 이름: 마지막 폴더 이름. 루트 자체는 그대로 둔다(전체 경로는 도움말).
fn last_component(path: &str) -> &str {
    let trimmed = trim_separator(path);
    match trimmed.rfind(['/', '\\']) {
        Some(index) if index + 1 < trimmed.len() => &trimmed[index + 1..],
        _ => trimmed,
    }
}

/// 분 단위 UTC 시각. 저장 이력 표시(`batch_history`)와 같은 고정 시간대 규칙이다.
fn minute_label(unix_ms: i64) -> String {
    let label = crate::batch_history::timestamp_label(unix_ms.max(0) as u64);
    // "YYYY-MM-DD HH:MM:SS UTC"에서 초를 뺀다.
    match (label.get(..16), label.get(19..)) {
        (Some(head), Some(tail)) => format!("{head}{tail}"),
        _ => label,
    }
}

/// 사진이 있는 폴더만으로 만든 트리. 중간 폴더에 사진이 없으면 한 단계로 합쳐 보인다.
struct FolderTree {
    nodes: Vec<FolderNode>,
}

struct FolderNode {
    path: String,
    /// 부모 기준 상대 이름(최상위는 전체 경로).
    label: String,
    own: u64,
    total: u64,
    parent: Option<usize>,
    children: Vec<usize>,
}

impl FolderTree {
    /// 폴더 문자열 순 목록에서 가장 가까운 조상을 부모로 삼아 트리를 만든다.
    fn build(folders: &[FolderSummary]) -> Self {
        let mut nodes: Vec<FolderNode> = Vec::with_capacity(folders.len());
        let mut stack: Vec<usize> = Vec::new();
        for folder in folders {
            while let Some(&top) = stack.last() {
                if folder.path.starts_with(&nodes[top].path) && folder.path != nodes[top].path {
                    break;
                }
                stack.pop();
            }
            let parent = stack.last().copied();
            let label = match parent {
                Some(p) => trim_separator(&folder.path[nodes[p].path.len()..]).to_owned(),
                None => last_component(&display_path(&folder.path)).to_owned(),
            };
            let index = nodes.len();
            nodes.push(FolderNode {
                path: folder.path.clone(),
                label,
                own: folder.photos,
                total: folder.photos,
                parent,
                children: Vec::new(),
            });
            if let Some(p) = parent {
                nodes[p].children.push(index);
            }
            stack.push(index);
        }
        // 뒤에서부터 부모에 누적하면 자식 합계가 먼저 끝난다.
        for index in (0..nodes.len()).rev() {
            if let Some(parent) = nodes[index].parent {
                nodes[parent].total += nodes[index].total;
            }
        }
        Self { nodes }
    }

    /// 조상이 목록에 없는 최상위 폴더.
    fn roots(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.nodes.len()).filter(|&i| self.nodes[i].parent.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 드라이브·UNC의 확장 접두사는 표시에서만 감추고 한글·일반 경로는 보존한다.
    #[test]
    fn readable_windows_folder_paths_preserve_source_identity() {
        for (raw, display, label) in [
            (r"\\?\C:\", r"C:\", r"C:\"),
            (r"\\?\C:\사진\서울\", r"C:\사진\서울\", "서울"),
            (r"\\?\UNC\server\share\", r"\\server\share\", "share"),
            ("/photos/서울", "/photos/서울", "서울"),
        ] {
            assert_eq!(display_path(raw), display);
            let tree = FolderTree::build(&folders(&[(raw, 2)]));
            assert_eq!(tree.nodes[0].path, raw);
            assert_eq!(tree.nodes[0].label, label);
        }
        assert_eq!(display_path("/photos/why?"), "/photos/why?");
    }

    /// 폴더 문자열 목록을 테스트용 요약으로 만든다.
    fn folders(items: &[(&str, u64)]) -> Vec<FolderSummary> {
        let mut list: Vec<_> = items
            .iter()
            .map(|(path, photos)| FolderSummary {
                path: (*path).into(),
                photos: *photos,
            })
            .collect();
        list.sort_by(|a, b| a.path.cmp(&b.path));
        list
    }

    /// 트리는 가까운 조상 아래에 두고 형제 접두사를 섞지 않으며 합계를 누적한다.
    #[test]
    fn folder_tree_nests_and_sums_without_sibling_prefix_mixups() {
        let list = folders(&[
            ("/p/2026/", 2),
            ("/p/2026/a/", 3),
            ("/p/2026/a/raw/", 4),
            ("/p/2026-x/", 5),
            ("/p/2026/b/c/", 1),
            ("/q/", 7),
        ]);
        let tree = FolderTree::build(&list);
        let roots: Vec<_> = tree.roots().map(|i| tree.nodes[i].label.clone()).collect();
        assert_eq!(roots, ["2026-x", "2026", "q"]);
        let year = tree.nodes.iter().find(|n| n.path == "/p/2026/").unwrap();
        assert_eq!((year.own, year.total), (2, 10));
        let labels: Vec<_> = year
            .children
            .iter()
            .map(|&c| tree.nodes[c].label.as_str())
            .collect();
        assert_eq!(labels, ["a", "b/c"]);
        let raw = tree
            .nodes
            .iter()
            .find(|n| n.path == "/p/2026/a/raw/")
            .unwrap();
        assert_eq!(raw.label, "raw");
        let windows = FolderTree::build(&folders(&[("C:\\", 1), ("C:\\d\\", 2)]));
        assert_eq!(windows.nodes[0].label, "C:\\");
        assert_eq!(windows.nodes[1].label, "d");
        assert_eq!(windows.nodes[0].total, 3);
    }

    /// 목록이 오면 사라진 컬렉션 범위는 전체로 돌리고, 새 가져오기는 한 번만 따라간다.
    #[test]
    fn panel_resets_missing_scope_and_follows_new_import_once() {
        let mut panel = Panel::default();
        let sources = Sources {
            total: 3,
            imports: vec![ImportSummary {
                id: 4,
                root: PathBuf::from("/cards/trip"),
                started_ms: 86_400_000 + 3_600_000 + 60_000,
                finished_ms: None,
                legacy: false,
                photos: 3,
            }],
            ..Default::default()
        };
        assert_eq!(
            panel.receive(Ok(sources.clone()), &Source::Collection(9)),
            Some(Source::All)
        );
        assert_eq!(panel.receive(Ok(sources), &Source::Import(4)), None);
        assert_eq!(
            panel.title(&Source::Import(4)),
            "최근 가져오기 · trip · 1970-01-02 01:01 UTC"
        );
        assert_eq!(panel.follow_import(Some(4), false), Some(Source::Import(4)));
        assert_eq!(panel.follow_import(Some(4), false), None);
        assert_eq!(panel.follow_import(Some(5), true), None);
        assert_eq!(panel.follow_import(None, false), None);
        assert!(panel.receive(Err("x".into()), &Source::All).is_none());
        assert!(panel.sources.is_some() && panel.error.is_some());
        assert_eq!(
            panel.title(&Source::Folder {
                path: "/a/b/".into(),
                recursive: true
            }),
            "폴더 · /a/b (하위 포함)"
        );
    }

    /// 패널을 한 프레임 그리고 이름이 `label`인 글자 중심을 돌려준다.
    fn frame(
        ctx: &egui::Context,
        panel: &mut Panel,
        events: Vec<egui::Event>,
        label: &str,
    ) -> (Option<SourceAction>, Option<egui::Pos2>) {
        let mut action = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = panel.ui(ui, &Filter::default(), &[], true);
                });
            },
        );
        let pos = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center())
            }
            _ => None,
        });
        (action, pos)
    }

    /// 누름·뗌 한 번의 입력 이벤트.
    fn press(pos: egui::Pos2, button: egui::PointerButton) -> Vec<Vec<egui::Event>> {
        [true, false]
            .into_iter()
            .map(|pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            })
            .collect()
    }

    /// 폴더·가져오기 항목 우클릭 → "새 사진 가져오기"는 그 폴더(끝 구분자 없음)를 다시 가져오는 요청이다.
    #[test]
    fn context_menu_requests_folder_refresh() {
        let sep = std::path::MAIN_SEPARATOR;
        let folder = format!("{sep}cards{sep}trip{sep}");
        for (label, expected) in [
            ("trip", PathBuf::from(format!("{sep}cards{sep}trip"))),
            ("trip · 1970-01-01 00:00 UTC", PathBuf::from("/import/trip")),
        ] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx).unwrap();
            let mut panel = Panel {
                sources: Some(Sources {
                    total: 2,
                    imports: vec![ImportSummary {
                        id: 1,
                        root: PathBuf::from("/import/trip"),
                        started_ms: 0,
                        finished_ms: Some(0),
                        legacy: false,
                        photos: 2,
                    }],
                    folders: vec![FolderSummary {
                        path: folder.clone(),
                        photos: 2,
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            };
            let mut pos = None;
            for _ in 0..2 {
                pos = frame(&ctx, &mut panel, vec![], label).1;
            }
            for events in press(pos.expect(label), egui::PointerButton::Secondary) {
                frame(&ctx, &mut panel, events, "");
            }
            let mut item = None;
            for _ in 0..2 {
                item = frame(&ctx, &mut panel, vec![], "새 사진 가져오기").1;
            }
            let mut action = None;
            for events in press(item.expect("메뉴"), egui::PointerButton::Primary) {
                action = action.or(frame(&ctx, &mut panel, events, "").0);
            }
            assert_eq!(action, Some(SourceAction::Import(expected)), "{label}");
        }
    }

    /// 스마트 컬렉션 항목은 저장한 조건 전체를 적용하고, 저장 단추는 현재 조건을 부호화해 만든다.
    /// 해석할 수 없는 조건은 누를 수 없고 제목에도 쓰지 않는다.
    #[test]
    fn smart_collections_apply_saved_filter_and_save_current() {
        let saved = Filter {
            rating_min: 4,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        crate::fonts::install_korean(&ctx).unwrap();
        let mut panel = Panel::default();
        let sources = Sources {
            smart: vec![
                photo_catalog::SmartCollectionSummary {
                    id: 1,
                    name: "별 4개".into(),
                    filter: crate::workspace::encode_smart_filter(&saved),
                },
                photo_catalog::SmartCollectionSummary {
                    id: 2,
                    name: "미래 조건".into(),
                    filter: r#"{"version":9,"filter":{}}"#.into(),
                },
            ],
            ..Default::default()
        };
        panel.receive(Ok(sources), &Source::All);
        assert_eq!(panel.smart_title(&saved), Some("별 4개"));
        assert_eq!(panel.smart_title(&Filter::default()), None);
        let mut pos = None;
        for _ in 0..2 {
            pos = frame(&ctx, &mut panel, vec![], "별 4개").1;
        }
        let mut action = None;
        for events in press(pos.unwrap(), egui::PointerButton::Primary) {
            action = action.or(frame(&ctx, &mut panel, events, "").0);
        }
        assert_eq!(action, Some(SourceAction::Apply(saved)));
        let mut future = None;
        for _ in 0..2 {
            future = frame(&ctx, &mut panel, vec![], "미래 조건").1;
        }
        let mut action = None;
        for events in press(future.unwrap(), egui::PointerButton::Primary) {
            action = action.or(frame(&ctx, &mut panel, events, "").0);
        }
        assert_eq!(action, None);
        panel.smart_name = "모두".into();
        let mut button = None;
        for _ in 0..2 {
            button = frame(&ctx, &mut panel, vec![], "저장").1;
        }
        let mut action = None;
        for events in press(button.unwrap(), egui::PointerButton::Primary) {
            action = action.or(frame(&ctx, &mut panel, events, "").0);
        }
        assert_eq!(
            action,
            Some(SourceAction::Collection(CollectionChange::CreateSmart {
                name: "모두".into(),
                filter: crate::workspace::encode_smart_filter(&Filter::default()),
            }))
        );
    }
}
