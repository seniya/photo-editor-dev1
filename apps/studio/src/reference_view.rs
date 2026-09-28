//! 참조 보기(Lightroom Reference View, Shift+R, roadmap_131 D7).
//!
//! 현상 화면 왼쪽 절반에 다른 사진(참조)을 고정해 두고 오른쪽의 현재 사진을 그에 맞춰 보정한다.
//! 참조는 읽기 전용이며 작업 스레드의 큰 미리 보기(저장된 보정 결과 또는 카메라 미리 보기)를 쓴다.
//! 필름스트립 사진의 오른쪽 클릭 메뉴로 참조를 바꾼다. 참조를 고르지 않았으면 직전에 연 사진을 쓴다.
use crate::library::{ImageRequest, Worker};
use photo_catalog::Photo;

/// 받은 참조 그림.
struct Image {
    texture: egui::TextureHandle,
    camera: bool,
    /// 텍스처 상주 예약. 교체·닫기에서 함께 반납한다.
    _lease: crate::resident_budget::Lease<'static>,
}

/// 왼쪽 그림이 무엇인가.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// 다른 사진(Shift+R).
    #[default]
    Reference,
    /// 같은 사진의 보정 전, 왼쪽 절반 패널(Y).
    Before,
    /// 같은 사진의 보정 전, 사진 왼쪽 절반에 겹침(Shift+Y).
    Split,
}

/// 참조 보기 상태.
#[derive(Default)]
pub struct State {
    /// 참조 보기를 켰는지.
    pub active: bool,
    /// 왼쪽 그림의 종류.
    pub mode: Mode,
    /// 참조 보기(Shift+R)가 기억한 다른 사진. 보정 전 보기가 참조를 지우지 않게 따로 둔다.
    remembered: Option<Photo>,
    /// 참조 사진.
    pub photo: Option<Photo>,
    generation: u64,
    image: Option<Result<Image, String>>,
}

impl State {
    /// 참조 사진을 정하고 미리 보기를 요청한다. 같은 버전이면 다시 요청하지 않는다.
    pub fn set(&mut self, photo: Photo, worker: Option<&Worker>) {
        if self.mode != Mode::Reference {
            self.mode = Mode::Reference;
            self.image = None;
        }
        self.remembered = Some(photo.clone());
        self.request(photo, worker, false);
    }

    /// 같은 사진의 보정 전 그림(`before`는 보정 전 명세를 담은 사진)을 요청한다. 명세가 같으면 다시 요청하지 않는다.
    pub fn set_before(&mut self, before: Photo, mode: Mode, worker: Option<&Worker>) {
        if self.mode != mode {
            self.mode = mode;
        }
        self.active = true;
        self.request(before, worker, true);
    }

    /// 보정 전 보기 중이며 요청한 사진·명세가 `before`와 다른가(다른 사진으로 옮기거나 자르기를 바꿨을 때).
    pub fn before_stale(&self, before: &Photo) -> bool {
        self.active
            && self.mode != Mode::Reference
            && self
                .photo
                .as_ref()
                .is_some_and(|p| p.id != before.id || p.spec != before.spec)
    }

    /// 미리 보기를 요청한다. 같은 사진·버전·명세면 받은 그림을 그대로 쓴다.
    fn request(&mut self, photo: Photo, worker: Option<&Worker>, render: bool) {
        if self.photo.as_ref().is_some_and(|p| {
            p.id == photo.id && p.revision == photo.revision && p.spec == photo.spec
        }) && self.image.is_some()
        {
            self.photo = Some(photo);
            return;
        }
        self.image = None;
        match worker.map(|w| w.preview_with(photo.clone(), render)) {
            Some(Ok(generation)) => self.generation = generation,
            Some(Err(error)) => self.image = Some(Err(error)),
            None => self.image = Some(Err("카탈로그가 준비되지 않았습니다.".into())),
        }
        self.photo = Some(photo);
    }

    /// 켜고 끈다. 켤 때 참조가 없으면 `fallback`을 쓴다. 켜진 결과를 돌려준다.
    pub fn toggle(&mut self, fallback: Option<Photo>, worker: Option<&Worker>) -> bool {
        if self.active {
            self.close(worker);
            return false;
        }
        match self.remembered.clone().or(fallback) {
            Some(photo) => {
                self.set(photo, worker);
                self.active = true;
                true
            }
            None => false,
        }
    }

    /// 참조 보기를 닫는다. 참조 사진은 기억해 다음에 다시 켤 때 쓴다.
    pub fn close(&mut self, worker: Option<&Worker>) {
        if self.active
            && self.image.is_none()
            && let Some(worker) = worker
        {
            worker.cancel_preview();
        }
        self.active = false;
        self.image = None;
    }

    /// 작업 스레드의 미리 보기 결과가 이 참조 것이면 받는다. 아니면 결과를 그대로 돌려준다.
    pub fn result(
        &mut self,
        ctx: &egui::Context,
        request: &ImageRequest,
        result: Result<photo_catalog::cache::Image, String>,
    ) -> Option<Result<photo_catalog::cache::Image, String>> {
        let mine = self.active
            && request.generation == self.generation
            && self
                .photo
                .as_ref()
                .is_some_and(|p| p.id == request.photo.id);
        if !mine {
            return Some(result);
        }
        // 이전 텍스처를 먼저 놓아 교체 중 두 장이 동시에 예약되지 않게 한다.
        self.image = None;
        self.image = Some(result.and_then(|image| {
            let lease = crate::grid::texture_lease(image.width, image.height)?;
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            );
            Ok(Image {
                texture: ctx.load_texture("reference-view", pixels, egui::TextureOptions::LINEAR),
                camera: image.camera,
                _lease: lease,
            })
        }));
        None
    }

    /// 분할 보기(Shift+Y): 보정 전 그림의 왼쪽 절반을 사진 사각형 `rect` 왼쪽에 겹쳐 그리고 가운데 선을 긋는다.
    pub fn split_overlay(state: &State, ctx: &egui::Context, rect: egui::Rect) {
        if !state.active || state.mode != Mode::Split {
            return;
        }
        let mut painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("before-split"),
        ));
        // 확대해 사진이 캔버스보다 커도 패널 위에 그리지 않는다.
        if let Some(canvas) = crate::view::canvas(ctx) {
            painter.set_clip_rect(canvas);
        }
        let half = egui::Rect::from_min_max(rect.min, egui::pos2(rect.center().x, rect.max.y));
        if let Some(Ok(image)) = &state.image {
            painter.image(
                image.texture.id(),
                half,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.5, 1.0)),
                egui::Color32::WHITE,
            );
        }
        painter.line_segment(
            [
                egui::pos2(rect.center().x, rect.top()),
                egui::pos2(rect.center().x, rect.bottom()),
            ],
            egui::Stroke::new(1.5_f32, egui::Color32::from_white_alpha(200)),
        );
        painter.text(
            egui::pos2(half.left() + 8.0, half.top() + 8.0),
            egui::Align2::LEFT_TOP,
            "보정 전",
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        );
        painter.text(
            egui::pos2(rect.center().x + 8.0, half.top() + 8.0),
            egui::Align2::LEFT_TOP,
            "보정 후",
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        );
    }

    /// 현상 화면 왼쪽 절반에 참조를 그린다. 닫기를 누르면 참을 돌려준다.
    pub fn ui(&self, ctx: &egui::Context) -> bool {
        if !self.active || self.mode == Mode::Split {
            return false;
        }
        let mut close = false;
        let width = (ctx.available_rect().width() * 0.5).max(160.0);
        egui::SidePanel::left("reference-view")
            .exact_width(width)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::CANVAS)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(if self.mode == Mode::Before {
                        "보정 전 · Y"
                    } else {
                        "참조"
                    });
                    if let Some(photo) =
                        self.photo.as_ref().filter(|_| self.mode == Mode::Reference)
                    {
                        ui.add(egui::Label::new(crate::grid::display_name(photo)).truncate());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui
                            .button("닫기")
                            .on_hover_text("참조 보기 끄기 · Shift+R")
                            .clicked();
                    });
                });
                match &self.image {
                    None => {
                        ui.spinner();
                        ui.weak("참조 미리 보기 준비 중…");
                    }
                    Some(Err(error)) => {
                        ui.label(error);
                    }
                    Some(Ok(image)) => {
                        if image.camera && self.mode == Mode::Reference {
                            ui.weak("카메라 미리 보기(보정 전)");
                        }
                        ui.centered_and_justified(|ui| {
                            ui.add(
                                egui::Image::from_texture(&image.texture)
                                    .max_size(ui.available_size())
                                    .shrink_to_fit(),
                            );
                        });
                    }
                }
            });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 가짜 RAW 한 장을 등록한 카탈로그 사진.
    fn photo() -> (tempfile::TempDir, Photo) {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("참조.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photo = catalog
            .register(&raw, &photo_catalog::PhotoMetadata::default())
            .unwrap();
        (dir, photo)
    }

    /// 켤 때 참조가 없으면 대체 사진을 쓰고, 끈 뒤 다시 켜면 같은 참조를 기억한다.
    #[test]
    fn toggle_uses_fallback_and_remembers_reference() {
        let (_dir, photo) = photo();
        let mut state = State::default();
        assert!(!state.toggle(None, None), "참조 후보가 없으면 켜지 않는다");
        assert!(state.toggle(Some(photo.clone()), None));
        assert!(state.active);
        assert!(!state.toggle(None, None));
        assert!(!state.active);
        assert!(state.toggle(None, None), "기억한 참조로 다시 켠다");
        assert_eq!(state.photo.as_ref().map(|p| &p.id), Some(&photo.id));
    }

    /// 다른 요청의 미리 보기 결과는 가로채지 않고, 켜진 참조는 왼쪽 패널에 이름과 닫기를 그린다.
    #[test]
    fn foreign_results_pass_through_and_panel_draws() {
        let (_dir, photo) = photo();
        let mut state = State::default();
        state.toggle(Some(photo.clone()), None);
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let request = ImageRequest {
            photo: photo.clone(),
            generation: state.generation + 1,
            deliver: true,
            render: false,
        };
        let image = photo_catalog::cache::Image {
            width: 2,
            height: 2,
            rgba: vec![128; 16],
            camera: false,
        };
        assert!(state.result(&ctx, &request, Ok(image.clone())).is_some());
        let mine = ImageRequest {
            generation: state.generation,
            ..request
        };
        assert!(state.result(&ctx, &mine, Ok(image)).is_none());
        assert!(matches!(state.image, Some(Ok(_))));
        let out = ctx.run(Default::default(), |ctx| {
            state.ui(ctx);
        });
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "참조"));
        assert!(texts.iter().any(|t| t == "참조.ARW"));
        assert!(texts.iter().any(|t| t == "닫기"));
    }

    /// 보정 전 보기(Y)는 참조 사진을 지우지 않고, 사진이 바뀌면 다시 요청해야 한다고 알린다.
    /// 분할(Shift+Y)은 왼쪽 패널을 그리지 않는다.
    #[test]
    fn before_modes_keep_reference_and_detect_stale() {
        let (_dir, photo) = photo();
        let mut state = State::default();
        state.set(photo.clone(), None);
        let mut before = photo.clone();
        before.spec.set_exposure_ev(0.0);
        state.set_before(before.clone(), Mode::Before, None);
        assert_eq!(state.mode, Mode::Before);
        assert!(!state.before_stale(&before));
        let mut moved = before.clone();
        let mut a = moved.spec.adjustments();
        a[2] = 0.1;
        moved.spec.set_adjustments(a);
        assert!(state.before_stale(&moved), "자르기가 바뀌면 다시 요청");
        state.set_before(before.clone(), Mode::Split, None);
        let ctx = egui::Context::default();
        let mut shown = true;
        let _ = ctx.run(Default::default(), |ctx| shown = state.ui(ctx));
        assert!(!shown);
        state.close(None);
        assert!(state.toggle(None, None), "참조 사진은 기억한다");
        assert_eq!(state.mode, Mode::Reference);
    }
}
