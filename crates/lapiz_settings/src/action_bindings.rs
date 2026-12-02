use iced_core::{Element, Length, Theme, alignment, keyboard::Modifiers};
use lapiz_actions::{
    ActionFunctionRegistry, ActionId,
    manifest::{ActionCollection, GlobalActionBindings},
};
use lapiz_assets::AssetAppExt as _;
use lapiz_filter::asset::FilterPreset;
use lapiz_i18n::t;
use lapiz_input::key::KeySequence;
use lapiz_runtime::{Renderer, global::Globals};
use lapiz_utils::log_err::LogErr as _;
use lapiz_widgets::{column, container, context_menu, kbd, label, menu, row, scrollable};

#[derive(Clone)]
pub enum ActionBindingsMessage {
    RebindAction(ActionId, KeySequence),
    UnbindAction(ActionId),
    RefreshFilters,
}

#[derive(Default)]
pub struct ActionBindingsPage {
    filters: Vec<(ActionId, String)>,
}

struct BindingRow {
    action_id: ActionId,
    display_name: String,
    shortcut: Option<KeySequence>,
}

impl ActionBindingsPage {
    pub fn new(globals: &Globals) -> Self {
        let mut page = Self::default();
        page.refresh_filters(globals);
        page
    }

    pub fn refresh_filters(&mut self, globals: &Globals) {
        let Ok(handles) = globals
            .assets()
            .all_handles_of::<FilterPreset>()
            .logged_err()
        else {
            return;
        };

        self.filters = handles
            .into_iter()
            .map(|handle| {
                let id = handle.id();
                let name = handle
                    .get()
                    .map(|filter| filter.metadata.name.clone())
                    .unwrap_or_else(|_| id.to_string());
                (ActionId::for_filter_preset(id.into_untyped()), name)
            })
            .collect();
    }

    fn collect_rows(
        &self,
        action_ids: impl IntoIterator<Item = ActionId>,
        collection: &ActionCollection,
    ) -> Vec<BindingRow> {
        let mut entries = action_ids
            .into_iter()
            .map(|action_id| {
                let display_name = t!(&action_id);
                let shortcut = collection.shortcut_for(&action_id);
                BindingRow {
                    action_id,
                    display_name,
                    shortcut,
                }
            })
            .collect::<Vec<_>>();

        entries.extend(self.filters.iter().map(|(action_id, name)| BindingRow {
            action_id: action_id.clone(),
            display_name: name.clone(),
            shortcut: collection.shortcut_for(action_id),
        }));

        entries.sort_by(|a, b| {
            a.display_name
                .cmp(&b.display_name)
                .then_with(|| a.action_id.0.cmp(&b.action_id.0))
        });

        entries
    }

    pub fn view(&self, globals: &Globals) -> Element<'_, ActionBindingsMessage, Theme, Renderer> {
        let bindings = globals.global::<GlobalActionBindings>();
        let registry = globals.global::<ActionFunctionRegistry>();
        let manifest = bindings.manifest();
        let collection = bindings.collection();
        let entries = self.collect_rows(registry.action_ids().cloned(), collection);

        let rows = entries.into_iter().map(|entry| {
            let manifest = manifest.clone();
            let original = entry.shortcut;
            let action_id = entry.action_id.clone();
            let keys = kbd(original.unwrap_or(KeySequence {
                key: None,
                modifiers: Modifiers::empty(),
            }))
            .placeholder(t!("settings_record_tool_shortcut"))
            .listenable()
            .check_conflict(move |keys| original != Some(keys) && manifest.binding_count(keys) != 0)
            .on_confirm(move |keys| ActionBindingsMessage::RebindAction(action_id.clone(), keys));

            let content = row![
                label(entry.display_name)
                    .width(Length::Fill)
                    .height(24)
                    .align_y(alignment::Vertical::Center),
                row![keys].width(240)
            ]
            .width(Length::Fill)
            .gap(12);

            let menu = menu().item(
                t!("settings_delete_tool_binding"),
                None,
                ActionBindingsMessage::UnbindAction(entry.action_id),
            );
            context_menu(content, menu).into()
        });

        container(
            scrollable(column(rows).width(Length::Fill).gap(6).padding(12))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(8)
        .into()
    }

    pub fn update(&mut self, message: ActionBindingsMessage, globals: &mut Globals) {
        match message {
            ActionBindingsMessage::RebindAction(action_id, shortcut) => {
                globals
                    .global_mut::<GlobalActionBindings>()
                    .rebind(&action_id, shortcut)
                    .log_err();
            }
            ActionBindingsMessage::UnbindAction(action_id) => {
                globals
                    .global_mut::<GlobalActionBindings>()
                    .unbind(&action_id)
                    .log_err();
            }
            ActionBindingsMessage::RefreshFilters => {
                self.refresh_filters(globals);
            }
        }
    }
}
