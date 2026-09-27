//! 사진별 세션 편집 이력. 드래그를 묶고 사진 수/이력 수를 제한한다.
use photo_catalog::PhotoId;
use photo_core::edit::EditSpec;
use std::collections::{HashMap, VecDeque};

struct Entry {
    current: EditSpec,
    undo: VecDeque<EditSpec>,
    redo: Vec<EditSpec>,
    dragging: bool,
    revision: u64,
}

#[derive(Default)]
pub struct History {
    entries: HashMap<PhotoId, Entry>,
    order: VecDeque<PhotoId>,
    revision: u64,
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
        if !self.entries.contains_key(id) {
            self.revision += 1;
        }
        let entry = self.entries.entry(id.clone()).or_insert_with(|| Entry {
            current: spec,
            undo: VecDeque::new(),
            redo: Vec::new(),
            dragging: false,
            revision: self.revision,
        });
        if entry.current != spec {
            self.revision += 1;
            entry.revision = self.revision;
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

    /// 저장값으로 재시작 이력을 복원한다. 손상 검증은 catalog가 수행한다.
    pub fn restore(
        &mut self,
        id: &PhotoId,
        current: EditSpec,
        journal: Option<&photo_catalog::EditJournal>,
    ) {
        self.entries.remove(id);
        self.observe(id, current, false);
        if let Some(journal) = journal.filter(|j| j.validate(&current).is_ok()) {
            let entry = self.entries.get_mut(id).unwrap();
            entry.undo = journal.specs[..journal.cursor].iter().copied().collect();
            entry.redo = journal.specs[journal.cursor + 1..]
                .iter()
                .rev()
                .copied()
                .collect();
        }
    }

    /// 프레임 관측 전 저장도 마지막 명시 입력을 빠뜨리지 않고 제한 저널로 만든다.
    pub fn journal(&self, id: &PhotoId, current: EditSpec) -> photo_catalog::EditJournal {
        let Some(entry) = self.entries.get(id) else {
            return photo_catalog::EditJournal {
                cursor: 0,
                specs: vec![current],
            };
        };
        let mut specs: Vec<_> = entry
            .undo
            .iter()
            .copied()
            .chain(std::iter::once(entry.current))
            .collect();
        let cursor;
        if entry.current == current {
            cursor = specs.len() - 1;
            specs.extend(entry.redo.iter().rev().copied());
        } else {
            if entry.dragging {
                specs.pop();
            }
            specs.push(current);
            if specs.len() > 101 {
                specs.remove(0);
            }
            cursor = specs.len() - 1;
        }
        photo_catalog::EditJournal { cursor, specs }
    }

    /// 매 프레임 전체 저널을 복제하지 않고 저장 위치/내용 변경을 비교한다.
    pub fn needs_save(
        &self,
        id: &PhotoId,
        current: EditSpec,
        saved: Option<&photo_catalog::EditJournal>,
    ) -> bool {
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        if entry.current != current {
            return saved != Some(&self.journal(id, current));
        }
        let Some(saved) = saved else {
            return !entry.undo.is_empty() || !entry.redo.is_empty();
        };
        entry.undo.len() != saved.cursor
            || !entry
                .undo
                .iter()
                .chain(std::iter::once(&entry.current))
                .chain(entry.redo.iter().rev())
                .eq(saved.specs.iter())
    }

    /// 도구모음·명령 검색·실행 직전이 같은 가능 여부와 이유를 사용한다.
    pub fn availability(
        &self,
        id: Option<&PhotoId>,
        current: EditSpec,
        blocked: bool,
        redo: bool,
    ) -> Availability {
        if id.is_none() {
            return Availability {
                reason: Some("열린 사진이 없습니다"),
            };
        }
        if blocked {
            return Availability {
                reason: Some("작업 또는 후보 검토를 마친 뒤 실행하세요"),
            };
        }
        let enabled = self.entries.get(id.unwrap()).is_some_and(|entry| {
            if redo {
                entry.current == current && !entry.redo.is_empty()
            } else {
                !entry.undo.is_empty() || (entry.current != current && !entry.dragging)
            }
        });
        Availability {
            reason: (!enabled).then_some(if redo {
                "다시 실행할 보정이 없습니다"
            } else {
                "되돌릴 보정이 없습니다"
            }),
        }
    }

    /// 일치하는 현재 사진의 보존 명세만 복제하며 조회로 LRU나 undo를 바꾸지 않는다.
    pub fn timeline(&self, id: &PhotoId, current: EditSpec) -> Option<Timeline> {
        let e = self.entries.get(id)?;
        (e.current == current).then(|| Timeline {
            revision: e.revision,
            cursor: e.undo.len(),
            specs: e
                .undo
                .iter()
                .copied()
                .chain(std::iter::once(e.current))
                .chain(e.redo.iter().rev().copied())
                .collect(),
        })
    }

    /// 복제 전에 사진별 변경 세대를 조회한다. 값 불일치에서는 이전 이력을 노출하지 않는다.
    pub fn revision(&self, id: &PhotoId, current: EditSpec) -> Option<u64> {
        self.entries
            .get(id)
            .filter(|e| e.current == current)
            .map(|e| e.revision)
    }

    /// 타임라인 위치로 한 번에 이동한다(이력 패널 클릭). 되돌리기/다시 실행을 반복한 것과 같다.
    pub fn jump(&mut self, id: &PhotoId, index: usize) -> Option<EditSpec> {
        let cursor = self.entries.get(id)?.undo.len();
        let mut spec = None;
        if index < cursor {
            for _ in index..cursor {
                spec = self.undo(id);
            }
        } else {
            for _ in cursor..index {
                spec = self.redo(id);
            }
        }
        spec
    }

    /// 현재 사진의 마지막 편집을 취소하고 화면에 적용할 명세를 반환한다.
    pub fn undo(&mut self, id: &PhotoId) -> Option<EditSpec> {
        let e = self.entries.get_mut(id)?;
        let previous = e.undo.pop_back()?;
        e.redo.push(e.current);
        e.current = previous;
        e.dragging = false;
        self.revision += 1;
        e.revision = self.revision;
        Some(previous)
    }

    /// 새 편집이 끼어들지 않은 경우에만 취소한 편집을 다시 적용한다.
    pub fn redo(&mut self, id: &PhotoId) -> Option<EditSpec> {
        let e = self.entries.get_mut(id)?;
        let next = e.redo.pop()?;
        e.undo.push_back(e.current);
        e.current = next;
        e.dragging = false;
        self.revision += 1;
        e.revision = self.revision;
        Some(next)
    }
}

/// 공통 이력 명령 상태. 텍스트 입력 보호는 기존 키보드 라우팅에서 처리한다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Availability {
    pub reason: Option<&'static str>,
}

/// 최대 101개 보존 위치. cursor는 현재 명세이고 이후 위치는 redo 순서다.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub revision: u64,
    pub cursor: usize,
    pub specs: Vec<EditSpec>,
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 이력 패널 이동은 위치 차이만큼 되돌리기/다시 실행과 같다.
    #[test]
    fn jump_moves_across_undo_and_redo() {
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let mut history = History::default();
        let specs: Vec<_> = (0..4)
            .map(|i| {
                let mut s = EditSpec::neutral();
                s.set_exposure_ev(i as f32 * 0.5);
                s
            })
            .collect();
        for s in &specs {
            history.observe(&id, *s, false);
        }
        assert_eq!(history.jump(&id, 1), Some(specs[1]));
        assert_eq!(history.timeline(&id, specs[1]).unwrap().cursor, 1);
        assert_eq!(history.jump(&id, 3), Some(specs[3]));
        assert_eq!(history.jump(&id, 3), None, "같은 위치는 그대로");
    }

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
