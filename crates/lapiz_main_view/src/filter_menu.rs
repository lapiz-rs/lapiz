use std::collections::{HashMap, HashSet};

use anyhow::Result;
use lapiz_actions::{ActionId, manifest::ActionCollection};
use lapiz_assets::{
    asset::{Asset as _, AssetId},
    index_db::UntypedAssetFilter,
    store::AssetRegistry,
    tag::TagId,
};
use lapiz_filter::asset::FilterPreset;
use lapiz_widgets::{menu, menu::Menu};

use crate::MenuBarMessage;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FilterMenuEntry {
    pub id: AssetId<FilterPreset>,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FilterTagGroup {
    pub tag: TagId,
    pub name: String,
    pub children: Vec<FilterTagGroup>,
    pub filters: Vec<FilterMenuEntry>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct FilterMenuTree {
    pub tags: Vec<FilterTagGroup>,
    pub untagged: Vec<FilterMenuEntry>,
}

impl FilterMenuTree {
    pub(crate) fn read(assets: &AssetRegistry) -> Result<Self> {
        let mut filters = assets
            .all_handles_of::<FilterPreset>()?
            .into_iter()
            .map(|handle| {
                let id = handle.id();
                let name = handle
                    .get()
                    .map(|filter| filter.metadata.name.clone())
                    .unwrap_or_else(|_| id.to_string());
                FilterMenuEntry { id, name }
            })
            .collect::<Vec<_>>();
        filters.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then(a.id.into_untyped().cmp(&b.id.into_untyped()))
        });

        let filters_by_id = filters
            .iter()
            .map(|entry| (entry.id.into_untyped(), entry.clone()))
            .collect::<HashMap<_, _>>();

        let db = assets.index_db();
        let all_tags = assets.all_tags()?;
        let type_tag_id = all_tags
            .iter()
            .find(|tag| {
                tag.is_type_tag() && tag.asset_ty.as_deref() == Some(FilterPreset::TYPE_NAME)
            })
            .map(|tag| tag.id);

        let non_type_tags = all_tags
            .into_iter()
            .filter(|tag| !tag.is_type_tag())
            .collect::<Vec<_>>();
        let tag_order = non_type_tags.iter().map(|tag| tag.id).collect::<Vec<_>>();
        let names = non_type_tags
            .iter()
            .map(|tag| (tag.id, tag.name.clone()))
            .collect::<HashMap<_, _>>();

        let mut members = HashMap::with_capacity(non_type_tags.len());
        let mut children = HashMap::with_capacity(non_type_tags.len());
        for tag in &non_type_tags {
            let direct_filters = db
                .get_assets(UntypedAssetFilter {
                    ty: Some(FilterPreset::TYPE_NAME.to_string()),
                    tag: Some(tag.id),
                    ..Default::default()
                })?
                .into_iter()
                .filter_map(|metadata| filters_by_id.get(&metadata.asset_id).cloned())
                .collect::<Vec<_>>();
            members.insert(tag.id, direct_filters);

            let child_ids = db
                .get_child_tags(&tag.id)?
                .into_iter()
                .filter(|child| names.contains_key(&child.id))
                .map(|child| child.id)
                .collect::<Vec<_>>();
            children.insert(tag.id, child_ids);
        }

        let preferred_roots = match type_tag_id {
            Some(type_tag_id) => db
                .get_child_tags(&type_tag_id)?
                .into_iter()
                .map(|tag| tag.id)
                .collect(),
            None => Vec::new(),
        };

        Ok(Self::from_parts(
            filters,
            &tag_order,
            &preferred_roots,
            &names,
            &children,
            &members,
        ))
    }

    fn from_parts(
        filters: Vec<FilterMenuEntry>,
        tag_order: &[TagId],
        preferred_roots: &[TagId],
        names: &HashMap<TagId, String>,
        children: &HashMap<TagId, Vec<TagId>>,
        members: &HashMap<TagId, Vec<FilterMenuEntry>>,
    ) -> Self {
        let mut tagged = HashSet::new();
        for entries in members.values() {
            for entry in entries {
                tagged.insert(entry.id.into_untyped());
            }
        }

        let nested = children.values().flatten().copied().collect::<HashSet<_>>();

        let mut seen_roots = HashSet::new();
        let mut root_ids = Vec::new();
        for &id in preferred_roots.iter().chain(tag_order.iter()) {
            if names.contains_key(&id) && !nested.contains(&id) && seen_roots.insert(id) {
                root_ids.push(id);
            }
        }

        let mut visiting = HashSet::new();
        let tags = root_ids
            .into_iter()
            .filter_map(|id| FilterTagGroup::from_tag(id, names, children, members, &mut visiting))
            .collect();

        let untagged = filters
            .into_iter()
            .filter(|entry| !tagged.contains(&entry.id.into_untyped()))
            .collect();

        Self { tags, untagged }
    }

    pub(crate) fn build_menu(
        &self,
        collection: &ActionCollection,
    ) -> Menu<'static, MenuBarMessage> {
        fn add_filter_item(
            menu: Menu<'static, MenuBarMessage>,
            filter: &FilterMenuEntry,
            collection: &ActionCollection,
        ) -> Menu<'static, MenuBarMessage> {
            let action_id = ActionId::for_filter_preset(filter.id.into_untyped());
            let shortcut = collection
                .shortcut_for(&action_id)
                .map(|shortcut| shortcut.to_string());
            menu.item(
                filter.name.clone(),
                shortcut.as_deref(),
                MenuBarMessage::OpenFilter(filter.id),
            )
        }

        fn build_tag_submenu(
            group: &FilterTagGroup,
            collection: &ActionCollection,
        ) -> Menu<'static, MenuBarMessage> {
            let mut submenu = menu().min_width(220.0);
            for child in &group.children {
                submenu = submenu.submenu(child.name.clone(), build_tag_submenu(child, collection));
            }
            for filter in &group.filters {
                submenu = add_filter_item(submenu, filter, collection);
            }
            submenu
        }

        let mut filter_menu = menu().min_width(236.0);
        for group in &self.tags {
            filter_menu =
                filter_menu.submenu(group.name.clone(), build_tag_submenu(group, collection));
        }
        for filter in &self.untagged {
            filter_menu = add_filter_item(filter_menu, filter, collection);
        }
        filter_menu
    }
}

impl FilterTagGroup {
    fn from_tag(
        tag: TagId,
        names: &HashMap<TagId, String>,
        children: &HashMap<TagId, Vec<TagId>>,
        members: &HashMap<TagId, Vec<FilterMenuEntry>>,
        visiting: &mut HashSet<TagId>,
    ) -> Option<Self> {
        if !visiting.insert(tag) {
            return None;
        }

        let subgroups = children
            .get(&tag)
            .into_iter()
            .flatten()
            .filter_map(|&id| Self::from_tag(id, names, children, members, visiting))
            .collect::<Vec<_>>();

        visiting.remove(&tag);

        let filters = members.get(&tag).map_or(&[][..], Vec::as_slice);
        if filters.is_empty() && subgroups.is_empty() {
            return None;
        }

        Some(Self {
            tag,
            name: names[&tag].clone(),
            children: subgroups,
            filters: filters.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use lapiz_assets::{asset::AssetId, tag::TagId};
    use uuid::Uuid;

    use crate::filter_menu::{FilterMenuEntry, FilterMenuTree, FilterTagGroup};

    fn filter_entry(id: u128, name: &str) -> FilterMenuEntry {
        FilterMenuEntry {
            id: AssetId::new(Uuid::from_u128(id)),
            name: name.to_string(),
        }
    }

    fn tag_id(id: u128) -> TagId {
        TagId::new(Uuid::from_u128(id))
    }

    #[test]
    fn groups_nested_tags_omits_empty_and_appends_untagged() {
        let blur = filter_entry(1, "Box Blur");
        let gaussian = filter_entry(2, "Gaussian Blur");
        let invert = filter_entry(3, "Invert");
        let standalone = filter_entry(4, "Standalone");

        let root_effects = tag_id(10);
        let child_blur = tag_id(11);
        let empty_tag = tag_id(12);
        let other_root = tag_id(13);

        let names = HashMap::from([
            (root_effects, "Effects".to_string()),
            (child_blur, "Blur".to_string()),
            (empty_tag, "Empty".to_string()),
            (other_root, "Color".to_string()),
        ]);
        let children = HashMap::from([
            (root_effects, vec![child_blur, empty_tag]),
            (child_blur, vec![]),
            (empty_tag, vec![]),
            (other_root, vec![]),
        ]);
        let members = HashMap::from([
            (root_effects, vec![]),
            (child_blur, vec![gaussian.clone(), blur.clone()]),
            (empty_tag, vec![]),
            (other_root, vec![invert.clone()]),
        ]);

        let tree = FilterMenuTree::from_parts(
            vec![
                blur.clone(),
                gaussian.clone(),
                invert.clone(),
                standalone.clone(),
            ],
            &[other_root, empty_tag, root_effects, child_blur],
            &[root_effects],
            &names,
            &children,
            &members,
        );

        assert_eq!(
            tree,
            FilterMenuTree {
                tags: vec![
                    FilterTagGroup {
                        tag: root_effects,
                        name: "Effects".to_string(),
                        children: vec![FilterTagGroup {
                            tag: child_blur,
                            name: "Blur".to_string(),
                            children: vec![],
                            filters: vec![gaussian, blur],
                        }],
                        filters: vec![],
                    },
                    FilterTagGroup {
                        tag: other_root,
                        name: "Color".to_string(),
                        children: vec![],
                        filters: vec![invert],
                    },
                ],
                untagged: vec![standalone],
            }
        );
    }

    #[test]
    fn filter_in_multiple_tags_is_not_duplicated_into_untagged() {
        let shared = filter_entry(1, "Shared");
        let tag_a = tag_id(10);
        let tag_b = tag_id(11);

        let names = HashMap::from([(tag_a, "A".to_string()), (tag_b, "B".to_string())]);
        let children = HashMap::from([(tag_a, vec![]), (tag_b, vec![])]);
        let members = HashMap::from([(tag_a, vec![shared.clone()]), (tag_b, vec![shared.clone()])]);

        let tree = FilterMenuTree::from_parts(
            vec![shared.clone()],
            &[tag_a, tag_b],
            &[],
            &names,
            &children,
            &members,
        );

        assert_eq!(tree.tags.len(), 2);
        assert_eq!(tree.tags[0].filters, vec![shared.clone()]);
        assert_eq!(tree.tags[1].filters, vec![shared]);
        assert!(tree.untagged.is_empty());
    }
}
