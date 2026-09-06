//! 사진별 세션 편집 이력. 드래그를 묶고 사진 수/이력 수를 제한한다.
use photo_catalog::PhotoId;
use photo_core::edit::EditSpec;
use std::collections::{HashMap, VecDeque};

struct Entry {
    current: EditSpec,
    undo: VecDeque<EditSpec>,
    redo: Vec<EditSpec>,
    dragging: bool,
}

#[derive(Default)]
pub struct History {
    entries: HashMap<PhotoId, Entry>,
    order: VecDeque<PhotoId>,
}

impl History {
    /// 같은 사진의 연속 드래그만 하나의 조작으로 묶는다.
    pub fn observe(&mut self, id: &PhotoId, spec: EditSpec, dragging: bool) {
        self.order.retain(|key| key != id);
        self.order.push_back(id.clone());
        if self.order.len() > 100
            && let Some(old) = self.order.pop_front()
        {
            self.entries.remove(&old);
        }
        let entry = self.entries.entry(id.clone()).or_insert_with(|| Entry {
            current: spec,
            undo: VecDeque::new(),
            redo: Vec::new(),
            dragging: false,
        });
        if entry.current != spec {
            if !entry.dragging {
                entry.undo.push_back(entry.current);
            }
            if entry.undo.len() > 100 {
                entry.undo.pop_front();
            }
            entry.redo.clear();
            entry.current = spec;
            entry.dragging = dragging;
        }
        if !dragging {
            entry.dragging = false;
        }
    }

    /// 현재 사진의 마지막 편집을 취소하고 화면에 적용할 명세를 반환한다.
    pub fn undo(&mut self, id: &PhotoId) -> Option<EditSpec> {
        let e = self.entries.get_mut(id)?;
        let previous = e.undo.pop_back()?;
        e.redo.push(e.current);
        e.current = previous;
        e.dragging = false;
        Some(previous)
    }

    /// 새 편집이 끼어들지 않은 경우에만 취소한 편집을 다시 적용한다.
    pub fn redo(&mut self, id: &PhotoId) -> Option<EditSpec> {
        let e = self.entries.get_mut(id)?;
        let next = e.redo.pop()?;
        e.undo.push_back(e.current);
        e.current = next;
        e.dragging = false;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 드래그 묶음·새 편집 후 redo 폐기·사진별 분리를 확인한다.
    #[test]
    fn gestures_and_photo_isolation() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let path = dir.path().join("photo.ARW");
        std::fs::write(&path, b"raw").unwrap();
        let id = catalog.register(&path, &Default::default()).unwrap().id;
        let mut history = History::default();
        let neutral = EditSpec::neutral();
        let mut spec = neutral;
        history.observe(&id, spec, false);
        for v in [0.5, 1.0, 1.5] {
            spec.set_exposure_ev(v);
            history.observe(&id, spec, true);
        }
        history.observe(&id, spec, false);
        assert_eq!(history.undo(&id), Some(neutral));
        assert_eq!(history.redo(&id), Some(spec));
        history.undo(&id);
        spec.set_exposure_ev(-1.0);
        history.observe(&id, spec, false);
        assert!(history.redo(&id).is_none());
        assert_eq!(history.undo(&id), Some(neutral));
        let second = dir.path().join("second.ARW");
        std::fs::write(&second, b"raw2").unwrap();
        let second = catalog.register(&second, &Default::default()).unwrap().id;
        history.observe(&second, neutral, false);
        let mut other = neutral;
        other.set_wb(0.8, -0.8);
        history.observe(&second, other, false);
        assert_eq!(history.undo(&second), Some(neutral));
        assert!(history.undo(&id).is_none());
        for step in 0..120 {
            spec.set_exposure_ev(step as f32 / 30.0);
            history.observe(&id, spec, false);
        }
        assert!(history.entries[&id].undo.len() <= 100);
    }
}
