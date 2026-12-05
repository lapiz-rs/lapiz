use std::sync::LazyLock;

use iced_core::{Element, Length, widget::Void, window};
use iced_runtime::Task;
use lapiz_canvas::{CanvasAppExt as _, CanvasId, CanvasUndoStackAppExt as _};
use lapiz_dock::dock::{Dock, DockId};
use lapiz_runtime::{Renderer, Theme, global::Globals};
use lapiz_undo::UndoStacks;
use lapiz_utils::log_err::LogErr as _;
use lapiz_widgets::{button, flex::Flex, label};

#[derive(Default)]
pub struct HistoryDock {}

pub enum HistoryDockMessage {
    SetCursor(usize, CanvasId),
}

pub static HISTORY_DOCK_ID: LazyLock<DockId> = LazyLock::new(|| DockId::new("history_dock".into()));

impl Dock for HistoryDock {
    type Message = HistoryDockMessage;

    fn id(&self) -> DockId {
        HISTORY_DOCK_ID.clone()
    }

    fn view<'a>(
        &'a self,
        _window_id: window::Id,
        globals: &'a Globals,
    ) -> Element<'a, Self::Message, Theme, Renderer> {
        let Some(canvas_id) = globals.current_canvas_id() else {
            return Void.into();
        };
        let Some(undo_stack) = globals.undo_stack(&canvas_id) else {
            return Void.into();
        };

        Flex::column(undo_stack.history().enumerate().map(|(index, data)| {
            let mut btn = button(label(data.command.label()))
                .width(Length::Fill)
                .on_press(HistoryDockMessage::SetCursor(index + 1, canvas_id))
                .transparent();
            if undo_stack.cursor() != 0 && index == undo_stack.cursor() - 1 {
                btn = btn.primary()
            }
            btn.into()
        }))
        .into()
    }

    fn update(&mut self, message: Self::Message, globals: &mut Globals) -> Task<Self::Message> {
        match message {
            HistoryDockMessage::SetCursor(index, canvas_id) => globals
                .update_global::<UndoStacks, _>(|undo_stacks, globals| {
                    let Some(undo_stack) = undo_stacks.get_mut(&canvas_id) else {
                        return Task::none();
                    };

                    undo_stack.set_cursor(index, globals).log_err();
                    Task::none()
                }),
        }
    }
}
