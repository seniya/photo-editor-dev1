//! 현상 자원 관리 — 프레임 하나에 대한 GPU 상태를 들고 있는다.
//!
//! UI 코드와 분리한 이유는 **자원의 수명이 UI 프레임과 다르기** 때문이다. 슬라이더를
//! 움직이면 매 프레임 다시 그리지만 센서 업로드와 출력 버퍼는 사진을 바꿀 때만
//! 다시 만든다. 섞어 두면 슬라이더를 움직일 때마다 87MB를 다시 올리게 된다 —
//! Phase 0에서 실제로 겪은 문제이며 그것이 4~13배 느렸던 원인이다.

#[cfg(all(test, feature = "libraw"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use photo_core::edit::EditSpec;
use photo_core::orientation::Orientation;
use photo_core::raw_frame::RawFrame;
use photo_gpu::tiling::{PREVIEW_BUDGET_MS, RenderCost, scale_for_display};
use photo_gpu::{DevelopParams, DevelopPipeline, DevelopTargets, GpuContext, TilePlan};

/// 열려 있는 사진 하나.
pub struct OpenPhoto {
    /// 현재 표시 명세에 대응하는 512px 이하 표본 히스토그램.
    pub histogram: Option<(EditSpec, photo_core::histogram::Histogram)>,
    pub path: PathBuf,
    pub frame: Arc<RawFrame>,
    /// 표시용 계획과 상주 자원. 창 크기가 크게 바뀌면 다시 만든다.
    pub plan: TilePlan,
    pub targets: DevelopTargets,
    /// 이 자원을 만들 때 쓴 목표 폭. 창이 이만큼 달라지면 재생성한다.
    pub built_for_width: u32,
    /// 표시 단계에서 적용할 방향.
    pub orientation: Orientation,
    /// 마지막 현상 소요 시간 (ms).
    pub last_render_ms: f64,
}

impl OpenPhoto {
    /// 표시용 자원을 만든다.
    ///
    /// 배율은 [`scale_for_display`]가 고른다 — 홀수 배율을 피하고(베이어에서 화소당
    /// 약 3배 비싸다) 예산 안에서 목표를 덮는 가장 싼 배율을 쓴다.
    pub fn build(
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        path: PathBuf,
        frame: Arc<RawFrame>,
        target_width: u32,
    ) -> Result<Self, String> {
        let area = frame.metadata.active_area;
        let cost = RenderCost::of(&frame.metadata);
        let scale = if target_width >= area.width {
            1
        } else {
            scale_for_display(
                area.width,
                area.height,
                target_width,
                cost,
                PREVIEW_BUDGET_MS,
            )
        };

        if scale == 1
            && frame.data().len() as u64 * 4 + area.width as u64 * area.height as u64 * 8
                > 512 * 1024 * 1024
        {
            return Err(
                "100% 표시의 GPU 자원 예산(512MiB)을 넘습니다. 화면 맞춤을 사용하세요.".into(),
            );
        }
        let params = DevelopParams {
            scale,
            ..DevelopParams::default()
        };
        let plan = TilePlan::build(ctx, &frame, params).map_err(|e| format!("타일 계획: {e}"))?;

        let mut uploads = Vec::with_capacity(plan.tiles().len());
        for tile in plan.render_tiles() {
            uploads.push(
                pipeline
                    .upload(ctx, &frame, tile, plan.scale())
                    .map_err(|e| format!("센서 업로드: {e}"))?,
            );
        }
        let targets = pipeline
            .create_targets(ctx, &frame.metadata, &plan.render_tiles(), &uploads)
            .map_err(|e| format!("렌더 대상: {e}"))?;

        Ok(Self {
            histogram: None,
            path,
            orientation: frame.metadata.orientation,
            frame,
            plan,
            targets,
            built_for_width: target_width,
            last_render_ms: 0.0,
        })
    }

    /// 편집 명세를 파이프라인 파라미터로 옮긴다.
    pub fn params(&self, spec: &EditSpec) -> DevelopParams {
        DevelopParams::from_edit(spec, self.plan.scale())
    }

    /// 현상한다. 결과는 GPU에 남고 읽어오지 않는다.
    pub fn render(
        &mut self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        spec: &EditSpec,
    ) -> Result<(), String> {
        let start = std::time::Instant::now();
        pipeline
            .render_frame(ctx, &self.frame.metadata, self.params(spec), &self.targets)
            .map_err(|e| format!("현상: {e}"))?;
        self.last_render_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(())
    }
}

/// 전체 해상도로 현상해 PNG로 저장한다.
///
/// 표시용 자원과 **따로** 만든다. 표시용은 축소 배율이라 그대로 저장하면 작은 그림이
/// 나온다. 내보내기는 사용자가 대기를 감수하는 작업이므로 시간을 들여도 된다.
#[cfg(all(test, feature = "libraw"))]
pub fn export_png(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    photo: &OpenPhoto,
    spec: &EditSpec,
    dest: &Path,
) -> Result<(u32, u32), String> {
    let pixels = render_export(
        ctx,
        pipeline,
        &photo.frame,
        spec,
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    super::export::write(
        dest,
        pixels,
        &super::export::Options {
            format: super::export::Format::Png,
            ..Default::default()
        },
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// 원본 해상도는 한 타일씩 처리해 GPU 피크를 줄이며 취소 사이에 파일을 공개하지 않는다.
fn render_export(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<super::library::Pixels, String> {
    use std::sync::atomic::Ordering;
    let params = DevelopParams::from_edit(spec, 1);
    let plan = TilePlan::build(ctx, frame, params).map_err(|e| e.to_string())?;
    let (w, h) = (plan.out_width(), plan.out_height());
    // 작업 버퍼에 1GiB 미만을 배정하고 UI·디코더의 상주량을 위한 여유를 남긴다.
    let estimate = frame.data().len() as u64 * 2 + w as u64 * h as u64 * 12;
    if estimate > 768 * 1024 * 1024 {
        return Err("원본 해상도 출력의 작업 메모리 예산(768MiB)을 넘습니다.".into());
    }
    let mut rgba = vec![0; w as usize * h as usize * 4];
    for (tile, render_tile) in plan.tiles().iter().zip(plan.render_tiles()) {
        if cancel.load(Ordering::Relaxed) {
            return Err("출력 취소됨".into());
        }
        let data = pipeline
            .render_tile(ctx, frame, params, render_tile)
            .map_err(|e| e.to_string())?;
        photo_gpu::tiling::blit(
            &mut rgba,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            &data,
        );
    }
    let (rgba, w, h) = frame.metadata.orientation.apply_rgba8(rgba, w, h);
    let (rgba, width, height) = photo_core::geometry::Geometry::new(w, h, spec)
        .apply(rgba, w, h)
        .ok_or("출력 구도 오류")?;
    Ok(super::library::Pixels {
        width,
        height,
        rgba,
    })
}

/// UI 디바이스의 readback/poll과 경쟁하지 않는 작업 스레드 전용 현상 디바이스다.
#[derive(Default)]
pub struct ThumbnailRenderer {
    gpu: Option<(GpuContext, DevelopPipeline)>,
}
impl ThumbnailRenderer {
    /// 작업 스레드 디바이스에서 출력하며 UI의 map/poll과 분리한다.
    pub fn export(
        &mut self,
        frame: &RawFrame,
        spec: &EditSpec,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<super::library::Pixels, String> {
        if self.gpu.is_none() {
            let ctx = GpuContext::new().map_err(|e| e.to_string())?;
            let pipeline = DevelopPipeline::new(&ctx);
            self.gpu = Some((ctx, pipeline));
        }
        let (ctx, pipeline) = self.gpu.as_ref().unwrap();
        render_export(ctx, pipeline, frame, spec, cancel)
    }

    /// JPEG/캐시에는 GPU를 만들지 않는다. 센서 폴백은 같은 스레드에서 한 장씩 현상한다.
    pub fn finish(
        &mut self,
        thumb: super::library::Thumb,
    ) -> Result<photo_catalog::cache::Image, String> {
        self.finish_sized(thumb, super::library::THUMB_EDGE)
    }

    /// 요청한 크기로 현상하며 작업 디바이스를 재사용한다.
    pub fn finish_sized(
        &mut self,
        thumb: super::library::Thumb,
        edge: u32,
    ) -> Result<photo_catalog::cache::Image, String> {
        let (pixels, camera) = match thumb {
            super::library::Thumb::Cached(image) => return Ok(image),
            super::library::Thumb::Camera(pixels) => (pixels, true),
            super::library::Thumb::Sensor { frame, spec } => {
                if self.gpu.is_none() {
                    let ctx =
                        GpuContext::new().map_err(|error| format!("썸네일 GPU 초기화: {error}"))?;
                    println!("썸네일 GPU: {}", ctx.summary());
                    let pipeline = DevelopPipeline::new(&ctx);
                    self.gpu = Some((ctx, pipeline));
                }
                let (ctx, pipeline) = self.gpu.as_ref().expect("초기화한 썸네일 GPU");
                (preview(ctx, pipeline, &frame, &spec, edge)?, false)
            }
        };
        Ok(photo_catalog::cache::Image {
            width: pixels.width,
            height: pixels.height,
            rgba: pixels.rgba,
            camera,
        })
    }
}

/// 임베디드 JPEG가 없는 사진을 256px 이하로 현상한다. 호출자가 해당 디바이스의 직렬 실행을 보장한다.
#[cfg(test)]
pub fn thumbnail(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
) -> Result<super::library::Pixels, String> {
    preview(ctx, pipeline, frame, spec, super::library::THUMB_EDGE)
}

/// 썸네일과 큰 프리뷰의 동일한 현상 경로. 출력은 지정한 긴 변 이하다.
pub fn preview(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    edge: u32,
) -> Result<super::library::Pixels, String> {
    if ![
        super::library::THUMB_EDGE,
        512,
        photo_catalog::cache::PREVIEW_EDGE,
    ]
    .contains(&edge)
    {
        return Err("프리뷰 크기 범위 오류".into());
    }
    let area = frame.metadata.active_area;
    let scale = area.width.max(area.height).div_ceil(edge).max(1);
    let params = DevelopParams::from_edit(spec, scale);
    let plan = TilePlan::build(ctx, frame, params).map_err(|e| e.to_string())?;
    let uploads = plan
        .render_tiles()
        .iter()
        .map(|tile| pipeline.upload(ctx, frame, *tile, scale))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &plan.render_tiles(), &uploads)
        .map_err(|e| e.to_string())?;
    pipeline
        .render_frame(ctx, &frame.metadata, params, &targets)
        .map_err(|e| e.to_string())?;
    let tiles = pipeline
        .read_frame(ctx, &targets)
        .map_err(|e| e.to_string())?;
    let (width, height) = (plan.out_width(), plan.out_height());
    let mut rgba = vec![0; (width * height * 4) as usize];
    for (tile, data) in plan.tiles().iter().zip(&tiles) {
        for row in 0..tile.height {
            let src = (row * tile.width * 4) as usize;
            let dst = (((tile.y + row) * width + tile.x) * 4) as usize;
            let len = (tile.width * 4) as usize;
            rgba[dst..dst + len].copy_from_slice(&data[src..src + len]);
        }
    }
    let (rgba, width, height) = frame.metadata.orientation.apply_rgba8(rgba, width, height);
    let geometry = photo_core::geometry::Geometry::new(width, height, spec);
    let (rgba, width, height) = geometry
        .apply(rgba, width, height)
        .ok_or("프리뷰 구도 오류")?;
    Ok(super::library::Pixels {
        width,
        height,
        rgba,
    })
}

#[cfg(all(test, feature = "libraw"))]
mod tests {
    use super::*;

    /// 편집 썸네일이 노출·색 보정을 전달하며 중립 썸네일을 재사용하지 않는다.
    #[test]
    fn edited_thumbnail_applies_saved_parameters() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        if !path.is_file() {
            eprintln!("SKIP: 편집 썸네일 코퍼스 없음");
            return;
        }
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::decode(&path).unwrap();
        let neutral = thumbnail(&ctx, &pipeline, &frame, &EditSpec::neutral()).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(-2.0);
        spec.set_hsl_band(2, 0.1, 0.2, -0.2);
        let edited = thumbnail(&ctx, &pipeline, &frame, &spec).unwrap();
        assert_eq!(
            (neutral.width, neutral.height),
            (edited.width, edited.height)
        );
        let changed = neutral
            .rgba
            .iter()
            .zip(&edited.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > 5)
            .count();
        assert!(
            changed > neutral.rgba.len() / 10,
            "저장된 보정이 썸네일에 반영되지 않음"
        );
    }

    /// 임베디드 JPEG가 없는 실제 CR3·3FR도 화면에 올릴 256px RGBA를 만든다.
    #[test]
    fn corpus_sensor_thumbnails_render_on_gpu() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        if !corpus.join("Canon_EOS_R5m2_CRAW.CR3").is_file() {
            eprintln!("SKIP: 센서 폴백 코퍼스 없음");
            return;
        }
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("thumb-cache.sqlite");
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        for name in ["Canon_EOS_R5m2_CRAW.CR3", "Hasselblad_CFV-50c.3FR"] {
            let frame = crate::decode(&corpus.join(name)).unwrap();
            let pixels = thumbnail(&ctx, &pipeline, &frame, &EditSpec::neutral()).unwrap();
            assert!(
                pixels.width > 0
                    && pixels.width <= 256
                    && pixels.height > 0
                    && pixels.height <= 256
            );
            assert_eq!(
                pixels.rgba.len(),
                (pixels.width * pixels.height * 4) as usize
            );
            let range = pixels
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0])
                .fold((255, 0), |(min, max), v| (min.min(v), max.max(v)));
            assert!(range.1 - range.0 > 50, "{name}: 빈 썸네일");
            let photo = catalog
                .register(&corpus.join(name), &photo_catalog::PhotoMetadata::default())
                .unwrap();
            let key = photo_catalog::cache::Key::for_photo(&photo).unwrap();
            let image = photo_catalog::cache::Image {
                width: pixels.width,
                height: pixels.height,
                rgba: pixels.rgba,
                camera: false,
            };
            let mut cache =
                photo_catalog::cache::Cache::open(&cache_path, photo_catalog::cache::DISK_BUDGET)
                    .unwrap();
            cache.put(&key, &image).unwrap();
            drop(cache);
            let mut reopened =
                photo_catalog::cache::Cache::open(&cache_path, photo_catalog::cache::DISK_BUDGET)
                    .unwrap();
            assert_eq!(
                reopened.get(&key).unwrap(),
                Some(image),
                "{name}: 재실행 캐시 픽셀"
            );
        }
    }
}
