use std::{any::Any, collections::HashMap, sync::Arc};

use iced_runtime::Task;
use lapiz_assets::asset::UntypedAssetId;
use lapiz_runtime::{
    Runtime,
    global::{Global, Globals},
    plugin::Plugin,
};
use lapiz_utils::wrapper;
use parse_display::Display;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    about::{DebugManualPanicAction, GenerateReportAction, OpenAboutAction},
    edit::{PasteIntoNewLayerAction, RedoAction, UndoAction},
    file::{ExportFileAction, NewFileAction, OpenFileAction, SaveFileAction},
    layer::{
        CreateNewLayerAction, DeleteSelectedLayersAction, GroupSelectedLayersAction,
        MoveLayerDownAction, MoveLayerUpAction, SelectNextLayerAction, SelectPreviousLayerAction,
    },
    manifest::GlobalActionBindings,
    selection::DeleteSelectionAction,
    view::{MirrorViewHorizontallyAction, MirrorViewVerticallyAction},
    window::{
        OpenAssetTagEditorAction, OpenBrushEditorAction, OpenSettingsAction,
        OpenShaderFunctionEditorAction, ToggleFilterPanelAction,
    },
};

pub mod about;
pub mod edit;
pub mod file;
pub mod layer;
pub mod manifest;
pub mod selection;
pub mod view;
pub mod window;

wrapper! {
    /// Unique identifier for a registered [`ActionFunction`].
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Display)]
    pub ActionId : Arc<str>
}

const FILTER_PRESET_ACTION_PREFIX: &str = "filter_preset:";

impl ActionId {
    /// Constructs the canonical [`ActionId`] for triggering a filter preset by asset ID.
    pub fn for_filter_preset(id: UntypedAssetId) -> Self {
        Self::new(format!("{FILTER_PRESET_ACTION_PREFIX}{id}").into())
    }

    /// Parses the underlying filter preset asset ID if this action targets a filter preset.
    pub fn filter_preset_id(&self) -> Option<UntypedAssetId> {
        let raw = self.0.strip_prefix(FILTER_PRESET_ACTION_PREFIX)?;
        raw.parse::<Uuid>().ok().map(UntypedAssetId::new)
    }
}

/// Plugin that initializes the [`ActionFunctionRegistry`] and registers built-in application actions.
///
/// Registers file, edit, layer, selection, window, and diagnostic actions during [`Plugin::build`].
pub struct ActionPlugin;

impl Plugin for ActionPlugin {
    fn build(&self, app: &mut Runtime) {
        app.add_global::<ActionFunctionRegistry>();
        app.add_global_instance(GlobalActionBindings::load());
        app.globals_mut()
            .add_action_function::<DeleteSelectionAction>()
            .add_action_function::<NewFileAction>()
            .add_action_function::<OpenFileAction>()
            .add_action_function::<SaveFileAction>()
            .add_action_function::<ExportFileAction>()
            .add_action_function::<CreateNewLayerAction>()
            .add_action_function::<MoveLayerUpAction>()
            .add_action_function::<MoveLayerDownAction>()
            .add_action_function::<DeleteSelectedLayersAction>()
            .add_action_function::<GroupSelectedLayersAction>()
            .add_action_function::<SelectNextLayerAction>()
            .add_action_function::<SelectPreviousLayerAction>()
            .add_action_function::<PasteIntoNewLayerAction>()
            .add_action_function::<OpenAssetTagEditorAction>()
            .add_action_function::<OpenBrushEditorAction>()
            .add_action_function::<OpenShaderFunctionEditorAction>()
            .add_action_function::<OpenSettingsAction>()
            .add_action_function::<ToggleFilterPanelAction>()
            .add_action_function::<UndoAction>()
            .add_action_function::<RedoAction>()
            .add_action_function::<GenerateReportAction>()
            .add_action_function::<OpenAboutAction>()
            .add_action_function::<DebugManualPanicAction>()
            .add_action_function::<MirrorViewHorizontallyAction>()
            .add_action_function::<MirrorViewVerticallyAction>();
    }
}

/// Extension trait for registering [`ActionFunction`] implementations on [`Globals`].
pub trait ActionAppExt {
    fn add_action_function<A: ActionFunction + Default>(&mut self) -> &mut Self;
}

impl ActionAppExt for Globals {
    fn add_action_function<A: ActionFunction + Default>(&mut self) -> &mut Self {
        self.global_mut::<ActionFunctionRegistry>().register::<A>();
        self
    }
}

/// An executable command that can be invoked by menu items or keyboard shortcuts.
///
/// `ActionFunction` defines the contract for user-triggerable operations across the application,
/// such as creating layers, opening files, or undoing edits. Each action is identified by a unique
/// [`ActionId`] and registered in the global [`ActionFunctionRegistry`].
///
/// # Lifecycle
///
/// 1. **Triggering**: When invoked, [`trigger`](ActionFunction::trigger) executes with mutable
///    access to [`Globals`] and returns an asynchronous [`Task`] producing `Self::Message`.
/// 2. **Message Handling**: If the task yields a message (such as a file dialog selection or
///    clipboard payload), [`handle_message`](ActionFunction::handle_message) is called to complete
///    the operation and optionally schedule follow-up tasks.
///
/// All types implementing `ActionFunction` automatically implement the type-erased
/// [`ErasedActionFunction`] trait.
pub trait ActionFunction: Send + Sync + 'static {
    type Message: Send + Sync + 'static;

    fn id(&self) -> ActionId;
    fn trigger(&self, globals: &mut Globals) -> Task<Self::Message>;
    fn handle_message(
        &self,
        _message: Self::Message,
        _globals: &mut Globals,
    ) -> Task<Self::Message> {
        Task::none()
    }
}

pub trait ErasedActionFunction: Send + Sync + 'static {
    fn id(&self) -> ActionId;
    fn trigger(&self, globals: &mut Globals) -> Task<Box<dyn Any + Send + Sync>>;
    fn handle_message(
        &self,
        _message: Box<dyn Any + Send + Sync>,
        _globals: &mut Globals,
    ) -> Task<Box<dyn Any + Send + Sync>> {
        Task::none()
    }
}

impl<T: ActionFunction> ErasedActionFunction for T {
    fn id(&self) -> ActionId {
        self.id()
    }

    fn trigger(&self, globals: &mut Globals) -> Task<Box<dyn Any + Send + Sync>> {
        self.trigger(globals)
            .map(|message| Box::new(message) as Box<dyn Any + Send + Sync>)
    }

    fn handle_message(
        &self,
        message: Box<dyn Any + Send + Sync>,
        globals: &mut Globals,
    ) -> Task<Box<dyn Any + Send + Sync>> {
        let message = message
            .downcast::<T::Message>()
            .expect("Invalid message type");
        self.handle_message(*message, globals)
            .map(|message| Box::new(message) as Box<dyn Any + Send + Sync>)
    }
}

/// Global registry mapping [`ActionId`]s to type-erased [`ErasedActionFunction`] instances.
///
/// Stored in [`Globals`] and populated during plugin initialization via [`ActionAppExt`].
/// UI menus and shortcut handlers query this registry to look up and execute actions by ID.
#[derive(Default)]
pub struct ActionFunctionRegistry {
    functions: HashMap<ActionId, Arc<dyn ErasedActionFunction>>,
}

impl Global for ActionFunctionRegistry {}

impl ActionFunctionRegistry {
    pub fn register<A: ActionFunction + Default>(&mut self) {
        let action = A::default();
        self.functions.insert(action.id(), Arc::new(action));
    }

    pub fn get(&self, action_id: ActionId) -> Option<Arc<dyn ErasedActionFunction>> {
        self.functions.get(&action_id).cloned()
    }

    pub fn action_ids(&self) -> impl Iterator<Item = &ActionId> {
        self.functions.keys()
    }
}

#[cfg(test)]
mod tests {
    use lapiz_assets::asset::UntypedAssetId;
    use uuid::Uuid;

    use crate::ActionId;

    #[test]
    fn filter_preset_action_id_round_trips() {
        let asset_id = UntypedAssetId::new(Uuid::from_u128(42));
        let action_id = ActionId::for_filter_preset(asset_id);

        assert_eq!(action_id.filter_preset_id(), Some(asset_id));
        assert_eq!(ActionId::new("undo_action".into()).filter_preset_id(), None);
        assert_eq!(
            ActionId::new("filter_preset:not-a-uuid".into()).filter_preset_id(),
            None
        );
    }
}
