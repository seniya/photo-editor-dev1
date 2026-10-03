//! 라이브러리 한 장 보기의 메타데이터 패널(roadmap_131 C8, Lightroom Metadata·Keywording).
//!
//! 제목·설명·저작권·키워드(쉼표로 구분)를 고친다. 입력칸에서 벗어나거나 Enter를 누르면 저장하고,
//! 저장은 XMP `dc:`에도 반영된다(가상 사본 제외). 목록 사진에는 정보가 없어 처음 보일 때 따로 읽는다.
use crate::Action;
use photo_catalog::{Info, Photo, PhotoId};

/// 편집 중인 정보.
#[derive(Default)]
pub struct State {
    /// 입력칸이 가리키는 사진.
    id: Option<PhotoId>,
    /// 읽기를 요청한 사진(응답 전 중복 요청 방지).
    requested: Option<PhotoId>,
    /// 아직 작업 스레드에 보내지 않은 읽기 요청. 키 입력 처리를 막지 않도록 행동과 따로 둔다.
    load: Option<PhotoId>,
    /// 마지막으로 읽거나 저장한 값. `None`이면 아직 모른다.
    loaded: Option<Info>,
    title: String,
    caption: String,
    copyright: String,
    keywords: String,
}

impl State {
    /// 읽거나 저장한 정보를 받는다. 다른 사진의 늦은 응답은 버린다.
    pub fn receive(&mut self, id: &PhotoId, info: Option<Info>) {
        if self.id.as_ref() != Some(id) && self.requested.as_ref() != Some(id) {
            return;
        }
        let info = info.unwrap_or_default();
        self.title = info.title.clone();
        self.caption = info.caption.clone();
        self.copyright = info.copyright.clone();
        self.keywords = info.keywords.join(", ");
        self.loaded = Some(info);
        self.id = Some(id.clone());
        self.requested = None;
    }

    /// 입력칸의 값으로 만든 정보.
    fn draft(&self) -> Info {
        Info {
            title: self.title.trim().to_owned(),
            caption: self.caption.trim_end().to_owned(),
            copyright: self.copyright.trim().to_owned(),
            keywords: Info::parse_keywords(&self.keywords),
        }
    }

    /// 보내야 할 정보 읽기 요청을 꺼낸다.
    pub fn take_load(&mut self) -> Option<PhotoId> {
        self.load.take()
    }

    /// 패널을 그린다. 저장 요청을 돌려준다. 읽기 요청은 `take_load`로 꺼낸다.
    pub fn ui(&mut self, ui: &mut egui::Ui, photo: &Photo, busy: bool) -> Option<Action> {
        if self.id.as_ref() != Some(&photo.id) {
            self.id = Some(photo.id.clone());
            self.loaded = None;
            if self.requested.as_ref() != Some(&photo.id) {
                self.requested = Some(photo.id.clone());
                self.load = Some(photo.id.clone());
            }
        }
        crate::theme::panel_header(ui, "메타데이터", None);
        let Some(loaded) = self.loaded.clone() else {
            ui.weak("읽는 중…");
            return None;
        };
        let mut commit = false;
        ui.add_enabled_ui(!busy, |ui| {
            for (label, value, multiline, hint) in [
                ("제목", &mut self.title, false, ""),
                ("설명", &mut self.caption, true, ""),
                ("저작권", &mut self.copyright, false, "© 이름"),
                (
                    "키워드",
                    &mut self.keywords,
                    false,
                    "쉼표로 구분 · Enter로 저장",
                ),
            ] {
                ui.weak(label);
                let edit = if multiline {
                    egui::TextEdit::multiline(value).desired_rows(2)
                } else {
                    crate::theme::field(egui::TextEdit::singleline(value))
                };
                let response = ui.add(
                    edit.id(egui::Id::new(("metadata", label)))
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                commit |= response.lost_focus();
            }
        });
        if photo.master.is_some() {
            ui.weak("가상 사본의 정보는 XMP에 쓰지 않습니다.");
        }
        let draft = self.draft();
        if commit && draft != loaded {
            if let Err(error) = draft.validate() {
                crate::theme::error_text(ui, error);
                return None;
            }
            return Some(Action::SetInfo(photo.id.clone(), Box::new(draft)));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 사진 한 장(정보는 목록처럼 비어 있다).
    fn photo() -> (tempfile::TempDir, Photo) {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("a.arw");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photo = catalog
            .register(&raw, &photo_catalog::PhotoMetadata::default())
            .unwrap();
        (dir, photo)
    }

    /// 처음 보이면 읽기를 요청하고, 받은 뒤 입력칸을 벗어나면 바뀐 값만 저장 요청한다.
    #[test]
    fn loads_then_commits_changed_fields_on_focus_loss() {
        let (_dir, photo) = photo();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut state = State::default();
        let run = |events: Vec<egui::Event>, state: &mut State| {
            let mut action = None;
            let out = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        action = state.ui(ui, &photo, false);
                    });
                },
            );
            (out, action)
        };
        let (_, action) = run(vec![], &mut state);
        assert!(action.is_none());
        assert_eq!(state.take_load(), Some(photo.id.clone()));
        run(vec![], &mut state);
        assert_eq!(state.take_load(), None, "응답 전에는 다시 요청하지 않는다");
        state.receive(
            &photo.id,
            Some(Info {
                keywords: vec!["드론".into()],
                ..Default::default()
            }),
        );
        assert_eq!(state.keywords, "드론");
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("metadata", "키워드"))));
        run(vec![], &mut state);
        let (_, action) = run(vec![egui::Event::Text(", 겨울".into())], &mut state);
        assert!(action.is_none(), "입력 중에는 저장하지 않는다");
        let enter = [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            })
            .to_vec();
        let (_, action) = run(enter, &mut state);
        match action {
            Some(Action::SetInfo(id, info)) => {
                assert_eq!(id, photo.id);
                assert_eq!(info.keywords, ["드론", "겨울"]);
            }
            other => panic!("저장 요청 필요: {other:?}"),
        }
    }
}
