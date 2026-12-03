use std::{collections::HashMap, fmt, sync::OnceLock, time::Instant};

use anyhow::Result;
use bevy_math::IRect;
use encase::ShaderType;
use glam::{IVec2, Mat3, UVec2, UVec3};
use iced_core::Rectangle;
use lapiz_color::{platform::get_window_color_profile, shader::IccTransformShader};
use lapiz_image::{
    image::PACKAGE,
    layer::LayerId,
    texel::TexelType,
    tile::{GpuTileInfo, GpuTileStorage},
};
use lapiz_render::{
    bind_group_entries::BindGroupEntries,
    bind_group_layout_entries::{BindGroupLayoutEntries, binding_types},
    resources::{FullscreenVertex, GlobalSamplers},
    uniform_buffer::UniformBuffer,
    wesl_jit::compile_wesl_with_config_and_include,
};
use lapiz_widgets::shader;
use moxcms::ColorProfile;
use wesl_core::include_wesl;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendState, ColorTargetState, ColorWrites,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor, Device,
    Extent3d, FilterMode, FragmentState, LoadOp, Operations, PipelineLayoutDescriptor, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, SamplerDescriptor, ShaderModuleDescriptor, ShaderSource,
    ShaderStages, StorageTextureAccess, StoreOp, TextureDescriptor, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension,
};

use crate::{CanvasId, control::CanvasTransform};

pub const INTERMEDIATE_BUFFER_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
pub const ICC_TRANSFORM_SHADER_IDENT: &str = "calibrate_color";

/// GPU rendering pipeline for [`CanvasPrimitive`], performing tile-based compute evaluation, ICC color calibration, and fullscreen presentation.
#[derive(Debug)]
pub struct CanvasRenderer {
    outputs: HashMap<CanvasId, BindGroup>,
    render_pipeline: CanvasRenderPipeline,
    present_pipeline: CanvasPresentPipeline,
    root_texel_type: TexelType,
    selection_texel_type: TexelType,
    window_id: u64,
    monitor_name: String,
}

impl CanvasRenderer {
    fn ensure_pipeline(
        &mut self,
        device: &Device,
        root_texel_type: TexelType,
        selection_texel_type: TexelType,
        src_pr: &ColorProfile,
        window_id: u64,
        monitor_name: &str,
    ) -> Result<()> {
        if self.root_texel_type == root_texel_type
            && self.selection_texel_type == selection_texel_type
            && self.window_id == window_id
            && self.monitor_name == monitor_name
        {
            return Ok(());
        }

        let dst_pr = get_window_color_profile(window_id)?;
        let icc_transform = IccTransformShader::new(
            ICC_TRANSFORM_SHADER_IDENT,
            src_pr,
            &dst_pr,
            Default::default(),
            device,
        )?;
        self.render_pipeline = CanvasRenderPipeline::new(
            device,
            root_texel_type,
            selection_texel_type,
            &icc_transform,
        );
        self.root_texel_type = root_texel_type;
        self.selection_texel_type = selection_texel_type;
        self.window_id = window_id;
        self.monitor_name = monitor_name.to_owned();
        Ok(())
    }

    fn create_output_buffer(device: &Device, size: UVec2) -> Option<TextureView> {
        if size.x == 0 || size.y == 0 {
            return None;
        }

        let texture = device.create_texture(&TextureDescriptor {
            label: Some("canvas render buffer"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: INTERMEDIATE_BUFFER_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::STORAGE_BINDING
                | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Some(texture.create_view(&TextureViewDescriptor::default()))
    }

    fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        canvas_id: CanvasId,
        texture: &TextureView,
        canvas_transform: &CanvasTransform,
        image_size: UVec2,
        tile_storage: &GpuTileStorage,
        root_layer_id: LayerId,
        selection_layer_id: LayerId,
    ) {
        let tile_rect = GpuTileStorage::pixel_rect_to_tile(IRect {
            min: IVec2::ZERO,
            max: image_size.as_ivec2(),
        });
        // TODO: We should probably have a centralized time source.
        static FIRST_DRAW: OnceLock<Instant> = OnceLock::new();
        self.render_pipeline.prepare(
            device,
            queue,
            CanvasUniform {
                transform: canvas_transform.pixel_to_widget,
                inv_transform: canvas_transform.pixel_to_widget.inverse(),
                size: image_size,
                total_tile_count: tile_rect.size().as_uvec2(),
                tile_size: GpuTileStorage::TILE_SIZE,
                time: FIRST_DRAW.get_or_init(Instant::now).elapsed().as_secs_f32(),
            },
            texture,
            tile_storage,
            root_layer_id,
            selection_layer_id,
        );
        let output = self.present_pipeline.prepare(device, texture);
        self.outputs.insert(canvas_id, output);
    }

    fn dispatch(&self, device: &Device, queue: &Queue) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.render_pipeline.draw(&mut encoder);
        queue.submit([encoder.finish()]);
    }

    fn draw(
        &self,
        canvas_id: CanvasId,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        if let Some(output) = self.outputs.get(&canvas_id) {
            self.present_pipeline
                .present(encoder, target, clip_bounds, output);
        }
    }
}

impl shader::Pipeline for CanvasRenderer {
    fn new(device: &Device, _: &Queue, format: TextureFormat) -> Self {
        let fullscreen_vertex = FullscreenVertex::new(device);
        let global_samplers = GlobalSamplers::new(device);
        let render_pipeline = CanvasRenderPipeline::new(
            device,
            TexelType::RGBA8,
            TexelType::A8,
            &IccTransformShader::unmanaged(ICC_TRANSFORM_SHADER_IDENT, device).unwrap(),
        );
        let present_pipeline =
            CanvasPresentPipeline::new(device, format, &fullscreen_vertex, &global_samplers);
        Self {
            outputs: HashMap::new(),
            render_pipeline,
            present_pipeline,
            root_texel_type: TexelType::RGBA8,
            selection_texel_type: TexelType::A8,
            window_id: u64::MAX,
            monitor_name: Default::default(),
        }
    }

    fn trim(&mut self) {
        self.outputs.clear();
        self.render_pipeline.dispatch = None;
    }
}

/// Custom shader widget primitive containing the snapshot of canvas state needed by [`CanvasRenderer`] for a frame.
#[derive(Debug, Clone)]
pub struct CanvasPrimitive {
    pub canvas_id: CanvasId,
    pub image_size: UVec2,
    pub root_layer: LayerId,
    pub selection_layer: LayerId,
    pub root_texel_type: TexelType,
    pub selection_texel_type: TexelType,
    pub transform: CanvasTransform,
    pub tile_storage: GpuTileStorage,
    pub color_profile: ColorProfile,
    pub window_id: u64,
    pub monitor_name: String,
}

impl shader::Primitive for CanvasPrimitive {
    type Pipeline = CanvasRenderer;

    fn prepare(
        &self,
        renderer: &mut Self::Pipeline,
        device: &Device,
        queue: &Queue,
        bounds: &Rectangle,
        _: &shader::Viewport,
    ) {
        renderer
            .ensure_pipeline(
                device,
                self.root_texel_type,
                self.selection_texel_type,
                &self.color_profile,
                self.window_id,
                &self.monitor_name,
            )
            .ok();
        let Some(texture) = CanvasRenderer::create_output_buffer(
            device,
            UVec2::new(bounds.width.max(0.0) as u32, bounds.height.max(0.0) as u32),
        ) else {
            return;
        };
        renderer.prepare(
            device,
            queue,
            self.canvas_id,
            &texture,
            &self.transform,
            self.image_size,
            &self.tile_storage,
            self.root_layer,
            self.selection_layer,
        );
        // Submit each compute pass before the next primitive updates the shared uniform buffer.
        renderer.dispatch(device, queue);
    }

    fn render(
        &self,
        renderer: &Self::Pipeline,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        renderer.draw(self.canvas_id, encoder, target, clip_bounds);
    }
}

struct CanvasRenderPipeline {
    pipeline: ComputePipeline,
    main_layout: BindGroupLayout,
    trc_bind_group: BindGroup,
    uniform_buffer: UniformBuffer<CanvasUniform>,
    dispatch: Option<(BindGroup, UVec3)>,
}

impl fmt::Debug for CanvasRenderPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanvasRenderPipeline")
            .field("pipeline", &self.pipeline)
            .field("main_layout", &self.main_layout)
            .field("uniform_buffer", &self.uniform_buffer.buffer())
            .field("dispatch", &self.dispatch)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct CanvasUniform {
    transform: Mat3,
    inv_transform: Mat3,
    size: UVec2,
    total_tile_count: UVec2,
    tile_size: u32,
    time: f32,
}

impl CanvasRenderPipeline {
    fn new(
        device: &Device,
        root_texel_type: TexelType,
        selection_texel_type: TexelType,
        icc_transform: &IccTransformShader,
    ) -> Self {
        let main_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("canvas main layout"),
            entries: BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (
                    binding_types::texture_storage_2d_array(
                        root_texel_type.wgpu_format(),
                        StorageTextureAccess::ReadOnly,
                    ),
                    binding_types::storage_buffer_read_only::<GpuTileInfo>(false),
                    binding_types::uniform_buffer::<CanvasUniform>(false),
                    binding_types::texture_storage_2d(
                        INTERMEDIATE_BUFFER_FORMAT,
                        StorageTextureAccess::WriteOnly,
                    ),
                    binding_types::texture_storage_2d_array(
                        selection_texel_type.wgpu_format(),
                        StorageTextureAccess::ReadOnly,
                    ),
                    binding_types::storage_buffer_read_only::<GpuTileInfo>(false),
                ),
            )
            .as_ref(),
        });

        let (icc_shader, trc_entries) = icc_transform.compile(1, 0, ShaderStages::COMPUTE);
        let trc_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("canvas TRC layout"),
            entries: &trc_entries,
        });
        let trc_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("canvas TRC bind group"),
            layout: &trc_layout,
            entries: &icc_transform.bindings(0),
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("canvas pipeline layout"),
            bind_group_layouts: &[Some(&main_layout), Some(&trc_layout)],
            immediate_size: 0,
        });
        let shader = compile_wesl_with_config_and_include(
            include_str!("shaders/canvas_render.wesl").into(),
            &[&PACKAGE],
            |resolver| {
                resolver.add_module(
                    "package::icc_transform".parse().unwrap(),
                    icc_shader.clone().into(),
                );
            },
            |_| {},
        )
        .unwrap();
        let shader_module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("canvas shader"),
            source: ShaderSource::Wgsl(shader.into()),
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("canvas pipeline"),
            layout: Some(&pipeline_layout),
            entry_point: Some("main"),
            module: &shader_module,
            compilation_options: Default::default(),
            cache: None,
        });
        let mut uniform_buffer = UniformBuffer::default();
        uniform_buffer.set_label(Some("canvas uniform buffer"));

        Self {
            pipeline,
            main_layout,
            trc_bind_group,
            uniform_buffer,
            dispatch: None,
        }
    }

    fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        uniform: CanvasUniform,
        target: &TextureView,
        tile_storage: &GpuTileStorage,
        root_layer_id: LayerId,
        selection_layer_id: LayerId,
    ) {
        self.uniform_buffer.set(uniform);
        self.uniform_buffer.write_buffer(device, queue);
        let Some(uniform_buffer) = self.uniform_buffer.binding() else {
            return;
        };
        let root_layer = tile_storage
            .get_layer_binding_or_empty(root_layer_id)
            .unwrap();
        let selection_layer = tile_storage
            .get_layer_binding_or_empty(selection_layer_id)
            .unwrap();
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("canvas render bind group"),
            layout: &self.main_layout,
            entries: BindGroupEntries::sequential((
                BindingResource::TextureView(&root_layer.texture),
                root_layer.tile_info_buffer.as_entire_binding(),
                uniform_buffer,
                BindingResource::TextureView(target),
                BindingResource::TextureView(&selection_layer.texture),
                selection_layer.tile_info_buffer.as_entire_binding(),
            ))
            .as_ref(),
        });
        let target_size = target.texture().size();
        self.dispatch = Some((
            bind_group,
            UVec3::new(
                target_size.width.div_ceil(16),
                target_size.height.div_ceil(16),
                1,
            ),
        ));
    }

    fn draw(&self, encoder: &mut CommandEncoder) {
        let Some((bind_group, workgroups)) = &self.dispatch else {
            return;
        };
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("canvas render pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_bind_group(1, &self.trc_bind_group, &[]);
        pass.dispatch_workgroups(workgroups.x, workgroups.y, workgroups.z);
    }
}

#[derive(Debug)]
struct CanvasPresentPipeline {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    sampler: Sampler,
}

impl CanvasPresentPipeline {
    fn new(
        device: &Device,
        format: TextureFormat,
        fullscreen_vertex: &FullscreenVertex,
        _: &GlobalSamplers,
    ) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("canvas present shader"),
            source: ShaderSource::Wgsl(include_wesl!("canvas_present").into()),
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("canvas present bind group layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("canvas present pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("canvas present pipeline"),
            layout: Some(&pipeline_layout),
            vertex: fullscreen_vertex.fullscreen_vertex_state(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::REPLACE),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("canvas present sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
        }
    }

    fn prepare(&self, device: &Device, src: &TextureView) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("canvas present bind group"),
            layout: &self.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(src),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    fn present(
        &self,
        encoder: &mut CommandEncoder,
        dst: &TextureView,
        clip_bounds: &Rectangle<u32>,
        bind_group: &BindGroup,
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("canvas present pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.set_viewport(
            clip_bounds.x as f32,
            clip_bounds.y as f32,
            clip_bounds.width as f32,
            clip_bounds.height as f32,
            0.0,
            1.0,
        );
        pass.draw(0..3, 0..1);
    }
}
