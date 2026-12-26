//! What the app shows and stores, by names that the recording has too.

use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::stores::ui::{Modal, Place, ToastKind};

use super::kebab;
use crate::common::Disk;

type State = Vec<(String, Value)>;

pub fn of(app: &Snowdrop, disk: &Disk) -> State {
    let mut out = Vec::new();
    let mut put = |key: String, value: Value| out.push((key, value));
    let stores = &app.stores;
    session(stores, &mut put);
    chats(stores, &mut put);
    people(stores, &mut put);
    screen(stores, &mut put);
    commands(app, &mut put);
    stored(disk, &mut put);
    out
}

type Put<'a> = &'a mut dyn FnMut(String, Value);

fn session(stores: &Stores, put: Put<'_>) {
    let session = stores.session.get();
    put(
        "session".to_owned(),
        json!({
            "phase": kebab(&format!("{:?}", session.phase())),
            "link": session.link(),
            "error": session.error().map(|e| e.kind),
            "retrying": session.retrying,
            "catchingUp": session.is_catching_up(),
            "released": session.held_released(),
            "me": session.me,
        }),
    );
}

fn chats(stores: &Stores, put: Put<'_>) {
    let conversations = stores.conversations.get();
    let messages = stores.messages.get();
    let typing = stores.typing.get();
    for conversation in conversations.all() {
        let chat = &conversation.id;
        put(format!("chat/{chat}"), json!(**conversation));
        let unread = conversations.unread(chat);
        if unread.count > 0 || unread.mentions > 0 {
            put(
                format!("unread/{chat}"),
                json!([unread.count, unread.mentions]),
            );
        }
        if let Some(seq) = conversations.read_cursor(chat) {
            put(format!("cursor/{chat}"), json!(seq));
        }
        if let Some(message) = conversations.last_message(chat) {
            put(format!("preview/{chat}"), json!(**message));
        }
        if let Some(window) = messages.window(chat) {
            let ids: Vec<_> = window.messages().iter().map(|m| &m.id).collect();
            let flags = [
                window.has_more_before,
                window.has_more_after,
                window.at_present,
                window.loading,
                window.loaded,
            ];
            put(
                format!("window/{chat}"),
                json!({ "ids": ids, "flags": flags }),
            );
            for message in window.messages() {
                put(format!("message/{}", message.id), json!(**message));
            }
        }
        let who = typing.who(chat);
        if !who.is_empty() {
            put(format!("typing/{chat}"), json!(who));
        }
    }
    let mut gone = messages.gone().to_vec();
    gone.sort();
    put("gone".to_owned(), json!(gone));
}

fn people(stores: &Stores, put: Put<'_>) {
    let identities = stores.identities.get();
    for contact in stores.contacts.get().all() {
        put(format!("contact/{}", contact.id), json!(**contact));
        match identities.trust(&contact.id) {
            None => {}
            Some(KnownTrust::NoKey) => put(format!("trust/{}", contact.id), Value::Null),
            Some(KnownTrust::Key(trust)) => put(
                format!("trust/{}", contact.id),
                json!(kebab(&format!("{trust:?}"))),
            ),
        }
    }
}

fn screen(stores: &Stores, put: Put<'_>) {
    let ui = stores.ui.get();
    put("selected".to_owned(), json!(ui.selected()));
    let place = match ui.place() {
        Place::Home => "home",
        Place::Space(id) => id.as_str(),
    };
    put("place".to_owned(), json!(place));
    put("memberList".to_owned(), json!(ui.member_list_open()));
    let modal = ui.modal().map(|modal| match modal {
        Modal::SafetyNumberChange { .. } => json!(["safetyNumberChange", null]),
        Modal::Switcher { query } => json!(["switcher", query]),
        Modal::Settings { page } => json!(["settings", page]),
        Modal::SearchAll => json!(["searchAll", null]),
        Modal::NewMessage => json!(["newMessage", null]),
        Modal::Shortcuts => json!(["shortcuts", null]),
        Modal::CreateSpace { .. } => json!(["createSpace", null]),
        Modal::SignOut => json!(["signOut", null]),
        _ => json!("one that no story opens"),
    });
    put("modal".to_owned(), json!(modal));
    let settings = stores.settings.get();
    let look = &settings.appearance;
    let look = json!({
        "themeId": look.theme_id,
        "shell": kebab(&format!("{:?}", look.shell)),
        "zoom": format!("{:.0}", look.zoom * 100.0),
        "notifications": settings.notifications.enabled,
    });
    put("look".to_owned(), look);
    let toasts = ui.toasts().iter().map(|toast| {
        let kind = match toast.kind {
            ToastKind::Info => "info",
            ToastKind::Success => "success",
            ToastKind::Error => "error",
        };
        json!([kind, toast.message])
    });
    put("toasts".to_owned(), toasts.collect());
}

fn commands(app: &Snowdrop, put: Put<'_>) {
    for command in app.commands.all() {
        let written = json!({
            "title": command.title,
            "category": command.category,
            "keybind": command.keybind,
            "aliases": command.aliases,
            "inInputs": command.allow_in_inputs,
            "global": command.global,
            "hidden": command.hidden,
            "enabled": command.is_enabled(),
        });
        put(format!("command/{}", command.id), written);
    }
}

fn stored(disk: &Disk, put: Put<'_>) {
    for (key, text) in &*disk.records.borrow() {
        if key == "snowdrop.settings" {
            continue;
        }
        let value: Value = serde_json::from_str(text).expect("records are JSON");
        match value.get("data").and_then(Value::as_object) {
            None => put(format!("disk/{key}"), value),
            Some(fields) => {
                for (field, value) in fields {
                    put(format!("disk/{key}/{field}"), value.clone());
                }
            }
        }
    }
}
