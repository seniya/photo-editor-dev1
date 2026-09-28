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
use photo_core::output_space::OutputSpace;
use photo_core::raw_frame::RawFrame;
use photo_gpu::tiling::{PREVIEW_BUDGET_MS, RenderCost, scale_for_display};
use photo_gpu::{DevelopParams, DevelopPipeline, DevelopTargets, GpuContext, TilePlan};

/// 열려 있는 사진 하나.
pub struct OpenPhoto {
    /// 화면 전용 클리핑 표시(J). 저장·출력·썸네일에는 쓰지 않는다.
    pub clip_overlay: bool,
    /// 텍스처·부분 대비·안개 제거용 안내 영상. 처음 필요할 때 한 번 만들고 사진을 닫을 때까지 쓴다.
    guide: Option<Arc<photo_core::guide::Guide>>,
    /// 센서 영역을 준비할 때 사용한 렌즈. 기하/활성 상태가 바뀌면 재업로드한다.
    prepared_lens: photo_core::lens::Lens,
    /// 센서 업로드에 적용한 점 제거(바뀌면 다시 올린다).
    prepared_spots: photo_core::spots::Spots,
    prepared_denoise_active: bool,
    prepared_viewport: Option<photo_gpu::Tile>,
    /// 확대 시 다음 현상에서 준비할 전체 출력 좌표의 가시 영역.
    pub requested_viewport: Option<photo_gpu::Tile>,
    prepared_sharpen: photo_core::sharpen::Sharpen,
    /// GPU 타깃과 구도 표시가 같은 성공 명세를 사용하도록 기억한다. 실패하면 표시하지 않는다.
    pub rendered_spec: Option<EditSpec>,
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
    /// 마지막 화면 현상에서 찾지 못해 덮음 0으로 그린 래스터 마스크 슬롯 수.
    pub missing_mask_rasters: usize,
    /// 칠하는 중인 저장 전 격자(화면 전용). 호출 측이 현상 직전에 넣는다.
    pub mask_draft: Option<super::mask_grids::PaintDraft>,
    /// 마지막 현상에 반영한 초안 세대(0은 초안 없음). 명세가 같아도 세대가 다르면 다시 그린다.
    rendered_draft: u64,
    /// 타깃과 캐시가 해제된 뒤 공유 논리 예약을 반납한다.
    resource_lease: super::resident_budget::Lease<'static>,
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

        super::resident_budget::global().sensor(&frame)?;
        let resource_lease = super::resident_budget::global().reserve(preview_budget(
            &frame,
            &plan.render_tiles(),
            params,
            0,
        )?)?;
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
            clip_overlay: false,
            guide: None,
            prepared_lens: Default::default(),
            prepared_spots: Default::default(),
            prepared_denoise_active: false,
            missing_mask_rasters: 0,
            mask_draft: None,
            rendered_draft: 0,
            prepared_viewport: None,
            requested_viewport: None,
            prepared_sharpen: Default::default(),
            rendered_spec: None,
            histogram: None,
            path,
            orientation: frame.metadata.orientation,
            frame,
            plan,
            targets,
            built_for_width: target_width,
            last_render_ms: 0.0,
            resource_lease,
        })
    }

    /// 안내 영상(카메라 RGB 평균)을 돌려준다. 처음 부를 때 만든다. 자동 WB·스포이트도 쓴다.
    pub fn guide(&mut self) -> Arc<photo_core::guide::Guide> {
        let frame = &self.frame;
        self.guide
            .get_or_insert_with(|| Arc::new(photo_core::guide::Guide::from_frame(frame)))
            .clone()
    }

    /// 센서/명세는 공유하고 출력은 복사한 불변 표시 결과를 만든다. 디테일 캐시는 작업자에 남긴다.
    pub fn snapshot(&self, ctx: &GpuContext, pipeline: &DevelopPipeline) -> Result<Self, String> {
        let resource_lease = super::resident_budget::global().reserve(
            self.targets.output_byte_size() + self.targets.tile_count() as u64 * 4096 + 2,
        )?;
        Ok(Self {
            clip_overlay: self.clip_overlay,
            guide: self.guide.clone(),
            prepared_lens: self.prepared_lens,
            prepared_spots: self.prepared_spots,
            prepared_denoise_active: self.prepared_denoise_active,
            missing_mask_rasters: self.missing_mask_rasters,
            mask_draft: None,
            rendered_draft: self.rendered_draft,
            prepared_viewport: self.prepared_viewport,
            requested_viewport: self.requested_viewport,
            prepared_sharpen: self.prepared_sharpen,
            rendered_spec: self.rendered_spec,
            histogram: self.histogram.clone(),
            path: self.path.clone(),
            orientation: self.orientation,
            frame: self.frame.clone(),
            plan: self.plan.clone(),
            targets: pipeline
                .snapshot_targets(ctx, &self.targets)
                .map_err(|e| e.to_string())?,
            built_for_width: self.built_for_width,
            last_render_ms: self.last_render_ms,
            resource_lease,
        })
    }

    /// 편집 명세를 파이프라인 파라미터로 옮긴다.
    pub fn params(&self, spec: &EditSpec) -> DevelopParams {
        DevelopParams {
            clip_overlay: self.clip_overlay,
            ..DevelopParams::from_edit(spec, self.plan.scale())
        }
    }

    /// 현상한다. 결과는 GPU에 남고 읽어오지 않는다.
    pub fn render(
        &mut self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        spec: &EditSpec,
    ) -> Result<(), String> {
        self.render_cancellable(ctx, pipeline, spec, &|| false)
    }

    /// 최신 요청으로 바뀌면 하위 타일 경계에서 중단하고 미완성 결과를 공개하지 않는다.
    pub fn render_cancellable(
        &mut self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        spec: &EditSpec,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if cancelled() {
            return Err("미리보기 요청 취소됨".into());
        }
        let scale = lens_display_scale(&self.frame, self.built_for_width, spec);
        let draft = self
            .mask_draft
            .as_ref()
            .filter(|d| d.applies(spec))
            .map_or(0, |d| d.generation);
        if self.rendered_spec == Some(*spec)
            && self.rendered_draft == draft
            && self.plan.scale() == scale
            && self.prepared_viewport == self.requested_viewport
        {
            self.last_render_ms = 0.0;
            return Ok(());
        }
        self.rendered_spec = None;
        let start = std::time::Instant::now();
        let params = DevelopParams::from_edit(
            spec,
            lens_display_scale(&self.frame, self.built_for_width, spec),
        );
        if self.plan.scale() != params.scale
            || self.prepared_viewport != self.requested_viewport
            || self.prepared_lens.is_identity() != spec.lens().is_identity()
            || self.prepared_lens.values()[..3] != spec.lens().values()[..3]
            || self.prepared_spots != spec.spots()
        {
            let mut plan = TilePlan::build(ctx, &self.frame, params).map_err(|e| e.to_string())?;
            if let Some(region) = self.requested_viewport {
                plan.restrict_to_region(&self.frame, region);
            }
            let tiles = plan.render_tiles();
            let reuse = self.plan.scale() == plan.scale()
                && self.plan.render_tiles() == tiles
                && self.prepared_lens.is_identity() == spec.lens().is_identity()
                && self.prepared_lens.values()[..3] == spec.lens().values()[..3]
                && self.prepared_spots == spec.spots();
            if !reuse {
                self.targets.clear_detail_cache();
                let bytes = preview_budget(&self.frame, &tiles, params, 0)?;
                preview_budget(
                    &self.frame,
                    &tiles,
                    params,
                    self.targets.resident_byte_size(),
                )?;
                let resource_lease = super::resident_budget::global().reserve(bytes)?;
                let uploads = tiles
                    .iter()
                    .map(|tile| pipeline.upload_for_params(ctx, &self.frame, *tile, params))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                let targets = pipeline
                    .create_targets(ctx, &self.frame.metadata, &tiles, &uploads)
                    .map_err(|e| e.to_string())?;
                self.targets = targets;
                self.resource_lease = resource_lease;
            }
            self.plan = plan;
            self.prepared_lens = spec.lens();
            self.prepared_spots = spec.spots();
            self.prepared_viewport = self.requested_viewport;
            self.prepared_sharpen = spec.sharpen();
            self.prepared_denoise_active = !spec.denoise().is_identity();
        }
        // 화면은 누락 격자를 덮음 0으로 그리고 개수를 알린다(출력 경로는 거부한다).
        self.missing_mask_rasters = super::mask_grids::prepare(
            ctx,
            pipeline,
            &self.targets,
            spec,
            false,
            self.mask_draft.as_ref(),
        )?;
        if !spec.denoise().is_identity() || !spec.sharpen().is_identity() {
            let current = self
                .targets
                .resident_byte_size()
                .saturating_sub(self.targets.detail_cache_byte_size());
            let needed = DevelopPipeline::detail_memory_estimate(
                &self.frame.metadata,
                &self.plan.render_tiles(),
                self.params(spec),
            )
            .map_err(|e| e.to_string())?;
            if current + needed > 512 * 1024 * 1024 {
                return Err(
                    "디테일 프리뷰의 자원 여유가 부족합니다. 화면 맞춤을 사용하세요.".into(),
                );
            }
        }
        let cache = DevelopPipeline::detail_memory_estimate(
            &self.frame.metadata,
            &self.plan.render_tiles(),
            self.params(spec),
        )
        .map_err(|e| e.to_string())?;
        // 매개변수 변경 시 이전 캐시와 새 캐시의 공존도 한도까지 보수적으로 예약한다.
        let cache = (self.targets.detail_cache_byte_size() + cache)
            .min(DevelopPipeline::detail_cache_budget());
        self.resource_lease.resize(
            self.targets.resident_byte_size() - self.targets.detail_cache_byte_size()
                + cache
                + self.targets.tile_count() as u64 * 4096,
        )?;
        if spec.needs_guide() {
            let guide = self.guide();
            pipeline
                .set_guide(ctx, &self.targets, &guide)
                .map_err(|e| format!("안내 영상: {e}"))?;
        }
        pipeline
            .render_frame_cancellable(
                ctx,
                &self.frame.metadata,
                self.params(spec),
                &self.targets,
                cancelled,
            )
            .map_err(|e| format!("현상: {e}"))?;
        self.last_render_ms = start.elapsed().as_secs_f64() * 1000.0;
        self.rendered_spec = Some(*spec);
        self.rendered_draft = draft;
        Ok(())
    }
}

/// 화면의 네 모서리를 역변환하고 512px 격자로 여유를 잡아 작은 팬마다 재할당하지 않는다.
pub(crate) fn visible_region(
    frame: &RawFrame,
    spec: &EditSpec,
    view: &crate::view::ViewState,
    canvas: egui::Rect,
    ppp: f32,
) -> photo_gpu::Tile {
    let a = frame.metadata.active_area;
    let orientation = spec.oriented(frame.metadata.orientation);
    let (w, h) = orientation.output_size(a.width, a.height);
    let geometry = photo_core::geometry::Geometry::new(w, h, spec);
    let area = egui::Rect::from_min_max(canvas.min * ppp, canvas.max * ppp);
    let image = view.rect(area, geometry.output_size(), ppp);
    let mut low = [1.0_f32; 2];
    let mut high = [0.0_f32; 2];
    for corner in [
        area.left_top(),
        area.right_top(),
        area.left_bottom(),
        area.right_bottom(),
    ] {
        let mut uv = geometry.inverse([
            (corner.x - image.left()) / image.width(),
            (corner.y - image.top()) / image.height(),
        ]);
        if orientation.swap_xy {
            uv.swap(0, 1);
        }
        if orientation.flip_x {
            uv[0] = 1.0 - uv[0];
        }
        if orientation.flip_y {
            uv[1] = 1.0 - uv[1];
        }
        for i in 0..2 {
            low[i] = low[i].min(uv[i].clamp(0.0, 1.0));
            high[i] = high[i].max(uv[i].clamp(0.0, 1.0));
        }
    }
    let x = ((low[0] * a.width as f32) as u32 / 512 * 512).min(a.width - 1);
    let y = ((low[1] * a.height as f32) as u32 / 512 * 512).min(a.height - 1);
    let right = ((high[0] * a.width as f32).ceil() as u32)
        .div_ceil(512)
        .saturating_mul(512)
        .min(a.width);
    let bottom = ((high[1] * a.height as f32).ceil() as u32)
        .div_ceil(512)
        .saturating_mul(512)
        .min(a.height);
    photo_gpu::Tile {
        x,
        y,
        width: right.saturating_sub(x).max(1),
        height: bottom.saturating_sub(y).max(1),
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
        0,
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

/// 출력 작업의 논리 메모리 상한. 디코더 내부·UI·드라이버의 전체 RSS 상한은 아니다.
const EXPORT_BUDGET: u64 = 768 * 1024 * 1024;
/// 1024² 타일의 센서 업로드/패딩·GPU 출력/readback과 행 인코딩에 여유를 둔다.
const EXPORT_SCRATCH: u64 = 192 * 1024 * 1024;

/// 렌즈의 네 표본과 비균일 CFA 분기 비용을 맞춤 프리뷰 예산에 반영한다. 100%는 유지한다.
fn lens_display_scale(frame: &RawFrame, target_width: u32, spec: &EditSpec) -> u32 {
    let area = frame.metadata.active_area;
    if target_width >= area.width {
        return 1;
    }
    let active = !spec.denoise().is_identity() || !spec.sharpen().is_identity();
    scale_for_display(
        area.width,
        area.height,
        target_width,
        RenderCost::of(&frame.metadata),
        PREVIEW_BUDGET_MS
            / if !active && !spec.lens().is_identity() {
                24.0
            } else {
                1.0
            },
    )
}

/// 기존 타깃과 새 센서/출력의 교체 중 합계까지 512MiB로 제한하고 할당 전에 거부한다.
fn preview_budget(
    frame: &RawFrame,
    tiles: &[photo_gpu::Tile],
    params: DevelopParams,
    previous: u64,
) -> Result<u64, String> {
    let mut bytes = previous
        + DevelopPipeline::detail_memory_estimate(&frame.metadata, tiles, params)
            .map_err(|e| e.to_string())?;
    for tile in tiles {
        bytes += DevelopPipeline::upload_byte_estimate(frame, *tile, params)
            .map_err(|e| e.to_string())?
            + tile.pixel_count() * 4
            + 4096;
    }
    if bytes > 512 * 1024 * 1024 {
        return Err("렌즈 프리뷰의 GPU 자원 예산(512MiB)을 넘습니다. 사진/표시 크기를 줄여 다시 시도하세요.".into());
    }
    Ok(bytes)
}

/// 센서·단일 원본 RGBA·최종 버퍼와 제한된 타일/인코더 여유를 함께 검산한다.
#[cfg(test)]
fn export_budget(sensor_bytes: u64, source: (u32, u32), output: (u32, u32)) -> Result<u64, String> {
    export_budget_with_scratch(sensor_bytes, source, output, 64 * 1024 * 1024)
}

/// 실제 타일 준비량을 포함한 합계가 전체 출력 예산 안인지 검사한다.
fn export_budget_with_scratch(
    sensor_bytes: u64,
    source: (u32, u32),
    output: (u32, u32),
    scratch: u64,
) -> Result<u64, String> {
    if output.0.max(output.1) > 65535 {
        return Err("출력 한 변은 65535px 이하여야 합니다. 긴 변을 줄여 다시 시도하세요.".into());
    }
    let pixels = (source.0 as u64 * source.1 as u64)
        .checked_add(output.0 as u64 * output.1 as u64)
        .ok_or("출력 크기 범위 오류")?;
    let estimate = pixels
        .checked_mul(4)
        .and_then(|n| n.checked_add(sensor_bytes))
        .and_then(|n| n.checked_add(scratch))
        .ok_or("출력 크기 범위 오류")?;
    if estimate > EXPORT_BUDGET {
        return Err(format!(
            "출력 작업 메모리 예산(768MiB)을 넘습니다 (예상 {}MiB). 긴 변을 줄여 다시 시도하세요. 센서와 원본 현상 버퍼만으로 초과하면 지원할 수 없습니다.",
            estimate.div_ceil(1024 * 1024)
        ));
    }
    Ok(estimate)
}

/// 전체 CPU 출력 버퍼를 할당하기 전에 모든 타일의 실제 중간/리드백 피크를 검사한다.
pub(crate) fn export_scratch_budget(
    frame: &RawFrame,
    params: DevelopParams,
    edge: u32,
    linear: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<u64, String> {
    let area = frame.metadata.active_area;
    let mut peak = 64 * 1024 * 1024;
    for y in (0..area.height).step_by(edge as usize) {
        for x in (0..area.width).step_by(edge as usize) {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("출력 취소됨".into());
            }
            let tile = photo_gpu::Tile {
                x: area.left + x,
                y: area.top + y,
                width: edge.min(area.width - x),
                height: edge.min(area.height - y),
            };
            let bytes = DevelopPipeline::upload_byte_estimate(frame, tile, params)
                .map_err(|e| e.to_string())?
                * if linear { 3 } else { 1 }
                + tile.pixel_count() * if linear { 64 } else { 12 }
                + DevelopPipeline::detail_memory_estimate(&frame.metadata, &[tile], params)
                    .map_err(|e| e.to_string())?;
            peak = peak.max(bytes);
            if peak > EXPORT_SCRATCH {
                return Err("타일 임시 메모리 예산(192MiB)을 넘습니다.".into());
            }
        }
    }
    Ok(peak)
}

/// sRGB로 [`render_export_in`]을 부른다.
#[cfg(all(test, feature = "libraw"))]
fn render_export(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    edge: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<super::work_budget::Retained<super::library::Pixels>, String> {
    render_export_in(ctx, pipeline, frame, spec, edge, OutputSpace::Srgb, cancel)
}

/// 1024px 이하 타일과 단일 센서 방향 RGBA 뒤 구도·축소를 최종 버퍼로 바로 계산한다.
/// 결과 코드 값은 `space`의 원색·전달 함수다(G3).
fn render_export_in(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    edge: u32,
    space: OutputSpace,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<super::work_budget::Retained<super::library::Pixels>, String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err("출력 취소됨".into());
    }
    let area = frame.metadata.active_area;
    let (w, h) = (area.width, area.height);
    let (ow, oh) = spec.oriented(frame.metadata.orientation).output_size(w, h);
    let (gw, gh) = photo_core::geometry::Geometry::new(ow, oh, spec).output_size();
    let params = DevelopParams {
        output_space: space,
        ..DevelopParams::from_edit(spec, 1)
    };
    let tile_edge = (if spec.lens().is_identity() { 1024 } else { 512 })
        .min(DevelopPipeline::max_output_tile(ctx, 1));
    let scratch = export_scratch_budget(frame, params, tile_edge, false, cancel)?;
    let reservation = export_budget_with_scratch(
        frame.data().len() as u64 * 2,
        (w, h),
        super::export::output_size(gw, gh, edge),
        scratch,
    )?;
    let (output_w, output_h) = super::export::output_size(gw, gh, edge);
    let retained = super::resident_budget::global().reserve_kind(
        super::resident_budget::Kind::Export,
        u64::from(output_w) * u64::from(output_h) * 4,
    )?;
    let _lease =
        super::work_budget::global().acquire(reservation, &|| cancel.load(Ordering::Relaxed))?;
    #[cfg(test)]
    let stage = std::time::Instant::now();
    // 출력은 누락 격자로 다른 결과를 만들지 않도록 모든 격자를 요구한다.
    let grids = super::mask_grids::required(spec)?;
    let grid_refs: [Option<&photo_core::raster_mask::RasterMask>; photo_core::masks::MASK_COUNT] =
        std::array::from_fn(|i| grids[i].as_deref());
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(w as usize * h as usize * 4)
        .map_err(|_| "원본 현상 메모리 할당 실패")?;
    rgba.resize(w as usize * h as usize * 4, 0);
    for y in (0..h).step_by(tile_edge as usize) {
        for x in (0..w).step_by(tile_edge as usize) {
            if cancel.load(Ordering::Relaxed) {
                return Err("출력 취소됨".into());
            }
            let (tw, th) = (tile_edge.min(w - x), tile_edge.min(h - y));
            let tile = photo_gpu::Tile {
                x: area.left + x,
                y: area.top + y,
                width: tw,
                height: th,
            };
            let data = pipeline
                .render_tile_with_masks(ctx, frame, params, tile, &grid_refs, &|| {
                    cancel.load(Ordering::Relaxed)
                })
                .map_err(|e| e.to_string())?;
            photo_gpu::tiling::blit(&mut rgba, w, h, x, y, tw, th, &data);
        }
    }
    #[cfg(test)]
    if std::env::var_os("PHOTO_EXPORT_PROBE").is_some() {
        println!(
            "probe develop_ms={:.3} tile_edge={tile_edge}",
            stage.elapsed().as_secs_f64() * 1000.0
        );
    }
    #[cfg(test)]
    let stage = std::time::Instant::now();
    let result = super::export::transform(
        super::library::Pixels {
            width: w,
            height: h,
            rgba,
        },
        spec.oriented(frame.metadata.orientation),
        spec,
        edge,
        cancel,
    );
    #[cfg(test)]
    if std::env::var_os("PHOTO_EXPORT_PROBE").is_some() {
        println!(
            "probe geometry_resize_ms={:.3}",
            stage.elapsed().as_secs_f64() * 1000.0
        );
    }
    result.map(|value| super::work_budget::Retained {
        value,
        lease: Some(retained),
    })
}

/// UI 디바이스의 readback/poll과 경쟁하지 않는 작업 스레드 전용 현상 디바이스다.
#[derive(Default)]
pub struct ThumbnailRenderer {
    gpu: Option<(GpuContext, DevelopPipeline)>,
    linear: Option<DevelopPipeline>,
}
impl Drop for ThumbnailRenderer {
    /// 파이프라인을 작업 디바이스보다 먼저, 수명 락 안에서 놓는다. 튜플은 앞 요소(컨텍스트)부터
    /// 해제되므로 그대로 두면 디바이스 파괴가 파이프라인 해제에서 락 밖으로 일어난다(ADR-0122).
    fn drop(&mut self) {
        if let Some((ctx, pipeline)) = self.gpu.take() {
            ctx.release_with((pipeline, self.linear.take()));
        }
    }
}

impl ThumbnailRenderer {
    /// 출력 전용 디바이스의 실제 어댑터/백엔드와 드라이버를 사진 경로 없이 반환한다.
    pub fn environment(&self) -> String {
        self.gpu
            .as_ref()
            .map(|(ctx, _)| format!("{}; {}", ctx.summary(), ctx.startup_details()))
            .unwrap_or_else(|| "GPU 미준비".into())
    }

    /// 작업 스레드 디바이스를 재사용하되 선형 float 파이프라인은 TIFF 요청 때만 만든다.
    #[cfg(test)]
    pub fn export_linear(
        &mut self,
        frame: &RawFrame,
        spec: &EditSpec,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<super::work_budget::Retained<super::tiff_export::LinearPixels>, String> {
        self.export_linear_in(frame, spec, OutputSpace::Srgb, cancel)
    }

    /// [`Self::export_linear`]를 `space` 원색의 선형 값으로 만든다(G3).
    pub fn export_linear_in(
        &mut self,
        frame: &RawFrame,
        spec: &EditSpec,
        space: OutputSpace,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<super::work_budget::Retained<super::tiff_export::LinearPixels>, String> {
        if self.gpu.is_none() {
            let ctx = GpuContext::new().map_err(|e| e.to_string())?;
            let pipeline = DevelopPipeline::new(&ctx);
            self.gpu = Some((ctx, pipeline));
        }
        let (ctx, _) = self.gpu.as_ref().unwrap();
        let pipeline = self
            .linear
            .get_or_insert_with(|| DevelopPipeline::new_linear(ctx));
        super::tiff_export::render_in(ctx, pipeline, frame, spec, space, cancel)
    }

    /// 작업 스레드 디바이스에서 출력하며 UI의 map/poll과 분리한다.
    #[cfg(all(test, feature = "libraw"))]
    pub fn export(
        &mut self,
        frame: &RawFrame,
        spec: &EditSpec,
        edge: u32,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<super::work_budget::Retained<super::library::Pixels>, String> {
        self.export_in(frame, spec, edge, OutputSpace::Srgb, cancel)
    }

    /// [`Self::export`]를 `space` 색공간 코드 값으로 만든다(G3).
    pub fn export_in(
        &mut self,
        frame: &RawFrame,
        spec: &EditSpec,
        edge: u32,
        space: OutputSpace,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<super::work_budget::Retained<super::library::Pixels>, String> {
        if self.gpu.is_none() {
            let ctx = GpuContext::new().map_err(|e| e.to_string())?;
            let pipeline = DevelopPipeline::new(&ctx);
            self.gpu = Some((ctx, pipeline));
        }
        let (ctx, pipeline) = self.gpu.as_ref().unwrap();
        render_export_in(ctx, pipeline, frame, spec, edge, space, cancel)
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
    preview_budget(frame, &plan.render_tiles(), params, 0)?;
    let uploads = plan
        .render_tiles()
        .iter()
        .map(|tile| pipeline.upload_for_params(ctx, frame, *tile, params))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &plan.render_tiles(), &uploads)
        .map_err(|e| e.to_string())?;
    // 썸네일·축소 출력도 저장 결과이므로 누락 격자를 허용하지 않는다.
    super::mask_grids::prepare(ctx, pipeline, &targets, spec, true, None)?;
    if spec.needs_guide() {
        let guide = Arc::new(photo_core::guide::Guide::from_frame(frame));
        pipeline
            .set_guide(ctx, &targets, &guide)
            .map_err(|e| e.to_string())?;
    }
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
    let (rgba, width, height) = spec
        .oriented(frame.metadata.orientation)
        .apply_rgba8(rgba, width, height);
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

    /// 래스터 마스크 격자가 썸네일·원본 출력·화면 현상에 같은 주소로 적용되고, 격자가 없으면
    /// 출력 경로는 거부하며 화면은 덮음 0으로 그리고 누락 수를 알린다.
    #[test]
    fn raster_mask_grids_reach_thumbnail_export_and_preview() {
        use photo_core::masks::{Mask, Masks};
        use photo_core::raster_mask::RasterMask;
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::detail_tests::frame(320, 200);
        let dir = tempfile::tempdir().unwrap();
        super::super::mask_grids::set_catalog(Some(dir.path().join("catalog.sqlite")));
        // 왼쪽 절반만 덮는 격자.
        let grid = RasterMask::from_fn(64, 40, |p| if p[0] < 0.5 { 1. } else { 0. }).unwrap();
        let id = super::super::mask_grids::store(grid).unwrap();
        let mut values = Mask::raster(id).values();
        values[9] = 1.5;
        let mut spec = EditSpec::neutral();
        let mut masks = Masks::default();
        masks.0[2] = Mask::from_values(&values).unwrap();
        spec.set_masks(masks);
        let plain = thumbnail(&ctx, &pipeline, &frame, &EditSpec::neutral()).unwrap();
        let masked = thumbnail(&ctx, &pipeline, &frame, &spec).unwrap();
        let luma = |px: &super::super::library::Pixels, x: u32, y: u32| {
            let i = ((y * px.width + x) * 4) as usize;
            px.rgba[i] as u32 + px.rgba[i + 1] as u32 + px.rgba[i + 2] as u32
        };
        let (w, h) = (masked.width, masked.height);
        assert!(
            luma(&masked, w / 5, h / 2) > luma(&plain, w / 5, h / 2) + 20,
            "덮은 쪽이 밝아진다"
        );
        assert_eq!(
            luma(&masked, w * 4 / 5, h / 2),
            luma(&plain, w * 4 / 5, h / 2),
            "덮지 않은 쪽은 그대로다"
        );
        let stop = std::sync::atomic::AtomicBool::new(false);
        let full = render_export(&ctx, &pipeline, &frame, &spec, 0, &stop).unwrap();
        let full_plain =
            render_export(&ctx, &pipeline, &frame, &EditSpec::neutral(), 0, &stop).unwrap();
        assert!(
            luma(&full, full.width / 5, full.height / 2)
                > luma(&full_plain, full.width / 5, full.height / 2) + 20
        );
        // 화면 현상은 같은 격자를 올리고 누락이 없다.
        let mut photo = OpenPhoto::build(
            &ctx,
            &pipeline,
            PathBuf::from("synthetic"),
            frame.clone(),
            320,
        )
        .unwrap();
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert_eq!(photo.missing_mask_rasters, 0);
        assert!(photo.targets.mask_rasters_ready(spec.masks()));
        // 다른 카탈로그로 바뀌면 격자를 찾지 못한다: 출력은 거부, 화면은 누락 수를 알린다.
        super::super::mask_grids::set_catalog(Some(dir.path().join("other.sqlite")));
        assert!(thumbnail(&ctx, &pipeline, &frame, &spec).is_err());
        assert!(render_export(&ctx, &pipeline, &frame, &spec, 0, &stop).is_err());
        let mut other = spec;
        let mut masks = other.masks();
        masks.0[2] = masks.0[2].with_raster_id([1; 32]).unwrap();
        other.set_masks(masks);
        photo.render(&ctx, &pipeline, &other).unwrap();
        assert_eq!(photo.missing_mask_rasters, 1);
        super::super::mask_grids::set_catalog(None);
    }

    /// 칠하는 중인 초안은 화면 현상에만 세대별로 반영되고, 출력은 저장된 격자만 쓰며,
    /// 초안을 거두면 참조 격자의 화면으로 돌아간다. 다른 주소의 초안은 무시한다.
    #[test]
    fn paint_draft_updates_preview_only() {
        use super::super::mask_grids::PaintDraft;
        use photo_core::masks::{Mask, Masks};
        use photo_core::raster_mask::RasterMask;
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::detail_tests::frame(320, 200);
        let dir = tempfile::tempdir().unwrap();
        super::super::mask_grids::set_catalog(Some(dir.path().join("catalog.sqlite")));
        let empty = RasterMask::empty(64, 40).unwrap();
        let id = super::super::mask_grids::store(empty).unwrap();
        let mut values = Mask::raster(id).values();
        values[9] = 1.5;
        let mut spec = EditSpec::neutral();
        let mut masks = Masks::default();
        masks.0[0] = Mask::from_values(&values).unwrap();
        spec.set_masks(masks);
        let mut photo = OpenPhoto::build(
            &ctx,
            &pipeline,
            PathBuf::from("synthetic"),
            frame.clone(),
            320,
        )
        .unwrap();
        photo.render(&ctx, &pipeline, &spec).unwrap();
        let committed = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        let covered = Arc::new(RasterMask::from_fn(64, 40, |_| 1.).unwrap());
        let draft = |generation, base| PaintDraft {
            slot: 0,
            base,
            generation,
            grid: covered.clone(),
        };
        photo.mask_draft = Some(draft(7, id));
        photo.render(&ctx, &pipeline, &spec).unwrap();
        let painted = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        assert_ne!(painted, committed, "초안 격자가 화면에 보인다");
        assert!(photo.targets.mask_rasters_ready_tagged(spec.masks(), 7));
        assert!(!photo.targets.mask_rasters_ready(spec.masks()));
        // 같은 명세·세대는 다시 그리지 않고, 새 세대는 다시 그린다.
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert_eq!(photo.last_render_ms, 0.0);
        photo.mask_draft = Some(draft(8, id));
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert!(photo.targets.mask_rasters_ready_tagged(spec.masks(), 8));
        // 출력은 초안을 모른다: 저장된 빈 격자 그대로다.
        let stop = std::sync::atomic::AtomicBool::new(false);
        let exported = render_export(&ctx, &pipeline, &frame, &spec, 0, &stop).unwrap();
        let plain = render_export(&ctx, &pipeline, &frame, &EditSpec::neutral(), 0, &stop).unwrap();
        assert_eq!(exported.rgba, plain.rgba);
        // 다른 주소를 기준으로 한 초안은 무시한다.
        photo.mask_draft = Some(draft(9, [3; 32]));
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert_eq!(
            pipeline.read_frame(&ctx, &photo.targets).unwrap(),
            committed
        );
        assert!(photo.targets.mask_rasters_ready(spec.masks()));
        // 초안을 거두면 참조 격자 화면으로 돌아간다.
        photo.mask_draft = Some(draft(10, id));
        photo.render(&ctx, &pipeline, &spec).unwrap();
        photo.mask_draft = None;
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert_eq!(
            pipeline.read_frame(&ctx, &photo.targets).unwrap(),
            committed
        );
        super::super::mask_grids::set_catalog(None);
    }

    /// JPEG 원본은 중립 편집에서 원본 색을 그대로 다시 보이고, 노출을 올리면 밝아진다(C7a).
    #[test]
    fn jpeg_source_round_trips_through_gpu() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        let (w, h) = (64u16, 48u16);
        let rgb: Vec<u8> = (0..w as usize * h as usize)
            .flat_map(|_| [200u8, 120, 60])
            .collect();
        jpeg_encoder::Encoder::new_file(&path, 100)
            .unwrap()
            .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::decode(&path).unwrap();
        let neutral = thumbnail(&ctx, &pipeline, &frame, &EditSpec::neutral()).unwrap();
        let center = ((neutral.height / 2 * neutral.width + neutral.width / 2) * 4) as usize;
        for (got, want) in neutral.rgba[center..center + 3]
            .iter()
            .zip([200u8, 120, 60])
        {
            assert!(got.abs_diff(want) <= 4, "중립 JPEG 색: {got} vs {want}");
        }
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.0);
        let bright = thumbnail(&ctx, &pipeline, &frame, &spec).unwrap();
        assert!(bright.rgba[center + 1] > neutral.rgba[center + 1] + 20);
    }

    /// 사용자 90° 회전은 저장 결과의 가로·세로를 바꾸고 원본의 왼쪽 아래를 왼쪽 위로 보낸다(B8).
    #[test]
    fn user_rotation_reaches_saved_output() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q.jpg");
        let (w, h) = (64u16, 32u16);
        // 왼쪽 아래 사분면만 빨강, 나머지는 회색.
        let rgb: Vec<u8> = (0..h as usize)
            .flat_map(|y| {
                (0..w as usize).flat_map(move |x| {
                    if x < 32 && y >= 16 {
                        [220u8, 20, 20]
                    } else {
                        [90u8, 90, 90]
                    }
                })
            })
            .collect();
        jpeg_encoder::Encoder::new_file(&path, 100)
            .unwrap()
            .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::decode(&path).unwrap();
        let mut spec = EditSpec::neutral();
        spec.reorient(photo_core::orientation::Orientation::ROTATE_CW);
        let out = thumbnail(&ctx, &pipeline, &frame, &spec).unwrap();
        assert!(
            out.height > out.width,
            "세로가 된다: {}×{}",
            out.width,
            out.height
        );
        let at = |x: u32, y: u32| {
            let i = ((y * out.width + x) * 4) as usize;
            [out.rgba[i], out.rgba[i + 1], out.rgba[i + 2]]
        };
        let top_left = at(out.width / 4, out.height / 8);
        assert!(
            top_left[0] > 150 && top_left[1] < 80,
            "왼쪽 위가 빨강: {top_left:?}"
        );
        let bottom_right = at(out.width * 3 / 4, out.height * 7 / 8);
        assert!(
            bottom_right[0] < 150,
            "오른쪽 아래는 회색: {bottom_right:?}"
        );
    }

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

#[cfg(test)]
mod export_budget_tests {
    use super::*;
    /// 60MP 원본과 100MP 축소를 같은 768MiB 상한 안에 허용하고 큰 원본/산술 초과는 거부한다.
    #[test]
    fn budget_accounts_for_final_size_and_overflow() {
        const {
            assert!(120_000_000 + 60_000_000_u64 * 12 > EXPORT_BUDGET);
        }
        assert!(export_budget(120_000_000, (10000, 6000), (10000, 6000)).is_ok());
        assert!(export_budget(200_000_000, (10000, 10000), (1600, 1600)).is_ok());
        assert!(export_budget(200_000_000, (10000, 10000), (10000, 10000)).is_err());
        assert!(export_budget(0, (65536, 1), (65536, 1)).is_err());
        assert!(export_budget(u64::MAX, (1, 1), (1, 1)).is_err());
        assert!(export_budget(0, (u32::MAX, u32::MAX), (0, 0)).is_err());
    }
}

#[cfg(all(test, feature = "libraw"))]
mod export_gpu_tests {
    use super::*;
    /// 홀수 활성 원점과 1024 경계의 CFA·X-Trans·비CFA 현상을 단일 타일과 대조한다.
    #[test]
    fn bounded_tiles_match_single_tile_at_odd_sensor_origin() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = DevelopPipeline::new(&ctx);
        for name in [
            "DJI_FC6310.DNG",
            "Fujifilm_X-T50_xtrans.RAF",
            "Apple_iPhone12Pro.DNG",
        ] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/test-raw")
                .join(name);
            let mut frame = crate::decode(&path).unwrap();
            frame.metadata.active_area.left += 3;
            frame.metadata.active_area.top += 5;
            frame.metadata.active_area.width = 1031;
            frame.metadata.active_area.height = 1041;
            frame.metadata.orientation = Orientation::NORMAL;
            let a = frame.metadata.active_area;
            let mut spec = EditSpec::neutral();
            spec.set_wb(0.3, -0.1);
            spec.set_exposure_ev(-0.7);
            spec.set_hsl_band(2, 0.03, 0.1, -0.1);
            let reference = pipeline
                .render_tile(
                    &ctx,
                    &frame,
                    DevelopParams::from_edit(&spec, 1),
                    photo_gpu::Tile {
                        x: a.left,
                        y: a.top,
                        width: a.width,
                        height: a.height,
                    },
                )
                .unwrap();
            let actual = render_export(
                &ctx,
                &pipeline,
                &frame,
                &spec,
                0,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(actual.rgba, reference, "{name}: 타일 경계 결과");
        }
    }

    /// 합성 60MP는 이전 예산에서 거부되지만 현재 경로에서 실제 GPU 원본·축소 출력이 가능하다.
    #[test]
    #[ignore = "release 대형 합성 RAW 예산·자원 검사"]
    fn synthetic_large_export_probe() {
        large_export_case(Default::default());
    }

    /// 합성 60MP의 양의 왜곡/비네팅을 원본/축소 PNG로 출력하고 불투명 검정 경계를 확인한다.
    #[test]
    #[ignore = "release 렌즈 60MP 논리 예산·실제 자원 검사"]
    fn synthetic_lens_large_export_probe() {
        large_export_case(photo_core::lens::Lens::new([0.5, 0.3, 0.7, 1.0, 1.0, 0.5]).unwrap());
    }

    /// 같은 60MP 입력/출력 계획에서 중립 또는 렌즈 표본을 검증한다.
    fn large_export_case(lens: photo_core::lens::Lens) {
        use photo_core::raw_frame::*;
        let width = 10000;
        let height = 6000;
        let metadata = RawMetadata {
            make: "Synthetic".into(),
            model: "60MP budget boundary".into(),
            orientation: Orientation::from_libraw_flip(6),
            sensor_width: width,
            sensor_height: height,
            active_area: ActiveArea {
                left: 0,
                top: 0,
                width,
                height,
            },
            cfa: CfaPattern::Monochrome,
            colors: 1,
            black_level: BlackLevel::uniform(0, [0; 4]),
            white_level: 65535,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [1.0; 4],
                reference_multipliers: [1.0; 4],
                rgb_from_camera: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            },
            thumbnail: None,
        };
        let frame = RawFrame::new(
            metadata,
            vec![32768; width as usize * height as usize],
            width,
        )
        .unwrap();
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = DevelopPipeline::new(&ctx);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_lens(lens);
        for edge in [0, 320, 1600] {
            let pixels = render_export(&ctx, &pipeline, &frame, &spec, edge, &cancel).unwrap();
            let expected = super::super::export::output_size(height, width, edge);
            assert_eq!((pixels.width, pixels.height), expected);
            if lens.is_identity() {
                assert!(
                    pixels
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| *p == [188, 188, 188, 255])
                );
            } else {
                assert!(pixels.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
                assert!(pixels.rgba.as_chunks::<4>().0.contains(&[0, 0, 0, 255]));
                assert!(pixels.rgba.as_chunks::<4>().0.iter().any(|p| p[0] >= 188));
            }
            let size = super::super::export::write(
                &dir.path().join(format!("{edge}.png")),
                pixels,
                &super::super::export::Options {
                    format: super::super::export::Format::Png,
                    ..Default::default()
                },
                &cancel,
            )
            .unwrap();
            assert_eq!(size, expected);
            println!("synthetic 60MP edge={edge} output={size:?}");
        }
    }
}
