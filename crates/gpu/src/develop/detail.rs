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

/// 희소 배치의 좌표 함수. 표본 원점·배율은 현재 작업 영역의 현상 파라미터를 따른다.
/// 블록 되찾기는 원본 좌표가 아니라 호출 중인 표본(`sparse_index`, 기준 `sparse_sample`)으로
/// 한다. 렌즈 보정의 쌍선형 표본 위치는 배율 격자에 있지 않고 블록이 겹칠 수 있기 때문이다.
const SPARSE_WGSL: &str = "
var<private> sparse_index: vec2<i32>;
var<private> sparse_sample: vec2<i32>;
// 출력 표본 i의 기준 원본 위치. 렌즈가 켜지면 main과 같은 산술로 쌍선형 네 위치의 low를 낸다.
fn sparse_anchor(i: vec2<u32>) -> vec2<u32> {
    if params.lens_geometry.w == 0.0 { return params.tile_origin + i * params.scale; }
    let dims = vec2<f32>(params.active_area.zw);
    let output_size = max(params.active_area.zw / params.scale, vec2<u32>(1u));
    let index = (params.tile_origin - params.active_area.xy) / params.scale + i;
    let q = (vec2<f32>(index) + vec2<f32>(0.5)) / vec2<f32>(output_size);
    let center = params.lens_geometry.yz;
    var p = q;
    if params.lens_geometry.x != 0.0 {
        p = center + (q - center) * (1.0 + params.lens_geometry.x * lens_radius_squared(q));
    }
    let pixel = clamp(p * dims - vec2<f32>(0.5), vec2<f32>(0.0), dims - vec2<f32>(1.0));
    return params.active_area.xy + vec2<u32>(floor(pixel));
}
// 희소 텍셀 gid가 담는 원본 좌표: 표본 i의 블록 안 a번째(-off 기준), 활성 영역에 복제 고정.
// 이 호출이 계산하는 표본을 기록해 이전 단계 되찾기에 쓴다.
fn sparse_position(gid: vec2<u32>, k: u32, off: u32) -> vec2<u32> {
    let i = gid / vec2<u32>(k);
    let a = gid % vec2<u32>(k);
    let s = vec2<i32>(sparse_anchor(i));
    sparse_index = vec2<i32>(i);
    sparse_sample = s;
    let lo = vec2<i32>(params.active_area.xy);
    let hi = vec2<i32>(params.active_area.xy + params.active_area.zw - vec2<u32>(1u));
    return vec2<u32>(clamp(s + vec2<i32>(a) - vec2<i32>(i32(off)), lo, hi));
}
// 원본 좌표를 현재 표본 블록의 텍셀로 되돌린다. 좌표는 기준에서 -off..k-1-off 안이 전제다.
fn sparse_texel(row: u32, col: u32, k: u32, off: u32) -> vec2<i32> {
    let p = vec2<i32>(vec2<u32>(col, row));
    return sparse_index * i32(k) + (p - sparse_sample) + vec2<i32>(i32(off));
}
";

/// 희소 배치 halo. 표본 블록(선형 2h+1, 렌즈 켬이면 쌍선형 이웃까지 2h+2)이 배율보다
/// 작아 계산 이득이 있을 때만 쓴다. h는 노이즈 3×3 반경1과 선명화 반경의 합이다.
/// 0이면 원본 전체를 계산하는 조밀 배치다.
pub(super) fn sparse_halo(p: DevelopParams) -> u32 {
    #[cfg(test)]
    if FORCE_DENSE.with(std::cell::Cell::get) {
        return 0;
    }
    let sharpen = if p.sharpen.is_identity() {
        0
    } else {
        p.sharpen.values()[1] as u32
    };
    let halo = 1 + sharpen;
    if 2 * halo + 1 + sparse_lens(p) < p.scale.max(1) {
        halo
    } else {
        0
    }
}

/// 렌즈 보정이 켜져 쌍선형 네 위치를 읽으면 1(블록 한 변이 1 늘어난다).
fn sparse_lens(p: DevelopParams) -> u32 {
    u32::from(!p.lens.is_identity())
}

/// 셰이더에 넘기는 배치 `[h, 렌즈]`. 조밀 배치는 `[0, 0]`이다.
fn sparse_layout(p: DevelopParams) -> [u32; 2] {
    match sparse_halo(p) {
        0 => [0, 0],
        h => [h, sparse_lens(p)],
    }
}

#[cfg(test)]
thread_local! {
    /// 검사에서 같은 입력을 조밀 배치로 다시 계산해 희소 배치와 바이트 대조한다.
    static FORCE_DENSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 한 작업 영역의 선형·노이즈 작업면 크기. 희소 배치는 출력 표본 수에 비례한다.
fn surface_sizes(p: DevelopParams, tile: Tile, region: Tile) -> [(u32, u32); 2] {
    match sparse_halo(p) {
        0 => [(region.width, region.height); 2],
        h => {
            let (kl, kd) = (2 * h + 1 + sparse_lens(p), 2 * h - 1 + sparse_lens(p));
            [
                (kl * tile.width, kl * tile.height),
                (kd * tile.width, kd * tile.height),
            ]
        }
    }
}

/// 새 작업 영역에 필요한 논리 바이트(선형·노이즈·준비 결과 RGBA32Float).
fn fresh_bytes(p: DevelopParams, tile: Tile, region: Tile) -> u64 {
    let [(lw, lh), (dw, dh)] = surface_sizes(p, tile, region);
    (u64::from(lw) * u64::from(lh) + u64::from(dw) * u64::from(dh)) * 16 + tile.pixel_count() * 16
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
    // detail.pad.x = 희소 halo h(0이면 조밀). 희소 배치는 출력 표본마다 원본 이웃 블록을
    // 모은다: 선형은 K=2h+1, 노이즈는 2h-1 한 변. 블록끼리 겹치지 않으므로(K<배율)
    // 원본 좌표에서 가장 가까운 표본으로 블록을 되찾는다. ADR-0115.
    text.push_str("\nstruct DetailParams { origin: vec2<u32>, size: vec2<u32>, offset: vec2<u32>, pad: vec2<u32>, }\n@group(1) @binding(0) var prior: texture_2d<f32>;\n@group(1) @binding(1) var<uniform> detail: DetailParams;\n");
    text.push_str(SPARSE_WGSL);
    // 조밀 배치는 작업 영역 원점 기준, 희소 배치는 표본 블록 기준으로 이전 단계를 읽는다.
    let load = |name: &str, k: &str, off: &str| {
        format!(
            "fn {name}(row: u32, col: u32) -> vec3<f32> {{ if detail.pad.x > 0u {{ return textureLoad(prior, sparse_texel(row, col, {k}, {off}), 0).rgb; }} return textureLoad(prior, vec2<i32>(vec2<u32>(col,row)-detail.origin), 0).rgb; }}"
        )
    };
    match stage {
        Stage::Linear | Stage::Denoise => {
            if matches!(stage, Stage::Denoise) {
                // 선형 작업면은 WB 전 카메라 RGB다. 이웃을 읽을 때 직접 경로와 같은 산술로
                // WB·색 변환·비네팅을 적용한다(ADR-0123).
                text = replace_function(
                    &text,
                    "lens_linear_sample",
                    &load(
                        "lens_camera_texel",
                        "2u*detail.pad.x+1u+detail.pad.y",
                        "detail.pad.x",
                    ),
                );
                text.push_str("\nfn lens_linear_sample(row: u32, col: u32) -> vec3<f32> { return camera_to_linear(lens_camera_texel(row, col), row, col); }\n");
            }
            let (call, k, off) = if matches!(stage, Stage::Linear) {
                (
                    "camera_sample",
                    "2u*detail.pad.x+1u+detail.pad.y",
                    "detail.pad.x",
                )
            } else {
                (
                    "denoise_sample",
                    "2u*detail.pad.x-1u+detail.pad.y",
                    "detail.pad.x-1u",
                )
            };
            text = replace_function(
                &text,
                "main",
                &format!(
                    "fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{ if any(gid.xy >= detail.size) {{ return; }} var pos = detail.origin + gid.xy; if detail.pad.x > 0u {{ pos = sparse_position(gid.xy, {k}, {off}); }} textureStore(output, vec2<i32>(gid.xy), vec4<f32>({call}(pos.y,pos.x),1.0)); }}"
                ),
            );
        }
        Stage::Detail => {
            text = replace_function(
                &text,
                "denoise_sample",
                &load(
                    "denoise_sample",
                    "2u*detail.pad.x-1u+detail.pad.y",
                    "detail.pad.x-1u",
                ),
            );
            let end = text.find("    // 선택한 외관 곡선은").unwrap();
            let begin = text.find("fn main(").unwrap();
            let main = format!(
                "{}    textureStore(output, vec2<i32>(gid.xy), vec4<f32>(srgb_linear, 1.0));\n}}",
                &text[begin..end]
            );
            let main = main.replace("vec4<f32>(0.0, 0.0, 0.0, 1.0)", "vec4<f32>(0.0)");
            // 희소 배치: 이 표본의 블록에서 노이즈 결과를 읽는다(기준은 쌍선형 low 또는 표본 위치).
            let marker = "    // 동적 표본 수를";
            assert!(main.contains(marker), "디테일 main 표본 위치 표식");
            let main = main.replace(
                marker,
                &format!(
                    "    if detail.pad.x > 0u {{ sparse_index = vec2<i32>(gid.xy); sparse_sample = vec2<i32>(positions[0]); }}\n{marker}"
                ),
            );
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
                for f in ["linear_to_srgb", "encode_output"] {
                    text = text.replace(
                        &format!("{f}(srgb_linear.{c})"),
                        &format!("srgb_linear.{c}"),
                    );
                }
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
    /// 래스터 마스크를 적용하는 톤 단계만 `masks` 레이아웃(그룹 2)을 받는다.
    fn new(
        ctx: &GpuContext,
        stage: Stage,
        format: wgpu::TextureFormat,
        label: &str,
        masks: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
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
        let mut layouts = vec![&layout, &prior_layout];
        layouts.extend(masks);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &layouts,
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
        masks: Option<&wgpu::BindGroup>,
        layout: [u32; 2],
    ) {
        let detail = [
            region.x,
            region.y,
            region.width,
            region.height,
            offset[0],
            offset[1],
            layout[0],
            layout[1],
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
        if let Some(masks) = masks {
            pass.set_bind_group(super::mask_raster::GROUP, masks, &[]);
        }
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}

/// 작업 영역과 중간 의존성. 출력 톤은 준비된 결과의 키에 포함하지 않는다.
struct Entry {
    index: usize,
    tile: Tile,
    region: Tile,
    key: DevelopParams,
    /// 선형·노이즈 작업면의 배치(희소 halo, 0은 조밀). 배치가 다르면 재사용하지 않는다.
    halo: u32,
    linear: Option<wgpu::Texture>,
    denoised: Option<wgpu::Texture>,
    prepared: wgpu::Texture,
    /// 제출했으나 완료를 확인하지 않은 결과. 재사용·축출 대상에서 빠진다.
    pending: bool,
}
impl Entry {
    /// 텍스처 논리 바이트만 합산한다. 드라이버 RSS와 구분한다.
    fn bytes(&self) -> u64 {
        [
            Some(&self.prepared),
            self.linear.as_ref(),
            self.denoised.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|t| u64::from(t.width()) * u64::from(t.height()) * 16)
        .sum()
    }
}
#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Entry>,
    pub(super) hits: u64,
    pub(super) misses: u64,
    dispatches: [u64; 4],
    /// 완료 대기(CPU-GPU 왕복) 횟수. 묶음 제출의 회귀를 검사에서 확인한다.
    waits: u64,
    prefer_linear: bool,
    last_key: Option<DevelopParams>,
}
impl Cache {
    /// 현재 보관한 중간 결과의 논리 바이트 합계.
    pub(super) fn bytes(&self) -> u64 {
        self.entries.iter().map(Entry::bytes).sum()
    }
    /// 큰 원본 작업면을 먼저 버리고 작은 준비 결과는 가능한 오래 보존한다.
    ///
    /// 완료를 기다리지 않은 항목(`pending`)은 GPU가 아직 쓰고 있어 버려도 메모리가 곧바로
    /// 풀리지 않으므로 건드리지 않는다. 그 항목들만 남아 자리가 없으면 `false`를 돌려주며,
    /// 호출 측은 [`Self::complete`]로 묶음을 완료시킨 뒤 다시 시도한다.
    fn make_room(&mut self, needed: u64) -> Result<bool, GpuError> {
        if needed > CACHE_BYTES {
            return Err(GpuError::DeviceUnavailable(
                "디테일 작업 영역이 384MiB 예산을 넘습니다.".into(),
            ));
        }
        let pending = self.entries.iter().any(|e| e.pending);
        for preferred in [false, true] {
            // 기존 순서는 먼저 모든 항목의 덜 필요한 작업면을 버린 뒤에야 더 필요한 쪽을
            // 버린다. 대기 항목 때문에 첫 단계가 모자라면 더 필요한 작업면을 버리는 대신
            // 묶음을 완료시켜 대기 항목도 첫 단계의 대상이 되게 한다.
            if preferred && pending && self.bytes() + needed > CACHE_BYTES {
                return Ok(false);
            }
            for index in 0..self.entries.len() {
                if self.bytes() + needed <= CACHE_BYTES {
                    break;
                }
                let prefer_linear = self.prefer_linear;
                let entry = &mut self.entries[index];
                if entry.pending {
                    continue;
                }
                if prefer_linear == preferred {
                    entry.linear = None;
                } else {
                    entry.denoised = None;
                }
            }
        }
        while self.bytes() + needed > CACHE_BYTES {
            let Some(index) = self.entries.iter().position(|e| !e.pending) else {
                return Ok(false);
            };
            self.entries.remove(index);
        }
        Ok(true)
    }

    /// 제출한 작업이 끝날 때까지 기다리고 성공하면 대기 항목을 재사용 가능으로 공개한다.
    /// 대기에 실패하면 이번 묶음의 결과를 캐시에서 버린다.
    fn complete(&mut self, ctx: &GpuContext) -> Result<(), GpuError> {
        if !self.entries.iter().any(|e| e.pending) {
            return Ok(());
        }
        self.waits += 1;
        let waited = ctx.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        if let Err(e) = waited {
            self.discard_pending();
            return Err(GpuError::DeviceUnavailable(format!(
                "디테일 GPU 대기 실패: {e:?}"
            )));
        }
        for entry in &mut self.entries {
            entry.pending = false;
        }
        Ok(())
    }

    /// 완료를 확인하지 못한 결과를 공개하지 않고 버린다.
    fn discard_pending(&mut self) {
        self.entries.retain(|e| !e.pending);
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
/// 선명화/노이즈/WB 변경으로 원본 선형 결과까지 무효화하지 않는다. 선형 작업면은 WB 전 카메라
/// RGB이므로 WB 조정과 무관하다(ADR-0123).
fn linear_key(mut p: DevelopParams) -> DevelopParams {
    p.denoise = Default::default();
    p.sharpen = Default::default();
    p.wb_adjust = DevelopParams::default().wb_adjust;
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
        // 조밀 배치는 원본 영역이, 희소 배치는 표본 블록 작업면(선형 K×출력)이 한 변 EDGE 안이어야
        // 한다. 희소 배치는 원본 영역이 커도 작업면이 작으므로 더 큰 작업 영역으로 묶는다.
        let fits = match sparse_halo(p) {
            0 => r.width <= EDGE && r.height <= EDGE,
            h => {
                let k = 2 * h + 1 + sparse_lens(p);
                t.width.saturating_mul(k) <= EDGE && t.height.saturating_mul(k) <= EDGE
            }
        };
        if fits {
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
            bytes = bytes.saturating_add(fresh_bytes(p, part, region));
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
    pub(super) fn new(
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
        masks: &wgpu::BindGroupLayout,
    ) -> Self {
        Self {
            linear: Pass::new(
                ctx,
                Stage::Linear,
                wgpu::TextureFormat::Rgba32Float,
                "원본 선형",
                None,
            ),
            denoise: Pass::new(
                ctx,
                Stage::Denoise,
                wgpu::TextureFormat::Rgba32Float,
                "노이즈 감소",
                None,
            ),
            detail: Pass::new(
                ctx,
                Stage::Detail,
                wgpu::TextureFormat::Rgba32Float,
                "선명화·렌즈",
                None,
            ),
            tone: Pass::new(ctx, Stage::Tone, format, "톤·출력", Some(masks)),
            dummy: texture(ctx, 1, 1),
        }
    }

    /// 제한된 타일마다 제출하고, 작업면 예산이 찰 때나 끝에서만 완료를 기다린다.
    ///
    /// 이전에는 타일마다 완료를 기다려 20MP·1/5 미리보기에서 32번의 CPU-GPU 왕복이
    /// 생겼다(로드맵117 A3). 이제 결과를 대기 표시로 캐시 뒤에 붙이고, 축출할 완료 항목이
    /// 없어 384MiB를 넘게 될 때나 끝에서만 완료시킨다. 대기 항목은 재사용·축출하지 않고
    /// 실패·취소 때 버리므로, 실패한 결과를 재사용하지 않는다는 계약은 그대로다.
    pub(super) fn render(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        p: DevelopParams,
        targets: &DevelopTargets,
        masks: &wgpu::BindGroup,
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
        let result = self.render_chunks(ctx, meta, p, targets, masks, cancelled, &mut cache);
        // 성공이든 실패든 제출한 작업은 끝까지 기다려 작업면 메모리를 예산 안에서 놓는다.
        // 실패·취소 경로에서는 완료를 확인하지 않은 결과를 공개하지 않는다.
        match result {
            Ok(()) => cache.complete(ctx)?,
            Err(e) => {
                let _ = ctx.device().poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                cache.discard_pending();
                return Err(e);
            }
        }
        cache.last_key = Some(key);
        Ok(())
    }

    /// 모든 작업 영역을 인코딩·제출한다. 완료 대기는 예산이 찰 때만 [`Cache::complete`]로 한다.
    #[allow(clippy::too_many_arguments)]
    fn render_chunks(
        &self,
        ctx: &GpuContext,
        meta: &RawMetadata,
        p: DevelopParams,
        targets: &DevelopTargets,
        masks: &wgpu::BindGroup,
        cancelled: &dyn Fn() -> bool,
        cache: &mut Cache,
    ) -> Result<(), GpuError> {
        let key = detail_key(p);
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
                let halo = sparse_halo(p);
                let layout = sparse_layout(p);
                let same_layout = |e: &Entry| e.halo == halo;
                let ready = old.as_ref().is_some_and(|e| e.key == key);
                let keep_linear = old
                    .as_ref()
                    .is_some_and(|e| same_layout(e) && linear_key(e.key) == linear_key(key));
                let keep_denoise = old
                    .as_ref()
                    .is_some_and(|e| same_layout(e) && denoise_key(e.key) == denoise_key(key));
                let fresh = fresh_bytes(p, tile, region);
                let [(lw, lh), (dw, dh)] = surface_sizes(p, tile, region);
                let needed = match &old {
                    None => fresh,
                    Some(e) if ready => e.bytes(),
                    Some(e) if keep_denoise && e.denoised.is_some() => e.bytes(),
                    Some(_) => fresh,
                };
                while !cache.make_room(needed)? {
                    cache.complete(ctx)?;
                }
                let mut entry = if let Some(e) = old {
                    e
                } else {
                    Entry {
                        index,
                        tile,
                        region,
                        key,
                        halo,
                        linear: None,
                        denoised: None,
                        prepared: texture(ctx, tile.width, tile.height),
                        pending: false,
                    }
                };
                entry.halo = halo;
                // 무효화된 작업면은 크기가 같으면 버리지 않고 이번 계산의 출력으로 다시 쓴다.
                // 두 단계 모두 작업면의 모든 텍셀을 덮어쓰므로 결과는 새 텍스처와 같고, 조작마다
                // 작업 영역 수×2번의 할당·해제가 사라진다. 같은 큐의 이전 제출은 wgpu가 순서를 지킨다.
                let mut spare_linear = None;
                let mut spare_denoised = None;
                if !ready {
                    cache.misses += 1;
                    if !keep_linear {
                        spare_linear = entry
                            .linear
                            .take()
                            .filter(|t| (t.width(), t.height()) == (lw, lh));
                    }
                    if !keep_denoise {
                        spare_denoised = entry
                            .denoised
                            .take()
                            .filter(|t| (t.width(), t.height()) == (dw, dh));
                    }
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
                        let output = spare_linear.take().unwrap_or_else(|| texture(ctx, lw, lh));
                        self.linear.encode(
                            ctx,
                            &mut encoder,
                            targets,
                            target,
                            &uniform,
                            Tile {
                                width: lw,
                                height: lh,
                                ..region
                            },
                            [0, 0],
                            &self.dummy,
                            &output,
                            [lw, lh],
                            None,
                            layout,
                        );
                        entry.linear = Some(output);
                    }
                    if entry.denoised.is_none() {
                        cache.dispatches[1] += 1;
                        let output = spare_denoised
                            .take()
                            .unwrap_or_else(|| texture(ctx, dw, dh));
                        self.denoise.encode(
                            ctx,
                            &mut encoder,
                            targets,
                            target,
                            &uniform,
                            Tile {
                                width: dw,
                                height: dh,
                                ..region
                            },
                            [0, 0],
                            entry.linear.as_ref().unwrap(),
                            &output,
                            [dw, dh],
                            None,
                            layout,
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
                        None,
                        layout,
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
                    Some(masks),
                    layout,
                );
                ctx.queue().submit(Some(encoder.finish()));
                entry.key = key;
                entry.pending = true;
                cache.entries.push_back(entry);
            }
        }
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

    /// 렌즈 보정이 켜진 20MP 1/5·1/8 미리보기의 NR 전체 재계산을 희소/조밀 배치로 잰다(로드맵119 C3).
    #[test]
    #[ignore = "로드맵119 release 렌즈 켬 희소 배치 비용 측정"]
    fn detail_lens_sparse_cost_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = DevelopPipeline::new(&ctx);
        let (width, height) = (5472, 3648);
        let frame = fixture(width, height);
        for scale in [5, 8] {
            let tile = Tile {
                x: 0,
                y: 0,
                width: width / scale,
                height: height / scale,
            };
            let params = DevelopParams {
                scale,
                denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
                lens: photo_core::lens::Lens::new([-0.05, 0.5, 0.5, 0.6, 1., 0.5]).unwrap(),
                ..Default::default()
            };
            let upload = pipeline
                .upload_for_params(&ctx, &frame, tile, params)
                .unwrap();
            let targets = pipeline
                .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                .unwrap();
            for dense in [true, false] {
                FORCE_DENSE.with(|f| f.set(dense));
                let mut times = Vec::new();
                for _ in 0..13 {
                    targets.clear_detail_cache();
                    let start = std::time::Instant::now();
                    pipeline
                        .render_frame(&ctx, &frame.metadata, params, &targets)
                        .unwrap();
                    ctx.device()
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: None,
                        })
                        .unwrap();
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
                times.remove(0);
                times.sort_by(f64::total_cmp);
                let n = times.len();
                println!(
                    "detail-lens layout={} sensor={width}x{height} scale={scale} samples={n} p50_ms={:.3} p95_ms={:.3} cache_bytes={}",
                    if dense { "dense" } else { "sparse" },
                    times[n / 2],
                    times[(n * 95).div_ceil(100) - 1],
                    targets.detail_cache_byte_size()
                );
            }
            FORCE_DENSE.with(|f| f.set(false));
        }
    }

    /// 20MP 합성 베이어의 1/5 미리보기에서 단계별 재계산 비용을 캐시 무효화 범위로 분리한다.
    ///
    /// 로드맵117 A3의 기준선이다. 전체 재계산·노이즈 변경(선형 재사용)·톤만 변경·NR 끔을
    /// 각각 반복하고 p50/p95와 작업 영역 수를 출력한다. 픽셀 판정은 다른 검사가 맡는다.
    #[test]
    #[ignore = "로드맵117 release NR 단계 비용 측정"]
    fn detail_stage_cost_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = DevelopPipeline::new(&ctx);
        // `DETAIL_PROBE_SCALE`로 배율을 바꿔 Bayer 짝수 배율(예: 20MP 1/4)도 잰다.
        let scale = std::env::var("DETAIL_PROBE_SCALE")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5);
        let (width, height) = (5472, 3648);
        let frame = fixture(width, height);
        let tile = Tile {
            x: 0,
            y: 0,
            width: width / scale,
            height: height / scale,
        };
        let upload = pipeline.upload(&ctx, &frame, tile, scale).unwrap();
        let targets = pipeline
            .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
            .unwrap();
        let base = DevelopParams {
            scale,
            denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
            ..Default::default()
        };
        let render = |params: DevelopParams| {
            let start = std::time::Instant::now();
            pipeline
                .render_frame(&ctx, &frame.metadata, params, &targets)
                .unwrap();
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
            start.elapsed().as_secs_f64() * 1000.
        };
        let chunks = chunks(&frame.metadata, base, tile).unwrap().len();
        render(base);
        let report = |mode: &str, times: &mut Vec<f64>| {
            times.sort_by(f64::total_cmp);
            let n = times.len();
            println!(
                "detail-stage mode={mode} sensor={width}x{height} scale={scale} chunks={chunks} samples={n} p50_ms={:.3} p95_ms={:.3} cache_bytes={}",
                times[n / 2],
                times[(n * 95).div_ceil(100) - 1],
                targets.detail_cache_byte_size()
            );
        };
        let mut full = Vec::new();
        for _ in 0..12 {
            targets.clear_detail_cache();
            full.push(render(base));
        }
        report("full", &mut full);
        // 실제 조작: NR을 켠 채 WB 슬라이더를 움직인다. 캐시는 비우지 않지만 선형 키가 바뀐다.
        let mut wb = Vec::new();
        for step in 0..12 {
            let mut p = base;
            p.wb_adjust = [1.0 + 0.01 * (1 + step % 2) as f32, 1.0, 1.0, 1.0];
            wb.push(render(p));
        }
        report("wb_change", &mut wb);
        let mut denoise = Vec::new();
        for step in 0..12 {
            render(base);
            let mut p = base;
            p.denoise = Denoise::new([0.4 + 0.01 * (1 + step % 2) as f32, 0.3, 0.6]).unwrap();
            denoise.push(render(p));
        }
        report("denoise_change", &mut denoise);
        let mut tone = Vec::new();
        for step in 0..12 {
            let mut p = base;
            p.exposure_ev = 0.01 * (step + 1) as f32;
            tone.push(render(p));
        }
        report("tone_only", &mut tone);
        let mut neutral = Vec::new();
        for step in 0..12 {
            let p = DevelopParams {
                scale,
                exposure_ev: 0.01 * step as f32,
                ..Default::default()
            };
            neutral.push(render(p));
        }
        report("nr_off", &mut neutral);
    }

    /// 시험용 노이즈 셰이더만 교체하며 제품 파이프라인과 같은 바인딩/출력 형식을 유지한다.
    fn candidate_pipeline(ctx: &GpuContext, replacement: &str) -> DevelopPipeline {
        let pipeline = DevelopPipeline::new_linear(ctx);
        let mut stages =
            Pipeline::new(ctx, wgpu::TextureFormat::Rgba32Float, &pipeline.mask_layout);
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

    /// 선형 단계의 `camera_sample`만 바꾼 후보 파이프라인(측정 전용, 결과는 다를 수 있다).
    fn linear_candidate_pipeline(ctx: &GpuContext, camera_sample: &str) -> DevelopPipeline {
        let pipeline = DevelopPipeline::new_linear(ctx);
        let mut stages =
            Pipeline::new(ctx, wgpu::TextureFormat::Rgba32Float, &pipeline.mask_layout);
        let text = replace_function(
            &source(Stage::Linear, wgpu::TextureFormat::Rgba32Float),
            "camera_sample",
            camera_sample,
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
                label: Some("linear candidate"),
                bind_group_layouts: &[&stages.linear.layout, &stages.linear.prior_layout],
                push_constant_ranges: &[],
            });
        stages.linear.pipeline =
            ctx.device()
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("linear candidate"),
                    layout: Some(&layout),
                    module: &shader,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    cache: None,
                });
        assert!(pipeline.detail.set(stages).is_ok());
        pipeline
    }

    /// 새 영역 전체 재계산에서 작업면 할당만의 비용을 잰다(roadmap_121 B6). 작업 영역별로 선형·노이즈·준비
    /// 텍스처를 만들어 한 번 쓰고 해제한다. 실제 렌더와 같은 크기 조합이다.
    #[test]
    #[ignore = "roadmap_121 B6 작업면 할당 비용(release 권장)"]
    fn detail_surface_allocation_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let scale = std::env::var("DETAIL_PROBE_SCALE")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(4);
        let (width, height) = (5472, 3648);
        let frame = fixture(width, height);
        let tile = Tile {
            x: 0,
            y: 0,
            width: width / scale,
            height: height / scale,
        };
        let params = DevelopParams {
            scale,
            denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
            ..Default::default()
        };
        let plan = chunks(&frame.metadata, params, tile).unwrap();
        let wait = || {
            ctx.queue().submit(std::iter::empty());
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
        };
        let (mut create, mut destroy) = (Vec::new(), Vec::new());
        let mut bytes = 0u64;
        for i in 0..13 {
            let start = std::time::Instant::now();
            let mut held = Vec::new();
            bytes = 0;
            for (tile, region) in &plan {
                let [(lw, lh), (dw, dh)] = surface_sizes(params, *tile, *region);
                for (w, h) in [(lw, lh), (dw, dh), (tile.width, tile.height)] {
                    bytes += u64::from(w) * u64::from(h) * 16;
                    held.push(texture(&ctx, w, h));
                }
            }
            wait();
            let created = start.elapsed().as_secs_f64() * 1000.;
            let start = std::time::Instant::now();
            drop(held);
            wait();
            if i > 0 {
                create.push(created);
                destroy.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        create.sort_by(f64::total_cmp);
        destroy.sort_by(f64::total_cmp);
        println!(
            "surface_alloc scale={scale} chunks={} textures={} bytes={bytes} create_p50_ms={:.3} destroy_p50_ms={:.3}",
            plan.len(),
            plan.len() * 3,
            create[6],
            destroy[6]
        );
    }

    /// 선형 단계 비용을 나눈다: 상수 쓰기(위치 계산·저장·디스패치), 녹색만, 현재 전체(roadmap_121 B5).
    ///
    /// 새 영역·렌즈 변경은 선형부터 계산한다. 공유 메모리로 녹색 재계산을 없애는 구조의 이득 상한을 가늠한다.
    #[test]
    #[ignore = "roadmap_121 B5 선형 단계 비용 분해(release 권장)"]
    fn linear_stage_cost_breakdown_probe() {
        let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
        let scale = std::env::var("DETAIL_PROBE_SCALE")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(4);
        let (width, height) = (5472, 3648);
        let frame = fixture(width, height);
        let tile = Tile {
            x: 0,
            y: 0,
            width: width / scale,
            height: height / scale,
        };
        let variants = [
            ("current", None),
            (
                "const_write",
                Some(
                    "fn camera_sample(sensor_row: u32, sensor_col: u32) -> vec3<f32> { return vec3<f32>(f32(sensor_row & 7u), f32(sensor_col & 7u), 0.5); }",
                ),
            ),
            (
                "green_only",
                Some(
                    "fn camera_sample(sensor_row: u32, sensor_col: u32) -> vec3<f32> { let g = bayer_green(i32(sensor_row), i32(sensor_col)); return vec3<f32>(g, g, g); }",
                ),
            ),
            (
                "one_load",
                Some(
                    "fn camera_sample(sensor_row: u32, sensor_col: u32) -> vec3<f32> { let v = linear_sample(sensor_row, sensor_col, cfa_color_at(sensor_row, sensor_col)); return vec3<f32>(v, v, v); }",
                ),
            ),
        ];
        for (name, body) in variants {
            let pipeline = match body {
                None => DevelopPipeline::new_linear(&ctx),
                Some(body) => linear_candidate_pipeline(&ctx, body),
            };
            let upload = pipeline.upload(&ctx, &frame, tile, scale).unwrap();
            let targets = pipeline
                .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                .unwrap();
            let params = DevelopParams {
                scale,
                denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
                ..Default::default()
            };
            let mut times = Vec::new();
            for i in 0..13 {
                targets.clear_detail_cache();
                let start = std::time::Instant::now();
                pipeline
                    .render_frame(&ctx, &frame.metadata, params, &targets)
                    .unwrap();
                ctx.device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    })
                    .unwrap();
                if i > 0 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "linear_breakdown variant={name} scale={scale} full_p50_ms={:.3} p95_ms={:.3}",
                times[6], times[11]
            );
        }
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
            .map(|i| (4000 + i.wrapping_mul(7919) % 45000) as u16)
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
                    old.render_direct(
                        &ctx,
                        &frame.metadata,
                        params,
                        &old_targets,
                        &old_targets.mask_group(params.masks).unwrap(),
                    )
                    .unwrap();
                    new.render_frame(&ctx, &frame.metadata, params, &targets)
                        .unwrap();
                    let expected = [
                        [1, 1, 1, 1],
                        [1, 1, 1, 2],
                        [1, 1, 2, 3],
                        [1, 2, 3, 4],
                        // WB 변경은 선형(WB 전 카메라 RGB) 결과를 재사용한다(ADR-0123).
                        [1, 3, 4, 5],
                        [1, 3, 4, 5],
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

    /// 희소 배치(출력 표본 주변만 계산)는 조밀 배치와 바이트 단위로 같고 동결한 이전
    /// 단일 셰이더와도 허용 오차 안이다. 활성 영역 가장자리·타일 원점 오프셋·여러 작업 영역을
    /// 포함하며, 배치가 바뀌는 값 변경(선명화 반경·배율)에서 작업면을 잘못 재사용하지 않는다.
    #[test]
    fn sparse_layout_matches_dense_and_legacy() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let mut frame = fixture(1203, 997);
        frame.metadata.active_area = ActiveArea {
            left: 3,
            top: 2,
            width: 1195,
            height: 991,
        };
        let variants = [
            (Denoise::new([0.6, 0.7, 0.3]).unwrap(), Sharpen::default()),
            (
                Denoise::new([0.6, 0.7, 0.3]).unwrap(),
                Sharpen::new([1.4, 1., 0.01]).unwrap(),
            ),
            (
                Denoise::new([0.2, 0.3, 0.8]).unwrap(),
                Sharpen::new([0.7, 2., 0.]).unwrap(),
            ),
            (Denoise::default(), Sharpen::new([1.2, 3., 0.02]).unwrap()),
        ];
        for linear in [false, true] {
            let old = DevelopPipeline::legacy(&ctx, linear);
            let new = DevelopPipeline::with_output(&ctx, linear);
            for scale in [4, 5, 6, 8, 10] {
                let tile = Tile {
                    x: 3 + scale,
                    y: 2 + 2 * scale,
                    width: (1195 - scale) / scale,
                    height: (991 - 2 * scale) / scale,
                };
                let upload = new.upload(&ctx, &frame, tile, scale).unwrap();
                let targets = new
                    .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                    .unwrap();
                let dense_upload = new.upload(&ctx, &frame, tile, scale).unwrap();
                let dense_targets = new
                    .create_targets(&ctx, &frame.metadata, &[tile], &[dense_upload])
                    .unwrap();
                let old_upload = old.upload(&ctx, &frame, tile, scale).unwrap();
                let old_targets = old
                    .create_targets(&ctx, &frame.metadata, &[tile], &[old_upload])
                    .unwrap();
                let mut sparse_seen = 0;
                for (denoise, sharpen) in variants {
                    let params = DevelopParams {
                        scale,
                        denoise,
                        sharpen,
                        exposure_ev: 0.1,
                        ..Default::default()
                    };
                    sparse_seen += u32::from(sparse_halo(params) > 0);
                    // 같은 타깃을 이어 쓰며 배치 전환 시 재사용 판단을 검사한다.
                    new.render_frame(&ctx, &frame.metadata, params, &targets)
                        .unwrap();
                    FORCE_DENSE.with(|f| f.set(true));
                    new.render_frame(&ctx, &frame.metadata, params, &dense_targets)
                        .unwrap();
                    FORCE_DENSE.with(|f| f.set(false));
                    old.render_direct(
                        &ctx,
                        &frame.metadata,
                        params,
                        &old_targets,
                        &old_targets.mask_group(params.masks).unwrap(),
                    )
                    .unwrap();
                    let a = new.read_frame(&ctx, &targets).unwrap().remove(0);
                    let b = new.read_frame(&ctx, &dense_targets).unwrap().remove(0);
                    let c = old.read_frame(&ctx, &old_targets).unwrap().remove(0);
                    assert!(
                        a == b,
                        "sparse/dense linear={linear} scale={scale} halo={}",
                        sparse_halo(params)
                    );
                    if linear {
                        let max = a
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .zip(c.as_chunks::<4>().0.iter())
                            .map(|(a, b)| (f32::from_le_bytes(*a) - f32::from_le_bytes(*b)).abs())
                            .fold(0.0_f32, f32::max);
                        assert!(max <= 2e-5, "legacy linear scale={scale} max={max}");
                    } else {
                        let max = a.iter().zip(&c).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                        assert!(max <= 1, "legacy RGBA8 scale={scale} max={max}");
                    }
                }
                assert_eq!(
                    sparse_seen,
                    match scale {
                        4 | 5 => 1,
                        6 => 2,
                        8 => 3,
                        _ => 4,
                    },
                    "scale={scale}"
                );
                let cache = targets.detail_cache.lock().unwrap();
                assert!(cache.bytes() <= CACHE_BYTES);
            }
        }
    }

    /// 렌즈 보정(왜곡·중심 이동·비네팅)이 켜진 희소 배치도 조밀 배치와 바이트 단위로 같다.
    /// 쌍선형 네 위치가 배율 격자에 있지 않으므로 표본별 기준 위치로 블록을 되찾는 경로를
    /// 검사한다. 빈 경계(양의 왜곡)·활성 영역 오프셋·타일 원점 오프셋을 포함한다.
    #[test]
    fn sparse_layout_with_lens_matches_dense() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let mut frame = fixture(1203, 997);
        frame.metadata.active_area = ActiveArea {
            left: 3,
            top: 2,
            width: 1195,
            height: 991,
        };
        let lenses = [
            photo_core::lens::Lens::new([0.1, 0.5, 0.5, 0., 1., 0.5]).unwrap(),
            photo_core::lens::Lens::new([-0.08, 0.45, 0.55, 0.7, 1., 0.3]).unwrap(),
            photo_core::lens::Lens::new([0., 0.5, 0.5, 1.2, 0.8, 0.4]).unwrap(),
        ];
        let variants = [
            (Denoise::new([0.6, 0.7, 0.3]).unwrap(), Sharpen::default()),
            (
                Denoise::new([0.2, 0.3, 0.8]).unwrap(),
                Sharpen::new([0.7, 2., 0.]).unwrap(),
            ),
        ];
        for linear in [false, true] {
            let new = DevelopPipeline::with_output(&ctx, linear);
            for scale in [5, 6, 8, 10] {
                let tile = Tile {
                    x: 3 + scale,
                    y: 2 + 2 * scale,
                    width: (1195 - scale) / scale,
                    height: (991 - 2 * scale) / scale,
                };
                let mut sparse_seen = 0;
                for lens in lenses {
                    let base = DevelopParams {
                        scale,
                        lens,
                        exposure_ev: 0.1,
                        ..Default::default()
                    };
                    let make = || {
                        let upload = new.upload_for_params(&ctx, &frame, tile, base).unwrap();
                        new.create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                            .unwrap()
                    };
                    let (targets, dense_targets) = (make(), make());
                    for (denoise, sharpen) in variants {
                        let params = DevelopParams {
                            denoise,
                            sharpen,
                            ..base
                        };
                        sparse_seen += u32::from(sparse_halo(params) > 0);
                        new.render_frame(&ctx, &frame.metadata, params, &targets)
                            .unwrap();
                        FORCE_DENSE.with(|f| f.set(true));
                        new.render_frame(&ctx, &frame.metadata, params, &dense_targets)
                            .unwrap();
                        FORCE_DENSE.with(|f| f.set(false));
                        let a = new.read_frame(&ctx, &targets).unwrap().remove(0);
                        let b = new.read_frame(&ctx, &dense_targets).unwrap().remove(0);
                        let differing = if linear {
                            a.as_chunks::<4>()
                                .0
                                .iter()
                                .zip(b.as_chunks::<4>().0)
                                .filter(|(x, y)| x != y)
                                .count()
                        } else {
                            a.iter().zip(&b).filter(|(x, y)| x != y).count()
                        };
                        assert_eq!(
                            differing,
                            0,
                            "lens sparse/dense linear={linear} scale={scale} halo={} lens={:?}",
                            sparse_halo(params),
                            lens.values()
                        );
                    }
                }
                // 블록 한 변 2h+2 < 배율: 5는 NR만(h=1), 6·8은 NR만, 10은 둘 다.
                assert_eq!(
                    sparse_seen,
                    match scale {
                        5 | 6 | 8 => 3,
                        _ => 6,
                    },
                    "scale={scale}"
                );
            }
        }
    }

    /// 희소 배치는 출력 표본 수에 비례하는 작업면만 잡아 조밀 배치보다 훨씬 작다.
    #[test]
    fn sparse_layout_shrinks_working_surfaces() {
        let frame = fixture(5472, 3648);
        let tile = Tile {
            x: 0,
            y: 0,
            width: 5472 / 5,
            height: 3648 / 5,
        };
        let params = DevelopParams {
            scale: 5,
            denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
            ..Default::default()
        };
        assert_eq!(sparse_halo(params), 1);
        let sparse = memory_estimate(&frame.metadata, &[tile], params).unwrap();
        FORCE_DENSE.with(|f| f.set(true));
        let dense = memory_estimate(&frame.metadata, &[tile], params).unwrap();
        FORCE_DENSE.with(|f| f.set(false));
        assert!(sparse * 2 < dense, "sparse={sparse} dense={dense}");
        let lens = DevelopParams {
            lens: photo_core::lens::Lens::new([0.1, 0.5, 0.5, 0., 1., 0.5]).unwrap(),
            ..params
        };
        assert!(!lens.lens.is_identity());
        assert_eq!(
            sparse_halo(lens),
            1,
            "렌즈 켬도 블록(4)이 배율보다 작으면 희소 배치"
        );
        // 블록 4²/배율 5²라 이득은 NR만 켠 비렌즈(3²/5²)보다 작다.
        let lens_sparse = memory_estimate(&frame.metadata, &[tile], lens).unwrap();
        assert!(lens_sparse < dense, "lens={lens_sparse} dense={dense}");
        let lens_small = DevelopParams { scale: 4, ..lens };
        assert_eq!(sparse_halo(lens_small), 0, "블록이 배율 이상이면 조밀 배치");
        let native = DevelopParams { scale: 1, ..params };
        assert_eq!(sparse_halo(native), 0);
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
            // 작업면(조밀은 원본 영역, 희소는 표본 블록)이 한 변 EDGE 안이다.
            assert!(parts.iter().all(|(t, r)| {
                surface_sizes(p, *t, *r)
                    .iter()
                    .all(|(w, h)| *w <= EDGE && *h <= EDGE)
            }));
            if sparse_halo(p) == 0 {
                assert!(
                    parts
                        .iter()
                        .all(|(_, r)| r.width <= EDGE && r.height <= EDGE)
                );
            }
        }
        // 희소 배치는 원본 영역이 EDGE를 넘어도 작업면이 작으면 나누지 않는다.
        let wide = fixture(4000, 40);
        let p = DevelopParams {
            scale: 10,
            denoise: Denoise::new([0.4, 0.3, 0.6]).unwrap(),
            ..Default::default()
        };
        let tile = Tile {
            x: 0,
            y: 0,
            width: 400,
            height: 4,
        };
        let parts = chunks(&wide.metadata, p, tile).unwrap();
        assert_eq!(parts.len(), 2, "선형 작업면 3×400을 반씩 나눠 3×200 두 개");
        assert!(parts.iter().all(|(_, r)| r.width > EDGE));
        FORCE_DENSE.with(|f| f.set(true));
        assert_eq!(
            chunks(&wide.metadata, p, tile).unwrap().len(),
            4,
            "조밀은 원본 1024 기준"
        );
        FORCE_DENSE.with(|f| f.set(false));
        assert!(Cache::default().make_room(CACHE_BYTES + 1).is_err());
    }
    /// 캐시에 모두 들어가는 여러 작업 영역은 한 번만 완료를 기다리고, 결과는 대기 표시 없이 공개된다.
    #[test]
    fn batched_chunks_wait_once_when_cache_fits() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let frame = fixture(2051, 21);
        let pipeline = DevelopPipeline::new(&ctx);
        let tile = Tile {
            x: 0,
            y: 0,
            width: 2051,
            height: 21,
        };
        let p = DevelopParams {
            denoise: Denoise::new([0.5, 0.4, 0.7]).unwrap(),
            ..Default::default()
        };
        assert!(chunks(&frame.metadata, p, tile).unwrap().len() > 1);
        let upload = pipeline.upload(&ctx, &frame, tile, 1).unwrap();
        let targets = pipeline
            .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
            .unwrap();
        pipeline
            .render_frame(&ctx, &frame.metadata, p, &targets)
            .unwrap();
        {
            let cache = targets.detail_cache.lock().unwrap();
            assert_eq!(cache.waits, 1);
            assert!(cache.entries.iter().all(|e| !e.pending));
        }
        let tone = DevelopParams {
            exposure_ev: 0.3,
            ..p
        };
        pipeline
            .render_frame(&ctx, &frame.metadata, tone, &targets)
            .unwrap();
        let cache = targets.detail_cache.lock().unwrap();
        assert_eq!(cache.waits, 2);
        assert_eq!(cache.hits as usize, cache.entries.len());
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
        // 취소 전에 제출한 두 영역은 완료를 확인하지 않았으므로 공개하지 않는다.
        assert!(targets.detail_cache.lock().unwrap().entries.is_empty());
        new.render_frame(&ctx, &frame.metadata, p, &targets)
            .unwrap();
        let old_upload = old.upload(&ctx, &frame, tile, 1).unwrap();
        let old_targets = old
            .create_targets(&ctx, &frame.metadata, &[tile], &[old_upload])
            .unwrap();
        old.render_direct(
            &ctx,
            &frame.metadata,
            p,
            &old_targets,
            &old_targets.mask_group(p.masks).unwrap(),
        )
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
        assert!(cache.make_room(CACHE_BYTES).unwrap());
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
