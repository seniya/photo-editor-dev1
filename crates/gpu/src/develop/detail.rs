//! 제한된 원본 타일에서 선형 현상·노이즈·선명화·톤을 분리하고 의존성별 결과를 재사용한다.
use super::*;
use std::collections::VecDeque;

/// 센서/출력 외의 중간 자원 상한. 프리뷰 교체 예산에도 같은 값을 예약한다.
pub(crate) const CACHE_BYTES: u64 = 384 * 1024 * 1024;
/// 한 원본 작업 영역의 한 변. 두 RGBA32Float 작업면은 합계 32MiB 이하이다.
const EDGE: u32 = 1024;

/// 함수 한 개를 이름으로 찾아 중괄호 깊이에 따라 교체한다. 셰이더 산술은 원문을 공유한다.
fn replace_function(source: &str, name: &str, replacement: &str) -> String {
    let start = source.find(&format!("fn {name}(")).expect("공통 WGSL 함수");
    let open = start + source[start..].find('{').expect("WGSL 함수 본문");
    let mut depth = 0;
    let mut end = open;
    for (index, c) in source[open..].char_indices() {
        if c == '{' {
            depth += 1;
        }
        if c == '}' {
            depth -= 1;
        }
        if depth == 0 {
            end = open + index + 1;
            break;
        }
    }
    format!("{}{}{}", &source[..start], replacement, &source[end..])
}

/// 중립 셰이더에서 중첩 디테일 함수 자체를 제거해 Dx12 컴파일 단위를 줄인다.
pub(super) fn neutral_source() -> String {
    let source = include_str!("../../shaders/develop.wgsl");
    let source = replace_function(source, "sharpen_sample", "");
    let source = replace_function(&source, "denoise_sample", "");
    source.replace(
        "sharpen_sample(positions[i].y,positions[i].x)",
        "lens_linear_sample(positions[i].y,positions[i].x)",
    )
}

#[derive(Clone, Copy)]
enum Stage {
    Linear,
    Denoise,
    Detail,
    Tone,
}

/// 각 단계가 참조하는 이웃을 RGBA32Float textureLoad로 치환한다. 필터 합산 순서는 유지한다.
fn source(stage: Stage, format: wgpu::TextureFormat) -> String {
    let mut text = include_str!("../../shaders/develop.wgsl").to_owned();
    text.push_str("\nstruct DetailParams { origin: vec2<u32>, size: vec2<u32>, offset: vec2<u32>, pad: vec2<u32>, }\n@group(1) @binding(0) var prior: texture_2d<f32>;\n@group(1) @binding(1) var<uniform> detail: DetailParams;\n");
    let load = "fn lens_linear_sample(row: u32, col: u32) -> vec3<f32> { return textureLoad(prior, vec2<i32>(vec2<u32>(col,row)-detail.origin), 0).rgb; }";
    match stage {
        Stage::Linear | Stage::Denoise => {
            if matches!(stage, Stage::Denoise) {
                text = replace_function(&text, "lens_linear_sample", load);
            }
            let call = if matches!(stage, Stage::Linear) {
                "lens_linear_sample"
            } else {
                "denoise_sample"
            };
            text = replace_function(
                &text,
                "main",
                &format!(
                    "fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{ if any(gid.xy >= detail.size) {{ return; }} let pos = detail.origin + gid.xy; textureStore(output, vec2<i32>(gid.xy), vec4<f32>({call}(pos.y,pos.x),1.0)); }}"
                ),
            );
        }
        Stage::Detail => {
            text = replace_function(
                &text,
                "denoise_sample",
                &load.replace("lens_linear_sample", "denoise_sample"),
            );
            let end = text.find("    // 선택한 외관 곡선은").unwrap();
            let begin = text.find("fn main(").unwrap();
            let main = format!(
                "{}    textureStore(output, vec2<i32>(gid.xy), vec4<f32>(srgb_linear, 1.0));\n}}",
                &text[begin..end]
            );
            let main = main.replace("vec4<f32>(0.0, 0.0, 0.0, 1.0)", "vec4<f32>(0.0)");
            text = replace_function(&text, "main", &main);
        }
        Stage::Tone => {
            let begin = text.find("fn main(").unwrap();
            let end = text.find("    // 선택한 외관 곡선은").unwrap();
            text.replace_range(begin..end, "fn main(@builtin(global_invocation_id) gid: vec3<u32>) {\n if any(gid.xy >= params.tile_size) { return; }\n let prepared = textureLoad(prior, vec2<i32>(gid.xy),0);\n if prepared.a == 0.0 { textureStore(output, vec2<i32>(gid.xy + detail.offset), vec4<f32>(0.0,0.0,0.0,1.0)); return; }\n var srgb_linear = prepared.rgb;\n");
            text = text.replace(
                "vec2<i32>(i32(gid.x), i32(gid.y)), out_color",
                "vec2<i32>(gid.xy + detail.offset), out_color",
            );
        }
    }
    if format == wgpu::TextureFormat::Rgba32Float {
        text = text.replace("rgba8unorm", "rgba32float");
        if matches!(stage, Stage::Tone) {
            for c in ["r", "g", "b"] {
                text = text.replace(
                    &format!("linear_to_srgb(srgb_linear.{c})"),
                    &format!("srgb_linear.{c}"),
                );
            }
        }
    }
    text
}

/// DXC는 모듈 label을 입력 파일 인자로 사용하므로 메모리 WGSL에는 파일 이름을 전달하지 않는다.
/// 사람이 읽는 한글 단계명은 로그와 파이프라인 label에만 유지한다.
fn shader_descriptor(
    stage: Stage,
    format: wgpu::TextureFormat,
) -> wgpu::ShaderModuleDescriptor<'static> {
    wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source(stage, format).into()),
    }
}

struct Pass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    prior_layout: wgpu::BindGroupLayout,
}

impl Pass {
    /// 명시적 공통 바인딩을 사용해 각 단계의 미사용 리소스 최적화와 호출 인터페이스를 분리한다.
    fn new(ctx: &GpuContext, stage: Stage, format: wgpu::TextureFormat, label: &str) -> Self {
        let device = ctx.device();
        let started = std::time::Instant::now();
        println!("GPU 단계 준비: {label}");
        let mut entries = Vec::new();
        for binding in 0..5 {
            let ty = match binding {
                0 => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                1 | 2 => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                3 => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                _ => wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
            };
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty,
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        });
        let prior_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("detail prior"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[&layout, &prior_layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(shader_descriptor(stage, format));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        println!(
            "GPU 단계 완료: {label} ({:.3}s)",
            started.elapsed().as_secs_f64()
        );
        Self {
            pipeline,
            layout,
            prior_layout,
        }
    }

    /// 한 작업의 별도 유니폼을 바인딩하고 패스 경계로 storage→sampled 가시성을 보장한다.
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        targets: &DevelopTargets,
        target: &TileTarget,
        uniform: &wgpu::Buffer,
        region: Tile,
        offset: [u32; 2],
        prior: &wgpu::Texture,
        output: &wgpu::Texture,
        size: [u32; 2],
    ) {
        let detail = [
            region.x,
            region.y,
            region.width,
            region.height,
            offset[0],
            offset[1],
            0,
            0,
        ];
        let detail_buffer = create_init_buffer(
            ctx.device(),
            "detail coordinates",
            bytemuck_u32(&detail),
            wgpu::BufferUsages::UNIFORM,
        );
        let sensor = target.sensor.create_view(&Default::default());
        let destination = output.create_view(&Default::default());
        let prior = prior.create_view(&Default::default());
        let group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("detail resources"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: targets._cfa.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: targets._black.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&sensor),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&destination),
                },
            ],
        });
        let input = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("detail input"),
            layout: &self.prior_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&prior),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: detail_buffer.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("detail stage"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_bind_group(1, &input, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}

/// 작업 영역과 중간 의존성. 출력 톤은 준비된 결과의 키에 포함하지 않는다.
struct Entry {
    index: usize,
    tile: Tile,
    region: Tile,
    key: DevelopParams,
    linear: Option<wgpu::Texture>,
    denoised: Option<wgpu::Texture>,
    prepared: wgpu::Texture,
}
impl Entry {
    /// 텍스처 논리 바이트만 합산한다. 드라이버 RSS와 구분한다.
    fn bytes(&self) -> u64 {
        self.tile.pixel_count() * 16
            + self.region.pixel_count()
                * 16
                * (u64::from(self.linear.is_some()) + u64::from(self.denoised.is_some()))
    }
}
#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Entry>,
    pub(super) hits: u64,
    pub(super) misses: u64,
    dispatches: [u64; 4],
    prefer_linear: bool,
    last_key: Option<DevelopParams>,
}
impl Cache {
    /// 현재 보관한 중간 결과의 논리 바이트 합계.
    pub(super) fn bytes(&self) -> u64 {
        self.entries.iter().map(Entry::bytes).sum()
    }
    /// 큰 원본 작업면을 먼저 버리고 작은 준비 결과는 가능한 오래 보존한다.
    fn reserve(&mut self, needed: u64) -> Result<(), GpuError> {
        if needed > CACHE_BYTES {
            return Err(GpuError::DeviceUnavailable(
                "디테일 작업 영역이 384MiB 예산을 넘습니다.".into(),
            ));
        }
        for preferred in [false, true] {
            for index in 0..self.entries.len() {
                if self.bytes() + needed <= CACHE_BYTES {
                    break;
                }
                let entry = &mut self.entries[index];
                if self.prefer_linear == preferred {
                    entry.linear = None;
                } else {
                    entry.denoised = None;
                }
            }
        }
        while self.bytes() + needed > CACHE_BYTES {
            self.entries.pop_front();
        }
        Ok(())
    }
}

/// 톤/출력만 달라져도 선행 단계를 재사용할 수 있도록 키를 정규화한다.
fn detail_key(p: DevelopParams) -> DevelopParams {
    DevelopParams {
        wb_adjust: p.wb_adjust,
        lens: p.lens,
        denoise: p.denoise,
        sharpen: p.sharpen,
        scale: p.scale.max(1),
        ..Default::default()
    }
}
/// 선명화/노이즈 변경으로 원본 선형 결과까지 무효화하지 않는다.
fn linear_key(mut p: DevelopParams) -> DevelopParams {
    p.denoise = Default::default();
    p.sharpen = Default::default();
    p
}
/// 선명화 변경으로 노이즈 결과까지 무효화하지 않는다.
fn denoise_key(mut p: DevelopParams) -> DevelopParams {
    p.sharpen = Default::default();
    p
}

/// 최대 1024 원본 영역에 들어갈 때까지 출력 타일을 분할한다. 센서 좌표와 출력 오프셋을 보존한다.
fn chunks(meta: &RawMetadata, p: DevelopParams, tile: Tile) -> Result<Vec<(Tile, Tile)>, GpuError> {
    let mut pending = vec![tile];
    let mut out = Vec::new();
    while let Some(t) = pending.pop() {
        let raw = if p.lens.is_identity() {
            Tile {
                x: t.x,
                y: t.y,
                width: t.width.saturating_mul(p.scale.max(1)),
                height: t.height.saturating_mul(p.scale.max(1)),
            }
        } else {
            lens_region(meta, p, t)?
        };
        let a = meta.active_area;
        let x = raw.x.saturating_sub(4).max(a.left);
        let y = raw.y.saturating_sub(4).max(a.top);
        let right = raw
            .x
            .saturating_add(raw.width)
            .saturating_add(4)
            .min(a.left + a.width);
        let bottom = raw
            .y
            .saturating_add(raw.height)
            .saturating_add(4)
            .min(a.top + a.height);
        let r = Tile {
            x,
            y,
            width: right.saturating_sub(x).max(1),
            height: bottom.saturating_sub(y).max(1),
        };
        if r.width <= EDGE && r.height <= EDGE {
            out.push((t, r));
            continue;
        }
        if t.width <= 1 && t.height <= 1 {
            return Err(GpuError::DeviceUnavailable(
                "디테일 원본 영역을 제한된 타일로 나눌 수 없습니다.".into(),
            ));
        }
        if t.width >= t.height && t.width > 1 {
            let left = t.width / 2;
            pending.push(Tile {
                x: t.x + left * p.scale.max(1),
                width: t.width - left,
                ..t
            });
            pending.push(Tile { width: left, ..t });
        } else {
            let top = t.height / 2;
            pending.push(Tile {
                y: t.y + top * p.scale.max(1),
                height: t.height - top,
                ..t
            });
            pending.push(Tile { height: top, ..t });
        }
    }
    Ok(out)
}

/// 전체 준비량과 캐시 상한 중 작은 값을 할당 전 예산에 사용한다.
pub(super) fn memory_estimate(
    meta: &RawMetadata,
    tiles: &[Tile],
    p: DevelopParams,
) -> Result<u64, GpuError> {
    if p.denoise.is_identity() && p.sharpen.is_identity() {
        return Ok(0);
    }
    let mut bytes = 0u64;
    for tile in tiles {
        for (part, region) in chunks(meta, p, *tile)? {
            bytes = bytes.saturating_add(part.pixel_count() * 16 + region.pixel_count() * 32);
        }
    }
    Ok(bytes.min(CACHE_BYTES))
}

/// RGBA32Float 작업면. 포맷 변환·필터링 없이 값 그대로 다음 단계가 읽는다.
fn texture(ctx: &GpuContext, width: u32, height: u32) -> wgpu::Texture {
    ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("detail linear tile"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

pub(super) struct Pipeline {
    linear: Pass,
    denoise: Pass,
    detail: Pass,
    tone: Pass,
    dummy: wgpu::Texture,
}
impl Pipeline {
    /// 단계별 컴파일 시간을 출력한다. Dx12도 같은 작은 컴파일 단위를 사용한다.
    pub(super) fn new(ctx: &GpuContext, format: wgpu::TextureFormat) -> Self {
        Self {
            linear: Pass::new(
                ctx,
                Stage::Linear,
                wgpu::TextureFormat::Rgba32Float,
                "원본 선형",
            ),
            denoise: Pass::new(
                ctx,
                Stage::Denoise,
                wgpu::TextureFormat::Rgba32Float,
                "노이즈 감소",
            ),
            detail: Pass::new(
                ctx,
                Stage::Detail,
                wgpu::TextureFormat::Rgba32Float,
                "선명화·렌즈",
            ),
            tone: Pass::new(ctx, Stage::Tone, format, "톤·출력"),
            dummy: texture(ctx, 1, 1),
        }
    }

    /// 제한된 타일마다 제출·완료 후 캐시를 공개한다. 실패한 결과는 재사용하지 않는다.
    pub(super) fn render(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        p: DevelopParams,
        targets: &DevelopTargets,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), GpuError> {
        let mut cache = targets
            .detail_cache
            .lock()
            .map_err(|_| GpuError::DeviceUnavailable("디테일 캐시 잠금 오류".into()))?;
        let key = detail_key(p);
        if let Some(previous) = cache.last_key {
            if previous.denoise != key.denoise {
                cache.prefer_linear = true;
            } else if previous.sharpen != key.sharpen {
                cache.prefer_linear = false;
            }
        }
        for (index, target) in targets.tiles.iter().enumerate() {
            for (tile, region) in chunks(meta, p, target.tile)? {
                if cancelled() {
                    return Err(GpuError::DeviceUnavailable("현상 취소됨".into()));
                }
                // CFA 반경 4가 준비된 센서 업로드에 포함되는지 패스 실행 전에 확인한다.
                let left = region.x.saturating_sub(4);
                let top = region.y.saturating_sub(4);
                let right = (region.x + region.width + 4).min(meta.sensor_width);
                let bottom = (region.y + region.height + 4).min(meta.sensor_height);
                if left < target.source_origin.0
                    || top < target.source_origin.1
                    || right > target.source_origin.0 + target.source_size.0
                    || bottom > target.source_origin.1 + target.source_size.1
                {
                    return Err(GpuError::DeviceUnavailable(
                        "디테일 센서 영역을 다시 준비해야 합니다.".into(),
                    ));
                }
                let position = cache
                    .entries
                    .iter()
                    .position(|e| e.index == index && e.tile == tile && e.region == region);
                let old = position.and_then(|i| cache.entries.remove(i));
                let ready = old.as_ref().is_some_and(|e| e.key == key);
                let keep_linear = old
                    .as_ref()
                    .is_some_and(|e| linear_key(e.key) == linear_key(key));
                let keep_denoise = old
                    .as_ref()
                    .is_some_and(|e| denoise_key(e.key) == denoise_key(key));
                let mut entry = if let Some(e) = old {
                    e
                } else {
                    cache.reserve(region.pixel_count() * 32 + tile.pixel_count() * 16)?;
                    Entry {
                        index,
                        tile,
                        region,
                        key,
                        linear: None,
                        denoised: None,
                        prepared: texture(ctx, tile.width, tile.height),
                    }
                };
                if !ready {
                    cache.misses += 1;
                    if !keep_linear {
                        entry.linear = None;
                    }
                    if !keep_denoise {
                        entry.denoised = None;
                    }
                    cache.reserve(if entry.denoised.is_some() {
                        entry.bytes()
                    } else {
                        region.pixel_count() * 32 + tile.pixel_count() * 16
                    })?;
                } else {
                    cache.hits += 1;
                }
                let mut params = build_shader_params(meta, targets, target, p);
                params.tile_origin = [tile.x, tile.y];
                params.tile_size = [tile.width, tile.height];
                let uniform = create_init_buffer(
                    ctx.device(),
                    "detail params",
                    as_bytes(&params),
                    wgpu::BufferUsages::UNIFORM,
                );
                let mut encoder =
                    ctx.device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("detail tile"),
                        });
                if !ready {
                    if entry.linear.is_none() && entry.denoised.is_none() {
                        cache.dispatches[0] += 1;
                        let output = texture(ctx, region.width, region.height);
                        self.linear.encode(
                            ctx,
                            &mut encoder,
                            targets,
                            target,
                            &uniform,
                            region,
                            [0, 0],
                            &self.dummy,
                            &output,
                            [region.width, region.height],
                        );
                        entry.linear = Some(output);
                    }
                    if entry.denoised.is_none() {
                        cache.dispatches[1] += 1;
                        let output = texture(ctx, region.width, region.height);
                        self.denoise.encode(
                            ctx,
                            &mut encoder,
                            targets,
                            target,
                            &uniform,
                            region,
                            [0, 0],
                            entry.linear.as_ref().unwrap(),
                            &output,
                            [region.width, region.height],
                        );
                        entry.denoised = Some(output);
                    }
                    cache.dispatches[2] += 1;
                    self.detail.encode(
                        ctx,
                        &mut encoder,
                        targets,
                        target,
                        &uniform,
                        region,
                        [0, 0],
                        entry.denoised.as_ref().unwrap(),
                        &entry.prepared,
                        [tile.width, tile.height],
                    );
                }
                let offset = [
                    (tile.x - target.tile.x) / p.scale.max(1),
                    (tile.y - target.tile.y) / p.scale.max(1),
                ];
                cache.dispatches[3] += 1;
                self.tone.encode(
                    ctx,
                    &mut encoder,
                    targets,
                    target,
                    &uniform,
                    region,
                    offset,
                    &entry.prepared,
                    &target.output,
                    [tile.width, tile.height],
                );
                ctx.queue().submit(Some(encoder.finish()));
                ctx.device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    })
                    .map_err(|e| {
                        GpuError::DeviceUnavailable(format!("디테일 GPU 대기 실패: {e:?}"))
                    })?;
                entry.key = key;
                cache.entries.push_back(entry);
            }
        }
        cache.last_key = Some(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::{
        denoise::Denoise,
        raw_frame::{ActiveArea, BlackLevel, ColorCalibration},
        sharpen::Sharpen,
    };

    /// 116의 기준선으로 현재 의존성 캐시와 매번 재계산을 같은 GPU/픽셀에서 비교한다.
    #[test]
    #[ignore = "로드맵116 release 의존성 캐시 측정; Windows/Tauri 실측과 별개"]
    fn dependency_cache_decision_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = fixture(769, 513);
        let tile = Tile {
            x: 0,
            y: 0,
            width: 769,
            height: 513,
        };
        let mut targets = Vec::new();
        for _ in 0..2 {
            let upload = pipeline.upload(&ctx, &frame, tile, 1).unwrap();
            targets.push(
                pipeline
                    .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                    .unwrap(),
            );
        }
        let mut times = [Vec::new(), Vec::new()];
        let mut recomputed = [0_u64; 4];
        for step in 0..25 {
            let params = DevelopParams {
                denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
                sharpen: Sharpen::new([0.7, 2., 0.]).unwrap(),
                exposure_ev: step as f32 * 0.01,
                ..Default::default()
            };
            targets[0].clear_detail_cache();
            // 교대 순서로 실행하여 항상 두 번째 경로가 유리한 측정 편향을 줄인다.
            for index in [step % 2, 1 - step % 2] {
                let start = std::time::Instant::now();
                pipeline
                    .render_frame(&ctx, &frame.metadata, params, &targets[index])
                    .unwrap();
                ctx.device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    })
                    .unwrap();
                if step > 0 {
                    times[index].push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            let runs = targets[0].detail_cache.lock().unwrap().dispatches;
            assert_eq!(runs, [1; 4]);
            for (total, count) in recomputed.iter_mut().zip(runs) {
                *total += count;
            }
            let a = pipeline.read_frame(&ctx, &targets[0]).unwrap();
            let b = pipeline.read_frame(&ctx, &targets[1]).unwrap();
            assert_eq!(a, b, "step {step}");
        }
        let cache = targets[1].detail_cache.lock().unwrap();
        assert_eq!(cache.dispatches, [1, 1, 1, 25]);
        for (index, values) in times.iter_mut().enumerate() {
            values.sort_by(f64::total_cmp);
            println!(
                "dependency-cache mode={} samples={} p50_ms={:.3} p95_ms={:.3} cache_bytes={} dispatches={:?}",
                if index == 0 { "recompute" } else { "reuse" },
                values.len(),
                values[11],
                values[22],
                cache.bytes(),
                if index == 0 {
                    recomputed
                } else {
                    cache.dispatches
                }
            );
        }
    }

    /// 시험용 노이즈 셰이더만 교체하며 제품 파이프라인과 같은 바인딩/출력 형식을 유지한다.
    fn candidate_pipeline(ctx: &GpuContext, replacement: &str) -> DevelopPipeline {
        let pipeline = DevelopPipeline::new_linear(ctx);
        let mut stages = Pipeline::new(ctx, wgpu::TextureFormat::Rgba32Float);
        let text = source(Stage::Denoise, wgpu::TextureFormat::Rgba32Float).replace(
            "let sample = lens_linear_sample(u32(pos.y), u32(pos.x));",
            replacement,
        );
        let shader = ctx
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(text.into()),
            });
        let layout = ctx
            .device()
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("denoise candidate"),
                bind_group_layouts: &[&stages.denoise.layout, &stages.denoise.prior_layout],
                push_constant_ranges: &[],
            });
        stages.denoise.pipeline =
            ctx.device()
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("denoise candidate"),
                    layout: Some(&layout),
                    module: &shader,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    cache: None,
                });
        assert!(pipeline.detail.set(stages).is_ok());
        pipeline
    }

    /// 동일 12MP/float 픽셀에서 중심 재사용 후보의 품질과 교대 실행 p95를 비교한다.
    #[test]
    #[ignore = "release 노이즈 후보 산술/패스 비교"]
    fn denoise_center_reuse_candidate_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let frame = fixture(4096, 3072);
        let baseline = DevelopPipeline::new_linear(&ctx);
        let candidate = candidate_pipeline(
            &ctx,
            "var sample = center; if dx != 0 || dy != 0 { sample = lens_linear_sample(u32(pos.y), u32(pos.x)); }",
        );
        let tile = Tile {
            x: 0,
            y: 0,
            width: 1024,
            height: 768,
        };
        let mut targets = Vec::new();
        for pipeline in [&baseline, &candidate] {
            let upload = pipeline.upload(&ctx, &frame, tile, 4).unwrap();
            targets.push(
                pipeline
                    .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                    .unwrap(),
            );
        }
        let mut timings = [Vec::new(), Vec::new()];
        let mut max_diff = 0.0_f32;
        for step in 0..24 {
            let params = DevelopParams {
                scale: 4,
                denoise: Denoise::new([0.4 + (step % 2) as f32 * 0.01, 0.3, 0.6]).unwrap(),
                ..Default::default()
            };
            for index in if step % 2 == 0 { [0, 1] } else { [1, 0] } {
                let pipeline = [&baseline, &candidate][index];
                let started = std::time::Instant::now();
                pipeline
                    .render_frame(&ctx, &frame.metadata, params, &targets[index])
                    .unwrap();
                if step >= 4 {
                    timings[index].push(started.elapsed().as_secs_f64() * 1000.);
                }
            }
            let a = baseline.read_frame(&ctx, &targets[0]).unwrap().concat();
            let b = candidate.read_frame(&ctx, &targets[1]).unwrap().concat();
            for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
                max_diff = max_diff.max((f32::from_le_bytes(*a) - f32::from_le_bytes(*b)).abs());
            }
        }
        for values in &mut timings {
            values.sort_by(f64::total_cmp);
        }
        println!(
            "denoise_candidate synthetic=4096x3072 output=1024x768 float_max_diff={max_diff} baseline_p50_ms={:.3} candidate_p50_ms={:.3} baseline_p95_ms={:.3} candidate_p95_ms={:.3}",
            timings[0][10], timings[1][10], timings[0][18], timings[1][18]
        );
        assert_eq!(
            max_diff, 0.0,
            "같은 품질 후보는 float 원본 일치를 유지해야 함"
        );
    }

    /// 두 표시 타일이 공유하는 1×1 placeholder를 한 번만 계상한다.
    #[test]
    fn display_snapshot_accounts_for_shared_placeholder_once() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = fixture(16, 8);
        let tiles = [
            Tile {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            Tile {
                x: 8,
                y: 0,
                width: 8,
                height: 8,
            },
        ];
        let uploads = tiles
            .iter()
            .map(|tile| pipeline.upload(&ctx, &frame, *tile, 1).unwrap())
            .collect::<Vec<_>>();
        let targets = pipeline
            .create_targets(&ctx, &frame.metadata, &tiles, &uploads)
            .unwrap();
        let snapshot = pipeline.snapshot_targets(&ctx, &targets).unwrap();
        assert_eq!(snapshot.tile_count(), 2);
        assert_eq!(snapshot.output_byte_size(), 512);
        assert_eq!(snapshot.resident_byte_size(), 514);
    }

    /// 네 단계/두 출력 형식 모두 DXC 파일 인자가 없고 기존 WGSL이 그대로 전달되어야 한다.
    #[test]
    fn memory_shaders_do_not_pass_stage_names_as_dxc_input_files() {
        for stage in [Stage::Linear, Stage::Denoise, Stage::Detail, Stage::Tone] {
            for format in [
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureFormat::Rgba32Float,
            ] {
                let descriptor = shader_descriptor(stage, format);
                assert!(
                    descriptor.label.is_none(),
                    "DXC 입력 파일로 해석할 단계명을 전달하면 안 된다"
                );
                let wgpu::ShaderSource::Wgsl(text) = descriptor.source else {
                    panic!("WGSL 입력 유지")
                };
                assert_eq!(text, source(stage, format));
            }
        }
    }

    /// 독립적으로 재현 가능한 센서·색 경계/잡음 합성 입력을 생성한다.
    fn fixture(width: u32, height: u32) -> RawFrame {
        let metadata = RawMetadata {
            make: "Test".into(),
            model: "detail".into(),
            orientation: photo_core::orientation::Orientation::NORMAL,
            sensor_width: width,
            sensor_height: height,
            active_area: ActiveArea {
                left: 0,
                top: 0,
                width,
                height,
            },
            cfa: CfaPattern::Bayer([
                CfaColor::Red,
                CfaColor::Green,
                CfaColor::Green,
                CfaColor::Blue,
            ]),
            colors: 3,
            black_level: BlackLevel::uniform(0, [0; 4]),
            white_level: 65535,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [1.; 4],
                reference_multipliers: [1.; 4],
                rgb_from_camera: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            },
            thumbnail: None,
        };
        let data = (0..width * height)
            .map(|i| (4000 + (i * 7919) % 45000) as u16)
            .collect();
        RawFrame::new(metadata, data, width).unwrap()
    }

    /// 동결한 이전 셰이더와 단계 분리 RGBA8/f32 출력을 동일 장치에서 대조한다.
    #[test]
    fn legacy_pixels_and_dependency_cache_match() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let frame = fixture(41, 37);
        for linear in [false, true] {
            let old = DevelopPipeline::legacy(&ctx, linear);
            let new = DevelopPipeline::with_output(&ctx, linear);
            for scale in [1, 2, 3] {
                let tile = Tile {
                    x: 0,
                    y: 0,
                    width: 41 / scale,
                    height: 37 / scale,
                };
                let upload = new.upload(&ctx, &frame, tile, scale).unwrap();
                let targets = new
                    .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                    .unwrap();
                let old_upload = old.upload(&ctx, &frame, tile, scale).unwrap();
                let old_targets = old
                    .create_targets(&ctx, &frame.metadata, &[tile], &[old_upload])
                    .unwrap();
                let mut params = DevelopParams {
                    scale,
                    denoise: Denoise::new([0.6, 0.7, 0.3]).unwrap(),
                    sharpen: Sharpen::new([1.4, 3., 0.01]).unwrap(),
                    ..Default::default()
                };
                for step in 0..6 {
                    match step {
                        1 => params.exposure_ev = 0.25,
                        2 => params.sharpen = Sharpen::new([0.7, 2., 0.]).unwrap(),
                        3 => params.denoise = Denoise::new([0.2, 0.3, 0.8]).unwrap(),
                        4 => params.wb_adjust = [1.1, 1., 0.9, 1.],
                        5 => {
                            params.denoise = Default::default();
                            params.sharpen = Default::default();
                        }
                        _ => {}
                    }
                    old.render_direct(&ctx, &frame.metadata, params, &old_targets)
                        .unwrap();
                    new.render_frame(&ctx, &frame.metadata, params, &targets)
                        .unwrap();
                    let expected = [
                        [1, 1, 1, 1],
                        [1, 1, 1, 2],
                        [1, 1, 2, 3],
                        [1, 2, 3, 4],
                        [2, 3, 4, 5],
                        [2, 3, 4, 5],
                    ][step];
                    assert_eq!(targets.detail_cache.lock().unwrap().dispatches, expected);
                    let a = old.read_frame(&ctx, &old_targets).unwrap().remove(0);
                    let b = new.read_frame(&ctx, &targets).unwrap().remove(0);
                    if linear {
                        let max = a
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .zip(b.as_chunks::<4>().0.iter())
                            .map(|(a, b)| (f32::from_le_bytes(*a) - f32::from_le_bytes(*b)).abs())
                            .fold(0.0_f32, f32::max);
                        assert!(max <= 2e-5, "linear scale={scale} step={step} max={max}");
                    } else {
                        let max = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                        assert!(
                            max <= if step == 5 { 0 } else { 1 },
                            "RGBA8 scale={scale} step={step} max={max}"
                        );
                    }
                }
                let cache = targets.detail_cache.lock().unwrap();
                assert!(cache.hits >= 1);
                assert!(cache.bytes() <= CACHE_BYTES);
            }
        }
    }

    /// 대형 원본도 작업면 상한과 출력 화소 수를 유지한다.
    #[test]
    fn bounded_chunks_cover_native_and_preview() {
        let frame = fixture(2049, 19);
        for scale in [1, 2, 17] {
            let p = DevelopParams {
                scale,
                ..Default::default()
            };
            let tile = Tile {
                x: 0,
                y: 0,
                width: 2049 / scale,
                height: (19 / scale).max(1),
            };
            let parts = chunks(&frame.metadata, p, tile).unwrap();
            assert_eq!(
                parts.iter().map(|(t, _)| t.pixel_count()).sum::<u64>(),
                tile.pixel_count()
            );
            assert!(
                parts
                    .iter()
                    .all(|(_, r)| r.width <= EDGE && r.height <= EDGE)
            );
        }
        assert!(Cache::default().reserve(CACHE_BYTES + 1).is_err());
    }
    /// 하위 타일 사이 취소는 결과를 반환하지 않으며 다음 요청은 캐시를 안전하게 재사용한다.
    #[test]
    fn split_boundaries_cancel_and_resume_match_legacy() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let frame = fixture(2051, 21);
        let old = DevelopPipeline::legacy(&ctx, false);
        let new = DevelopPipeline::new(&ctx);
        let p = DevelopParams {
            denoise: Denoise::new([0.5, 0.4, 0.7]).unwrap(),
            sharpen: Sharpen::new([1.5, 3., 0.]).unwrap(),
            ..Default::default()
        };
        let tile = Tile {
            x: 0,
            y: 0,
            width: 2051,
            height: 21,
        };
        let upload = new.upload(&ctx, &frame, tile, 1).unwrap();
        let targets = new
            .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
            .unwrap();
        let mut changed = frame.metadata.clone();
        changed.color.camera_multipliers[0] = 1.1;
        assert!(
            new.render_frame(&ctx, &changed, p, &targets)
                .unwrap_err()
                .to_string()
                .contains("메타데이터")
        );
        let calls = std::cell::Cell::new(0);
        let cancelled = || {
            let n = calls.get();
            calls.set(n + 1);
            n >= 2
        };
        assert!(
            new.render_frame_cancellable(&ctx, &frame.metadata, p, &targets, &cancelled)
                .unwrap_err()
                .to_string()
                .contains("취소")
        );
        assert!(targets.detail_cache.lock().unwrap().entries.len() < 3);
        new.render_frame(&ctx, &frame.metadata, p, &targets)
            .unwrap();
        let old_upload = old.upload(&ctx, &frame, tile, 1).unwrap();
        let old_targets = old
            .create_targets(&ctx, &frame.metadata, &[tile], &[old_upload])
            .unwrap();
        old.render_direct(&ctx, &frame.metadata, p, &old_targets)
            .unwrap();
        let reference = old.read_frame(&ctx, &old_targets).unwrap().remove(0);
        let actual = new.read_frame(&ctx, &targets).unwrap().remove(0);
        assert!(
            reference
                .iter()
                .zip(actual)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
        assert!(targets.detail_cache_byte_size() <= CACHE_BYTES);
        let mut cache = targets.detail_cache.lock().unwrap();
        cache.reserve(CACHE_BYTES).unwrap();
        assert_eq!(cache.bytes(), 0);
        drop(cache);
        new.render_frame(&ctx, &frame.metadata, p, &targets)
            .unwrap();
        let actual = new.read_frame(&ctx, &targets).unwrap().remove(0);
        assert!(
            reference
                .iter()
                .zip(actual)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
    }
}
