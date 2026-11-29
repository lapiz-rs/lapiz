use glam::Vec2;
use iced_runtime::Task;
use lapiz_input::{key::KeyboardState, mouse::PressedMouseState};
use lapiz_math::number::AngleDifference as _;
use lapiz_runtime::global::Globals;
use lapiz_widgets::icon;

use crate::{
    CanvasAppExt as _, CanvasId,
    control::CanvasTransform,
    tool::{ToolFunction, ToolId},
};

/// Interactive viewport tool that translates the [`CanvasTransform`] as the pointer drags.
#[derive(Default)]
pub struct PanTool {
    start_pos: Vec2,
    original_transform: CanvasTransform,
}

impl ToolFunction for PanTool {
    type Message = ();

    fn id() -> ToolId {
        ToolId::new("pan_tool".into())
    }

    fn icon() -> icon::Icon<'static> {
        icon::hand()
    }

    fn begin(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas(&canvas_id) else {
            return Task::none();
        };

        self.start_pos = Vec2::new(mouse.position.x, mouse.position.y);
        self.original_transform = canvas.transform.clone();
        Task::none()
    }

    fn update(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas_mut(&canvas_id) else {
            return Task::none();
        };

        let delta = Vec2::new(mouse.position.x, mouse.position.y) - self.start_pos;
        canvas.transform = self.original_transform.clone().translated(delta);

        Task::none()
    }
}

/// Interactive viewport tool that rotates the [`CanvasTransform`] around the widget center.
#[derive(Default)]
pub struct RotateTool {
    center: Vec2,
    initial_angle: f32,
    original_transform: CanvasTransform,
}

impl ToolFunction for RotateTool {
    type Message = ();

    fn id() -> ToolId {
        ToolId::new("rotate_tool".into())
    }

    fn icon() -> icon::Icon<'static> {
        icon::refresh()
    }

    fn begin(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas(&canvas_id) else {
            return Task::none();
        };

        self.center = canvas.transform.widget_bounds.size() * 0.5;
        let offset = self.center - Vec2::new(mouse.position.x, mouse.position.y);
        self.initial_angle = offset.y.atan2(offset.x);
        self.original_transform = canvas.transform.clone();
        Task::none()
    }

    fn update(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas_mut(&canvas_id) else {
            return Task::none();
        };

        let offset = self.center - Vec2::new(mouse.position.x, mouse.position.y);
        let current_angle = offset.y.atan2(offset.x);
        canvas.transform = self.original_transform.clone().rotated_around(
            current_angle.angle_difference(self.initial_angle),
            self.center,
        );

        Task::none()
    }
}

/// Interactive viewport tool that scales the [`CanvasTransform`] around the initial pointer position.
#[derive(Default)]
pub struct ZoomTool {
    start_pos: Vec2,
    original_transform: CanvasTransform,
}

impl ToolFunction for ZoomTool {
    type Message = ();

    fn id() -> ToolId {
        ToolId::new("zoom_tool".into())
    }

    fn icon() -> icon::Icon<'static> {
        icon::zoom()
    }

    fn begin(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas(&canvas_id) else {
            return Task::none();
        };

        self.start_pos = canvas
            .transform
            .window_to_widget(Vec2::new(mouse.position.x, mouse.position.y));
        self.original_transform = canvas.transform.clone();
        Task::none()
    }

    fn update(
        &mut self,
        canvas_id: CanvasId,
        _: &KeyboardState,
        mouse: &PressedMouseState,
        globals: &mut Globals,
    ) -> Task<Self::Message> {
        let Some(canvas) = globals.canvas_mut(&canvas_id) else {
            return Task::none();
        };

        let position = canvas
            .transform
            .window_to_widget(Vec2::new(mouse.position.x, mouse.position.y));
        let delta = position.y - self.start_pos.y;
        let factor = -delta / self.original_transform.widget_bounds.size().y + 1.0;
        canvas.transform = self
            .original_transform
            .clone()
            .scaled_around(factor, self.start_pos);

        Task::none()
    }
}
