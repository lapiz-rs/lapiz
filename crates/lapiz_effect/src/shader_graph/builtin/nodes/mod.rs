use parse_display::Display;
use serde::{Deserialize, Serialize};

pub mod components;
pub mod curve;
pub mod custom_expression;
pub mod function;
pub mod graph_io;
pub mod image;
pub mod math;
pub mod pass_io;
pub mod random;
pub mod repeat;
pub mod selection;

/// Vector arity selectable on multi-dimensional vector shader graph nodes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Display, Eq, PartialEq, Serialize)]
#[display(style = "snake_case")]
pub enum VectorDimension {
    #[default]
    Vec2,
    Vec3,
    Vec4,
}

impl VectorDimension {
    pub const ALL: [Self; 3] = [Self::Vec2, Self::Vec3, Self::Vec4];
}
