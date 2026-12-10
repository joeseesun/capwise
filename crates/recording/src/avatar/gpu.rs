use super::{
    Pose,
    bezier::{BezierSurface, BodyFk, MeshVertex, PortraitDeformer},
    physics::PhysicsWorld,
    rig::{LoadedRig, PartRole, RigPartSpec},
};
use anyhow::{Context, anyhow};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use tiny_skia::Pixmap;
use wgpu::util::DeviceExt;

const RENDER_HEIGHT: u32 = 768;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 2],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    crop: [f32; 4],
    opacity: f32,
    mode: u32,
    _pad0: f32,
    _pad1: f32,
}

struct GpuPart {
    spec: RigPartSpec,
    bind_group: wgpu::BindGroup,
    stencil_write_ref: Option<u32>,
    stencil_clip_ref: Option<u32>,
}

struct OutputTarget {
    width: u32,
    height: u32,
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    stencil_view: wgpu::TextureView,
    readback_buf: wgpu::Buffer,
    padded_bytes_per_row: u32,
}

struct DrawCommand {
    part_index: usize,
    vertex_offset: u64,
    index_offset: u64,
    index_count: u32,
    opacity: f32,
    mode: u32,
    stencil_write: Option<u32>,
    stencil_clip: Option<u32>,
}

pub(crate) struct RigRenderFrame {
    pub pose: Pose,
    pub elapsed: f32,
    pub dt: f32,
    pub split: bool,
    pub transparent: bool,
    pub aspect_width: usize,
    pub aspect_height: usize,
}

pub(crate) struct WgpuRigRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sampler: wgpu::Sampler,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    pipeline_normal: wgpu::RenderPipeline,
    pipeline_stencil_write: wgpu::RenderPipeline,
    pipeline_stencil_clip: wgpu::RenderPipeline,
    rig_key: String,
    rig: Option<UploadedRig>,
    target: Option<OutputTarget>,
    physics: PhysicsWorld,
}

struct UploadedRig {
    canvas_width: f32,
    canvas_height: f32,
    pivots: super::rig::RigPivots,
    framing: super::rig::RigFraming,
    backdrop: [u8; 4],
    parts: Vec<GpuPart>,
}

impl WgpuRigRenderer {
    pub fn new() -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|error| anyhow!("No GPU adapter for 2.5D avatar renderer: {error}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cap-avatar-rig-device"),
            ..Default::default()
        }))
        .map_err(|error| anyhow!("Failed to create wgpu device for avatar renderer: {error}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cap-avatar-rig-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rig.wgsl").into()),
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cap-avatar-rig-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cap-avatar-uniform-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cap-avatar-texture-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cap-avatar-pipeline-layout"),
            bind_group_layouts: &[&uniform_layout, &texture_layout],
            push_constant_ranges: &[],
        });

        let pipeline_normal = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "cap-avatar-normal",
            wgpu::ColorWrites::ALL,
            wgpu::StencilFaceState::IGNORE,
        );
        let pipeline_stencil_write = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "cap-avatar-stencil-write",
            wgpu::ColorWrites::empty(),
            wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Always,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Replace,
            },
        );
        let pipeline_stencil_clip = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            "cap-avatar-stencil-clip",
            wgpu::ColorWrites::ALL,
            wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Keep,
            },
        );

        Ok(Self {
            device,
            queue,
            sampler,
            uniform_layout,
            texture_layout,
            pipeline_normal,
            pipeline_stencil_write,
            pipeline_stencil_clip,
            rig_key: String::new(),
            rig: None,
            target: None,
            physics: PhysicsWorld::default(),
        })
    }

    pub fn load_rig(&mut self, key: &str, loaded: &LoadedRig) {
        if self.rig_key == key && self.rig.is_some() {
            return;
        }
        let mut mask_ids: HashMap<String, u32> = HashMap::new();
        let mut next_mask = 1_u32;
        for part in &loaded.parts {
            if let Some(mask_name) = &part.spec.clip_by
                && !mask_ids.contains_key(mask_name)
            {
                mask_ids.insert(mask_name.clone(), next_mask);
                next_mask += 1;
            }
        }

        let mut parts = Vec::with_capacity(loaded.parts.len());
        for part in &loaded.parts {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&part.spec.id),
                size: wgpu::Extent3d {
                    width: part.width,
                    height: part.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &part.premul_rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(part.width * 4),
                    rows_per_image: Some(part.height),
                },
                wgpu::Extent3d {
                    width: part.width,
                    height: part.height,
                    depth_or_array_layers: 1,
                },
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&part.spec.id),
                layout: &self.texture_layout,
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
            let stencil_write_ref = mask_ids.get(&part.spec.id).copied();
            let stencil_clip_ref = part
                .spec
                .clip_by
                .as_ref()
                .and_then(|id| mask_ids.get(id).copied());
            parts.push(GpuPart {
                spec: part.spec.clone(),
                bind_group,
                stencil_write_ref,
                stencil_clip_ref,
            });
        }

        self.physics = PhysicsWorld::from_specs(&loaded.manifest.physics);
        self.rig = Some(UploadedRig {
            canvas_width: loaded.manifest.canvas.width as f32,
            canvas_height: loaded.manifest.canvas.height as f32,
            pivots: loaded.manifest.pivots,
            framing: loaded.manifest.framing,
            backdrop: loaded.manifest.backdrop,
            parts,
        });
        self.rig_key = key.to_string();
    }

    pub fn render(&mut self, frame: RigRenderFrame) -> anyhow::Result<Pixmap> {
        let RigRenderFrame {
            pose,
            elapsed,
            dt,
            split,
            transparent,
            aspect_width,
            aspect_height,
        } = frame;
        self.physics.update(pose, elapsed, dt);
        let out_h = RENDER_HEIGHT;
        let out_w = ((out_h as f32 * aspect_width as f32 / aspect_height.max(1) as f32).round()
            as u32)
            .clamp(64, 2560);
        self.ensure_target(out_w, out_h);

        let rig = self.rig.as_ref().context("No rig uploaded")?;
        let base_crop = if split {
            rig.framing.split
        } else {
            rig.framing.bubble
        };
        let canvas_aspect = rig.canvas_width / rig.canvas_height.max(1.);
        let out_aspect = out_w as f32 / out_h as f32;
        let visible_w = base_crop[3] * out_aspect / canvas_aspect;
        let center_x = base_crop[0] + base_crop[2] * 0.5;
        let crop = [
            center_x - visible_w * 0.5,
            base_crop[1],
            visible_w,
            base_crop[3],
        ];

        let body_sway = self.physics.sample("body").0;
        let is_layered = rig.parts.iter().any(|part| {
            matches!(
                part.spec.role,
                PartRole::MouthCavity | PartRole::EyeIrisL | PartRole::EyeIrisR
            )
        });

        let mut batch = DrawBatch::default();
        if !is_layered {
            let deformer = PortraitDeformer::new(
                rig.pivots,
                pose,
                elapsed,
                body_sway,
                self.physics.sample("hair_side_l"),
                self.physics.sample("hair_side_r"),
            );
            for (part_index, part) in rig.parts.iter().enumerate() {
                let Some((verts, indices, opacity)) =
                    deform_portrait_part(&part.spec, rig, &deformer, pose)
                else {
                    continue;
                };
                if opacity <= 0.004 {
                    continue;
                }
                batch.push_mesh(MeshDrawItem {
                    part_index,
                    verts,
                    indices,
                    opacity,
                    mode: 0,
                    stencil_write: None,
                    stencil_clip: part.stencil_clip_ref,
                });
            }
        } else {
            let fk = BodyFk::evaluate(pose, rig.pivots.neck, rig.pivots.head, elapsed, body_sway);
            let mut over_bangs: Vec<(usize, BezierSurface, f32)> = Vec::new();

            for (part_index, part) in rig.parts.iter().enumerate() {
                let (surface, opacity) = deform_part(&part.spec, rig, &fk, pose, &self.physics);
                if opacity <= 0.004 {
                    continue;
                }
                if part.spec.role == PartRole::HairBangs {
                    let mut shadow_surface = surface.clone();
                    shadow_surface.translate(pose.yaw * 0.004, 0.011 + pose.pitch * 0.004);
                    batch.push(DrawItem {
                        part_index,
                        surface: &shadow_surface,
                        mesh: part.spec.mesh,
                        opacity: 0.22,
                        mode: 2,
                        stencil_write: None,
                        stencil_clip: None,
                    });
                }
                if let Some(mask_ref) = part.stencil_write_ref {
                    batch.push(DrawItem {
                        part_index,
                        surface: &surface,
                        mesh: part.spec.mesh,
                        opacity,
                        mode: 1,
                        stencil_write: Some(mask_ref),
                        stencil_clip: None,
                    });
                }
                batch.push(DrawItem {
                    part_index,
                    surface: &surface,
                    mesh: part.spec.mesh,
                    opacity,
                    mode: 0,
                    stencil_write: None,
                    stencil_clip: part.stencil_clip_ref,
                });
                if part.spec.over_bangs_alpha > 0.01 {
                    over_bangs.push((part_index, surface, opacity * part.spec.over_bangs_alpha));
                }
            }

            for (part_index, surface, alpha) in over_bangs {
                let mesh = rig.parts[part_index].spec.mesh;
                batch.push(DrawItem {
                    part_index,
                    surface: &surface,
                    mesh,
                    opacity: alpha,
                    mode: 0,
                    stencil_write: None,
                    stencil_clip: None,
                });
            }
        }

        let all_vertices = batch.vertices;
        let all_indices = batch.indices;
        let commands = batch.commands;

        let align = self
            .device
            .limits()
            .min_uniform_buffer_offset_alignment
            .max(256) as usize;
        let uniform_count = commands.len().max(1);
        let mut uniform_bytes = vec![0_u8; uniform_count * align];
        for (i, cmd) in commands.iter().enumerate() {
            let u = Uniforms {
                crop,
                opacity: cmd.opacity,
                mode: cmd.mode,
                _pad0: 0.,
                _pad1: 0.,
            };
            let raw = bytemuck::bytes_of(&u);
            uniform_bytes[i * align..i * align + raw.len()].copy_from_slice(raw);
        }

        let uniform_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cap-avatar-uniforms"),
                contents: &uniform_bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let uniform_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cap-avatar-uniform-bg"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniform_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                }),
            }],
        });

        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cap-avatar-vertices"),
                contents: bytemuck::cast_slice(&all_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cap-avatar-indices"),
                contents: bytemuck::cast_slice(&all_indices),
                usage: wgpu::BufferUsages::INDEX,
            });

        let clear = if transparent {
            wgpu::Color::TRANSPARENT
        } else {
            wgpu::Color {
                r: f64::from(rig.backdrop[0]) / 255.,
                g: f64::from(rig.backdrop[1]) / 255.,
                b: f64::from(rig.backdrop[2]) / 255.,
                a: 1.0,
            }
        };

        let target = self.target.as_ref().context("Missing avatar GPU target")?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cap-avatar-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cap-avatar-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.stencil_view,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            for (i, cmd) in commands.iter().enumerate() {
                if let Some(mask_ref) = cmd.stencil_write {
                    pass.set_pipeline(&self.pipeline_stencil_write);
                    pass.set_stencil_reference(mask_ref);
                } else if let Some(clip_ref) = cmd.stencil_clip {
                    pass.set_pipeline(&self.pipeline_stencil_clip);
                    pass.set_stencil_reference(clip_ref);
                } else {
                    pass.set_pipeline(&self.pipeline_normal);
                }
                pass.set_bind_group(0, &uniform_bind_group, &[(i * align) as u32]);
                pass.set_bind_group(1, &rig.parts[cmd.part_index].bind_group, &[]);
                pass.set_vertex_buffer(0, vertex_buffer.slice(cmd.vertex_offset..));
                pass.set_index_buffer(
                    index_buffer.slice(cmd.index_offset..),
                    wgpu::IndexFormat::Uint16,
                );
                pass.draw_indexed(0..cmd.index_count, 0, 0..1);
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_bytes_per_row),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = target.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Wait);
        rx.recv()
            .context("Avatar GPU readback channel closed")?
            .map_err(|error| anyhow!("Avatar GPU readback failed: {error:?}"))?;

        let mapped = slice.get_mapped_range();
        let mut pixmap = Pixmap::new(target.width, target.height)
            .context("Failed to allocate avatar output pixmap")?;
        let unpadded = (target.width * 4) as usize;
        let padded = target.padded_bytes_per_row as usize;
        for (y, dst_row) in pixmap.data_mut().chunks_exact_mut(unpadded).enumerate() {
            let src = &mapped[y * padded..y * padded + unpadded];
            dst_row.copy_from_slice(src);
        }
        drop(mapped);
        target.readback_buf.unmap();
        Ok(pixmap)
    }

    fn ensure_target(&mut self, width: u32, height: u32) {
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height)
        {
            return;
        }
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cap-avatar-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let stencil_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cap-avatar-stencil"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let stencil_view = stencil_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = width * 4;
        let padded_bytes_per_row = unpadded.div_ceil(align) * align;
        let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cap-avatar-readback"),
            size: u64::from(padded_bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.target = Some(OutputTarget {
            width,
            height,
            color_tex,
            color_view,
            stencil_view,
            readback_buf,
            padded_bytes_per_row,
        });
    }
}

#[derive(Default)]
struct DrawBatch {
    vertices: Vec<GpuVertex>,
    indices: Vec<u16>,
    commands: Vec<DrawCommand>,
}

struct DrawItem<'a> {
    part_index: usize,
    surface: &'a BezierSurface,
    mesh: [u16; 2],
    opacity: f32,
    mode: u32,
    stencil_write: Option<u32>,
    stencil_clip: Option<u32>,
}

struct MeshDrawItem {
    part_index: usize,
    verts: Vec<MeshVertex>,
    indices: Vec<u16>,
    opacity: f32,
    mode: u32,
    stencil_write: Option<u32>,
    stencil_clip: Option<u32>,
}

impl DrawBatch {
    fn push(&mut self, item: DrawItem<'_>) {
        let (verts, indices) = item.surface.tessellate(item.mesh[0], item.mesh[1]);
        self.push_mesh(MeshDrawItem {
            part_index: item.part_index,
            verts,
            indices,
            opacity: item.opacity,
            mode: item.mode,
            stencil_write: item.stencil_write,
            stencil_clip: item.stencil_clip,
        });
    }

    fn push_mesh(&mut self, item: MeshDrawItem) {
        let vertex_offset = (self.vertices.len() * std::mem::size_of::<GpuVertex>()) as u64;
        let index_offset = (self.indices.len() * std::mem::size_of::<u16>()) as u64;
        self.vertices.extend(
            item.verts
                .into_iter()
                .map(|MeshVertex { position, uv }| GpuVertex { position, uv }),
        );
        let index_count = item.indices.len() as u32;
        self.indices.extend(item.indices);
        self.commands.push(DrawCommand {
            part_index: item.part_index,
            vertex_offset,
            index_offset,
            index_count,
            opacity: item.opacity,
            mode: item.mode,
            stencil_write: item.stencil_write,
            stencil_clip: item.stencil_clip,
        });
    }
}

fn deform_portrait_part(
    spec: &RigPartSpec,
    rig: &UploadedRig,
    deformer: &PortraitDeformer,
    pose: Pose,
) -> Option<(Vec<MeshVertex>, Vec<u16>, f32)> {
    let rect = [
        spec.bounds[0] as f32 / rig.canvas_width,
        spec.bounds[1] as f32 / rig.canvas_height,
        (spec.bounds[0] + spec.bounds[2]) as f32 / rig.canvas_width,
        (spec.bounds[1] + spec.bounds[3]) as f32 / rig.canvas_height,
    ];
    let mut opacity = spec.opacity.clamp(0., 1.);
    let left_eye = pose.left_eye.clamp(0., 1.);
    let right_eye = pose.right_eye.clamp(0., 1.);
    let mouth_open = pose.mouth.clamp(0., 1.);
    let smile = pose.smile.clamp(0., 1.);
    let funnel = pose.mouth_funnel.clamp(0., 1.);

    let (cols, rows) = match spec.role {
        PartRole::FaceBase | PartRole::Torso => (spec.mesh[0].max(26), spec.mesh[1].max(30)),
        PartRole::EyeClosedL | PartRole::EyeClosedR | PartRole::MouthLipOpen => {
            (spec.mesh[0].max(12), spec.mesh[1].max(10))
        }
        _ => (spec.mesh[0].max(10), spec.mesh[1].max(10)),
    };

    match spec.role {
        PartRole::NeckShadow => {
            opacity *= 0.80 + pose.pitch.max(0.) * 0.20;
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| p);
            Some((verts, indices, opacity))
        }
        PartRole::Blush => {
            opacity *= 0.45 + smile * 0.55;
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| p);
            Some((verts, indices, opacity))
        }
        PartRole::EyeClosedL => {
            opacity *= ((0.44 - left_eye) / 0.30).clamp(0., 1.);
            if opacity <= 0.004 {
                return None;
            }
            let center = rig.pivots.eye_l;
            let sy = 0.94 + (1. - left_eye) * 0.08;
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| {
                [p[0], center[1] + (p[1] - center[1]) * sy]
            });
            Some((verts, indices, opacity))
        }
        PartRole::EyeClosedR => {
            opacity *= ((0.44 - right_eye) / 0.30).clamp(0., 1.);
            if opacity <= 0.004 {
                return None;
            }
            let center = rig.pivots.eye_r;
            let sy = 0.94 + (1. - right_eye) * 0.08;
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| {
                [p[0], center[1] + (p[1] - center[1]) * sy]
            });
            Some((verts, indices, opacity))
        }
        PartRole::MouthLipOpen => {
            opacity *= ((mouth_open - 0.05) / 0.22).clamp(0., 1.);
            if opacity <= 0.004 {
                return None;
            }
            let center = rig.pivots.mouth;
            let sx =
                (1. + pose.mouth_width * 0.14 + smile * 0.08 - funnel * 0.18).clamp(0.78, 1.24);
            let sy = (0.76 + mouth_open * 0.34).clamp(0.74, 1.18);
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| {
                [
                    center[0] + (p[0] - center[0]) * sx,
                    center[1] + (p[1] - center[1]) * sy,
                ]
            });
            Some((verts, indices, opacity))
        }
        PartRole::HairSideL | PartRole::HairSideR => None,
        _ => {
            let (verts, indices) = deformer.tessellate_rect(rect, cols, rows, |p| p);
            Some((verts, indices, opacity))
        }
    }
}

fn deform_part(
    spec: &RigPartSpec,
    rig: &UploadedRig,
    fk: &BodyFk,
    pose: Pose,
    physics: &PhysicsWorld,
) -> (BezierSurface, f32) {
    let x0 = spec.bounds[0] as f32 / rig.canvas_width;
    let y0 = spec.bounds[1] as f32 / rig.canvas_height;
    let x1 = (spec.bounds[0] + spec.bounds[2]) as f32 / rig.canvas_width;
    let y1 = (spec.bounds[1] + spec.bounds[3]) as f32 / rig.canvas_height;
    let mut surface = BezierSurface::from_rect(x0, y0, x1, y1);
    let mut opacity = spec.opacity.clamp(0., 1.);

    let left_eye = pose.left_eye.clamp(0., 1.);
    let right_eye = pose.right_eye.clamp(0., 1.);
    let gaze = [pose.gaze_x.clamp(-1., 1.), pose.gaze_y.clamp(-1., 1.)];
    let mouth_open = pose.mouth.clamp(0., 1.);
    let smile = pose.smile.clamp(0., 1.);
    let funnel = pose.mouth_funnel.clamp(0., 1.);
    let has_mouth_cavity = rig
        .parts
        .iter()
        .any(|p| p.spec.role == PartRole::MouthCavity);

    match spec.role {
        PartRole::Torso => {
            surface.scale_about(rig.pivots.neck, 1., 1. + fk.breath * 1.4);
        }
        PartRole::NeckShadow => {
            surface.translate(pose.yaw * 0.006, pose.pitch.max(0.) * 0.008);
            opacity *= 0.85 + pose.pitch.max(0.) * 0.15;
        }
        PartRole::FaceBase => {
            surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.85);
        }
        PartRole::Blush => {
            surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.75);
            opacity *= 0.55 + smile * 0.45;
        }
        PartRole::EyeScleraL | PartRole::EyeLashesUpperL | PartRole::EyeLashesLowerL => {
            surface.apply_eyelid_curve(left_eye, smile, rig.pivots.eye_l[1]);
            opacity *= ((left_eye - 0.08) / 0.12).clamp(0., 1.);
        }
        PartRole::EyeScleraR | PartRole::EyeLashesUpperR | PartRole::EyeLashesLowerR => {
            surface.apply_eyelid_curve(right_eye, smile, rig.pivots.eye_r[1]);
            opacity *= ((right_eye - 0.08) / 0.12).clamp(0., 1.);
        }
        PartRole::EyeClosedL => {
            if has_mouth_cavity {
                opacity *= ((0.28 - left_eye) / 0.18).clamp(0., 1.);
                surface.translate(0., -smile * 0.004);
            } else {
                opacity *= ((0.44 - left_eye) / 0.30).clamp(0., 1.);
                surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.85);
            }
        }
        PartRole::EyeClosedR => {
            if has_mouth_cavity {
                opacity *= ((0.28 - right_eye) / 0.18).clamp(0., 1.);
                surface.translate(0., -smile * 0.004);
            } else {
                opacity *= ((0.44 - right_eye) / 0.30).clamp(0., 1.);
                surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.85);
            }
        }
        PartRole::EyeIrisL | PartRole::EyeIrisR => {
            let eye_open = if spec.role == PartRole::EyeIrisL {
                left_eye
            } else {
                right_eye
            };
            let eye_center = if spec.role == PartRole::EyeIrisL {
                rig.pivots.eye_l
            } else {
                rig.pivots.eye_r
            };
            surface.translate(
                gaze[0] * 0.022 + pose.yaw * 0.008,
                gaze[1] * 0.015 + pose.pitch * 0.005,
            );
            surface.scale_about(eye_center, 1. - smile * 0.04, 1. - smile * 0.04);
            opacity *= ((eye_open - 0.06) / 0.10).clamp(0., 1.);
        }
        PartRole::EyeHighlightMainL
        | PartRole::EyeHighlightMainR
        | PartRole::EyeHighlightSubL
        | PartRole::EyeHighlightSubR => {
            let is_left = matches!(
                spec.role,
                PartRole::EyeHighlightMainL | PartRole::EyeHighlightSubL
            );
            let eye_open = if is_left { left_eye } else { right_eye };
            let jelly = spec
                .physics_chain
                .as_deref()
                .map(|id| physics.sample(id).0)
                .unwrap_or([0., 0.]);
            let gain = if matches!(
                spec.role,
                PartRole::EyeHighlightSubL | PartRole::EyeHighlightSubR
            ) {
                1.4
            } else {
                1.0
            };
            surface.translate(
                gaze[0] * 0.024 + pose.yaw * 0.008 + jelly[0] * 0.45 * gain,
                gaze[1] * 0.016 + pose.pitch * 0.005 + jelly[1] * 0.45 * gain,
            );
            opacity *= ((eye_open - 0.12) / 0.14).clamp(0., 1.);
        }
        PartRole::BrowL => {
            surface.apply_brow_curve(pose.left_brow, pose.brow_angle, true);
        }
        PartRole::BrowR => {
            surface.apply_brow_curve(pose.right_brow, pose.brow_angle, false);
        }
        PartRole::MouthCavity | PartRole::MouthLipOpen => {
            if has_mouth_cavity || spec.role == PartRole::MouthCavity {
                surface.apply_mouth_deform(
                    rig.pivots.mouth,
                    mouth_open,
                    pose.mouth_width,
                    smile,
                    funnel,
                );
                opacity *= ((mouth_open - 0.04) / 0.10).clamp(0., 1.);
            } else {
                let sx =
                    (1. + pose.mouth_width * 0.14 + smile * 0.08 - funnel * 0.18).clamp(0.78, 1.24);
                let sy = (0.76 + mouth_open * 0.34).clamp(0.74, 1.18);
                surface.scale_about(rig.pivots.mouth, sx, sy);
                surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.85);
                opacity *= ((mouth_open - 0.05) / 0.22).clamp(0., 1.);
            }
        }
        PartRole::MouthTeeth => {
            surface.apply_mouth_deform(
                rig.pivots.mouth,
                mouth_open * 0.65,
                pose.mouth_width * 0.7,
                smile,
                funnel * 0.6,
            );
            surface.translate(0., -mouth_open * 0.004);
            opacity *= ((mouth_open - 0.06) / 0.12).clamp(0., 1.);
        }
        PartRole::MouthTongue => {
            surface.apply_mouth_deform(
                rig.pivots.mouth,
                mouth_open * 0.9,
                pose.mouth_width * 0.6,
                smile * 0.5,
                funnel,
            );
            surface.translate(0., mouth_open * 0.006);
            opacity *= ((mouth_open - 0.10) / 0.14).clamp(0., 1.);
        }
        PartRole::MouthClosed => {
            let sx = (1. + pose.mouth_width * 0.18 + smile * 0.16).clamp(0.75, 1.35);
            let sy = 1. + smile * 0.35;
            surface.scale_about(rig.pivots.mouth, sx, sy);
            for r in 0..4 {
                for c in 0..4 {
                    let u = c as f32 / 3.;
                    let edge = (u * 2. - 1.).abs();
                    surface.cp[r * 4 + c][1] -= smile * edge * edge * 0.014;
                }
            }
            opacity *= ((0.14 - mouth_open) / 0.10).clamp(0., 1.);
        }
        PartRole::BackHair | PartRole::HairSideL | PartRole::HairSideR | PartRole::HairBangs => {
            surface.apply_head_perspective(rig.pivots.head, pose.yaw, pose.pitch, 0.55);
        }
        PartRole::EarL
        | PartRole::EarR
        | PartRole::Nose
        | PartRole::Ahoge
        | PartRole::Accessory
        | PartRole::Custom => {}
    }

    if let Some(chain_id) = &spec.physics_chain
        && !matches!(
            spec.role,
            PartRole::EyeHighlightMainL
                | PartRole::EyeHighlightMainR
                | PartRole::EyeHighlightSubL
                | PartRole::EyeHighlightSubR
        )
    {
        let (mid, tip) = physics.sample(chain_id);
        surface.apply_pendulum_sway(mid, tip, spec.anchor_top, 1.0);
    }

    if spec.head_attached {
        surface.apply_head_fk(fk, rig.pivots.head, spec.parallax, pose);
    } else {
        surface.apply_body_fk(fk, rig.pivots.neck);
    }

    (surface, opacity)
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    write_mask: wgpu::ColorWrites,
    stencil_face: wgpu::StencilFaceState,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                ],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: wgpu::StencilState {
                front: stencil_face,
                back: stencil_face,
                read_mask: 0xff,
                write_mask: 0xff,
            },
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
