//! 두 사진의 제한 프리뷰 비교. RAW 세션을 소유하지 않고 기존 작업자에 직렬 요청한다.
use crate::{
    Action,
    library::{ImageRequest, Worker},
    resident_budget::{Budget, Kind, Lease},
};
use photo_catalog::{Photo, cache::Image};

struct Slot {
    photo: Photo,
    generation: Option<u64>,
    image: Option<Result<(egui::TextureHandle, bool), String>>,
    // 텍스처를 먼저 놓은 뒤 예약을 반납한다.
    lease: Option<Lease<'static>>,
}
impl Slot {
    /// 새 슬롯은 요청 전 상태이며 실패도 명시적인 종료 상태로 보관한다.
    fn new(photo: Photo) -> Self {
        Self {
            photo,
            generation: None,
            image: None,
            lease: None,
        }
    }

    /// ID·편집 버전·세대가 모두 맞는 결과만 제한 예산 안에서 올린다.
    fn accept(
        &mut self,
        ctx: &egui::Context,
        request: &ImageRequest,
        result: Result<Image, String>,
        budget: &'static Budget,
    ) {
        if self.photo.id != request.photo.id
            || self.photo.revision != request.photo.revision
            || self.generation != Some(request.generation)
        {
            return;
        }
        self.image = None;
        self.lease = None;
        self.image = Some(result.and_then(|image| {
            let bytes = u64::from(image.width) * u64::from(image.height) * 4;
            // 기존 큰 프리뷰 1600px 경로보다 여유 있는 상한. 잘못된 캐시도 업로드하지 않는다.
            if image.width == 0
                || image.height == 0
                || image.width > 2048
                || image.height > 2048
                || bytes != image.rgba.len() as u64
            {
                return Err("비교 프리뷰 크기/내용이 제한을 벗어났습니다.".into());
            }
            let lease = budget.reserve_kind(Kind::UiTexture, bytes)?;
            let texture = ctx.load_texture(
                "photo-compare",
                egui::ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.rgba,
                ),
                egui::TextureOptions::LINEAR,
            );
            self.lease = Some(lease);
            Ok((texture, image.camera))
        }));
    }
}

pub struct Compare {
    slots: [Slot; 2],
    zoom: f32,
    pan: egui::Vec2,
}
impl Compare {
    /// 기준/후보 두 장만 소유하며 호출자는 서로 다른 ID를 제공한다.
    pub fn new(base: Photo, candidate: Photo) -> Self {
        Self {
            slots: [Slot::new(base), Slot::new(candidate)],
            zoom: 1.,
            pan: egui::Vec2::ZERO,
        }
    }

    /// 실제 Vulkan 화면 fixture도 제품과 같은 결과 검증·텍스처 예산 경로를 사용한다.
    #[cfg(all(test, feature = "libraw"))]
    pub fn captured(
        ctx: &egui::Context,
        base: Photo,
        candidate: Photo,
        images: [Image; 2],
    ) -> Self {
        let mut compare = Self::new(base, candidate);
        for (slot, image) in compare.slots.iter_mut().zip(images) {
            slot.generation = Some(1);
            let request = ImageRequest {
                photo: slot.photo.clone(),
                generation: 1,
                deliver: true,
                render: false,
            };
            slot.accept(ctx, &request, Ok(image), crate::resident_budget::global());
        }
        compare
    }

    /// 공유 프리뷰 세대가 앞 요청을 취소하지 않도록 한 번에 한 슬롯만 요청한다.
    pub fn pump(&mut self, worker: &Worker) {
        if self
            .slots
            .iter()
            .any(|s| s.generation.is_some() && s.image.is_none())
        {
            return;
        }
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.generation.is_none() && s.image.is_none())
        {
            match worker.preview(slot.photo.clone()) {
                Ok(generation) => slot.generation = Some(generation),
                Err(error) => slot.image = Some(Err(error)),
            }
        }
    }

    /// 늦은 결과는 슬롯 단위로 검증하며 다른 쪽의 성공·실패를 덮지 않는다.
    pub fn result(
        &mut self,
        ctx: &egui::Context,
        request: &ImageRequest,
        result: Result<Image, String>,
    ) {
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.photo.id == request.photo.id)
        {
            slot.accept(ctx, request, result, crate::resident_budget::global());
        }
    }

    /// 후보 교체 전에 대기 세대를 취소하고 기준은 유지한다. 미완료 기준만 다시 요청한다.
    fn candidate(&mut self, photo: Photo, worker: &Worker) {
        worker.cancel_preview();
        if self.slots[0].image.is_none() {
            self.slots[0].generation = None;
        }
        self.slots[1] = Slot::new(photo);
    }

    /// 저장된 선별값만 바뀌면 표시를 유지하고 보정/원본 변경은 비교를 무효화한다.
    pub fn saved(&mut self, photo: &Photo) -> bool {
        for slot in &mut self.slots {
            if slot.photo.id == photo.id {
                if slot.photo.spec != photo.spec || slot.photo.path != photo.path {
                    return false;
                }
                slot.photo = photo.clone();
                if slot.image.is_none() {
                    slot.generation = None;
                }
            }
        }
        true
    }

    /// 페이지/원본 변경 시 현재 비교 사진이 포함되는지 검사한다.
    pub fn contains(&self, id: &photo_catalog::PhotoId) -> bool {
        self.slots.iter().any(|s| &s.photo.id == id)
    }

    /// 같은 페이지의 선별 저장 후 재조회는 유지하고 사라진 사진이나 보정 변경은 닫는다.
    pub fn reconcile(&mut self, photos: &[Photo]) -> bool {
        let ids = self
            .slots
            .iter()
            .map(|s| s.photo.id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            let Some(photo) = photos.iter().find(|p| p.id == id) else {
                return false;
            };
            if !self.saved(photo) {
                return false;
            }
        }
        true
    }

    /// 진단은 두 슬롯의 논리 텍스처 바이트를 포함한다.
    pub fn bytes(&self) -> u64 {
        self.slots
            .iter()
            .filter_map(|s| s.image.as_ref()?.as_ref().ok())
            .map(|(t, _)| t.size()[0] as u64 * t.size()[1] as u64 * 4)
            .sum()
    }

    /// 기준 사진(Select)과 후보(Candidate). 호출자의 키 처리와 테스트가 읽는다.
    pub fn ids(&self) -> [photo_catalog::PhotoId; 2] {
        [
            self.slots[0].photo.id.clone(),
            self.slots[1].photo.id.clone(),
        ]
    }

    /// 후보를 목록에서 `delta`만큼 옮긴다(기준 사진은 건너뛴다). Lightroom Compare의 ←/→다.
    pub fn step_candidate(&mut self, photos: &[Photo], delta: i32, worker: &Worker) {
        let base = self.slots[0].photo.id.clone();
        let others: Vec<_> = photos.iter().filter(|p| p.id != base).collect();
        let Some(index) = others.iter().position(|p| p.id == self.slots[1].photo.id) else {
            return;
        };
        let next = index as i64 + i64::from(delta);
        if (0..others.len() as i64).contains(&next) {
            self.candidate(others[next as usize].clone(), worker);
        }
    }

    /// 후보를 새 기준으로 올리고 그다음 사진을 후보로 둔다. Lightroom Compare의 ↑다.
    pub fn promote(&mut self, photos: &[Photo], worker: &Worker) {
        worker.cancel_preview();
        let placeholder = Slot::new(self.slots[1].photo.clone());
        let promoted = std::mem::replace(&mut self.slots[1], placeholder);
        let old_base = self.slots[0].photo.id.clone();
        self.slots[0] = promoted;
        if self.slots[0].image.is_none() {
            self.slots[0].generation = None;
        }
        let base = self.slots[0].photo.id.clone();
        let position = photos.iter().position(|p| p.id == base).unwrap_or(0);
        let next = photos
            .iter()
            .skip(position + 1)
            .chain(photos.iter().take(position))
            .find(|p| p.id != base && p.id != old_base)
            .or_else(|| photos.iter().find(|p| p.id == old_base))
            .cloned();
        if let Some(next) = next {
            self.slots[1] = Slot::new(next);
        }
    }

    /// 라이브러리 가운데 영역에 두 사진을 그린다(모달 아님). 확대/팬은 두 사진이 공유한다.
    ///
    /// 반환: (닫기, 동작). 선택 키(P/X/U 등)는 후보에 적용한다.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        photos: &[Photo],
        worker: Option<&Worker>,
        busy: bool,
    ) -> (bool, Action) {
        let mut close = false;
        let mut action = Action::None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("격자")
                .on_hover_text("격자로 돌아가기 · G · Esc")
                .clicked()
            {
                close = true;
            }
            ui.strong("비교");
            ui.weak("← → 후보 바꾸기 · ↑ 후보를 기준으로 · P/X/U 후보 판정");
            if ui.button("맞춤").clicked() {
                self.zoom = 1.;
                self.pan = egui::Vec2::ZERO;
            }
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=4.0).text("확대"));
            ui.weak("양쪽 확대·드래그 연동 · 저장된 프리뷰");
        });
        let height = (ui.available_height() - 60.).max(120.);
        ui.columns(2, |columns| {
            for (index, ui) in columns.iter_mut().enumerate() {
                let slot = &self.slots[index];
                ui.horizontal(|ui| {
                    ui.label(if index == 0 { "기준" } else { "후보" });
                    ui.add(
                        egui::Label::new(
                            slot.photo
                                .path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(slot.photo.path.display().to_string());
                });
                let before = &slot.photo.selection;
                ui.add_enabled_ui(!busy, |ui| {
                    if let Some(click) = crate::badges::row(ui, before, true, !busy) {
                        let mut selection = before.clone();
                        if crate::badges::apply(&mut selection, click) {
                            action = Action::Select(Box::new(crate::grid::library_save(
                                &slot.photo,
                                selection,
                            )));
                        }
                    }
                });
                let (area, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), height),
                    egui::Sense::drag(),
                );
                if response.dragged() {
                    self.pan += response.drag_delta() / area.size();
                    self.pan = self.pan.clamp(egui::vec2(-1., -1.), egui::vec2(1., 1.));
                }
                let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(area));
                clipped.set_clip_rect(area);
                match &slot.image {
                    None => {
                        clipped.label("프리뷰 준비 중…");
                    }
                    Some(Err(error)) => {
                        clipped.colored_label(crate::theme::ERROR, error);
                    }
                    Some(Ok((texture, camera))) => {
                        let size = texture.size_vec2();
                        let fit = (area.width() / size.x).min(area.height() / size.y);
                        let rect = egui::Rect::from_center_size(
                            area.center() + self.pan * area.size(),
                            size * fit * self.zoom,
                        );
                        egui::Image::from_texture(texture).paint_at(&clipped, rect);
                        crate::badges::dim_rejected(&clipped, area, &slot.photo.selection);
                        let text = format!(
                            "{} · {}×{}",
                            if *camera {
                                "카메라 프리뷰"
                            } else {
                                "저장된 보정"
                            },
                            size.x as u32,
                            size.y as u32
                        );
                        clipped.painter().text(
                            area.min + egui::vec2(4., 4.),
                            egui::Align2::LEFT_TOP,
                            text,
                            egui::FontId::proportional(12.),
                            crate::theme::TEXT,
                        );
                    }
                }
            }
        });
        // 키: ←/→ 후보, ↑ 승격, Esc/G 닫기, 선택 키는 후보에 적용한다.
        let keys = |key| crate::workspace_keyboard::pressed(ui.ctx(), key, egui::Modifiers::NONE);
        if !ui.ctx().wants_keyboard_input() && !busy {
            if keys(egui::Key::Escape) {
                close = true;
            }
            if let Some(worker) = worker {
                if keys(egui::Key::ArrowRight) {
                    self.step_candidate(photos, 1, worker);
                } else if keys(egui::Key::ArrowLeft) {
                    self.step_candidate(photos, -1, worker);
                } else if keys(egui::Key::ArrowUp) {
                    self.promote(photos, worker);
                }
            }
            if matches!(action, Action::None)
                && let Some(cull) = crate::lr_keys::cull(ui.ctx())
            {
                let mut selection = self.slots[1].photo.selection.clone();
                if crate::lr_keys::apply_cull(&mut selection, cull) {
                    action = Action::Select(Box::new(crate::grid::library_save(
                        &self.slots[1].photo,
                        selection,
                    )));
                }
                if cull.advance
                    && let Some(worker) = worker
                {
                    self.step_candidate(photos, 1, worker);
                }
            }
        }
        (close, action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{
        Catalog, PhotoMetadata,
        cache::{Cache, Key as CacheKey},
    };
    use std::{sync::Arc, time::Duration};

    /// 디코더 없는 두 사진과 실제 프리뷰 캐시를 구성한다.
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Vec<Photo>) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut photos = Vec::new();
        let mut cache =
            Cache::open_preview(&dir.path().join("catalog.sqlite.preview-cache.sqlite")).unwrap();
        for i in 0..3 {
            let path = dir.path().join(format!("{i}.RAW"));
            std::fs::write(&path, b"fixture").unwrap();
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            cache
                .put(
                    &CacheKey::for_preview(&photo).unwrap(),
                    &Image {
                        width: 1600,
                        height: 900,
                        rgba: vec![123; 1600 * 900 * 4],
                        camera: i == 0,
                    },
                )
                .unwrap();
            photos.push(photo);
        }
        (dir, db, photos)
    }

    /// ←/→는 기준을 건너뛰며 후보를 옮기고, ↑는 후보를 기준으로 올린 뒤 다음 사진을 후보로 둔다.
    #[test]
    fn candidate_steps_and_promotion_follow_lightroom_compare() {
        let (_dir, db, photos) = fixture();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        let mut compare = Compare::new(photos[0].clone(), photos[1].clone());
        compare.step_candidate(&photos, 1, &worker);
        assert_eq!(compare.ids(), [photos[0].id.clone(), photos[2].id.clone()]);
        compare.step_candidate(&photos, 1, &worker);
        assert_eq!(compare.ids()[1], photos[2].id, "끝에서는 머문다");
        compare.step_candidate(&photos, -1, &worker);
        assert_eq!(compare.ids()[1], photos[1].id);
        compare.promote(&photos, &worker);
        assert_eq!(compare.ids()[0], photos[1].id, "후보가 기준이 된다");
        assert_eq!(compare.ids()[1], photos[2].id, "그다음 사진이 후보가 된다");
    }

    /// 실제 작업자는 직렬로 두 캐시를 전달하고 후보 변경/닫기가 기존 요청을 격리한다.
    #[test]
    fn worker_serial_pair_candidate_and_edit_invariance() {
        let (_dir, db, photos) = fixture();
        let ctx = egui::Context::default();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            crate::library::Event::Page { .. }
        ));
        let mut compare = Compare::new(photos[0].clone(), photos[1].clone());
        for photo in photos.iter().take(2) {
            compare.pump(&worker);
            compare.pump(&worker);
            assert_eq!(
                compare
                    .slots
                    .iter()
                    .filter(|s| s.generation.is_some() && s.image.is_none())
                    .count(),
                1
            );
            match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
                crate::library::Event::Preview { request, result } => {
                    assert_eq!(request.photo.id, photo.id);
                    compare.result(&ctx, &request, result);
                }
                _ => panic!("프리뷰 응답"),
            }
        }
        assert_eq!(compare.bytes(), 2 * 1600 * 900 * 4);
        compare.candidate(photos[2].clone(), &worker);
        assert_eq!(compare.bytes(), 1600 * 900 * 4);
        compare.pump(&worker);
        match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            crate::library::Event::Preview { request, result } => {
                compare.result(&ctx, &request, result)
            }
            _ => panic!("후보 응답"),
        }
        assert_eq!(compare.bytes(), 2 * 1600 * 900 * 4);
        let catalog = Catalog::open(&db).unwrap();
        for photo in &photos {
            assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
        }
        drop(compare);
        worker.cancel_preview();
        worker
            .request(crate::library::Command::Shutdown(None))
            .unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            crate::library::Event::Stopped
        ));
    }

    /// 늦은/잘못된 버전·한쪽 실패·예산 부족은 다른 사진을 유지하고 해제 때 전액 회수한다.
    #[test]
    fn stale_failure_budget_and_release_are_isolated() {
        let (_dir, _db, photos) = fixture();
        let ctx = egui::Context::default();
        let budget: &'static Budget = Box::leak(Box::new(Budget::new(8)));
        let mut compare = Compare::new(photos[0].clone(), photos[1].clone());
        let mut request = ImageRequest {
            photo: photos[0].clone(),
            generation: 3,
            deliver: true,
            render: false,
        };
        compare.slots[0].generation = Some(4);
        compare.slots[0].accept(&ctx, &request, Err("stale".into()), budget);
        assert!(compare.slots[0].image.is_none());
        request.generation = 4;
        request.photo.revision += 1;
        compare.slots[0].accept(&ctx, &request, Err("revision".into()), budget);
        assert!(compare.slots[0].image.is_none());
        request.photo = photos[0].clone();
        compare.slots[0].accept(
            &ctx,
            &request,
            Ok(Image {
                width: 2,
                height: 1,
                rgba: vec![1; 8],
                camera: true,
            }),
            budget,
        );
        assert_eq!(budget.used(), 8);
        let request = ImageRequest {
            photo: photos[1].clone(),
            generation: 5,
            deliver: true,
            render: false,
        };
        compare.slots[1].generation = Some(5);
        compare.slots[1].accept(
            &ctx,
            &request,
            Ok(Image {
                width: 2,
                height: 1,
                rgba: vec![2; 8],
                camera: false,
            }),
            budget,
        );
        assert!(matches!(compare.slots[1].image, Some(Err(_))));
        assert_eq!(compare.bytes(), 8);
        let mut updated = photos[0].clone();
        updated.revision += 1;
        updated.selection.flag = 1;
        assert!(compare.saved(&updated));
        assert_eq!(compare.bytes(), 8);
        updated.spec.set_exposure_ev(1.);
        assert!(!compare.saved(&updated));
        drop(compare);
        assert_eq!(budget.used(), 0);
    }

    /// 최소 창과 세 배율에서 닫기/선별/팬이 보이며 Esc는 비교만 닫는다.
    #[test]
    fn minimum_window_view_and_escape() {
        let (_dir, _db, photos) = fixture();
        for ppp in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let mut compare = Compare::new(photos[0].clone(), photos[1].clone());
            for frame in 0..6 {
                let mut closed = false;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        events: if frame == 5 {
                            vec![egui::Event::Key {
                                key: egui::Key::Escape,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    |ctx| {
                        crate::theme::install(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            closed = compare.ui(ui, &photos, None, false).0;
                        });
                    },
                );
                if frame == 4 {
                    assert!(out.shapes.iter().any(|s| text_visible(
                        &s.shape,
                        "격자",
                        ctx.content_rect()
                    )));
                }
                if frame == 5 {
                    assert!(closed);
                }
            }
        }
    }

    /// 버튼 텍스트가 실제 창 안에 완전히 들어오는지 확인한다.
    fn text_visible(shape: &egui::Shape, label: &str, bounds: egui::Rect) -> bool {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                let r = t.galley.rect.translate(t.pos.to_vec2());
                bounds.contains_rect(r)
            }
            egui::Shape::Vec(v) => v.iter().any(|s| text_visible(s, label, bounds)),
            _ => false,
        }
    }
}
