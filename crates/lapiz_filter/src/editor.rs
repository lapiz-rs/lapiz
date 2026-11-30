use std::sync::Arc;

use anyhow::Result;
use bevy_math::UVec2;
use iced_core::{Element, Length, Size, Theme, window};
use iced_futures::Subscription;
use iced_runtime::{
    Task,
    window::{close, drag, minimize, open, toggle_maximize},
};
use lapiz_assets::{AssetAppExt as _, asset::AssetHandle, loader::AssetSerializer as _};
use lapiz_canvas::{
    Canvas, CanvasAppExt as _, CanvasId,
    event::{
        CanvasActiveLayerChanged, CanvasCreated, CanvasRemoved, CanvasUpdated, CurrentCanvasChanged,
    },
};
use lapiz_effect::{
    asset::{EffectInputSlotId, EffectOutputSlotId},
    editor::{
        EffectEditor, EffectEditorMessage,
        graph::{GraphEditorGraphMessage, GraphEditorMessage},
        parameters::{ParametersEditor, ParametersEditorMessage},
    },
    instance::{EffectInputSlot, EffectInstance, EffectOutputSlot},
    shader_graph::{GraphElement, builtin::types::handle::LayerType, graph::GraphResources},
};
use lapiz_i18n::t;
use lapiz_image::{
    layer::{LayerId, properties::builtin::LayerTexelTypePropertyExt as _},
    texel::TexelType,
    tile::{DynamicLayerStorage, TileStorageAppExt as _},
};
use lapiz_render::render_context::RenderContextAppExt as _;
use lapiz_runtime::{
    event::Event as _,
    global::Globals,
    windows::{WindowView, WindowViewId},
};
use lapiz_widgets::{
    button, column, component::component, flex::Flex, label, panel, row, scrollable, shader,
    text_input, title_bar,
};
use uuid::Uuid;

use crate::{
    asset::{FilterPreset, FilterPresetMetadata, FilterPresetSerializer},
    instance::{FilterInstance, FilterParameter},
    preview::FilterPreviewProgram,
    render::{FilterRenderer, graph::filter_graph_resources},
};

/// A standalone window view for creating, authoring, and saving [`FilterPreset`] assets.
///
/// `FilterEditor` provides a three-pane authoring environment:
/// - A preset browser sidebar for selecting existing [`FilterPreset`] assets or creating new ones.
/// - A central [`EffectEditor`] for editing the filter's multi-pass shader graphs and pass topology.
/// - A right-hand [`ParametersEditor`] panel for adding, renaming, removing, and configuring default values
///   for external filter parameters, while validating that the underlying effect exposes exactly one
///   [`LayerType`] input and one [`LayerType`] output.
pub struct FilterEditor {
    windows: Arc<[window::Id]>,
    main_window: window::Id,
    filters: Vec<AssetHandle<FilterPreset>>,
    selected_index: Option<usize>,
    selected: Option<SelectedFilter>,
    graph_resources: GraphResources,
    filter_name_buffer: String,
    creating_filter_name: Option<String>,
    dirty: bool,
    validation_error: Option<String>,
    preview_renderer: Option<FilterRenderer>,
    preview_generation: u64,
    preview_target: Option<PreviewTarget>,
    preview_result: Option<Arc<DynamicLayerStorage>>,
    preview_error: Option<String>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct PreviewTarget {
    canvas_id: CanvasId,
    layer_id: LayerId,
    image_size: UVec2,
}

/// Holds the asset handle and live [`FilterInstance`] of the filter preset currently open in [`FilterEditor`].
pub struct SelectedFilter {
    pub handle: AssetHandle<FilterPreset>,
    pub instance: FilterInstance,
}

/// UI messages handled by [`FilterEditor`].
#[derive(Clone)]
pub enum FilterEditorMessage {
    SelectFilter(usize),
    ToggleNewFilter,
    NewFilterNameChanged(String),
    ConfirmNewFilter,
    CancelNewFilter,
    FilterNameChanged(String),
    Save,
    Effect(EffectEditorMessage),
    Parameters(ParametersEditorMessage),
    PreviewFinished(u64, Result<Option<Arc<DynamicLayerStorage>>, String>),
    CanvasContextChanged,
    CanvasUpdated(CanvasId),

    Close,
    Maximize,
    Minimize,
    Drag,
}

impl WindowView for FilterEditor {
    type Message = FilterEditorMessage;

    type BootParams = ();

    fn id() -> WindowViewId {
        WindowViewId::new("filter_editor")
    }

    fn boot(
        _params: Option<Self::BootParams>,
        globals: &mut Globals,
    ) -> Result<(Self, Task<Self::Message>)> {
        let filters = globals
            .assets()
            .all_handles_of::<FilterPreset>()
            .expect("Failed to list filter presets");
        let (main_window, open) = open(window::Settings {
            decorations: false,
            size: Size {
                width: 1280.0,
                height: 800.0,
            },
            #[cfg(target_os = "windows")]
            platform_specific: window::settings::PlatformSpecific {
                corner_preference: window::settings::platform::CornerPreference::DoNotRound,
                ..Default::default()
            },
            ..Default::default()
        });
        Ok((
            Self {
                windows: [main_window].into(),
                main_window,
                filters,
                selected_index: None,
                selected: None,
                graph_resources: filter_graph_resources(globals.assets().clone()),
                filter_name_buffer: String::new(),
                creating_filter_name: None,
                dirty: false,
                validation_error: None,
                preview_renderer: None,
                preview_generation: 0,
                preview_target: None,
                preview_result: None,
                preview_error: None,
            },
            open.discard(),
        ))
    }

    fn view<'a>(
        &'a self,
        _: window::Id,
        globals: &'a Globals,
    ) -> impl Into<Element<'a, Self::Message, Theme, lapiz_runtime::Renderer>> {
        let titlebar = title_bar(label(t!("filter_editor_title")).window_title())
            .on_close(FilterEditorMessage::Close)
            .on_maximize(FilterEditorMessage::Maximize)
            .on_minimize(FilterEditorMessage::Minimize)
            .on_drag(FilterEditorMessage::Drag);

        let filter_list = self
            .filters
            .iter()
            .enumerate()
            .map(|(index, handle)| {
                let name = handle
                    .get()
                    .map(|preset| preset.metadata.name.clone())
                    .unwrap_or_else(|_| "<loading>".to_string());
                button(label(name))
                    .width(Length::Fill)
                    .activated(self.selected_index == Some(index))
                    .on_press(FilterEditorMessage::SelectFilter(index))
                    .into()
            })
            .collect::<Vec<_>>();

        // Region 1: pick or create a filter.
        let mut sidebar_content = column![
            label(t!("filters")).strong(),
            scrollable(Flex::column(filter_list).gap(2.0))
                .width(Length::Fill)
                .height(Length::Fill),
            button(label(t!("new_filter")))
                .width(Length::Fill)
                .activated(self.creating_filter_name.is_some())
                .on_press(FilterEditorMessage::ToggleNewFilter),
        ]
        .gap(6.0)
        .width(Length::Fill)
        .height(Length::Fill);

        if let Some(name) = self.creating_filter_name.as_deref() {
            let can_confirm = sanitize_asset_file_stem(name).is_some();
            let create_box = panel(
                column![
                    text_input(&t!("name"), name)
                        .compact()
                        .width(Length::Fill)
                        .on_input(FilterEditorMessage::NewFilterNameChanged)
                        .on_submit_maybe(
                            can_confirm.then_some(FilterEditorMessage::ConfirmNewFilter),
                        ),
                    row![
                        button(label(t!("create")))
                            .primary()
                            .width(Length::Fill)
                            .on_press_maybe(
                                can_confirm.then_some(FilterEditorMessage::ConfirmNewFilter),
                            ),
                        button(label(t!("cancel")))
                            .width(Length::Fill)
                            .on_press(FilterEditorMessage::CancelNewFilter),
                    ]
                    .gap(4.0),
                ]
                .gap(4.0),
            )
            .padding(6)
            .width(Length::Fill);
            sidebar_content = sidebar_content.push(create_box);
        }

        let sidebar = panel(sidebar_content)
            .padding(8)
            .width(220)
            .height(Length::Fill);

        let empty = || -> EditorElement<'_> { label("").into() };
        let (naming, effect_editor, right_sidebar) = match self.selected.as_ref() {
            Some(selected) => self.view_selected(selected, globals),
            None => (
                label(t!("select_a_filter_to_adjust")).muted().into(),
                empty(),
                empty(),
            ),
        };

        // Region 2: naming on top, effect editor filling the rest.
        let center = column![naming, effect_editor]
            .gap(6.0)
            .width(Length::Fill)
            .height(Length::Fill);

        panel(
            column![
                titlebar,
                row![sidebar, center, right_sidebar]
                    .gap(8.0)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
    }

    fn update(
        &mut self,
        message: Self::Message,
        globals: &mut Globals,
    ) -> impl Into<Task<Self::Message>> {
        match message {
            FilterEditorMessage::SelectFilter(index) => self.select_filter(index, globals),
            FilterEditorMessage::ToggleNewFilter => {
                if self.creating_filter_name.is_some() {
                    self.creating_filter_name = None;
                } else {
                    self.creating_filter_name = Some(String::new());
                }
                Task::none()
            }
            FilterEditorMessage::NewFilterNameChanged(name) => {
                if let Some(buffer) = self.creating_filter_name.as_mut() {
                    *buffer = name;
                }
                Task::none()
            }
            FilterEditorMessage::ConfirmNewFilter => {
                let Some(name) = self.creating_filter_name.clone() else {
                    return Task::none();
                };
                self.new_filter(name, globals)
            }
            FilterEditorMessage::CancelNewFilter => {
                self.creating_filter_name = None;
                Task::none()
            }
            FilterEditorMessage::FilterNameChanged(name) => {
                self.filter_name_buffer = name.clone();
                if let Some(selected) = self.selected.as_mut() {
                    selected.instance.metadata_mut().name = name;
                    self.dirty = true;
                }
                Task::none()
            }
            FilterEditorMessage::Save => self.save(globals),
            FilterEditorMessage::Effect(message) => {
                let affects_preview = !matches!(
                    message,
                    EffectEditorMessage::PassRenamed(..)
                        | EffectEditorMessage::Graph(
                            _,
                            GraphEditorMessage {
                                message: GraphEditorGraphMessage::NodeMoveRequest(..)
                                    | GraphEditorGraphMessage::Format(..),
                                ..
                            },
                        )
                );
                if let Some(selected) = self.selected.as_mut() {
                    selected
                        .instance
                        .effect_mut()
                        .update(message, &self.graph_resources);
                    self.dirty = true;
                    self.revalidate();
                    if affects_preview {
                        return self.refresh_preview(globals, true);
                    }
                }
                Task::none()
            }
            FilterEditorMessage::Parameters(message) => {
                let affects_preview = !matches!(message, ParametersEditorMessage::Rename { .. });
                let needs_recompile = matches!(
                    message,
                    ParametersEditorMessage::Add { .. } | ParametersEditorMessage::Remove { .. }
                );
                if let Some(selected) = self.selected.as_mut() {
                    apply_parameter_message(&mut selected.instance, message);
                    self.dirty = true;
                    self.revalidate();
                    if affects_preview {
                        return self.refresh_preview(globals, needs_recompile);
                    }
                }
                Task::none()
            }
            FilterEditorMessage::PreviewFinished(generation, result) => {
                if generation == self.preview_generation {
                    match result {
                        Ok(storage) => {
                            self.preview_result = storage;
                            self.preview_error = None;
                        }
                        Err(error) => {
                            self.preview_result = None;
                            self.preview_error = Some(error);
                        }
                    }
                }
                Task::none()
            }
            FilterEditorMessage::CanvasContextChanged => self.refresh_preview(globals, false),
            FilterEditorMessage::CanvasUpdated(canvas_id) => {
                if globals.current_canvas_id() == Some(canvas_id) {
                    self.refresh_preview(globals, false)
                } else {
                    Task::none()
                }
            }
            FilterEditorMessage::Close => close(self.main_window),
            FilterEditorMessage::Maximize => toggle_maximize(self.main_window),
            FilterEditorMessage::Minimize => minimize(self.main_window, true),
            FilterEditorMessage::Drag => drag(self.main_window),
        }
    }

    fn subscription(&self, _globals: &Globals) -> Subscription<Self::Message> {
        Subscription::batch([
            CanvasCreated::listen_to().map(|_| FilterEditorMessage::CanvasContextChanged),
            CurrentCanvasChanged::listen_to().map(|_| FilterEditorMessage::CanvasContextChanged),
            CanvasRemoved::listen_to().map(|_| FilterEditorMessage::CanvasContextChanged),
            CanvasActiveLayerChanged::listen_to()
                .map(|_| FilterEditorMessage::CanvasContextChanged),
            CanvasUpdated::listen_to().map(|event| FilterEditorMessage::CanvasUpdated(event.id)),
        ])
    }

    fn close(self, _: &mut Globals) -> Task<()> {
        close(self.main_window)
    }

    fn windows(&self) -> Arc<[window::Id]> {
        self.windows.clone()
    }

    fn root_window(&self) -> Option<window::Id> {
        Some(self.main_window)
    }
}

type EditorElement<'a> = GraphElement<'a, FilterEditorMessage>;

fn apply_parameter_message(instance: &mut FilterInstance, message: ParametersEditorMessage) {
    match message {
        ParametersEditorMessage::Add { name, value } => {
            instance.parameters_mut().insert(
                EffectInputSlotId::new(Uuid::new_v4()),
                FilterParameter { name, value },
            );
        }
        ParametersEditorMessage::Remove { index } => {
            instance.parameters_mut().shift_remove_index(index);
        }
        ParametersEditorMessage::Rename { index, name } => {
            if let Some((_, parameter)) = instance.parameters_mut().get_index_mut(index) {
                parameter.name = name;
            }
        }
        ParametersEditorMessage::UpdateLiteral { index, message } => {
            if let Some((_, parameter)) = instance.parameters_mut().get_index_mut(index) {
                parameter.value.update(message);
            }
        }
    }

    let parameters = instance
        .parameters()
        .iter()
        .map(|(id, parameter)| (*id, parameter.name.clone(), parameter.value.ty().clone()))
        .collect::<Vec<_>>();
    let effect = instance.effect_mut();
    effect.inputs.retain(|_, slot| slot.ty.is::<LayerType>());
    effect.inputs.extend(
        parameters
            .into_iter()
            .map(|(id, name, ty)| (id, EffectInputSlot { name, id, ty })),
    );
    effect
        .sync_pass_graph_effect_properties()
        .expect("filter parameter inputs always sync");
}

impl FilterEditor {
    fn view_selected<'a>(
        &'a self,
        selected: &'a SelectedFilter,
        globals: &'a Globals,
    ) -> (EditorElement<'a>, EditorElement<'a>, EditorElement<'a>) {
        let status = if self.dirty {
            label("*").muted()
        } else {
            label("")
        };
        let naming_row = row![
            label(t!("name")),
            text_input("", &self.filter_name_buffer)
                .on_input(FilterEditorMessage::FilterNameChanged)
                .width(Length::Fill),
            button(label(t!("save"))).primary().on_press_maybe(
                (self.dirty && self.validation_error.is_none())
                    .then_some(FilterEditorMessage::Save),
            ),
            status,
        ]
        .gap(6.0)
        .height(Length::Shrink);

        let naming = match self.validation_error.as_ref() {
            Some(error) => {
                let error_text = EditorElement::<'a>::from(
                    label(error.clone()).color(iced_core::Color::from_rgb(1.0, 0.3, 0.3)),
                );
                column![naming_row, error_text].gap(2.0).into()
            }
            None => naming_row.into(),
        };

        // Region 2 bottom: the effect editor (passes and their graphs).
        let effect_editor = component(EffectEditor::new(
            selected.instance.effect(),
            FilterEditorMessage::Effect,
        ));

        let resources = &self.graph_resources;
        let parameter_editor = component(ParametersEditor::new(
            selected
                .instance
                .parameters()
                .values()
                .map(|parameter| (parameter.name.as_str(), &parameter.value)),
            &resources.type_registry,
            &resources.assets,
            FilterEditorMessage::Parameters,
        ));
        let parameters =
            panel(column![label(t!("parameters")).strong(), parameter_editor].gap(6.0))
                .padding(8)
                .width(Length::Fill)
                .height(Length::Fill);

        let mut right_sidebar = column![parameters].gap(8.0).width(320).height(Length::Fill);
        if globals.current_canvas().is_some() {
            right_sidebar = right_sidebar.push(self.view_preview());
        }

        (naming, effect_editor, right_sidebar.into())
    }

    fn view_preview<'a>(&'a self) -> EditorElement<'a> {
        let preview = if let Some(error) = self.preview_error.as_ref() {
            EditorElement::from(label(error).muted())
        } else if let Some(target) = self.preview_target {
            let binding = self
                .preview_result
                .as_ref()
                .and_then(|storage| storage.binding());
            shader(FilterPreviewProgram::new(
                binding,
                target.canvas_id,
                target.layer_id,
                target.image_size,
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            label("").into()
        };

        panel(preview)
            .outline()
            .padding(8)
            .width(Length::Fill)
            .height(168)
            .into()
    }

    fn select_filter(&mut self, index: usize, globals: &Globals) -> Task<FilterEditorMessage> {
        let Some(handle) = self.filters.get(index).cloned() else {
            return Task::none();
        };
        let (maybe_instance, errors) = FilterInstance::from_asset(&handle, globals.assets());
        if !errors.is_empty() {
            log::error!("Filter preset deserialized with errors: {errors:?}");
        }
        let Some(instance) = maybe_instance else {
            log::error!("Failed to load filter preset");
            return Task::none();
        };
        self.selected_index = Some(index);
        self.filter_name_buffer = instance.metadata().name.clone();
        self.selected = Some(SelectedFilter { handle, instance });
        self.dirty = false;
        self.validation_error = None;
        self.revalidate();
        self.refresh_preview(globals, true)
    }

    fn clear_preview(&mut self) {
        self.preview_target = None;
        self.preview_result = None;
        self.preview_error = None;
    }

    fn refresh_preview(&mut self, globals: &Globals, recompile: bool) -> Task<FilterEditorMessage> {
        if recompile {
            self.preview_renderer = None;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);

        let Some(selected) = self.selected.as_ref() else {
            self.preview_renderer = None;
            self.clear_preview();
            return Task::none();
        };
        let Some(canvas) = globals.current_canvas() else {
            self.clear_preview();
            return Task::none();
        };

        if let Some(error) = self.validation_error.as_ref() {
            self.preview_result = None;
            self.preview_error = Some(error.clone());
            return Task::none();
        }

        let target = match resolve_preview_target(canvas) {
            Ok(target) => target,
            Err(error) => {
                self.preview_target = None;
                self.preview_result = None;
                self.preview_error = Some(error);
                return Task::none();
            }
        };

        if self.preview_target != Some(target) {
            self.preview_result = None;
            self.preview_target = Some(target);
        }

        if self.preview_renderer.is_none() {
            match FilterRenderer::new(globals, &selected.instance) {
                Ok(renderer) => self.preview_renderer = Some(renderer),
                Err(error) => {
                    self.preview_result = None;
                    self.preview_error = Some(format!("{error:#}"));
                    return Task::none();
                }
            }
        }

        self.preview_error = None;
        let renderer = self
            .preview_renderer
            .as_ref()
            .expect("preview renderer initialized above");
        let generation = self.preview_generation;
        let layer_id = target.layer_id;
        let device = globals.render_device().clone();
        let queue = globals.render_queue().clone();
        let tile_storage = globals.tile_storage().clone();

        renderer
            .run(
                vec![layer_id],
                selected.instance.parameters().clone(),
                &tile_storage,
                &device,
                &queue,
            )
            .map(move |result| {
                let mapped = result
                    .map(|mut results| results.remove(&layer_id).map(Arc::new))
                    .map_err(|error| format!("{error:#}"));
                FilterEditorMessage::PreviewFinished(generation, mapped)
            })
    }

    fn new_filter(&mut self, name: String, globals: &mut Globals) -> Task<FilterEditorMessage> {
        let display_name = name.trim();
        let Some(file_stem) = sanitize_asset_file_stem(display_name) else {
            return Task::none();
        };

        let layer_ty = Arc::new(LayerType {
            texel_type: TexelType::RGBA8,
        });
        let target = EffectInputSlotId::new(Uuid::new_v4());
        let output = EffectOutputSlotId::new(Uuid::new_v4());
        let effect = EffectInstance {
            name: "Filter".into(),
            passes: Default::default(),
            inputs: indexmap::IndexMap::from([(
                target,
                EffectInputSlot {
                    name: "Target".into(),
                    id: target,
                    ty: layer_ty.clone(),
                },
            )]),
            outputs: indexmap::IndexMap::from([(
                output,
                EffectOutputSlot {
                    name: "Layer".into(),
                    id: output,
                    ty: layer_ty,
                },
            )]),
        };
        let preset = FilterPreset {
            metadata: FilterPresetMetadata {
                name: display_name.to_string(),
            },
            effect: effect
                .as_asset()
                .expect("freshly built effects always serialize"),
            parameters: Default::default(),
        };
        let Some(bundle) = globals
            .assets()
            .bundles()
            .find(|bundle| !bundle.is_readonly())
            .map(|bundle| bundle.metadata().bundle_id)
        else {
            log::error!("No writable asset bundle available for a new filter preset");
            return Task::none();
        };
        let path = format!("{file_stem}.{}", FilterPresetSerializer::file_extension());
        let id = match globals.assets().add_asset(bundle, path, Arc::new(preset)) {
            Ok(id) => id,
            Err(err) => {
                log::error!("Failed to add new filter preset asset: {err}");
                return Task::none();
            }
        };
        let Some(handle) = globals.assets().handle(id).ok() else {
            log::error!("Failed to obtain handle for new filter preset");
            return Task::none();
        };
        self.creating_filter_name = None;
        let index = self.filters.len();
        self.filters.push(handle);
        let task = self.select_filter(index, globals);
        self.dirty = true;
        task
    }

    fn save(&mut self, globals: &mut Globals) -> Task<FilterEditorMessage> {
        let Some(selected) = self.selected.as_mut() else {
            return Task::none();
        };
        if self.validation_error.is_some() {
            return Task::none();
        }
        let preset = match selected.instance.as_asset(globals.assets()) {
            Ok(preset) => preset,
            Err(err) => {
                self.validation_error = Some(format!("Failed to serialize filter: {err}"));
                return Task::none();
            }
        };
        if let Err(err) = selected.handle.update(preset) {
            self.validation_error = Some(format!("Failed to update filter preset: {err}"));
            return Task::none();
        }
        if let Err(err) = selected.handle.write() {
            self.validation_error = Some(format!("Failed to write filter preset: {err}"));
            return Task::none();
        }
        self.dirty = false;
        self.validation_error = None;
        Task::none()
    }

    fn revalidate(&mut self) {
        let Some(selected) = self.selected.as_ref() else {
            self.validation_error = None;
            return;
        };
        let effect = selected.instance.effect();
        let layer_inputs = effect
            .inputs
            .values()
            .filter(|slot| slot.ty.is::<LayerType>())
            .count();
        let layer_outputs = effect
            .outputs
            .values()
            .filter(|slot| slot.ty.is::<LayerType>())
            .count();
        self.validation_error = match (layer_inputs, layer_outputs) {
            (1, 1) => None,
            (inputs, outputs) => Some(format!(
                "A filter needs exactly one layer input and one layer output (currently {inputs} input(s), {outputs} output(s))."
            )),
        };
    }
}

fn resolve_preview_target(canvas: &Canvas) -> Result<PreviewTarget, String> {
    let layer_stack = canvas.image.layer_stack();
    let is_rgba8_pixel_layer = |layer_id: &LayerId| {
        layer_stack
            .get_layer(layer_id)
            .and_then(|node| node.properties().get_texel_type())
            == Some(TexelType::RGBA8)
    };

    let active_id = canvas.active_layer_id();
    let layer_id = if is_rgba8_pixel_layer(&active_id) {
        Some(active_id)
    } else {
        canvas
            .selected_layer_ids()
            .iter()
            .copied()
            .find(is_rgba8_pixel_layer)
    };

    layer_id
        .map(|layer_id| PreviewTarget {
            canvas_id: canvas.id(),
            layer_id,
            image_size: canvas.image.size(),
        })
        .ok_or_else(|| "Selected layer is not an RGBA8 pixel layer.".to_string())
}

fn sanitize_asset_file_stem(name: &str) -> Option<String> {
    let stem = name
        .trim()
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect::<String>();
    let stem = stem.trim_matches(|ch: char| ch == '.' || ch.is_whitespace());
    (!stem.is_empty()).then(|| stem.to_string())
}
