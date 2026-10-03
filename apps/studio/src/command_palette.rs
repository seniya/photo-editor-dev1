//! 작업 명령 검색은 기존 Action만 생성하며 저장/적용 계약을 우회하지 않는다.
use crate::{Action, workspace_keyboard as keys};
use egui::{Context, Id, Key, Modifiers};

#[derive(Clone, Copy, Default)]
pub struct Availability {
    pub undo: crate::history::Availability,
    pub redo: crate::history::Availability,
    pub busy: bool,
    pub blocked: bool,
    pub developing: bool,
    pub photo: bool,
    pub selected: bool,
    pub clipboard: bool,
    pub importing: bool,
    pub snapshot: bool,
    pub candidate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    HistoryOpen,
    GlobalHistory,
    Browse,
    Import,
    Library,
    Develop,
    Save,
    Export,
    ExportBatch,
    Undo,
    Redo,
    Copy,
    Paste,
    Presets,
    Precision,
    Xmp,
    Rebuild,
    Fit,
    Native,
    Support,
    SnapshotCapture,
    SnapshotToggle,
    SnapshotRestore,
    SnapshotClear,
    SnapshotReview,
    SnapshotRestoreReview,
    SnapshotInitialReview,
    SnapshotPreview,
}

const COMMANDS: &[(Command, &str, &str)] = &[
    (Command::Browse, "RAW 파일 열기…", "open browse 열기"),
    (Command::Import, "사진 폴더 가져오기…", "import 폴더"),
    (Command::Library, "라이브러리로 이동", "library 보관함 목록"),
    (Command::Develop, "현재 사진 현상", "develop 편집 보정"),
    (Command::Save, "현재 보정 저장", "save Ctrl+S"),
    (Command::Export, "현재 사진 내보내기 검토…", "export 출력"),
    (
        Command::ExportBatch,
        "선택한 사진 내보내기 검토…",
        "export batch 일괄 출력",
    ),
    (Command::Undo, "보정 실행 취소", "undo Ctrl+Z"),
    (Command::Redo, "보정 다시 실행", "redo Ctrl+Y"),
    (Command::Copy, "현재 보정 복사", "copy"),
    (Command::Paste, "복사한 보정 붙여넣기", "paste"),
    (Command::Presets, "사전 설정 검토…", "preset 색감"),
    (Command::Precision, "정밀 보정 값 검토…", "precision 숫자"),
    (Command::Xmp, "XMP 충돌 검토…", "sidecar 정합"),
    (Command::Rebuild, "XMP 재구축 검토…", "sidecar rebuild"),
    (Command::Fit, "사진 화면에 맞추기", "fit 확대"),
    (Command::Native, "사진 100% 보기", "native 원본 확대"),
    (Command::Support, "앱 정보와 진단 기록", "support 도움말"),
    (
        Command::SnapshotCapture,
        "현재 보정 기준 캡처·교체",
        "snapshot A/B",
    ),
    (
        Command::SnapshotToggle,
        "기준/현재 보기 전환",
        "snapshot A/B 비교",
    ),
    (
        Command::SnapshotRestore,
        "기준 보정을 현재로 복원",
        "snapshot restore A/B",
    ),
    (
        Command::SnapshotClear,
        "보정 기준 비우기",
        "snapshot clear A/B",
    ),
    (
        Command::SnapshotReview,
        "보정 차이 검토 열기·닫기",
        "snapshot difference 변경 기준 현재",
    ),
    (
        Command::SnapshotRestoreReview,
        "기준 그룹 선택 복원 검토…",
        "snapshot restore group",
    ),
    (
        Command::SnapshotInitialReview,
        "앱 초기값으로 그룹 되돌리기…",
        "initial reset 초기화",
    ),
    (
        Command::SnapshotPreview,
        "복원 후보/현재 보기 전환",
        "candidate preview 미리보기",
    ),
    (
        Command::HistoryOpen,
        "현재 사진 보정 이력…",
        "history 이력 읽기",
    ),
    (
        Command::GlobalHistory,
        "사진 간 작업 되돌리기…",
        "global undo 영속 작업",
    ),
];

impl Command {
    /// 실행 직전 현재 UI 상태를 확인하며 상세 충돌·저장 검사는 기존 처리기에 맡긴다.
    fn enabled(self, state: Availability) -> bool {
        if state.blocked {
            return false;
        }
        if self == Self::Support {
            return true;
        }
        if state.busy {
            return false;
        }
        match self {
            Self::SnapshotPreview => state.photo && state.developing && state.candidate,
            Self::HistoryOpen | Self::SnapshotCapture | Self::SnapshotInitialReview => {
                state.photo && state.developing
            }
            Self::SnapshotToggle
            | Self::SnapshotRestore
            | Self::SnapshotClear
            | Self::SnapshotRestoreReview
            | Self::SnapshotReview => state.photo && state.developing && state.snapshot,
            Self::Import => !state.importing,
            Self::Develop => state.photo,
            Self::ExportBatch => state.selected,
            Self::Undo => state.photo && state.developing && state.undo.reason.is_none(),
            Self::Redo => state.photo && state.developing && state.redo.reason.is_none(),
            Self::Save
            | Self::Export
            | Self::Copy
            | Self::Presets
            | Self::Precision
            | Self::Fit
            | Self::Native => state.photo && state.developing,
            Self::Paste => state.photo && state.developing && state.clipboard,
            _ => true,
        }
    }

    /// 새 구현 경로 없이 제품의 기존 명시 행동으로 변환한다.
    fn action(self) -> Action {
        match self {
            Self::HistoryOpen => Action::HistoryOpen,
            Self::GlobalHistory => Action::GlobalHistoryOpen,
            Self::Browse => Action::Browse,
            Self::Import => Action::Import,
            Self::Library => Action::Library,
            Self::Develop => Action::Develop,
            Self::Save => Action::Save,
            Self::Export => Action::Export,
            Self::ExportBatch => Action::ExportBatch,
            Self::Undo => Action::Undo,
            Self::Redo => Action::Redo,
            Self::Copy => Action::Copy,
            Self::Paste => Action::Paste,
            Self::Presets => Action::Presets,
            Self::Precision => Action::Precision,
            Self::Xmp => Action::BatchXmpOpen,
            Self::Rebuild => Action::XmpRebuildOpen,
            Self::Fit => Action::Fit,
            Self::Native => Action::Native,
            Self::Support => Action::Support,
            Self::SnapshotCapture => Action::SnapshotCapture,
            Self::SnapshotToggle => Action::SnapshotToggle,
            Self::SnapshotRestore => Action::SnapshotRestore,
            Self::SnapshotClear => Action::SnapshotClear,
            Self::SnapshotReview => Action::SnapshotReview,
            Self::SnapshotRestoreReview => Action::SnapshotRestoreReview,
            Self::SnapshotInitialReview => Action::SnapshotInitialReview,
            Self::SnapshotPreview => Action::SnapshotPreview,
        }
    }
}

#[derive(Clone, Default)]
struct State {
    open: bool,
    query: String,
    selected: usize,
    fresh: bool,
}

/// 작은 고정 명령 목록을 한국어/영문/설명으로 검색한다. 파일명과 경로는 수집하지 않는다.
fn matching(query: &str) -> Vec<usize> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(index, (_, label, terms))| {
            let text = format!("{label} {terms}").to_lowercase();
            words
                .iter()
                .all(|word| text.contains(word))
                .then_some(index)
        })
        .collect()
}

/// 명령 창이 열렸는지 조회해 배경 입력을 격리한다.
pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<State>(Id::new("command-palette")))
        .is_some_and(|s| s.open)
}

/// 마우스·키보드 열기는 같은 초기 검색 상태와 복귀 지점을 사용한다.
pub fn open(ctx: &Context) {
    if !is_open(ctx) {
        keys::surface(ctx, "commands", true);
        ctx.data_mut(|d| {
            d.insert_temp(
                Id::new("command-palette"),
                State {
                    open: true,
                    fresh: true,
                    ..Default::default()
                },
            )
        });
    }
}

/// 입력칸의 Ctrl+K를 가로채지 않고 일반 작업 공간에서만 명령 검색을 연다.
pub fn begin(ctx: &Context, blocked: bool) {
    if !blocked && !keys::text_input_active(ctx) && keys::pressed(ctx, Key::K, Modifiers::COMMAND) {
        open(ctx);
    }
    keys::surface(ctx, "commands", is_open(ctx));
}

/// 검색·탐색은 파일을 바꾸지 않는다. Enter 또는 클릭 때만 현재 활성 명령을 실행한다.
pub fn ui(ctx: &Context, availability: Availability) -> Action {
    let id = Id::new("command-palette");
    let mut state = ctx.data(|d| d.get_temp::<State>(id)).unwrap_or_default();
    if !state.open {
        return Action::None;
    }
    let mut result = Action::None;
    let mut close = keys::pressed(ctx, Key::Escape, Modifiers::NONE);
    let up = keys::pressed(ctx, Key::ArrowUp, Modifiers::NONE);
    let down = keys::pressed(ctx, Key::ArrowDown, Modifiers::NONE);
    let execute = keys::pressed(ctx, Key::Enter, Modifiers::NONE);
    egui::Modal::new(Id::new("command-palette-modal")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 80.).clamp(260., 480.));
        ui.heading("작업 명령 검색");
        let input = ui.add(
            crate::theme::field(egui::TextEdit::singleline(&mut state.query))
                .id(Id::new("command-search"))
                .hint_text("명령 검색 · 예: 저장, XMP, 출력"),
        );
        keys::entry(&input, "commands");
        if state.fresh && input.enabled() {
            input.request_focus();
            state.fresh = false;
        }
        keys::lock_arrows(&input);
        if input.changed() {
            state.selected = 0;
        }
        let indices = matching(&state.query);
        state.selected = state.selected.min(indices.len().saturating_sub(1));
        if up {
            state.selected = state.selected.saturating_sub(1);
        }
        if down {
            state.selected = (state.selected + 1).min(indices.len().saturating_sub(1));
        }
        ui.weak(
            "↑↓ 선택 · Enter 실행 · Esc 닫기 · 비활성 명령은 현재 작업에서 실행할 수 없습니다.",
        );
        if indices.is_empty() {
            ui.label("일치하는 명령이 없습니다. 검색어를 줄여 보세요.");
        }
        egui::ScrollArea::vertical()
            .max_height((ctx.content_rect().height() - 230.).max(100.))
            .show(ui, |ui| {
                for (position, &index) in indices.iter().enumerate() {
                    let (command, label, _) = COMMANDS[index];
                    let enabled = command.enabled(availability);
                    let reason = match command {
                        Command::Undo => availability.undo.reason,
                        Command::Redo => availability.redo.reason,
                        _ => None,
                    };
                    let response = ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(label).selected(position == state.selected),
                        )
                        .on_disabled_hover_text(reason.unwrap_or("현재 작업을 마친 뒤 실행하세요"));
                    if position == state.selected && (up || down || input.changed()) {
                        response.scroll_to_me(None);
                    }
                    if enabled && (response.clicked() || (execute && position == state.selected)) {
                        result = command.action();
                        close = true;
                    }
                }
            });
        close |= ui.button("명령 검색 닫기").clicked();
    });
    if close {
        state.open = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 모달·검색 입력·키 소비·기존 Action 생성까지 한 프레임을 실행한다.
    fn frame(ctx: &Context, events: Vec<egui::Event>, availability: Availability) -> Action {
        let mut action = Action::None;
        let _ = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                ..Default::default()
            },
            |ctx| {
                begin(ctx, false);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.button("background").clicked();
                });
                action = ui(ctx, availability);
            },
        );
        action
    }

    /// 키를 누르고 떼는 실제 이벤트를 같은 테스트 프레임에 넣는다.
    fn key(key: Key) -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect()
    }

    /// 한글/영문 복수 단어 검색은 일치 명령만 남기고 빈 결과는 안전하다.
    #[test]
    fn search_and_availability_keep_actions_explicit() {
        assert_eq!(matching("저장"), vec![4]);
        assert_eq!(matching("XMP 재구축"), vec![14]);
        assert_eq!(matching("EXPORT BATCH"), vec![6]);
        assert!(matching("없는 명령").is_empty());
        let empty = Availability::default();
        assert!(!Command::Save.enabled(empty));
        assert!(!Command::Paste.enabled(Availability {
            developing: true,
            photo: true,
            ..empty
        }));
        for &(command, _, _) in COMMANDS {
            assert!(!command.enabled(Availability {
                blocked: true,
                ..empty
            }));
            if command != Command::Support {
                assert!(!command.enabled(Availability {
                    busy: true,
                    ..empty
                }));
            }
        }
        assert_eq!(matching("snapshot").len(), 6);
        assert_eq!(matching("candidate preview").len(), 1);
        assert!(!Command::SnapshotPreview.enabled(empty));
        assert!(Command::SnapshotPreview.enabled(Availability {
            photo: true,
            developing: true,
            candidate: true,
            ..empty
        }));
        assert!(matches!(
            Command::SnapshotPreview.action(),
            Action::SnapshotPreview
        ));
        assert!(!Command::SnapshotToggle.enabled(Availability {
            photo: true,
            developing: true,
            ..empty
        }));
        assert!(Command::SnapshotToggle.enabled(Availability {
            photo: true,
            developing: true,
            snapshot: true,
            ..empty
        }));
        assert!(matches!(Command::ExportBatch.action(), Action::ExportBatch));
        assert!(matches!(Command::Xmp.action(), Action::BatchXmpOpen));
    }

    /// 검색 입력 뒤 Enter는 현재 활성 명령만 실행하고 잠긴 상태에서는 창을 유지한다.
    #[test]
    fn actual_search_input_and_enter_recheck_current_availability() {
        let ctx = Context::default();
        open(&ctx);
        for _ in 0..3 {
            frame(&ctx, vec![], Availability::default());
        }
        frame(&ctx, key(Key::ArrowDown), Availability::default());
        assert_eq!(
            ctx.data(|d| d.get_temp::<State>(Id::new("command-palette")))
                .unwrap()
                .selected,
            1
        );
        frame(&ctx, key(Key::ArrowUp), Availability::default());
        assert_eq!(
            ctx.data(|d| d.get_temp::<State>(Id::new("command-palette")))
                .unwrap()
                .selected,
            0
        );
        frame(
            &ctx,
            vec![egui::Event::Text("저장".into())],
            Availability::default(),
        );
        assert!(matches!(
            frame(&ctx, key(Key::Enter), Availability::default()),
            Action::None
        ));
        assert!(is_open(&ctx));
        let state = Availability {
            photo: true,
            developing: true,
            ..Default::default()
        };
        assert!(matches!(frame(&ctx, key(Key::Enter), state), Action::Save));
        assert!(!is_open(&ctx));
    }

    /// 그룹 복원 검색은 검토만 열고 기준이 없으면 실행하지 않는다.
    #[test]
    fn snapshot_group_restore_search() {
        let found = matching("그룹 선택 복원");
        assert_eq!(found.len(), 1);
        let command = COMMANDS[found[0]].0;
        assert!(!command.enabled(Availability::default()));
        assert!(command.enabled(Availability {
            photo: true,
            developing: true,
            snapshot: true,
            ..Default::default()
        }));
        assert!(matches!(command.action(), Action::SnapshotRestoreReview));
    }

    /// 차이 검토 검색은 기준이 있을 때만 키보드로 실행되고 기존 호출 위치로 복귀한다.
    #[test]
    fn snapshot_review_search_enter_and_focus_return() {
        let ctx = Context::default();
        let back = Id::new("snapshot-review-opener");
        ctx.memory_mut(|m| m.request_focus(back));
        open(&ctx);
        let state = Availability {
            photo: true,
            developing: true,
            ..Default::default()
        };
        for _ in 0..3 {
            frame(&ctx, vec![], state);
        }
        frame(&ctx, vec![egui::Event::Text("보정 차이".into())], state);
        assert!(matches!(frame(&ctx, key(Key::Enter), state), Action::None));
        assert!(matches!(
            frame(
                &ctx,
                key(Key::Enter),
                Availability {
                    snapshot: true,
                    ..state
                }
            ),
            Action::SnapshotReview
        ));
        assert!(!is_open(&ctx));
        frame(&ctx, vec![], state);
        // 실제 복귀 처리는 다음 begin에서 수행하며 검색 입력을 더 이상 소유하지 않는다.
        assert_ne!(ctx.memory(|m| m.focused()), Some(Id::new("command-search")));
    }

    /// 검색 결과가 없거나 Escape로 취소해도 명령이 실행되지 않는다.
    #[test]
    fn empty_search_and_escape_never_execute() {
        let ctx = Context::default();
        open(&ctx);
        for _ in 0..3 {
            frame(&ctx, vec![], Availability::default());
        }
        frame(
            &ctx,
            vec![egui::Event::Text("없는 명령".into())],
            Availability::default(),
        );
        assert!(matches!(
            frame(&ctx, key(Key::Enter), Availability::default()),
            Action::None
        ));
        assert!(is_open(&ctx));
        assert!(matches!(
            frame(&ctx, key(Key::Escape), Availability::default()),
            Action::None
        ));
        assert!(!is_open(&ctx));
    }
    /// 명령 키는 버튼 포커스에서 열리고 실제 텍스트 입력에서는 원래 편집기에 남는다.
    #[test]
    fn command_shortcut_respects_text_but_accepts_button_focus() {
        for text in [false, true] {
            let ctx = Context::default();
            let mut value = String::new();
            for step in 0..3 {
                let events = if step == 2 {
                    vec![egui::Event::Key {
                        key: Key::K,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers {
                            ctrl: true,
                            command: true,
                            ..Modifiers::NONE
                        },
                    }]
                } else {
                    vec![]
                };
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        begin(ctx, false);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let response = if text {
                                ui.text_edit_singleline(&mut value)
                            } else {
                                ui.button("open")
                            };
                            if step == 0 {
                                response.request_focus();
                            }
                        });
                    },
                );
            }
            assert_eq!(is_open(&ctx), !text);
        }
    }

    /// 실제 명령 버튼의 도형 위치로 클릭해 기존 검토 Action이 한 번 생성됨을 확인한다.
    #[test]
    fn pointer_executes_review_command_at_minimum_scales() {
        for scale in [1., 1.5, 2.] {
            let ctx = Context::default();
            ctx.set_pixels_per_point(scale);
            open(&ctx);
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<State>(Id::new("command-palette"))
                    .query = "XMP 재구축".into()
            });
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        ui(ctx, Availability::default());
                    },
                ));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| center(&shape.shape, "XMP 재구축 검토…"))
                .unwrap();
            let mut action = Action::None;
            for pressed in [true, false] {
                action = frame(
                    &ctx,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    Availability::default(),
                );
            }
            assert!(matches!(action, Action::XmpRebuildOpen));
            assert!(!is_open(&ctx));
        }
    }

    /// 실제 egui 텍스트 도형에서 포인터 입력 위치를 얻는다.
    fn center(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() / 2.)
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(|s| center(s, label)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod initial_tests {
    use super::*;

    /// 초기값 명령은 캡처 기준을 요구하지 않으며 사진·현상·잠금 조건을 따른다.
    #[test]
    fn snapshot_initial_search_and_availability() {
        let found = matching("초기값");
        assert_eq!(found.len(), 1);
        let command = COMMANDS[found[0]].0;
        assert!(matches!(command.action(), Action::SnapshotInitialReview));
        let ready = Availability {
            photo: true,
            developing: true,
            ..Default::default()
        };
        assert!(command.enabled(ready));
        assert!(!command.enabled(Availability::default()));
        assert!(!command.enabled(Availability {
            busy: true,
            ..ready
        }));
        assert!(!command.enabled(Availability {
            blocked: true,
            ..ready
        }));
    }
}
