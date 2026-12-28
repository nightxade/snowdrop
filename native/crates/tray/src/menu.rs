//! The menu of the icon, as the tray asks for it (`com.canonical.dbusmenu`).

#![allow(
    clippy::needless_pass_by_value,
    clippy::used_underscore_binding,
    reason = "as D-Bus hands them over, and its macro takes them"
)]

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use zbus::interface;
use zbus::zvariant::{Type, Value};

use crate::Wish;
use crate::linux::Tell;

/// The whole menu is under this one.
const ROOT: i32 = 0;
/// It never changes.
const REVISION: u32 = 1;

struct Entry {
    id: i32,
    /// `None` is a line between two groups.
    does: Option<(&'static str, Wish)>,
}

const ENTRIES: [Entry; 4] = [
    Entry {
        id: 1,
        does: Some(("Show Snowdrop", Wish::Show)),
    },
    Entry {
        id: 2,
        does: Some(("Mark all as read", Wish::MarkAllRead)),
    },
    Entry { id: 3, does: None },
    Entry {
        id: 4,
        does: Some(("Quit Snowdrop", Wish::Quit)),
    },
];

type Properties = HashMap<&'static str, Value<'static>>;

/// What is under one entry, which the protocol wraps up again at each level.
#[derive(Serialize, Type)]
struct Layout {
    id: i32,
    properties: Properties,
    children: Vec<Value<'static>>,
}

fn properties(id: i32) -> Option<Properties> {
    if id == ROOT {
        return Some(HashMap::from([("children-display", "submenu".into())]));
    }
    let entry = ENTRIES.iter().find(|entry| entry.id == id)?;
    Some(HashMap::from([match entry.does {
        Some((label, _)) => ("label", label.into()),
        None => ("type", "separator".into()),
    }]))
}

/// Tells what a chosen entry stands for.
pub struct Menu(pub Arc<Tell>);

impl Menu {
    fn chosen(&self, id: i32, event: &str) {
        let entry = ENTRIES.iter().find(|entry| entry.id == id);
        if event == "clicked"
            && let Some((_, wish)) = entry.and_then(|entry| entry.does)
        {
            (self.0)(wish);
        }
    }
}

#[interface(name = "com.canonical.dbusmenu")]
#[allow(clippy::unused_self, reason = "as D-Bus calls them")]
impl Menu {
    fn get_layout(&self, parent: i32, depth: i32, _wanted: Vec<String>) -> (u32, Layout) {
        let children = if parent == ROOT && depth != 0 {
            let ids = ENTRIES.iter().map(|entry| entry.id);
            let below = ids.filter_map(|id| Some((id, properties(id)?, Vec::<Value<'_>>::new())));
            below.map(Value::new).collect()
        } else {
            Vec::new()
        };
        let layout = Layout {
            id: parent,
            properties: properties(parent).unwrap_or_default(),
            children,
        };
        (REVISION, layout)
    }

    fn get_group_properties(&self, ids: Vec<i32>, _wanted: Vec<String>) -> Vec<(i32, Properties)> {
        let ids = if ids.is_empty() {
            ENTRIES.iter().map(|entry| entry.id).collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| Some((id, properties(id)?)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<Value<'static>> {
        properties(id)
            .and_then(|mut all| all.remove(name))
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("there is no such thing".to_owned()))
    }

    #[allow(clippy::needless_pass_by_value, reason = "as D-Bus hands them over")]
    fn event(&self, id: i32, event: &str, _data: Value<'_>, _time: u32) {
        self.chosen(id, event);
    }

    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
        for (id, event, ..) in &events {
            self.chosen(*id, event);
        }
        Vec::new()
    }

    /// Whether it is different from before.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}
