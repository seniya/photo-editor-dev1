//! 래스터 마스크 슬롯의 GPU 격자(바인드 그룹 2).
//!
//! 격자는 편집마다 바뀔 수 있고 센서 타일과 수명이 다르므로 타일별 그룹 0과 분리한다.
//! 네 슬롯 모두 항상 바인딩하며, 래스터가 아닌 슬롯이나 격자가 누락된 슬롯은 0으로 채운
//! 1×1 텍스처를 쓴다. CPU 기준([`photo_core::raster_mask::RasterMask::sample`])과 같은
//! 칸 중심·가장자리 유지 쌍선형 규칙을 하드웨어 선형 필터·clamp-to-edge로 재현한다.
//! 하드웨어 보간 가중치의 정밀도(보통 8비트 소수)만큼의 차이는 테스트 허용치로 둔다.
//!
//! 같은 그룹의 바인딩 5·6은 텍스처·부분 대비·안개 제거의 안내 영상(촘촘·성김, 카메라 RGB
//! 평균, Rgba16Float)이다. 원본 좌표 표본과 선형 표본기를 마스크와 공유하므로 같은 그룹에
//! 둔다. 준비 전에는 0인 1×1 텍스처이며 셰이더는 준비 표시(`Params.guide.w`)로 판단한다.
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
    for binding in [GUIDE_FINE, GUIDE_COARSE] {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mask rasters"),
        entries: &entries,
    })
}

/// 안내 영상 촘촘한 층의 바인딩 번호.
const GUIDE_FINE: u32 = MASK_COUNT as u32 + 1;
/// 안내 영상 성긴 층의 바인딩 번호.
const GUIDE_COARSE: u32 = MASK_COUNT as u32 + 2;

/// 안내 영상 두 층의 GPU 텍스처. 사진(프레임)마다 한 번 올리고 편집과 무관하게 재사용한다.
#[derive(Clone)]
pub(super) struct GuideTextures {
    fine: wgpu::Texture,
    coarse: wgpu::Texture,
    /// 올린 안내 영상의 식별(`Arc` 주소). 0이면 준비 전(1×1 대체)이다.
    pub(super) key: usize,
    /// 대기광(카메라 RGB). 셰이더가 WB·색 행렬을 적용한다.
    pub(super) atmosphere: [f32; 3],
    /// 두 텍스처의 논리 바이트.
    pub(super) bytes: u64,
}

impl GuideTextures {
    /// 준비 전 대체: 0인 1×1 텍스처 두 장.
    pub(super) fn neutral(ctx: &GpuContext) -> Self {
        let empty = photo_core::guide::Layer {
            width: 1,
            height: 1,
            cells: vec![[0.0; 4]],
        };
        Self {
            fine: upload_layer(ctx, &empty),
            coarse: upload_layer(ctx, &empty),
            key: 0,
            atmosphere: [0.0; 3],
            bytes: 16,
        }
    }

    /// CPU에서 만든 안내 영상을 올린다. `key`는 같은 안내 영상의 재업로드를 피하는 식별이다.
    pub(super) fn new(
        ctx: &GpuContext,
        guide: &photo_core::guide::Guide,
        key: usize,
    ) -> Result<Self, GpuError> {
        let max = ctx.device().limits().max_texture_dimension_2d;
        if [&guide.fine, &guide.coarse]
            .iter()
            .any(|l| l.width == 0 || l.height == 0 || l.width > max || l.height > max)
        {
            return Err(GpuError::DeviceUnavailable(
                "안내 영상 크기가 GPU 상한을 벗어납니다.".into(),
            ));
        }
        Ok(Self {
            fine: upload_layer(ctx, &guide.fine),
            coarse: upload_layer(ctx, &guide.coarse),
            key,
            atmosphere: guide.atmosphere,
            bytes: 8 * u64::from(
                guide.fine.width * guide.fine.height + guide.coarse.width * guide.coarse.height,
            ),
        })
    }
}

/// 한 층을 Rgba16Float 텍스처로 올린다(선형 필터 가능 형식).
fn upload_layer(ctx: &GpuContext, layer: &photo_core::guide::Layer) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: layer.width,
        height: layer.height,
        depth_or_array_layers: 1,
    };
    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("local contrast guide"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = layer
        .cells
        .iter()
        .flatten()
        .flat_map(|v| f32_to_f16(*v).to_le_bytes())
        .collect();
    ctx.queue().write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(layer.width * 8),
            rows_per_image: Some(layer.height),
        },
        size,
    );
    texture
}

/// IEEE 754 binary16 변환(가장 가까운 값, 0~1 범위의 양수 전제·음수와 비정규도 처리).
fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa != 0 { 0x200 } else { 0 };
    }
    let e = exponent - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mantissa | 0x80_0000) >> (1 - e);
        let rounded = (m + 0x1000) >> 13;
        return sign | rounded as u16;
    }
    let rounded = ((e as u32) << 10 | (mantissa >> 13)) + u32::from(mantissa & 0x1000 != 0);
    sign | rounded as u16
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
    /// 같은 그룹에 묶은 안내 영상. 격자를 바꿔도 그대로 옮긴다.
    pub(super) guide: GuideTextures,
    // 바인드 그룹이 참조하는 동안 텍스처를 살려 둔다.
    textures: Vec<wgpu::Texture>,
    sampler: wgpu::Sampler,
}

impl Bindings {
    /// 명세의 래스터 슬롯에 격자를 올린다. 격자가 `None`인 래스터 슬롯은 누락으로 보고
    /// 덮음 0(CPU 기준과 같음)으로 둔다. 래스터가 아닌 슬롯에 격자를 주면 거부한다.
    pub(super) fn new(
        ctx: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        masks: Masks,
        rasters: &[Option<&RasterMask>; MASK_COUNT],
        guide: GuideTextures,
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
        let group = bind(ctx, layout, &textures, &sampler, &guide);
        Ok(Self {
            group,
            ids,
            present,
            bytes,
            tag: 0,
            guide,
            textures,
            sampler,
        })
    }

    /// 안내 영상만 바꾸고 같은 격자로 그룹을 다시 묶는다.
    pub(super) fn replace_guide(
        &mut self,
        ctx: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        guide: GuideTextures,
    ) {
        self.group = bind(ctx, layout, &self.textures, &self.sampler, &guide);
        self.guide = guide;
    }

    /// 격자·안내 영상 바이트 합.
    pub(super) fn byte_size(&self) -> u64 {
        self.bytes + self.guide.bytes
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

/// 네 격자·표본기·안내 영상 두 층을 그룹 2로 묶는다.
fn bind(
    ctx: &GpuContext,
    layout: &wgpu::BindGroupLayout,
    textures: &[wgpu::Texture],
    sampler: &wgpu::Sampler,
    guide: &GuideTextures,
) -> wgpu::BindGroup {
    let views: Vec<_> = textures
        .iter()
        .chain([&guide.fine, &guide.coarse])
        .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
        .collect();
    let mut entries: Vec<_> = views[..MASK_COUNT]
        .iter()
        .enumerate()
        .map(|(i, view)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: wgpu::BindingResource::TextureView(view),
        })
        .collect();
    entries.push(wgpu::BindGroupEntry {
        binding: MASK_COUNT as u32,
        resource: wgpu::BindingResource::Sampler(sampler),
    });
    for (binding, view) in [GUIDE_FINE, GUIDE_COARSE]
        .into_iter()
        .zip(&views[MASK_COUNT..])
    {
        entries.push(wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mask rasters"),
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// binary16 변환은 대표 값에서 표준과 같다.
    #[test]
    fn f16_conversion_matches_reference_values() {
        for (value, bits) in [
            (0.0f32, 0x0000u16),
            (1.0, 0x3c00),
            (0.5, 0x3800),
            (0.1, 0x2e66),
            (-2.0, 0xc000),
            (65504.0, 0x7bff),
            (1.0e-7, 0x0002),
        ] {
            assert_eq!(f32_to_f16(value), bits, "{value}");
        }
    }
}
