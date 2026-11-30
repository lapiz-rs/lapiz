use wesl::syntax::{
    BinaryExpression, BinaryOperator, Expression, FunctionCall, Ident, LiteralExpression,
    NamedComponentExpression, Span, Spanned, TypeExpression,
};
use wesl_quote::quote_expression;

use crate::shader_graph::{
    builtin::types::{
        compound::ColorType,
        primitive::{BoolType, F32Type, I32Type, U32Type},
        vector::{
            Vec2FType, Vec2IType, Vec2UType, Vec3FType, Vec3IType, Vec3UType, Vec4FType, Vec4IType,
            Vec4UType,
        },
    },
    variable::{GraphTypeRegistry, GraphVariableCaster},
};

macro_rules! define_identity_caster {
    ($(#[$meta:meta])* $name:ident, $from:ty => $to:ty) => {
        $(#[$meta])*
        #[derive(Clone, Default)]
        pub struct $name;

        impl GraphVariableCaster for $name {
            type FromType = $from;

            type ToType = $to;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                variable
            }
        }
    };
}

macro_rules! define_constructor_caster {
    ($(#[$meta:meta])* $name:ident, $from:ty => $to:ty, $ctor:ident) => {
        $(#[$meta])*
        #[derive(Clone, Default)]
        pub struct $name;

        impl GraphVariableCaster for $name {
            type FromType = $from;

            type ToType = $to;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                quote_expression! { $ctor(#variable) }
            }
        }
    };
}

macro_rules! define_extract_x_caster {
    ($(#[$meta:meta])* $name:ident, $from:ty => $to:ty) => {
        $(#[$meta])*
        #[derive(Clone, Default)]
        pub struct $name;

        impl GraphVariableCaster for $name {
            type FromType = $from;

            type ToType = $to;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                quote_expression! { #variable.x }
            }
        }
    };
}

macro_rules! define_chained_caster {
    ($(#[$meta:meta])* $name:ident, $first:ty => $second:ty) => {
        $(#[$meta])*
        #[derive(Clone, Default)]
        pub struct $name;

        impl GraphVariableCaster for $name {
            type FromType = <$first as GraphVariableCaster>::FromType;

            type ToType = <$second as GraphVariableCaster>::ToType;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                let intermediate = <$first>::default().wgsl_cast(variable);
                <$second>::default().wgsl_cast(intermediate)
            }
        }
    };
}

macro_rules! define_bool_int_casters {
    (
        $(#[$to_int_meta:meta])* $to_int:ident,
        $(#[$to_bool_meta:meta])* $to_bool:ident,
        $int:ty,
        $zero:literal,
        $one:literal
    ) => {
        $(#[$to_int_meta])*
        #[derive(Clone, Default)]
        pub struct $to_int;

        impl GraphVariableCaster for $to_int {
            type FromType = BoolType;

            type ToType = $int;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                quote_expression! { select($zero, $one, #variable) }
            }
        }

        $(#[$to_bool_meta])*
        #[derive(Clone, Default)]
        pub struct $to_bool;

        impl GraphVariableCaster for $to_bool {
            type FromType = $int;

            type ToType = BoolType;

            fn wgsl_cast(&self, variable: Expression) -> Expression {
                quote_expression! { #variable == $one }
            }
        }
    };
}

define_constructor_caster!(
    /// Implicitly casts an [`F32Type`] floating-point scalar into an [`I32Type`] signed integer.
    F32ToI32Caster,
    F32Type => I32Type,
    i32
);
define_constructor_caster!(
    /// Implicitly casts an [`F32Type`] floating-point scalar into a [`U32Type`] unsigned integer.
    F32ToU32Caster,
    F32Type => U32Type,
    u32
);
define_constructor_caster!(
    /// Implicitly casts an [`I32Type`] signed integer into an [`F32Type`] floating-point scalar.
    I32ToF32Caster,
    I32Type => F32Type,
    f32
);
define_constructor_caster!(
    /// Implicitly casts an [`I32Type`] signed integer into a [`U32Type`] unsigned integer.
    I32ToU32Caster,
    I32Type => U32Type,
    u32
);
define_constructor_caster!(
    /// Implicitly casts a [`U32Type`] unsigned integer into an [`F32Type`] floating-point scalar.
    U32ToF32Caster,
    U32Type => F32Type,
    f32
);
define_constructor_caster!(
    /// Implicitly casts a [`U32Type`] unsigned integer into an [`I32Type`] signed integer.
    U32ToI32Caster,
    U32Type => I32Type,
    i32
);

define_constructor_caster!(
    /// Implicitly casts a [`Vec2FType`] vector into a [`Vec2IType`] vector.
    Vec2FToVec2ICaster,
    Vec2FType => Vec2IType,
    vec2i
);
define_constructor_caster!(
    /// Implicitly casts a [`Vec2FType`] vector into a [`Vec2UType`] vector.
    Vec2FToVec2UCaster,
    Vec2FType => Vec2UType,
    vec2u
);
define_constructor_caster!(
    /// Implicitly casts a [`Vec2IType`] vector into a [`Vec2FType`] vector.
    Vec2IToVec2FCaster,
    Vec2IType => Vec2FType,
    vec2f
);
define_constructor_caster!(
    /// Implicitly casts a [`Vec2IType`] vector into a [`Vec2UType`] vector.
    Vec2IToVec2UCaster,
    Vec2IType => Vec2UType,
    vec2u
);
define_constructor_caster!(
    /// Implicitly casts a [`Vec2UType`] vector into a [`Vec2FType`] vector.
    Vec2UToVec2FCaster,
    Vec2UType => Vec2FType,
    vec2f
);
define_constructor_caster!(
    /// Implicitly casts a [`Vec2UType`] vector into a [`Vec2IType`] vector.
    Vec2UToVec2ICaster,
    Vec2UType => Vec2IType,
    vec2i
);

define_constructor_caster!(
    /// Implicitly casts an [`F32Type`] scalar into a 2D [`Vec2FType`] vector by splatting.
    F32ToVec2FCaster,
    F32Type => Vec2FType,
    vec2f
);
define_constructor_caster!(
    /// Implicitly casts an [`I32Type`] scalar into a 2D [`Vec2IType`] vector by splatting.
    I32ToVec2ICaster,
    I32Type => Vec2IType,
    vec2i
);
define_constructor_caster!(
    /// Implicitly casts a [`U32Type`] scalar into a 2D [`Vec2UType`] vector by splatting.
    U32ToVec2UCaster,
    U32Type => Vec2UType,
    vec2u
);

define_chained_caster!(
    /// Implicitly casts an [`F32Type`] scalar into a [`Vec2IType`] vector via [`Vec2FType`].
    F32ToVec2ICaster,
    F32ToVec2FCaster => Vec2FToVec2ICaster
);
define_chained_caster!(
    /// Implicitly casts an [`F32Type`] scalar into a [`Vec2UType`] vector via [`Vec2FType`].
    F32ToVec2UCaster,
    F32ToVec2FCaster => Vec2FToVec2UCaster
);
define_chained_caster!(
    /// Implicitly casts an [`I32Type`] scalar into a [`Vec2FType`] vector via [`Vec2IType`].
    I32ToVec2FCaster,
    I32ToVec2ICaster => Vec2IToVec2FCaster
);
define_chained_caster!(
    /// Implicitly casts an [`I32Type`] scalar into a [`Vec2UType`] vector via [`Vec2IType`].
    I32ToVec2UCaster,
    I32ToVec2ICaster => Vec2IToVec2UCaster
);
define_chained_caster!(
    /// Implicitly casts a [`U32Type`] scalar into a [`Vec2FType`] vector via [`Vec2UType`].
    U32ToVec2FCaster,
    U32ToVec2UCaster => Vec2UToVec2FCaster
);
define_chained_caster!(
    /// Implicitly casts a [`U32Type`] scalar into a [`Vec2IType`] vector via [`Vec2UType`].
    U32ToVec2ICaster,
    U32ToVec2UCaster => Vec2UToVec2ICaster
);

define_extract_x_caster!(
    /// Implicitly casts a [`Vec2FType`] vector into an [`F32Type`] scalar by extracting `.x`.
    Vec2FToF32Caster,
    Vec2FType => F32Type
);
define_extract_x_caster!(
    /// Implicitly casts a [`Vec2IType`] vector into an [`I32Type`] scalar by extracting `.x`.
    Vec2IToI32Caster,
    Vec2IType => I32Type
);
define_extract_x_caster!(
    /// Implicitly casts a [`Vec2UType`] vector into a [`U32Type`] scalar by extracting `.x`.
    Vec2UToU32Caster,
    Vec2UType => U32Type
);

define_chained_caster!(
    /// Implicitly casts a [`Vec2FType`] vector into an [`I32Type`] scalar by converting `.x`.
    Vec2FToI32Caster,
    Vec2FToF32Caster => F32ToI32Caster
);
define_chained_caster!(
    /// Implicitly casts a [`Vec2FType`] vector into a [`U32Type`] scalar by converting `.x`.
    Vec2FToU32Caster,
    Vec2FToF32Caster => F32ToU32Caster
);
define_chained_caster!(
    /// Implicitly casts a [`Vec2IType`] vector into an [`F32Type`] scalar by converting `.x`.
    Vec2IToF32Caster,
    Vec2IToI32Caster => I32ToF32Caster
);
define_chained_caster!(
    /// Implicitly casts a [`Vec2IType`] vector into a [`U32Type`] scalar by converting `.x`.
    Vec2IToU32Caster,
    Vec2IToI32Caster => I32ToU32Caster
);
define_chained_caster!(
    /// Implicitly casts a [`Vec2UType`] vector into an [`F32Type`] scalar by converting `.x`.
    Vec2UToF32Caster,
    Vec2UToU32Caster => U32ToF32Caster
);
define_chained_caster!(
    /// Implicitly casts a [`Vec2UType`] vector into an [`I32Type`] scalar by converting `.x`.
    Vec2UToI32Caster,
    Vec2UToU32Caster => U32ToI32Caster
);

define_bool_int_casters!(
    /// Implicitly casts a [`BoolType`] boolean into an [`I32Type`] signed integer (`0i` or `1i`).
    BoolToI32Caster,
    /// Implicitly casts an [`I32Type`] signed integer into a [`BoolType`] boolean (`x == 1i`).
    I32ToBoolCaster,
    I32Type,
    0i,
    1i
);
define_bool_int_casters!(
    /// Implicitly casts a [`BoolType`] boolean into a [`U32Type`] unsigned integer (`0u` or `1u`).
    BoolToU32Caster,
    /// Implicitly casts a [`U32Type`] unsigned integer into a [`BoolType`] boolean (`x == 1u`).
    U32ToBoolCaster,
    U32Type,
    0u,
    1u
);

macro_rules! define_vector_caster_group {
    (
        $vec_f:ty, $vec_i:ty, $vec_u:ty,
        $ctor_f:ident, $ctor_i:ident, $ctor_u:ident,
        $f_to_i:ident, $f_to_u:ident, $i_to_f:ident, $i_to_u:ident, $u_to_f:ident, $u_to_i:ident,
        $s_f_to_vf:ident, $s_i_to_vi:ident, $s_u_to_vu:ident,
        $s_f_to_vi:ident, $s_f_to_vu:ident, $s_i_to_vf:ident, $s_i_to_vu:ident, $s_u_to_vf:ident, $s_u_to_vi:ident,
        $vf_to_sf:ident, $vi_to_si:ident, $vu_to_su:ident,
        $vf_to_si:ident, $vf_to_su:ident, $vi_to_sf:ident, $vi_to_su:ident, $vu_to_sf:ident, $vu_to_si:ident,
        $register_fn:ident
    ) => {
        define_constructor_caster!($f_to_i, $vec_f => $vec_i, $ctor_i);
        define_constructor_caster!($f_to_u, $vec_f => $vec_u, $ctor_u);
        define_constructor_caster!($i_to_f, $vec_i => $vec_f, $ctor_f);
        define_constructor_caster!($i_to_u, $vec_i => $vec_u, $ctor_u);
        define_constructor_caster!($u_to_f, $vec_u => $vec_f, $ctor_f);
        define_constructor_caster!($u_to_i, $vec_u => $vec_i, $ctor_i);

        define_constructor_caster!($s_f_to_vf, F32Type => $vec_f, $ctor_f);
        define_constructor_caster!($s_i_to_vi, I32Type => $vec_i, $ctor_i);
        define_constructor_caster!($s_u_to_vu, U32Type => $vec_u, $ctor_u);

        define_chained_caster!($s_f_to_vi, $s_f_to_vf => $f_to_i);
        define_chained_caster!($s_f_to_vu, $s_f_to_vf => $f_to_u);
        define_chained_caster!($s_i_to_vf, $s_i_to_vi => $i_to_f);
        define_chained_caster!($s_i_to_vu, $s_i_to_vi => $i_to_u);
        define_chained_caster!($s_u_to_vf, $s_u_to_vu => $u_to_f);
        define_chained_caster!($s_u_to_vi, $s_u_to_vu => $u_to_i);

        define_extract_x_caster!($vf_to_sf, $vec_f => F32Type);
        define_extract_x_caster!($vi_to_si, $vec_i => I32Type);
        define_extract_x_caster!($vu_to_su, $vec_u => U32Type);

        define_chained_caster!($vf_to_si, $vf_to_sf => F32ToI32Caster);
        define_chained_caster!($vf_to_su, $vf_to_sf => F32ToU32Caster);
        define_chained_caster!($vi_to_sf, $vi_to_si => I32ToF32Caster);
        define_chained_caster!($vi_to_su, $vi_to_si => I32ToU32Caster);
        define_chained_caster!($vu_to_sf, $vu_to_su => U32ToF32Caster);
        define_chained_caster!($vu_to_si, $vu_to_su => U32ToI32Caster);

        fn $register_fn(types: &mut GraphTypeRegistry) {
            types.register_caster::<$f_to_i>();
            types.register_caster::<$f_to_u>();
            types.register_caster::<$i_to_f>();
            types.register_caster::<$i_to_u>();
            types.register_caster::<$u_to_f>();
            types.register_caster::<$u_to_i>();
            types.register_caster::<$s_f_to_vf>();
            types.register_caster::<$s_i_to_vi>();
            types.register_caster::<$s_u_to_vu>();
            types.register_caster::<$s_f_to_vi>();
            types.register_caster::<$s_f_to_vu>();
            types.register_caster::<$s_i_to_vf>();
            types.register_caster::<$s_i_to_vu>();
            types.register_caster::<$s_u_to_vf>();
            types.register_caster::<$s_u_to_vi>();
            types.register_caster::<$vf_to_sf>();
            types.register_caster::<$vi_to_si>();
            types.register_caster::<$vu_to_su>();
            types.register_caster::<$vf_to_si>();
            types.register_caster::<$vf_to_su>();
            types.register_caster::<$vi_to_sf>();
            types.register_caster::<$vi_to_su>();
            types.register_caster::<$vu_to_sf>();
            types.register_caster::<$vu_to_si>();
        }
    };
}

define_vector_caster_group!(
    Vec3FType,
    Vec3IType,
    Vec3UType,
    vec3f,
    vec3i,
    vec3u,
    Vec3FToVec3ICaster,
    Vec3FToVec3UCaster,
    Vec3IToVec3FCaster,
    Vec3IToVec3UCaster,
    Vec3UToVec3FCaster,
    Vec3UToVec3ICaster,
    F32ToVec3FCaster,
    I32ToVec3ICaster,
    U32ToVec3UCaster,
    F32ToVec3ICaster,
    F32ToVec3UCaster,
    I32ToVec3FCaster,
    I32ToVec3UCaster,
    U32ToVec3FCaster,
    U32ToVec3ICaster,
    Vec3FToF32Caster,
    Vec3IToI32Caster,
    Vec3UToU32Caster,
    Vec3FToI32Caster,
    Vec3FToU32Caster,
    Vec3IToF32Caster,
    Vec3IToU32Caster,
    Vec3UToF32Caster,
    Vec3UToI32Caster,
    register_vec3_casters
);

define_vector_caster_group!(
    Vec4FType,
    Vec4IType,
    Vec4UType,
    vec4f,
    vec4i,
    vec4u,
    Vec4FToVec4ICaster,
    Vec4FToVec4UCaster,
    Vec4IToVec4FCaster,
    Vec4IToVec4UCaster,
    Vec4UToVec4FCaster,
    Vec4UToVec4ICaster,
    F32ToVec4FCaster,
    I32ToVec4ICaster,
    U32ToVec4UCaster,
    F32ToVec4ICaster,
    F32ToVec4UCaster,
    I32ToVec4FCaster,
    I32ToVec4UCaster,
    U32ToVec4FCaster,
    U32ToVec4ICaster,
    Vec4FToF32Caster,
    Vec4IToI32Caster,
    Vec4UToU32Caster,
    Vec4FToI32Caster,
    Vec4FToU32Caster,
    Vec4IToF32Caster,
    Vec4IToU32Caster,
    Vec4UToF32Caster,
    Vec4UToI32Caster,
    register_vec4_casters
);

define_identity_caster!(
    /// Implicitly casts a [`ColorType`] (`vec4f`) into a [`Vec4FType`] (`vec4f`).
    ColorToVec4FCaster,
    ColorType => Vec4FType
);
define_identity_caster!(
    /// Implicitly casts a [`Vec4FType`] (`vec4f`) into a [`ColorType`] (`vec4f`).
    Vec4FToColorCaster,
    Vec4FType => ColorType
);

pub(crate) fn register_builtin_casters(types: &mut GraphTypeRegistry) {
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
    register_vec3_casters(types);
    register_vec4_casters(types);
    types.register_caster::<ColorToVec4FCaster>();
    types.register_caster::<Vec4FToColorCaster>();
    types.register_caster::<BoolToI32Caster>();
    types.register_caster::<I32ToBoolCaster>();
    types.register_caster::<BoolToU32Caster>();
    types.register_caster::<U32ToBoolCaster>();
}

#[cfg(test)]
mod tests {
    use wesl::syntax::{Expression, Ident};

    use crate::shader_graph::builtin::builtin_types;

    fn cast_expr(from: &str, to: &str) -> String {
        let registry = builtin_types();
        let from_ty = registry
            .get_type(from)
            .unwrap_or_else(|| panic!("missing builtin type `{from}`"));
        let to_ty = registry
            .get_type(to)
            .unwrap_or_else(|| panic!("missing builtin type `{to}`"));

        assert!(
            registry.can_cast(from_ty.as_ref(), to_ty.as_ref()),
            "expected caster from `{from}` to `{to}`"
        );

        let expr = registry
            .try_wgsl_cast(
                from_ty.as_ref(),
                to_ty.as_ref(),
                Expression::from(Ident::new("v".to_string())),
            )
            .unwrap_or_else(|| panic!("missing wgsl_cast from `{from}` to `{to}`"));

        expr.to_string()
    }

    #[test]
    fn scalar_casts() {
        assert_eq!(cast_expr("f32", "i32"), "i32(v)");
        assert_eq!(cast_expr("f32", "u32"), "u32(v)");
        assert_eq!(cast_expr("i32", "f32"), "f32(v)");
        assert_eq!(cast_expr("i32", "u32"), "u32(v)");
        assert_eq!(cast_expr("u32", "f32"), "f32(v)");
        assert_eq!(cast_expr("u32", "i32"), "i32(v)");
    }

    #[test]
    fn vec2_casts() {
        assert_eq!(cast_expr("vec2f", "vec2i"), "vec2i(v)");
        assert_eq!(cast_expr("vec2f", "vec2u"), "vec2u(v)");
        assert_eq!(cast_expr("vec2i", "vec2f"), "vec2f(v)");
        assert_eq!(cast_expr("vec2i", "vec2u"), "vec2u(v)");
        assert_eq!(cast_expr("vec2u", "vec2f"), "vec2f(v)");
        assert_eq!(cast_expr("vec2u", "vec2i"), "vec2i(v)");
    }

    #[test]
    fn scalar_and_vec2_casts() {
        assert_eq!(cast_expr("f32", "vec2f"), "vec2f(v)");
        assert_eq!(cast_expr("i32", "vec2i"), "vec2i(v)");
        assert_eq!(cast_expr("u32", "vec2u"), "vec2u(v)");

        assert_eq!(cast_expr("f32", "vec2i"), "vec2i(vec2f(v))");
        assert_eq!(cast_expr("f32", "vec2u"), "vec2u(vec2f(v))");
        assert_eq!(cast_expr("i32", "vec2f"), "vec2f(vec2i(v))");
        assert_eq!(cast_expr("i32", "vec2u"), "vec2u(vec2i(v))");
        assert_eq!(cast_expr("u32", "vec2f"), "vec2f(vec2u(v))");
        assert_eq!(cast_expr("u32", "vec2i"), "vec2i(vec2u(v))");

        assert_eq!(cast_expr("vec2f", "f32"), "v.x");
        assert_eq!(cast_expr("vec2i", "i32"), "v.x");
        assert_eq!(cast_expr("vec2u", "u32"), "v.x");

        assert_eq!(cast_expr("vec2f", "i32"), "i32(v.x)");
        assert_eq!(cast_expr("vec2f", "u32"), "u32(v.x)");
        assert_eq!(cast_expr("vec2i", "f32"), "f32(v.x)");
        assert_eq!(cast_expr("vec2i", "u32"), "u32(v.x)");
        assert_eq!(cast_expr("vec2u", "f32"), "f32(v.x)");
        assert_eq!(cast_expr("vec2u", "i32"), "i32(v.x)");
    }

    #[test]
    fn bool_and_integer_casts() {
        assert_eq!(cast_expr("bool", "i32"), "select(0i, 1i, v)");
        assert_eq!(cast_expr("i32", "bool"), "v == 1i");
        assert_eq!(cast_expr("bool", "u32"), "select(0u, 1u, v)");
        assert_eq!(cast_expr("u32", "bool"), "v == 1u");
    }

    #[test]
    fn vec3_vec4_and_color_casts() {
        assert_eq!(cast_expr("vec3f", "vec3i"), "vec3i(v)");
        assert_eq!(cast_expr("f32", "vec3f"), "vec3f(v)");
        assert_eq!(cast_expr("vec3f", "f32"), "v.x");

        assert_eq!(cast_expr("vec4f", "vec4i"), "vec4i(v)");
        assert_eq!(cast_expr("f32", "vec4f"), "vec4f(v)");
        assert_eq!(cast_expr("i32", "vec4f"), "vec4f(vec4i(v))");
        assert_eq!(cast_expr("vec4f", "f32"), "v.x");

        assert_eq!(cast_expr("color", "vec4f"), "v");
        assert_eq!(cast_expr("vec4f", "color"), "v");
    }

    #[test]
    fn rejects_unregistered_casts() {
        let registry = builtin_types();
        let f32_ty = registry.get_type("f32").unwrap();
        let bool_ty = registry.get_type("bool").unwrap();

        assert!(!registry.can_cast(f32_ty.as_ref(), f32_ty.as_ref()));
        assert!(!registry.can_cast(bool_ty.as_ref(), f32_ty.as_ref()));
        assert!(!registry.can_cast(f32_ty.as_ref(), bool_ty.as_ref()));
    }
}
