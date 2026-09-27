//! Lightroom Classic 기본 단축키 계층(ADR-0136).
//!
//! 모듈 전환(G/D), 패널 숨김(Tab·Shift+Tab·F6~F8), 선별(P/X/U/0~5, Shift는 다음 사진으로),
//! 자르기(R), 전후(\)를 Lightroom과 같은 키에 둔다. 입력칸·대화상자에서는 아무 것도 가로채지 않는다.
use egui::{Context, Event, Key, Modifiers, RawInput};

/// 숨기거나 펼칠 패널 묶음. Lightroom의 Tab·Shift+Tab·F6·F7·F8과 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panels {
    /// Tab: 좌우 패널.
    Side,
    /// Shift+Tab: 좌우 패널·필름스트립·현상 도구 막대.
    All,
    /// F7: 왼쪽 패널.
    Left,
    /// F8: 오른쪽 패널.
    Right,
    /// F6: 필름스트립.
    Filmstrip,
}

/// 선별 키 한 번의 결과. 값이 없는 쪽은 바꾸지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cull {
    /// 1 채택 · -1 거부 · 0 미지정.
    pub flag: Option<i8>,
    /// 0~5 별점.
    pub rating: Option<u8>,
    /// 6~9 색 라벨(Lightroom 저장 문자열). 같은 라벨이면 해제한다.
    pub label: Option<&'static str>,
    /// Shift를 함께 눌렀으면 판정 뒤 다음 사진으로 이동한다.
    pub advance: bool,
}

/// 이전 프레임의 차단 상태를 기록하는 키. 다음 프레임의 입력 전처리가 읽는다.
const BLOCKED: &str = "lr-keys-blocked";

/// 이번 프레임에 대화상자·검토 창·입력칸이 열려 있었는지 기록한다.
pub fn remember_blocked(ctx: &Context, blocked: bool) {
    let blocked = blocked || ctx.wants_keyboard_input();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(BLOCKED), blocked));
}

/// egui가 Tab을 포커스 이동으로 쓰기 전에 Lightroom의 패널 숨김으로 바꾼다.
///
/// 입력칸·대화상자가 열려 있던 프레임 뒤에는 원래 Tab을 그대로 둔다. Ctrl+Tab은 egui가
/// 일반 Tab처럼 컨트롤 이동에 쓰므로 키보드만 쓰는 사용자의 이동 수단으로 남는다.
pub fn filter_raw(ctx: &Context, raw: &mut RawInput) -> Option<Panels> {
    let blocked = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(BLOCKED)).unwrap_or(false));
    if blocked {
        return None;
    }
    let mut request = None;
    raw.events.retain(|event| {
        let Event::Key {
            key: Key::Tab,
            pressed,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return true;
        }
        if *pressed && !*repeat {
            request = Some(if modifiers.shift {
                Panels::All
            } else {
                Panels::Side
            });
        }
        false
    });
    request
}

/// 물리 키 기준으로 새 누름을 찾아 소비한다. Shift+1처럼 논리 키가 바뀌는 숫자에 쓴다.
pub fn pressed_physical(ctx: &Context, key: Key, modifiers: Modifiers) -> bool {
    ctx.input_mut(|i| {
        let position = i.events.iter().position(|e| {
            matches!(e, Event::Key { key: k, physical_key, pressed: true, repeat: false, modifiers: m }
                if physical_key.unwrap_or(*k) == key && m.matches_exact(modifiers))
        });
        if let Some(index) = position {
            i.events.remove(index);
        }
        position.is_some()
    })
}

/// P/X/U·0~5와 Shift 조합을 읽는다. 입력칸 포커스 검사는 호출자가 한다.
pub fn cull(ctx: &Context) -> Option<Cull> {
    for advance in [false, true] {
        let modifiers = if advance {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        for (key, flag) in [(Key::P, 1), (Key::X, -1), (Key::U, 0)] {
            if pressed_physical(ctx, key, modifiers) {
                return Some(Cull {
                    flag: Some(flag),
                    rating: None,
                    label: None,
                    advance,
                });
            }
        }
        for (rating, key) in [
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
        ]
        .into_iter()
        .enumerate()
        {
            if pressed_physical(ctx, key, modifiers) {
                return Some(Cull {
                    flag: None,
                    rating: Some(rating as u8),
                    label: None,
                    advance,
                });
            }
        }
        for (digit, key) in [
            (6u8, Key::Num6),
            (7, Key::Num7),
            (8, Key::Num8),
            (9, Key::Num9),
        ] {
            if pressed_physical(ctx, key, modifiers) {
                return Some(Cull {
                    flag: None,
                    rating: None,
                    label: crate::badges::label_for_key(digit),
                    advance,
                });
            }
        }
    }
    None
}

/// 패널 키(F6·F7·F8)를 읽는다.
pub fn panel_key(ctx: &Context) -> Option<Panels> {
    [
        (Key::F6, Panels::Filmstrip),
        (Key::F7, Panels::Left),
        (Key::F8, Panels::Right),
    ]
    .into_iter()
    .find(|(key, _)| crate::workspace_keyboard::pressed(ctx, *key, Modifiers::NONE))
    .map(|(_, panels)| panels)
}

/// 선별 값을 적용한다. 바뀌었으면 참이다.
pub fn apply_cull(selection: &mut photo_catalog::Selection, cull: Cull) -> bool {
    let before = selection.clone();
    if let Some(flag) = cull.flag {
        selection.flag = flag;
    }
    if let Some(rating) = cull.rating {
        selection.rating = rating;
    }
    if let Some(label) = cull.label {
        selection.label = if selection.label == label {
            String::new()
        } else {
            label.to_owned()
        };
    }
    *selection != before
}

/// 패널 표시 상태. 왼쪽은 라이브러리 소스 패널, 오른쪽은 현상 보정 패널이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelState {
    pub left: bool,
    pub right: bool,
    pub filmstrip: bool,
    pub toolbar: bool,
}

impl PanelState {
    /// 현재 egui 기록에서 오른쪽·필름스트립·도구 막대 상태를 읽고 왼쪽은 호출자가 넘긴다.
    pub fn read(ctx: &Context, left: bool) -> Self {
        ctx.data(|d| Self {
            left,
            right: d
                .get_temp::<bool>(egui::Id::new("develop-panel-visible"))
                .unwrap_or(true),
            filmstrip: crate::workspace_ui::filmstrip_visible(ctx),
            toolbar: d
                .get_temp::<bool>(egui::Id::new("develop-toolbar-visible"))
                .unwrap_or(true),
        })
    }

    /// 오른쪽·필름스트립·도구 막대 상태를 egui 기록에 쓴다. 왼쪽은 호출자가 반영한다.
    pub fn write(self, ctx: &Context) {
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("develop-panel-visible"), self.right);
            d.insert_temp(egui::Id::new("filmstrip-visible"), self.filmstrip);
            d.insert_temp(egui::Id::new("develop-toolbar-visible"), self.toolbar);
        });
    }

    /// Lightroom처럼 하나라도 보이면 모두 숨기고, 모두 숨겨져 있으면 모두 펼친다.
    pub fn toggle(self, panels: Panels) -> Self {
        let mut next = self;
        match panels {
            Panels::Side => {
                let show = !(self.left || self.right);
                next.left = show;
                next.right = show;
            }
            Panels::All => {
                let show = !(self.left || self.right || self.filmstrip || self.toolbar);
                next = Self {
                    left: show,
                    right: show,
                    filmstrip: show,
                    toolbar: show,
                };
            }
            Panels::Left => next.left = !self.left,
            Panels::Right => next.right = !self.right,
            Panels::Filmstrip => next.filmstrip = !self.filmstrip,
        }
        next
    }
}

/// 현상 도구 막대를 그릴지. Shift+Tab으로 숨길 수 있다.
pub fn toolbar_visible(ctx: &Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("develop-toolbar-visible"))
            .unwrap_or(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 키 이벤트 하나를 만든다.
    fn key(key: Key, physical: Option<Key>, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: physical,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Tab은 패널 숨김이 되고 Ctrl+Tab은 컨트롤 이동으로 남는다. 입력칸 뒤에는 가로채지 않는다.
    #[test]
    fn tab_becomes_panel_toggle_only_outside_text_and_dialogs() {
        let ctx = Context::default();
        let mut raw = RawInput {
            events: vec![
                key(Key::Tab, None, Modifiers::NONE),
                key(Key::Tab, None, Modifiers::CTRL),
            ],
            ..Default::default()
        };
        assert_eq!(filter_raw(&ctx, &mut raw), Some(Panels::Side));
        assert_eq!(raw.events.len(), 1, "Ctrl+Tab은 egui 포커스 이동에 남는다");
        let mut raw = RawInput {
            events: vec![key(Key::Tab, None, Modifiers::SHIFT)],
            ..Default::default()
        };
        assert_eq!(filter_raw(&ctx, &mut raw), Some(Panels::All));
        remember_blocked(&ctx, true);
        let mut raw = RawInput {
            events: vec![key(Key::Tab, None, Modifiers::NONE)],
            ..Default::default()
        };
        assert_eq!(filter_raw(&ctx, &mut raw), None);
        assert_eq!(raw.events.len(), 1, "대화상자 안의 Tab은 그대로 둔다");
    }

    /// Shift+숫자는 논리 키가 기호로 바뀌어도 물리 키로 별점·자동 다음을 만든다.
    #[test]
    fn shifted_digits_and_letters_cull_with_advance() {
        let ctx = Context::default();
        let mut found = None;
        let _ = ctx.run(
            RawInput {
                events: vec![key(Key::Exclamationmark, Some(Key::Num1), Modifiers::SHIFT)],
                ..Default::default()
            },
            |ctx| found = cull(ctx),
        );
        assert_eq!(
            found,
            Some(Cull {
                flag: None,
                rating: Some(1),
                label: None,
                advance: true
            })
        );
        let _ = ctx.run(
            RawInput {
                events: vec![key(Key::X, Some(Key::X), Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| found = cull(ctx),
        );
        assert_eq!(found.and_then(|c| c.flag), Some(-1));
        assert!(!found.unwrap().advance);
    }

    /// Tab은 좌우를, Shift+Tab은 전부를 함께 숨기고 다시 펼친다.
    #[test]
    fn panel_toggles_follow_lightroom_grouping() {
        let all = PanelState {
            left: true,
            right: true,
            filmstrip: true,
            toolbar: true,
        };
        let side = all.toggle(Panels::Side);
        assert!(!side.left && !side.right && side.filmstrip && side.toolbar);
        assert_eq!(side.toggle(Panels::Side), all);
        let none = all.toggle(Panels::All);
        assert!(!none.left && !none.right && !none.filmstrip && !none.toolbar);
        assert_eq!(none.toggle(Panels::All), all);
        assert!(!all.toggle(Panels::Filmstrip).filmstrip);
        assert!(!all.toggle(Panels::Right).right && all.toggle(Panels::Right).left);
    }

    /// 선별 값은 바뀐 쪽만 적용하고 같은 값은 변경으로 보지 않는다.
    #[test]
    fn cull_changes_only_requested_field() {
        let mut selection = photo_catalog::Selection::default();
        let pick = Cull {
            flag: Some(1),
            rating: None,
            label: None,
            advance: false,
        };
        assert!(apply_cull(&mut selection, pick));
        assert!(!apply_cull(&mut selection, pick));
        assert_eq!(selection.rating, 0);
        let red = Cull {
            label: Some("Red"),
            flag: None,
            ..pick
        };
        assert!(apply_cull(&mut selection, red));
        assert_eq!(selection.label, "Red");
        assert!(apply_cull(&mut selection, red), "같은 색은 해제");
        assert!(selection.label.is_empty());
    }
}
