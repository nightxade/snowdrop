//! Switching plugins on and off, and what those that come with Snowdrop do.

use std::rc::Rc;

use snowdrop_core::Emitter;
use snowdrop_core::backend::OutgoingPreview;
use snowdrop_core::commands::Commands;
use snowdrop_core::records::Json;
use snowdrop_core::services::Stores;
use snowdrop_core::services::inbox::News;
use snowdrop_core::services::send::{DraftPipeline, OutgoingDraft};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::testing::{contact, message};
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::{Message, MessageKind};
use snowdrop_plugins::{
    ALL, Kind, Plugins, Said, Setting, Slots, Value, count, first_line, keyword_spans,
};

struct Fixture {
    stores: Stores,
    slots: Slots,
    news: Emitter<News>,
}

fn fixture() -> Fixture {
    let stores = Stores::default();
    stores
        .session
        .update(|session| session.me = Some(contact("me")));
    Fixture {
        stores,
        slots: Slots::default(),
        news: Emitter::default(),
    }
}

impl Fixture {
    fn start_as(&self, is_safe: bool) -> Plugins {
        let runtime = TestRuntime::starting_at(0).runtime;
        let commands = Commands::new(runtime.clone());
        let (slots, stores) = (self.slots.clone(), &self.stores);
        Plugins::start(slots, stores, &self.news, &commands, &runtime, is_safe)
    }

    fn start(&self) -> Plugins {
        self.start_as(false)
    }

    fn switch(&self, plugin: &str, on: bool) {
        self.stores
            .settings
            .update(|settings| settings.set_plugin_enabled(plugin, on));
    }

    fn set(&self, plugin: &str, key: &str, value: Json) {
        self.stores
            .settings
            .update(|settings| settings.set_plugin_setting(plugin, key, value));
    }

    fn say(&self, command: &str, text: &str) -> Said {
        let command = self.slots.find_slash(command).expect("the command");
        (command.run)(text)
    }

    fn hear(&self, message: Message, live: bool) {
        self.news.emit(&News::Message {
            message: Rc::new(message),
            live,
            server_at: None,
        });
    }

    fn toasts(&self) -> Vec<String> {
        let ui = self.stores.ui.get();
        ui.toasts()
            .iter()
            .map(|toast| toast.message.clone())
            .collect()
    }
}

fn said(author: &str, body: &str) -> Message {
    Message {
        body: body.to_owned(),
        ..message(author, 1)
    }
}

fn draft(text: &str) -> OutgoingDraft {
    OutgoingDraft::text(ConversationId::group("x"), text)
}

fn text(text: &str) -> Json {
    Json::String(text.to_owned())
}

#[test]
fn no_two_share_an_id() {
    for (at, plugin) in ALL.iter().enumerate() {
        assert!(ALL[..at].iter().all(|other| other.id != plugin.id));
    }
}

#[test]
fn a_plugin_runs_while_it_is_switched_on() {
    let f = fixture();
    let plugins = f.start();
    assert!(plugins.is_running("slash-basics"), "on at first");
    assert!(!plugins.is_running("keyword-alerts"));

    f.switch("slash-basics", false);
    assert!(!plugins.is_running("slash-basics"));
    assert!(f.slots.slash.is_empty(), "it took its commands back");
    assert!(plugins.is_running("clear-urls"), "the others go on");

    f.switch("slash-basics", true);
    assert_eq!(f.slots.slash.all().len(), 5);
    f.set("slash-basics", "anything", Json::Bool(true));
    assert_eq!(f.slots.slash.all().len(), 5, "a setting starts nothing");

    drop(plugins);
    assert!(f.slots.slash.is_empty());
    f.switch("keyword-alerts", true);
    assert!(f.slots.boosters.is_empty(), "nothing listens any more");
}

#[test]
fn in_safe_mode_none_starts() {
    let f = fixture();
    let plugins = f.start_as(true);
    f.switch("keyword-alerts", true);
    assert!(ALL.iter().all(|plugin| !plugins.is_running(plugin.id)));
    assert!(f.slots.slash.is_empty() && f.slots.transforms.is_empty());
    // The choice is kept for the next start.
    let again = f.start();
    assert!(again.is_running("keyword-alerts"));
}

#[test]
fn what_is_stored_is_made_to_fit() {
    let number = Kind::Number {
        default: 20.0,
        least: 6.0,
        most: 40.0,
        step: 1.0,
    };
    let read = |kind, stored: Option<Json>| Setting::new("k", "K", kind).read(stored.as_ref());
    assert_eq!(read(number, None), Value::Number(20.0));
    assert_eq!(read(number, Some(Json::Number(99.0))), Value::Number(40.0));
    assert_eq!(
        read(number, Some(Json::Number(f64::NAN))),
        Value::Number(20.0)
    );
    assert_eq!(read(number, Some(text("7"))), Value::Number(20.0));
    assert_eq!(read(Kind::Flag(true), Some(Json::Null)), Value::Flag(true));
    let choice = Kind::Choice {
        default: "a",
        options: &[("a", "A"), ("b", "B")],
    };
    assert_eq!(read(choice, Some(text("b"))), Value::Choice("b"));
    assert_eq!(read(choice, Some(text("c"))), Value::Choice("a"));
    let short = Kind::Text {
        default: "d",
        placeholder: "",
        longest: Some(3),
    };
    assert_eq!(read(short, Some(text("abcd"))), Value::Text("abc".into()));
    assert_eq!(read(short, Some(text("ab👍"))), Value::Text("ab".into()));
    assert_eq!(read(short, Some(Json::Bool(true))), Value::Text("d".into()));
}

#[test]
fn links_are_cleaned_on_their_way_out() {
    let f = fixture();
    let _plugins = f.start();
    f.set("clear-urls", "extraParams", text("source_*"));
    let url = "https://a.b/c?source_id=1&utm_campaign=z&q=ok";
    let preview = OutgoingPreview {
        url: url.to_owned(),
        title: "C".to_owned(),
        description: None,
        image: None,
    };
    let sent = f.slots.transform(OutgoingDraft {
        preview: Some(preview),
        ..draft(url)
    });
    assert_eq!(sent.text, "https://a.b/c?q=ok");
    let preview = sent.preview.expect("the preview");
    assert_eq!(
        preview.url, sent.text,
        "it is still of the link in the text"
    );
}

#[test]
fn a_plugin_cannot_send_a_message_elsewhere() {
    let slots = Slots::default();
    let elsewhere = |draft| OutgoingDraft {
        chat: ConversationId::group("other"),
        ..draft
    };
    let _entry = slots.transforms.add(Box::new(elsewhere));
    assert_eq!(slots.transform(draft("hello")), draft("hello"));
}

#[test]
fn slash_commands_say_what_they_should() {
    let f = fixture();
    let _plugins = f.start();
    let send = |text: &str| Said::Send(text.to_owned());
    let name = |name: &str| {
        let me = snowdrop_domain::contact::Contact {
            name: name.to_owned(),
            ..contact("me")
        };
        f.stores.session.update(|session| session.me = Some(me));
    };
    let markdown = |on| {
        f.stores
            .settings
            .update(|settings| settings.behaviour.markdown = on);
    };
    assert!(f.say("shrug", "oh well") == send("oh well ¯\\\\\\_(ツ)\\_/¯"));
    name("");
    assert!(f.say("me", "waves") == send("_waves_"));
    name("Juniper_H");
    assert!(f.say("me", "waves") == send("_Juniper\\_H waves_"));
    assert!(f.say("spoiler", "**it**") == send("||**it**||"));
    assert!(matches!(f.say("me", ""), Said::Wrong(_)));
    assert!(matches!(f.say("spoiler", ""), Said::Wrong(_)));
    assert!(matches!(f.say("tableflip", ""), Said::Send(_)));

    // What was typed is not Markdown then, though the answer is.
    markdown(false);
    assert!(f.say("shrug", "*a* _b_") == send("\\*a\\* \\_b\\_ ¯\\\\\\_(ツ)\\_/¯"));
    assert!(f.say("me", "*waves*") == send("_Juniper\\_H \\*waves\\*_"));
    assert!(f.say("spoiler", "**it**") == send("||\\*\\*it\\*\\*||"));
}

#[test]
fn a_keyword_makes_a_message_important_and_shows_a_toast() {
    let f = fixture();
    let _plugins = f.start();
    f.switch("keyword-alerts", true);
    f.set("keyword-alerts", "keywords", text(" , lunch, climbing"));
    let boost = |message: &Message| f.slots.boost(message);
    assert_eq!(
        boost(&said("ana", "Lunch at noon?")).as_deref(),
        Some("Keyword “lunch”")
    );
    assert_eq!(boost(&said("me", "lunch")), None, "their own");
    let deleted = Message {
        deleted: true,
        ..said("ana", "lunch")
    };
    assert_eq!(boost(&deleted), None);
    let line = Message {
        kind: MessageKind::System,
        ..said("ana", "lunch")
    };
    assert_eq!(boost(&line), None);

    f.hear(said("me", "lunch"), true);
    f.hear(said("ana", "lunch"), false);
    f.stores
        .session
        .update(|session| session.set_catching_up(true));
    f.hear(said("ana", "lunch"), true);
    assert!(f.toasts().is_empty(), "their own, or old news");
    f.stores
        .session
        .update(|session| session.set_catching_up(false));
    f.hear(said("ana", "Lunch?"), true);
    assert_eq!(f.toasts(), ["“lunch” mentioned in a conversation"]);
    f.set("keyword-alerts", "toast", Json::Bool(false));
    f.hear(said("ana", "climbing?"), true);
    assert_eq!(f.toasts().len(), 1, "switched off");
}

/// "İ" is two letters in lower case, and takes more room there.
#[test]
fn keywords_are_found_where_they_are_written() {
    assert_eq!(
        keyword_spans("İİ lunch", "LUNCH"),
        std::slice::from_ref(&(5..10))
    );
    assert_eq!(
        keyword_spans("ab İzmir", "i̇zmir"),
        std::slice::from_ref(&(3..9))
    );
}

#[test]
fn a_note_is_cut_to_its_first_line() {
    assert_eq!(first_line("\n  she/her \nmet at the crag", 20.0), "she/her");
    assert_eq!(
        first_line("climbing partner since 2019", 10.0),
        "climbing …"
    );
    assert_eq!(first_line("👩‍👩‍👧 family group admin", 3.0), "👩‍👩‍👧 …");
}

#[test]
fn words_and_characters_are_counted_as_people_do() {
    assert_eq!(count("Rope’s in the car — leaving at 6!").0, 7);
    assert_eq!(count("\u{fffc} can you check?").0, 4);
    assert_eq!(count("\u{fffc}\u{fffc}").0, 2);
    assert_eq!(count("   ").0, 0);
    assert_eq!(count("👩‍👩‍👧 ok").1, 4);
}
