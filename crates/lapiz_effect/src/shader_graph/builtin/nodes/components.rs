use glam::{Vec2, Vec3, Vec4};
use iced_core::Length;
use lapiz_effect_derive::stateless;
use lapiz_i18n::Translated;
use lapiz_widgets::combo_box;
use wesl::syntax::{
    Declaration, DeclarationKind, Expression, FunctionCall, Ident, NamedComponentExpression, Span,
    Spanned, Statement, TypeExpression,
};
use wesl_quote::quote_statement;

use crate::{
    random_oklch_hue_chroma,
    shader_graph::{
        GraphElement,
        builtin::{
            nodes::VectorDimension,
            types::{
                compound::{ColorMetadata, ColorType},
                primitive::{F32Metadata, F32Type},
                vector::{ComponentMetadata, Vec2FType, Vec3FType, Vec4FType},
            },
        },
        node::{
            GraphNode, GraphNodeCodeGenContext, GraphNodeCodeGenError, GraphNodeCreateSlotsContext,
            GraphNodeDefaultStateContext, GraphNodeUpdateContext, GraphNodeViewContext,
            StatelessCommonGraphNode,
        },
        slot::{ErasedGraphLiteralUpdateMessage, GraphDefaultInputSlot, GraphDefaultOutputSlot},
    },
};

/// UI message emitted by [`SplitComponentsNode`] and [`CombineComponentsNode`].
#[derive(Clone)]
pub enum ComponentNodeMessage {
    DimensionChanged(VectorDimension),
    LiteralUpdate(ErasedGraphLiteralUpdateMessage),
}

/// Shader graph node that splits a 2D, 3D, or 4D vector into its scalar components ([`F32Type`]).
#[derive(Default, Clone)]
pub struct SplitComponentsNode;

impl GraphNode for SplitComponentsNode {
    type State = VectorDimension;
    type Message = ComponentNodeMessage;

    fn id(&self) -> &'static str {
        "split_components_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        VectorDimension::Vec2
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(SplitComponentsNode)
    }

    fn create_inputs(
        &self,
        state: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        let meta = F32Metadata::new(-1.0, 1.0).allow_beyond_range();
        let slot = match state {
            VectorDimension::Vec2 => GraphDefaultInputSlot::new::<Vec2FType>(
                "vector".into(),
                Vec2::ZERO,
                ComponentMetadata::new(meta),
            ),
            VectorDimension::Vec3 => GraphDefaultInputSlot::new::<Vec3FType>(
                "vector".into(),
                Vec3::ZERO,
                ComponentMetadata::new(meta),
            ),
            VectorDimension::Vec4 => GraphDefaultInputSlot::new::<Vec4FType>(
                "vector".into(),
                Vec4::ZERO,
                ComponentMetadata::new(meta),
            ),
        };
        vec![slot]
    }

    fn create_outputs(
        &self,
        state: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        match state {
            VectorDimension::Vec2 => vec![
                GraphDefaultOutputSlot::new::<F32Type>("x".into()),
                GraphDefaultOutputSlot::new::<F32Type>("y".into()),
            ],
            VectorDimension::Vec3 => vec![
                GraphDefaultOutputSlot::new::<F32Type>("x".into()),
                GraphDefaultOutputSlot::new::<F32Type>("y".into()),
                GraphDefaultOutputSlot::new::<F32Type>("z".into()),
            ],
            VectorDimension::Vec4 => vec![
                GraphDefaultOutputSlot::new::<F32Type>("x".into()),
                GraphDefaultOutputSlot::new::<F32Type>("y".into()),
                GraphDefaultOutputSlot::new::<F32Type>("z".into()),
                GraphDefaultOutputSlot::new::<F32Type>("w".into()),
            ],
        }
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                VectorDimension::ALL
                    .into_iter()
                    .map(Translated)
                    .collect::<Vec<_>>(),
                Some(Translated(*state)),
                |option| ComponentNodeMessage::DimensionChanged(option.into_inner()),
            )
            .width(Length::Fill),
            ComponentNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            ComponentNodeMessage::DimensionChanged(dimension) => *state = dimension,
            ComponentNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<String, GraphNodeCodeGenError> {
        let input_vector = ctx.get_input(0)?;
        let output_x = ctx.get_output(0)?;
        let output_y = ctx.get_output(1)?;

        match state {
            VectorDimension::Vec2 => Ok(format!(
                "{}\n{}\n",
                quote_statement! { let #output_x = #input_vector.x; },
                quote_statement! { let #output_y = #input_vector.y; }
            )),
            VectorDimension::Vec3 => {
                let output_z = ctx.get_output(2)?;
                Ok(format!(
                    "{}\n{}\n{}\n",
                    quote_statement! { let #output_x = #input_vector.x; },
                    quote_statement! { let #output_y = #input_vector.y; },
                    quote_statement! { let #output_z = #input_vector.z; }
                ))
            }
            VectorDimension::Vec4 => {
                let output_z = ctx.get_output(2)?;
                let output_w = ctx.get_output(3)?;
                Ok(format!(
                    "{}\n{}\n{}\n{}\n",
                    quote_statement! { let #output_x = #input_vector.x; },
                    quote_statement! { let #output_y = #input_vector.y; },
                    quote_statement! { let #output_z = #input_vector.z; },
                    quote_statement! { let #output_w = #input_vector.w; }
                ))
            }
        }
    }
}

/// Shader graph node that combines scalar components ([`F32Type`]) into a 2D, 3D, or 4D vector.
#[derive(Default, Clone)]
pub struct CombineComponentsNode;

impl GraphNode for CombineComponentsNode {
    type State = VectorDimension;
    type Message = ComponentNodeMessage;

    fn id(&self) -> &'static str {
        "combine_components_node"
    }

    fn default_state(&self, _: GraphNodeDefaultStateContext<'_>) -> Self::State {
        VectorDimension::Vec2
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(CombineComponentsNode)
    }

    fn create_inputs(
        &self,
        state: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultInputSlot> {
        let metadata = F32Metadata::new(-1.0, 1.0).allow_beyond_range();
        match state {
            VectorDimension::Vec2 => vec![
                GraphDefaultInputSlot::new::<F32Type>("x".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("y".into(), 0.0, metadata),
            ],
            VectorDimension::Vec3 => vec![
                GraphDefaultInputSlot::new::<F32Type>("x".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("y".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("z".into(), 0.0, metadata),
            ],
            VectorDimension::Vec4 => vec![
                GraphDefaultInputSlot::new::<F32Type>("x".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("y".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("z".into(), 0.0, metadata.clone()),
                GraphDefaultInputSlot::new::<F32Type>("w".into(), 0.0, metadata),
            ],
        }
    }

    fn create_outputs(
        &self,
        state: &Self::State,
        _: GraphNodeCreateSlotsContext<'_>,
    ) -> Vec<GraphDefaultOutputSlot> {
        let slot = match state {
            VectorDimension::Vec2 => GraphDefaultOutputSlot::new::<Vec2FType>("vector".into()),
            VectorDimension::Vec3 => GraphDefaultOutputSlot::new::<Vec3FType>("vector".into()),
            VectorDimension::Vec4 => GraphDefaultOutputSlot::new::<Vec4FType>("vector".into()),
        };
        vec![slot]
    }

    fn view<'a>(
        &self,
        state: &'a Self::State,
        ctx: GraphNodeViewContext<'a>,
    ) -> GraphElement<'a, Self::Message> {
        ctx.view_all_slots_with_header(
            combo_box(
                VectorDimension::ALL
                    .into_iter()
                    .map(Translated)
                    .collect::<Vec<_>>(),
                Some(Translated(*state)),
                |option| ComponentNodeMessage::DimensionChanged(option.into_inner()),
            )
            .width(Length::Fill),
            ComponentNodeMessage::LiteralUpdate,
        )
    }

    fn update(
        &self,
        state: &mut Self::State,
        message: Self::Message,
        mut ctx: GraphNodeUpdateContext<'_>,
    ) {
        match message {
            ComponentNodeMessage::DimensionChanged(dimension) => *state = dimension,
            ComponentNodeMessage::LiteralUpdate(message) => ctx.update_literal(message),
        }
    }

    fn generate_code(
        &self,
        state: &Self::State,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<String, GraphNodeCodeGenError> {
        let input_x = ctx.get_input(0)?;
        let input_y = ctx.get_input(1)?;
        let output_vector = ctx.get_output(0)?;

        match state {
            VectorDimension::Vec2 => Ok(format!(
                "{}\n",
                quote_statement! { let #output_vector = vec2f(#input_x, #input_y); }
            )),
            VectorDimension::Vec3 => {
                let input_z = ctx.get_input(2)?;
                Ok(format!(
                    "{}\n",
                    quote_statement! { let #output_vector = vec3f(#input_x, #input_y, #input_z); }
                ))
            }
            VectorDimension::Vec4 => {
                let input_z = ctx.get_input(2)?;
                let input_w = ctx.get_input(3)?;
                Ok(format!(
                    "{}\n",
                    quote_statement! { let #output_vector = vec4f(#input_x, #input_y, #input_z, #input_w); }
                ))
            }
        }
    }
}

/// Shader graph node that combines four scalar `r`, `g`, `b`, and `a` channels ([`F32Type`]) into a color ([`ColorType`]).
#[derive(Default, Clone)]
pub struct CombineColorComponentsNode;

#[stateless]
impl StatelessCommonGraphNode for CombineColorComponentsNode {
    fn id(&self) -> &'static str {
        "combine_color_components_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(CombineColorComponentsNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<F32Type>("r".into(), 0.0, F32Metadata::zero_to_one()),
            GraphDefaultInputSlot::new::<F32Type>("g".into(), 0.0, F32Metadata::zero_to_one()),
            GraphDefaultInputSlot::new::<F32Type>("b".into(), 0.0, F32Metadata::zero_to_one()),
            GraphDefaultInputSlot::new::<F32Type>("a".into(), 1.0, F32Metadata::zero_to_one()),
        ]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<String, GraphNodeCodeGenError> {
        let input_r = ctx.get_input(0)?;
        let input_g = ctx.get_input(1)?;
        let input_b = ctx.get_input(2)?;
        let input_a = ctx.get_input(3)?;
        let output_color = ctx.get_output(0)?;

        Ok(format!(
            "{}\n",
            quote_statement! { let #output_color = vec4f(#input_r, #input_g, #input_b, #input_a); }
        ))
    }
}

/// Shader graph node that splits a color ([`ColorType`]) into its four scalar `r`, `g`, `b`, and `a` channels ([`F32Type`]).
#[derive(Default, Clone)]
pub struct SplitColorComponentsNode;

#[stateless]
impl StatelessCommonGraphNode for SplitColorComponentsNode {
    fn id(&self) -> &'static str {
        "split_color_components_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(SplitColorComponentsNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<ColorType>(
            "color".into(),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
            ColorMetadata::new(F32Metadata::zero_to_one()),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![
            GraphDefaultOutputSlot::new::<F32Type>("r".into()),
            GraphDefaultOutputSlot::new::<F32Type>("g".into()),
            GraphDefaultOutputSlot::new::<F32Type>("b".into()),
            GraphDefaultOutputSlot::new::<F32Type>("a".into()),
        ]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<String, GraphNodeCodeGenError> {
        let input_color = ctx.get_input(0)?;
        let output_r = ctx.get_output(0)?;
        let output_g = ctx.get_output(1)?;
        let output_b = ctx.get_output(2)?;
        let output_a = ctx.get_output(3)?;

        Ok(format!(
            "{}\n{}\n{}\n{}\n",
            quote_statement! { let #output_r = #input_color.r; },
            quote_statement! { let #output_g = #input_color.g; },
            quote_statement! { let #output_b = #input_color.b; },
            quote_statement! { let #output_a = #input_color.a; }
        ))
    }
}
