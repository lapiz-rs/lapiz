use lapiz_image::texel::TexelType;

use crate::shader_graph::{node::GraphNodeRegistry, variable::GraphTypeRegistry};

pub mod casters;
pub mod nodes;
pub mod types;

#[macro_export]
macro_rules! random_oklch_hue_chroma {
    ($struct_name:ty) => {{
        const CH: (f32, f32) = {
            let name = stringify!($struct_name).as_bytes();
            let mut i = 0;
            let mut hash = 0u32;
            while i < name.len() {
                hash = (hash << 5).wrapping_sub(hash) + name[i] as u32;
                i += 1;
            }

            const MIN_C: f32 = 0.05;
            const MAX_C: f32 = 0.15;
            let h = (hash % 360) as f32;
            let c = MIN_C + (hash as f32 / u32::MAX as f32) * (MAX_C - MIN_C);
            (h, c)
        };

        CH
    }};
}

pub fn builtin_nodes() -> GraphNodeRegistry {
    use nodes::{
        components::{
            CombineColorComponentsNode, CombineComponentsNode, SplitColorComponentsNode,
            SplitComponentsNode,
        },
        curve::CurveNode,
        custom_expression::CustomExpressionNode,
        function::GraphFunctionNode,
        image::{ColorMixNode, GetPixelColorNode, TextureSizeNode},
        math::{ClampNode, RectMathNode, ScalarMathNode, SmoothStepNode, StepNode, VectorMathNode},
        random::RandomNode,
        repeat::RepeatNode,
        selection::{CompareNode, ScalarSelectNode, VectorSelectNode},
    };

    let mut nodes = GraphNodeRegistry::with_capacity();

    nodes.register::<ScalarMathNode>();
    nodes.register::<VectorMathNode>();
    nodes.register::<RectMathNode>();
    nodes.register::<CompareNode>();
    nodes.register::<ScalarSelectNode>();
    nodes.register::<VectorSelectNode>();
    nodes.register::<ClampNode>();
    nodes.register::<RandomNode>();
    nodes.register::<StepNode>();
    nodes.register::<SmoothStepNode>();
    nodes.register::<SplitComponentsNode>();
    nodes.register::<CombineComponentsNode>();
    nodes.register::<SplitColorComponentsNode>();
    nodes.register::<CombineColorComponentsNode>();
    nodes.register::<GetPixelColorNode>();
    nodes.register::<ColorMixNode>();
    nodes.register::<TextureSizeNode>();
    nodes.register::<GraphFunctionNode>();
    nodes.register::<CurveNode>();
    nodes.register::<RepeatNode>();
    nodes.register::<CustomExpressionNode>();

    nodes
}

pub fn builtin_types() -> GraphTypeRegistry {
    use types::{
        atomic::{AtomicI32Type, AtomicU32Type},
        compound::{ColorType, RectType},
        handle::{LayerType, TextureType},
        primitive::{BoolType, F32Type, I32Type, U32Type},
        vector::{
            Vec2FType, Vec2IType, Vec2UType, Vec3FType, Vec3IType, Vec3UType, Vec4FType, Vec4IType,
            Vec4UType,
        },
    };

    use casters::{
        BoolToI32Caster, BoolToU32Caster, F32ToI32Caster, F32ToU32Caster, F32ToVec2FCaster,
        F32ToVec2ICaster, F32ToVec2UCaster, I32ToBoolCaster, I32ToF32Caster, I32ToU32Caster,
        I32ToVec2FCaster, I32ToVec2ICaster, I32ToVec2UCaster, U32ToBoolCaster, U32ToF32Caster,
        U32ToI32Caster, U32ToVec2FCaster, U32ToVec2ICaster, U32ToVec2UCaster, Vec2FToF32Caster,
        Vec2FToI32Caster, Vec2FToU32Caster, Vec2FToVec2ICaster, Vec2FToVec2UCaster,
        Vec2IToF32Caster, Vec2IToI32Caster, Vec2IToU32Caster, Vec2IToVec2FCaster,
        Vec2IToVec2UCaster, Vec2UToF32Caster, Vec2UToI32Caster, Vec2UToU32Caster,
        Vec2UToVec2FCaster, Vec2UToVec2ICaster,
    };

    let mut types = GraphTypeRegistry::default();

    types.register_type::<F32Type>();
    types.register_type::<I32Type>();
    types.register_type::<U32Type>();
    types.register_type::<BoolType>();
    types.register_type::<AtomicI32Type>();
    types.register_type::<AtomicU32Type>();
    types.register_type::<Vec2FType>();
    types.register_type::<Vec3FType>();
    types.register_type::<Vec4FType>();
    types.register_type::<Vec2IType>();
    types.register_type::<Vec3IType>();
    types.register_type::<Vec4IType>();
    types.register_type::<Vec2UType>();
    types.register_type::<Vec3UType>();
    types.register_type::<Vec4UType>();
    types.register_type::<ColorType>();
    types.register_type::<RectType>();

    for texel_type in TexelType::ALL_POSSIBLE_FORMATS {
        types.register_type_value(TextureType { texel_type });
        types.register_type_value(LayerType { texel_type });
    }

    types.register_caster::<F32ToI32Caster>();
    types.register_caster::<F32ToU32Caster>();
    types.register_caster::<I32ToF32Caster>();
    types.register_caster::<I32ToU32Caster>();
    types.register_caster::<U32ToF32Caster>();
    types.register_caster::<U32ToI32Caster>();
    types.register_caster::<Vec2FToVec2ICaster>();
    types.register_caster::<Vec2FToVec2UCaster>();
    types.register_caster::<Vec2IToVec2FCaster>();
    types.register_caster::<Vec2IToVec2UCaster>();
    types.register_caster::<Vec2UToVec2FCaster>();
    types.register_caster::<Vec2UToVec2ICaster>();
    types.register_caster::<F32ToVec2FCaster>();
    types.register_caster::<I32ToVec2ICaster>();
    types.register_caster::<U32ToVec2UCaster>();
    types.register_caster::<F32ToVec2ICaster>();
    types.register_caster::<F32ToVec2UCaster>();
    types.register_caster::<I32ToVec2FCaster>();
    types.register_caster::<I32ToVec2UCaster>();
    types.register_caster::<U32ToVec2FCaster>();
    types.register_caster::<U32ToVec2ICaster>();
    types.register_caster::<Vec2FToF32Caster>();
    types.register_caster::<Vec2IToI32Caster>();
    types.register_caster::<Vec2UToU32Caster>();
    types.register_caster::<Vec2FToI32Caster>();
    types.register_caster::<Vec2FToU32Caster>();
    types.register_caster::<Vec2IToF32Caster>();
    types.register_caster::<Vec2IToU32Caster>();
    types.register_caster::<Vec2UToF32Caster>();
    types.register_caster::<Vec2UToI32Caster>();
    types.register_caster::<BoolToI32Caster>();
    types.register_caster::<I32ToBoolCaster>();
    types.register_caster::<BoolToU32Caster>();
    types.register_caster::<U32ToBoolCaster>();

    types
}
