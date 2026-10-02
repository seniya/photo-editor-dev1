//! 세션 포커스와 명시적인 키 소비. 편집 상태와 별도로 유지한다.
use egui::{Context, Id, Key, Modifiers, Response};

/// 이름으로 등록한 실제 위젯 ID를 읽는다. 숨김/재시작의 기본값은 호출자가 고른다.
pub fn target(ctx: &Context, name: &str) -> Option<Id> {
    ctx.data(|d| d.get_temp(Id::new("keyboard-target").with(name)))
}

/// 현재 프레임의 컨트롤을 영역 이름에 연결한다.
pub fn register(response: &Response, name: &str) {
    response
        .ctx
        .data_mut(|d| d.insert_temp(Id::new("keyboard-target").with(name), response.id));
}

/// 영역 이동은 다음 프레임에 요청하고 실제 컨트롤이 나타났을 때만 적용한다.
pub fn request(ctx: &Context, name: &str) {
    ctx.data_mut(|d| d.insert_temp(Id::new("keyboard-request"), name.to_owned()));
    ctx.request_repaint();
}

/// 나타난 컨트롤에만 일회성 포커스를 적용해 숨김 위젯의 유령 포커스를 피한다.
pub fn apply(response: &Response, name: &str) {
    register(response, name);
    let wanted = response
        .ctx
        .data(|d| d.get_temp::<String>(Id::new("keyboard-request")));
    if wanted.as_deref() == Some(name) && response.enabled() {
        response.request_focus();
        response.scroll_to_me(None);
        response
            .ctx
            .data_mut(|d| d.remove::<String>(Id::new("keyboard-request")));
    }
}

/// 새 키만 소비한다. 반복·수정키가 다른 이벤트는 해당 입력 위젯에 남긴다.
pub fn pressed(ctx: &Context, key: Key, modifiers: Modifiers) -> bool {
    ctx.input_mut(|i| {
        let found = i.events.iter().any(|e| {
            matches!(e, egui::Event::Key {
            key: k, pressed: true, repeat: false, modifiers: m, ..
        } if *k == key && m.matches_exact(modifiers))
        });
        if found {
            i.consume_key(modifiers, key);
        }
        found
    })
}

/// 목록은 화살표를 내부 탐색에 쓰고 Tab은 일반 컨트롤 이동에 남긴다.
pub fn lock_arrows(response: &Response) {
    response.ctx.memory_mut(|m| {
        m.set_focus_lock_filter(
            response.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
                ..Default::default()
            },
        )
    });
}

/// 열린 도구의 복귀 지점과 해당 도구가 가진 포커스를 세션에만 보관한다.
#[derive(Clone, Default)]
struct Surface {
    open: bool,
    back: Option<Id>,
    layer: Option<egui::LayerId>,
    entering: bool,
}

/// 도구 열기/닫기 경계에서만 복귀를 처리한다. 배경을 조작했다면 포커스를 빼앗지 않는다.
pub fn surface(ctx: &Context, name: &str, open: bool) {
    let id = Id::new("keyboard-surface").with(name);
    let mut state = ctx.data(|d| d.get_temp::<Surface>(id)).unwrap_or_default();
    if open && !state.open {
        state.back = ctx.memory(|m| m.focused());
        state.entering = true;
    } else if !open && state.open {
        let focused = ctx.memory(|m| m.focused());
        let owned = focused
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| Some(r.layer_id) == state.layer);
        if (owned || focused.is_none())
            && let Some(back) = state.back
        {
            ctx.memory_mut(|m| m.request_focus(back));
        }
        state.entering = false;
    }
    state.open = open;
    ctx.data_mut(|d| d.insert_temp(id, state));
}

/// 도구의 첫 안전 행동으로 진입하고 도구의 레이어를 기록한다.
pub fn entry(response: &Response, name: &str) {
    let id = Id::new("keyboard-surface").with(name);
    let mut state = response
        .ctx
        .data(|d| d.get_temp::<Surface>(id))
        .unwrap_or_default();
    state.layer = Some(response.layer_id);
    let focused = response.ctx.memory(|m| m.focused());
    let chosen_inside = focused != state.back
        && focused
            .and_then(|id| response.ctx.read_response(id))
            .is_some_and(|r| r.layer_id == response.layer_id);
    if state.entering && response.enabled() {
        if !chosen_inside {
            response.request_focus();
        }
        state.entering = false;
    }
    response.ctx.data_mut(|d| d.insert_temp(id, state));
}

/// 도움말은 작업 변경 없이 명시적으로 열고 닫는다.
pub fn help_open(ctx: &Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(Id::new("keyboard-help"))
            .unwrap_or(false)
    })
}

/// 텍스트 편집 상태가 있는 포커스만 구별해 버튼에서의 명령 검색은 허용한다.
pub fn text_input_active(ctx: &Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

/// F1은 도움말만 열며 잠긴 작업을 실행하지 않는다.
pub fn begin(ctx: &Context, blocked: bool) {
    if !blocked && pressed(ctx, Key::F1, Modifiers::NONE) {
        ctx.data_mut(|d| d.insert_temp(Id::new("keyboard-help"), true));
    }
    surface(ctx, "help", help_open(ctx));
}

/// 입력칸 예외와 현재 작업에서 쓸 수 있는 키를 독립 창에 표시한다.
pub fn help(ctx: &Context, library: bool) {
    if !help_open(ctx) {
        return;
    }
    let mut close = pressed(ctx, Key::Escape, Modifiers::NONE);
    egui::Modal::new(Id::new("keyboard-help-modal")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 80.).clamp(260., 440.));
        ui.heading("키보드 작업 안내");
        let response = ui.button("안내 닫기");
        entry(&response, "help");
        close |= response.clicked();
        ui.label("G: 격자 · D: 현상 · R: 자르기 · \\: 전후 · Tab: 좌우 패널 · Shift+Tab: 모든 패널");
        ui.label("F6: 필름스트립 · F7: 왼쪽 패널 · F8: 오른쪽 패널 · Ctrl+Tab: 컨트롤 이동 · Enter / Space: 버튼 실행");
        ui.label("F1: 이 안내 · Ctrl+K: 명령 검색 · Ctrl+Shift+L: 라이브러리");
        ui.label("Ctrl+F6 / Ctrl+Shift+F6: 다음 / 이전 작업 영역 (숨김 영역 제외)");
        if library {
            ui.label("검색 칸에서 Enter: 검색을 유지하고 목록 탐색에 진입");
            ui.label("목록: 화살표 이동 · Home/End 처음/끝 · PageUp/PageDown 페이지");
            ui.label("Enter: 현상 열기 · 화살표: 한 장 선택 · Space: 선택에 추가/해제");
            ui.label("Shift+화살표/Home/End: 범위 선택 · 클릭/Ctrl+클릭/Shift+클릭");
            ui.label("Ctrl+A: 모두 선택 · Ctrl+D 또는 Ctrl+Shift+A: 선택 해제 · Ctrl+I: 반전");
            ui.label("0~5: 현재 위치 별점 · P/X/U: 채택/거부/미지정 (Shift: 판정 후 다음) · B: 빠른 컬렉션 넣기/빼기");
        } else {
            ui.label("← / →: 이전 / 다음 사진 (입력칸 밖)");
            ui.label("Ctrl+S: 저장 · Ctrl+E: 출력 · Ctrl+Z/Y: 실행 취소/다시 실행");
            ui.label("Ctrl+Shift+C/V: 보정 복사/붙여넣기 · \\: 기준/현재 보기 · B: 빠른 컬렉션");
            ui.label("P/X/U·0~5: 현재 사진 선별 (Shift: 판정 후 다음 사진)");
        }
        ui.weak("입력칸·대화상자·작업 잠금에서는 배경 명령을 실행하지 않습니다. 선택과 현상에 열린 사진은 별개입니다.");
    });
    if close {
        ctx.data_mut(|d| d.insert_temp(Id::new("keyboard-help"), false));
    }
}

/// 현재 프레임에서 그린 작업 영역만 순환 대상으로 삼는다.
#[derive(Clone)]
struct Region {
    name: String,
    rect: egui::Rect,
    layer: egui::LayerId,
}

/// 프레임 시작에 이전 영역을 지워 숨김 패널과 다른 화면으로 포커스가 가지 않게 한다.
pub fn start_regions(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new("keyboard-regions"), Vec::<Region>::new()));
}

/// 영역의 실제 경계를 기록해 그 안의 입력칸에서 F6을 눌러도 다음 영역으로 간다.
pub fn region(ui: &egui::Ui, name: &str, rect: egui::Rect) {
    ui.ctx().data_mut(|d| {
        let rows = d.get_temp_mut_or_default::<Vec<Region>>(Id::new("keyboard-regions"));
        rows.push(Region {
            name: name.into(),
            rect,
            layer: ui.layer_id(),
        });
    });
}

/// 실제 표시·활성 컨트롤만 F6으로 순환하고 검토 창 내부 키는 배경으로 보내지 않는다.
pub fn cycle(ctx: &Context, blocked: bool) {
    if blocked {
        return;
    }
    let regions = ctx
        .data(|d| d.get_temp::<Vec<Region>>(Id::new("keyboard-regions")))
        .unwrap_or_default();
    let ordered: Vec<_> = [
        "workspace-tools",
        "library-search",
        "library-list",
        "develop-controls",
        "snapshot-tools",
        "filmstrip-list",
    ]
    .into_iter()
    .filter_map(|name| regions.iter().find(|r| r.name == name))
    .filter(|r| {
        target(ctx, &r.name)
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| r.enabled())
    })
    .collect();
    if ordered.is_empty() {
        return;
    }
    let focused = ctx
        .memory(|m| m.focused())
        .and_then(|id| ctx.read_response(id));
    if focused
        .as_ref()
        .is_some_and(|r| !ordered.iter().any(|region| region.layer == r.layer_id))
    {
        return;
    }
    let current = focused.as_ref().and_then(|r| {
        ordered.iter().position(|region| {
            target(ctx, &region.name) == Some(r.id)
                || (region.layer == r.layer_id && region.rect.contains(r.rect.center()))
        })
    });
    // F6은 Lightroom처럼 필름스트립 숨김에 쓰므로 영역 순환은 Ctrl+F6이다(ADR-0136).
    let reverse = pressed(
        ctx,
        Key::F6,
        Modifiers {
            shift: true,
            ..Modifiers::COMMAND
        },
    );
    if reverse || pressed(ctx, Key::F6, Modifiers::COMMAND) {
        let next = match (current, reverse) {
            (Some(i), true) => (i + ordered.len() - 1) % ordered.len(),
            (Some(i), false) => (i + 1) % ordered.len(),
            (None, true) => ordered.len() - 1,
            (None, false) => 0,
        };
        request(ctx, &ordered[next].name);
    }
    if let Some(i) = current {
        ctx.data_mut(|d| {
            d.insert_temp(Id::new("keyboard-current-region"), ordered[i].name.clone())
        });
    } else {
        ctx.data_mut(|d| d.remove::<String>(Id::new("keyboard-current-region")));
    }
}

/// 영역 표시에는 파일명·경로·편집 값을 포함하지 않는다.
pub fn region_label(ctx: &Context) -> &'static str {
    let name = ctx.data(|d| d.get_temp::<String>(Id::new("keyboard-current-region")));
    match name.as_deref() {
        Some("workspace-tools") => "상단 도구",
        Some("library-search") => "검색·필터",
        Some("library-list") => "사진 목록",
        Some("develop-controls") => "보정 도구",
        Some("snapshot-tools") => "비교 설정",
        Some("filmstrip-list") => "필름스트립",
        _ => "작업 영역",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 별도 레이어 도구를 열고 닫으면 원래 컨트롤에 포커스가 복귀한다.
    #[test]
    fn surface_returns_focus_without_stealing_background_work() {
        let ctx = Context::default();
        let mut background = None;
        for step in 0..5 {
            let _ = ctx.run(Default::default(), |ctx| {
                surface(ctx, "review", step == 1 || step == 2);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui.button("background");
                    background = Some(response.id);
                    if step == 0 {
                        response.request_focus();
                    }
                });
                if step == 1 || step == 2 {
                    egui::Window::new("review").show(ctx, |ui| {
                        entry(&ui.button("close"), "review");
                    });
                }
            });
        }
        assert_eq!(ctx.memory(|m| m.focused()), background);
    }

    /// 숨김 영역의 ID를 바로 복원하지 않고 실제 컨트롤이 나타나면 요청을 소비한다.
    #[test]
    fn hidden_target_request_waits_for_enabled_control() {
        let ctx = Context::default();
        request(&ctx, "list");
        for enabled in [false, true] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let r = ui.add_enabled(enabled, egui::Button::new("list"));
                    apply(&r, "list");
                    assert_eq!(r.has_focus(), enabled);
                });
            });
        }
    }
    /// F6은 숨긴 영역과 검토 레이어를 건너뛰며 프레임 밖 상태를 사용하지 않는다.
    #[test]
    fn cycle_excludes_hidden_regions_and_review_focus() {
        let ctx = Context::default();
        let mut review_id = None;
        for step in 0..6 {
            let events = if step == 4 {
                vec![egui::Event::Key {
                    key: Key::F6,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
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
                    start_regions(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        region(ui, "workspace-tools", ui.max_rect());
                        apply(&ui.button("tools"), "workspace-tools");
                        if step == 0 {
                            region(ui, "library-list", ui.max_rect());
                            apply(&ui.button("list"), "library-list");
                        }
                    });
                    egui::Window::new("review").show(ctx, |ui| {
                        let r = ui.button("review action");
                        if step == 2 {
                            r.request_focus();
                        }
                        review_id = Some(r.id);
                    });
                    cycle(ctx, false);
                    let regions = ctx
                        .data(|d| d.get_temp::<Vec<Region>>(Id::new("keyboard-regions")))
                        .unwrap();
                    assert_eq!(regions.len(), if step == 0 { 2 } else { 1 });
                },
            );
        }
        assert_eq!(ctx.memory(|m| m.focused()), review_id);
    }
}
