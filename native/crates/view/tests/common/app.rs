//! The app itself for a recorded run, and what is kept of its spaces.
#![allow(dead_code, reason = "each test uses its part")]

use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use serde_json::{Value, json};
use snowdrop_app::connections::{Connection, Environment, Opened};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::archive::Archive;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::Result;
use snowdrop_core::records::{MemoryRecords, Schema, load};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::stores::spaces::{RailEntry, Space, SpaceId, SpacesSchema};
use snowdrop_core::testing::{FakeBackend, MemoryConfig, TestRuntime};
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_history::History;

use super::me;

struct Fake(Rc<FakeBackend>);

impl Connection for Fake {
    fn kind(&self) -> &'static str {
        "fake"
    }

    fn label(&self) -> &'static str {
        ""
    }

    fn description(&self) -> &'static str {
        ""
    }

    fn open(&self, _: Environment) -> Result<Opened> {
        Ok(Opened {
            backend: Rc::clone(&self.0) as _,
            history: History::in_memory()?,
            after_connect: None,
        })
    }
}

struct Silent;

impl Desktop for Silent {
    fn show(&self, _: &str, _: &str, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(true))
    }

    fn close(&self, _: &str) {}
}

/// The app with these spaces, connected to a backend that can do these things.
pub fn app_of(
    time: &TestRuntime,
    spaces: &Value,
    features: impl IntoIterator<Item = Feature>,
) -> (Rc<Snowdrop>, Rc<FakeBackend>) {
    app_with(time, spaces, features, None)
}

/// The same, where links are looked up like this.
pub fn app_with(
    time: &TestRuntime,
    spaces: &Value,
    features: impl IntoIterator<Item = Feature>,
    link_previews: Option<Rc<dyn LinkPreviews>>,
) -> (Rc<Snowdrop>, Rc<FakeBackend>) {
    app_on(time, spaces, features, |parts| {
        parts.link_previews = link_previews;
    })
}

/// The same, with other parts.
pub fn app_on(
    time: &TestRuntime,
    spaces: &Value,
    features: impl IntoIterator<Item = Feature>,
    change: impl FnOnce(&mut Parts),
) -> (Rc<Snowdrop>, Rc<FakeBackend>) {
    let backend = FakeBackend::new(me(), features);
    let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(Fake(Rc::clone(&backend)))]);
    let mut parts = Parts {
        archive: |history| Ok(Archive::here(history)),
        ..Parts::new(
            time.runtime.clone(),
            Rc::new(MemoryRecords::default()),
            Some(Rc::new(MemoryConfig::default())),
            connections,
            Rc::new(Silent),
        )
    };
    change(&mut parts);
    let app = Snowdrop::new(parts).expect("everything is in place");
    let record = json!({ "v": SpacesSchema.version(), "data": spaces });
    let records = MemoryRecords::from([(SpacesSchema.key(), record.to_string().as_str())]);
    app.spaces
        .update(|s| s.replace(load(&records, &SpacesSchema).data));
    app.stores.session.update(|session| {
        session.me = Some(me());
        session.set_link(ConnectionStatus::Online);
        session.mark_synced();
    });
    (Rc::new(app), backend)
}

pub fn space(space: &Space) -> Value {
    let categories = space.categories.iter().map(|category| {
        json!({
            "id": category.id.as_str(),
            "name": category.name,
            "collapsed": category.collapsed,
            "conversationIds": category.chats,
        })
    });
    let mut value = json!({
        "id": space.id.as_str(),
        "name": space.name,
        "hue": space.hue.get(),
        "muted": space.muted,
        "categories": categories.collect::<Vec<_>>(),
    });
    if let Some(emoji) = &space.emoji {
        value["emoji"] = json!(emoji);
    }
    value
}

pub fn rail(app: &Snowdrop) -> Value {
    let spaces = app.spaces.get();
    let rail = spaces.data().rail().iter().map(|entry| match entry {
        RailEntry::Space(id) => json!({ "type": "space", "id": id.as_str() }),
        RailEntry::Folder(folder) => {
            let mut value = json!({
                "type": "folder",
                "id": folder.id.as_str(),
                "name": folder.name,
                "collapsed": folder.collapsed,
                "spaceIds": folder.spaces.iter().map(SpaceId::as_str).collect::<Vec<_>>(),
            });
            if let Some(hue) = folder.hue {
                value["hue"] = json!(hue.get());
            }
            value
        }
    });
    rail.collect()
}

/// signal-cli in the list of connections. It is never opened.
pub struct Unopened;

impl Connection for Unopened {
    fn kind(&self) -> &'static str {
        "signal-cli"
    }

    fn label(&self) -> &'static str {
        "signal-cli"
    }

    fn description(&self) -> &'static str {
        ""
    }

    fn open(&self, _: Environment) -> Result<Opened> {
        unreachable!("the tests run on the other one")
    }
}

/// The first of others, among more.
pub struct Also(pub Rc<[Box<dyn Connection>]>);

impl Connection for Also {
    fn kind(&self) -> &'static str {
        self.0[0].kind()
    }

    fn label(&self) -> &'static str {
        self.0[0].label()
    }

    fn description(&self) -> &'static str {
        self.0[0].description()
    }

    fn open(&self, environment: Environment) -> Result<Opened> {
        self.0[0].open(environment)
    }
}
