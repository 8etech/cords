//! Shared display ordering. No permissions or channel metadata live here.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const FEATURE: &str = "channel-layout-v1";
pub const MAX_GROUPS: usize = 100;
pub const MAX_ROUTES: usize = 1000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub revision: u64,
    pub manage: bool,
    pub groups: Vec<Group>,
    pub loose: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub routes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub revision: u64,
    pub change: Change,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Create {
        name: String,
    },
    Rename {
        group: String,
        name: String,
    },
    Remove {
        group: String,
    },
    Order {
        group: String,
        before: Option<String>,
    },
    Move {
        route: String,
        group: Option<String>,
        before: Option<String>,
    },
}

fn label(value: &str) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.chars().count() <= 60
        && !value.chars().any(char::is_control)
}
fn key(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.is_ascii() && !value.contains('/')
}

impl Layout {
    pub fn routes(&self) -> impl Iterator<Item = &String> {
        self.loose
            .iter()
            .chain(self.groups.iter().flat_map(|g| &g.routes))
    }
    #[must_use]
    pub fn valid(&self) -> bool {
        let mut groups = BTreeSet::new();
        let mut routes = BTreeSet::new();
        self.groups.len() <= MAX_GROUPS
            && self
                .groups
                .iter()
                .all(|g| key(&g.id) && groups.insert(&g.id) && label(&g.name))
            && self.routes().all(|id| key(id) && routes.insert(id))
            && routes.len() <= MAX_ROUTES
    }
    /// Apply on a copy. Invalid placement must never remove the source.
    pub fn changed(&self, change: Change, new_id: String) -> Option<Self> {
        let mut next = self.clone();
        let groups = &mut next.groups;
        match change {
            Change::Create { name } => groups.push(Group {
                id: new_id,
                name,
                routes: Vec::new(),
            }),
            Change::Rename { group, name } => {
                groups.iter_mut().find(|g| g.id == group)?.name = name
            }
            Change::Remove { group } => {
                let i = groups.iter().position(|g| g.id == group)?;
                next.loose.extend(groups.remove(i).routes);
            }
            Change::Order { group, before } => {
                let i = groups.iter().position(|g| g.id == group)?;
                let item = groups.remove(i);
                let at = match before {
                    Some(id) => groups.iter().position(|g| g.id == id)?,
                    None => groups.len(),
                };
                groups.insert(at, item);
            }
            Change::Move {
                route,
                group,
                before,
            } => {
                for list in groups
                    .iter_mut()
                    .map(|g| &mut g.routes)
                    .chain(std::iter::once(&mut next.loose))
                {
                    list.retain(|id| id != &route);
                }
                let list = match group {
                    Some(group) => &mut groups.iter_mut().find(|g| g.id == group)?.routes,
                    None => &mut next.loose,
                };
                let at = match before {
                    Some(id) => list.iter().position(|current| current == &id)?,
                    None => list.len(),
                };
                list.insert(at, route);
            }
        }
        next.revision = next.revision.checked_add(1)?;
        next.valid().then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_is_atomic_and_deletion_preserves_order() {
        let layout = Layout {
            loose: vec!["one".into(), "two".into()],
            ..Layout::default()
        };
        let add = |name: &str| Change::Create { name: name.into() };
        assert!(layout.changed(add(" "), "a".into()).is_none());
        let layout = layout
            .changed(add("A"), "a".into())
            .unwrap()
            .changed(add("B"), "b".into())
            .unwrap();
        let layout = layout
            .changed(
                Change::Order {
                    group: "b".into(),
                    before: Some("a".into()),
                },
                String::new(),
            )
            .unwrap();
        assert_eq!(layout.groups[0].id, "b");
        let place = |id: &str, before: Option<&str>| Change::Move {
            route: id.into(),
            group: Some("b".into()),
            before: before.map(String::from),
        };
        assert!(
            layout
                .changed(place("one", Some("absent")), String::new())
                .is_none()
        );
        assert_eq!(layout.loose.len(), 2);
        let layout = layout
            .changed(place("two", None), String::new())
            .unwrap()
            .changed(place("one", None), String::new())
            .unwrap();
        let layout = layout
            .changed(Change::Remove { group: "b".into() }, String::new())
            .unwrap();
        assert_eq!(layout.loose, ["two", "one"]);
        assert_eq!(layout.revision, 6);
        assert!(layout.valid());
    }
}
