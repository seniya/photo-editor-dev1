//! 현상 파이프라인 — 센서값을 sRGB 픽셀로 변환한다.
//!
//! `shaders/develop.wgsl`을 실행한다. 처리 순서는 project.md §4.2의 W4 최소 경로다.
//!
//! ## 타일 단위로 동작하는 이유
//!
//! 대형 센서는 단일 텍스처에 들어가지 않는다. 실측 결과 소프트웨어 렌더러의
//! `max_texture_dimension_2d`가 8192인데, Sony α1의 센서 폭은 8704다. 최신 GPU는
//! 통상 16384를 지원하지만, GPU 메모리 예산(project.md §3의 <2GB 목표)을 지키려면
//! 실기에서도 타일링이 필요하다.
//!
//! 그래서 이 계층은 **타일 하나를 처리하는 것**을 기본 단위로 삼고, 전체 이미지는
//! 호출 측이 타일을 순회해 조립한다.

use photo_core::raw_frame::{CfaColor, CfaPattern, RawFrame};

use crate::context::{GpuContext, GpuError};

/// 셰이더가 지원하는 CFA/블랙 패턴의 최대 칸 수 (6x6).
const MAX_PATTERN_CELLS: usize = 36;

/// 셰이더의 워크그룹 한 변 크기. WGSL의 `@workgroup_size`와 일치해야 한다.
const WORKGROUP_SIZE: u32 = 8;

/// 타일 주위로 함께 업로드하는 여유분(halo) 픽셀 수.
///
/// 데모자이킹이 타일 경계 밖의 표본을 읽으므로, 여유분 없이 타일만 올리면 경계에
/// 이음선이 생긴다. WGSL의 `SAMPLE_RADIUS`와 같거나 커야 하며, 값을 줄이면
/// `tiling_produces_seamless_result` 테스트가 깨진다.
const HALO: u32 = 2;

/// 사용자가 조정하는 현상 파라미터.
///
/// 편집 명세(`photo_core::edit::EditSpec`)에서 파생되는 값이며, 슬라이더 조작 시
/// 이 구조체만 갱신해 다시 실행한다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevelopParams {
    /// 노출 보정 (EV).
    pub exposure_ev: f32,
    /// 출력 한 픽셀이 건너뛰는 센서 픽셀 수. 1이면 원본 해상도.
    ///
    /// 다중 해상도 파이프라인의 계층을 고르는 값이다. 화면 표시용 Preview는 보통
    /// 4~8 정도를 쓰고, 내보내기는 1을 쓴다. 0은 1로 취급한다.
    pub scale: u32,
}

impl Default for DevelopParams {
    /// 보정 없이 원본 해상도로 처리한다.
    fn default() -> Self {
        Self {
            exposure_ev: 0.0,
            scale: 1,
        }
    }
}

impl DevelopParams {
    /// 유효한 축소 배율. 0이 들어와도 1로 보정한다.
    fn effective_scale(&self) -> u32 {
        self.scale.max(1)
    }
}

/// 처리할 타일.
///
/// `x`/`y`는 **센서 좌표**로 이 타일의 첫 출력 픽셀이 대응하는 위치이고,
/// `width`/`height`는 **출력 픽셀 수**다. 축소 배율이 1이 아니면 둘의 단위가
/// 달라지므로 구분해서 읽어야 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    /// 첫 출력 픽셀에 대응하는 센서 x 좌표.
    pub x: u32,
    /// 첫 출력 픽셀에 대응하는 센서 y 좌표.
    pub y: u32,
    /// 출력 폭 (픽셀 수).
    pub width: u32,
    /// 출력 높이 (픽셀 수).
    pub height: u32,
}

impl Tile {
    /// 타일의 픽셀 수.
    pub fn pixel_count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// 셰이더 유니폼과 레이아웃이 일치해야 하는 구조체.
///
/// WGSL의 정렬 규칙(vec2는 8바이트, vec4는 16바이트 경계)을 맞추기 위해 필드 순서를
/// 셰이더와 동일하게 유지한다. 순서를 바꾸면 조용히 잘못된 값이 들어간다.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct ShaderParams {
    sensor_size: [u32; 2],
    tile_origin: [u32; 2],
    tile_size: [u32; 2],
    cfa_size: [u32; 2],

    black_size: [u32; 2],
    black_scalar: f32,
    white_level: f32,

    wb: [f32; 4],
    matrix_r: [f32; 4],
    matrix_g: [f32; 4],
    matrix_b: [f32; 4],

    exposure_ev: f32,
    needs_demosaic: u32,
    // vec4 정렬을 맞추기 위한 패딩. 셰이더의 `black_per_channel`이 16바이트
    // 경계에서 시작해야 한다.
    _pad: [u32; 2],
    black_per_channel: [f32; 4],

    source_origin: [u32; 2],
    source_size: [u32; 2],

    scale: u32,
    // WGSL 유니폼 구조체는 전체 크기가 16바이트의 배수여야 한다. Rust의
    // `#[repr(C)]`는 최대 정렬이 4라 그렇게 맞춰 주지 않으므로 직접 채운다.
    _pad2: [u32; 3],
}

/// 구조체를 바이트 슬라이스로 본다.
///
/// `#[repr(C)]` POD를 GPU 버퍼에 올리기 위한 변환이다. `bytemuck`을 쓰지 않는 이유는
/// 의존성 하나를 아끼려는 것이며, 대상 타입이 이 파일 안에서만 쓰이는 단일 POD여서
/// 안전성을 눈으로 확인할 수 있다.
fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: T는 #[repr(C)]인 POD이며 패딩 바이트를 포함해 읽기만 한다.
    // 반환 슬라이스의 수명은 입력 참조에 묶인다.
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

/// CFA 색을 셰이더가 쓰는 인덱스로 변환한다.
fn color_index(color: CfaColor) -> u32 {
    match color {
        CfaColor::Red => 0,
        CfaColor::Green => 1,
        CfaColor::Blue => 2,
        CfaColor::Emerald => 3,
    }
}

/// CFA 패턴을 셰이더용 (크기, 색 인덱스 배열)로 평탄화한다.
///
/// 베이어와 X-Trans를 같은 표현으로 통일하는 것이 목적이다. 셰이더가 패턴 크기만
/// 알면 두 경우를 같은 코드로 처리할 수 있어, 분기가 줄고 X-Trans 전용 경로를
/// 따로 만들지 않아도 된다.
fn flatten_cfa(cfa: &CfaPattern) -> ([u32; 2], Vec<u32>) {
    match cfa {
        CfaPattern::Bayer(p) => ([2, 2], p.iter().map(|c| color_index(*c)).collect()),
        CfaPattern::XTrans(p) => ([6, 6], p.iter().map(|c| color_index(*c)).collect()),
        // 데모자이킹을 하지 않는 경우에도 셰이더가 색 조회를 하므로 유효한 패턴이
        // 필요하다. 모든 칸을 녹색으로 두어 단일 채널처럼 취급한다.
        CfaPattern::Monochrome | CfaPattern::NoCfa => ([1, 1], vec![1]),
    }
}

/// GPU에 올려 둔 센서 데이터.
///
/// 파라미터만 바뀌는 반복 렌더링에서 재사용한다. 슬라이더를 끄는 동안 센서는 바뀌지
/// 않으므로, 이것을 다시 만들지 않는 것이 응답성의 핵심이다.
pub struct SensorUpload {
    texture: wgpu::Texture,
    /// 업로드된 영역의 좌상단 (센서 좌표).
    origin: (u32, u32),
    /// 업로드된 영역의 크기.
    size: (u32, u32),
}

impl std::fmt::Debug for SensorUpload {
    /// 진단에 필요한 범위만 노출한다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensorUpload")
            .field("origin", &self.origin)
            .field("size", &self.size)
            .finish()
    }
}

impl SensorUpload {
    /// 업로드된 영역의 좌상단 (센서 좌표).
    pub fn origin(&self) -> (u32, u32) {
        self.origin
    }

    /// 업로드된 영역의 크기.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// 업로드에 쓰인 GPU 메모리 (바이트). 예산 관리와 진단용이다.
    pub fn byte_size(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * 2
    }
}

/// 현상 파이프라인.
///
/// 셰이더 모듈과 바인드 그룹 레이아웃을 한 번만 만들어 재사용한다. 슬라이더 조작마다
/// 파이프라인을 다시 만들면 16ms 예산을 지킬 수 없다.
pub struct DevelopPipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl DevelopPipeline {
    /// 셰이더를 컴파일하고 파이프라인을 만든다.
    pub fn new(ctx: &GpuContext) -> Self {
        let device = ctx.device();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/develop.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop bind group layout"),
            entries: &[
                // 0: 파라미터 유니폼
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 1: CFA 패턴
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 2: 블랙 레벨 패턴
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // 3: 센서 텍스처 (단일 채널 16비트 정수)
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // 4: 출력 텍스처
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("develop pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("develop pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self { pipeline, layout }
    }

    /// 센서 데이터를 GPU에 올린다.
    ///
    /// 업로드와 렌더링을 분리한 이유는 **슬라이더를 끌 때 센서는 바뀌지 않기**
    /// 때문이다. 파라미터만 바뀌는 반복 렌더링에서 매번 센서를 다시 올리면 업로드가
    /// 16ms 예산을 전부 잡아먹는다. 한 번 올려 두고 커널만 다시 실행하는 것이
    /// 실제 편집 동작이며, 성능 측정도 그 형태로 해야 의미가 있다.
    ///
    /// `tile`과 `scale`로부터 필요한 센서 영역을 계산해 그만큼만 올린다. 센서 전체를
    /// 올리지 않는 이유는 대형 센서가 텍스처 한계를 넘기 때문이다 — 실측 결과
    /// Leica SL2의 센서 폭은 8424인데 소프트웨어 렌더러의 한계는 8192다.
    pub fn upload(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        tile: Tile,
        scale: u32,
    ) -> Result<SensorUpload, GpuError> {
        let meta = &frame.metadata;
        let max_dim = ctx.max_texture_dimension();
        let scale = scale.max(1);

        if tile.width == 0 || tile.height == 0 {
            return Err(GpuError::ExceedsLimits {
                what: "타일 크기가 0".to_string(),
                requested: 0,
                limit: max_dim,
            });
        }

        // 출력 픽셀 수와 센서 범위는 축소 배율만큼 차이가 난다.
        let sensor_span_x = tile.width.saturating_mul(scale);
        let sensor_span_y = tile.height.saturating_mul(scale);

        let src_x = tile.x.saturating_sub(HALO);
        let src_y = tile.y.saturating_sub(HALO);
        let src_right = (tile.x + sensor_span_x + HALO).min(meta.sensor_width);
        let src_bottom = (tile.y + sensor_span_y + HALO).min(meta.sensor_height);

        // 타일이 센서 밖을 가리키면 업로드할 것이 없다.
        if src_right <= src_x || src_bottom <= src_y {
            return Err(GpuError::ExceedsLimits {
                what: "타일이 센서 범위를 벗어남".to_string(),
                requested: tile.x + sensor_span_x,
                limit: meta.sensor_width,
            });
        }

        let src_w = src_right - src_x;
        let src_h = src_bottom - src_y;
        let src_dim = src_w.max(src_h);
        if src_dim > max_dim {
            return Err(GpuError::ExceedsLimits {
                what: "타일이 덮는 센서 영역".to_string(),
                requested: src_dim,
                limit: max_dim,
            });
        }

        let device = ctx.device();
        let queue = ctx.queue();

        // stride가 sensor_width보다 클 수 있으므로(정렬 패딩) 행 단위로 잘라
        // 연속 버퍼를 만든다. 패딩을 그대로 올리면 이미지가 기울어진다.
        let mut packed: Vec<u16> = Vec::with_capacity(src_w as usize * src_h as usize);
        for y in src_y..src_bottom {
            let row = frame.row(y).expect("센서 높이 범위 안");
            packed.extend_from_slice(&row[src_x as usize..src_right as usize]);
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sensor tile"),
            size: wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck_u16(&packed),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(src_w * 2),
                rows_per_image: Some(src_h),
            },
            wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
        );

        Ok(SensorUpload {
            texture,
            origin: (src_x, src_y),
            size: (src_w, src_h),
        })
    }

    /// 올려 둔 센서 데이터로 타일 하나를 현상해 RGBA8 픽셀을 반환한다.
    ///
    /// 반환 길이는 `tile.width * tile.height * 4`다. `upload`가 담고 있는 영역이
    /// 이 타일을 덮어야 하며, 그렇지 않으면 범위 밖 표본이 0으로 처리되어 경계가
    /// 어두워진다.
    pub fn render(
        &self,
        ctx: &GpuContext,
        upload: &SensorUpload,
        meta: &photo_core::raw_frame::RawMetadata,
        params: DevelopParams,
        tile: Tile,
    ) -> Result<Vec<u8>, GpuError> {
        let device = ctx.device();
        let queue = ctx.queue();
        let scale = params.effective_scale();

        // ── 출력 텍스처 ──────────────────────────────────────────────────
        let output_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("develop output"),
            size: wgpu::Extent3d {
                width: tile.width,
                height: tile.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        // ── 파라미터와 패턴 버퍼 ─────────────────────────────────────────
        let (cfa_size, cfa_cells) = flatten_cfa(&meta.cfa);

        let (black_size, black_cells) = match &meta.black_level.pattern {
            Some(p) if p.values().len() <= MAX_PATTERN_CELLS => (
                [p.cols(), p.rows()],
                p.values().iter().map(|v| *v as f32).collect::<Vec<f32>>(),
            ),
            // 패턴이 없거나 담을 수 없으면 스칼라 경로를 쓴다. 크기 (0,0)이
            // 셰이더에게 그것을 알리는 신호다.
            _ => ([0, 0], vec![0.0f32]),
        };

        // 화이트밸런스는 녹색 기준으로 정규화한다. 카메라가 기록한 원값은
        // 1024 단위 정수처럼 나오기도 해서 그대로 곱하면 이미지가 날아간다.
        let wb = normalized_wb(&meta.color.camera_multipliers);

        let m = &meta.color.rgb_from_camera;
        let shader_params = ShaderParams {
            sensor_size: [meta.sensor_width, meta.sensor_height],
            tile_origin: [tile.x, tile.y],
            tile_size: [tile.width, tile.height],
            cfa_size,
            black_size,
            black_scalar: meta.black_level.global as f32,
            white_level: meta.white_level as f32,
            wb,
            matrix_r: [m[0], m[1], m[2], m[3]],
            matrix_g: [m[4], m[5], m[6], m[7]],
            matrix_b: [m[8], m[9], m[10], m[11]],
            exposure_ev: params.exposure_ev,
            needs_demosaic: u32::from(meta.cfa.needs_demosaic()),
            _pad: [0, 0],
            black_per_channel: [
                meta.black_level.per_channel[0] as f32,
                meta.black_level.per_channel[1] as f32,
                meta.black_level.per_channel[2] as f32,
                meta.black_level.per_channel[3] as f32,
            ],
            source_origin: [upload.origin.0, upload.origin.1],
            source_size: [upload.size.0, upload.size.1],
            scale,
            _pad2: [0; 3],
        };

        let param_buffer = create_init_buffer(
            device,
            "develop params",
            as_bytes(&shader_params),
            wgpu::BufferUsages::UNIFORM,
        );
        let cfa_buffer = create_init_buffer(
            device,
            "cfa pattern",
            bytemuck_u32(&cfa_cells),
            wgpu::BufferUsages::STORAGE,
        );
        let black_buffer = create_init_buffer(
            device,
            "black pattern",
            bytemuck_f32(&black_cells),
            wgpu::BufferUsages::STORAGE,
        );

        let sensor_view = upload
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let output_view = output_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("develop bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: param_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: cfa_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: black_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&sensor_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&output_view),
                },
            ],
        });

        // ── 실행 ─────────────────────────────────────────────────────────
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("develop pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(
                tile.width.div_ceil(WORKGROUP_SIZE),
                tile.height.div_ceil(WORKGROUP_SIZE),
                1,
            );
        }

        // ── 결과 읽기 ────────────────────────────────────────────────────
        //
        // wgpu의 버퍼 복사는 행 바이트 수가 256의 배수여야 한다. 타일 폭이 그에
        // 맞지 않으면 패딩된 버퍼로 받아 CPU에서 잘라낸다.
        let unpadded_row = tile.width * 4;
        let padded_row = unpadded_row.div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop readback"),
            size: u64::from(padded_row) * u64::from(tile.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &output_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(tile.height),
                },
            },
            wgpu::Extent3d {
                width: tile.width,
                height: tile.height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            // 수신 측이 사라졌다면 알릴 곳이 없으므로 오류를 무시한다.
            let _ = tx.send(result);
        });
        device.poll(wgpu::PollType::Wait).ok();
        rx.recv()
            .map_err(|e| GpuError::DeviceUnavailable(format!("결과 대기 실패: {e}")))?
            .map_err(|e| GpuError::DeviceUnavailable(format!("버퍼 매핑 실패: {e}")))?;

        let mapped = slice.get_mapped_range();
        let mut pixels = Vec::with_capacity(unpadded_row as usize * tile.height as usize);
        for y in 0..tile.height {
            let start = y as usize * padded_row as usize;
            pixels.extend_from_slice(&mapped[start..start + unpadded_row as usize]);
        }
        drop(mapped);
        readback.unmap();

        Ok(pixels)
    }

    /// 업로드와 렌더링을 한 번에 수행한다.
    ///
    /// 한 번만 그릴 때 쓰는 편의 함수다. 파라미터를 바꿔 반복 렌더링할 때는
    /// [`Self::upload`]와 [`Self::render`]를 나눠 써야 한다.
    pub fn render_tile(
        &self,
        ctx: &GpuContext,
        frame: &RawFrame,
        params: DevelopParams,
        tile: Tile,
    ) -> Result<Vec<u8>, GpuError> {
        let upload = self.upload(ctx, frame, tile, params.effective_scale())?;
        self.render(ctx, &upload, &frame.metadata, params, tile)
    }

    /// 주어진 축소 배율에서 안전한 최대 출력 타일 한 변 길이.
    ///
    /// 출력 타일이 덮는 센서 범위는 배율만큼 넓어지므로, 배율을 무시하고 타일 크기를
    /// 정하면 텍스처 한계를 넘는다. 실제로 그 실수를 한 번 했다 — 배율 6에서 출력
    /// 1380px 타일이 센서 8280px를 요구해 한계 8192를 넘었다.
    pub fn max_output_tile(ctx: &GpuContext, scale: u32) -> u32 {
        let scale = scale.max(1);
        let usable = ctx.max_texture_dimension().saturating_sub(2 * HALO);
        (usable / scale).max(1)
    }

    /// 이 디바이스가 처리할 수 있는 센서의 최대 한 변 길이.
    pub fn max_sensor_dimension(ctx: &GpuContext) -> u32 {
        ctx.max_texture_dimension()
    }
}

/// 화이트밸런스 계수를 녹색 기준으로 정규화한다.
///
/// 카메라가 기록하는 값은 정규화되어 있지 않다 — 실측에서 Canon은
/// `[1879, 1024, 1805, 1024]`처럼 1024 단위 정수로 나왔다. 그대로 곱하면 이미지가
/// 완전히 날아가므로 녹색을 1.0으로 맞춘다.
///
/// 녹색이 0이거나 유한하지 않으면 보정을 포기하고 전부 1.0을 쓴다. 잘못된 계수로
/// 검은 이미지를 내는 것보다 화이트밸런스가 틀린 이미지를 내는 편이 진단에 낫다.
fn normalized_wb(multipliers: &[f32; 4]) -> [f32; 4] {
    let g = multipliers[1];
    if !g.is_finite() || g <= 0.0 {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let mut out = [1.0f32; 4];
    for i in 0..4 {
        let m = multipliers[i] / g;
        out[i] = if m.is_finite() && m > 0.0 { m } else { 1.0 };
    }
    out
}

/// 초기 데이터를 담은 GPU 버퍼를 만든다.
fn create_init_buffer(
    device: &wgpu::Device,
    label: &str,
    data: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage,
    })
}

/// `u16` 슬라이스를 바이트로 본다.
fn bytemuck_u16(data: &[u16]) -> &[u8] {
    // SAFETY: u16은 POD이며 정렬이 더 엄격한 타입에서 덜 엄격한 u8로 보는 것은
    // 항상 안전하다. 길이는 요소 수 * 2다.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

/// `u32` 슬라이스를 바이트로 본다.
fn bytemuck_u32(data: &[u32]) -> &[u8] {
    // SAFETY: bytemuck_u16과 동일한 근거.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

/// `f32` 슬라이스를 바이트로 본다.
fn bytemuck_f32(data: &[f32]) -> &[u8] {
    // SAFETY: bytemuck_u16과 동일한 근거.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 화이트밸런스 정규화가 녹색을 1.0으로 맞춰야 한다.
    #[test]
    fn wb_is_normalized_to_green() {
        // Canon 실측값.
        let wb = normalized_wb(&[1879.0, 1024.0, 1805.0, 1024.0]);
        assert!((wb[1] - 1.0).abs() < 1e-6);
        assert!((wb[0] - 1.8350).abs() < 1e-3);
        assert!((wb[2] - 1.7627).abs() < 1e-3);
    }

    /// 쓸 수 없는 계수는 1.0으로 대체해야 한다.
    #[test]
    fn unusable_wb_falls_back_to_neutral() {
        assert_eq!(normalized_wb(&[2.0, 0.0, 1.5, 0.0]), [1.0; 4]);
        assert_eq!(normalized_wb(&[2.0, f32::NAN, 1.5, 0.0]), [1.0; 4]);

        // 녹색은 정상이고 다른 채널만 이상한 경우, 그 채널만 1.0으로 둔다.
        let wb = normalized_wb(&[2.0, 1.0, 0.0, 0.0]);
        assert_eq!(wb[0], 2.0);
        assert_eq!(wb[2], 1.0);
    }

    /// 베이어와 X-Trans가 같은 표현으로 평탄화되어야 한다.
    #[test]
    fn cfa_patterns_flatten_uniformly() {
        let bayer = CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ]);
        let (size, cells) = flatten_cfa(&bayer);
        assert_eq!(size, [2, 2]);
        assert_eq!(cells, vec![0, 1, 1, 2]);

        let (size, cells) = flatten_cfa(&CfaPattern::XTrans([CfaColor::Green; 36]));
        assert_eq!(size, [6, 6]);
        assert_eq!(cells.len(), 36);
        assert!(cells.iter().all(|c| *c == 1));

        // CFA가 없는 경우에도 셰이더가 조회할 수 있는 유효한 패턴이 나와야 한다.
        let (size, cells) = flatten_cfa(&CfaPattern::Monochrome);
        assert_eq!(size, [1, 1]);
        assert_eq!(cells, vec![1]);
    }

    /// 유니폼 구조체가 셰이더 기대 크기와 맞아야 한다.
    ///
    /// WGSL의 vec4 정렬 때문에 `black_per_channel`이 16바이트 경계에서 시작해야
    /// 한다. 어긋나면 조용히 잘못된 값이 들어가므로 크기로 검사한다.
    #[test]
    fn shader_params_layout_is_aligned() {
        let size = size_of::<ShaderParams>();
        assert_eq!(size % 16, 0, "유니폼 구조체는 16바이트 배수여야 한다");
        // vec2 * 4(32) + vec2(8) + f32*2(8) + vec4*4(64) + f32(4) + u32(4)
        // vec2*4(32) + vec2(8) + f32*2(8) + vec4*4(64) + f32(4) + u32(4) + pad(8)
        // + vec4(16) + vec2*2(16) + u32(4) + pad(12) = 176
        assert_eq!(size % 16, 0, "유니폼 구조체는 16바이트 배수여야 한다");
        assert_eq!(size, 176, "필드 구성이 바뀌었다 — 셰이더와 함께 확인할 것");
    }

    /// 타일 픽셀 수 계산이 u32 곱셈 오버플로 없이 이루어져야 한다.
    #[test]
    fn tile_pixel_count_does_not_overflow() {
        let tile = Tile {
            x: 0,
            y: 0,
            width: 100_000,
            height: 100_000,
        };
        assert_eq!(tile.pixel_count(), 10_000_000_000);
    }
}
