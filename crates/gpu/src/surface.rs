//! 화면 서피스 설정 — 프레임을 창에 내보내기 위한 결정들.
//!
//! Phase 0의 파이프라인은 헤드리스 오프스크린으로만 동작했다(ADR-0005). 디스플레이가
//! 없어 창을 띄울 수 없었기 때문이며, 그 결과 **"GPU가 프레임을 만드는 시간"은
//! 측정했지만 "그 프레임이 화면에 도달하는 시간"은 측정하지 못했다.** 그것이
//! roadmap_01의 R5 리스크이고 [ADR-0006 §4](../../../docs/adr/ADR-0006-Phase-1-착수-판정.md)가
//! Phase 1 최초 과제로 배치한 항목이다.
//!
//! 이 모듈은 그 경로에서 **틀리기 쉬운 결정**을 한곳에 모은다. 서피스 포맷과 표시
//! 모드 선택은 잘못해도 오류가 나지 않고 **조용히 이상한 결과**를 낸다.

use photo_core::orientation::Orientation;

use crate::context::{GpuContext, GpuError};
use crate::develop::DevelopTargets;

/// 서피스 설정 결정.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceSetup {
    /// 서피스 텍스처 포맷.
    pub format: wgpu::TextureFormat,
    /// 표시 모드.
    pub present_mode: wgpu::PresentMode,
}

/// 현상 결과를 대상 사각형에 맞출 때 쓰는 정보.
///
/// `(총 출력 크기, 대상 사각형 (x, y, 폭, 높이))`이다. 대상 사각형만으로는 부족하다 —
/// 타일 좌표를 비율로 옮기려면 전체 출력 크기를 알아야 한다.
pub type BlitFit = ((u32, u32), (f32, f32, f32, f32));

/// 서피스 설정을 고른다.
///
/// ## 왜 sRGB 포맷을 피하는가 — 조용한 이중 적용
///
/// 현상 셰이더는 마지막에 `linear_to_srgb()`로 **sRGB 전달 함수를 직접 적용**해
/// `Rgba8Unorm`(비-sRGB)에 기록한다. 즉 출력 바이트는 이미 sRGB로 인코딩된 값이다.
///
/// 그런데 서피스 포맷을 `*UnormSrgb`로 고르면 하드웨어가 **한 번 더** 전달 함수를
/// 적용한다. 결과는 전체적으로 들뜨고 대비가 낮은 화면이며, **오류는 나지 않는다.**
/// 헤드리스 PNG 출력과 화면이 달라 보이는데 원인을 찾기 어려운 종류의 버그다.
///
/// 그래서 비-sRGB 포맷을 우선한다. 셰이더가 감마를 담당한다는 사실과 이 선택은
/// 한 쌍이며, 한쪽을 바꾸면 다른 쪽도 바꿔야 한다.
///
/// ## 왜 표시 모드를 고르게 하는가 — vsync는 측정을 왜곡한다
///
/// `Fifo`(vsync)는 프레임을 화면 주기에 맞춰 붙잡는다. 60Hz에서는 무엇을 측정해도
/// 16.67ms의 배수가 나오므로, **우리 코드가 2ms인지 15ms인지 구분할 수 없다.**
/// 그래서 측정할 때는 `Immediate`를, 실제 표시 품질을 볼 때는 `Fifo`를 쓴다.
///
/// `Fifo`는 명세상 항상 지원되므로 최후 수단으로 안전하다.
pub fn choose_surface_setup(
    caps: &wgpu::SurfaceCapabilities,
    prefer_no_vsync: bool,
) -> Result<SurfaceSetup, GpuError> {
    // 비-sRGB를 우선하고, 없으면 어쩔 수 없이 첫 포맷을 쓴다.
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .or_else(|| caps.formats.first().copied())
        .ok_or_else(|| {
            GpuError::DeviceUnavailable("서피스가 지원하는 포맷이 없습니다".to_string())
        })?;

    let present_mode = if prefer_no_vsync {
        // Immediate가 가장 정직하다. 없으면 Mailbox(삼중 버퍼)가 차선이며, 둘 다
        // 없으면 Fifo로 떨어진다 — 그 경우 측정값이 vsync에 붙는다는 것을 호출 측이
        // 알아야 하므로 `present_mode`를 그대로 노출한다.
        [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
            .into_iter()
            .find(|m| caps.present_modes.contains(m))
            .unwrap_or(wgpu::PresentMode::Fifo)
    } else {
        wgpu::PresentMode::Fifo
    };

    Ok(SurfaceSetup {
        format,
        present_mode,
    })
}

/// 현상해 둔 타일을 화면 서피스에 그리는 파이프라인.
///
/// ## 왜 복사가 아니라 렌더 패스인가
///
/// `copy_texture_to_texture`는 두 텍스처 포맷이 **정확히 같아야** 한다. 그런데
/// 파이프라인 출력은 [`OUTPUT_FORMAT`](crate::develop::OUTPUT_FORMAT)
/// (`Rgba8Unorm`)이고, 실측 결과 Linux/X11/Vulkan 서피스는 `Bgra8Unorm`만 지원한다.
/// 채널 순서가 달라 복사 호환이 아니므로 복사 경로가 아예 열리지 않았다.
///
/// 렌더 패스는 포맷 변환을 하드웨어가 처리하므로 어떤 서피스 포맷에서도 동작한다.
/// 복사보다 약간 비싸지만, 프레임 예산의 대부분이 남아 있는 상황에서 **경로를 하나로
/// 유지하는 편**이 두 경로를 두고 한쪽만 실제로 쓰이는 것보다 낫다.
///
/// 파이프라인은 서피스 포맷에 묶이므로, 포맷이 바뀌면 다시 만들어야 한다.
pub struct BlitPipeline {
    pipeline: wgpu::RenderPipeline,
    edited: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
}

impl BlitPipeline {
    /// 주어진 서피스 포맷용 파이프라인을 만든다.
    pub fn new(ctx: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let device = ctx.device();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/blit.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                // 정점 버퍼가 없다. 정점 좌표를 셰이더가 인덱스로부터 만든다.
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let edited = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_edit"),
                compilation_options: Default::default(),
                // 정점 버퍼가 없다. 정점 좌표를 셰이더가 인덱스로부터 만든다.
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_edit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // 확대·축소가 없는 1:1 경로이므로 nearest다. 선형 보간은 이득 없이 흐릿함만
        // 만든다.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blit sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        Self {
            pipeline,
            edited,
            layout,
            sampler,
            format,
        }
    }

    /// 이 파이프라인이 대상으로 삼는 서피스 포맷.
    ///
    /// 서피스를 재설정해 포맷이 바뀌면 파이프라인을 다시 만들어야 하므로, 호출 측이
    /// 확인할 수 있게 노출한다.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// 타일들을 대상 뷰의 지정 위치에 그린다.
    ///
    /// `placements[i]`는 `create_targets`에 넘긴 `tiles[i]`가 대상에서 차지할 좌상단
    /// 좌표다. **순서가 대응해야 한다.**
    ///
    /// 배치는 `set_viewport`로 한다. 타일마다 뷰포트를 옮기고 화면을 덮는 삼각형
    /// 하나를 그리면 정점 데이터 없이 정확한 위치에 그려진다.
    pub fn draw(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest_view: &wgpu::TextureView,
        dest_size: (u32, u32),
        placements: &[(u32, u32)],
    ) -> Result<(), GpuError> {
        self.draw_scaled(ctx, targets, dest_view, dest_size, placements, None, true)
    }

    /// 현상 결과를 대상의 지정 사각형에 **맞춰** 그린다.
    ///
    /// `fit`이 `Some((총출력크기, 대상사각형))`이면 타일을 그 사각형에 비례 배치한다.
    /// `None`이면 1:1로 그린다.
    ///
    /// ## 이음선을 만들지 않는 방법
    ///
    /// 배율이 정수가 아니면 타일 경계가 화소 사이에 놓인다. 각 타일의 폭을
    /// `round(폭 × 배율)`로 계산하면 인접 타일의 경계가 어긋나 한 줄이 비거나 겹친다.
    ///
    /// 그래서 **경계 좌표를 먼저 반올림하고 폭을 그 차이로 정한다.** 타일 n의 오른쪽
    /// 경계와 타일 n+1의 왼쪽 경계가 같은 식에서 나오므로 정확히 맞물린다.
    ///
    /// `clear`가 참이면 대상을 지운다. 사각형 밖에 이전 프레임이 남는 것을 막는다.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_scaled(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest_view: &wgpu::TextureView,
        dest_size: (u32, u32),
        placements: &[(u32, u32)],
        fit: Option<BlitFit>,
        clear: bool,
    ) -> Result<(), GpuError> {
        self.draw_transformed(
            ctx,
            targets,
            dest_view,
            dest_size,
            placements,
            fit,
            clear,
            Orientation::NORMAL,
        )
    }

    /// 전체 이미지의 방향을 타일 위치와 UV에 함께 적용해 표시와 내보내기를 일치시킨다.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_oriented(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest_view: &wgpu::TextureView,
        dest_size: (u32, u32),
        placements: &[(u32, u32)],
        fit: BlitFit,
        orientation: Orientation,
    ) -> Result<(), GpuError> {
        self.draw_transformed(
            ctx,
            targets,
            dest_view,
            dest_size,
            placements,
            Some(fit),
            true,
            orientation,
        )
    }

    /// 자르기·회전·확대된 타일을 공통 좌표 변환으로 그리고 이미지 영역에 클립한다.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_edited(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest: &wgpu::TextureView,
        size: (u32, u32),
        placements: &[(u32, u32)],
        fit: BlitFit,
        orientation: Orientation,
        spec: &photo_core::edit::EditSpec,
        clip: (u32, u32, u32, u32),
    ) -> Result<(), GpuError> {
        self.draw_edited_with(
            ctx,
            targets,
            dest,
            size,
            placements,
            fit,
            orientation,
            spec,
            clip,
            0.0,
        )
    }

    /// [`Self::draw_edited`]에 먼지 찾기 표시(G6)를 더한다. `spots`는 고주파 문턱값(부호화 밝기
    /// 차이, 0이면 끔)이다. 편집·저장·출력에는 영향이 없다.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_edited_with(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest: &wgpu::TextureView,
        size: (u32, u32),
        placements: &[(u32, u32)],
        fit: BlitFit,
        orientation: Orientation,
        spec: &photo_core::edit::EditSpec,
        clip: (u32, u32, u32, u32),
        spots: f32,
    ) -> Result<(), GpuError> {
        use wgpu::util::DeviceExt;
        if targets.tile_count() != placements.len() {
            return Err(GpuError::DeviceUnavailable("타일 수 오류".into()));
        }
        let ((sw, sh), (rx, ry, rw, rh)) = fit;
        let (ow, oh) = orientation.output_size(sw, sh);
        let geometry = photo_core::geometry::Geometry::new(ow, oh, spec);
        let mut slots = Vec::new();
        for ((texture, w, h), &(x, y)) in targets.outputs().zip(placements) {
            let mut vertices: Vec<[f32; 6]> = Vec::with_capacity(6);
            for [u, v] in [
                [0.0, 0.0],
                [1.0, 0.0],
                [0.0, 1.0],
                [0.0, 1.0],
                [1.0, 0.0],
                [1.0, 1.0],
            ] {
                let mut point = [
                    (x as f32 + u * w as f32) / sw as f32,
                    (y as f32 + v * h as f32) / sh as f32,
                ];
                if orientation.flip_x {
                    point[0] = 1.0 - point[0];
                }
                if orientation.flip_y {
                    point[1] = 1.0 - point[1];
                }
                if orientation.swap_xy {
                    point.swap(0, 1);
                }
                let (point, w) = geometry.forward_homogeneous(point);
                vertices.push([
                    ((rx + point[0] * rw) * 2.0 / size.0 as f32 - 1.0) * w,
                    (1.0 - (ry + point[1] * rh) * 2.0 / size.1 as f32) * w,
                    u,
                    v,
                    w,
                    spots,
                ]);
            }
            let buffer = ctx
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("구도 정점"),
                    contents: &vertices
                        .iter()
                        .flatten()
                        .flat_map(|v| v.to_le_bytes())
                        .collect::<Vec<_>>(),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let view = texture.create_view(&Default::default());
            let group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            slots.push((buffer, group));
        }
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("편집 구도 표시"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dest,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.05,
                            b: 0.06,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            // 이미지 사각형과 창/패널 경계의 교집합만 표시한다.
            let x0 = rx.max(clip.0 as f32).max(0.0).ceil() as u32;
            let y0 = ry.max(clip.1 as f32).max(0.0).ceil() as u32;
            let x1 = (rx + rw)
                .min((clip.0 + clip.2).min(size.0) as f32)
                .floor()
                .max(0.0) as u32;
            let y1 = (ry + rh)
                .min((clip.1 + clip.3).min(size.1) as f32)
                .floor()
                .max(0.0) as u32;
            if x1 > x0 && y1 > y0 {
                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                pass.set_pipeline(&self.edited);
                for (buffer, group) in &slots {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(0..6, 0..1);
                }
            }
        }
        ctx.queue().submit(Some(encoder.finish()));
        Ok(())
    }

    /// 방향 없는 기존 경로와 방향 적용 표시가 같은 블릿 구현을 공유한다.
    #[allow(clippy::too_many_arguments)]
    fn draw_transformed(
        &self,
        ctx: &GpuContext,
        targets: &DevelopTargets,
        dest_view: &wgpu::TextureView,
        dest_size: (u32, u32),
        placements: &[(u32, u32)],
        fit: Option<BlitFit>,
        clear: bool,
        orientation: Orientation,
    ) -> Result<(), GpuError> {
        if placements.len() != targets.tile_count() {
            return Err(GpuError::DeviceUnavailable(format!(
                "타일 수({})와 배치 좌표 수({})가 다릅니다",
                targets.tile_count(),
                placements.len()
            )));
        }

        let device = ctx.device();
        let queue = ctx.queue();
        let (dest_w, dest_h) = dest_size;

        // 바인드 그룹은 타일 텍스처를 참조하므로 패스가 끝날 때까지 살아 있어야 한다.
        // 타일 크기도 함께 들고 다녀야 뷰포트를 정할 수 있다.
        struct Slot {
            group: wgpu::BindGroup,
            width: u32,
            height: u32,
        }
        let slots: Vec<Slot> = targets
            .outputs()
            .map(|(texture, width, height)| {
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("blit bind group"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                Slot {
                    group,
                    width,
                    height,
                }
            })
            .collect();

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blit pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dest_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // 1:1로 그릴 때는 타일이 대상을 전부 덮으므로 지울 필요가 없다.
                        // Load가 Clear보다 싸고, 덮이지 않는 부분이 생기면 이전
                        // 프레임이 남는 것이 검은 띠보다 눈에 잘 띈다.
                        //
                        // 사각형에 맞춰 그릴 때는 사각형 밖이 남으므로 지운다.
                        load: if clear {
                            wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.05,
                                g: 0.05,
                                b: 0.06,
                                a: 1.0,
                            })
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);

            for (slot, &(dx, dy)) in slots.iter().zip(placements) {
                let (vx, vy, vw, vh) = match fit {
                    Some(((src_w, src_h), (rx, ry, rw, rh))) => {
                        if src_w == 0 || src_h == 0 {
                            continue;
                        }
                        let (mut dx, mut dy, mut tw, mut th) = (dx, dy, slot.width, slot.height);
                        if orientation.flip_x {
                            dx = src_w.saturating_sub(dx + tw);
                        }
                        if orientation.flip_y {
                            dy = src_h.saturating_sub(dy + th);
                        }
                        if orientation.swap_xy {
                            std::mem::swap(&mut dx, &mut dy);
                            std::mem::swap(&mut tw, &mut th);
                        }
                        let (out_w, out_h) = orientation.output_size(src_w, src_h);
                        let sx = rw / out_w as f32;
                        let sy = rh / out_h as f32;
                        // 경계를 먼저 반올림한다. 인접 타일이 같은 식을 쓰므로 맞물린다.
                        let x0 = (rx + dx as f32 * sx).round();
                        let x1 = (rx + (dx + tw) as f32 * sx).round();
                        let y0 = (ry + dy as f32 * sy).round();
                        let y1 = (ry + (dy + th) as f32 * sy).round();
                        (x0, y0, x1 - x0, y1 - y0)
                    }
                    None => (dx as f32, dy as f32, slot.width as f32, slot.height as f32),
                };

                // 대상 밖으로 나가는 타일은 건너뛴다. 창 크기가 바뀌는 도중에는 계획과
                // 서피스 크기가 한 프레임 어긋날 수 있다.
                if vx < 0.0 || vy < 0.0 || vx >= dest_w as f32 || vy >= dest_h as f32 {
                    continue;
                }
                let vw = vw.min(dest_w as f32 - vx);
                let vh = vh.min(dest_h as f32 - vy);
                if vw < 1.0 || vh < 1.0 {
                    continue;
                }

                pass.set_viewport(vx, vy, vw, vh, 0.0, 1.0);
                pass.set_bind_group(0, &slot.group, &[]);
                let flags = u32::from(orientation.flip_x)
                    | (u32::from(orientation.flip_y) << 1)
                    | (u32::from(orientation.swap_xy) << 2);
                pass.draw(0..3, flags..flags + 1);
            }
        }

        queue.submit(Some(encoder.finish()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 테스트용 능력 목록을 만든다.
    fn caps(
        formats: &[wgpu::TextureFormat],
        modes: &[wgpu::PresentMode],
        usages: wgpu::TextureUsages,
    ) -> wgpu::SurfaceCapabilities {
        wgpu::SurfaceCapabilities {
            formats: formats.to_vec(),
            present_modes: modes.to_vec(),
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages,
        }
    }

    /// sRGB 포맷이 먼저 제시되어도 비-sRGB를 골라야 한다.
    ///
    /// 셰이더가 감마를 이미 적용하므로, sRGB 서피스를 고르면 전달 함수가 두 번
    /// 적용되어 화면만 들뜬다. 오류가 나지 않는 종류의 버그여서 테스트로 고정한다.
    #[test]
    fn non_srgb_format_is_preferred() {
        let c = caps(
            &[
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Bgra8Unorm,
            ],
            &[wgpu::PresentMode::Fifo],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, false).expect("설정 선택");
        assert_eq!(s.format, wgpu::TextureFormat::Bgra8Unorm);
        assert!(!s.format.is_srgb(), "비-sRGB여야 한다");
    }

    /// 비-sRGB가 아예 없으면 첫 포맷으로 되돌아간다. 표시가 안 되는 것보다는 낫다.
    #[test]
    fn falls_back_to_srgb_when_no_choice() {
        let c = caps(
            &[wgpu::TextureFormat::Bgra8UnormSrgb],
            &[wgpu::PresentMode::Fifo],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, false).expect("설정 선택");
        assert_eq!(s.format, wgpu::TextureFormat::Bgra8UnormSrgb);
    }

    /// 포맷이 하나도 없으면 오류다. 서피스를 만들 수 없는 상태다.
    #[test]
    fn no_format_is_an_error() {
        let c = caps(
            &[],
            &[wgpu::PresentMode::Fifo],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        assert!(choose_surface_setup(&c, false).is_err());
    }

    /// 측정 모드에서는 vsync를 피한다. 붙잡히면 우리 코드의 비용을 알 수 없다.
    #[test]
    fn measurement_avoids_vsync() {
        let c = caps(
            &[wgpu::TextureFormat::Bgra8Unorm],
            &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, true).expect("설정 선택");
        assert_eq!(s.present_mode, wgpu::PresentMode::Immediate);
    }

    /// Immediate가 없으면 Mailbox를 쓴다.
    #[test]
    fn mailbox_is_second_choice_for_measurement() {
        let c = caps(
            &[wgpu::TextureFormat::Bgra8Unorm],
            &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Mailbox],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, true).expect("설정 선택");
        assert_eq!(s.present_mode, wgpu::PresentMode::Mailbox);
    }

    /// 둘 다 없으면 Fifo로 떨어지고, 호출 측이 그것을 알 수 있어야 한다.
    #[test]
    fn vsync_only_surface_is_reported_as_fifo() {
        let c = caps(
            &[wgpu::TextureFormat::Bgra8Unorm],
            &[wgpu::PresentMode::Fifo],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, true).expect("설정 선택");
        assert_eq!(s.present_mode, wgpu::PresentMode::Fifo);
    }

    /// 표시 품질 모드에서는 vsync를 쓴다. 찢김(tearing)이 보이면 안 된다.
    #[test]
    fn display_mode_uses_vsync() {
        let c = caps(
            &[wgpu::TextureFormat::Bgra8Unorm],
            &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate],
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let s = choose_surface_setup(&c, false).expect("설정 선택");
        assert_eq!(s.present_mode, wgpu::PresentMode::Fifo);
    }
}
