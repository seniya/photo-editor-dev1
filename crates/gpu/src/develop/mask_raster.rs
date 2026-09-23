//! 래스터 마스크 슬롯의 GPU 격자(바인드 그룹 2).
//!
//! 격자는 편집마다 바뀔 수 있고 센서 타일과 수명이 다르므로 타일별 그룹 0과 분리한다.
//! 네 슬롯 모두 항상 바인딩하며, 래스터가 아닌 슬롯이나 격자가 누락된 슬롯은 0으로 채운
//! 1×1 텍스처를 쓴다. CPU 기준([`photo_core::raster_mask::RasterMask::sample`])과 같은
//! 칸 중심·가장자리 유지 쌍선형 규칙을 하드웨어 선형 필터·clamp-to-edge로 재현한다.
//! 하드웨어 보간 가중치의 정밀도(보통 8비트 소수)만큼의 차이는 테스트 허용치로 둔다.
use crate::{GpuContext, GpuError};
use photo_core::masks::{MASK_COUNT, Masks, RasterId};
use photo_core::raster_mask::RasterMask;

/// 셰이더의 `@group(2)` 인덱스.
pub(super) const GROUP: u32 = 2;

/// 네 R8 텍스처와 선형 표본기의 레이아웃을 만든다.
pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let mut entries: Vec<_> = (0..MASK_COUNT as u32)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        })
        .collect();
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: MASK_COUNT as u32,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    });
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mask rasters"),
        entries: &entries,
    })
}

/// 업로드한 격자 묶음. 어떤 명세의 래스터 참조에 대응하는지 함께 기억한다.
pub(super) struct Bindings {
    pub(super) group: wgpu::BindGroup,
    /// 이 묶음이 준비된 슬롯별 참조. 렌더 명세의 참조와 다르면 렌더를 거부한다.
    pub(super) ids: [Option<RasterId>; MASK_COUNT],
    /// 슬롯별로 실제 격자를 올렸는지(래스터가 아니거나 누락이면 `false`).
    pub(super) present: [bool; MASK_COUNT],
    /// 슬롯별 격자 텍스처의 논리 바이트 합(1×1 대체 텍스처 포함).
    pub(super) bytes: u64,
    /// 저장되지 않은 화면 전용 격자(칠하는 중인 초안)의 세대. 0이면 참조 격자 그대로다.
    /// 참조 주소가 같아도 세대가 다르면 준비되지 않은 것으로 본다.
    pub(super) tag: u64,
    // 바인드 그룹이 참조하는 동안 텍스처를 살려 둔다.
    _textures: Vec<wgpu::Texture>,
}

impl Bindings {
    /// 명세의 래스터 슬롯에 격자를 올린다. 격자가 `None`인 래스터 슬롯은 누락으로 보고
    /// 덮음 0(CPU 기준과 같음)으로 둔다. 래스터가 아닌 슬롯에 격자를 주면 거부한다.
    pub(super) fn new(
        ctx: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        masks: Masks,
        rasters: &[Option<&RasterMask>; MASK_COUNT],
    ) -> Result<Self, GpuError> {
        let ids = masks.raster_ids();
        let device = ctx.device();
        let max = device.limits().max_texture_dimension_2d;
        let mut textures = Vec::with_capacity(MASK_COUNT);
        let mut bytes = 0;
        let mut present = [false; MASK_COUNT];
        for (slot, (id, raster)) in ids.iter().zip(rasters).enumerate() {
            let grid = match (id, raster) {
                (None, Some(_)) => {
                    return Err(GpuError::DeviceUnavailable(
                        "래스터가 아닌 마스크 슬롯에 격자를 줄 수 없습니다.".into(),
                    ));
                }
                (Some(_), Some(grid)) => {
                    present[slot] = true;
                    Some(*grid)
                }
                _ => None,
            };
            let (width, height, data) = match grid {
                Some(g) if g.width() > max || g.height() > max => {
                    return Err(GpuError::DeviceUnavailable(
                        "래스터 마스크가 GPU 텍스처 상한을 넘습니다.".into(),
                    ));
                }
                Some(g) => (g.width(), g.height(), g.alpha()),
                None => (1, 1, &[0u8][..]),
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mask raster"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            ctx.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            bytes += u64::from(width) * u64::from(height);
            textures.push(texture);
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mask raster sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let views: Vec<_> = textures
            .iter()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        let mut entries: Vec<_> = views
            .iter()
            .enumerate()
            .map(|(i, view)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: MASK_COUNT as u32,
            resource: wgpu::BindingResource::Sampler(&sampler),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mask rasters"),
            layout,
            entries: &entries,
        });
        Ok(Self {
            group,
            ids,
            present,
            bytes,
            tag: 0,
            _textures: textures,
        })
    }

    /// 렌더할 명세의 래스터 참조가 이 묶음과 같은지 확인한다. 오래된 격자로 그리지 않는다.
    pub(super) fn check(&self, masks: Masks) -> Result<(), GpuError> {
        if masks.raster_ids() == self.ids {
            Ok(())
        } else {
            Err(GpuError::DeviceUnavailable(
                "마스크 격자가 편집과 달라 다시 준비해야 합니다.".into(),
            ))
        }
    }
}
