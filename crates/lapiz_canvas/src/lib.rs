#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::{collections::HashMap, sync::Arc};

use indexmap::IndexSet;
use lapiz_file_dialog::LocalFile;
use lapiz_image::{
    Image,
    layer::{LayerId, LayerStackNode},
};
use lapiz_lazuli::LazuliArchive;
use lapiz_runtime::{
    Runtime,
    event::Event as _,
    global::{Global, Globals},
    plugin::Plugin,
};
use lapiz_undo::{QueuedUndoCommand, UndoCommand, UndoStack, UndoStacks};
use lapiz_utils::wrapper;
use parse_display::Display;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    control::CanvasTransform,
    event::{CanvasActiveLayerChanged, CanvasCreated},
    tool::{ToolProxies, ToolProxy, ToolsAppExt as _},
    tools::{PanTool, RotateTool, ZoomTool},
};

pub mod command;
pub mod control;
pub mod event;
pub mod recent;
pub mod render;
pub mod resource;
pub mod tool;
pub mod tools;
pub mod widget;

wrapper! {
    /// Unique identifier for an open [`CCanvas`] document instance.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Display)]
    #[display("{0}")]
    pub CanvasId : Uuid
}

/// An open canvas document combining image layer data, persistence state, viewport transform, and layer selection.
///
/// `CCanvas` is the central runtime representation of a document being edited. It owns the
/// [`CImage`] layer hierarchy and pixel metadata, its backing [`LazuliArchive`] project database,
/// an optional [`LocalFile`] handle when associated with a file on disk, and the interactive
/// [`CanvasTransform`] mapping between image pixel coordinates and widget/window coordinates.
///
/// # Layer Selection Invariants
///
/// - A canvas always maintains an `active_layer` (which is never the root layer) and a non-empty
///   ordered set of `selected_layers` ([`IndexSet<LayerId>`]).
/// - Changing the active layer via [`set_active_layer`](Self::set_active_layer) automatically
///   ensures the active layer is included in `selected_layers` and broadcasts a
///   [`CanvasActiveLayerChanged`] event.
pub struct Canvas {
    id: CanvasId,
    pub image: Image,
    pub archive: LazuliArchive,
    local_file: Option<Arc<LocalFile>>,
    pub transform: CanvasTransform,
    active_layer: LayerId,
    selected_layers: IndexSet<LayerId>,
}

impl Canvas {
    pub fn new(local_file: Option<LocalFile>, image: Image, archive: LazuliArchive) -> Self {
        let background_layer = *image
            .layer_stack()
            .root_node()
            .children()
            .first()
            .expect("Root layer should have at least one child");

        Self {
            id: CanvasId::new(Uuid::new_v4()),
            local_file: local_file.map(Arc::new),
            image,
            archive,
            transform: CanvasTransform::default(),
            active_layer: background_layer,
            selected_layers: IndexSet::from([background_layer]),
        }
    }

    pub fn id(&self) -> CanvasId {
        self.id
    }

    #[cfg(not(target_os = "android"))]
    pub fn file_path(&self) -> Option<&Path> {
        self.local_file.as_ref().map(|file| file.path())
    }

    pub fn file_name(&self) -> Option<&str> {
        self.local_file.as_ref().and_then(|file| file.file_name())
    }

    pub fn local_file(&self) -> Option<&Arc<LocalFile>> {
        self.local_file.as_ref()
    }

    pub fn set_local_file(&mut self, local_file: Arc<LocalFile>) {
        self.local_file = Some(local_file);
    }

    pub fn set_active_layer(&mut self, layer_id: LayerId) {
        if layer_id == self.active_layer || layer_id == *self.image.layer_stack().root_id() {
            return;
        }
        let old = self.active_layer;
        self.active_layer = layer_id;
        self.selected_layers.insert(layer_id);
        CanvasActiveLayerChanged::broadcast(CanvasActiveLayerChanged {
            from: old,
            to: layer_id,
        });
    }

    pub fn set_active_layer_and_clear_select(&mut self, layer_id: LayerId) {
        self.selected_layers.clear();
        self.set_active_layer(layer_id);
    }

    pub fn select_layer(&mut self, layer_id: LayerId) {
        self.selected_layers.insert(layer_id);
    }

    pub fn deselect_layer(&mut self, layer_id: LayerId) {
        if self.selected_layers.contains(&layer_id) && self.selected_layers.len() == 1 {
            return;
        }

        self.selected_layers.shift_remove(&layer_id);
        if self.active_layer == layer_id {
            self.set_active_layer(
                self.selected_layers
                    .first()
                    .copied()
                    .expect("A selected layer should remain"),
            );
        }
    }

    pub fn toggle_layer_selection_and_active(&mut self, layer_id: LayerId) {
        if self.selected_layers.contains(&layer_id) {
            self.deselect_layer(layer_id);
        } else {
            self.set_active_layer(layer_id);
        }
    }

    pub fn toggle_layer_selection(&mut self, layer_id: LayerId) {
        if self.selected_layers.contains(&layer_id) {
            self.deselect_layer(layer_id);
        } else {
            self.select_layer(layer_id);
        }
    }

    pub fn selected_layer_ids(&self) -> &IndexSet<LayerId> {
        &self.selected_layers
    }

    pub fn active_layer_id(&self) -> LayerId {
        self.active_layer
    }

    pub fn active_layer_node(&self) -> &LayerStackNode {
        self.image
            .layer_stack()
            .get_layer(&self.active_layer)
            .expect("Active layer should always exist")
    }

    pub fn active_layer_node_mut(&mut self) -> &mut LayerStackNode {
        self.image
            .layer_stack_mut()
            .get_layer_mut(&self.active_layer)
            .expect("Active layer should always exist")
    }

    pub fn parent_id_of_active_layer(&self) -> LayerId {
        let layer = self
            .image
            .layer_stack()
            .get_layer(&self.active_layer)
            .expect("Active layer should always exist");
        *layer
            .parent()
            .expect("Active layer should always have a parent")
    }
}

/// Plugin that registers [`CanvasManager`] and the built-in viewport navigation tools ([`PanTool`], [`RotateTool`], [`ZoomTool`]).
pub struct CanvasPlugin;

impl Plugin for CanvasPlugin {
    fn build(&self, app: &mut Runtime) {
        app.add_global::<CanvasManager>();
        app.globals_mut()
            .add_tool_function::<PanTool>()
            .add_tool_function::<RotateTool>()
            .add_tool_function::<ZoomTool>();
    }
}

/// Global resource managing all open [`CCanvas`] documents and tracking the currently active canvas.
///
/// `CanvasManager` stores open canvases indexed by [`CanvasId`] and maintains the [`current_id`](Self::current_id)
/// focus pointer. Adding a canvas automatically makes it current and broadcasts [`CanvasCreated`].
/// Most callers interact with `CanvasManager` through the [`CanvasAppExt`] extension trait on [`Globals`].
#[derive(Default)]
pub struct CanvasManager {
    canvases: HashMap<CanvasId, Canvas>,
    current_canvas: Option<CanvasId>,
}

impl Global for CanvasManager {}

impl CanvasManager {
    pub fn add_canvas(&mut self, canvas: Canvas) -> CanvasId {
        let id = canvas.id;
        self.current_canvas = Some(id);
        self.canvases.insert(id, canvas);
        CanvasCreated::broadcast(CanvasCreated { id });
        id
    }

    pub fn remove_canvas(&mut self, id: &CanvasId) -> Option<Canvas> {
        let removed = self.canvases.remove(id)?;
        if self.current_canvas.as_ref() == Some(id) {
            self.current_canvas = self.canvases.keys().next().copied();
        }
        Some(removed)
    }

    pub fn get(&self, id: &CanvasId) -> Option<&Canvas> {
        self.canvases.get(id)
    }

    pub fn get_mut(&mut self, id: &CanvasId) -> Option<&mut Canvas> {
        self.canvases.get_mut(id)
    }

    pub fn current(&self) -> Option<&Canvas> {
        self.get(&self.current_canvas?)
    }

    pub fn current_mut(&mut self) -> Option<&mut Canvas> {
        self.get_mut(&self.current_canvas?)
    }

    pub fn current_id(&self) -> Option<CanvasId> {
        self.current_canvas
    }

    pub fn set_current(&mut self, id: CanvasId) {
        assert!(self.canvases.contains_key(&id), "Canvas should exist");
        self.current_canvas = Some(id);
    }
}

/// Extension trait on [`Globals`] providing convenient access and mutation helpers for [`CanvasManager`].
pub trait CanvasAppExt {
    fn add_canvas(&mut self, canvas: Canvas) -> CanvasId;
    fn remove_canvas(&mut self, id: &CanvasId) -> Option<Canvas>;
    fn current_canvas_id(&self) -> Option<CanvasId>;
    fn current_canvas(&self) -> Option<&Canvas>;
    fn current_canvas_mut(&mut self) -> Option<&mut Canvas>;
    fn canvas(&self, id: &CanvasId) -> Option<&Canvas>;
    fn canvas_mut(&mut self, id: &CanvasId) -> Option<&mut Canvas>;
    fn update_current_canvas<R>(
        &mut self,
        update: impl FnOnce(&mut Canvas, &mut Globals) -> R,
    ) -> Option<R>;
    fn update_canvas<R>(
        &mut self,
        id: &CanvasId,
        update: impl FnOnce(&mut Canvas, &mut Globals) -> R,
    ) -> Option<R>;
    fn set_current_canvas(&mut self, id: CanvasId);
}

impl CanvasAppExt for Globals {
    fn add_canvas(&mut self, canvas: Canvas) -> CanvasId {
        self.global_mut::<CanvasManager>().add_canvas(canvas)
    }

    fn remove_canvas(&mut self, id: &CanvasId) -> Option<Canvas> {
        self.global_mut::<CanvasManager>().remove_canvas(id)
    }

    fn current_canvas_id(&self) -> Option<CanvasId> {
        self.global::<CanvasManager>().current_id()
    }

    fn current_canvas(&self) -> Option<&Canvas> {
        self.global::<CanvasManager>().current()
    }

    fn current_canvas_mut(&mut self) -> Option<&mut Canvas> {
        self.global_mut::<CanvasManager>().current_mut()
    }

    fn canvas(&self, id: &CanvasId) -> Option<&Canvas> {
        self.global::<CanvasManager>().get(id)
    }

    fn canvas_mut(&mut self, id: &CanvasId) -> Option<&mut Canvas> {
        self.global_mut::<CanvasManager>().get_mut(id)
    }

    fn update_current_canvas<R>(
        &mut self,
        update: impl FnOnce(&mut Canvas, &mut Globals) -> R,
    ) -> Option<R> {
        let id = self.current_canvas_id()?;
        self.update_canvas(&id, update)
    }

    fn update_canvas<R>(
        &mut self,
        id: &CanvasId,
        update: impl FnOnce(&mut Canvas, &mut Globals) -> R,
    ) -> Option<R> {
        self.update_global::<CanvasManager, _>(|manager, globals| {
            let canvas = manager.get_mut(id)?;
            Some(update(canvas, globals))
        })
    }

    fn set_current_canvas(&mut self, id: CanvasId) {
        self.global_mut::<CanvasManager>().set_current(id);
    }
}

/// Extension trait on [`Globals`] for accessing and pushing commands to per-canvas [`UndoStack`]s.
pub trait CanvasUndoStackAppExt {
    fn current_canvas_undo_stack(&self) -> Option<&UndoStack>;
    fn current_canvas_undo_stack_mut(&mut self) -> Option<&mut UndoStack>;
    fn undo_stack(&self, id: &CanvasId) -> Option<&UndoStack>;
    fn undo_stack_mut(&mut self, id: &CanvasId) -> Option<&mut UndoStack>;
    fn push_undo_command_to_current<C: UndoCommand>(&mut self, command: C) -> anyhow::Result<()>;
    fn push_undo_command<C: UndoCommand>(
        &mut self,
        id: &CanvasId,
        command: C,
    ) -> anyhow::Result<()>;
    fn push_undo_command_boxed_to_current(
        &mut self,
        command: Box<dyn UndoCommand>,
    ) -> anyhow::Result<()>;
    fn push_undo_command_boxed(
        &mut self,
        id: &CanvasId,
        command: Box<dyn UndoCommand>,
    ) -> anyhow::Result<()>;
    fn queue_undo_command_to_current(&mut self) -> anyhow::Result<QueuedUndoCommand>;
    fn queue_undo_command(&mut self, id: &CanvasId) -> anyhow::Result<QueuedUndoCommand>;
}

impl CanvasUndoStackAppExt for Globals {
    fn current_canvas_undo_stack(&self) -> Option<&UndoStack> {
        self.undo_stack(&self.current_canvas_id()?)
    }

    fn current_canvas_undo_stack_mut(&mut self) -> Option<&mut UndoStack> {
        self.undo_stack_mut(&self.current_canvas_id()?)
    }

    fn undo_stack(&self, id: &CanvasId) -> Option<&UndoStack> {
        self.global::<UndoStacks>().get(&**id)
    }

    fn undo_stack_mut(&mut self, id: &CanvasId) -> Option<&mut UndoStack> {
        self.global_mut::<UndoStacks>().get_mut(&**id)
    }

    fn push_undo_command_to_current<C: UndoCommand>(&mut self, command: C) -> anyhow::Result<()> {
        self.push_undo_command_boxed_to_current(Box::new(command))
    }

    fn push_undo_command<C: UndoCommand>(
        &mut self,
        id: &CanvasId,
        command: C,
    ) -> anyhow::Result<()> {
        self.push_undo_command_boxed(id, Box::new(command))
    }

    fn push_undo_command_boxed_to_current(
        &mut self,
        command: Box<dyn UndoCommand>,
    ) -> anyhow::Result<()> {
        let id = self
            .current_canvas_id()
            .ok_or_else(|| anyhow::anyhow!("No current canvas"))?;
        self.push_undo_command_boxed(&id, command)
    }

    fn push_undo_command_boxed(
        &mut self,
        id: &CanvasId,
        command: Box<dyn UndoCommand>,
    ) -> anyhow::Result<()> {
        self.update_global::<UndoStacks, _>(|stacks, globals| {
            stacks
                .get_mut(&**id)
                .ok_or_else(|| anyhow::anyhow!("Undo stack for canvas {} not found", id))?
                .push_boxed(command, globals)
        })
    }

    fn queue_undo_command_to_current(&mut self) -> anyhow::Result<QueuedUndoCommand> {
        let id = self
            .current_canvas_id()
            .ok_or_else(|| anyhow::anyhow!("No current canvas"))?;
        self.queue_undo_command(&id)
    }

    fn queue_undo_command(&mut self, id: &CanvasId) -> anyhow::Result<QueuedUndoCommand> {
        self.global_mut::<UndoStacks>()
            .get_mut(&**id)
            .ok_or_else(|| anyhow::anyhow!("Undo stack for canvas {} not found", id))
            .map(UndoStack::queue)
    }
}

/// Extension trait on [`Globals`] for accessing and updating per-canvas [`ToolProxy`] instances.
pub trait CanvasToolProxyAppExt {
    fn current_tool_proxy(&self) -> Option<&ToolProxy>;
    fn tool_proxy(&self, canvas_id: &CanvasId) -> Option<&ToolProxy>;
    fn current_tool_proxy_mut(&mut self) -> Option<&mut ToolProxy>;
    fn tool_proxy_mut(&mut self, canvas_id: &CanvasId) -> Option<&mut ToolProxy>;
    fn update_current_tool_proxy<R>(
        &mut self,
        f: impl FnOnce(&mut ToolProxy, &mut Globals) -> R,
    ) -> Option<R>;
    fn update_tool_proxy<R>(
        &mut self,
        canvas_id: &CanvasId,
        f: impl FnOnce(&mut ToolProxy, &mut Globals) -> R,
    ) -> Option<R>;
}

impl CanvasToolProxyAppExt for Globals {
    fn current_tool_proxy(&self) -> Option<&ToolProxy> {
        self.tool_proxy(&self.current_canvas_id()?)
    }

    fn tool_proxy(&self, canvas_id: &CanvasId) -> Option<&ToolProxy> {
        self.global::<ToolProxies>().get(canvas_id)
    }

    fn current_tool_proxy_mut(&mut self) -> Option<&mut ToolProxy> {
        self.tool_proxy_mut(&self.current_canvas_id()?)
    }

    fn tool_proxy_mut(&mut self, canvas_id: &CanvasId) -> Option<&mut ToolProxy> {
        self.global_mut::<ToolProxies>().get_mut(canvas_id)
    }

    fn update_current_tool_proxy<R>(
        &mut self,
        f: impl FnOnce(&mut ToolProxy, &mut Globals) -> R,
    ) -> Option<R> {
        self.update_tool_proxy(&self.current_canvas_id()?, f)
    }

    fn update_tool_proxy<R>(
        &mut self,
        canvas_id: &CanvasId,
        f: impl FnOnce(&mut ToolProxy, &mut Globals) -> R,
    ) -> Option<R> {
        self.update_global::<ToolProxies, Option<R>>(|proxies, globals| {
            Some(f(proxies.get_mut(canvas_id)?, globals))
        })
    }
}
