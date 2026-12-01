use std::{
    collections::{HashMap, HashSet},
    convert::identity,
    mem,
    time::Instant,
};

use iced_core::{
    Border, Color, Element, Event, Layout, Length, Point, Rectangle, Renderer as _, Shell, Size,
    Transformation, Vector, Widget,
    gradient::ColorStop,
    keyboard::{self, key},
    layout::{self, Limits, Node},
    overlay, pointer,
    pointer::mouse::{self, Cursor, Interaction},
    renderer::{self, Quad},
    shell::Bus,
    theme::{Base as _, Mode},
    widget::{Operation, Tree, tree},
    window,
};
use iced_graphics::{
    geometry::{self, Frame, Renderer as _, Stroke},
    gradient::Linear,
};
use lapiz_color::model::{oklch::OkLch, rgb::Rgb};
use lapiz_i18n::t;
use lapiz_widgets::{
    button, column, component::Component, container, icon, label, overlay::menu, row, space, stack,
};
use uuid::Uuid;

use crate::{
    editor::slot::{GraphSlotId, GraphSlotPinPositionCollection},
    shader_graph::{
        GraphElement, GraphRenderer, GraphTheme,
        graph::{Graph, GraphResources},
        node::{ErasedGraphNodeMessage, GraphNodeData, GraphNodeId},
        slot::{GraphInputSlotId, GraphOutputSlotId, GraphSlots},
    },
};

pub const NODE_WIDTH: f32 = 200.0;

const SLOT_PIN_PRESS_RADIUS: f32 = 9.0;
const EDGE_SNAP_RADIUS: f32 = 24.0;
const DOUBLE_CLICK_THRESHOLD_SECS: f32 = 0.2;

pub struct GraphEditor<'a, Message> {
    graph: &'a Graph,
    on_change: Box<dyn Fn(GraphEditorMessage) -> Message + 'a>,
}

impl<'a, Message> GraphEditor<'a, Message> {
    pub fn new(graph: &'a Graph, on_change: impl Fn(GraphEditorMessage) -> Message + 'a) -> Self {
        Self {
            graph,
            on_change: Box::new(on_change),
        }
    }
}

impl<'a, Message> Component<'a, Message, GraphTheme, GraphRenderer> for GraphEditor<'a, Message> {
    type State = GraphEditorState;
    type Event = GraphEditorEvent;

    fn diff(&mut self, state: &mut Self::State) {
        state.sanitize_path(self.graph);
    }

    fn update(
        &mut self,
        state: &mut Self::State,
        event: Self::Event,
        _renderer: &GraphRenderer,
    ) -> Option<Message> {
        match event {
            GraphEditorEvent::Graph(message) => Some((self.on_change)(GraphEditorMessage {
                path: state.path.clone(),
                message,
            })),
            GraphEditorEvent::Editor(GraphEditorEditorMessage::EnterSubgraph(comp, _snapshot)) => {
                state.path.push(comp);
                None
            }
            GraphEditorEvent::Editor(GraphEditorEditorMessage::BackToSubgraphOrMain(
                maybe_index,
            )) => {
                if let Some(index) = maybe_index {
                    state.path.truncate(index + 1);
                } else {
                    state.path.clear();
                }
                None
            }
        }
    }

    fn view(&self, state: &Self::State) -> GraphElement<'a, Self::Event> {
        let editor_view = GraphEditorView::new(state.resolve_subgraph(self.graph));

        let mut cur_graph = self.graph;
        let mut subgraph_path = Vec::with_capacity(state.path.len());
        for (index, comp) in state.path.iter().enumerate() {
            let Some(node) = cur_graph.get_node(&comp.node_id) else {
                break;
            };
            let Some(next_graph) = node.data.subgraphs().into_iter().nth(comp.subgraph_index)
            else {
                break;
            };
            cur_graph = next_graph;
            subgraph_path.push(
                button(label(t!(node.data.id())))
                    .on_press(GraphEditorEvent::Editor(
                        GraphEditorEditorMessage::BackToSubgraphOrMain(Some(index)),
                    ))
                    .into(),
            );
        }

        let main_graph_path = button(label(t!("main_graph"))).on_press(GraphEditorEvent::Editor(
            GraphEditorEditorMessage::BackToSubgraphOrMain(None),
        ));
        let path_breadcrumb = row![main_graph_path].extend(subgraph_path);
        stack!(editor_view, path_breadcrumb).into()
    }
}

/// Persistent navigation state for a [`GraphEditor`], tracking the active subgraph breadcrumb path.
#[derive(Default)]
pub struct GraphEditorState {
    pub path: Vec<GraphEditorPathComponent>,
}

impl GraphEditorState {
    pub fn sanitize_path(&mut self, main: &Graph) {
        let mut current = main;
        let mut valid_len = 0;
        for comp in &self.path {
            let Some(node) = current.get_node(&comp.node_id) else {
                break;
            };
            let Some(subgraph) = node.data.subgraphs().into_iter().nth(comp.subgraph_index) else {
                break;
            };
            current = subgraph;
            valid_len += 1;
        }
        self.path.truncate(valid_len);
    }

    pub fn resolve_subgraph<'a>(&self, main: &'a Graph) -> &'a Graph {
        let mut current = main;
        for comp in &self.path {
            let Some(node) = current.get_node(&comp.node_id) else {
                break;
            };
            let Some(subgraph) = node.data.subgraphs().into_iter().nth(comp.subgraph_index) else {
                break;
            };
            current = subgraph;
        }
        current
    }
}

/// A single step in a [`GraphEditorState`] breadcrumb path, identifying a parent node and subgraph index.
#[derive(Debug, Clone)]
pub struct GraphEditorPathComponent {
    pub node_id: GraphNodeId,
    pub subgraph_index: usize,
}

fn resolve_subgraph_mut<'a>(
    main: &'a mut Graph,
    path: &[GraphEditorPathComponent],
) -> Option<&'a mut Graph> {
    let mut current = main;
    for comp in path {
        let node = current.get_node_mut(&comp.node_id)?;
        current = node
            .data
            .subgraphs_mut()
            .into_iter()
            .nth(comp.subgraph_index)?;
    }
    Some(current)
}

/// Saved viewport pan offset and node selection state when entering or leaving a subgraph.
#[derive(Debug, Clone)]
pub struct GraphEditorSnapshot {
    pub translation: Vector,
    pub selected_nodes: Vec<GraphNodeId>,
}

/// External mutation message emitted by [`GraphEditor`], carrying the target subgraph path.
#[derive(Debug, Clone)]
pub struct GraphEditorMessage {
    pub path: Vec<GraphEditorPathComponent>,
    pub message: GraphEditorGraphMessage,
}

/// Internal component event handled by [`GraphEditor`], distinguishing graph mutations from editor navigation.
#[derive(Debug, Clone)]
pub enum GraphEditorEvent {
    Graph(GraphEditorGraphMessage),
    Editor(GraphEditorEditorMessage),
}

/// A message requesting a structural or state mutation on a [`Graph`].
#[derive(Debug, Clone)]
pub enum GraphEditorGraphMessage {
    NodeCreateRequest(Point, &'static str, GraphNodeId),
    NodeMoveRequest(Point, GraphNodeId),
    NodeDeleteRequest(GraphNodeId),
    EdgeCreateRequest(GraphOutputSlotId, GraphInputSlotId),
    EdgeRemoveRequest(GraphInputSlotId),
    NodeUpdate(ErasedGraphNodeMessage),
    Format(HashMap<GraphNodeId, Rectangle>, HashSet<GraphNodeId>),
}

/// A message controlling subgraph breadcrumb navigation within a [`GraphEditorState`].
#[derive(Debug, Clone)]
pub enum GraphEditorEditorMessage {
    EnterSubgraph(GraphEditorPathComponent, GraphEditorSnapshot),
    BackToSubgraphOrMain(Option<usize>),
}

impl Graph {
    pub fn update(&mut self, message: GraphEditorMessage) {
        let Some(target) = resolve_subgraph_mut(self, &message.path) else {
            return;
        };

        match message.message {
            GraphEditorGraphMessage::NodeCreateRequest(position, name, node_id) => {
                let node = target.resources.node_registry.get(name).unwrap();
                target.insert_boxed_node(node_id, position, node);
            }
            GraphEditorGraphMessage::NodeMoveRequest(position, id) => {
                target.get_node_mut(&id).unwrap().position = position;
            }
            GraphEditorGraphMessage::NodeDeleteRequest(id) => target.delete_node(&id),
            GraphEditorGraphMessage::EdgeCreateRequest(from, to) => {
                target.connect_slots(from, to);
            }
            GraphEditorGraphMessage::EdgeRemoveRequest(to) => target.disconnect_slot(to),
            GraphEditorGraphMessage::NodeUpdate(message) => target.update_node(message),
            GraphEditorGraphMessage::Format(bounds, selected) => target.format(&bounds, &selected),
        }
    }
}

/// An interactive infinite-canvas [`Widget`] for viewing and editing a single [`Graph`].
///
/// `GraphEditorView` renders nodes, bezier slot connections, cycle highlights, and a zoomable/pannable
/// background grid. It handles node dragging, marquee selection, edge wiring, auto-layout formatting,
/// and the right-click / `Shift+A` node creation context menu.
pub struct GraphEditorView<'a> {
    graph: &'a Graph,
    nodes: Vec<NodeView<'a>>,
    loop_nodes: HashSet<GraphNodeId>,
    node_types: Vec<&'static str>,
    menu_class: <GraphTheme as menu::Catalog>::Class<'a>,
}

struct NodeView<'a> {
    id: GraphNodeId,
    position: Point,
    widget: GraphElement<'a, GraphEditorEvent>,
}

impl<'a> NodeView<'a> {
    fn new(
        id: GraphNodeId,
        node: &'a GraphNodeData,
        slots: &'a GraphSlots,
        resources: &'a GraphResources,
    ) -> Self {
        let (header_hue, header_chroma) = node.data.header_hue_chroma();
        let header = container(
            row![
                container(space().width(3).height(10)).style(move |theme| container::Style {
                    background: Some(themed_color(theme, header_hue, header_chroma).into()),
                    ..Default::default()
                }),
                label(t!(node.data.id())).size(12).strong(),
                space().width(Length::Fill),
                icon::grip().size(9).muted(),
            ]
            .gap(6.0)
            .padding([0, 6])
            .height(24),
        )
        .style(move |theme| {
            let accent = themed_color(theme, header_hue, header_chroma);
            let panel = theme.palette().background.weaker.color;
            container::Style {
                background: Some(accent.mix(panel, 0.2).into()),
                ..Default::default()
            }
        })
        .width(Length::Fill);

        let widget = container(
            column![
                header,
                node.view(id, slots, resources)
                    .map(|m| GraphEditorEvent::Graph(GraphEditorGraphMessage::NodeUpdate(m))),
            ]
            .width(NODE_WIDTH),
        )
        .style(|theme| container::Style {
            background: Some(theme.palette().background.weaker.color.into()),
            ..Default::default()
        });

        Self {
            id,
            position: node.position,
            widget: Element::new(widget),
        }
    }
}

impl<'a> GraphEditorView<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        let nodes = graph
            .nodes
            .iter()
            .map(|(id, node)| NodeView::new(*id, node, &graph.slots, graph.resources()))
            .collect();

        Self {
            graph,
            nodes,
            loop_nodes: graph.find_loops().into_iter().flatten().collect(),
            node_types: graph
                .resources
                .node_registry
                .all()
                .keys()
                .copied()
                .collect(),
            menu_class: <GraphTheme as menu::Catalog>::default(),
        }
    }

    fn slot_hue_chroma(&self, slot_id: GraphSlotId) -> Option<(f32, f32)> {
        match slot_id {
            GraphSlotId::Input(id) => self
                .graph
                .slots
                .get_input(&id)
                .map(|slot| slot.data.ty().hue_chroma()),
            GraphSlotId::Output(id) => self
                .graph
                .slots
                .get_output(&id)
                .map(|slot| slot.data_ty.hue_chroma()),
        }
    }

    fn find_snap_slot(
        &self,
        state: &State,
        source: GraphSlotId,
        cursor: Point,
    ) -> Option<(GraphSlotId, Point)> {
        // Keep a consistent screen-space snap feel while never shrinking below the pin size at high zoom.
        let snap_radius = (EDGE_SNAP_RADIUS / state.view_scale).max(SLOT_PIN_PRESS_RADIUS);

        state
            .slot_pins
            .all()
            .filter_map(|(&slot_id, &slot_pos)| {
                let compatible = match (source, slot_id) {
                    (GraphSlotId::Output(from), GraphSlotId::Input(to))
                    | (GraphSlotId::Input(to), GraphSlotId::Output(from)) => {
                        self.graph.can_connect_slots(from, to)
                    }
                    _ => false,
                };
                if !compatible {
                    return None;
                }

                let distance = slot_pos.distance(cursor);
                (distance <= snap_radius).then_some((slot_id, slot_pos, distance))
            })
            .min_by(|(_, _, a), (_, _, b)| a.total_cmp(b))
            .map(|(slot_id, slot_pos, _)| (slot_id, slot_pos))
    }

    fn apply_marquee_selection(
        &self,
        state: &mut State,
        layout: Layout<'_>,
        origin: Point,
        cursor: Point,
        originally_selected: &HashSet<GraphNodeId>,
        mode: MarqueeMode,
    ) {
        let selection_rect = rect_from_points(origin, cursor);
        state.selected_nodes = match mode {
            MarqueeMode::Replace => HashSet::new(),
            MarqueeMode::Add => originally_selected.clone(),
        };

        for (node, node_layout) in self.nodes.iter().zip(layout.children()) {
            if selection_rect.intersects(&node_layout.bounds()) {
                state.selected_nodes.insert(node.id);
            }
        }
    }

    fn handle_primary_press(
        &self,
        state: &mut State,
        layout: Layout<'_>,
        cursor: Cursor,
        graph_cursor: Cursor,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        if cursor.position_over(layout.bounds()).is_none() {
            return;
        }
        let Some(cursor) = graph_cursor.position() else {
            return;
        };

        let pin_radius = SLOT_PIN_PRESS_RADIUS / state.view_scale;
        for (&slot_id, &slot_pos) in state.slot_pins.all() {
            if slot_pos.distance(cursor) > pin_radius {
                continue;
            }

            let resolved_source = match slot_id {
                GraphSlotId::Input(id) => {
                    shell.publish(GraphEditorEvent::Graph(
                        GraphEditorGraphMessage::EdgeRemoveRequest(id),
                    ));
                    self.graph
                        .slots
                        .get_input(&id)
                        .and_then(|slot| slot.connected)
                        .map_or(GraphSlotId::Input(id), GraphSlotId::Output)
                }
                GraphSlotId::Output(id) => GraphSlotId::Output(id),
            };
            if self.slot_hue_chroma(resolved_source).is_none() {
                continue;
            }

            state.interaction = InteractionState::EdgeConnecting(resolved_source);
            shell.capture_event();
            return;
        }

        for (node, node_layout) in self.nodes.iter().zip(layout.children()) {
            if !node_layout.bounds().contains(cursor) {
                continue;
            }

            let is_double_click = state
                .last_click_on_node
                .is_some_and(|t| t.elapsed().as_secs_f32() < DOUBLE_CLICK_THRESHOLD_SECS);
            if is_double_click
                && self
                    .graph
                    .get_node(&node.id)
                    .is_some_and(|data| !data.data.subgraphs().is_empty())
            {
                shell.publish(GraphEditorEvent::Editor(
                    GraphEditorEditorMessage::EnterSubgraph(
                        GraphEditorPathComponent {
                            node_id: node.id,
                            subgraph_index: 0,
                        },
                        GraphEditorSnapshot {
                            translation: state.view_translation,
                            selected_nodes: state.selected_nodes.iter().copied().collect(),
                        },
                    ),
                ));
                return;
            }
            state.last_click_on_node = Some(Instant::now());

            if state.keyboard_modifiers.control() {
                if !state.selected_nodes.remove(&node.id) {
                    state.selected_nodes.insert(node.id);
                }
            } else if !state.selected_nodes.contains(&node.id) {
                state.selected_nodes.clear();
                state.selected_nodes.insert(node.id);
            }

            state.interaction = InteractionState::NodeDragging {
                cursor_origin: cursor,
                node_origin: state
                    .selected_nodes
                    .iter()
                    .filter_map(|id| self.graph.get_node(id).map(|data| (*id, data.position)))
                    .collect(),
                skip_next_release: false,
            };
            shell.request_redraw();
            shell.capture_event();
            return;
        }

        let mode = if state.keyboard_modifiers.shift() {
            MarqueeMode::Add
        } else {
            state.selected_nodes.clear();
            MarqueeMode::Replace
        };
        state.interaction = InteractionState::SelectionDragging {
            cursor_origin: cursor,
            originally_selected: state.selected_nodes.clone(),
            mode,
        };
        shell.capture_event();
    }

    fn handle_primary_release(
        &self,
        state: &mut State,
        layout: Layout<'_>,
        graph_cursor: Cursor,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        match mem::take(&mut state.interaction) {
            InteractionState::NodeDragging {
                cursor_origin,
                node_origin,
                skip_next_release,
            } => {
                if skip_next_release {
                    state.interaction = InteractionState::NodeDragging {
                        cursor_origin,
                        node_origin,
                        skip_next_release: false,
                    };
                }
                shell.capture_event();
            }
            InteractionState::EdgeConnecting(resolved_source) => {
                if let Some(cursor) = graph_cursor.position()
                    && let Some((end, _)) = self.find_snap_slot(state, resolved_source, cursor)
                {
                    match (resolved_source, end) {
                        (GraphSlotId::Input(to), GraphSlotId::Output(from))
                        | (GraphSlotId::Output(from), GraphSlotId::Input(to)) => {
                            shell.publish(GraphEditorEvent::Graph(
                                GraphEditorGraphMessage::EdgeCreateRequest(from, to),
                            ));
                        }
                        _ => {}
                    }
                }
                shell.capture_event();
                shell.request_redraw();
            }
            InteractionState::SelectionDragging {
                cursor_origin,
                originally_selected,
                mode,
            } => {
                let Some(cursor) = graph_cursor.position() else {
                    return;
                };
                self.apply_marquee_selection(
                    state,
                    layout,
                    cursor_origin,
                    cursor,
                    &originally_selected,
                    mode,
                );
                shell.request_redraw();
                shell.capture_event();
            }
            interaction => state.interaction = interaction,
        }
    }

    fn handle_pointer_moved(
        &self,
        state: &mut State,
        layout: Layout<'_>,
        cursor: Cursor,
        graph_cursor: Cursor,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        match &state.interaction {
            InteractionState::Idle => {}
            InteractionState::EdgeConnecting(_) => {
                shell.request_redraw();
                shell.capture_event();
            }
            InteractionState::NodeDragging {
                cursor_origin,
                node_origin,
                ..
            } => {
                let Some(cursor) = graph_cursor.position() else {
                    return;
                };
                let delta = cursor - *cursor_origin;
                for &selected in &state.selected_nodes {
                    if let Some(&origin) = node_origin.get(&selected) {
                        shell.publish(GraphEditorEvent::Graph(
                            GraphEditorGraphMessage::NodeMoveRequest(origin + delta, selected),
                        ));
                    }
                }
                shell.capture_event();
            }
            InteractionState::SelectionDragging {
                cursor_origin,
                originally_selected,
                mode,
            } => {
                let Some(cursor) = graph_cursor.position() else {
                    return;
                };
                let origin = *cursor_origin;
                let originally_selected = originally_selected.clone();
                let mode = *mode;
                self.apply_marquee_selection(
                    state,
                    layout,
                    origin,
                    cursor,
                    &originally_selected,
                    mode,
                );
                shell.request_redraw();
                shell.capture_event();
            }
            InteractionState::ViewDragging {
                cursor_origin,
                translation_origin,
            } => {
                let Some(cursor) = cursor.position() else {
                    return;
                };
                state.view_translation = *translation_origin + (cursor - *cursor_origin);
                shell.capture_event();
                shell.request_redraw();
            }
        }
    }

    fn handle_wheel_scrolled(
        &self,
        state: &mut State,
        layout: Layout<'_>,
        cursor: Cursor,
        graph_cursor: Cursor,
        delta: mouse::ScrollDelta,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        let Some(cursor) = cursor.position_over(layout.bounds()) else {
            return;
        };
        let Some(graph_cursor) = graph_cursor.position() else {
            return;
        };

        let lines = match delta {
            mouse::ScrollDelta::Lines { y, .. } => y,
            mouse::ScrollDelta::Pixels { y, .. } => y / 30.0,
        };
        let new_scale = (state.view_scale * 1.1_f32.powf(lines)).clamp(0.1, 10.0);
        let origin = layout.position();

        state.view_scale = new_scale;
        state.view_translation = (cursor - origin) - (graph_cursor - origin) * new_scale;
        shell.capture_event();
        shell.request_redraw();
    }

    fn handle_key_pressed(
        &self,
        state: &mut State,
        physical_key: key::Physical,
        modifiers: keyboard::Modifiers,
        repeat: bool,
        cursor: Cursor,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        if repeat {
            return;
        }
        let key::Physical::Code(code) = physical_key else {
            return;
        };

        match code {
            key::Code::Delete => {
                for node_id in state.selected_nodes.drain() {
                    shell.publish(GraphEditorEvent::Graph(
                        GraphEditorGraphMessage::NodeDeleteRequest(node_id),
                    ));
                }
            }
            key::Code::KeyA if modifiers.shift() => {
                state.node_creation_menu.position = cursor.position();
            }
            key::Code::KeyF if modifiers.shift() && modifiers.alt() => {
                shell.publish(GraphEditorEvent::Graph(GraphEditorGraphMessage::Format(
                    state.node_bounds.clone(),
                    state.selected_nodes.clone(),
                )));
            }
            _ => return,
        }
        shell.capture_event();
        shell.request_redraw();
    }

    fn draw_edges(&self, state: &State, theme: &GraphTheme, frame: &mut Frame<GraphRenderer>) {
        for (to, to_slot) in &self.graph.slots.inputs {
            let Some(from) = to_slot.connected else {
                continue;
            };
            let Some(from_slot) = self.graph.slots.get_output(&from) else {
                continue;
            };
            let (Some(&from_pos), Some(&to_pos)) = (
                state.slot_pins.get_output(&from),
                state.slot_pins.get_input(to),
            ) else {
                continue;
            };

            let (from_hue, from_chroma) = from_slot.data_ty.hue_chroma();
            let (to_hue, to_chroma) = to_slot.data.ty().hue_chroma();
            let from_color = themed_color(theme, from_hue, from_chroma);
            let to_color = themed_color(theme, to_hue, to_chroma);

            stroke_edge_curve(frame, from_pos, to_pos, from_color, to_color);

            let mid_x = (from_pos.x + to_pos.x) / 2.0;
            let mid_y = (from_pos.y + to_pos.y) / 2.0;
            if from_color == to_color {
                frame.fill_rectangle(
                    Point::new(mid_x - 2.5, mid_y - 2.5),
                    Size::new(5.0, 5.0),
                    from_color,
                );
            } else {
                frame.fill_rectangle(
                    Point::new(mid_x - 2.5, mid_y - 2.5),
                    Size::new(2.5, 5.0),
                    from_color,
                );
                frame.fill_rectangle(
                    Point::new(mid_x, mid_y - 2.5),
                    Size::new(2.5, 5.0),
                    to_color,
                );
            }
        }
    }

    fn draw_nodes(
        &self,
        tree: &Tree,
        renderer: &mut GraphRenderer,
        theme: &GraphTheme,
        style: &renderer::Style,
        layout: Layout<'_>,
        graph_cursor: Cursor,
        graph_viewport: Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        for ((node, node_tree), node_layout) in self
            .nodes
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, node_layout)| node_layout.bounds().intersects(&graph_viewport))
        {
            let bounds = node_layout.bounds();
            let selected = state.selected_nodes.contains(&node.id);
            let shadow_offset = if selected { 4.0 } else { 3.0 };
            let shadow_alpha = if selected { 0.28 } else { 0.2 };

            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + shadow_offset, bounds.y + shadow_offset),
                        bounds.size(),
                    ),
                    ..Default::default()
                },
                Color::BLACK.scale_alpha(shadow_alpha),
            );

            if selected {
                renderer.fill_quad(
                    Quad {
                        bounds: bounds.expand(2.0),
                        border: Border::default()
                            .width(2.0)
                            .color(theme.palette().primary.base.color),
                        ..Default::default()
                    },
                    Color::TRANSPARENT,
                );
            }

            node.widget.as_widget().draw(
                node_tree,
                renderer,
                theme,
                style,
                node_layout,
                graph_cursor,
                &graph_viewport,
            );

            if self.loop_nodes.contains(&node.id) {
                renderer.fill_quad(
                    Quad {
                        bounds,
                        ..Default::default()
                    },
                    Color::from_rgb8(255, 0, 0).scale_alpha(0.3),
                );
            }
        }
    }

    fn draw_connecting_edge(
        &self,
        state: &State,
        resolved_source: GraphSlotId,
        cursor_pos: Point,
        theme: &GraphTheme,
        frame: &mut Frame<GraphRenderer>,
    ) -> bool {
        let Some(&start_pos) = state.slot_pins.get(&resolved_source) else {
            return false;
        };
        let Some((hue, chroma)) = self.slot_hue_chroma(resolved_source) else {
            return false;
        };

        let snapped = self.find_snap_slot(state, resolved_source, cursor_pos);
        let end_pos = snapped.map_or(cursor_pos, |(_, pos)| pos);
        let source_color = themed_color(theme, hue, chroma);
        let snapped_color = snapped.and_then(|(id, _)| {
            self.slot_hue_chroma(id)
                .map(|(h, c)| themed_color(theme, h, c))
        });

        let (from_pos, to_pos, from_color, to_color) = match resolved_source {
            GraphSlotId::Output(_) => (
                start_pos,
                end_pos,
                source_color,
                snapped_color.unwrap_or(source_color),
            ),
            GraphSlotId::Input(_) => (
                end_pos,
                start_pos,
                snapped_color.unwrap_or(source_color),
                source_color,
            ),
        };

        stroke_edge_curve(frame, from_pos, to_pos, from_color, to_color);

        if let Some((_, snapped_pos)) = snapped {
            let highlight_size = 13.0;
            frame.stroke(
                &geometry::Path::rectangle(
                    Point::new(
                        snapped_pos.x - highlight_size / 2.0,
                        snapped_pos.y - highlight_size / 2.0,
                    ),
                    Size::new(highlight_size, highlight_size),
                ),
                Stroke {
                    style: snapped_color.unwrap_or(source_color).into(),
                    width: 2.0,
                    ..Default::default()
                },
            );
        }

        true
    }
}

impl Widget<GraphEditorEvent, GraphTheme, GraphRenderer> for GraphEditorView<'_> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(
            &mut self
                .nodes
                .iter_mut()
                .map(|node| &mut node.widget)
                .collect::<Vec<_>>(),
        );
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &GraphRenderer,
        limits: &layout::Limits,
    ) -> Node {
        let state = tree.state.downcast_mut::<State>();
        state.node_bounds.clear();

        let children = self
            .nodes
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(node, child_tree)| {
                let node_layout = node
                    .widget
                    .as_widget_mut()
                    .layout(child_tree, renderer, &Limits::NONE)
                    .translate(Vector::new(node.position.x, node.position.y));
                state.node_bounds.insert(node.id, node_layout.bounds());
                node_layout
            })
            .collect();

        Node::with_children(
            limits.resolve(Length::Fill, Length::Fill, Size::ZERO),
            children,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &GraphRenderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((node, child_tree), node_layout) in self
                .nodes
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                node.widget
                    .as_widget_mut()
                    .operate(child_tree, node_layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &GraphRenderer,
        shell: &mut Shell<'_, GraphEditorEvent>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();

        if matches!(event, Event::Window(window::Event::Unfocused)) {
            state.interaction = InteractionState::Idle;
            state.keyboard_modifiers = keyboard::Modifiers::default();
            shell.request_redraw();
        }

        let owns_pointer = !matches!(state.interaction, InteractionState::Idle)
            && matches!(event, Event::Pointer(_));
        let cursor = if owns_pointer {
            match event {
                Event::Pointer(
                    pointer::Event::PointerMoved { position, .. }
                    | pointer::Event::PointerReleased { position, .. },
                ) => Cursor::Available(*position),
                _ => cursor.land(),
            }
        } else {
            cursor
        };

        let inverse = state.view_transformation(layout.bounds()).inverse();
        let graph_cursor = cursor * inverse;
        let graph_viewport = *viewport * inverse;

        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            state.keyboard_modifiers = *modifiers;
        }

        state.slot_pins.clear();
        let mut messages = Bus::new();
        let mut children_shell = shell.local(&mut messages);
        for ((node, child_tree), node_layout) in self
            .nodes
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            if !owns_pointer {
                node.widget.as_widget_mut().update(
                    child_tree,
                    event,
                    node_layout,
                    graph_cursor,
                    renderer,
                    &mut children_shell,
                    &graph_viewport,
                );
            }

            node.widget.as_widget_mut().operate(
                child_tree,
                node_layout,
                renderer,
                &mut state.slot_pins,
            );
        }
        shell.merge(children_shell, identity);

        if shell.is_event_captured() && !owns_pointer {
            return;
        }

        match event {
            Event::Pointer(pointer_event) if pointer_event.is_secondary_press() => {
                let Some(cursor) = cursor.position_over(layout.bounds()) else {
                    return;
                };
                state.node_creation_menu.position = Some(cursor);
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Pointer(pointer::Event::PointerPressed {
                button: pointer::button::Source::Mouse(mouse::Button::Middle),
                ..
            }) => {
                let Some(cursor) = cursor.position_over(layout.bounds()) else {
                    return;
                };
                state.interaction = InteractionState::ViewDragging {
                    cursor_origin: cursor,
                    translation_origin: state.view_translation,
                };
                shell.capture_event();
            }
            Event::Pointer(pointer::Event::PointerReleased {
                button: pointer::button::Source::Mouse(mouse::Button::Middle),
                ..
            }) => {
                if matches!(state.interaction, InteractionState::ViewDragging { .. }) {
                    state.interaction = InteractionState::Idle;
                    shell.capture_event();
                }
            }
            Event::Pointer(pointer_event) if pointer_event.is_primary_press() => {
                self.handle_primary_press(state, layout, cursor, graph_cursor, shell);
            }
            Event::Pointer(pointer_event @ pointer::Event::PointerReleased { .. })
                if pointer_event.is_primary_release() =>
            {
                self.handle_primary_release(state, layout, graph_cursor, shell);
            }
            Event::Pointer(pointer::Event::PointerMoved { .. }) => {
                self.handle_pointer_moved(state, layout, cursor, graph_cursor, shell);
            }
            Event::Pointer(pointer::Event::WheelScrolled { delta }) => {
                self.handle_wheel_scrolled(state, layout, cursor, graph_cursor, *delta, shell);
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                physical_key,
                modifiers,
                repeat,
                ..
            }) => {
                self.handle_key_pressed(state, *physical_key, *modifiers, *repeat, cursor, shell);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &GraphRenderer,
    ) -> Interaction {
        let state = tree.state.downcast_ref::<State>();
        if matches!(state.interaction, InteractionState::NodeDragging { .. }) {
            return Interaction::Grabbing;
        }

        let inverse = state.view_transformation(layout.bounds()).inverse();
        let graph_cursor = cursor * inverse;
        let graph_viewport = *viewport * inverse;

        self.nodes
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((node, child_tree), node_layout)| {
                node.widget.as_widget().mouse_interaction(
                    child_tree,
                    node_layout,
                    graph_cursor,
                    &graph_viewport,
                    renderer,
                )
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut GraphRenderer,
        theme: &GraphTheme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let Some(visible_bounds) = layout.bounds().intersection(viewport) else {
            return;
        };

        let state = tree.state.downcast_ref::<State>();
        let view_transformation = state.view_transformation(layout.bounds());
        let inverse = view_transformation.inverse();
        let graph_cursor = cursor * inverse;
        let graph_viewport = visible_bounds * inverse;

        renderer.fill_quad(
            Quad {
                bounds: visible_bounds,
                ..Default::default()
            },
            theme.palette().background.base.color,
        );

        let mut frame = Frame::with_bounds(renderer, graph_viewport);
        draw_grid(
            &mut frame,
            graph_viewport,
            theme,
            view_transformation.scale_factor(),
        );
        self.draw_edges(state, theme, &mut frame);

        renderer.with_layer(visible_bounds, |renderer| {
            renderer.with_transformation(view_transformation, |renderer| {
                renderer.draw_geometry(frame.into_geometry());
            });
        });

        renderer.with_layer(visible_bounds, |renderer| {
            renderer.with_transformation(view_transformation, |renderer| {
                self.draw_nodes(
                    tree,
                    renderer,
                    theme,
                    style,
                    layout,
                    graph_cursor,
                    graph_viewport,
                );
            });
        });

        match (&state.interaction, graph_cursor.position()) {
            (InteractionState::EdgeConnecting(resolved_source), Some(cursor_pos)) => {
                let mut frame = Frame::with_bounds(renderer, graph_viewport);
                if self.draw_connecting_edge(state, *resolved_source, cursor_pos, theme, &mut frame)
                {
                    renderer.with_layer(visible_bounds, |renderer| {
                        renderer.with_transformation(view_transformation, |renderer| {
                            renderer.draw_geometry(frame.into_geometry());
                        });
                    });
                }
            }
            (InteractionState::SelectionDragging { cursor_origin, .. }, Some(cursor_pos)) => {
                renderer.with_layer(visible_bounds, |renderer| {
                    renderer.with_transformation(view_transformation, |renderer| {
                        renderer.fill_quad(
                            Quad {
                                bounds: rect_from_points(*cursor_origin, cursor_pos),
                                border: Border::default()
                                    .width(2.0)
                                    .color(theme.palette().primary.strong.color.scale_alpha(0.5)),
                                ..Default::default()
                            },
                            theme.palette().primary.base.color.scale_alpha(0.3),
                        );
                    });
                });
            }
            _ => {}
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &GraphRenderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, GraphEditorEvent, GraphTheme, GraphRenderer>> {
        let view_transformation = tree
            .state
            .downcast_ref::<State>()
            .view_transformation(layout.bounds());
        let inverse = view_transformation.inverse();
        let graph_viewport = *viewport * inverse;

        // Menus inside nodes assume the viewport starts at (0, 0) when measuring the
        // space above/below themselves, so node overlays live in a viewport-relative
        // frame: the viewport origin is subtracted here and restored by
        // TransformedGraphOverlay after layout.
        let viewport_origin = Vector::new(graph_viewport.x, graph_viewport.y);
        for ((node, child_tree), node_layout) in self
            .nodes
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            if let Some(overlay) = node.widget.as_widget_mut().overlay(
                child_tree,
                node_layout,
                renderer,
                &Rectangle::new(Point::ORIGIN, graph_viewport.size()),
                translation - viewport_origin,
            ) {
                return Some(overlay::Element::new(Box::new(TransformedGraphOverlay {
                    content: overlay,
                    transformation: view_transformation,
                    origin: viewport_origin,
                })));
            }
        }

        let state = tree.state.downcast_mut::<State>();
        let menu_position = state.node_creation_menu.position?;
        let graph_origin = Vector::new(layout.position().x, layout.position().y);
        let graph_cursor = menu_position * inverse;
        let node_position = graph_cursor - graph_origin;

        let NodeCreationMenuState {
            position,
            state: menu_state,
            hovered,
        } = &mut state.node_creation_menu;
        let selected_nodes = &mut state.selected_nodes;
        let interaction = &mut state.interaction;

        let menu = menu::Menu::new(
            menu_state,
            &self.node_types,
            hovered,
            &|title| t!(title),
            move |node_title| {
                let node_id = GraphNodeId::new(Uuid::new_v4());
                selected_nodes.clear();
                selected_nodes.insert(node_id);
                *interaction = InteractionState::NodeDragging {
                    cursor_origin: graph_cursor,
                    node_origin: HashMap::from([(node_id, node_position)]),
                    skip_next_release: true,
                };
                GraphEditorEvent::Graph(GraphEditorGraphMessage::NodeCreateRequest(
                    node_position,
                    node_title,
                    node_id,
                ))
            },
            None,
            &self.menu_class,
        )
        .width(NODE_WIDTH)
        .padding(2);

        Some(overlay::Element::new(Box::new(NodeCreationMenuOverlay {
            content: menu.overlay(menu_position, *viewport, 0.0, Length::Shrink),
            position,
        })))
    }
}

impl<'a> From<GraphEditorView<'a>> for GraphElement<'a, GraphEditorEvent> {
    fn from(value: GraphEditorView<'a>) -> Self {
        Element::new(value)
    }
}

struct NodeCreationMenuOverlay<'a> {
    content: overlay::Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer>,
    position: &'a mut Option<Point>,
}

impl iced_core::Overlay<GraphEditorEvent, GraphTheme, GraphRenderer>
    for NodeCreationMenuOverlay<'_>
{
    fn layout(&mut self, renderer: &GraphRenderer, bounds: Size) -> Node {
        self.content.as_overlay_mut().layout(renderer, bounds)
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &GraphRenderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_overlay_mut()
            .operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &GraphRenderer,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        if let Event::Pointer(pointer::Event::PointerPressed { position, .. }) = event
            && !layout.bounds().contains(*position)
        {
            self.position.take();
            shell.capture_event();
            shell.invalidate_layout();
            shell.request_redraw();
            return;
        }

        let mut messages = Bus::new();
        let mut menu_shell = shell.local(&mut messages);
        self.content
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, &mut menu_shell);
        if !menu_shell.is_empty() {
            self.position.take();
        }
        shell.merge(menu_shell, identity);
        if self.position.is_none() {
            shell.invalidate_layout();
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &GraphRenderer,
    ) -> Interaction {
        self.content
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer)
    }

    fn draw(
        &self,
        renderer: &mut GraphRenderer,
        theme: &GraphTheme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        self.content
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }
}

struct TransformedGraphOverlay<'a> {
    content: overlay::Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer>,
    transformation: Transformation,
    origin: Vector,
}

impl TransformedGraphOverlay<'_> {
    fn inner_layout<'a>(layout: Layout<'a>) -> Layout<'a> {
        layout.children().next().unwrap_or(layout)
    }
}

impl iced_core::Overlay<GraphEditorEvent, GraphTheme, GraphRenderer>
    for TransformedGraphOverlay<'_>
{
    fn layout(&mut self, renderer: &GraphRenderer, bounds: Size) -> Node {
        let content = self
            .content
            .as_overlay_mut()
            .layout(renderer, bounds * self.transformation.inverse())
            .translate(self.origin);
        let content_bounds = content.bounds();
        let transformed_bounds = content_bounds * self.transformation;

        Node::with_children(
            transformed_bounds.size(),
            vec![content.move_to(Point::new(
                content_bounds.x - transformed_bounds.x,
                content_bounds.y - transformed_bounds.y,
            ))],
        )
        .move_to(transformed_bounds.position())
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &GraphRenderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_overlay_mut()
            .operate(Self::inner_layout(layout), renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &GraphRenderer,
        shell: &mut Shell<'_, GraphEditorEvent>,
    ) {
        self.content.as_overlay_mut().update(
            event,
            Self::inner_layout(layout),
            cursor * self.transformation.inverse(),
            renderer,
            shell,
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &GraphRenderer,
    ) -> Interaction {
        self.content.as_overlay().mouse_interaction(
            Self::inner_layout(layout),
            cursor * self.transformation.inverse(),
            renderer,
        )
    }

    fn draw(
        &self,
        renderer: &mut GraphRenderer,
        theme: &GraphTheme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        renderer.with_transformation(self.transformation, |renderer| {
            self.content.as_overlay().draw(
                renderer,
                theme,
                style,
                Self::inner_layout(layout),
                cursor * self.transformation.inverse(),
            );
        });
    }

    fn overlay<'a>(
        &'a mut self,
        layout: Layout<'a>,
        renderer: &GraphRenderer,
    ) -> Option<overlay::Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer>> {
        let transformation = self.transformation;

        self.content
            .as_overlay_mut()
            .overlay(Self::inner_layout(layout), renderer)
            .map(|content| {
                overlay::Element::new(Box::new(TransformedGraphOverlay {
                    content,
                    transformation,
                    origin: Vector::ZERO,
                }))
            })
    }

    fn index(&self) -> f32 {
        self.content.as_overlay().index()
    }
}

struct State {
    view_translation: Vector,
    view_scale: f32,
    keyboard_modifiers: keyboard::Modifiers,
    node_creation_menu: NodeCreationMenuState,
    last_click_on_node: Option<Instant>,
    selected_nodes: HashSet<GraphNodeId>,
    interaction: InteractionState,
    node_bounds: HashMap<GraphNodeId, Rectangle>,
    slot_pins: GraphSlotPinPositionCollection,
}

impl State {
    fn view_transformation(&self, bounds: Rectangle) -> Transformation {
        let origin = bounds.position();

        Transformation::translate(
            origin.x + self.view_translation.x,
            origin.y + self.view_translation.y,
        ) * Transformation::scale(self.view_scale)
            * Transformation::translate(-origin.x, -origin.y)
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            view_translation: Vector::default(),
            view_scale: 1.0,
            keyboard_modifiers: keyboard::Modifiers::default(),
            node_creation_menu: NodeCreationMenuState::default(),
            last_click_on_node: None,
            selected_nodes: HashSet::new(),
            interaction: InteractionState::default(),
            node_bounds: HashMap::new(),
            slot_pins: GraphSlotPinPositionCollection::default(),
        }
    }
}

#[derive(Default)]
struct NodeCreationMenuState {
    position: Option<Point>,
    state: menu::State,
    hovered: Option<usize>,
}

#[derive(Default)]
enum InteractionState {
    #[default]
    Idle,
    NodeDragging {
        cursor_origin: Point,
        node_origin: HashMap<GraphNodeId, Point>,
        skip_next_release: bool,
    },
    EdgeConnecting(GraphSlotId),
    SelectionDragging {
        cursor_origin: Point,
        originally_selected: HashSet<GraphNodeId>,
        mode: MarqueeMode,
    },
    ViewDragging {
        cursor_origin: Point,
        translation_origin: Vector,
    },
}

#[derive(Clone, Copy)]
enum MarqueeMode {
    Replace,
    Add,
}

pub fn themed_color(theme: &GraphTheme, hue: f32, chroma: f32) -> Color {
    let oklch = OkLch::new(
        match theme.mode() {
            Mode::None => 0.6,
            Mode::Light => 0.7,
            Mode::Dark => 0.72,
        },
        chroma,
        hue,
    );
    let rgb = Rgb::srgb_from_xyz(oklch.into_xyz());
    Color {
        r: rgb.r.clamp(0.0, 1.0),
        g: rgb.g.clamp(0.0, 1.0),
        b: rgb.b.clamp(0.0, 1.0),
        a: 1.0,
    }
}

fn draw_grid(
    frame: &mut Frame<GraphRenderer>,
    viewport: Rectangle,
    theme: &GraphTheme,
    scale: f32,
) {
    let ink = theme.palette().background.base.text;
    let width = 1.0 / scale;

    for (step, alpha) in [(20.0, 0.04), (100.0, 0.08)] {
        let stroke = Stroke {
            style: ink.scale_alpha(alpha).into(),
            width,
            ..Default::default()
        };

        let mut x = (viewport.x / step).floor() * step;
        while x < viewport.x + viewport.width {
            frame.stroke(
                &geometry::Path::line(
                    Point::new(x, viewport.y),
                    Point::new(x, viewport.y + viewport.height),
                ),
                stroke,
            );
            x += step;
        }

        let mut y = (viewport.y / step).floor() * step;
        while y < viewport.y + viewport.height {
            frame.stroke(
                &geometry::Path::line(
                    Point::new(viewport.x, y),
                    Point::new(viewport.x + viewport.width, y),
                ),
                stroke,
            );
            y += step;
        }
    }
}

fn stroke_edge_curve(
    frame: &mut Frame<GraphRenderer>,
    from: Point,
    to: Point,
    from_color: Color,
    to_color: Color,
) {
    let dx = ((to.x - from.x).abs() * 0.6).clamp(45.0, 160.0);
    frame.stroke(
        &geometry::Path::new(|path| {
            path.move_to(from);
            path.bezier_curve_to(
                Point::new(from.x + dx, from.y),
                Point::new(to.x - dx, to.y),
                to,
            );
        }),
        Stroke {
            style: edge_stroke_style(from, to, from_color, to_color),
            width: 2.0,
            ..Default::default()
        },
    );
}

fn edge_stroke_style(
    from_pos: Point,
    to_pos: Point,
    from_color: Color,
    to_color: Color,
) -> geometry::Style {
    if from_color == to_color || from_pos == to_pos {
        geometry::Style::Solid(from_color)
    } else {
        let gradient = Linear::new(from_pos, to_pos).add_stops([
            ColorStop {
                offset: 0.0,
                color: from_color,
            },
            ColorStop {
                offset: 1.0,
                color: to_color,
            },
        ]);
        geometry::Style::Gradient(gradient.into())
    }
}

fn rect_from_points(a: Point, b: Point) -> Rectangle {
    Rectangle {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        width: (a.x - b.x).abs(),
        height: (a.y - b.y).abs(),
    }
}
