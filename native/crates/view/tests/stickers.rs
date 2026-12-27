//! Stickers, their packs and the cards of links: what they say is what the TypeScript says
//! (`native/oracle`), and what is fetched, and when.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::path::Path;
use std::rc::Rc;

use common::app::app_of;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media, PackSticker, StickerPack};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::local::RecentSticker;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, LinkPreview, StickerContent};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_view::compose::{Packs, Step, StickerPicker, StickerShelf, StickerTab};
use snowdrop_view::dialog::{Pack, PackDialog};
use snowdrop_view::{Files, MessageRow, OpenChat, Sticker, StickerState};

const NOW: Millis = 1_790_770_800_000;

#[derive(Deserialize)]
struct Case<I> {
    input: I,
    output: Value,
}

fn golden<I: DeserializeOwned>(name: &str) -> Vec<Case<I>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let cases: Vec<_> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    cases
}

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    chat: ConversationId,
}

fn turtle() -> StickerContent {
    StickerContent {
        pack_id: "p".to_owned(),
        sticker_id: 1,
        emoji: Some("🐢".to_owned()),
        url: None,
        backup_attachment: None,
    }
}

fn picture() -> Media {
    Media {
        content_type: "image/webp".to_owned(),
        bytes: vec![1, 2, 3].into(),
    }
}

fn down() -> Error {
    Error::new(ErrorKind::Unreachable, "down")
}

impl Here {
    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let (app, backend) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), features);
        let chat = ConversationId::group("g1");
        let members = vec!["me".into(), "bo".into()];
        let group = Conversation::group(chat.clone(), "Walks", members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&chat, 1));
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            chat,
        }
    }

    fn row(&self, change: impl FnOnce(&mut Message)) -> MessageRow {
        let mut message = Message::new(self.chat.clone(), "bo".into(), NOW - 60_000);
        message.seq = Some(1.into());
        change(&mut message);
        let id = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.replace_window(&self.chat, vec![message], false, false));
        let dates = DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap();
        let open = OpenChat::new(&self.app, Rc::new(dates), self.chat.clone());
        open.message(&id, true).unwrap()
    }

    fn sticker(&self, content: StickerContent) -> Sticker {
        self.row(|m| m.sticker = Some(content)).sticker.unwrap()
    }

    fn asked(&mut self) -> Vec<String> {
        self.time.settle();
        self.backend.take_asked()
    }
}

#[derive(Deserialize)]
struct Shown {
    state: String,
    emoji: Option<String>,
    opens: bool,
}

#[test]
fn a_sticker_says_what_the_typescript_one_does() {
    let here = Here::with([]);
    for Case { input, output } in golden::<Shown>("stickers") {
        let sticker = here.sticker(StickerContent {
            emoji: input.emoji,
            ..turtle()
        });
        let chip = |emoji: Option<&str>| {
            let says: Vec<_> = emoji.into_iter().chain(["Sticker"]).collect();
            json!({ "says": says, "label": null, "button": null })
        };
        let seen = match input.state.as_str() {
            "held" => json!({
                "says": ["Sticker"], "label": null, "button": "Download sticker",
            }),
            "ready" if input.opens => json!({
                "says": [], "label": null, "button": sticker.button_label(),
            }),
            "loading" | "ready" => json!({
                "says": [], "label": sticker.label(), "button": null,
            }),
            _ => chip(sticker.emoji()),
        };
        assert_eq!(seen, output);
    }
}

#[test]
fn a_sticker_is_from_its_pack_or_else_the_copy_the_history_kept() {
    let mut here = Here::with([Feature::StickerImages, Feature::Attachments]);
    let files = Files::new(Rc::clone(&here.app));
    let copy = Attachment {
        id: "copy".to_owned(),
        ..Attachment::default()
    };
    let sticker = here.sticker(StickerContent {
        backup_attachment: Some(copy),
        ..turtle()
    });
    here.backend.sticker.once(Ok(Some(picture())));
    let shown = files.sticker(&sticker, || {});
    assert_eq!(shown.state(), StickerState::Loading);
    assert_eq!(here.asked(), ["sticker p 1"]);
    assert_eq!(shown.state(), StickerState::Ready(picture()));

    here.backend.sticker.once(Err(down()));
    here.backend.attachment.once(Ok(Some(picture())));
    let shown = files.sticker(&sticker, || {});
    assert_eq!(here.asked(), ["sticker p 1", "attachment copy"]);
    assert_eq!(shown.state(), StickerState::Ready(picture()));

    here.backend.sticker.once(Err(down()));
    let sticker = here.sticker(turtle());
    let shown = files.sticker(&sticker, || {});
    assert_eq!(here.asked(), ["sticker p 1"]);
    assert_eq!(shown.state(), StickerState::Missing);
}

#[test]
fn a_strangers_sticker_waits_for_the_user() {
    let mut here = Here::with([Feature::StickerImages]);
    let files = Files::new(Rc::clone(&here.app));
    let sticker = Sticker {
        held: true,
        ..here.sticker(turtle())
    };
    here.backend.sticker.always(Ok(Some(picture())));
    let shown = files.sticker(&sticker, || {});
    assert_eq!(shown.state(), StickerState::Held);
    assert!(here.asked().is_empty());
    shown.let_in();
    assert_eq!(here.asked(), ["sticker p 1"]);
    assert_eq!(shown.state(), StickerState::Ready(picture()));
    // It was let in: another widget for it does not ask again.
    let again = files.sticker(&sticker, || {});
    assert_eq!(again.state(), StickerState::Loading);
    drop(again);
    here.asked();

    let other = Sticker {
        held: true,
        ..here.sticker(StickerContent {
            sticker_id: 2,
            ..turtle()
        })
    };
    let shown = files.sticker(&other, || {});
    assert!(here.asked().is_empty());
    shown.set_held(false);
    assert_eq!(here.asked(), ["sticker p 2"]);
}

#[derive(Deserialize)]
struct Dialog {
    pack: Option<Known>,
    fails: bool,
    supported: bool,
    install: String,
}

#[derive(Deserialize)]
struct Known {
    title: String,
    author: String,
    stickers: u32,
    installed: bool,
}

fn pack(known: Known) -> StickerPack {
    let sticker = |id| PackSticker {
        id,
        emoji: String::new(),
        image: None,
    };
    StickerPack {
        id: "p".to_owned(),
        title: known.title,
        author: known.author,
        cover: sticker(0),
        stickers: (0..known.stickers).map(sticker).collect(),
        installed: known.installed,
    }
}

#[test]
fn a_pack_says_what_the_typescript_one_does() {
    for Case { input, output } in golden::<Dialog>("sticker-packs") {
        let install = input.supported.then_some(Feature::StickerPackInstall);
        let mut here = Here::with([Feature::Stickers].into_iter().chain(install));
        let known = input.pack.map(pack);
        let mut held = Vec::new();
        match known {
            _ if input.fails => here.backend.sticker_pack.once(Err(down())),
            None => held.push(here.backend.sticker_pack.held()),
            known => here.backend.sticker_pack.once(Ok(known)),
        }
        let dialog = PackDialog::new(&here.app, &turtle(), &StickerShelf::default());
        here.time.settle();
        let answer = match input.install.as_str() {
            "busy" => Some(here.backend.install_sticker_pack.held()),
            "error" => {
                here.backend.install_sticker_pack.once(Err(down()));
                None
            }
            _ => None,
        };
        if input.install != "idle" {
            dialog.install();
            here.time.settle();
        }
        let view = dialog.view.get().clone();
        let is_here = matches!(view.pack, Pack::Here(_));
        let seen = json!({
            "title": view.title(),
            "by": view.by(),
            "count": view.count(),
            "status": is_here.then(|| view.status()),
            "button": is_here.then(|| view.button()),
            "closed": is_here && !view.can_install(),
        });
        assert_eq!(seen, output);
        assert_eq!(view.pack == Pack::Failed, input.fails);
        drop(answer);
    }
}

#[test]
fn a_pack_that_did_not_load_is_asked_for_again_and_installed_once() {
    let mut here = Here::with([Feature::Stickers, Feature::StickerPackInstall]);
    here.backend.sticker_pack.once(Err(down()));
    let dialog = PackDialog::new(&here.app, &turtle(), &StickerShelf::default());
    here.asked();
    here.backend.sticker_pack.once(Ok(Some(pack(Known {
        title: "Turtles".to_owned(),
        author: String::new(),
        stickers: 2,
        installed: false,
    }))));
    dialog.load();
    assert_eq!(here.asked(), ["sticker pack p"]);
    assert_eq!(dialog.view.get().title(), "Turtles");
    dialog.install();
    dialog.install();
    assert_eq!(here.asked(), ["install pack p"]);
    dialog.install();
    assert!(here.asked().is_empty());
}

#[derive(Deserialize)]
struct Card {
    url: String,
    body: String,
    image: Option<Side>,
}

#[derive(Deserialize)]
struct Side {
    width: Option<u32>,
    height: Option<u32>,
}

#[test]
fn a_link_has_the_card_the_typescript_gives_it() {
    let here = Here::with([]);
    for Case { input, output } in golden::<Card>("previews") {
        let image = input.image.map(|side| Attachment {
            id: "banner".to_owned(),
            width: side.width,
            height: side.height,
            ..Attachment::default()
        });
        let link = LinkPreview {
            url: input.url,
            title: None,
            description: None,
            image,
        };
        let row = here.row(|message| {
            message.body = input.body;
            message.previews = Some(vec![link]);
        });
        let seen = row.preview.map(|preview| {
            let picture = preview.picture.as_ref();
            json!({
                "domain": preview.host,
                "wide": picture.is_some_and(|picture| picture.wide),
                "box": picture.map(|picture| picture.size),
            })
        });
        assert_eq!(json!(seen), output);
    }
}

// The picker

fn shelf_pack(id: &str, title: &str, stickers: u32) -> StickerPack {
    let known = Known {
        title: title.to_owned(),
        author: String::new(),
        stickers,
        installed: true,
    };
    StickerPack {
        id: id.to_owned(),
        ..pack(known)
    }
}

fn sent(here: &Here, pack_id: &str, sticker_id: u64) {
    let sticker = RecentSticker {
        pack_id: pack_id.to_owned(),
        sticker_id,
        emoji: None,
    };
    let local = &here.app.stores.local;
    local.update(|local| local.note_sticker_sent(sticker));
}

fn ids(picker: &StickerPicker) -> Vec<(String, u32)> {
    let cells = picker.cells().into_iter();
    cells
        .map(|cell| (cell.sticker.pack_id, cell.sticker.sticker_id))
        .collect()
}

#[test]
fn the_picker_shows_what_was_sent_last_and_else_the_first_pack() {
    let mut here = Here::with([]);
    let packs = vec![shelf_pack("a", "Moods", 6), shelf_pack("b", "", 2)];
    here.backend.sticker_packs.always(Ok(packs));
    let shelf = StickerShelf::default();
    let picker = StickerPicker::new(&here.app, &shelf);
    assert_eq!(*picker.packs.get(), Packs::Loading);
    here.time.settle();
    let tabs = picker.tabs();
    assert_eq!(picker.tab(), tabs[1]);
    let titles: Vec<_> = tabs.iter().map(|tab| picker.title(tab)).collect();
    assert_eq!(titles, ["Recent", "Moods", "Sticker pack"]);
    // One whose pack is gone is not offered.
    sent(&here, "gone", 1);
    sent(&here, "a", 3);
    sent(&here, "b", 1);
    // It is there at once now.
    let picker = StickerPicker::new(&here.app, &shelf);
    assert_eq!(picker.tab(), StickerTab::Recent);
    assert_eq!(ids(&picker), [("b".to_owned(), 1), ("a".to_owned(), 3)]);
    here.time.settle();
    shelf.forget();
    let picker = StickerPicker::new(&here.app, &shelf);
    assert_eq!(*picker.packs.get(), Packs::Loading);
}

#[test]
fn packs_that_cannot_be_listed_can_be_asked_for_again() {
    let mut here = Here::with([]);
    here.backend.sticker_packs.once(Err(down()));
    let shelf = StickerShelf::default();
    let picker = StickerPicker::new(&here.app, &shelf);
    here.time.settle();
    assert_eq!(*picker.packs.get(), Packs::Failed);
    let packs = vec![shelf_pack("a", "Moods", 6)];
    here.backend.sticker_packs.once(Ok(packs));
    picker.retry();
    assert_eq!(*picker.packs.get(), Packs::Loading);
    here.time.settle();
    assert_eq!(picker.cells().len(), 6);
    // What is there stays when it fails later.
    here.backend.sticker_packs.once(Err(down()));
    let picker = StickerPicker::new(&here.app, &shelf);
    here.time.settle();
    assert_eq!(picker.cells().len(), 6);
}

#[test]
fn the_keys_go_from_sticker_to_sticker_and_from_pack_to_pack() {
    let mut here = Here::with([]);
    let packs = vec![
        shelf_pack("a", "A", 6),
        shelf_pack("b", "B", 3),
        shelf_pack("c", "C", 9),
    ];
    here.backend.sticker_packs.always(Ok(packs));
    let picker = StickerPicker::new(&here.app, &StickerShelf::default());
    here.time.settle();
    let goes = |step, to| {
        picker.go(step);
        assert_eq!(picker.at(), to, "{step:?}");
    };
    goes(Step::Left, 0);
    goes(Step::Up, 0);
    goes(Step::Right, 1);
    goes(Step::Down, 5);
    goes(Step::Down, 5);
    goes(Step::Up, 1);
    goes(Step::Down, 5);
    // There is no such place in the next one.
    assert!(picker.turn(true));
    assert_eq!((picker.title(&picker.tab()), picker.at()), ("B".into(), 0));
    goes(Step::Last, 2);
    assert!(picker.turn(true));
    assert_eq!((picker.title(&picker.tab()), picker.at()), ("C".into(), 2));
    assert!(!picker.turn(true));
    assert!(picker.go_to_tab(Step::First));
    assert_eq!(picker.tab(), StickerTab::Recent);
    assert!(picker.cells().is_empty() && !picker.turn(false));
    assert!(picker.go_to_tab(Step::Last) && !picker.go_to_tab(Step::Up));
    assert_eq!(picker.title(&picker.tab()), "C");
}
