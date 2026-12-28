//! What the plugins that are switched on put on a message and offer for it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::NOW;
use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::records::Json;
use snowdrop_core::testing::{TestRuntime, contact};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_plugins::ToolKind;
use snowdrop_theme::engine::Shell;
use snowdrop_view::menu::{Choice, Entry, message_menu};
use snowdrop_view::{BesideKind, HoverBar, MessageRow, OpenChat, Said};

const MINUTE: i64 = 60_000;

struct Here {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    id: MessageId,
}

impl Here {
    /// A message of three minutes ago, from Ana.
    fn new(body: &str) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let chat = ConversationId::direct(&"ana".into());
        let message = Message {
            body: body.to_owned(),
            ..Message::new(chat.clone(), "ana".into(), NOW - 3 * MINUTE)
        };
        let id = message.id.clone();
        let stores = &app.stores;
        stores
            .session
            .update(|session| session.me = Some(contact("me")));
        stores.messages.update(|messages| {
            messages.replace_window(&chat, vec![message], false, false);
        });
        Self { app, chat, id }
    }

    fn switch(&self, plugin: &str, on: bool) {
        let settings = &self.app.stores.settings;
        settings.update(|settings| settings.set_plugin_enabled(plugin, on));
    }

    fn set(&self, plugin: &str, key: &str, value: Json) {
        let settings = &self.app.stores.settings;
        settings.update(|settings| settings.set_plugin_setting(plugin, key, value));
    }

    fn row(&self, opens: bool) -> MessageRow {
        let dates = DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap();
        let open = OpenChat::new(&self.app, Rc::new(dates), self.chat.clone());
        open.message(&self.id, opens).unwrap()
    }

    fn badges(&self) -> Vec<(BesideKind, String)> {
        let badges = self.row(true).badges.into_iter();
        badges.map(|badge| (badge.kind, badge.text)).collect()
    }

    fn tools(&self) -> Vec<ToolKind> {
        HoverBar::of(&self.app, &self.chat, &self.id).unwrap().tools
    }

    fn menu(&self) -> Vec<(String, Choice)> {
        let entries = message_menu(&self.app, &self.chat, &self.id).into_iter();
        let items = entries.filter_map(|entry| match entry {
            Entry::Item(item) => Some((item.label, item.choice)),
            _ => None,
        });
        items.collect()
    }
}

fn text(text: &str) -> Json {
    Json::String(text.to_owned())
}

#[test]
fn it_says_how_long_ago_it_was() {
    let here = Here::new("hello");
    assert!(here.badges().is_empty() && !here.row(true).hides_time);
    here.switch("relative-timestamps", true);
    let row = here.row(true);
    assert_eq!(here.badges(), [(BesideKind::Ago, "3m ago".to_owned())]);
    assert_eq!(row.badges[0].tooltip, row.sent);
    assert!(row.hides_time, "instead of the time");
    here.set("relative-timestamps", "mode", text("both"));
    assert!(!here.row(true).hides_time);
    let further = here.row(false);
    assert!(further.badges.is_empty(), "only beside a name");
    here.switch("relative-timestamps", false);
    assert!(here.badges().is_empty());
}

/// There every message says who wrote it.
#[test]
fn boxed_it_is_beside_every_message() {
    let here = Here::new("hello");
    here.switch("relative-timestamps", true);
    let settings = &here.app.stores.settings;
    settings.update(|settings| settings.appearance.shell = Shell::Tui);
    let further = here.row(false);
    assert!(further.is_line);
    assert_eq!(further.badges.len(), 1);
}

#[test]
fn a_note_about_someone_is_beside_their_name() {
    let here = Here::new("hello");
    here.switch("note-badge", true);
    assert!(here.badges().is_empty(), "there is no note");
    let note = "\n  she/her \nmet at the crag";
    let local = &here.app.stores.local;
    local.update(|local| local.set_note(&"ana".into(), note));
    let badge = here.row(true).badges.remove(0);
    assert_eq!(
        (badge.kind, badge.text.as_str()),
        (BesideKind::NotePill, "she/her")
    );
    assert_eq!(badge.label(), "Your note: she/her \nmet at the crag");
    here.set("note-badge", "style", text("text"));
    here.set("note-badge", "maxLength", Json::Number(6.0));
    let cut = (BesideKind::NoteText, "she/h…".to_owned());
    assert_eq!(here.badges(), [cut]);

    let me = &here.app.stores.session;
    me.update(|session| session.me = Some(contact("ana")));
    assert!(
        here.badges().is_empty(),
        "nobody needs one about themselves"
    );
    here.set("note-badge", "showOwn", Json::Bool(true));
    assert_eq!(here.badges().len(), 1);
}

#[test]
fn a_keyword_is_beside_the_name_and_underlined() {
    let here = Here::new("Lunch at noon?");
    here.switch("keyword-alerts", true);
    here.set("keyword-alerts", "keywords", text("lunch"));
    let found = |row: MessageRow| match row.said {
        Said::Text(written) => written.found,
        _ => None,
    };
    assert_eq!(here.badges(), [(BesideKind::Keyword, "lunch".to_owned())]);
    assert_eq!(found(here.row(true)).as_deref(), Some("lunch"));
    assert_eq!(found(here.row(false)).as_deref(), Some("lunch"));
    here.set("keyword-alerts", "highlight", Json::Bool(false));
    assert!(here.badges().is_empty());
    assert_eq!(found(here.row(true)), None);
}

#[test]
fn there_is_more_to_do_with_a_message() {
    let here = Here::new("Rope’s in the car");
    let before = here.menu().len();
    here.switch("message-tools", true);
    assert_eq!(here.tools(), [ToolKind::CopyMarkdown, ToolKind::CountWords]);
    let menu = here.menu();
    assert_eq!(menu.len(), before + 1);
    let count = menu.iter().find(|(label, _)| label == "Word count");
    let (_, choice) = count.unwrap();
    assert_eq!(*choice, Choice::CountWords("Rope’s in the car".to_owned()));
    here.set("message-tools", "hoverCopy", Json::Bool(false));
    assert_eq!(here.tools(), [ToolKind::CountWords]);
    here.set("message-tools", "hoverCount", Json::Bool(false));
    assert!(here.tools().is_empty());
    assert_eq!(here.menu().len(), before + 1, "the menu keeps it");

    let blank = Here::new("  ");
    blank.switch("message-tools", true);
    assert!(blank.tools().is_empty(), "there is nothing to count");
}
