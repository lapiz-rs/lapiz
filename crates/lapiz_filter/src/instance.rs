use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use lapiz_assets::{
    asset::{AssetHandle, AssetId},
    store::AssetRegistry,
};
use lapiz_effect::{
    asset::EffectInputSlotId,
    instance::EffectInstance,
    shader_graph::{
        builtin::types::handle::LayerType, graph::GraphResources, save::SerializableGraphLiteral,
        slot::ErasedGraphLiteralUpdateMessage, variable::GraphLiteral,
    },
};

use crate::{
    asset::{FilterPreset, FilterPresetMetadata, SerializableFilterParameter},
    render::graph::filter_graph_resources,
};

/// A runtime user-adjustable filter parameter pairing a display name with a live [`GraphLiteral`] value.
#[derive(Clone)]
pub struct FilterParameter {
    pub name: String,
    pub value: GraphLiteral,
}

/// The live runtime state of a [`FilterPreset`] loaded for parameter adjustment, graph editing, or GPU execution.
///
/// `FilterInstance` wraps a live [`EffectInstance`] alongside resolved [`FilterParameter`] values for
/// every non-layer input slot of the effect. While the target [`LayerType`] input and output slots
/// are bound automatically by [`FilterRenderer`](crate::render::FilterRenderer) when processing canvas
/// layers, all remaining effect inputs are exposed as user-configurable parameters and kept synchronized
/// with the underlying [`EffectInstance`] signature.
pub struct FilterInstance {
    filter_id: Option<AssetId<FilterPreset>>,
    metadata: FilterPresetMetadata,
    effect: EffectInstance,
    parameters: IndexMap<EffectInputSlotId, FilterParameter>,
}

impl FilterInstance {
    pub fn from_asset(
        handle: &AssetHandle<FilterPreset>,
        assets: &AssetRegistry,
    ) -> (Option<Self>, Vec<anyhow::Error>) {
        let preset = match handle.get() {
            Ok(preset) => preset,
            Err(e) => {
                return (
                    None,
                    vec![anyhow!("Filter preset asset is not loaded yet: {e}")],
                );
            }
        };
        let (mut instance, errors) = Self::new(&preset, filter_graph_resources(assets.clone()));
        if let Some(instance) = &mut instance {
            instance.filter_id = Some(handle.id());
        }
        (instance, errors)
    }

    pub fn new(
        preset: &FilterPreset,
        resources: GraphResources,
    ) -> (Option<Self>, Vec<anyhow::Error>) {
        let (maybe_effect, effect_errors) =
            EffectInstance::from_asset(&preset.effect, resources.clone());
        let mut errors = effect_errors
            .into_iter()
            .map(|error| {
                error.context(format!(
                    "Filter preset '{}' effect failed to deserialize",
                    preset.metadata.name
                ))
            })
            .collect::<Vec<_>>();
        let Some(effect) = maybe_effect else {
            errors.push(anyhow!(
                "Failed to deserialize filter preset '{}' effect",
                preset.metadata.name
            ));
            return (None, errors);
        };

        let mut parameters = IndexMap::new();
        for (id, slot) in &effect.inputs {
            let value = match preset.parameters.get(id) {
                Some(persisted) => match persisted
                    .value
                    .deserialize(&resources.type_registry, &resources.assets)
                {
                    Ok(value) => value,
                    Err(error) => {
                        errors.push(anyhow::Error::new(error).context(format!(
                            "Filter parameter '{}' failed to deserialize, using default",
                            slot.name
                        )));
                        GraphLiteral::new_boxed_default(slot.ty.clone())
                    }
                },
                None => GraphLiteral::new_boxed_default(slot.ty.clone()),
            };
            parameters.insert(
                *id,
                FilterParameter {
                    name: slot.name.clone(),
                    value,
                },
            );
        }

        for (id, persisted) in &preset.parameters {
            if !effect.inputs.contains_key(id) {
                errors.push(anyhow!(
                    "Filter preset '{}' has a parameter '{}' with no matching effect input",
                    preset.metadata.name,
                    persisted.name
                ));
            }
        }

        (
            Some(Self {
                filter_id: None,
                metadata: preset.metadata.clone(),
                effect,
                parameters,
            }),
            errors,
        )
    }

    pub fn as_asset(&self, assets: &AssetRegistry) -> Result<FilterPreset> {
        let mut parameters = IndexMap::new();
        for (id, parameter) in &self.parameters {
            parameters.insert(
                *id,
                SerializableFilterParameter {
                    name: parameter.name.clone(),
                    value: SerializableGraphLiteral::serialize(&parameter.value, assets)?,
                },
            );
        }
        Ok(FilterPreset {
            metadata: self.metadata.clone(),
            effect: self.effect.as_asset()?,
            parameters,
        })
    }

    pub fn asset_id(&self) -> Option<AssetId<FilterPreset>> {
        self.filter_id
    }

    pub fn metadata(&self) -> &FilterPresetMetadata {
        &self.metadata
    }

    pub fn metadata_mut(&mut self) -> &mut FilterPresetMetadata {
        &mut self.metadata
    }

    pub fn effect(&self) -> &EffectInstance {
        &self.effect
    }

    pub fn effect_mut(&mut self) -> &mut EffectInstance {
        &mut self.effect
    }

    pub fn parameters(&self) -> &IndexMap<EffectInputSlotId, FilterParameter> {
        &self.parameters
    }

    pub fn parameters_mut(&mut self) -> &mut IndexMap<EffectInputSlotId, FilterParameter> {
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
            self.effect
                .inputs
                .get(id)
                .is_some_and(|slot| !slot.ty.is::<LayerType>())
        });
        for (id, slot) in &self.effect.inputs {
            if slot.ty.is::<LayerType>() {
                continue;
            }
            let parameter = self
                .parameters
                .entry(*id)
                .or_insert_with(|| FilterParameter {
                    name: slot.name.clone(),
                    value: GraphLiteral::new_boxed_default(slot.ty.clone()),
                });
            parameter.name = slot.name.clone();
        }
    }
}
