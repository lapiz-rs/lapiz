use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

use anyhow::{Context as _, Result, anyhow, bail};
use indexmap::IndexMap;
use lapiz_assets::{asset::UntypedAssetId, store::AssetRegistry};
use lapiz_effect::{
    asset::{
        EffectInputSlotId, EffectOutputSlotId, EffectPassDispatchStrategy, EffectPassInputSlotId,
        EffectPassOutputSlotId,
    },
    instance::{EffectInputs, EffectInstance},
    render::{EffectRenderer, pass_input_ident, pass_output_ident},
    shader_graph::{
        builtin::types::handle::LayerType,
        function::GraphFunction,
        graph::{GraphResources, GraphVarIdentGenerator},
        node::{GraphNodeInputSource, GraphNodeOutputTarget, GraphNodeRegistry},
        save::SerializableGraphLiteral,
        slot::{ErasedGraphLiteralUpdateMessage, ErasedGraphValueType, GraphShaderStage},
        variable::{GraphLiteral, GraphShaderLiteral},
    },
};
use lapiz_image::{image, texel::TexelType};
use lapiz_render::{bind_group_layout_entries::DynamicBindGroupLayoutEntries, render, wesl_jit};
use lapiz_wesl::codegen::{DeclList, ModuleTemplate, StmtList};
#[allow(
    clippy::wildcard_imports,
    reason = "wesl quote macros resolve syntax types from this prelude"
)]
use wesl::syntax::*;
use wesl_quote::quote_statement;
use wgpu::{BindGroupLayoutEntry, Device, Queue, ShaderStages};

use crate::{
    asset::{BrushPreset, BrushPresetMetadata, SerializableBrushParameter},
    brush,
    render::{
        graph::{
            BRUSH_GRAPH_TYPES, MAIN_DAB_BUFFER, SPACING_OUTPUT, STROKE_RESULT, brush_builtin_types,
            brush_graph_resources, main_builtin_types, main_graph_nodes, postprocess_builtin_types,
            postprocess_graph_nodes, spacing_graph_nodes,
        },
        pipeline::BrushMainPipeline,
    },
};

const SPACING_RESOURCE_GROUP: u32 = 1;

/// Runtime brush parameter pairing a display name with a live [`GraphLiteral`] value.
#[derive(Clone)]
pub struct BrushParameter {
    pub name: String,
    pub value: GraphLiteral,
}

/// GPU-ready compiled representation of a [`BrushPresetInstance`] for a specific target and selection texel format.
///
/// Bundles the compiled WESL spacing shader and its bind group layout metadata, the two-stage
/// [`BrushMainPipeline`], and the [`EffectRenderer`] used to execute the postprocess effect.
pub struct CompiledBrushPreset {
    pub spacing: String,
    pub spacing_resource_layouts: Vec<BindGroupLayoutEntry>,
    pub spacing_builtin_types: BTreeMap<String, Arc<dyn ErasedGraphValueType>>,
    pub spacing_parameters: Arc<[GraphLiteral]>,
    pub main: BrushMainPipeline,
    pub postprocess: EffectRenderer,
    pub postprocess_inputs: EffectInputs,
    pub postprocess_output: EffectOutputSlotId,
}

/// Live, editable runtime instance of a [`BrushPreset`].
///
/// `BrushPresetInstance` holds instantiated [`EffectInstance`] graphs for the spacing, main, and
/// postprocess stages along with deserialized [`BrushParameter`] values. It validates structural
/// invariants on the effect passes, synchronizes exposed effect input slots with the parameter
/// map, serializes back into a [`BrushPreset`] asset via [`as_asset`](Self::as_asset), and compiles
/// the graphs into a [`CompiledBrushPreset`] via [`compile`](Self::compile).
pub struct BrushPresetInstance {
    asset_id: Option<UntypedAssetId>,
    metadata: BrushPresetMetadata,

    spacing_effect: EffectInstance,
    main_effect: EffectInstance,
    postprocess_effect: EffectInstance,
    parameters: IndexMap<EffectInputSlotId, BrushParameter>,
}

impl BrushPresetInstance {
    pub fn new(
        preset: &BrushPreset,
        asset_id: Option<UntypedAssetId>,
        assets: AssetRegistry,
    ) -> (Option<Self>, Vec<anyhow::Error>) {
        let mut errors = Vec::new();

        let mut load_effect = |stage: &str, effect, resources| -> Option<EffectInstance> {
            let (maybe_effect, effect_errors) = EffectInstance::from_asset(effect, resources);
            errors.extend(effect_errors.into_iter().map(|error| {
                error.context(format!(
                    "Brush preset '{}' {stage} effect failed to deserialize",
                    preset.metadata.name
                ))
            }));
            if maybe_effect.is_none() {
                errors.push(anyhow!(
                    "Brush preset '{}' {stage} effect failed to deserialize",
                    preset.metadata.name
                ));
            }
            maybe_effect
        };

        let spacing_effect = load_effect(
            "spacing",
            &preset.spacing_effect,
            spacing_effect_resources(assets.clone()),
        );
        let main_effect = load_effect(
            "main",
            &preset.main_effect,
            main_effect_resources(assets.clone()),
        );
        let postprocess_effect = load_effect(
            "postprocess",
            &preset.postprocess_effect,
            postprocess_effect_resources(assets.clone()),
        );

        let (Some(spacing_effect), Some(main_effect), Some(postprocess_effect)) =
            (spacing_effect, main_effect, postprocess_effect)
        else {
            return (None, errors);
        };

        if let Err(error) = validate_spacing_effect(&spacing_effect) {
            errors.push(error);
        }
        if let Err(error) = validate_main_effect(&main_effect) {
            errors.push(error);
        }

        let mut parameters = IndexMap::new();
        for effect in [&spacing_effect, &main_effect, &postprocess_effect] {
            for (id, slot) in &effect.inputs {
                let value = match preset.parameters.get(id) {
                    Some(persisted) => match persisted
                        .value
                        .deserialize(BRUSH_GRAPH_TYPES.as_ref(), &assets)
                    {
                        Ok(value) => value,
                        Err(error) => {
                            errors.push(anyhow::Error::new(error).context(format!(
                                "Brush parameter '{}' failed to deserialize, using default",
                                slot.name
                            )));
                            GraphLiteral::new_boxed_default(slot.ty.clone())
                        }
                    },
                    None => GraphLiteral::new_boxed_default(slot.ty.clone()),
                };
                parameters.insert(
                    *id,
                    BrushParameter {
                        name: slot.name.clone(),
                        value,
                    },
                );
            }
        }

        (
            Some(Self {
                asset_id,
                metadata: preset.metadata.clone(),
                spacing_effect,
                main_effect,
                postprocess_effect,
                parameters,
            }),
            errors,
        )
    }

    pub fn as_asset(&self, assets: &AssetRegistry) -> Result<BrushPreset> {
        let parameters = self
            .parameters
            .iter()
            .map(|(id, parameter)| {
                Ok((
                    *id,
                    SerializableBrushParameter {
                        name: parameter.name.clone(),
                        value: SerializableGraphLiteral::serialize(&parameter.value, assets)?,
                    },
                ))
            })
            .collect::<Result<_>>()?;

        Ok(BrushPreset {
            metadata: self.metadata.clone(),
            spacing_effect: self.spacing_effect.as_asset()?,
            main_effect: self.main_effect.as_asset()?,
            postprocess_effect: self.postprocess_effect.as_asset()?,
            parameters,
        })
    }

    pub fn asset_id(&self) -> Option<UntypedAssetId> {
        self.asset_id
    }

    pub fn set_asset_id(&mut self, asset_id: Option<UntypedAssetId>) {
        self.asset_id = asset_id;
    }

    pub fn metadata(&self) -> &BrushPresetMetadata {
        &self.metadata
    }

    pub fn metadata_mut(&mut self) -> &mut BrushPresetMetadata {
        &mut self.metadata
    }

    pub fn spacing_effect(&self) -> &EffectInstance {
        &self.spacing_effect
    }

    pub fn spacing_effect_mut(&mut self) -> &mut EffectInstance {
        &mut self.spacing_effect
    }

    pub fn main_effect(&self) -> &EffectInstance {
        &self.main_effect
    }

    pub fn main_effect_mut(&mut self) -> &mut EffectInstance {
        &mut self.main_effect
    }

    pub fn postprocess_effect(&self) -> &EffectInstance {
        &self.postprocess_effect
    }

    pub fn postprocess_effect_mut(&mut self) -> &mut EffectInstance {
        &mut self.postprocess_effect
    }

    pub fn parameters(&self) -> &IndexMap<EffectInputSlotId, BrushParameter> {
        &self.parameters
    }

    pub fn parameters_mut(&mut self) -> &mut IndexMap<EffectInputSlotId, BrushParameter> {
        &mut self.parameters
    }

    pub fn update_parameter(
        &mut self,
        id: &EffectInputSlotId,
        message: ErasedGraphLiteralUpdateMessage,
    ) {
        if let Some(parameter) = self.parameters.get_mut(id) {
            parameter.value.update(message);
        }
    }

    pub fn resync_parameters(&mut self) {
        self.parameters.retain(|id, _| {
            [
                &self.spacing_effect,
                &self.main_effect,
                &self.postprocess_effect,
            ]
            .iter()
            .any(|effect| effect.inputs.contains_key(id))
        });
        for effect in [
            &self.spacing_effect,
            &self.main_effect,
            &self.postprocess_effect,
        ] {
            for (id, slot) in &effect.inputs {
                let parameter = self
                    .parameters
                    .entry(*id)
                    .or_insert_with(|| BrushParameter {
                        name: slot.name.clone(),
                        value: GraphLiteral::new_boxed_default(slot.ty.clone()),
                    });
                parameter.name = slot.name.clone();
            }
        }
    }

    #[tracing::instrument(skip_all, name = "compile_brush_preset")]
    pub fn compile(
        &self,
        target_layer_format: TexelType,
        selection_layer_format: TexelType,
        device: &Device,
        queue: &Queue,
    ) -> Result<CompiledBrushPreset> {
        validate_spacing_effect(&self.spacing_effect)?;
        validate_main_effect(&self.main_effect)?;

        let main_dab_output = named_output(&self.main_effect, MAIN_DAB_BUFFER)?;

        let spacing_builtin_types =
            brush_builtin_types(target_layer_format, selection_layer_format);
        let (spacing, spacing_resource_layouts, spacing_parameters) =
            self.compile_spacing_pass(&spacing_builtin_types)?;

        let shader_deps = &[&brush::PACKAGE];
        let main_types = main_builtin_types(target_layer_format, selection_layer_format);
        let pass = self
            .main_effect
            .single_pass()
            .context("Brush main effect must have exactly one pass")?;
        let mut main_inputs = Vec::new();
        let output_port = pass_output_port_of(&self.main_effect, main_dab_output)?;
        for node in pass.graph.iter_nodes() {
            if let Some(input) = node.data.as_pass_input() {
                let GraphNodeInputSource::Effect(id) = input.source else {
                    bail!("Brush main pass inputs must reference effect parameters");
                };
                let parameter = self
                    .parameters
                    .get(&id)
                    .context("Missing brush main parameter")?;
                let ty = self
                    .main_effect
                    .inputs
                    .get(&id)
                    .context("Unknown brush main parameter")?
                    .ty
                    .clone();
                let value = ty.prepare_to_shader(parameter.value.value(), device, queue)?;
                main_inputs.push((
                    pass_input_ident(input.id),
                    GraphShaderLiteral::new_boxed(value, ty),
                ));
            }
            if let Some(output) = node.data.as_pass_output()
                && output.id != output_port
            {
                bail!("Brush main pass must have a single dab output node");
            }
        }
        let output_type = self.main_effect.outputs[&main_dab_output]
            .ty
            .downcast_ref::<LayerType>()
            .context("Brush main output must be a layer")?
            .clone();
        let main = BrushMainPipeline::new(
            &pass.graph,
            &pass_output_ident(output_port),
            output_type,
            main_types,
            main_inputs,
            device,
            queue,
        )?;

        let postprocess_types =
            postprocess_builtin_types(target_layer_format, selection_layer_format);
        let postprocess = EffectRenderer::from_instance(
            &self.postprocess_effect,
            postprocess_types.into_iter().collect(),
            shader_deps,
            device.clone(),
            queue.clone(),
        )?;

        Ok(CompiledBrushPreset {
            spacing,
            spacing_resource_layouts,
            spacing_builtin_types,
            spacing_parameters: spacing_parameters.into(),
            main,
            postprocess,
            postprocess_inputs: self.prepare_effect_inputs(
                &self.postprocess_effect,
                device,
                queue,
            )?,
            postprocess_output: named_output(&self.postprocess_effect, STROKE_RESULT)?,
        })
    }

    fn prepare_effect_inputs(
        &self,
        effect: &EffectInstance,
        device: &Device,
        queue: &Queue,
    ) -> Result<EffectInputs> {
        effect
            .inputs
            .iter()
            .map(|(id, slot)| {
                let parameter = self
                    .parameters
                    .get(id)
                    .with_context(|| format!("Brush effect input {id:?} has no parameter"))?;
                let prepared = slot
                    .ty
                    .prepare_to_shader(parameter.value.value(), device, queue)?;
                Ok((
                    *id,
                    GraphShaderLiteral::new_boxed(prepared, slot.ty.clone()),
                ))
            })
            .collect()
    }

    fn compile_spacing_pass(
        &self,
        builtin_types: &BTreeMap<String, Arc<dyn ErasedGraphValueType>>,
    ) -> Result<(String, Vec<BindGroupLayoutEntry>, Vec<GraphLiteral>)> {
        let graph = &self.spacing_effect.passes.first().unwrap().1.graph;
        let spacing_port = pass_output_port_of(
            &self.spacing_effect,
            named_output(&self.spacing_effect, SPACING_OUTPUT)
                .context("Brush spacing effect has no 'spacing' output")?,
        )?;
        let spacing_ty = self
            .spacing_effect
            .outputs
            .values()
            .find(|slot| slot.name == SPACING_OUTPUT)
            .map(|slot| slot.ty.clone())
            .with_context(|| format!("Brush spacing effect has no '{SPACING_OUTPUT}' output"))?;

        let compiled = graph.compile(Vec::new(), GraphVarIdentGenerator::default())?;

        let mut declarations = DeclList::new();
        let mut layouts = Vec::new();
        let mut binding = 0;
        for (name, ty) in builtin_types {
            let (next, entries, shader) = ty.push_shader_layout(
                name,
                GraphShaderStage::Input,
                SPACING_RESOURCE_GROUP,
                binding,
                DynamicBindGroupLayoutEntries::new(ShaderStages::COMPUTE),
                declarations,
            )?;
            binding = next;
            layouts.extend(entries.to_vec());
            declarations = shader;
        }

        let mut parameters = Vec::new();
        for (id, slot) in &self.spacing_effect.inputs {
            let parameter = self
                .parameters
                .get(id)
                .with_context(|| format!("Brush effect input {id:?} has no parameter"))?;
            let port = pass_input_port_of(&self.spacing_effect, *id)?;
            let (next, entries, shader) = slot.ty.push_shader_layout(
                &pass_input_ident(port),
                GraphShaderStage::Input,
                SPACING_RESOURCE_GROUP,
                binding,
                DynamicBindGroupLayoutEntries::new(ShaderStages::COMPUTE),
                declarations,
            )?;
            binding = next;
            layouts.extend(entries.to_vec());
            declarations = shader;
            parameters.push(parameter.value.clone());
        }
        for (name, literal) in compiled.literal_bindings {
            let (next, entries, shader) = literal.ty().push_shader_layout(
                &name,
                GraphShaderStage::Input,
                SPACING_RESOURCE_GROUP,
                binding,
                DynamicBindGroupLayoutEntries::new(ShaderStages::COMPUTE),
                declarations,
            )?;
            binding = next;
            layouts.extend(entries.to_vec());
            declarations = shader;
            parameters.push(literal);
        }

        let output = Ident::new(pass_output_ident(spacing_port));
        let output_ty = Ident::new(
            spacing_ty
                .wgsl_variable_type_name()
                .with_context(|| {
                    format!(
                        "Brush spacing output must be a nameable value type, got '{}'",
                        spacing_ty.id().id
                    )
                })?
                .to_string(),
        );
        for body in compiled
            .extra_shader_bodies
            .into_iter()
            .collect::<BTreeMap<_, _>>()
            .into_values()
        {
            body.inject_body(&mut declarations);
        }

        let mut body = StmtList::new();
        body.push(quote_statement! { var #output: #output_ty; });
        body.extend(compiled.code);
        body.push(quote_statement! { return #output; });

        let mut template = ModuleTemplate::parse(include_str!("render/brush_sample.wesl"))?;
        template.add_declarations(declarations);
        template.replace_call_stmt("__codegen_required_spacing", &body);

        let shader = wesl_jit::compile_wesl_unit_with_config_and_include(
            template.into_unit(),
            &[&image::PACKAGE, &render::PACKAGE],
            |resolver| {
                resolver.add_module(
                    "package::brush_types".parse().unwrap(),
                    include_str!("../shaders/brush_types.wesl").into(),
                );
            },
            |_| {},
        )
        .context("Brush spacing WESL compilation failed")?;

        Ok((shader, layouts, parameters))
    }
}

fn validate_spacing_effect(effect: &EffectInstance) -> Result<()> {
    let pass = effect
        .single_pass()
        .context("Brush spacing effect must have exactly one pass")?;
    if pass.dispatch_strategy != EffectPassDispatchStrategy::Once {
        bail!("Brush spacing effect dispatch strategy must be Once");
    }

    Ok(())
}

fn validate_main_effect(effect: &EffectInstance) -> Result<()> {
    let pass = effect
        .single_pass()
        .context("Brush main effect must have exactly one pass")?;
    let EffectPassDispatchStrategy::EveryOutputLayerPixel(port) = pass.dispatch_strategy else {
        bail!("Brush main effect dispatch strategy must be EveryOutputLayerPixel");
    };

    let output = named_output(effect, MAIN_DAB_BUFFER)?;
    let expected_port = pass_output_port_of(effect, output)?;
    if port != expected_port {
        bail!("Brush main effect dispatch target must be the '{MAIN_DAB_BUFFER}' output port");
    }

    Ok(())
}

fn named_output(effect: &EffectInstance, name: &str) -> Result<EffectOutputSlotId> {
    effect
        .outputs
        .iter()
        .find(|(_, output)| output.name == name)
        .map(|(id, _)| *id)
        .with_context(|| format!("Brush effect has no '{name}' output"))
}

fn pass_input_port_of(
    effect: &EffectInstance,
    effect_input: EffectInputSlotId,
) -> Result<EffectPassInputSlotId> {
    for pass in effect.passes.values() {
        for node in pass.graph.iter_nodes() {
            let Some(input) = node.data.as_pass_input() else {
                continue;
            };
            if input.source == GraphNodeInputSource::Effect(effect_input) {
                return Ok(input.id);
            }
        }
    }
    bail!("Brush effect input {effect_input:?} is not bound by a pass input node")
}

fn pass_output_port_of(
    effect: &EffectInstance,
    effect_output: EffectOutputSlotId,
) -> Result<EffectPassOutputSlotId> {
    for pass in effect.passes.values() {
        for node in pass.graph.iter_nodes() {
            let Some(output) = node.data.as_pass_output() else {
                continue;
            };
            if matches!(output.target, GraphNodeOutputTarget::Effect(id) if id == effect_output) {
                return Ok(output.id);
            }
        }
    }
    bail!("Brush effect output {effect_output:?} is not bound by a pass output node")
}

pub static SPACING_GRAPH_NODES: LazyLock<Arc<GraphNodeRegistry>> =
    LazyLock::new(|| Arc::new(spacing_graph_nodes()));
pub static MAIN_GRAPH_NODES: LazyLock<Arc<GraphNodeRegistry>> =
    LazyLock::new(|| Arc::new(main_graph_nodes()));
pub static POSTPROCESS_GRAPH_NODES: LazyLock<Arc<GraphNodeRegistry>> =
    LazyLock::new(|| Arc::new(postprocess_graph_nodes()));

pub fn spacing_effect_resources(assets: AssetRegistry) -> GraphResources {
    brush_graph_resources(SPACING_GRAPH_NODES.clone(), assets)
}

pub fn main_effect_resources(assets: AssetRegistry) -> GraphResources {
    brush_graph_resources(MAIN_GRAPH_NODES.clone(), assets)
}

pub fn postprocess_effect_resources(assets: AssetRegistry) -> GraphResources {
    brush_graph_resources(POSTPROCESS_GRAPH_NODES.clone(), assets)
}

/// Wrapper around a reusable shader [`GraphFunction`] within a brush graph.
pub struct GraphFunctionInstance {
    graph_function: GraphFunction,
}

impl GraphFunctionInstance {
    pub fn new(graph_function: GraphFunction) -> Self {
        Self { graph_function }
    }

    pub fn graph_function(&self) -> &GraphFunction {
        &self.graph_function
    }

    pub fn graph_function_mut(&mut self) -> &mut GraphFunction {
        &mut self.graph_function
    }
}
