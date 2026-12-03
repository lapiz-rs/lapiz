use std::{
    collections::BTreeMap,
    convert::identity,
    f32::consts::PI,
    fmt,
    sync::{Arc, LazyLock},
};

use anyhow::{Context as _, Result, bail};
use bevy_math::Rect;
use glam::{Vec2, Vec4};
use iced_core::widget::Void;
use lapiz_assets::store::AssetRegistry;
use lapiz_effect::{
    asset::EffectPassOutputSlotId,
    effect_nodes, random_oklch_hue_chroma,
    render::pass_output_ident,
    shader_graph::{
        GraphElement,
        builtin::{
            builtin_nodes, builtin_types,
            nodes::pass_io::PassInputNode,
            types::{
                compound::{ColorMetadata, ColorType, RectMetadata, RectType},
                handle::{LayerType, TextureReference, TextureType},
                layer_load_ident,
                primitive::{BoolType, F32Metadata, F32Type, I32Type, U32Type},
                vector::{ComponentMetadata, Vec2FType},
            },
        },
        graph::GraphResources,
        node::{
            ExtraShaderBody, GraphNode, GraphNodeCodeGenContext, GraphNodeCodeGenError,
            GraphNodeCreateSlotsContext, GraphNodeDefaultStateContext,
            GraphNodeInjectShaderBodyContext, GraphNodeOutputDef, GraphNodeOutputTarget,
            GraphNodeRegistry, GraphNodeUpdateContext, GraphNodeViewContext, PassOutputChoice,
            StatelessCommonGraphNode, stateless,
        },
        save::GraphValueTypeId,
        slot::{
            ErasedGraphLiteralUpdateMessage, ErasedGraphValueType, GraphDefaultInputSlot,
            GraphDefaultOutputSlot, GraphShaderStage, GraphValueType,
        },
        variable::GraphTypeRegistry,
    },
};
use lapiz_i18n::t;
use lapiz_image::{blend_modes::BlendMode, texel::TexelType};
use lapiz_render::{
    bind_group_entries::DynamicBindGroupEntries,
    bind_group_layout_entries::{
        DynamicBindGroupLayoutEntries, binding_types::storage_buffer_read_only_sized,
    },
};
use lapiz_wesl::codegen::{DeclList, StmtList, wgsl_decls, wgsl_stmts};
use lapiz_widgets::combo_box;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
#[allow(
    clippy::wildcard_imports,
    reason = "wesl quote macros resolve syntax types from this prelude"
)]
use wesl::syntax::*;
use wesl_quote::{quote_declaration, quote_statement};
use wgpu::{Buffer, Device, Queue, util::DeviceExt as _};

use crate::render::ComputedPenInput;

/// Foreground and background RGBA colors supplied as built-in uniforms when rendering a brush stroke.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct CanvasResources {
    pub foreground_color: Vec4,
    pub background_color: Vec4,
}

impl Default for CanvasResources {
    fn default() -> Self {
        Self {
            foreground_color: Vec4::ONE,
            background_color: Vec4::ZERO,
        }
    }
}

pub const SPACING_OUTPUT: &str = "spacing";
pub const MAIN_DAB_BUFFER: &str = "main_dab";
pub const STROKE_RESULT: &str = "stroke_result";

pub const FOREGROUND_COLOR_BUILTIN: &str = "foreground_color";
pub const BACKGROUND_COLOR_BUILTIN: &str = "background_color";
pub const TARGET_LAYER_BUILTIN: &str = "target_layer";
pub const SELECTION_BUILTIN: &str = "selection";
pub const HAS_SELECTION_BUILTIN: &str = "has_selection";
pub const BRUSH_SAMPLE_BUILTIN: &str = "brush_sample";
pub const INITIAL_PEN_INPUT_BUILTIN: &str = "initial_pen_input";
pub const MAIN_ACCUMULATE_BUFFER: &str = "main_accumulate";

/// Shader graph value type representing a [`ComputedPenInput`] storage buffer binding.
#[derive(Default, Clone)]
pub struct ComputedPenInputValueType;

impl GraphValueType for ComputedPenInputValueType {
    type ValueType = ComputedPenInput;
    type MetadataType = ();
    type PreparedShaderType = Buffer;
    type Message = ();

    fn id(&self) -> GraphValueTypeId {
        GraphValueTypeId::new("brush_computed_pen_input")
    }

    fn push_shader_layout(
        &self,
        name: &str,
        stage: GraphShaderStage,
        group: u32,
        binding: u32,
        bindings: DynamicBindGroupLayoutEntries,
        mut shader: DeclList,
    ) -> Result<(u32, DynamicBindGroupLayoutEntries, DeclList)> {
        if stage != GraphShaderStage::Input {
            bail!("computed pen input can only be a shader input");
        }
        let name = Ident::new(name.to_string());
        shader.push(quote_declaration! {
            @group(#group) @binding(#binding) var<storage, read> #name: brush::brush_types::ComputedPenInput;
        });
        let bindings =
            bindings.extend_with_indices(((binding, storage_buffer_read_only_sized(false, None)),));
        Ok((binding + 1, bindings, shader))
    }

    fn push_shader_binding<'a>(
        &self,
        _stage: GraphShaderStage,
        value: &'a wgpu::Buffer,
        binding: u32,
        bindings: DynamicBindGroupEntries<'a>,
    ) -> Result<(u32, DynamicBindGroupEntries<'a>)> {
        Ok((
            binding + 1,
            bindings.extend_with_indices(((binding, value.as_entire_binding()),)),
        ))
    }

    fn prepare_to_shader(
        &self,
        data: &ComputedPenInput,
        device: &Device,
        _queue: &Queue,
    ) -> Result<Buffer> {
        let mut storage = encase::StorageBuffer::new(Vec::new());
        storage.write(data)?;
        Ok(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("brush computed pen input"),
                contents: storage.as_ref(),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            }),
        )
    }

    fn default_literal(&self) -> ComputedPenInput {
        ComputedPenInput::default()
    }

    fn default_metadata(&self) -> Self::MetadataType {}

    fn wgsl_variable_type_name(&self) -> Option<&'static str> {
        None
    }
    fn hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(ComputedPenInputValueType)
    }
    fn view_literal(
        &self,
        _: &ComputedPenInput,
        _metadata: &Self::MetadataType,
        _assets: &AssetRegistry,
    ) -> GraphElement<'static, ()> {
        Void.into()
    }
    fn update_literal(&self, _: &mut ComputedPenInput, _metadata: &mut Self::MetadataType, _: ()) {}
    fn literal_to_code(&self, _: &ComputedPenInput) -> Option<Expression> {
        None
    }

    fn serialize_literal(
        &self,
        data: &Self::ValueType,
        _assets: &AssetRegistry,
    ) -> Result<toml::Value> {
        Ok(toml::Value::try_from(data)?)
    }

    fn deserialize_literal(
        &self,
        value: toml::Value,
        _assets: &AssetRegistry,
    ) -> Result<Self::ValueType> {
        Ok(Self::ValueType::deserialize(value)?)
    }

    fn serialize_metadata(&self, _metadata: &Self::MetadataType) -> Result<toml::Value> {
        Ok(toml::Value::Table(Default::default()))
    }

    fn deserialize_metadata(&self, _value: toml::Value) -> Result<Self::MetadataType> {
        Ok(())
    }
}

struct BrushNodeShaderBody {
    node: &'static str,
    decls: DeclList,
}

impl ExtraShaderBody for BrushNodeShaderBody {
    fn key(&self) -> String {
        self.node.into()
    }

    fn inject_body(&self, decls: &mut DeclList) {
        decls.extend(self.decls.clone());
    }
}

/// Shader graph node that outputs the current dab's canvas pixel position (`brush_sample.position`).
#[derive(Default, Clone)]
pub struct PenPositionNode;

#[stateless]
impl StatelessCommonGraphNode for PenPositionNode {
    fn id(&self) -> &'static str {
        "pen_position_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PenPositionNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("position".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(quote_statement! { let #output = #brush_sample.position; }.into())
    }
}

/// Shader graph node that outputs the current dab's normalized pen pressure (`brush_sample.pressure`).
#[derive(Default, Clone)]
pub struct PenPressureNode;

#[stateless]
impl StatelessCommonGraphNode for PenPressureNode {
    fn id(&self) -> &'static str {
        "pen_pressure_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PenPressureNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<F32Type>("pressure".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(quote_statement! { let #output = #brush_sample.pressure; }.into())
    }
}

/// Shader graph node that outputs the current dab's pen tilt vector (`brush_sample.tilt`).
#[derive(Default, Clone)]
pub struct PenTiltNode;

#[stateless]
impl StatelessCommonGraphNode for PenTiltNode {
    fn id(&self) -> &'static str {
        "pen_tilt_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PenTiltNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("tilt".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(quote_statement! { let #output = #brush_sample.tilt; }.into())
    }
}

/// Shader graph node that outputs the current dab's pen altitude and azimuth angles.
#[derive(Default, Clone)]
pub struct PenAngleNode;

#[stateless]
impl StatelessCommonGraphNode for PenAngleNode {
    fn id(&self) -> &'static str {
        "pen_angle_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PenAngleNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("altitude".into()),
            GraphDefaultOutputSlot::new::<F32Type>("azimuth".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let altitude = ctx.get_output(0)?;
        let azimuth = ctx.get_output(1)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(wgsl_stmts! {
            let #altitude = #brush_sample.angle.x;
            let #azimuth = #brush_sample.angle.y;
        })
    }
}

/// Shader graph node that outputs the current dab's stroke tangent angle and unit direction vector.
#[derive(Default, Clone)]
pub struct DrawDirectionNode;

#[stateless]
impl StatelessCommonGraphNode for DrawDirectionNode {
    fn id(&self) -> &'static str {
        "draw_direction_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(DrawDirectionNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("angle".into()),
            GraphDefaultOutputSlot::new::<Vec2FType>("direction".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let angle = ctx.get_output(0)?;
        let direction = ctx.get_output(1)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(wgsl_stmts! {
            let #angle = #brush_sample.draw_direction_angle;
            let #direction = #brush_sample.draw_direction_vec;
        })
    }
}

/// Shader graph node that outputs the sequential index of the current dab within the stroke.
#[derive(Default, Clone)]
pub struct DabIndexNode;

#[stateless]
impl StatelessCommonGraphNode for DabIndexNode {
    fn id(&self) -> &'static str {
        "dab_index_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(DabIndexNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<I32Type>("index".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(quote_statement! { let #output = i32(#brush_sample.dab_index); }.into())
    }
}

/// Shader graph node that outputs the cumulative arc-length distance traveled along the stroke.
#[derive(Default, Clone)]
pub struct StrokeDistanceNode;

#[stateless]
impl StatelessCommonGraphNode for StrokeDistanceNode {
    fn id(&self) -> &'static str {
        "stroke_distance_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(StrokeDistanceNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<F32Type>("distance".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(quote_statement! { let #output = #brush_sample.stroke_distance; }.into())
    }
}

/// Shader graph node that outputs the pen position recorded at the start of the stroke.
#[derive(Default, Clone)]
pub struct InitialPenPositionNode;

#[stateless]
impl StatelessCommonGraphNode for InitialPenPositionNode {
    fn id(&self) -> &'static str {
        "initial_pen_position_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(InitialPenPositionNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("position".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = initial_pen_input.position; }.into())
    }
}

/// Shader graph node that outputs the pen pressure recorded at the start of the stroke.
#[derive(Default, Clone)]
pub struct InitialPenPressureNode;

#[stateless]
impl StatelessCommonGraphNode for InitialPenPressureNode {
    fn id(&self) -> &'static str {
        "initial_pen_pressure_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(InitialPenPressureNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<F32Type>("pressure".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = initial_pen_input.pressure; }.into())
    }
}

/// Shader graph node that outputs the pen tilt vector recorded at the start of the stroke.
#[derive(Default, Clone)]
pub struct InitialPenTiltNode;

#[stateless]
impl StatelessCommonGraphNode for InitialPenTiltNode {
    fn id(&self) -> &'static str {
        "initial_pen_tilt_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(InitialPenTiltNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("tilt".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = initial_pen_input.tilt; }.into())
    }
}

/// Shader graph node that outputs the pen altitude and azimuth angles recorded at the start of the stroke.
#[derive(Default, Clone)]
pub struct InitialPenAngleNode;

#[stateless]
impl StatelessCommonGraphNode for InitialPenAngleNode {
    fn id(&self) -> &'static str {
        "initial_pen_angle_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(InitialPenAngleNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("altitude".into()),
            GraphDefaultOutputSlot::new::<F32Type>("azimuth".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let altitude = ctx.get_output(0)?;
        let azimuth = ctx.get_output(1)?;
        Ok(wgsl_stmts! {
            let #altitude = initial_pen_input.angle.x;
            let #azimuth = initial_pen_input.angle.y;
        })
    }
}

/// Shader graph node that outputs the initial stroke tangent angle and direction vector.
#[derive(Default, Clone)]
pub struct InitialDrawDirectionNode;

#[stateless]
impl StatelessCommonGraphNode for InitialDrawDirectionNode {
    fn id(&self) -> &'static str {
        "initial_draw_direction_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(InitialDrawDirectionNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("angle".into()),
            GraphDefaultOutputSlot::new::<Vec2FType>("direction".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let angle = ctx.get_output(0)?;
        let direction = ctx.get_output(1)?;
        Ok(wgsl_stmts! {
            let #angle = initial_pen_input.draw_direction_angle;
            let #direction = initial_pen_input.draw_direction_vec;
        })
    }
}

/// Shader graph node that outputs the current sample timestamp and stroke start timestamp.
#[derive(Default, Clone)]
pub struct TimeNode;

#[stateless]
impl StatelessCommonGraphNode for TimeNode {
    fn id(&self) -> &'static str {
        "time_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(TimeNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("now".into()),
            GraphDefaultOutputSlot::new::<F32Type>("stroke_begin".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let now = ctx.get_output(0)?;
        let stroke_begin = ctx.get_output(1)?;
        let brush_sample = Ident::new(BRUSH_SAMPLE_BUILTIN.to_string());
        Ok(wgsl_stmts! {
            let #now = #brush_sample.time.now;
            let #stroke_begin = #brush_sample.time.stroke_begin;
        })
    }
}

/// Shader graph node that outputs the 2D canvas pixel coordinate of the current compute invocation.
#[derive(Default, Clone)]
pub struct PixelPositionNode;

#[stateless]
impl StatelessCommonGraphNode for PixelPositionNode {
    fn id(&self) -> &'static str {
        "pixel_position_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PixelPositionNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("position".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = vec2f(dispatch_index); }.into())
    }
}

/// Shader graph node that masks a color to zero outside a given bounding rectangle.
#[derive(Default, Clone)]
pub struct FilterWithinBoundsNode;

#[stateless]
impl StatelessCommonGraphNode for FilterWithinBoundsNode {
    fn extra_shader_body(&self, mut ctx: GraphNodeInjectShaderBodyContext<'_>) {
        ctx.inject_extra_body(BrushNodeShaderBody {
            node: StatelessCommonGraphNode::id(self),
            decls: wgsl_decls! {
                fn filter_within_bounds(pixel: vec2i, color: vec4f, bounds: render::math::Rect) -> vec4f {
                    let pixelf = vec2f(pixel);
                    if any(pixelf < bounds.min) || any(pixelf >= bounds.max) {
                        return vec4f(0.0);
                    }
                    return color;
                }
            },
        });
    }

    fn id(&self) -> &'static str {
        "filter_within_bounds_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(FilterWithinBoundsNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "color".into(),
                Vec4::ZERO,
                ColorMetadata::new(F32Metadata::zero_to_one()),
            ),
            GraphDefaultInputSlot::new::<RectType>(
                "bounds".into(),
                Rect::default(),
                RectMetadata::new(
                    F32Metadata::new(-1000.0, 1000.0)
                        .step(1.0)
                        .allow_beyond_range(),
                ),
            ),
        ]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<ColorType>("color".into()),
            GraphDefaultOutputSlot::new::<RectType>("bounds".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let color = ctx.get_input(0)?;
        let bounds = ctx.get_input(1)?;
        let output_color = ctx.get_output(0)?;
        let output_bounds = ctx.get_output(1)?;
        Ok(wgsl_stmts! {
            let #output_color = filter_within_bounds(dispatch_index, #color, #bounds);
            let #output_bounds = #bounds;
        })
    }
}

/// Shader graph node that blends a source and destination color using a selectable [`BlendMode`].
#[derive(Default, Clone)]
pub struct BlendColorNode;

/// Persisted state for [`BlendColorNode`], storing the selected [`BlendMode`].
#[derive(Clone, Serialize, Deserialize)]
pub struct BlendColorNodeState {
    pub blend_mode: BlendMode,
}

/// UI messages emitted by blend-mode shader graph nodes.
#[derive(Clone)]
pub enum BlendModeNodeMessage {
    ModeChanged(BlendMode),
    LiteralUpdate(ErasedGraphLiteralUpdateMessage),
}

impl GraphNode for BlendColorNode {
    type State = BlendColorNodeState;
    type Message = BlendModeNodeMessage;

    fn id(&self) -> &'static str {
        "blend_color_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        BlendColorNodeState {
            blend_mode: BlendMode::Normal,
        }
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(BlendColorNode)
    }

    fn create_inputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        let color_metadata = ColorMetadata::new(F32Metadata::zero_to_one());
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "src_color".into(),
                Vec4::new(0.0, 0.0, 0.0, 1.0),
                color_metadata.clone(),
            ),
            GraphDefaultInputSlot::new::<ColorType>("dst_color".into(), Vec4::ZERO, color_metadata),
        ]
    }

    fn create_outputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                BlendMode::ALL
                    .to_vec()
                    .into_iter()
                    .map(BlendModeOption)
                    .collect::<Vec<_>>(),
                Some(BlendModeOption(state.blend_mode)),
                |option| BlendModeNodeMessage::ModeChanged(option.into_inner()),
            )
            .width(iced_core::Length::Fill),
            BlendModeNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            BlendModeNodeMessage::ModeChanged(mode) => state.blend_mode = mode,
            BlendModeNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let src = ctx.get_input(0)?;
        let dst = ctx.get_input(1)?;
        let output = ctx.get_output(0)?;
        let blend = Ident::new(state.blend_mode.shader_func().to_string());
        Ok(quote_statement! { let #output = image::blend_modes::#blend(#src, #dst); }.into())
    }
}

/// Shader graph node that blends an input color and opacity over the current pixel in the stroke accumulation buffer.
#[derive(Default, Clone)]
pub struct BlendWithInputNode;

/// Persisted state for [`BlendWithInputNode`] and [`BlendWithLayerNode`], storing the selected [`BlendMode`].
#[derive(Clone, Serialize, Deserialize)]
pub struct BlendWithBufferNodeState {
    pub blend_mode: BlendMode,
}

impl GraphNode for BlendWithInputNode {
    type State = BlendWithBufferNodeState;
    type Message = BlendModeNodeMessage;

    fn id(&self) -> &'static str {
        "blend_with_input_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        BlendWithBufferNodeState {
            blend_mode: BlendMode::Normal,
        }
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(BlendWithInputNode)
    }

    fn create_inputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "color".into(),
                Vec4::new(0.0, 0.0, 0.0, 1.0),
                ColorMetadata::new(F32Metadata::zero_to_one()),
            ),
            GraphDefaultInputSlot::new::<F32Type>(
                "opacity".into(),
                1.0,
                F32Metadata::zero_to_one(),
            ),
            GraphDefaultInputSlot::new::<BoolType>("in_selection".into(), true, ()),
        ]
    }

    fn create_outputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                BlendMode::ALL
                    .to_vec()
                    .into_iter()
                    .map(BlendModeOption)
                    .collect::<Vec<_>>(),
                Some(BlendModeOption(state.blend_mode)),
                |option| BlendModeNodeMessage::ModeChanged(option.into_inner()),
            )
            .width(iced_core::Length::Fill),
            BlendModeNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            BlendModeNodeMessage::ModeChanged(mode) => state.blend_mode = mode,
            BlendModeNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let color = ctx.get_input(0)?;
        let opacity = ctx.get_input(1)?;
        let in_selection = ctx.get_input(2)?;
        let output = ctx.get_output(0)?;

        let color_with_opacity = Ident::new(ctx.ident_generator.next_output());
        let selection_opacity = Ident::new(ctx.ident_generator.next_output());
        let load_selection = Ident::new(layer_load_ident(SELECTION_BUILTIN));
        let has_selection = Ident::new(HAS_SELECTION_BUILTIN.to_string());
        let blend = Ident::new(state.blend_mode.shader_func().to_string());
        Ok(wgsl_stmts! {
            let #selection_opacity = select(1.0, #load_selection(dispatch_index), #in_selection && (#has_selection != 0u));
            let #color_with_opacity = vec4f(#color.rgb, #color.a * #opacity * #selection_opacity);
            let #output = image::blend_modes::#blend(#color_with_opacity, main_accumulate_load(dispatch_index));
        })
    }
}

/// Shader graph node that blends an input color and opacity over the current pixel of the target canvas layer.
#[derive(Default, Clone)]
pub struct BlendWithLayerNode;

impl GraphNode for BlendWithLayerNode {
    type State = BlendWithBufferNodeState;
    type Message = BlendModeNodeMessage;

    fn id(&self) -> &'static str {
        "blend_with_layer_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        BlendWithBufferNodeState {
            blend_mode: BlendMode::Normal,
        }
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(BlendWithLayerNode)
    }

    fn create_inputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "color".into(),
                Vec4::new(0.0, 0.0, 0.0, 1.0),
                ColorMetadata::new(F32Metadata::zero_to_one()),
            ),
            GraphDefaultInputSlot::new::<F32Type>(
                "opacity".into(),
                1.0,
                F32Metadata::zero_to_one(),
            ),
        ]
    }

    fn create_outputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                BlendMode::ALL
                    .to_vec()
                    .into_iter()
                    .map(BlendModeOption)
                    .collect::<Vec<_>>(),
                Some(BlendModeOption(state.blend_mode)),
                |option| BlendModeNodeMessage::ModeChanged(option.into_inner()),
            )
            .width(iced_core::Length::Fill),
            BlendModeNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            BlendModeNodeMessage::ModeChanged(mode) => state.blend_mode = mode,
            BlendModeNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let color = ctx.get_input(0)?;
        let opacity = ctx.get_input(1)?;
        let output = ctx.get_output(0)?;
        let blend = Ident::new(state.blend_mode.shader_func().to_string());
        let target_layer_load = Ident::new(layer_load_ident(TARGET_LAYER_BUILTIN));
        Ok(quote_statement! {
            let #output = image::blend_modes::#blend(
                vec4f(#color.rgb, #color.a * #opacity),
                #target_layer_load(dispatch_index),
            );
        }
        .into())
    }
}

/// Display wrapper around [`BlendMode`] for combo box selection widgets in blend nodes.
#[derive(Clone)]
pub struct BlendModeOption(BlendMode);

impl BlendModeOption {
    fn into_inner(self) -> BlendMode {
        self.0
    }
}

impl fmt::Display for BlendModeOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl PartialEq for BlendModeOption {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// Shader graph node that samples a pixel color from the target canvas layer at a given position.
#[derive(Default, Clone)]
pub struct LayerPixelColorNode;

#[stateless]
impl StatelessCommonGraphNode for LayerPixelColorNode {
    fn id(&self) -> &'static str {
        "layer_pixel_color_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(LayerPixelColorNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<Vec2FType>(
            "position".into(),
            Vec2::ZERO,
            ComponentMetadata::new(
                F32Metadata::new(-1000.0, 1000.0)
                    .step(1.0)
                    .allow_beyond_range(),
            ),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let load = Ident::new(layer_load_ident(TARGET_LAYER_BUILTIN));
        let position = ctx.get_input(0)?;
        Ok(quote_statement! {
            let #output = #load(vec2i(#position));
        }
        .into())
    }
}

/// Shader graph node that samples a pixel color from the stroke accumulation buffer at a given position.
#[derive(Default, Clone)]
pub struct CurrentPixelColorNode;

#[stateless]
impl StatelessCommonGraphNode for CurrentPixelColorNode {
    fn id(&self) -> &'static str {
        "current_pixel_color_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(CurrentPixelColorNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<Vec2FType>(
            "position".into(),
            Vec2::ZERO,
            ComponentMetadata::new(
                F32Metadata::new(-1000.0, 1000.0)
                    .step(1.0)
                    .allow_beyond_range(),
            ),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let position = ctx.get_input(0)?;
        Ok(quote_statement! { let #output = main_accumulate_load(vec2i(#position)); }.into())
    }
}

/// Shader graph node that outputs the tile-aligned pixel bounding rectangle of the stroke accumulation buffer.
#[derive(Default, Clone)]
pub struct StrokeBoundsNode;

#[stateless]
impl StatelessCommonGraphNode for StrokeBoundsNode {
    fn id(&self) -> &'static str {
        "stroke_bounds_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(StrokeBoundsNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<RectType>("bounds".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        let tile_size = Ident::new(format!("{output}_tile_size"));
        Ok(wgsl_stmts! {
            let #tile_size = f32(image::image_tiling::TILE_SIZE);
            let #output = render::math::Rect(
                floor(vec2f(main_accumulate_bounds.xy) / #tile_size) * #tile_size,
                ceil(vec2f(main_accumulate_bounds.zw) / #tile_size) * #tile_size,
            );
        })
    }
}

/// Shader graph node that unions a dab bounding rectangle with the current stroke accumulation bounds.
#[derive(Default, Clone)]
pub struct AccumulateBoundsNode;

#[stateless]
impl StatelessCommonGraphNode for AccumulateBoundsNode {
    fn id(&self) -> &'static str {
        "accumulate_bounds_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(AccumulateBoundsNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<RectType>(
            "dab bounds".into(),
            Rect::default(),
            RectMetadata::new(
                F32Metadata::new(-1000.0, 1000.0)
                    .step(1.0)
                    .allow_beyond_range(),
            ),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<RectType>(
            "stroke bounds".into(),
        )]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let bounds = ctx.get_input(0)?;
        let output = ctx.get_output(0)?;
        Ok(quote_statement! {
            let #output = render::math::Rect(
                min((#bounds).min, vec2f(main_accumulate_bounds.xy)),
                max((#bounds).max, vec2f(main_accumulate_bounds.zw)),
            );
        }
        .into())
    }
}

/// Shader graph node that evaluates a rotated elliptical falloff mask and its bounding rectangle.
#[derive(Default, Clone)]
pub struct EllipticalMaskNode;

#[stateless]
impl StatelessCommonGraphNode for EllipticalMaskNode {
    fn extra_shader_body(&self, mut ctx: GraphNodeInjectShaderBodyContext<'_>) {
        ctx.inject_extra_body(BrushNodeShaderBody {
            node: StatelessCommonGraphNode::id(self),
            decls: wgsl_decls! {
                struct BrushMask {
                    bounds: render::math::Rect,
                    value: f32,
                }

                fn elliptical_mask(pixel: vec2f, center: vec2f, radii: vec2f, rotation: f32) -> BrushMask {
                    let relative = pixel - center;
                    let rotated = render::math::rotate_mat2x2(rotation) * relative;
                    let extent = vec2f(max(radii.x, radii.y));
                    let distance = render::math::sdf_ellipse(rotated, vec2f(0.0), radii);
                    return BrushMask(
                        render::math::Rect(center - extent, center + extent),
                        1.0 - smoothstep(0.0, 1.0, distance),
                    );
                }
            },
        });
    }

    fn id(&self) -> &'static str {
        "elliptical_mask_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(EllipticalMaskNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        let position_metadata = ComponentMetadata::new(
            F32Metadata::new(-1000.0, 1000.0)
                .step(1.0)
                .allow_beyond_range(),
        );
        vec![
            GraphDefaultInputSlot::new::<Vec2FType>("center".into(), Vec2::ZERO, position_metadata),
            GraphDefaultInputSlot::new::<Vec2FType>(
                "radii".into(),
                Vec2::splat(10.0),
                ComponentMetadata::new(
                    F32Metadata::new(0.1, 500.0)
                        .logarithmic()
                        .allow_beyond_range(),
                ),
            ),
            GraphDefaultInputSlot::new::<F32Type>(
                "rotation".into(),
                0.0,
                F32Metadata::new(-PI, PI).allow_beyond_range(),
            ),
        ]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("mask_value".into()),
            GraphDefaultOutputSlot::new::<RectType>("bounds".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let mask = Ident::new(ctx.ident_generator.next_output());
        let center = ctx.get_input(0)?;
        let radii = ctx.get_input(1)?;
        let rotation = ctx.get_input(2)?;
        let output_value = ctx.get_output(0)?;
        let output_bounds = ctx.get_output(1)?;
        Ok(wgsl_stmts! {
            let #mask = elliptical_mask(vec2f(dispatch_index), #center, #radii, #rotation);
            let #output_value = #mask.value;
            let #output_bounds = #mask.bounds;
        })
    }
}

/// Out-of-bounds sampling mode for [`PasteTextureNode`].
#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum PasteTextureMode {
    Clamp,
    #[default]
    Wrap,
}

impl PasteTextureMode {
    const ALL: [Self; 2] = [Self::Clamp, Self::Wrap];
}

impl fmt::Display for PasteTextureMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clamp => f.write_str(&t!("clamp")),
            Self::Wrap => f.write_str(&t!("wrap")),
        }
    }
}

/// Persisted state for [`PasteTextureNode`], storing the selected [`PasteTextureMode`].
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct PasteTextureNodeState {
    pub mode: PasteTextureMode,
}

/// UI message for [`PasteTextureNode`].
#[derive(Clone)]
pub enum PasteTextureNodeMessage {
    ModeChanged(PasteTextureMode),
    LiteralUpdate(ErasedGraphLiteralUpdateMessage),
}

/// Shader graph node that pastes a [`TextureType`] onto the canvas with offset, rotation, and scale.
#[derive(Clone, Default)]
pub struct PasteTextureNode;

impl GraphNode for PasteTextureNode {
    type State = PasteTextureNodeState;
    type Message = PasteTextureNodeMessage;

    fn extra_shader_body(&self, _: &Self::State, mut ctx: GraphNodeInjectShaderBodyContext<'_>) {
        ctx.inject_extra_body(BrushNodeShaderBody {
            node: GraphNode::id(self),
            decls: wgsl_decls! {
                fn paste_texture_clamp(
                    texture: texture_2d<u32>,
                    pixel: vec2f,
                    offset: vec2f,
                    rotation: f32,
                    scale: vec2f,
                ) -> vec4f {
                    if scale.x == 0.0 || scale.y == 0.0 {
                        return vec4f(0.0);
                    }
                    let tex_size = vec2f(textureDimensions(texture));
                    let inv = render::math::scale_rotate_transform_anchored_inv(scale, rotation, offset, tex_size * 0.5);
                    let tex_px = (inv * vec3f(pixel, 1.0)).xy;
                    if any(tex_px < vec2f(0.0)) || any(tex_px >= tex_size) {
                        return vec4f(0.0);
                    }
                    return image::texture_unpack::unpack_rgba8_texel(textureLoad(texture, vec2i(floor(tex_px)), 0));
                }

                fn paste_texture_wrap(
                    texture: texture_2d<u32>,
                    pixel: vec2f,
                    offset: vec2f,
                    rotation: f32,
                    scale: vec2f,
                ) -> vec4f {
                    if scale.x == 0.0 || scale.y == 0.0 {
                        return vec4f(0.0);
                    }
                    let tex_dims = textureDimensions(texture);
                    if tex_dims.x == 0u || tex_dims.y == 0u {
                        return vec4f(0.0);
                    }
                    let tex_size_f = vec2f(tex_dims);
                    let inv = render::math::scale_rotate_transform_anchored_inv(scale, rotation, offset, tex_size_f * 0.5);
                    let tex_px = (inv * vec3f(pixel, 1.0)).xy;
                    let tex_size = vec2i(tex_dims);
                    let wrapped = ((vec2i(floor(tex_px)) % tex_size) + tex_size) % tex_size;
                    return image::texture_unpack::unpack_rgba8_texel(textureLoad(texture, wrapped, 0));
                }
            },
        });
    }

    fn id(&self) -> &'static str {
        "paste_texture_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        Self::State::default()
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(PasteTextureNode)
    }

    fn create_inputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<TextureType>("texture".into(), TextureReference::NULL, ()),
            GraphDefaultInputSlot::new::<Vec2FType>(
                "offset".into(),
                Vec2::ZERO,
                ComponentMetadata::new(
                    F32Metadata::new(-1000.0, 1000.0)
                        .step(1.0)
                        .allow_beyond_range(),
                ),
            ),
            GraphDefaultInputSlot::new::<F32Type>(
                "rotation".into(),
                0.0,
                F32Metadata::new(-PI, PI).allow_beyond_range(),
            ),
            GraphDefaultInputSlot::new::<Vec2FType>(
                "scale".into(),
                Vec2::ONE,
                ComponentMetadata::new(
                    F32Metadata::new(0.01, 10.0)
                        .logarithmic()
                        .allow_beyond_range(),
                ),
            ),
        ]
    }

    fn create_outputs(
        &self,
        _: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                PasteTextureMode::ALL.to_vec(),
                Some(state.mode),
                PasteTextureNodeMessage::ModeChanged,
            )
            .width(iced_core::Length::Fill),
            PasteTextureNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            PasteTextureNodeMessage::ModeChanged(mode) => state.mode = mode,
            PasteTextureNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let texture = ctx.get_input(0)?;
        let offset = ctx.get_input(1)?;
        let rotation = ctx.get_input(2)?;
        let scale = ctx.get_input(3)?;
        let output = ctx.get_output(0)?;

        let fn_ident = Ident::new(
            match state.mode {
                PasteTextureMode::Clamp => "paste_texture_clamp",
                PasteTextureMode::Wrap => "paste_texture_wrap",
            }
            .to_string(),
        );
        Ok(quote_statement! {
            let #output = #fn_ident(#texture, vec2f(dispatch_index), #offset, #rotation, #scale);
        }
        .into())
    }
}

/// Shader graph node that samples the canvas selection mask value at a given pixel position.
#[derive(Default, Clone)]
pub struct SelectionMaskNode;

#[stateless]
impl StatelessCommonGraphNode for SelectionMaskNode {
    fn id(&self) -> &'static str {
        "selection_mask_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(SelectionMaskNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<Vec2FType>(
            "position".into(),
            Vec2::ZERO,
            ComponentMetadata::new(
                F32Metadata::new(-1000.0, 1000.0)
                    .step(1.0)
                    .allow_beyond_range(),
            ),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<F32Type>("value".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let input = ctx.get_input(0)?;
        let output = ctx.get_output(0)?;
        let load = Ident::new(layer_load_ident(SELECTION_BUILTIN));
        let has_selection = Ident::new(HAS_SELECTION_BUILTIN.to_string());
        Ok(quote_statement! {
            let #output = select(1.0, #load(vec2i(#input)), #has_selection != 0u);
        }
        .into())
    }
}

/// Shader graph node that outputs the active foreground color uniform.
#[derive(Default, Clone)]
pub struct ForegroundColorNode;

#[stateless]
impl StatelessCommonGraphNode for ForegroundColorNode {
    fn id(&self) -> &'static str {
        "foreground_color_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(ForegroundColorNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = foreground_color; }.into())
    }
}

/// Shader graph node that outputs the active background color uniform.
#[derive(Default, Clone)]
pub struct BackgroundColorNode;

#[stateless]
impl StatelessCommonGraphNode for BackgroundColorNode {
    fn id(&self) -> &'static str {
        "background_color_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(BackgroundColorNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let output = ctx.get_output(0)?;
        Ok(quote_statement! { let #output = background_color; }.into())
    }
}

pub static BRUSH_GRAPH_TYPES: LazyLock<Arc<GraphTypeRegistry>> =
    LazyLock::new(|| Arc::new(brush_graph_types()));

fn brush_graph_types() -> GraphTypeRegistry {
    let mut types = builtin_types();
    types.register_type::<ComputedPenInputValueType>();
    types
}

/// Shader graph node that outputs the computed dab spacing for the brush spacing effect.
#[derive(Clone, Default)]
pub struct OutputSpacingNode;

/// Persisted state for [`OutputSpacingNode`], storing its pass output slot ID and synchronized target.
#[derive(Deserialize, Serialize)]
pub struct OutputSpacingNodeState {
    pub id: EffectPassOutputSlotId,
    #[serde(skip)]
    output_choice: Option<PassOutputChoice>,
}

impl GraphNode for OutputSpacingNode {
    type State = OutputSpacingNodeState;
    type Message = ErasedGraphLiteralUpdateMessage;

    fn id(&self) -> &'static str {
        "output_spacing_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(OutputSpacingNode)
    }

    fn create_inputs(
        &self,
        _state: &Self::State,
        _ctx: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<F32Type>(
            "spacing".into(),
            1.0,
            F32Metadata::new(0.1, 500.0)
                .logarithmic()
                .allow_beyond_range(),
        )]
    }

    fn create_outputs(
        &self,
        _state: &Self::State,
        _ctx: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![]
    }

    fn default_state(&self, _ctx: GraphNodeDefaultStateContext<'_>) -> Self::State {
        OutputSpacingNodeState {
            id: EffectPassOutputSlotId::new(Uuid::new_v4()),
            output_choice: None,
        }
    }

    fn view<'a>(
        &self,
        _state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots(identity)
    }

    fn update(
        &self,
        _state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        ctx.update_literal(message);
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let ty = &state
            .output_choice
            .as_ref()
            .context("Output spacing target has not been synchronized")?
            .ty;
        let name = pass_output_ident(state.id);

        Ok(ty.read_output_slot_to_input_variable(&name, 0, &mut ctx)?)
    }

    fn as_pass_output(&self, state: &Self::State) -> Option<GraphNodeOutputDef> {
        let output_choice = state.output_choice.as_ref()?;
        Some(GraphNodeOutputDef {
            label: output_choice.label.clone(),
            ty: Some(output_choice.ty.clone()),
            id: state.id,
            target: GraphNodeOutputTarget::Effect(output_choice.target),
        })
    }

    fn on_available_pass_output_choices_changed(
        &self,
        state: &mut Self::State,
        new_outputs: Arc<[PassOutputChoice]>,
    ) -> bool {
        state.output_choice = new_outputs.first().cloned();
        false
    }
}

/// Shader graph node that outputs the rendered dab color and bounds for the brush main effect.
#[derive(Clone, Default)]
pub struct OutputMainDabBufferNode;

/// Persisted state for [`OutputMainDabBufferNode`], storing its pass output slot ID and synchronized target.
#[derive(Deserialize, Serialize)]
pub struct OutputMainDabBufferNodeState {
    pub id: EffectPassOutputSlotId,
    #[serde(skip)]
    output_choice: Option<PassOutputChoice>,
}

impl GraphNode for OutputMainDabBufferNode {
    type State = OutputMainDabBufferNodeState;
    type Message = ErasedGraphLiteralUpdateMessage;

    fn id(&self) -> &'static str {
        "output_main_dab_buffer_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(OutputMainDabBufferNode)
    }

    fn default_state(&self, _ctx: GraphNodeDefaultStateContext<'_>) -> Self::State {
        OutputMainDabBufferNodeState {
            id: EffectPassOutputSlotId::new(Uuid::new_v4()),
            output_choice: None,
        }
    }

    fn create_inputs(
        &self,
        _state: &Self::State,
        _ctx: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "color".into(),
                Vec4::ZERO,
                ColorMetadata::new(F32Metadata::zero_to_one()),
            ),
            GraphDefaultInputSlot::new::<RectType>(
                "bounds".into(),
                Rect::default(),
                RectMetadata::new(
                    F32Metadata::new(-1000.0, 1000.0)
                        .step(1.0)
                        .allow_beyond_range(),
                ),
            ),
        ]
    }

    fn create_outputs(
        &self,
        _state: &Self::State,
        _ctx: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        vec![]
    }

    fn view<'a>(
        &self,
        _state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots(identity)
    }

    fn update(
        &self,
        _state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        ctx.update_literal(message);
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let ty = &state
            .output_choice
            .as_ref()
            .context("Output main dab buffer target has not been synchronized")?
            .ty;
        let name = pass_output_ident(state.id);

        Ok(ty.read_output_slot_to_input_variable(&name, 0, &mut ctx)?)
    }

    fn as_pass_output(&self, state: &Self::State) -> Option<GraphNodeOutputDef> {
        let output = state.output_choice.as_ref()?;
        Some(GraphNodeOutputDef {
            label: output.label.clone(),
            ty: Some(output.ty.clone()),
            id: state.id,
            target: GraphNodeOutputTarget::Effect(output.target),
        })
    }

    fn on_available_pass_output_choices_changed(
        &self,
        state: &mut Self::State,
        new_outputs: Arc<[PassOutputChoice]>,
    ) -> bool {
        state.output_choice = new_outputs.first().cloned();
        false
    }
}

pub fn spacing_graph_nodes() -> GraphNodeRegistry {
    let mut nodes = builtin_nodes();
    nodes.register::<PassInputNode>();
    nodes.register::<OutputSpacingNode>();
    nodes.register::<PenPositionNode>();
    nodes.register::<PenPressureNode>();
    nodes.register::<PenAngleNode>();
    nodes.register::<PenTiltNode>();
    nodes.register::<DrawDirectionNode>();
    nodes.register::<DabIndexNode>();
    nodes.register::<InitialPenPositionNode>();
    nodes.register::<InitialPenPressureNode>();
    nodes.register::<InitialPenAngleNode>();
    nodes.register::<InitialPenTiltNode>();
    nodes.register::<InitialDrawDirectionNode>();
    nodes.register::<TimeNode>();
    nodes.register::<ForegroundColorNode>();
    nodes.register::<BackgroundColorNode>();
    nodes
}

pub fn main_graph_nodes() -> GraphNodeRegistry {
    let mut nodes = builtin_nodes();
    nodes.register::<PassInputNode>();
    nodes.register::<OutputMainDabBufferNode>();
    nodes.register::<PenPositionNode>();
    nodes.register::<PenPressureNode>();
    nodes.register::<PenAngleNode>();
    nodes.register::<PenTiltNode>();
    nodes.register::<DrawDirectionNode>();
    nodes.register::<DabIndexNode>();
    nodes.register::<StrokeDistanceNode>();
    nodes.register::<InitialPenPositionNode>();
    nodes.register::<InitialPenPressureNode>();
    nodes.register::<InitialPenAngleNode>();
    nodes.register::<InitialPenTiltNode>();
    nodes.register::<InitialDrawDirectionNode>();
    nodes.register::<TimeNode>();
    nodes.register::<PixelPositionNode>();
    nodes.register::<FilterWithinBoundsNode>();
    nodes.register::<BlendColorNode>();
    nodes.register::<LayerPixelColorNode>();
    nodes.register::<CurrentPixelColorNode>();
    nodes.register::<StrokeBoundsNode>();
    nodes.register::<AccumulateBoundsNode>();
    nodes.register::<EllipticalMaskNode>();
    nodes.register::<PasteTextureNode>();
    nodes.register::<BlendWithInputNode>();
    nodes.register::<BlendWithLayerNode>();
    nodes.register::<SelectionMaskNode>();
    nodes.register::<ForegroundColorNode>();
    nodes.register::<BackgroundColorNode>();
    nodes
}

pub fn postprocess_graph_nodes() -> GraphNodeRegistry {
    let mut nodes = effect_nodes();
    nodes.register::<PixelPositionNode>();
    nodes.register::<FilterWithinBoundsNode>();
    nodes.register::<BlendColorNode>();
    nodes.register::<LayerPixelColorNode>();
    nodes.register::<CurrentPixelColorNode>();
    nodes.register::<StrokeBoundsNode>();
    nodes.register::<EllipticalMaskNode>();
    nodes.register::<PasteTextureNode>();
    nodes.register::<BlendWithInputNode>();
    nodes.register::<BlendWithLayerNode>();
    nodes.register::<SelectionMaskNode>();
    nodes.register::<ForegroundColorNode>();
    nodes.register::<BackgroundColorNode>();
    nodes
}

pub fn brush_builtin_types(
    target_layer_format: TexelType,
    selection_layer_format: TexelType,
) -> BTreeMap<String, Arc<dyn ErasedGraphValueType>> {
    BTreeMap::from([
        (
            FOREGROUND_COLOR_BUILTIN.to_string(),
            Arc::new(ColorType) as Arc<dyn ErasedGraphValueType>,
        ),
        (BACKGROUND_COLOR_BUILTIN.to_string(), Arc::new(ColorType)),
        (HAS_SELECTION_BUILTIN.to_string(), Arc::new(U32Type)),
        (
            SELECTION_BUILTIN.to_string(),
            Arc::new(LayerType {
                texel_type: selection_layer_format,
            }),
        ),
        (
            TARGET_LAYER_BUILTIN.to_string(),
            Arc::new(LayerType {
                texel_type: target_layer_format,
            }),
        ),
    ])
}

pub fn main_builtin_types(
    target_layer_format: TexelType,
    selection_layer_format: TexelType,
) -> BTreeMap<String, Arc<dyn ErasedGraphValueType>> {
    let mut types = brush_builtin_types(target_layer_format, selection_layer_format);
    types.insert(
        BRUSH_SAMPLE_BUILTIN.into(),
        Arc::new(ComputedPenInputValueType),
    );
    types.insert(
        INITIAL_PEN_INPUT_BUILTIN.into(),
        Arc::new(ComputedPenInputValueType),
    );
    types.insert(
        MAIN_ACCUMULATE_BUFFER.into(),
        Arc::new(LayerType {
            texel_type: target_layer_format,
        }),
    );
    types
}

pub fn postprocess_builtin_types(
    target_layer_format: TexelType,
    selection_layer_format: TexelType,
) -> BTreeMap<String, Arc<dyn ErasedGraphValueType>> {
    let mut types = brush_builtin_types(target_layer_format, selection_layer_format);
    types.insert(
        MAIN_ACCUMULATE_BUFFER.into(),
        Arc::new(LayerType {
            texel_type: target_layer_format,
        }),
    );
    types
}

pub fn brush_graph_resources(
    registry: Arc<GraphNodeRegistry>,
    assets: AssetRegistry,
) -> GraphResources {
    GraphResources {
        type_registry: BRUSH_GRAPH_TYPES.clone(),
        node_registry: registry,
        assets,
    }
}
