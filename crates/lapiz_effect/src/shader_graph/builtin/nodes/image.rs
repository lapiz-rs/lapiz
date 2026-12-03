use glam::{Vec2, Vec4};
use lapiz_effect_derive::stateless;
use lapiz_wesl::codegen::{DeclList, StmtList};
#[allow(
    clippy::wildcard_imports,
    reason = "wesl quote macros resolve syntax types from this prelude"
)]
use wesl::syntax::*;
use wesl_quote::{quote_declaration, quote_statement};

use crate::{
    random_oklch_hue_chroma,
    shader_graph::{
        builtin::types::{
            compound::{ColorMetadata, ColorType},
            handle::{TextureReference, TextureType},
            primitive::{F32Metadata, F32Type},
            vector::{ComponentMetadata, Vec2FType},
        },
        node::{
            ExtraShaderBody, GraphNodeCodeGenContext, GraphNodeCodeGenError,
            GraphNodeCreateSlotsContext, GraphNodeInjectShaderBodyContext,
            StatelessCommonGraphNode,
        },
        slot::{GraphDefaultInputSlot, GraphDefaultOutputSlot},
    },
};

/// Shader graph node that loads a pixel color ([`ColorType`]) from a [`TextureType`] at a given 2D coordinate.
#[derive(Default, Clone)]
pub struct GetPixelColorNode;

#[stateless]
impl StatelessCommonGraphNode for GetPixelColorNode {
    fn extra_shader_body(&self, mut ctx: GraphNodeInjectShaderBodyContext<'_>) {
        ctx.inject_extra_body(TextureSampleShaderBody);
    }

    fn id(&self) -> &'static str {
        "get_pixel_color_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(GetPixelColorNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![
            GraphDefaultInputSlot::new::<TextureType>("texture".into(), TextureReference::NULL, ()),
            GraphDefaultInputSlot::new::<Vec2FType>(
                "position".into(),
                Vec2::ZERO,
                ComponentMetadata::new(
                    F32Metadata::new(0.0, 1000.0).step(1.0).allow_beyond_range(),
                ),
            ),
        ]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("color".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let input_texture = ctx.get_input(0)?;
        let input_position = ctx.get_input(1)?;
        let output_color = ctx.get_output(0)?;

        Ok(quote_statement! {
            let #output_color = sample_texture(#input_texture, vec2u(#input_position));
        }
        .into())
    }
}

struct TextureSampleShaderBody;

impl ExtraShaderBody for TextureSampleShaderBody {
    fn key(&self) -> String {
        StatelessCommonGraphNode::id(&GetPixelColorNode).into()
    }

    fn inject_body(&self, decls: &mut DeclList) {
        decls.push(quote_declaration! {
            fn sample_texture(texture: texture_2d<u32>, pixel: vec2u) -> vec4f {
                if any(pixel >= textureDimensions(texture)) {
                    return vec4f(0.0);
                }
                return image::texture_unpack::unpack_rgba8_texel(textureLoad(texture, vec2i(pixel), 0));
            }
        });
    }
}

// TODO: Mixing in different color spaces.
/// Shader graph node that linearly interpolates between two [`ColorType`] values by a scalar factor.
#[derive(Default, Clone)]
pub struct ColorMixNode;

#[stateless]
impl StatelessCommonGraphNode for ColorMixNode {
    fn id(&self) -> &'static str {
        "color_mix_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(ColorMixNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        let color_metadata = ColorMetadata::new(F32Metadata::zero_to_one());
        vec![
            GraphDefaultInputSlot::new::<ColorType>(
                "color_a".into(),
                Vec4::new(0.0, 0.0, 0.0, 1.0),
                color_metadata.clone(),
            ),
            GraphDefaultInputSlot::new::<ColorType>("color_b".into(), Vec4::ONE, color_metadata),
            GraphDefaultInputSlot::new::<F32Type>("factor".into(), 0.5, F32Metadata::zero_to_one()),
        ]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<ColorType>("result".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let input_color_a = ctx.get_input(0)?;
        let input_color_b = ctx.get_input(1)?;
        let input_factor = ctx.get_input(2)?;
        let output = ctx.get_output(0)?;

        Ok(
            quote_statement! { let #output = mix(#input_color_a, #input_color_b, #input_factor); }
                .into(),
        )
    }
}

/// Shader graph node that queries the width and height of a [`TextureType`] as a [`Vec2FType`].
#[derive(Default, Clone)]
pub struct TextureSizeNode;

#[stateless]
impl StatelessCommonGraphNode for TextureSizeNode {
    fn id(&self) -> &'static str {
        "texture_size_node"
    }

    fn header_hue_chroma(&self) -> (f32, f32) {
        random_oklch_hue_chroma!(TextureSizeNode)
    }

    fn create_inputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultInputSlot> {
        vec![GraphDefaultInputSlot::new::<TextureType>(
            "texture".into(),
            TextureReference::NULL,
            (),
        )]
    }

    fn create_outputs(&self, _: GraphNodeCreateSlotsContext<'_>) -> Vec<GraphDefaultOutputSlot> {
        vec![GraphDefaultOutputSlot::new::<Vec2FType>("size".into())]
    }

    fn generate_code(
        &self,
        mut ctx: GraphNodeCodeGenContext<'_>,
    ) -> Result<StmtList, GraphNodeCodeGenError> {
        let input_texture = ctx.get_input(0)?;
        let output_size = ctx.get_output(0)?;

        Ok(quote_statement! {
            let #output_size = vec2f(textureDimensions(#input_texture));
        }
        .into())
    }
}
