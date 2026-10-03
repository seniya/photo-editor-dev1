//! 카메라 색감 계산 결과를 현재 편집과 대조하고 명시적 적용까지 보관한다.
use crate::Action;
use photo_catalog::{Photo, Selection};
use photo_core::{camera_look::LookEstimate, edit::EditSpec};

#[derive(Clone)]
struct Target {
    photo: Photo,
    spec: EditSpec,
    selection: Selection,
}
#[derive(Default)]
pub struct State {
    generation: u64,
    target: Option<Target>,
    pub pending: bool,
    estimate: Option<LookEstimate>,
    error: Option<String>,
}
impl State {
    /// 실행 시점의 미저장 편집까지 고정하며 완료 후 자동 적용하지 않는다.
    pub fn begin(&mut self, photo: Photo, spec: EditSpec, selection: Selection) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.target = Some(Target {
            photo,
            spec,
            selection,
        });
        self.pending = true;
        self.estimate = None;
        self.error = None;
        self.generation
    }
    /// 요청 당시 ID·revision·경로와 후속 미저장 편집/선별을 모두 비교한다.
    fn matches(&self, photo: Option<&Photo>, spec: EditSpec, selection: &Selection) -> bool {
        self.target
            .as_ref()
            .zip(photo)
            .is_some_and(|(target, photo)| {
                target.photo.id == photo.id
                    && target.photo.revision == photo.revision
                    && target.photo.path == photo.path
                    && target.spec == spec
                    && target.selection == *selection
            })
    }
    /// 다른 ID/revision의 응답이 현재 요청의 pending을 풀지 않도록 한다.
    pub fn accepts(&self, generation: u64, id: &photo_catalog::PhotoId, revision: i64) -> bool {
        generation == self.generation
            && self.pending
            && self
                .target
                .as_ref()
                .is_some_and(|target| target.photo.id == *id && target.photo.revision == revision)
    }

    /// 현재 세대의 응답만 완료 처리하고 변경된 편집에는 검토 후보를 주지 않는다.
    pub fn receive(
        &mut self,
        generation: u64,
        photo: Option<&Photo>,
        spec: EditSpec,
        selection: &Selection,
        result: Result<LookEstimate, String>,
    ) {
        if generation != self.generation || !self.pending {
            return;
        }
        self.pending = false;
        if !self.matches(photo, spec, selection) {
            self.error = Some("계산 중 사진 또는 편집이 바뀌었습니다. 다시 비교하세요.".into());
            return;
        }
        match result {
            Ok(estimate) => self.estimate = Some(estimate),
            Err(error) => self.error = Some(error),
        }
    }
    /// 검토 후 추가 편집도 적용 직전에 다시 확인하며 정본 쓰기는 호출자가 수행한다.
    pub fn apply(
        &mut self,
        photo: Option<&Photo>,
        spec: EditSpec,
        selection: &Selection,
    ) -> Result<EditSpec, String> {
        if !self.matches(photo, spec, selection) {
            return Err("검토 뒤 사진 또는 편집이 바뀌었습니다. 다시 비교하세요.".into());
        }
        let estimate = self.estimate.ok_or("적용할 색감 결과가 없습니다.")?;
        let mut next = spec;
        next.set_camera_look(Some(estimate.look));
        self.clear();
        Ok(next)
    }
    /// 취소·사진 변경은 결과와 기준을 지우고 늦은 응답을 무효화한다.
    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.target = None;
        self.pending = false;
        self.estimate = None;
        self.error = None;
    }
    /// 비모달 검토에서 계산 중 취소와 완료 후 명시적 적용·폐기를 제공한다.
    pub fn ui(&self, ctx: &egui::Context) -> Action {
        let mut action = Action::None;
        crate::workspace_keyboard::surface(ctx, "camera-review", self.target.is_some());
        if self.target.is_none() {
            return action;
        }
        crate::theme::dialog("카메라 색감 비교", crate::theme::DIALOG_M)
            .default_width(crate::theme::DIALOG_S)
            .collapsible(false)
            .show(ctx, |ui| {
                if self.pending {
                    ui.spinner();
                    ui.label("카메라 프리뷰와 비교 중 · 편집과 저장을 계속할 수 있습니다.");
                }
                if let Some(estimate) = self.estimate {
                    ui.label(format!(
                        "표본 RGB 평균 차이 {:.2} → {:.2}",
                        estimate.error_before, estimate.error_after
                    ));
                    ui.collapsing("밝기 구간별 진단", |ui| {
                        let report = estimate.diagnostics.report();
                        ui.label(&report);
                        if ui.button("진단 복사").clicked() {
                            ui.ctx().copy_text(report);
                        }
                    });
                    ui.weak("카메라 JPEG를 참고한 근사이며 색 정확도 판정이 아닙니다.");
                    if ui.button("이 색감 적용").clicked() {
                        action = Action::ApplyCamera;
                    }
                }
                if let Some(error) = &self.error {
                    ui.label(error);
                }
                let close = ui.button(if self.pending {
                    "비교 취소"
                } else {
                    "닫기 · 적용 안 함"
                });
                crate::workspace_keyboard::entry(&close, "camera-review");
                if close.clicked() {
                    action = Action::CancelCamera;
                }
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 검토 전후 정본/미저장 변경을 대조할 임시 사진을 만든다.
    fn fixture() -> (tempfile::TempDir, Photo, LookEstimate) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.raw");
        std::fs::write(&path, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite"))
            .unwrap()
            .register(&path, &Default::default())
            .unwrap();
        let look = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
            let value = ((i as f64 / 32.).sqrt() * 65535.).round() as u16;
            [value; 3]
        }))
        .unwrap();
        (
            dir,
            photo,
            LookEstimate {
                look,
                error_before: 20.,
                error_after: 3.,
                diagnostics: Default::default(),
            },
        )
    }
    /// 성공 수신은 명세를 변경하지 않으며 명시 적용만 곡선을 반환한다.
    #[test]
    fn result_requires_explicit_apply_and_rechecks_unsaved_edit() {
        let (_dir, photo, estimate) = fixture();
        let mut state = State::default();
        let generation = state.begin(photo.clone(), photo.spec, photo.selection.clone());
        state.receive(
            generation,
            Some(&photo),
            photo.spec,
            &photo.selection,
            Ok(estimate),
        );
        assert!(!state.pending);
        assert!(photo.spec.camera_look().is_none());
        let mut changed = photo.spec;
        changed.set_exposure_ev(1.);
        assert!(
            state
                .apply(Some(&photo), changed, &photo.selection)
                .is_err()
        );
        assert_eq!(
            state
                .apply(Some(&photo), photo.spec, &photo.selection)
                .unwrap()
                .camera_look(),
            Some(estimate.look)
        );
        assert!(state.target.is_none());
    }
    /// 이전 ID/revision/세대는 pending을 풀지 않고 취소 결과는 복원되지 않는다.
    #[test]
    fn stale_response_cancel_and_revision_change_are_isolated() {
        let (_dir, photo, estimate) = fixture();
        let mut state = State::default();
        let generation = state.begin(photo.clone(), photo.spec, photo.selection.clone());
        assert!(!state.accepts(generation, &photo.id, photo.revision + 1));
        state.receive(
            generation.wrapping_sub(1),
            Some(&photo),
            photo.spec,
            &photo.selection,
            Ok(estimate),
        );
        assert!(state.pending);
        let mut newer = photo.clone();
        newer.revision += 1;
        state.receive(
            generation,
            Some(&newer),
            photo.spec,
            &photo.selection,
            Ok(estimate),
        );
        assert!(!state.pending);
        assert!(state.estimate.is_none());
        assert!(state.error.is_some());
        state.clear();
        state.receive(
            generation,
            Some(&photo),
            photo.spec,
            &photo.selection,
            Ok(estimate),
        );
        assert!(state.target.is_none());
    }
    /// 계산 실패를 표시한 뒤 다시 시작하면 오류 없이 새 후보를 검토한다.
    #[test]
    fn failed_calculation_can_be_retried_without_edit_mutation() {
        let (_dir, photo, estimate) = fixture();
        let mut state = State::default();
        let generation = state.begin(photo.clone(), photo.spec, photo.selection.clone());
        state.receive(
            generation,
            Some(&photo),
            photo.spec,
            &photo.selection,
            Err("JPEG 없음".into()),
        );
        assert!(!state.pending);
        let generation = state.begin(photo.clone(), photo.spec, photo.selection.clone());
        assert!(state.error.is_none());
        state.receive(
            generation,
            Some(&photo),
            photo.spec,
            &photo.selection,
            Ok(estimate),
        );
        assert!(state.estimate.is_some());
    }
}
