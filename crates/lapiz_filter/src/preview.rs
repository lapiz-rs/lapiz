use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

use bevy_math::{UVec2, Vec2};
use bytemuck::{Pod, Zeroable};
use iced_core::{
    Event, Point, Rectangle, Size,
    pointer::{self, mouse},
    window,
};
use lapiz_canvas::CanvasId;
use lapiz_image::{
    image::PACKAGE as IMAGE_PACKAGE,
    layer::LayerId,
    texel::TexelType,
    tile::{GpuTileStorage, LayerBinding},
};
use lapiz_render::{
    render::PACKAGE as RENDER_PACKAGE, resources::FullscreenVertex,
    wesl_jit::compile_wesl_with_config_and_include,
};
use lapiz_widgets::shader;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendState, BufferBindingType,
    BufferUsages, ColorTargetState, ColorWrites, CommandEncoder, Device, FragmentState, LoadOp,
    Operations, PipelineLayoutDescriptor, Queue, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    StoreOp, TextureFormat, TextureSampleType, TextureView, TextureViewDimension,
    util::{BufferInitDescriptor, DeviceExt as _},
};

const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PreviewTargetKey {
    canvas_id: CanvasId,
    layer_id: LayerId,
    image_size: UVec2,
}

pub(crate) struct FilterPreviewProgram {
    binding: Option<LayerBinding>,
    image_size: UVec2,
    target_key: PreviewTargetKey,
}

impl FilterPreviewProgram {
    pub(crate) fn new(
        binding: Option<LayerBinding>,
        canvas_id: CanvasId,
        layer_id: LayerId,
        image_size: UVec2,
    ) -> Self {
        Self {
            binding,
            image_size,
            target_key: PreviewTargetKey {
                canvas_id,
                layer_id,
                image_size,
            },
        }
    }
}

#[derive(Default)]
pub(crate) struct FilterPreviewState {
    target_key: Option<PreviewTargetKey>,
    offset: Vec2,
    zoom: f32,
    dragging: Option<Point>,
}

impl FilterPreviewState {
    fn ensure_fitted(&mut self, target_key: PreviewTargetKey, bounds_size: Size) {
        if self.target_key == Some(target_key) {
            return;
        }
        if bounds_size.width <= 0.0 || bounds_size.height <= 0.0 {
            return;
        }

        let (offset, zoom) = fit_image(target_key.image_size, bounds_size);
        self.target_key = Some(target_key);
        self.offset = offset;
        self.zoom = zoom;
        self.dragging = None;
    }
}

fn fit_image(image_size: UVec2, bounds_size: Size) -> (Vec2, f32) {
    let img_w = image_size.x.max(1) as f32;
    let img_h = image_size.y.max(1) as f32;
    let scale_x = bounds_size.width / img_w;
    let scale_y = bounds_size.height / img_h;
    let zoom = scale_x.min(scale_y).clamp(MIN_ZOOM, MAX_ZOOM);
    let fitted_w = img_w * zoom;
    let fitted_h = img_h * zoom;
    let offset = Vec2::new(
        (bounds_size.width - fitted_w) * 0.5,
        (bounds_size.height - fitted_h) * 0.5,
    );
    (offset, zoom)
}

impl<Message> shader::Program<Message> for FilterPreviewProgram {
    type State = FilterPreviewState;
    type Primitive = FilterPreviewPrimitive;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        state.ensure_fitted(self.target_key, bounds.size());

        match event {
            Event::Window(window::Event::Unfocused) => {
                if state.dragging.take().is_some() {
                    return Some(shader::Action::request_redraw());
                }
            }
            Event::Pointer(pointer_event) => match pointer_event {
                pointer::Event::PointerPressed { position, .. }
                    if pointer_event.is_primary_press() && bounds.contains(*position) =>
                {
                    state.dragging = Some(*position);
                    return Some(shader::Action::request_redraw().and_capture());
                }
                pointer::Event::PointerMoved { position, .. } => {
                    if let Some(last) = state.dragging {
                        state.offset += Vec2::new(position.x - last.x, position.y - last.y);
                        state.dragging = Some(*position);
                        return Some(shader::Action::request_redraw().and_capture());
                    }
                }
                pointer::Event::PointerReleased { .. }
                    if pointer_event.is_primary_release() && state.dragging.take().is_some() =>
                {
                    return Some(shader::Action::request_redraw().and_capture());
                }
                pointer::Event::WheelScrolled { delta } => {
                    if let Some(position) = cursor.position_over(bounds) {
                        let scroll = match delta {
                            mouse::ScrollDelta::Lines { y, .. } => *y,
                            mouse::ScrollDelta::Pixels { y, .. } => *y / 30.0,
                        };
                        let old_zoom = state.zoom.max(MIN_ZOOM);
                        let new_zoom = (old_zoom * 1.1_f32.powf(scroll)).clamp(MIN_ZOOM, MAX_ZOOM);
                        let cursor_local = Vec2::new(position.x - bounds.x, position.y - bounds.y);
                        let image_point = (cursor_local - state.offset) / old_zoom;
                        state.offset = cursor_local - image_point * new_zoom;
                        state.zoom = new_zoom;
                        return Some(shader::Action::request_redraw().and_capture());
                    }
                }
                _ => {}
            },
            _ => {}
        }

        None
    }

    fn draw(
        &self,
        state: &Self::State,
        _cursor: mouse::Cursor,
        bounds: Rectangle,
    ) -> Self::Primitive {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        let (offset, zoom) = if state.target_key == Some(self.target_key) {
            (state.offset, state.zoom)
        } else {
            fit_image(self.image_size, bounds.size())
        };

        FilterPreviewPrimitive {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            binding: self.binding.clone(),
            image_size: self.image_size,
            offset,
            zoom,
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FilterPreviewPrimitive {
    id: u64,
    binding: Option<LayerBinding>,
    image_size: UVec2,
    offset: Vec2,
    zoom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PreviewUniform {
    bounds_origin_phys: [f32; 2],
    offset: [f32; 2],
    image_size: [u32; 2],
    zoom: f32,
    scale_factor: f32,
}

#[derive(Debug)]
pub(crate) struct FilterPreviewPipeline {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    prepared: HashMap<u64, BindGroup>,
}

fn compile_preview_shader() -> Result<String, anyhow::Error> {
    compile_wesl_with_config_and_include(
        include_str!("shaders/filter_preview.wesl").into(),
        &[&IMAGE_PACKAGE, &RENDER_PACKAGE],
        |_| {},
        |_| {},
    )
}

impl shader::Pipeline for FilterPreviewPipeline {
    fn new(device: &Device, _queue: &Queue, format: TextureFormat) -> Self {
        let fullscreen_vertex = FullscreenVertex::new(device);
        let wgsl = compile_preview_shader().expect("filter preview shader should compile");
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("filter preview shader"),
            source: ShaderSource::Wgsl(wgsl.into()),
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("filter preview bind group layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Uint,
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("filter preview pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("filter preview pipeline"),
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

        Self {
            pipeline,
            layout,
            prepared: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        self.prepared.clear();
    }
}

impl shader::Primitive for FilterPreviewPrimitive {
    type Pipeline = FilterPreviewPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &Device,
        _queue: &Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let scale_factor = viewport.scale_factor();
        let uniform = PreviewUniform {
            bounds_origin_phys: [bounds.x * scale_factor, bounds.y * scale_factor],
            offset: [self.offset.x, self.offset.y],
            image_size: [self.image_size.x, self.image_size.y],
            zoom: self.zoom.max(MIN_ZOOM),
            scale_factor,
        };
        let uniform_buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("filter preview uniform buffer"),
            contents: bytemuck::bytes_of(&uniform),
            usage: BufferUsages::UNIFORM,
        });
        let binding = self
            .binding
            .clone()
            .unwrap_or_else(|| GpuTileStorage::get_empty_layer_binding(TexelType::RGBA8));
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("filter preview bind group"),
            layout: &pipeline.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&binding.texture),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: binding.tile_info_buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ],
        });
        pipeline.prepared.insert(self.id, bind_group);
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        let Some(bind_group) = pipeline.prepared.get(&self.id) else {
            return;
        };

        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("filter preview render pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline.pipeline);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_shader_compiles_to_wgsl() {
        let wgsl = compile_preview_shader().expect("WESL compilation should succeed");
        assert!(wgsl.contains("fn fragment"));
    }

    #[test]
    fn fit_image_centers_and_scales_to_contain() {
        let (offset, zoom) = fit_image(UVec2::new(400, 200), Size::new(200.0, 200.0));
        assert!((zoom - 0.5).abs() < 1e-6);
        assert!((offset.x - 0.0).abs() < 1e-6);
        assert!((offset.y - 50.0).abs() < 1e-6);
    }
}
