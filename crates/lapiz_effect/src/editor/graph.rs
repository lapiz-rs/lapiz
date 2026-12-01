use std::{
    collections::{HashMap, HashSet},
    convert::identity,
    fmt, mem,
    sync::Arc,
    time::Instant,
};

use iced_core::{
    Background, Border, Color, Element, Event, Layout, Length, Point, Rectangle, Renderer as _,
    Shell, Size, Transformation, Vector, Widget,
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
use indexmap::IndexMap;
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

        let message = message.message;
        match message {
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
    source_graph: &'a Graph,
    graph: DrawableGraph<'a>,
    node_creation_menu_items: Vec<NodeCreationMenuItem>,
    node_creation_menu_class: <GraphTheme as menu::Catalog>::Class<'a>,
    snapshot: Option<GraphEditorSnapshot>,
    subgraphs: HashMap<GraphNodeId, Vec<&'a Graph>>,
}

impl<'a> GraphEditorView<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        Self {
            source_graph: graph,
            graph: DrawableGraph::new(graph),
            node_creation_menu_items: graph
                .resources
                .node_registry
                .all()
                .keys()
                .map(|title| NodeCreationMenuItem { node_title: title })
                .collect(),
            node_creation_menu_class: <GraphTheme as menu::Catalog>::default(),
            snapshot: None,
            subgraphs: graph
                .nodes
                .iter()
                .filter_map(|(node_id, node)| {
                    let subgraphs = node.data.subgraphs();
                    if subgraphs.is_empty() {
                        None
                    } else {
                        Some((*node_id, subgraphs))
                    }
                })
                .collect(),
        }
    }

    pub fn recover(mut self, snapshot: GraphEditorSnapshot) -> Self {
        self.snapshot = Some(snapshot);
        self
    }

    fn find_snap_slot(
        &self,
        state: &State,
        source: GraphSlotId,
        cursor: Point,
    ) -> Option<(GraphSlotId, Point)> {
        find_nearest_connectable_slot(
            state.slot_pins.all().map(|(id, pos)| (*id, *pos)),
            source,
            cursor,
            edge_snap_radius(state.view_scale),
            |from, to| self.source_graph.can_connect_slots(from, to),
        )
    }
}

/// A single step in a [`GraphEditorState`] breadcrumb path, identifying a parent node and subgraph index.
#[derive(Debug, Clone)]
pub struct GraphEditorPathComponent {
    pub node_id: GraphNodeId,
    pub subgraph_index: usize,
}

/// An entry in the node creation popup menu representing a registered node type.
#[derive(Clone)]
pub struct NodeCreationMenuItem {
    pub node_title: &'static str,
}

impl fmt::Display for NodeCreationMenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&t!(self.node_title))
    }
}

/// Visual styling parameters for rendering a node box in the graph editor.
pub struct GraphNodeStyle {
    pub background: Background,
    pub padding: f32,
    pub line_height: f32,
    pub line_spacing: f32,
}

/// Precomputed renderable representation of a [`Graph`] for a single frame of [`GraphEditorView`].
pub struct DrawableGraph<'a> {
    pub nodes: IndexMap<GraphNodeId, DrawableNode<'a>>,
    pub slots: HashMap<GraphSlotId, SlotData>,
    pub edges: HashMap<GraphInputSlotId, DrawableEdge>,
    pub vert_in_loop: HashSet<GraphNodeId>,
}

impl<'a> DrawableGraph<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        let mut nodes = IndexMap::with_capacity(graph.nodes.len());
        let mut node_indices = HashMap::with_capacity(graph.nodes.len());
        for (index, (id, node)) in graph.nodes.iter().enumerate() {
            nodes.insert(
                *id,
                DrawableNode::new(*id, node, &graph.slots, graph.resources()),
            );
            node_indices.insert(*id, index);
        }

        let edges = graph
            .slots
            .inputs
            .iter()
            .filter_map(|(to, to_slot)| {
                let from = graph.slots.inputs.get(to)?.connected?;
                let from_slot = graph.slots.outputs.get(&from)?;

                let (from_hue, from_chroma) = from_slot.data_ty.hue_chroma();
                let (to_hue, to_chroma) = to_slot.data.ty().hue_chroma();

                Some((
                    *to,
                    DrawableEdge {
                        from,
                        from_hue,
                        from_chroma,
                        to_hue,
                        to_chroma,
                    },
                ))
            })
            .collect();

        let slots = graph
            .slots
            .inputs
            .iter()
            .map(|(id, slot)| {
                let (hue, chroma) = slot.data.ty().hue_chroma();
                ((*id).into(), SlotData { hue, chroma })
            })
            .chain(graph.slots.outputs.iter().map(|(id, slot)| {
                let (hue, chroma) = slot.data_ty.hue_chroma();
                ((*id).into(), SlotData { hue, chroma })
            }))
            .collect();

        Self {
            nodes,
            edges,
            slots,
            vert_in_loop: graph.find_loops().into_iter().flatten().collect(),
        }
    }
}

/// Color metadata (OKLCH hue and chroma) associated with a slot pin in a [`DrawableGraph`].
pub struct SlotData {
    pub hue: f32,
    pub chroma: f32,
}

/// Visual endpoint and color data for a connected edge in a [`DrawableGraph`].
pub struct DrawableEdge {
    from: GraphOutputSlotId,
    from_hue: f32,
    from_chroma: f32,
    to_hue: f32,
    to_chroma: f32,
}

/// A positioned node widget and its slot IDs prepared for rendering inside a [`DrawableGraph`].
pub struct DrawableNode<'a> {
    pub node_id: GraphNodeId,
    pub position: Point,
    pub widget: Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer>,
    pub input_slots: Arc<[GraphInputSlotId]>,
    pub output_slots: Arc<[GraphOutputSlotId]>,
}

impl<'a> DrawableNode<'a> {
    pub fn new(
        node_id: GraphNodeId,
        node: &'a GraphNodeData,
        slots: &'a GraphSlots,
        resources: &'a GraphResources,
    ) -> Self {
        let (header_hue, header_chroma) = node.data.header_hue_chroma();
        let header = container(
            row![
                container(space().width(3).height(10)).style(move |theme| {
                    container::Style {
                        background: Some(themed_color(theme, header_hue, header_chroma).into()),
                        ..Default::default()
                    }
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
                node.view(node_id, slots, resources)
                    .map(|m| GraphEditorEvent::Graph(GraphEditorGraphMessage::NodeUpdate(m))),
            ]
            .width(NODE_WIDTH),
        )
        .style(|t| container::Style {
            background: Some(t.palette().background.weaker.color.into()),
            ..Default::default()
        });

        Self {
            node_id,
            position: node.position,
            widget: Element::new(widget),
            input_slots: node.inputs.clone(),
            output_slots: node.outputs.clone(),
        }
    }
}

impl<'a> Widget<GraphEditorEvent, GraphTheme, GraphRenderer> for GraphEditorView<'a> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(
            &mut self
                .graph
                .nodes
                .iter_mut()
                .map(|(_, n)| &mut n.widget)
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
            .graph
            .nodes
            .values_mut()
            .zip(&mut tree.children)
            .map(|(node, tree)| {
                let layout = node
                    .widget
                    .as_widget_mut()
                    .layout(tree, renderer, &Limits::NONE)
                    .translate(Vector::new(node.position.x, node.position.y));
                state.node_bounds.insert(node.node_id, layout.bounds());
                layout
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
            self.graph
                .nodes
                .values_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((child, state), layout)| {
                    child
                        .widget
                        .as_widget_mut()
                        .operate(state, layout, renderer, operation);
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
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
                ) => mouse::Cursor::Available(*position),
                _ => cursor.land(),
            }
        } else {
            cursor
        };
        let view_transformation = state.view_transformation(layout.bounds());
        let inverse_view_transformation = view_transformation.inverse();
        let graph_cursor = cursor * inverse_view_transformation;
        let graph_viewport = *viewport * inverse_view_transformation;

        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            state.keyboard_modifiers = *modifiers;
        }
        state.slot_pins.clear();
        let mut messages = Bus::new();
        let mut children_shell = shell.local(&mut messages);
        for ((child, tree), layout) in self
            .graph
            .nodes
            .values_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            if !owns_pointer {
                child.widget.as_widget_mut().update(
                    tree,
                    event,
                    layout,
                    graph_cursor,
                    renderer,
                    &mut children_shell,
                    &graph_viewport,
                );
            }

            child
                .widget
                .as_widget_mut()
                .operate(tree, layout, renderer, &mut state.slot_pins);
        }
        shell.merge(children_shell, |m| m);

        if shell.is_event_captured() && !owns_pointer {
            return;
        }

        let slot_pin_press_radius = SLOT_PIN_PRESS_RADIUS / state.view_scale;
        match event {
            Event::Pointer(event) if event.is_secondary_press() => {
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
            Event::Pointer(event) if event.is_primary_press() => {
                if cursor.position_over(layout.bounds()).is_none() {
                    return;
                }
                let Some(cursor) = graph_cursor.position() else {
                    return;
                };

                for (slot_id, slot_pos) in state.slot_pins.all() {
                    let d = slot_pos.distance(cursor);
                    if d > slot_pin_press_radius {
                        continue;
                    }

                    let resolved_source = match slot_id {
                        GraphSlotId::Input(id) => {
                            shell.publish(GraphEditorEvent::Graph(
                                GraphEditorGraphMessage::EdgeRemoveRequest(*id),
                            ));

                            self.graph
                                .edges
                                .get(id)
                                .map(|e| GraphSlotId::Output(e.from))
                                .unwrap_or(GraphSlotId::Input(*id))
                        }
                        GraphSlotId::Output(id) => GraphSlotId::Output(*id),
                    };
                    let Some(slot_data) = self.graph.slots.get(&resolved_source) else {
                        continue;
                    };

                    state.interaction = InteractionState::EdgeConnecting {
                        resolved_source,
                        hue: slot_data.hue,
                        chroma: slot_data.chroma,
                    };
                    shell.capture_event();
                    return;
                }

                for (node_index, node_layout) in layout.children().enumerate() {
                    if !node_layout.bounds().contains(cursor) {
                        continue;
                    }

                    let node_id = self.graph.nodes[node_index].node_id;
                    if let Some(last_click_on_node) = &state.last_click_on_node
                        && last_click_on_node.elapsed().as_secs_f32() < 0.2
                        && let Some(_) = self.subgraphs.get(&node_id)
                    {
                        shell.publish(GraphEditorEvent::Editor(
                            GraphEditorEditorMessage::EnterSubgraph(
                                GraphEditorPathComponent {
                                    node_id,
                                    // TODO add support for multiple subgraphs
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

                    if state.selected_nodes.is_empty() {
                        state.selected_nodes.insert(node_id);
                    } else if state.keyboard_modifiers.control() {
                        if !state.selected_nodes.remove(&node_id) {
                            state.selected_nodes.insert(node_id);
                        }
                    } else if !state.selected_nodes.contains(&node_id) {
                        state.selected_nodes.clear();
                        state.selected_nodes.insert(node_id);
                    }
                    state.interaction = InteractionState::NodeDragging {
                        cursor_origin: cursor,
                        node_origin: state
                            .selected_nodes
                            .iter()
                            .filter_map(|id| {
                                self.graph.nodes.get(id).map(|node| (*id, node.position))
                            })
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
            Event::Pointer(e @ pointer::Event::PointerReleased { .. })
                if e.is_primary_release() =>
            {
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
                    InteractionState::EdgeConnecting {
                        resolved_source, ..
                    } => {
                        if let Some(cursor) = graph_cursor.position()
                            && let Some((end, _)) =
                                self.find_snap_slot(state, resolved_source, cursor)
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
                        let selection_rect = Rectangle {
                            x: cursor_origin.x.min(cursor.x),
                            y: cursor_origin.y.min(cursor.y),
                            width: (cursor_origin.x - cursor.x).abs(),
                            height: (cursor_origin.y - cursor.y).abs(),
                        };
                        state.selected_nodes = match mode {
                            MarqueeMode::Replace => HashSet::new(),
                            MarqueeMode::Add => originally_selected,
                        };
                        for (node, layout) in self.graph.nodes.keys().zip(layout.children()) {
                            if selection_rect.intersects(&layout.bounds()) {
                                state.selected_nodes.insert(*node);
                            }
                        }
                        shell.request_redraw();
                        shell.capture_event();
                    }
                    interaction => state.interaction = interaction,
                }
            }
            Event::Pointer(pointer::Event::PointerMoved { .. }) => match &state.interaction {
                InteractionState::Idle => {}
                InteractionState::EdgeConnecting { .. } => {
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
                    for selected in &state.selected_nodes {
                        if let Some(node_origin) = node_origin.get(selected) {
                            shell.publish(GraphEditorEvent::Graph(
                                GraphEditorGraphMessage::NodeMoveRequest(
                                    *node_origin + (cursor - *cursor_origin),
                                    *selected,
                                ),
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
                    let selection_rect = Rectangle {
                        x: cursor_origin.x.min(cursor.x),
                        y: cursor_origin.y.min(cursor.y),
                        width: (cursor_origin.x - cursor.x).abs(),
                        height: (cursor_origin.y - cursor.y).abs(),
                    };
                    state.selected_nodes = match mode {
                        MarqueeMode::Replace => HashSet::new(),
                        MarqueeMode::Add => originally_selected.clone(),
                    };
                    for (node, layout) in self.graph.nodes.keys().zip(layout.children()) {
                        if selection_rect.intersects(&layout.bounds()) {
                            state.selected_nodes.insert(*node);
                        }
                    }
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
            },
            Event::Pointer(pointer::Event::WheelScrolled { delta }) => {
                let Some(cursor) = cursor.position_over(layout.bounds()) else {
                    return;
                };
                let Some(graph_cursor) = graph_cursor.position() else {
                    return;
                };
                let delta = match delta {
                    mouse::ScrollDelta::Lines { x: _, y } => *y,
                    mouse::ScrollDelta::Pixels { x: _, y } => *y / 30.0,
                };
                let new_scale = (state.view_scale * 1.1_f32.powf(delta)).clamp(0.1, 10.0);
                let origin = layout.position();

                state.view_scale = new_scale;
                state.view_translation = (cursor - origin) - (graph_cursor - origin) * new_scale;
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                physical_key,
                modifiers,
                repeat,
                ..
            }) => {
                if *repeat {
                    return;
                }
                let key::Physical::Code(key) = *physical_key else {
                    return;
                };

                // TODO: make them configurable
                match key {
                    key::Code::Delete => {
                        for node_id in state.selected_nodes.drain() {
                            shell.publish(GraphEditorEvent::Graph(
                                GraphEditorGraphMessage::NodeDeleteRequest(node_id),
                            ));
                        }
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    key::Code::KeyA if modifiers.contains(keyboard::Modifiers::SHIFT) => {
                        state.node_creation_menu.position = cursor.position();
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    key::Code::KeyF if modifiers.shift() && modifiers.alt() => {
                        shell.publish(GraphEditorEvent::Graph(GraphEditorGraphMessage::Format(
                            state.node_bounds.clone(),
                            state.selected_nodes.clone(),
                        )));
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    _ => {}
                }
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
        let inverse_view_transformation = state.view_transformation(layout.bounds()).inverse();
        let graph_cursor = cursor * inverse_view_transformation;
        let graph_viewport = *viewport * inverse_view_transformation;

        if matches!(state.interaction, InteractionState::NodeDragging { .. }) {
            mouse::Interaction::Grabbing
        } else {
            self.graph
                .nodes
                .values()
                .zip(&tree.children)
                .zip(layout.children())
                .map(|((child, tree), layout)| {
                    child.widget.as_widget().mouse_interaction(
                        tree,
                        layout,
                        graph_cursor,
                        &graph_viewport,
                        renderer,
                    )
                })
                .max()
                .unwrap_or_default()
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut GraphRenderer,
        theme: &iced_core::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let view_transformation = state.view_transformation(layout.bounds());
        let inverse_view_transformation = view_transformation.inverse();
        let graph_cursor = cursor * inverse_view_transformation;
        let Some(visible_bounds) = layout.bounds().intersection(viewport) else {
            return;
        };
        let graph_viewport = visible_bounds * inverse_view_transformation;
        renderer.fill_quad(
            Quad {
                bounds: visible_bounds,
                ..Default::default()
            },
            theme.palette().background.base.color,
        );

        let mut frame = Frame::with_bounds(renderer, graph_viewport);
        {
            let ink = theme.palette().background.base.text;
            let width = 1.0 / view_transformation.scale_factor();
            for (step, alpha) in [(20.0, 0.04), (100.0, 0.08)] {
                let stroke = Stroke {
                    style: ink.scale_alpha(alpha).into(),
                    width,
                    ..Default::default()
                };
                let start = (graph_viewport.x / step).floor() * step;
                let mut x = start;
                while x < graph_viewport.x + graph_viewport.width {
                    frame.stroke(
                        &geometry::Path::line(
                            Point::new(x, graph_viewport.y),
                            Point::new(x, graph_viewport.y + graph_viewport.height),
                        ),
                        stroke,
                    );
                    x += step;
                }
                let start = (graph_viewport.y / step).floor() * step;
                let mut y = start;
                while y < graph_viewport.y + graph_viewport.height {
                    frame.stroke(
                        &geometry::Path::line(
                            Point::new(graph_viewport.x, y),
                            Point::new(graph_viewport.x + graph_viewport.width, y),
                        ),
                        stroke,
                    );
                    y += step;
                }
            }
        }
        for (to, edge) in &self.graph.edges {
            let from_pos = state.slot_pins.get_output(&edge.from);
            let to_pos = state.slot_pins.get_input(to);
            if let (Some(from_pos), Some(to_pos)) = (from_pos, to_pos) {
                let from_color = themed_color(theme, edge.from_hue, edge.from_chroma);
                let to_color = themed_color(theme, edge.to_hue, edge.to_chroma);
                let style = edge_stroke_style(*from_pos, *to_pos, from_color, to_color);

                let dx = ((to_pos.x - from_pos.x).abs() * 0.6).clamp(45.0, 160.0);
                frame.stroke(
                    &geometry::Path::new(|path| {
                        path.move_to(*from_pos);
                        path.bezier_curve_to(
                            Point::new(from_pos.x + dx, from_pos.y),
                            Point::new(to_pos.x - dx, to_pos.y),
                            *to_pos,
                        );
                    }),
                    Stroke {
                        style,
                        width: 2.0,
                        ..Default::default()
                    },
                );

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

        renderer.with_layer(visible_bounds, |renderer| {
            renderer.with_transformation(view_transformation, |renderer| {
                renderer.draw_geometry(frame.into_geometry());
            });
        });

        renderer.with_layer(visible_bounds, |renderer| {
            renderer.with_transformation(view_transformation, |renderer| {
                for ((child, node_tree), node_layout) in self
                    .graph
                    .nodes
                    .values()
                    .zip(&tree.children)
                    .zip(layout.children())
                    .filter(|(_, layout)| layout.bounds().intersects(&graph_viewport))
                {
                    let node_bounds = node_layout.bounds();
                    let selected = state.selected_nodes.contains(&child.node_id);
                    let shadow_offset = if selected { 4.0 } else { 3.0 };
                    let shadow_alpha = if selected { 0.28 } else { 0.2 };
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle::new(
                                Point::new(
                                    node_bounds.x + shadow_offset,
                                    node_bounds.y + shadow_offset,
                                ),
                                node_bounds.size(),
                            ),
                            ..Default::default()
                        },
                        Color::BLACK.scale_alpha(shadow_alpha),
                    );
                    if selected {
                        renderer.fill_quad(
                            Quad {
                                bounds: node_bounds.expand(2.0),
                                border: Border::default()
                                    .width(2.0)
                                    .color(theme.palette().primary.base.color),
                                ..Default::default()
                            },
                            Color::TRANSPARENT,
                        );
                    }
                    child.widget.as_widget().draw(
                        node_tree,
                        renderer,
                        theme,
                        style,
                        node_layout,
                        graph_cursor,
                        &graph_viewport,
                    );
                    if self.graph.vert_in_loop.contains(&child.node_id) {
                        renderer.fill_quad(
                            Quad {
                                bounds: node_layout.bounds(),
                                ..Default::default()
                            },
                            Color::from_rgb8(255, 0, 0).scale_alpha(0.3),
                        );
                    }
                }
            });
        });

        if let (
            InteractionState::EdgeConnecting {
                resolved_source,
                hue,
                chroma,
            },
            Some(cursor_pos),
        ) = (&state.interaction, graph_cursor.position())
            && let Some(start_pos) = state.slot_pins.get(resolved_source)
        {
            let snapped = self.find_snap_slot(state, *resolved_source, cursor_pos);
            let end_pos = snapped.map_or(cursor_pos, |(_, pos)| pos);
            let source_color = themed_color(theme, *hue, *chroma);
            let snapped_color = snapped.and_then(|(snapped_id, _)| {
                self.graph
                    .slots
                    .get(&snapped_id)
                    .map(|slot| themed_color(theme, slot.hue, slot.chroma))
            });
            let (from_pos, to_pos, from_color, to_color) = match resolved_source {
                GraphSlotId::Output(_) => (
                    *start_pos,
                    end_pos,
                    source_color,
                    snapped_color.unwrap_or(source_color),
                ),
                GraphSlotId::Input(_) => (
                    end_pos,
                    *start_pos,
                    snapped_color.unwrap_or(source_color),
                    source_color,
                ),
            };

            let mut frame = Frame::with_bounds(renderer, graph_viewport);
            let dx = ((to_pos.x - from_pos.x).abs() * 0.6).clamp(45.0, 160.0);
            frame.stroke(
                &geometry::Path::new(|path| {
                    path.move_to(from_pos);
                    path.bezier_curve_to(
                        Point::new(from_pos.x + dx, from_pos.y),
                        Point::new(to_pos.x - dx, to_pos.y),
                        to_pos,
                    );
                }),
                Stroke {
                    style: edge_stroke_style(from_pos, to_pos, from_color, to_color),
                    width: 2.0,
                    ..Default::default()
                },
            );

            if let Some((_, snapped_pos)) = snapped {
                let highlight_color = snapped_color.unwrap_or(source_color);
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
                        style: highlight_color.into(),
                        width: 2.0,
                        ..Default::default()
                    },
                );
            }

            renderer.with_layer(visible_bounds, |renderer| {
                renderer.with_transformation(view_transformation, |renderer| {
                    renderer.draw_geometry(frame.into_geometry());
                });
            });
        };

        if let InteractionState::SelectionDragging { cursor_origin, .. } = &state.interaction {
            let Some(cursor_pos) = graph_cursor.position() else {
                return;
            };
            renderer.with_layer(visible_bounds, |renderer| {
                renderer.with_transformation(view_transformation, |renderer| {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle {
                                x: cursor_origin.x.min(cursor_pos.x),
                                y: cursor_origin.y.min(cursor_pos.y),
                                width: (cursor_origin.x - cursor_pos.x).abs(),
                                height: (cursor_origin.y - cursor_pos.y).abs(),
                            },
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
        let inverse_view_transformation = view_transformation.inverse();
        let graph_viewport = *viewport * inverse_view_transformation;

        // Menus inside nodes assume the viewport starts at (0, 0) when measuring the
        // space above/below themselves, so node overlays live in a viewport-relative
        // frame: the viewport origin is subtracted here and restored by
        // TransformedGraphOverlay after layout.
        let viewport_origin = Vector::new(graph_viewport.x, graph_viewport.y);
        for ((child, tree), layout) in self
            .graph
            .nodes
            .values_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            if let Some(overlay) = child.widget.as_widget_mut().overlay(
                tree,
                layout,
                renderer,
                &Rectangle::new(Point::ORIGIN, graph_viewport.size()),
                translation - viewport_origin,
            ) {
                return Some(overlay::Element::new(Box::new(
                    TransformedGraphOverlay::new(overlay, view_transformation, viewport_origin),
                )));
            }
        }

        let state = tree.state.downcast_mut::<State>();
        if let Some(menu_position) = state.node_creation_menu.position {
            let graph_origin = Vector::new(layout.position().x, layout.position().y);
            let graph_cursor = menu_position * inverse_view_transformation;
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
                &self.node_creation_menu_items,
                hovered,
                &|item| item.to_string(),
                move |name| {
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
                        name.node_title,
                        node_id,
                    ))
                },
                None,
                &self.node_creation_menu_class,
            )
            .width(200.0)
            .padding(2);

            return Some(overlay::Element::new(Box::new(NodeCreationMenuOverlay {
                content: menu.overlay(menu_position, *viewport, 0.0, Length::Shrink),
                position,
            })));
        }

        None
    }
}

impl<'a> From<GraphEditorView<'a>> for Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer> {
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

impl<'a> TransformedGraphOverlay<'a> {
    fn new(
        content: overlay::Element<'a, GraphEditorEvent, GraphTheme, GraphRenderer>,
        transformation: Transformation,
        origin: Vector,
    ) -> Self {
        Self {
            content,
            transformation,
            origin,
        }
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
        self.content.as_overlay_mut().operate(
            layout.children().next().unwrap_or(layout),
            renderer,
            operation,
        );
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
            layout.children().next().unwrap_or(layout),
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
            layout.children().next().unwrap_or(layout),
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
                layout.children().next().unwrap_or(layout),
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
            .overlay(layout.children().next().unwrap_or(layout), renderer)
            .map(|overlay| {
                overlay::Element::new(Box::new(TransformedGraphOverlay::new(
                    overlay,
                    transformation,
                    Vector::ZERO,
                )))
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
            view_translation: Default::default(),
            view_scale: 1.0,
            keyboard_modifiers: Default::default(),
            node_creation_menu: Default::default(),
            last_click_on_node: Default::default(),
            selected_nodes: Default::default(),
            interaction: Default::default(),
            node_bounds: Default::default(),
            slot_pins: Default::default(),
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
    EdgeConnecting {
        resolved_source: GraphSlotId,
        hue: f32,
        chroma: f32,
    },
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

fn edge_snap_radius(view_scale: f32) -> f32 {
    // Keep a consistent screen-space snap feel while never shrinking below the pin size at high zoom.
    (EDGE_SNAP_RADIUS / view_scale).max(SLOT_PIN_PRESS_RADIUS)
}

fn find_nearest_connectable_slot(
    slot_pins: impl IntoIterator<Item = (GraphSlotId, Point)>,
    source: GraphSlotId,
    cursor: Point,
    snap_radius: f32,
    can_connect: impl Fn(GraphOutputSlotId, GraphInputSlotId) -> bool,
) -> Option<(GraphSlotId, Point)> {
    slot_pins
        .into_iter()
        .filter_map(|(slot_id, slot_pos)| {
            let compatible = match (source, slot_id) {
                (GraphSlotId::Output(from), GraphSlotId::Input(to))
                | (GraphSlotId::Input(to), GraphSlotId::Output(from)) => can_connect(from, to),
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
