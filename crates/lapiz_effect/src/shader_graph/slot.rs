use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
};

use anyhow::Result;
use downcast_rs::Downcast;
use dyn_clone::DynClone;
use lapiz_assets::store::AssetRegistry;
use lapiz_render::{
    bind_group_entries::DynamicBindGroupEntries,
    bind_group_layout_entries::DynamicBindGroupLayoutEntries,
};
use lapiz_utils::wrapper;
use lapiz_wesl::codegen::{DeclList, StmtList};
use parse_display::Display;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
#[allow(
    clippy::wildcard_imports,
    reason = "wesl quote macros resolve syntax types from this prelude"
)]
use wesl::syntax::*;
use wesl_quote::quote_statement;
use wgpu::{Device, Queue};

use crate::shader_graph::{
    GraphElement,
    node::{GraphNodeCodeGenContext, GraphNodeId},
    save::GraphValueTypeId,
    variable::{GraphLiteral, GraphLiteralMetadata, GraphLiteralValue, GraphShaderLiteralValue},
};

wrapper! {
    /// A strongly-typed unique identifier for an input slot in a [`Graph`](crate::shader_graph::graph::Graph).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Display)]
    #[display("{0}")]
    pub GraphInputSlotId : Uuid
}

wrapper! {
    /// A strongly-typed unique identifier for an output slot in a [`Graph`](crate::shader_graph::graph::Graph).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Display)]
    #[display("{0}")]
    pub GraphOutputSlotId : Uuid
}

/// Storage for all input and output slot instances within a [`Graph`](crate::shader_graph::graph::Graph).
///
/// `GraphSlots` maintains the bidirectional connection topology between [`GraphInputSlotData`]
/// (each holding at most one upstream [`GraphOutputSlotId`]) and [`GraphOutputSlotData`] (each
/// tracking the set of downstream [`GraphInputSlotId`]s connected to it).
#[derive(Default)]
pub struct GraphSlots {
    pub(crate) inputs: HashMap<GraphInputSlotId, GraphInputSlotData>,
    pub(crate) outputs: HashMap<GraphOutputSlotId, GraphOutputSlotData>,
}

impl GraphSlots {
    pub fn get_input(&self, id: &GraphInputSlotId) -> Option<&GraphInputSlotData> {
        self.inputs.get(id)
    }

    pub fn get_output(&self, id: &GraphOutputSlotId) -> Option<&GraphOutputSlotData> {
        self.outputs.get(id)
    }

    pub fn get_connected(&self, input_id: &GraphInputSlotId) -> Option<&GraphOutputSlotData> {
        let input = self.inputs.get(input_id)?;
        self.outputs.get(input.connected.as_ref()?)
    }
}

/// A template definition for an input slot returned by [`GraphNode::create_inputs`](crate::shader_graph::node::GraphNode::create_inputs).
pub struct GraphDefaultInputSlot {
    pub name: String,
    pub literal: GraphLiteral,
}

impl GraphDefaultInputSlot {
    pub fn new<T: GraphValueType + Default>(
        name: String,
        value: T::ValueType,
        metadata: T::MetadataType,
    ) -> Self {
        Self {
            name,
            literal: GraphLiteral::new::<T>(value, metadata),
        }
    }

    pub fn new_boxed(
        name: String,
        ty: Arc<dyn ErasedGraphValueType>,
        value: Box<dyn GraphLiteralValue>,
        metadata: Box<dyn GraphLiteralMetadata>,
    ) -> Self {
        Self {
            name,
            literal: GraphLiteral::new_boxed(value, metadata, ty),
        }
    }

    pub fn new_boxed_default(name: String, ty: Arc<dyn ErasedGraphValueType>) -> Self {
        Self {
            name,
            literal: GraphLiteral::new_boxed_default(ty),
        }
    }
}

/// Runtime data for an input slot on a node, holding its fallback [`GraphLiteral`] and optional upstream connection.
pub struct GraphInputSlotData {
    pub node_id: GraphNodeId,
    pub name: String,
    pub data: GraphLiteral,
    pub connected: Option<GraphOutputSlotId>,
}

/// A template definition for an output slot returned by [`GraphNode::create_outputs`](crate::shader_graph::node::GraphNode::create_outputs).
pub struct GraphDefaultOutputSlot {
    pub name: String,
    pub ty: Arc<dyn ErasedGraphValueType>,
}

impl GraphDefaultOutputSlot {
    pub fn new<T: GraphValueType + Default>(name: String) -> Self {
        Self {
            name,
            ty: Arc::new(T::default()),
        }
    }

    pub fn new_non_default<T: GraphValueType>(name: String, ty: T) -> Self {
        Self {
            name,
            ty: Arc::new(ty),
        }
    }

    pub fn new_boxed(name: String, ty: Arc<dyn ErasedGraphValueType>) -> Self {
        Self { name, ty }
    }
}

/// Runtime data for an output slot on a node, holding its value type and set of connected downstream input slots.
pub struct GraphOutputSlotData {
    pub node_id: GraphNodeId,
    pub name: String,
    pub data_ty: Arc<dyn ErasedGraphValueType>,
    pub connected: HashSet<GraphInputSlotId>,
}

/// The shader binding stage or role for which a [`GraphValueType`] generates layout and binding entries.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GraphShaderStage {
    Input,
    Eval,
    Main,
}

/// Defines a data type that can flow through shader graph slots, be edited as a literal, and bind to GPU shaders.
///
/// Implementors of `GraphValueType` bridge three representations of a shader value:
/// - [`AssociatedLiteralType`](Self::AssociatedLiteralType): The CPU-side literal value edited in
///   unconnected input slots and serialized to TOML.
/// - [`PreparedShaderType`](Self::PreparedShaderType): The GPU-uploaded resource (such as a
///   uniform buffer, storage buffer, or texture binding) created by
///   [`prepare_to_shader`](Self::prepare_to_shader).
/// - WGSL code generation: Inline literal expressions via [`literal_to_code`](Self::literal_to_code),
///   bind group layout/entry declarations via [`push_shader_layout`](Self::push_shader_layout) and
///   [`push_shader_binding`](Self::push_shader_binding), and pass I/O accessors via
///   [`handle_input_values`](Self::handle_input_values) and
///   [`handle_output_values`](Self::handle_output_values).
pub trait GraphValueType: Send + Sync + 'static + DynClone {
    type ValueType: GraphLiteralValue;
    type MetadataType: GraphLiteralMetadata;
    // TODO Better naming
    // This means the resources that is uploaded to gpu and can be binded in pipelines.
    type PreparedShaderType: GraphShaderLiteralValue;
    type Message: GraphLiteralUpdateMessage;

    /// Id of the value type.
    fn id(&self) -> GraphValueTypeId;

    /// Add the binding layout of this type to shader file and pipeline layout.
    fn push_shader_layout(
        &self,
        name: &str,
        stage: GraphShaderStage,
        group: u32,
        binding: u32,
        bindings: DynamicBindGroupLayoutEntries,
        shader: DeclList,
    ) -> Result<(u32, DynamicBindGroupLayoutEntries, DeclList)>;
    /// Add the binding of prepared value of this type to bind group.
    fn push_shader_binding<'a>(
        &self,
        stage: GraphShaderStage,
        value: &'a Self::PreparedShaderType,
        binding: u32,
        bindings: DynamicBindGroupEntries<'a>,
    ) -> Result<(u32, DynamicBindGroupEntries<'a>)>;
    /// Inject extra shader body into built shader. Used in LayerType to generate helpers like xxx_load and xxx_store.
    fn generate_extra_shader_body(
        &self,
        _stage: GraphShaderStage,
        _name: &str,
    ) -> Option<DeclList> {
        None
    }

    /// Prepare the value to gpu buffers and textures.
    fn prepare_to_shader(
        &self,
        data: &Self::ValueType,
        device: &Device,
        queue: &Queue,
    ) -> Result<Self::PreparedShaderType>;

    /// When the type is use in an output node, what input it requires.
    fn as_output_node_inputs(&self) -> Vec<GraphDefaultInputSlot>
    where
        Self: Sized,
    {
        let ty = Arc::<Self>::from(dyn_clone::clone_box(self));
        vec![GraphDefaultInputSlot::new_boxed_default("value".into(), ty)]
    }
    /// When the type is used in an input node, what inputs it requires.
    fn as_input_node_inputs(&self) -> Vec<GraphDefaultInputSlot>
    where
        Self: Sized,
    {
        Vec::new()
    }
    /// When the type is use in an input node, what it outputs.
    fn as_input_node_outputs(&self) -> Vec<GraphDefaultOutputSlot>
    where
        Self: Sized,
    {
        let ty = Arc::<Self>::from(dyn_clone::clone_box(self));
        vec![GraphDefaultOutputSlot::new_boxed("value".into(), ty)]
    }
    /// Transfers the input variable to the output slot so the expression in output slot can be used in another node.
    fn transfer_input_variable_to_output_slot(
        &self,
        input_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList> {
        ctx.get_output(base_index)?;
        ctx.output_slot_idents.insert(
            ctx.outputs[base_index],
            Ident::new(input_name.to_string()).into(),
        );
        Ok(StmtList::new())
    }
    /// Reads the output slot to an target variable.
    fn read_output_slot_to_input_variable(
        &self,
        output_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList> {
        let value = ctx.get_input(base_index)?;
        let output = Ident::new(output_name.to_string());
        Ok(quote_statement! { @if(!EVAL) { #output = #value; } }.into())
    }

    /// Returns whether the value requires evaluation before main pass in shader.
    fn requires_eval(&self) -> bool {
        false
    }
    /// Post-evaluation hook that can be used to modify the value before it is used in a shader.
    fn post_eval(
        &self,
        _value: &mut Self::PreparedShaderType,
        _device: &Device,
        _queue: &Queue,
    ) -> Result<()> {
        Ok(())
    }

    fn default_literal(&self) -> Self::ValueType;
    fn default_metadata(&self) -> Self::MetadataType;
    /// Returns the WGSL variable type name for this value type.
    fn wgsl_variable_type_name(&self) -> Option<&'static str>;
    /// Returns the WGSL storage type name for this value type.
    fn wgsl_storage_type_name(&self) -> Option<&'static str> {
        self.wgsl_variable_type_name()
    }
    /// Decodes the storage expression for this value type.
    fn decode_storage_expr(&self, expr: Expression) -> Expression {
        expr
    }
    /// Encodes the storage expression for this value type.
    fn encode_storage_expr(&self, expr: Expression) -> Expression {
        expr
    }
    fn wgsl_array_element_stride(&self) -> Option<u64> {
        None
    }
    fn hue_chroma(&self) -> (f32, f32);
    fn view_literal<'a>(
        &self,
        data: &'a Self::ValueType,
        metadata: &'a Self::MetadataType,
        // TODO should this change to GraphResources?
        assets: &AssetRegistry,
    ) -> GraphElement<'static, Self::Message>;
    fn update_literal(
        &self,
        data: &mut Self::ValueType,
        metadata: &mut Self::MetadataType,
        message: Self::Message,
    );
    fn literal_to_code(&self, data: &Self::ValueType) -> Option<Expression>;

    fn serialize_literal(
        &self,
        data: &Self::ValueType,
        assets: &AssetRegistry,
    ) -> Result<toml::Value>;
    fn deserialize_literal(
        &self,
        deserializer: toml::Value,
        assets: &AssetRegistry,
    ) -> Result<Self::ValueType>;
    fn serialize_metadata(&self, metadata: &Self::MetadataType) -> Result<toml::Value>;
    fn deserialize_metadata(&self, deserializer: toml::Value) -> Result<Self::MetadataType>;
}

/// Marker trait for cloneable, downcastable UI messages that update a [`GraphValueType`]'s literal value.
pub trait GraphLiteralUpdateMessage: DynClone + Send + Sync + 'static + Downcast {}

impl<T: DynClone + Send + Sync + 'static> GraphLiteralUpdateMessage for T {}
downcast_rs::impl_downcast!(GraphLiteralUpdateMessage);

/// A type-erased literal update message paired with the target [`GraphInputSlotId`].
pub struct ErasedGraphLiteralUpdateMessage {
    pub inner: Box<dyn GraphLiteralUpdateMessage>,
    pub id: GraphInputSlotId,
}

impl fmt::Debug for ErasedGraphLiteralUpdateMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ErasedGraphLiteralUpdateMessage")
            .field("id", &self.id)
            .finish()
    }
}

impl Clone for ErasedGraphLiteralUpdateMessage {
    fn clone(&self) -> Self {
        Self {
            inner: dyn_clone::clone_box(&*self.inner),
            id: self.id,
        }
    }
}

/// Object-safe, type-erased counterpart to [`GraphValueType`].
pub trait ErasedGraphValueType: Send + Sync + 'static + DynClone + Downcast {
    fn hue_chroma(&self) -> (f32, f32);
    fn id(&self) -> GraphValueTypeId;

    fn push_shader_layout(
        &self,
        name: &str,
        stage: GraphShaderStage,
        group: u32,
        binding: u32,
        bindings: DynamicBindGroupLayoutEntries,
        shader: DeclList,
    ) -> Result<(u32, DynamicBindGroupLayoutEntries, DeclList)>;
    fn push_shader_binding<'a>(
        &self,
        stage: GraphShaderStage,
        value: &'a dyn GraphShaderLiteralValue,
        binding: u32,
        bindings: DynamicBindGroupEntries<'a>,
    ) -> Result<(u32, DynamicBindGroupEntries<'a>)>;
    fn generate_extra_shader_body(
        &self,
        _stage: GraphShaderStage,
        _name: &str,
    ) -> Option<DeclList> {
        None
    }

    fn prepare_to_shader(
        &self,
        data: &dyn GraphLiteralValue,
        device: &Device,
        queue: &Queue,
    ) -> Result<Box<dyn GraphShaderLiteralValue>>;

    fn as_output_node_inputs(&self) -> Vec<GraphDefaultInputSlot>;
    fn as_input_node_inputs(&self) -> Vec<GraphDefaultInputSlot>;
    fn as_input_node_outputs(&self) -> Vec<GraphDefaultOutputSlot>;
    fn transfer_input_variable_to_output_slot(
        &self,
        input_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList>;
    fn read_output_slot_to_input_variable(
        &self,
        output_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList>;

    // Eval means eval stage in effect
    fn requires_eval(&self) -> bool;
    fn post_eval(
        &self,
        value: &mut dyn GraphShaderLiteralValue,
        device: &Device,
        queue: &Queue,
    ) -> Result<()>;

    fn default_literal(&self) -> Box<dyn GraphLiteralValue>;
    fn default_metadata(&self) -> Box<dyn GraphLiteralMetadata>;
    fn wgsl_variable_type_name(&self) -> Option<&'static str>;
    fn wgsl_storage_type_name(&self) -> Option<&'static str>;
    fn decode_storage_expr(&self, expr: Expression) -> Expression;
    fn encode_storage_expr(&self, expr: Expression) -> Expression;
    fn wgsl_array_element_stride(&self) -> Option<u64> {
        None
    }
    fn view_literal<'a>(
        &self,
        slot_id: GraphInputSlotId,
        data: &'a dyn GraphLiteralValue,
        metadata: &'a dyn GraphLiteralMetadata,
        assets: &AssetRegistry,
    ) -> GraphElement<'static, ErasedGraphLiteralUpdateMessage>;
    fn update_literal(
        &self,
        data: &mut dyn GraphLiteralValue,
        metadata: &mut dyn GraphLiteralMetadata,
        message: ErasedGraphLiteralUpdateMessage,
    );
    fn literal_to_code(&self, data: &dyn GraphLiteralValue) -> Option<Expression>;
    fn serialize_literal(
        &self,
        data: &dyn GraphLiteralValue,
        assets: &AssetRegistry,
    ) -> Result<toml::Value>;
    fn deserialize_literal(
        &self,
        deserializer: toml::Value,
        assets: &AssetRegistry,
    ) -> Result<Box<dyn GraphLiteralValue>>;
    fn serialize_metadata(&self, metadata: &dyn GraphLiteralMetadata) -> Result<toml::Value>;
    fn deserialize_metadata(
        &self,
        deserializer: toml::Value,
    ) -> Result<Box<dyn GraphLiteralMetadata>>;
}

downcast_rs::impl_downcast!(ErasedGraphValueType);
dyn_clone::clone_trait_object!(ErasedGraphValueType);

impl<T: GraphValueType> ErasedGraphValueType for T {
    fn hue_chroma(&self) -> (f32, f32) {
        self.hue_chroma()
    }

    fn id(&self) -> GraphValueTypeId {
        GraphValueType::id(self)
    }

    fn push_shader_layout(
        &self,
        name: &str,
        stage: GraphShaderStage,
        group: u32,
        binding: u32,
        bindings: DynamicBindGroupLayoutEntries,
        shader: DeclList,
    ) -> Result<(u32, DynamicBindGroupLayoutEntries, DeclList)> {
        GraphValueType::push_shader_layout(self, name, stage, group, binding, bindings, shader)
    }

    fn push_shader_binding<'a>(
        &self,
        stage: GraphShaderStage,
        value: &'a dyn GraphShaderLiteralValue,
        binding: u32,
        bindings: DynamicBindGroupEntries<'a>,
    ) -> Result<(u32, DynamicBindGroupEntries<'a>)> {
        GraphValueType::push_shader_binding(
            self,
            stage,
            value
                .downcast_ref::<T::PreparedShaderType>()
                .expect("failed to downcast prepared shader literal"),
            binding,
            bindings,
        )
    }

    fn prepare_to_shader(
        &self,
        data: &dyn GraphLiteralValue,
        device: &Device,
        queue: &Queue,
    ) -> Result<Box<dyn GraphShaderLiteralValue>> {
        Ok(Box::new(GraphValueType::prepare_to_shader(
            self,
            data.downcast_ref::<T::ValueType>()
                .expect("failed to downcast graph literal"),
            device,
            queue,
        )?))
    }

    fn as_output_node_inputs(&self) -> Vec<GraphDefaultInputSlot> {
        GraphValueType::as_output_node_inputs(self)
    }

    fn as_input_node_inputs(&self) -> Vec<GraphDefaultInputSlot> {
        GraphValueType::as_input_node_inputs(self)
    }

    fn as_input_node_outputs(&self) -> Vec<GraphDefaultOutputSlot> {
        GraphValueType::as_input_node_outputs(self)
    }

    fn transfer_input_variable_to_output_slot(
        &self,
        input_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList> {
        GraphValueType::transfer_input_variable_to_output_slot(self, input_name, base_index, ctx)
    }

    fn read_output_slot_to_input_variable(
        &self,
        output_name: &str,
        base_index: usize,
        ctx: &mut GraphNodeCodeGenContext,
    ) -> Result<StmtList> {
        GraphValueType::read_output_slot_to_input_variable(self, output_name, base_index, ctx)
    }

    fn requires_eval(&self) -> bool {
        GraphValueType::requires_eval(self)
    }

    fn post_eval(
        &self,
        value: &mut dyn GraphShaderLiteralValue,
        device: &Device,
        queue: &Queue,
    ) -> Result<()> {
        GraphValueType::post_eval(
            self,
            value
                .downcast_mut::<T::PreparedShaderType>()
                .expect("failed to downcast prepared shader literal"),
            device,
            queue,
        )
    }

    fn generate_extra_shader_body(&self, stage: GraphShaderStage, name: &str) -> Option<DeclList> {
        GraphValueType::generate_extra_shader_body(self, stage, name)
    }

    fn default_literal(&self) -> Box<dyn GraphLiteralValue> {
        Box::new(self.default_literal())
    }

    fn default_metadata(&self) -> Box<dyn GraphLiteralMetadata> {
        Box::new(self.default_metadata())
    }

    fn wgsl_variable_type_name(&self) -> Option<&'static str> {
        GraphValueType::wgsl_variable_type_name(self)
    }

    fn wgsl_storage_type_name(&self) -> Option<&'static str> {
        GraphValueType::wgsl_storage_type_name(self)
    }

    fn decode_storage_expr(&self, expr: Expression) -> Expression {
        GraphValueType::decode_storage_expr(self, expr)
    }

    fn encode_storage_expr(&self, expr: Expression) -> Expression {
        GraphValueType::encode_storage_expr(self, expr)
    }

    fn wgsl_array_element_stride(&self) -> Option<u64> {
        GraphValueType::wgsl_array_element_stride(self)
    }

    fn view_literal<'a>(
        &self,
        slot_id: GraphInputSlotId,
        data: &'a dyn GraphLiteralValue,
        metadata: &'a dyn GraphLiteralMetadata,
        assets: &AssetRegistry,
    ) -> GraphElement<'static, ErasedGraphLiteralUpdateMessage> {
        self.view_literal(
            data.downcast_ref::<T::ValueType>()
                .expect("failed to downcast graph literal"),
            metadata
                .downcast_ref::<T::MetadataType>()
                .expect("failed to downcast graph literal metadata"),
            assets,
        )
        .map(move |message| ErasedGraphLiteralUpdateMessage {
            inner: Box::new(message),
            id: slot_id,
        })
    }

    fn update_literal(
        &self,
        data: &mut dyn GraphLiteralValue,
        metadata: &mut dyn GraphLiteralMetadata,
        message: ErasedGraphLiteralUpdateMessage,
    ) {
        let data = data
            .downcast_mut::<T::ValueType>()
            .expect("failed to downcast graph literal");
        let message = match message.inner.downcast::<T::Message>() {
            Ok(message) => message,
            Err(_) => panic!("failed to downcast graph literal message"),
        };
        let metadata = metadata
            .downcast_mut::<T::MetadataType>()
            .expect("failed to downcast graph literal metadata");

        self.update_literal(data, metadata, *message);
    }

    fn literal_to_code(&self, data: &dyn GraphLiteralValue) -> Option<Expression> {
        self.literal_to_code(
            data.downcast_ref::<T::ValueType>()
                .expect("failed to downcast graph literal"),
        )
    }

    fn serialize_literal(
        &self,
        data: &dyn GraphLiteralValue,
        assets: &AssetRegistry,
    ) -> Result<toml::Value> {
        self.serialize_literal(
            data.downcast_ref::<T::ValueType>()
                .expect("failed to downcast graph literal"),
            assets,
        )
    }

    fn deserialize_literal(
        &self,
        deserializer: toml::Value,
        assets: &AssetRegistry,
    ) -> Result<Box<dyn GraphLiteralValue>> {
        Ok(Box::new(self.deserialize_literal(deserializer, assets)?))
    }

    fn serialize_metadata(&self, metadata: &dyn GraphLiteralMetadata) -> Result<toml::Value> {
        self.serialize_metadata(
            metadata
                .downcast_ref::<T::MetadataType>()
                .expect("failed to downcast graph literal metadata"),
        )
    }

    fn deserialize_metadata(
        &self,
        deserializer: toml::Value,
    ) -> Result<Box<dyn GraphLiteralMetadata>> {
        Ok(Box::new(self.deserialize_metadata(deserializer)?))
    }
}
