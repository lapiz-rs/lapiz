use anyhow::Result;
use encase::{DynamicUniformBuffer, ShaderType, internal::WriteInto};
use lapiz_render::{
    bind_group_entries::DynamicBindGroupEntries,
    bind_group_layout_entries::{DynamicBindGroupLayoutEntries, binding_types},
};
use wesl::syntax::{
    AccessMode, AddressSpace, Attribute, Declaration, DeclarationKind, GlobalDeclaration, Ident,
    Span, Spanned, TypeExpression,
};
use wesl_quote::quote_declaration;
use wgpu::{Buffer, BufferDescriptor, BufferUsages, Device};

use crate::shader_graph::graph::slot::GraphShaderStage;

pub mod atomic;
pub mod compound;
pub mod handle;
pub mod primitive;
pub mod vector;

pub fn layer_load_ident(name: &str) -> String {
    format!("{name}_load")
}

pub fn layer_store_ident(name: &str) -> String {
    format!("{name}_store")
}

pub fn layer_tile_info_ident(name: &str) -> String {
    format!("{name}_tile_info")
}

pub fn layer_bounds_ident(name: &str) -> String {
    format!("{name}_bounds")
}

fn prepare_uniform_storage<T: ShaderType + WriteInto>(
    literal: &T,
    device: &Device,
    label: &str,
) -> Result<Buffer> {
    let mut bytes = DynamicUniformBuffer::new(Vec::new());
    bytes.write(literal)?;
    write_storage_buffer(device, bytes.as_ref(), label)
}

fn write_storage_buffer(device: &Device, bytes: &[u8], label: &str) -> Result<Buffer> {
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: (bytes.len() as u64).max(4),
        usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    if !bytes.is_empty() {
        buffer
            .slice(..bytes.len() as u64)
            .get_mapped_range_mut()
            .copy_from_slice(bytes);
    }
    buffer.unmap();
    Ok(buffer)
}

fn push_storage_layout(
    stage: GraphShaderStage,
    wgsl_ty: &str,
    name: &str,
    group: u32,
    binding: u32,
    bindings: DynamicBindGroupLayoutEntries,
    mut shader: String,
) -> Result<(u32, DynamicBindGroupLayoutEntries, String)> {
    let (declaration, entry) = match stage {
        GraphShaderStage::Input => (
            quote_declaration! {
                @group(#group) @binding(#binding) var<storage, read> #name: #wgsl_ty;
            },
            binding_types::storage_buffer_read_only_sized(false, None),
        ),
        GraphShaderStage::Eval | GraphShaderStage::Main => (
            quote_declaration! {
                @group(#group) @binding(#binding) var<storage, read_write> #name: #wgsl_ty;
            },
            binding_types::storage_buffer_sized(false, None),
        ),
    };
    shader.push_str(&declaration.to_string());
    shader.push('\n');
    let bindings = bindings.extend_with_indices(((binding, entry),));
    Ok((binding + 1, bindings, shader))
}

fn push_buffer_binding<'a>(
    value: &'a Buffer,
    binding: u32,
    bindings: DynamicBindGroupEntries<'a>,
) -> Result<(u32, DynamicBindGroupEntries<'a>)> {
    let bindings = bindings.extend_with_indices(((binding, value.as_entire_binding()),));
    Ok((binding + 1, bindings))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lapiz_image::texel::TexelType;

    use crate::shader_graph::{
        builtin::types::{
            atomic::{ArrayAtomicI32Type, ArrayAtomicU32Type, AtomicI32Type, AtomicU32Type},
            compound::{ColorType, RectType},
            handle::{ArrayMetadata, ArrayType, LayerType, TextureType},
            primitive::{BoolType, F32Metadata, F32Type, I32Metadata, I32Type, U32Type},
            vector::{ComponentMetadata, Vec2FType, Vec3IType, Vec4UType},
        },
        graph::slot::GraphValueType,
    };

    fn assert_unit_metadata_roundtrip(ty: &impl GraphValueType<MetadataType = ()>) {
        let serialized = ty.serialize_metadata(&()).unwrap();
        ty.deserialize_metadata(serialized).unwrap();
    }

    #[test]
    fn unit_metadata_roundtrips() {
        assert_unit_metadata_roundtrip(&BoolType);
        assert_unit_metadata_roundtrip(&AtomicI32Type);
        assert_unit_metadata_roundtrip(&AtomicU32Type);
        assert_unit_metadata_roundtrip(&ArrayAtomicI32Type { len: 4 });
        assert_unit_metadata_roundtrip(&ArrayAtomicU32Type { len: 4 });
        assert_unit_metadata_roundtrip(&TextureType::default());
        assert_unit_metadata_roundtrip(&LayerType {
            texel_type: TexelType::RGBA8,
        });
    }

    #[test]
    fn array_metadata_roundtrips_and_validates_length() {
        let array_ty = ArrayType {
            element_type: Arc::new(F32Type),
            len: 2,
        };
        let metadata = ArrayMetadata {
            elements: vec![
                Box::new(F32Metadata::zero_to_one()),
                Box::new(
                    F32Metadata::new(-10.0, 50.0)
                        .step(0.5)
                        .logarithmic()
                        .allow_beyond_range(),
                ),
            ],
        };

        let serialized = array_ty.serialize_metadata(&metadata).unwrap();
        let deserialized = array_ty.deserialize_metadata(serialized).unwrap();
        assert_eq!(deserialized.elements.len(), 2);

        let first = deserialized.elements[0]
            .downcast_ref::<F32Metadata>()
            .unwrap();
        assert_eq!(first.min, 0.0);
        assert_eq!(first.max, 1.0);
        assert_eq!(first.step, 0.01);
        assert!(!first.logarithmic);
        assert!(!first.allow_beyond_range);

        let second = deserialized.elements[1]
            .downcast_ref::<F32Metadata>()
            .unwrap();
        assert_eq!(second.min, -10.0);
        assert_eq!(second.max, 50.0);
        assert_eq!(second.step, 0.5);
        assert!(second.logarithmic);
        assert!(second.allow_beyond_range);

        let shorter = ArrayType {
            element_type: Arc::new(F32Type),
            len: 1,
        };
        let serialized_one = shorter
            .serialize_metadata(&shorter.default_metadata())
            .unwrap();
        assert!(array_ty.deserialize_metadata(serialized_one).is_err());
        assert!(
            array_ty
                .deserialize_metadata(toml::Value::Table(Default::default()))
                .is_err()
        );
    }

    #[test]
    fn component_metadata_roundtrips_and_validates_length() {
        let metadata = ComponentMetadata {
            components: [
                F32Metadata {
                    min: -10.0,
                    max: 10.0,
                    step: 0.5,
                    logarithmic: true,
                    allow_beyond_range: false,
                },
                F32Metadata {
                    min: 0.0,
                    max: 2.0,
                    step: 0.05,
                    logarithmic: false,
                    allow_beyond_range: true,
                },
            ],
            edit_together: true,
        };

        let serialized = Vec2FType.serialize_metadata(&metadata).unwrap();
        let deserialized = Vec2FType.deserialize_metadata(serialized).unwrap();
        assert_eq!(deserialized.edit_together, metadata.edit_together);
        for (actual, expected) in deserialized.components.iter().zip(&metadata.components) {
            assert_eq!(actual.min, expected.min);
            assert_eq!(actual.max, expected.max);
            assert_eq!(actual.step, expected.step);
            assert_eq!(actual.logarithmic, expected.logarithmic);
            assert_eq!(actual.allow_beyond_range, expected.allow_beyond_range);
        }

        let vec3_meta = ComponentMetadata {
            components: [
                I32Metadata {
                    min: -5,
                    max: 5,
                    step: 1,
                    logarithmic: false,
                    allow_beyond_range: false,
                },
                I32Metadata::default(),
                I32Metadata {
                    min: 0,
                    max: 255,
                    step: 2,
                    logarithmic: true,
                    allow_beyond_range: true,
                },
            ],
            edit_together: false,
        };
        let vec3_serialized = Vec3IType.serialize_metadata(&vec3_meta).unwrap();
        let vec3_deserialized = Vec3IType.deserialize_metadata(vec3_serialized).unwrap();
        assert_eq!(vec3_deserialized.components[0].min, -5);
        assert_eq!(vec3_deserialized.components[2].step, 2);

        for ty_result in [
            Vec4UType
                .serialize_metadata(&Vec4UType.default_metadata())
                .and_then(|v| Vec4UType.deserialize_metadata(v))
                .map(|_| ()),
            ColorType
                .serialize_metadata(&ColorType.default_metadata())
                .and_then(|v| ColorType.deserialize_metadata(v))
                .map(|_| ()),
            RectType
                .serialize_metadata(&RectType.default_metadata())
                .and_then(|v| RectType.deserialize_metadata(v))
                .map(|_| ()),
        ] {
            ty_result.unwrap();
        }

        let wrong_len = ColorType
            .serialize_metadata(&ColorType.default_metadata())
            .unwrap();
        assert!(Vec2FType.deserialize_metadata(wrong_len).is_err());

        let scalar_meta = I32Type.default_metadata();
        let scalar_serialized = I32Type.serialize_metadata(&scalar_meta).unwrap();
        let scalar_deserialized = I32Type.deserialize_metadata(scalar_serialized).unwrap();
        assert_eq!(scalar_deserialized.min, scalar_meta.min);

        let u32_meta = U32Type.default_metadata();
        let u32_serialized = U32Type.serialize_metadata(&u32_meta).unwrap();
        let u32_deserialized = U32Type.deserialize_metadata(u32_serialized).unwrap();
        assert_eq!(u32_deserialized.max, u32_meta.max);
    }
}
