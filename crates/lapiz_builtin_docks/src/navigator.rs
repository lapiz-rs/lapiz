use std::{sync::LazyLock, time::Duration};

use ::image::DynamicImage;
use bevy_math::{Mat3, UVec2, Vec2};
use iced_core::{
    Color, Element, Event, Image, Length, Point, Rectangle, Renderer as _, Shell, Size, Vector,
    Widget,
    image::{self, FilterMethod, Handle},
    layout::{self, Limits},
    pointer::{
        self,
        mouse::{self, Cursor},
    },
    renderer,
    widget::{self, Void, tree},
    window,
};
use iced_futures::{Subscription, backend::default::time::every};
use iced_graphics::geometry;
use iced_runtime::Task;
use lapiz_canvas::{
    CanvasAppExt as _, CanvasId,
    control::CanvasTransform,
    event::{CanvasCreated, CanvasRemoved, CanvasUpdated, CurrentCanvasChanged},
};
use lapiz_dock::dock::{Dock, DockId};
use lapiz_image::tile::TileStorageAppExt as _;
use lapiz_runtime::{Renderer, Theme, event::Event as _, global::Globals};
use lapiz_utils::log_err::LogErr as _;
use lapiz_widgets::canvas::{Frame, Path, Stroke};

const THUMBNAIL_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const WHEEL_PIXEL_STEP: f32 = 30.0;
const ZOOM_BASE: f32 = 1.1;
const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 64.0;

const VIEWPORT_OUTLINE_COLOR: Color = Color::from_rgb(0.95, 0.25, 0.25);
const VIEWPORT_SHADOW_COLOR: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.6);

pub static NAVIGATOR_DOCK_ID: LazyLock<DockId> =
    LazyLock::new(|| DockId::new("navigator_dock".into()));

#[derive(Default)]
pub struct NavigatorDock {
    size: UVec2,
    canvas_id: Option<CanvasId>,
    handle: Option<Handle>,
    dirty: bool,
    in_flight: bool,
}

impl NavigatorDock {
    fn sync_current_canvas(&mut self, globals: &Globals) {
        let current_id = globals.current_canvas_id();
        if self.canvas_id != current_id {
            self.canvas_id = current_id;
            self.handle = None;
            self.dirty = current_id.is_some();
        }
    }

    fn request_thumbnail(&mut self, globals: &Globals) -> Task<NavigatorDockMessage> {
        if !self.dirty || self.in_flight || self.size.x == 0 || self.size.y == 0 {
            return Task::none();
        }

        let Some(canvas) = globals.current_canvas() else {
            self.canvas_id = None;
            self.handle = None;
            self.dirty = false;
            return Task::none();
        };

        let canvas_id = canvas.id();
        let tile_storage = globals.tile_storage().clone();
        let root_id = *canvas.image.layer_stack().root_id();
        let pixel_rect = canvas.image.image_pixel_rect();
        let size = self.size;

        self.in_flight = true;
        self.dirty = false;

        Task::future(async move {
            let thumbnail = match tile_storage.get_layer(root_id) {
                Some(root_layer) => root_layer
                    .generate_thumbnail(size, pixel_rect, false)
                    .await
                    .logged_err()
                    .ok(),
                None => None,
            };

            NavigatorDockMessage::ThumbnailUpdated {
                canvas_id,
                size,
                thumbnail,
            }
        })
    }
}

pub enum NavigatorDockMessage {
    SyncCanvas,
    Resized(UVec2),
    CenterOn(Vec2),
    Zoom(f32),
    CanvasUpdated(CanvasId),
    CanvasRemoved(CanvasId),
    ThumbnailUpdated {
        canvas_id: CanvasId,
        size: UVec2,
        thumbnail: Option<DynamicImage>,
    },
}

impl Dock for NavigatorDock {
    type Message = NavigatorDockMessage;

    fn id(&self) -> DockId {
        NAVIGATOR_DOCK_ID.clone()
    }

    fn view<'a>(
        &'a self,
        _window_id: window::Id,
        globals: &'a Globals,
    ) -> Element<'a, Self::Message, Theme, Renderer> {
        let Some(canvas) = globals.current_canvas() else {
            return Void.into();
        };

        let canvas_id = canvas.id();
        let handle = (self.canvas_id == Some(canvas_id))
            .then(|| self.handle.clone())
            .flatten();

        Element::new(Navigator {
            handle,
            reported_size: self.size,
            reported_canvas_id: self.canvas_id,
            canvas_id,
            canvas_widget_size: canvas.transform.widget_bounds.size(),
            canvas_pixel_to_widget: canvas.transform.pixel_to_widget,
            canvas_size: canvas.image.size(),
        })
    }

    fn update(&mut self, message: Self::Message, globals: &mut Globals) -> Task<Self::Message> {
        match message {
            NavigatorDockMessage::SyncCanvas => {
                self.sync_current_canvas(globals);
                self.request_thumbnail(globals)
            }
            NavigatorDockMessage::Resized(size) => {
                if self.size == size {
                    return Task::none();
                }

                self.size = size;
                self.dirty = true;
                self.request_thumbnail(globals)
            }
            NavigatorDockMessage::CenterOn(target_pixel) => {
                if let Some(canvas) = globals.current_canvas_mut() {
                    center_canvas(&mut canvas.transform, target_pixel);
                }

                Task::none()
            }
            NavigatorDockMessage::Zoom(factor) => {
                if let Some(canvas) = globals.current_canvas_mut() {
                    zoom_canvas(&mut canvas.transform, factor);
                }

                Task::none()
            }
            NavigatorDockMessage::CanvasUpdated(canvas_id) => {
                if globals.current_canvas_id() == Some(canvas_id) {
                    self.dirty = true;
                }

                Task::none()
            }
            NavigatorDockMessage::CanvasRemoved(canvas_id) => {
                if self.canvas_id == Some(canvas_id) {
                    self.canvas_id = None;
                    self.handle = None;
                }

                self.sync_current_canvas(globals);
                self.request_thumbnail(globals)
            }
            NavigatorDockMessage::ThumbnailUpdated {
                canvas_id,
                size,
                thumbnail,
            } => {
                self.in_flight = false;

                if globals.current_canvas_id() != Some(canvas_id) {
                    self.dirty = globals.current_canvas_id().is_some();
                    return Task::none();
                }

                if let Some(thumbnail) = thumbnail {
                    let thumbnail = thumbnail.into_rgba8();
                    self.canvas_id = Some(canvas_id);
                    self.handle = Some(Handle::from_rgba(
                        thumbnail.width(),
                        thumbnail.height(),
                        thumbnail.into_raw(),
                    ));

                    if self.size != size {
                        self.dirty = true;
                    }
                } else {
                    self.dirty = true;
                }

                Task::none()
            }
        }
    }

    fn on_open(&mut self, globals: &mut Globals) -> Task<Self::Message> {
        self.dirty = true;
        self.request_thumbnail(globals)
    }

    fn subscription(&self, _globals: &Globals) -> Subscription<Self::Message> {
        Subscription::batch([
            every(THUMBNAIL_REFRESH_INTERVAL).map(|_| NavigatorDockMessage::SyncCanvas),
            CanvasUpdated::listen_to().map(|event| NavigatorDockMessage::CanvasUpdated(event.id)),
            CanvasCreated::listen_to().map(|_| NavigatorDockMessage::SyncCanvas),
            CurrentCanvasChanged::listen_to().map(|_| NavigatorDockMessage::SyncCanvas),
            CanvasRemoved::listen_to().map(|event| NavigatorDockMessage::CanvasRemoved(event.id)),
        ])
    }
}

fn center_canvas(transform: &mut CanvasTransform, target_pixel: Vec2) {
    let widget_size = transform.widget_bounds.size();
    if widget_size.x <= 0.0 || widget_size.y <= 0.0 {
        return;
    }

    let current_widget_pos = transform.pixel_to_widget.transform_point2(target_pixel);
    transform.translate(widget_size * 0.5 - current_widget_pos);
}

fn zoom_canvas(transform: &mut CanvasTransform, factor: f32) {
    let widget_size = transform.widget_bounds.size();
    let current_zoom = transform.zoom();
    if widget_size.x <= 0.0
        || widget_size.y <= 0.0
        || current_zoom <= f32::EPSILON
        || !factor.is_finite()
        || factor <= 0.0
    {
        return;
    }

    let target_zoom = (current_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    let clamped_factor = target_zoom / current_zoom;
    if (clamped_factor - 1.0).abs() > f32::EPSILON {
        transform.scale_around(clamped_factor, widget_size * 0.5);
    }
}

struct Navigator {
    handle: Option<Handle>,
    reported_size: UVec2,
    reported_canvas_id: Option<CanvasId>,
    canvas_id: CanvasId,
    canvas_widget_size: Vec2,
    canvas_pixel_to_widget: Mat3,
    canvas_size: UVec2,
}

#[derive(Default)]
struct NavigatorState {
    dragging: bool,
}

impl NavigatorState {
    fn handle_pointer(
        &mut self,
        canvas_size: UVec2,
        pointer_event: &pointer::Event,
        bounds: Rectangle,
        cursor: Cursor,
        shell: &mut Shell<'_, NavigatorDockMessage>,
    ) {
        let mut publish_center = |position: Point| {
            if let Some(thumb) =
                ThumbnailLayout::fit(canvas_size, Vec2::new(bounds.width, bounds.height))
            {
                let local = Vec2::new(position.x - bounds.x, position.y - bounds.y);
                let target_pixel = thumb.local_to_pixel(local, canvas_size);
                shell.publish(NavigatorDockMessage::CenterOn(target_pixel));
            }
        };

        match pointer_event {
            pointer::Event::PointerPressed { position, .. } if pointer_event.is_primary_press() => {
                if bounds.contains(*position) {
                    self.dragging = true;
                    publish_center(*position);
                    shell.capture_event();
                }
            }
            pointer::Event::PointerMoved { position, .. } if self.dragging => {
                publish_center(*position);
                shell.capture_event();
            }
            pointer::Event::PointerReleased { .. }
                if pointer_event.is_primary_release() && self.dragging =>
            {
                self.dragging = false;
                shell.capture_event();
            }
            pointer::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                let scroll = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / WHEEL_PIXEL_STEP,
                };
                if scroll.abs() > f32::EPSILON {
                    shell.publish(NavigatorDockMessage::Zoom(ZOOM_BASE.powf(scroll)));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }
}

impl Widget<NavigatorDockMessage, Theme, Renderer> for Navigator {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<NavigatorState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(NavigatorState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        _renderer: &Renderer,
        limits: &Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: layout::Layout<'_>,
        cursor: Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, NavigatorDockMessage>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let current_size = UVec2::new(
            bounds.width.max(0.0).round() as u32,
            bounds.height.max(0.0).round() as u32,
        );

        if current_size != self.reported_size {
            shell.publish(NavigatorDockMessage::Resized(current_size));
        }

        if self.reported_canvas_id != Some(self.canvas_id) {
            shell.publish(NavigatorDockMessage::SyncCanvas);
        }

        let state = tree.state.downcast_mut::<NavigatorState>();
        if matches!(event, Event::Window(window::Event::Unfocused)) {
            state.dragging = false;
            return;
        }

        if !state.dragging && shell.is_event_captured() {
            return;
        }

        if let Event::Pointer(pointer_event) = event {
            state.handle_pointer(self.canvas_size, pointer_event, bounds, cursor, shell);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: layout::Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<NavigatorState>();
        if state.dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: layout::Layout<'_>,
        _cursor: Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(thumb) =
            ThumbnailLayout::fit(self.canvas_size, Vec2::new(bounds.width, bounds.height))
        else {
            return;
        };

        if let Some(handle) = &self.handle {
            image::Renderer::draw_image(
                renderer,
                Image {
                    handle: handle.clone(),
                    filter_method: FilterMethod::Linear,
                    rotation: 0.0f32.into(),
                    border_radius: 0.0f32.into(),
                    opacity: 1.0,
                },
                thumb.bounds_in(bounds),
                bounds,
            );
        }

        renderer.with_layer(bounds, |renderer| {
            renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
                let mut frame = Frame::new(renderer, bounds.size());

                frame.stroke_rectangle(
                    Point::new(thumb.offset.x, thumb.offset.y),
                    Size::new(thumb.size.x, thumb.size.y),
                    Stroke {
                        style: theme.palette().background.strong.color.into(),
                        width: 1.0,
                        ..Default::default()
                    },
                );

                if let Some([p0, p1, p2, p3]) =
                    thumb.viewport_quad(self.canvas_widget_size, self.canvas_pixel_to_widget)
                {
                    let viewport_path = Path::new(|builder| {
                        builder.move_to(Point::new(p0.x, p0.y));
                        builder.line_to(Point::new(p1.x, p1.y));
                        builder.line_to(Point::new(p2.x, p2.y));
                        builder.line_to(Point::new(p3.x, p3.y));
                        builder.close();
                    });

                    frame.stroke(
                        &viewport_path,
                        Stroke {
                            style: VIEWPORT_SHADOW_COLOR.into(),
                            width: 3.0,
                            ..Default::default()
                        },
                    );
                    frame.stroke(
                        &viewport_path,
                        Stroke {
                            style: VIEWPORT_OUTLINE_COLOR.into(),
                            width: 1.5,
                            ..Default::default()
                        },
                    );
                }

                geometry::Renderer::draw_geometry(renderer, frame.into_geometry());
            });
        });
    }
}

#[derive(Debug, Clone, Copy)]
struct ThumbnailLayout {
    scale: f32,
    size: Vec2,
    offset: Vec2,
}

impl ThumbnailLayout {
    fn fit(canvas_size: UVec2, navigator_size: Vec2) -> Option<Self> {
        if canvas_size.x == 0
            || canvas_size.y == 0
            || navigator_size.x <= 0.0
            || navigator_size.y <= 0.0
        {
            return None;
        }

        let canvas_pixel_size = canvas_size.as_vec2();
        let scale =
            (navigator_size.x / canvas_pixel_size.x).min(navigator_size.y / canvas_pixel_size.y);
        let size = canvas_pixel_size * scale;
        let offset = (navigator_size - size) * 0.5;

        Some(Self {
            scale,
            size,
            offset,
        })
    }

    fn bounds_in(&self, outer: Rectangle) -> Rectangle {
        Rectangle {
            x: outer.x + self.offset.x,
            y: outer.y + self.offset.y,
            width: self.size.x,
            height: self.size.y,
        }
    }

    fn viewport_quad(
        &self,
        canvas_widget_size: Vec2,
        canvas_pixel_to_widget: Mat3,
    ) -> Option<[Vec2; 4]> {
        if canvas_widget_size.x <= 0.0
            || canvas_widget_size.y <= 0.0
            || canvas_pixel_to_widget.determinant().abs() <= f32::EPSILON
        {
            return None;
        }

        let canvas_widget_to_pixel = canvas_pixel_to_widget.inverse();
        let widget_corners = [
            Vec2::ZERO,
            Vec2::new(canvas_widget_size.x, 0.0),
            canvas_widget_size,
            Vec2::new(0.0, canvas_widget_size.y),
        ];

        Some(widget_corners.map(|corner| {
            let pixel = canvas_widget_to_pixel.transform_point2(corner);
            self.offset + pixel * self.scale
        }))
    }

    fn local_to_pixel(&self, local: Vec2, canvas_size: UVec2) -> Vec2 {
        ((local - self.offset) / self.scale).clamp(Vec2::ZERO, canvas_size.as_vec2())
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy_math::{Mat3, Rect, UVec2, Vec2};
    use lapiz_canvas::control::CanvasTransform;

    use crate::navigator::{MAX_ZOOM, MIN_ZOOM, ThumbnailLayout, center_canvas, zoom_canvas};

    #[test]
    fn fit_centers_thumbnail_preserving_aspect_ratio() {
        let layout = ThumbnailLayout::fit(UVec2::new(2000, 1000), Vec2::new(200.0, 200.0))
            .expect("layout should be valid");

        assert!((layout.scale - 0.1).abs() < 1e-6);
        assert!((layout.size - Vec2::new(200.0, 100.0)).length() < 1e-5);
        assert!((layout.offset - Vec2::new(0.0, 50.0)).length() < 1e-5);
    }

    #[test]
    fn viewport_quad_maps_zoomed_and_panned_viewport() {
        let layout = ThumbnailLayout::fit(UVec2::new(1000, 1000), Vec2::new(100.0, 100.0))
            .expect("layout should be valid");
        let pixel_to_widget =
            Mat3::from_translation(Vec2::new(-200.0, -400.0)) * Mat3::from_scale(Vec2::splat(2.0));

        let quad = layout
            .viewport_quad(Vec2::new(400.0, 200.0), pixel_to_widget)
            .expect("quad should be valid");

        assert!((quad[0] - Vec2::new(10.0, 20.0)).length() < 1e-4);
        assert!((quad[1] - Vec2::new(30.0, 20.0)).length() < 1e-4);
        assert!((quad[2] - Vec2::new(30.0, 30.0)).length() < 1e-4);
        assert!((quad[3] - Vec2::new(10.0, 30.0)).length() < 1e-4);
    }

    #[test]
    fn viewport_quad_handles_rotation_and_singular_matrix() {
        let layout = ThumbnailLayout::fit(UVec2::new(1000, 1000), Vec2::new(100.0, 100.0))
            .expect("layout should be valid");

        assert!(
            layout
                .viewport_quad(Vec2::new(200.0, 200.0), Mat3::ZERO)
                .is_none()
        );

        let rotated = Mat3::from_angle(FRAC_PI_2);
        let quad = layout
            .viewport_quad(Vec2::new(200.0, 100.0), rotated)
            .expect("rotated quad should be valid");

        assert!((quad[0] - Vec2::ZERO).length() < 1e-4);
        assert!((quad[1] - Vec2::new(0.0, -20.0)).length() < 1e-4);
        assert!((quad[2] - Vec2::new(10.0, -20.0)).length() < 1e-4);
        assert!((quad[3] - Vec2::new(10.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn local_to_pixel_maps_and_clamps_to_canvas_bounds() {
        let canvas_size = UVec2::new(2000, 1000);
        let layout = ThumbnailLayout::fit(canvas_size, Vec2::new(200.0, 200.0))
            .expect("layout should be valid");

        let center = layout.local_to_pixel(Vec2::new(100.0, 100.0), canvas_size);
        assert!((center - Vec2::new(1000.0, 500.0)).length() < 1e-4);

        let top_left_clamped = layout.local_to_pixel(Vec2::new(-50.0, 10.0), canvas_size);
        assert!((top_left_clamped - Vec2::ZERO).length() < 1e-4);

        let bottom_right_clamped = layout.local_to_pixel(Vec2::new(250.0, 190.0), canvas_size);
        assert!((bottom_right_clamped - Vec2::new(2000.0, 1000.0)).length() < 1e-4);
    }

    #[test]
    fn center_canvas_places_target_pixel_at_viewport_center() {
        let mut transform = CanvasTransform {
            widget_bounds: Rect::from_corners(Vec2::ZERO, Vec2::new(400.0, 200.0)),
            pixel_to_widget: Mat3::from_scale_angle_translation(
                Vec2::splat(2.0),
                FRAC_PI_2,
                Vec2::new(10.0, 20.0),
            ),
            ..Default::default()
        };
        let target = Vec2::new(120.0, 80.0);

        center_canvas(&mut transform, target);

        let mapped = transform.pixel_to_widget.transform_point2(target);
        assert!((mapped - Vec2::new(200.0, 100.0)).length() < 1e-4);
        assert!((transform.zoom() - 2.0).abs() < 1e-5);
    }

    #[test]
    fn zoom_canvas_scales_around_viewport_center_and_clamps() {
        let mut transform = CanvasTransform {
            widget_bounds: Rect::from_corners(Vec2::ZERO, Vec2::new(400.0, 200.0)),
            pixel_to_widget: Mat3::IDENTITY,
            ..Default::default()
        };
        let center_pixel_before = transform
            .pixel_to_widget
            .inverse()
            .transform_point2(Vec2::new(200.0, 100.0));

        zoom_canvas(&mut transform, 2.0);

        let center_pixel_after = transform
            .pixel_to_widget
            .inverse()
            .transform_point2(Vec2::new(200.0, 100.0));
        assert!((transform.zoom() - 2.0).abs() < 1e-5);
        assert!((center_pixel_before - center_pixel_after).length() < 1e-4);

        zoom_canvas(&mut transform, 1000.0);
        assert!((transform.zoom() - MAX_ZOOM).abs() < 1e-4);

        zoom_canvas(&mut transform, 1e-6);
        assert!((transform.zoom() - MIN_ZOOM).abs() < 1e-4);
    }
}
