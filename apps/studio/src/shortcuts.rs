//! 입력칸과 대화상자의 키를 가로채지 않는 앱 단축키.
use crate::Action;

/// 새 키 누름만 처리하고 입력 포커스·작업 잠금·대화상자에서는 전역 동작을 막는다.
pub fn action(ctx: &egui::Context, busy: bool, dialog: bool, developing: bool) -> Action {
    if busy || dialog || ctx.wants_keyboard_input() {
        return Action::None;
    }
    if let Some(next) = lightroom_keys(ctx, developing) {
        return next;
    }
    ctx.input(|input| {
        for event in &input.events {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if developing && modifiers.is_none() {
                match key {
                    egui::Key::ArrowLeft => return Action::Navigate(-1),
                    egui::Key::ArrowRight => return Action::Navigate(1),
                    _ => {}
                }
            }
            if modifiers.command && modifiers.alt && modifiers.shift && *key == egui::Key::E {
                return Action::ExportPrevious;
            }
            if developing
                && modifiers.command
                && modifiers.alt
                && *key == egui::Key::V
                && !modifiers.shift
            {
                return Action::PastePrevious;
            }
            if !modifiers.command || modifiers.alt {
                continue;
            }
            return match (key, modifiers.shift, developing) {
                (egui::Key::S, true, true) => Action::SyncSettings,
                (egui::Key::O, false, _) => Action::Browse,
                (egui::Key::Quote, false, _) => Action::VirtualCopy,
                (egui::Key::OpenBracket, false, _) => {
                    Action::Rotate(photo_core::orientation::Orientation::ROTATE_CCW)
                }
                (egui::Key::CloseBracket, false, _) => {
                    Action::Rotate(photo_core::orientation::Orientation::ROTATE_CW)
                }
                (egui::Key::C, true, true) => Action::Copy,
                (egui::Key::V, true, true) => Action::Paste,
                (egui::Key::L, true, _) => Action::Library,
                (egui::Key::S, false, true) => Action::Save,
                (egui::Key::E, false, true) => Action::Export,
                (egui::Key::Z, false, true) => Action::Undo,
                (egui::Key::Z, true, true) | (egui::Key::Y, false, true) => Action::Redo,
                _ => Action::None,
            };
        }
        Action::None
    })
}

/// Lightroom Classic의 한 글자 단축키(ADR-0136). 수정키 없는 새 누름만 쓴다.
///
/// 현상: G 격자, E 한 장 보기, \\ 전후, B 빠른 컬렉션, R 자르기, Shift+R 참조 보기, P/X/U·0~5 선별(Shift는 다음 사진).
/// 라이브러리: G 격자, E 한 장 보기, D 현상, R 자르기. 라이브러리의 선별·B는 사진 목록이 처리한다. F6~F8은 두 화면 공통이다.
fn lightroom_keys(ctx: &egui::Context, developing: bool) -> Option<Action> {
    use crate::{lr_keys, workspace_keyboard::pressed};
    use egui::{Key, Modifiers};
    if let Some(panels) = lr_keys::panel_key(ctx) {
        return Some(Action::Panels(panels));
    }
    if developing {
        if let Some(cull) = lr_keys::cull(ctx) {
            return Some(Action::Cull(cull));
        }
        for (key, next) in [
            (Key::G, Action::LibraryView(false)),
            (Key::E, Action::LibraryView(true)),
            (Key::Backslash, Action::SnapshotToggle),
            (Key::B, Action::QuickCollection),
            (Key::R, Action::CropTool),
            (Key::V, Action::ToggleMonochrome),
            (Key::Q, Action::SpotTool),
        ] {
            if pressed(ctx, key, Modifiers::NONE) {
                return Some(next);
            }
        }
        if pressed(ctx, Key::R, Modifiers::SHIFT) {
            return Some(Action::ReferenceView);
        }
        if pressed(ctx, Key::Y, Modifiers::SHIFT) {
            return Some(Action::BeforeAfter(true));
        }
        if pressed(ctx, Key::Y, Modifiers::NONE) {
            return Some(Action::BeforeAfter(false));
        }
        if pressed(ctx, Key::J, Modifiers::NONE) {
            // J: 클리핑 표시(화면 전용).
            let on = ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("clip-overlay"))
                    .unwrap_or(false)
            });
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("clip-overlay"), !on));
            return Some(Action::ClipOverlayChanged);
        }
        if pressed(ctx, Key::A, Modifiers::NONE) && crate::spot_tool::active(ctx) {
            // A: 점 제거 도구가 켜져 있으면 먼지 찾기(Visualize Spots) 켜기/끄기. 화면 전용이다.
            crate::spot_tool::toggle_visualize(ctx);
            return Some(Action::None);
        }
        if pressed(ctx, Key::W, Modifiers::NONE) {
            // W: WB 스포이트 켜기/끄기(Lightroom). 동작은 사진 클릭에서 일어난다.
            let on = ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("wb-picker"))
                    .unwrap_or(false)
            });
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("wb-picker"), !on));
            return Some(Action::None);
        }
        if pressed(
            ctx,
            Key::U,
            Modifiers {
                shift: true,
                ..Modifiers::COMMAND
            },
        ) {
            return Some(Action::AutoWhiteBalance);
        }
        if pressed(ctx, Key::U, Modifiers::COMMAND) {
            return Some(Action::AutoTone);
        }
        return None;
    }
    if pressed(ctx, Key::Backslash, Modifiers::NONE) {
        // 라이브러리의 \\는 Lightroom처럼 필터 바를 숨기거나 보인다.
        let shown = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("library-filter-visible"))
                .unwrap_or(true)
        });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("library-filter-visible"), !shown));
        return Some(Action::None);
    }
    for (key, next) in [
        (Key::D, Action::DevelopFocused),
        (Key::R, Action::CropTool),
        (Key::G, Action::LibraryView(false)),
        (Key::E, Action::LibraryView(true)),
    ] {
        if pressed(ctx, key, Modifiers::NONE) {
            return Some(next);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 실제 egui 프레임에 키 이벤트와 입력 포커스를 넣는다.
    fn press(busy: bool, dialog: bool, developing: bool, repeat: bool, text_focus: bool) -> Action {
        let ctx = egui::Context::default();
        let mut text = String::new();
        if text_focus {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.text_edit_singleline(&mut text).request_focus();
                });
            });
        }
        if repeat {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                    ..Default::default()
                },
                |_| {},
            );
        }
        let mut result = Action::None;
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |ctx| {
                if text_focus {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.text_edit_singleline(&mut text);
                    });
                }
                result = action(ctx, busy, dialog, developing);
            },
        );
        result
    }
    /// 편집 화면의 단일 입력만 적용하고 모달·텍스트·반복·빈 화면은 보호한다.
    #[test]
    fn keyboard_respects_focus_context_and_repeat() {
        assert!(matches!(
            press(false, false, true, false, false),
            Action::Undo
        ));
        for args in [
            (true, false, true, false, false),
            (false, true, true, false, false),
            (false, false, false, false, false),
            (false, false, true, true, false),
            (false, false, true, false, true),
        ] {
            assert!(matches!(
                press(args.0, args.1, args.2, args.3, args.4),
                Action::None
            ));
        }
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    /// 좌우 이동은 현상 화면의 새 키에만 반응하고 텍스트·대화상자·수정키를 보호한다.
    #[test]
    fn arrows_respect_workspace_modifiers_and_dialog() {
        for (developing, dialog, repeat, modifiers, allowed) in [
            (true, false, false, egui::Modifiers::NONE, true),
            (false, false, false, egui::Modifiers::NONE, false),
            (true, true, false, egui::Modifiers::NONE, false),
            (true, false, true, egui::Modifiers::NONE, false),
            (true, false, false, egui::Modifiers::SHIFT, false),
        ] {
            let ctx = egui::Context::default();
            if repeat {
                let _ = ctx.run(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: egui::Key::ArrowRight,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        }],
                        ..Default::default()
                    },
                    |_| {},
                );
            }
            let mut actual = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::ArrowRight,
                        physical_key: None,
                        pressed: true,
                        repeat,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    actual = action(ctx, false, dialog, developing);
                },
            );
            assert_eq!(matches!(actual, Action::Navigate(1)), allowed);
        }
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;
    /// 복사/붙여넣기의 실제 키 이벤트도 입력칸과 모달에서 가로채지 않는다.
    #[test]
    fn copy_paste_keys_respect_text_and_modal() {
        for key in [egui::Key::C, egui::Key::V] {
            for (text_focus, dialog) in [(false, false), (true, false), (false, true)] {
                let ctx = egui::Context::default();
                let mut text = String::from("owner text");
                if text_focus {
                    let _ = ctx.run(Default::default(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.text_edit_singleline(&mut text).request_focus();
                        });
                    });
                }
                let mut next = Action::None;
                let _ = ctx.run(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers {
                                shift: true,
                                ..egui::Modifiers::COMMAND
                            },
                        }],
                        ..Default::default()
                    },
                    |ctx| {
                        next = action(ctx, false, dialog, true);
                    },
                );
                if text_focus || dialog {
                    assert!(matches!(next, Action::None));
                } else if key == egui::Key::C {
                    assert!(matches!(next, Action::Copy));
                } else {
                    assert!(matches!(next, Action::Paste));
                }
            }
        }
    }

    /// Ctrl+[ / Ctrl+]는 왼쪽·오른쪽 90° 회전이다(라이브러리에서도).
    #[test]
    fn bracket_keys_rotate() {
        use photo_core::orientation::Orientation;
        for (key, developing, want) in [
            (egui::Key::CloseBracket, true, Orientation::ROTATE_CW),
            (egui::Key::OpenBracket, false, Orientation::ROTATE_CCW),
        ] {
            let ctx = egui::Context::default();
            let mut next = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                    ..Default::default()
                },
                |ctx| next = action(ctx, false, false, developing),
            );
            assert!(matches!(next, Action::Rotate(o) if o == want), "{key:?}");
        }
    }

    /// Shift+R은 현상에서 참조 보기, R은 자르기다.
    #[test]
    fn shift_r_toggles_reference_view_in_develop() {
        for (shift, expected) in [(true, "reference"), (false, "crop")] {
            let ctx = egui::Context::default();
            let mut next = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::R,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: if shift {
                            egui::Modifiers::SHIFT
                        } else {
                            egui::Modifiers::NONE
                        },
                    }],
                    ..Default::default()
                },
                |ctx| next = action(ctx, false, false, true),
            );
            let got = match next {
                Action::ReferenceView => "reference",
                Action::CropTool => "crop",
                _ => "none",
            };
            assert_eq!(got, expected);
        }
    }

    /// Ctrl+Alt+V는 Previous, Ctrl+Shift+S는 Sync이며 현상 화면에서만 동작한다.
    #[test]
    fn previous_and_sync_keys() {
        for (key, alt, shift, developing, expected) in [
            (egui::Key::V, true, false, true, "previous"),
            (egui::Key::S, false, true, true, "sync"),
            (egui::Key::V, true, false, false, "none"),
            (egui::Key::S, false, true, false, "none"),
        ] {
            let ctx = egui::Context::default();
            let mut next = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers {
                            alt,
                            shift,
                            ..egui::Modifiers::COMMAND
                        },
                    }],
                    ..Default::default()
                },
                |ctx| next = action(ctx, false, false, developing),
            );
            let got = match next {
                Action::PastePrevious => "previous",
                Action::SyncSettings => "sync",
                _ => "none",
            };
            assert_eq!(got, expected, "{key:?}");
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    /// \\ 전환은 새 무수정 현상 키에만 반응하고 입력칸/모달/잠금을 보호한다.
    #[test]
    fn snapshot_key_guards() {
        for (busy, dialog, developing, repeat, allowed) in [
            (false, false, true, false, true),
            (true, false, true, false, false),
            (false, true, true, false, false),
            (false, false, false, false, false),
            (false, false, true, true, false),
        ] {
            let ctx = egui::Context::default();
            if repeat {
                let _ = ctx.run(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: egui::Key::Backslash,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |_| {},
                );
            }
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Backslash,
                        physical_key: None,
                        pressed: true,
                        repeat,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    assert_eq!(
                        matches!(
                            action(ctx, busy, dialog, developing),
                            Action::SnapshotToggle
                        ),
                        allowed
                    );
                },
            );
        }
    }
}
