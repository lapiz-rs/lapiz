use wesl::syntax::{
    BinaryExpression, BinaryOperator, Expression, FunctionCall, Ident, LiteralExpression,
    NamedComponentExpression, Span, Spanned, TypeExpression,
};
use wesl_quote::quote_expression;

use crate::shader_graph::{
    builtin::types::{
        primitive::{BoolType, F32Type, I32Type, U32Type},
        vector::{Vec2FType, Vec2IType, Vec2UType},
    },
    variable::GraphVariableCaster,
};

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
    fn rejects_unregistered_casts() {
        let registry = builtin_types();
        let f32_ty = registry.get_type("f32").unwrap();
        let bool_ty = registry.get_type("bool").unwrap();

        assert!(!registry.can_cast(f32_ty.as_ref(), f32_ty.as_ref()));
        assert!(!registry.can_cast(bool_ty.as_ref(), f32_ty.as_ref()));
        assert!(!registry.can_cast(f32_ty.as_ref(), bool_ty.as_ref()));
    }
}
