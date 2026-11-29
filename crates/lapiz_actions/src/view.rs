use iced_runtime::Task;
use lapiz_canvas::CanvasAppExt as _;
use lapiz_runtime::global::Globals;

use crate::{ActionFunction, ActionId};

#[derive(Default)]
pub struct MirrorViewHorizontallyAction;

impl ActionFunction for MirrorViewHorizontallyAction {
    type Message = ();

    fn id(&self) -> ActionId {
        ActionId::new("mirror_view_horizontally_action".into())
    }

    fn trigger(&self, globals: &mut Globals) -> Task<Self::Message> {
        let Some(canvas) = globals.current_canvas_mut() else {
            return Task::none();
        };

        canvas
            .transform
            .mirror_x_around(canvas.transform.cursor_ws.x);

        Task::none()
    }
}

#[derive(Default)]
pub struct MirrorViewVerticallyAction;

impl ActionFunction for MirrorViewVerticallyAction {
    type Message = ();

    fn id(&self) -> ActionId {
        ActionId::new("mirror_view_vertically_action".into())
    }

    fn trigger(&self, globals: &mut Globals) -> Task<Self::Message> {
        let Some(canvas) = globals.current_canvas_mut() else {
            return Task::none();
        };

        canvas
            .transform
            .mirror_y_around(canvas.transform.cursor_ws.y);

        Task::none()
    }
}
