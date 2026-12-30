//! The window on the demo account. Nothing is stored. With `folder` the first two spaces are in a
//! folder, with `slow` every call takes a while, and with `offline` the connection is lost once
//! the chats are there. With `link` Lucía's chat gets a message with an address in it, and with
//! `behind` it was read long ago. With `refused` a message to Annika did not go out. With `files`
//! Lucía and Marlowe, whom the user does not know, sent some, and with `cards` stickers and links.
//! With `voice` Rafferty sent voice notes. With `poll` the user asked something in the Book Nook.
//! With `emoji` Lucía sent custom emoji, as did Marlowe, and the user has some; with `taken-name`
//! another one of the same name, too.
//! With `no-microphone` the microphone is refused, and with `silent-microphone` it never answers.
//! With `no-markdown` what is typed is sent as it is.
//! With `unsized` the video does not say how big it is.
//! With `config-folder` the settings are in files in the folder of the journey.
//! With `shift-sends` Shift+Enter sends, and with `safe` the app starts in safe mode.
//! With `vim` the app and its composers have Vim's keys. With `vim-keys-only` the composers do not,
//! with `vim-text` only they do, and with `vim-semicolon` the leader is another key.
//! With `writes-at-once` a chat that is opened has the keyboard in its composer.
//! With `twelve-hours` times are like 2:05 PM, and with `large-text` the text is as large as it gets.
//! With `faces` people and groups have pictures, all but Annika, and with `no-faces` none are shown in
//! the chats.
//! With `previews` the links the user writes get one.
//! With `keys` the commands without keys have letters.
//! With `copied-files` or `copied-picture` there is something to paste.
//! With `other-window` F7 opens one that takes the focus, and closes it again.
//! With `aging` the user wrote to Lucía nearly a day ago, and F7 leaves a moment of that day.
//! With `encrypted` there is storage to look after, as on a desktop, and with `stubborn` some of it
//! can't be deleted.
//! With `new`, `new-no-keyring`, `locked`, `lost` or `second` the storage has to be opened first: it is
//! not set up, there is no keyring, a key and a passphrase open it, the keyring lost the key, or
//! another Snowdrop has it. The passphrase is "open sesame".
//! With `welcome` the user has not chosen between the demo and signal-cli yet. With `unlinked`,
//! `nameless`, `missing` and `misplaced` signal-cli runs, but lacks an account, does not say whose it
//! is, is not there, or not where the user said. With `removed` the phone took the account away from
//! this computer. F7 has the phone scan the code that is shown, F8 has one with another account do it,
//! or nobody.
//! With `signal-cli` there is one to choose, and with `account` the demo passes for it.
//! With `catching-up` nobody says that all messages have arrived, until a journey does.
//! With `long` the first chat of the first space has 400 messages.
//! With `tui` the window has the boxed layout, and with `light` the light theme.
//! With `blocked` two people and a group are.
//! With `dragged-files` F7 holds files over the chat, F8 takes them away and F9 drops them: the
//! display of a journey knows no dragging. It is always the same afternoon: the demo makes up its messages from the time.

mod clock;
mod microphone;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::LazyLock;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_app::connections::{Connection, Demo, Environment, Opened};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::backend::{FileData, Media, OutgoingFile, OutgoingPoll, OutgoingPreview};
use snowdrop_core::commands::{message_ids, navigation_ids};
use snowdrop_core::computer::DiskUse;
use snowdrop_core::config::ConfigFiles;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::old_app::Brought;
use snowdrop_core::records::{Json, MemoryRecords, Records};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_core::storage::{LockedBy, Methods, Secret, StorageState, StorageStatus, Unusable};
use snowdrop_core::stores::conversations::compute_unread;
use snowdrop_core::stores::custom_emoji::CustomEmoji;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeComputer, FakeOldApp, FakeSignalCli, FakeStorage, MemoryConfig};
use snowdrop_core::{Runtime, Store, data_url};
use snowdrop_demo::Phone;
use snowdrop_desktop::{ConfigFolder, Worker};
use snowdrop_domain::editing::EDIT_WINDOW_MS;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, LinkPreview, PollVote, RangeKind, StickerContent};
use snowdrop_domain::numbers::Numbers;
use snowdrop_domain::poll::apply_poll_vote;
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{BodyRange, ContactId, ConversationId, Message, TextStyle};
use snowdrop_shell::configdir::DEBOUNCE;
use snowdrop_theme::engine::Shell;
use snowdrop_ui::{GateOptions, GateWindow, Options, Sound, Wanted, Window};
use snowdrop_view::gate::Gate;
use snowdrop_view::setup::is_chosen;

use clock::{Clock, START};
use microphone::{Deaf, Timed};

const KEYS: [(&str, &str); 21] = [
    (navigation_ids::NEXT_SPACE, "Alt+N"),
    (navigation_ids::PREV_SPACE, "Alt+P"),
    (navigation_ids::FOCUS_COMPOSER, "i"),
    (message_ids::NEXT, "n"),
    (message_ids::PREV, "p"),
    (message_ids::FIRST, "g"),
    (message_ids::LAST, "Shift+G"),
    (message_ids::HALF_PAGE_DOWN, "d"),
    (message_ids::HALF_PAGE_UP, "u"),
    (message_ids::LINE_DOWN, "j"),
    (message_ids::LINE_UP, "k"),
    (message_ids::CENTER, "z"),
    (message_ids::REPLY, "a"),
    (message_ids::FORWARD, "w"),
    (message_ids::EDIT, "c"),
    (message_ids::REACT, "s"),
    (message_ids::COPY_TEXT, "y"),
    (message_ids::COPY_MARKDOWN, "m"),
    (message_ids::DELETE, "x"),
    (message_ids::PIN, "t"),
    (message_ids::OPEN, "o"),
];

/// Remembers what it was told, for the journeys, and bothers nobody.
#[derive(Clone, Default)]
struct Silent(Rc<RefCell<Vec<String>>>);

impl Desktop for Silent {
    fn show(&self, _: &str, _: &str, body: &str) -> LocalBoxFuture<'static, bool> {
        self.0.borrow_mut().push(body.to_owned());
        Box::pin(std::future::ready(true))
    }

    fn close(&self, _: &str) {}
}

/// Files the journey made.
fn made_files() -> Vec<gio::File> {
    let folder = glib::user_runtime_dir();
    let named = |name| gio::File::for_path(folder.join(name));
    ["notes.txt", "drawing.bmp"].map(named).into()
}

/// A small one, as for an emoji.
fn made_picture() -> gio::File {
    let url = snowdrop_demo::emoji("sun", "sunny").attachment.url;
    let picture = url.as_deref().and_then(data_url::decode);
    let picture = picture.expect("the demo's emoji have their pictures");
    let path = glib::user_runtime_dir().join("sun.png");
    std::fs::write(&path, &*picture.bytes).expect("the test's own folder can be written to");
    gio::File::for_path(path)
}

fn made_theme() -> gio::File {
    let path = glib::user_runtime_dir().join("paper.json");
    let theme = r##"{
        "id": "paper", "name": "Paper", "kind": "light",
        "tokens": { "bg-chat": "#fbf6ea", "bg-sidebar": "#f1e9d6", "bg-rail": "#e5dac0",
            "text": "#3b352a", "text-strong": "#1f1b13", "text-muted": "#5d5545" },
        "css": ".anything { float: left; }"
    }"##;
    std::fs::write(&path, theme).expect("the test's own folder can be written to");
    gio::File::for_path(path)
}

/// The first widget that takes drops.
fn drop_target(widget: &gtk::Widget) -> Option<gtk::DropTarget> {
    let controllers = widget.observe_controllers();
    let mut own = controllers.iter::<glib::Object>().flatten();
    let own = own.find_map(|one| one.downcast().ok());
    let mut children = std::iter::successors(widget.first_child(), WidgetExt::next_sibling);
    own.or_else(|| children.find_map(|child| drop_target(&child)))
}

fn drag(window: &gtk::Widget) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let of = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        let target = of.upgrade().and_then(|window| drop_target(&window));
        let target = target.expect("the chat takes drops");
        match key {
            gdk::Key::F7 => {
                target.emit_by_name::<gdk::DragAction>("enter", &[&1.0, &1.0]);
            }
            gdk::Key::F8 => target.emit_by_name::<()>("leave", &[]),
            gdk::Key::F9 => {
                let files = gdk::FileList::from_array(&made_files()).to_value();
                target.emit_by_name::<bool>("drop", &[&glib::BoxedValue(files), &1.0, &1.0]);
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

/// Another app, as far as the window can tell.
fn leave(application: &gtk::Application, window: &gtk::Window) {
    let other = gtk::Window::builder()
        .application(application)
        .hide_on_close(true)
        .build();
    let keys = || {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (other, window) = (other.downgrade(), window.downgrade());
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some((other, window)) = other.upgrade().zip(window.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            let is_f7 = key == gdk::Key::F7;
            if is_f7 && other.is_visible() {
                other.set_visible(false);
                window.present();
            } else if is_f7 {
                other.present();
            }
            is_f7.into()
        });
        keys
    };
    window.add_controller(keys());
    other.add_controller(keys());
    window.connect_is_active_notify(|window| {
        if window.is_active() {
            window.add_css_class("demo-active");
        } else {
            window.remove_css_class("demo-active");
        }
    });
}

/// Something was copied in another app before.
fn copy(clipboard: &gdk::Clipboard) {
    if is_asked_for("copied-files") {
        let files = gdk::FileList::from_array(&made_files());
        let content = gdk::ContentProvider::for_value(&files.to_value());
        clipboard.set_content(Some(&content)).expect("it is ours");
    }
    if is_asked_for("copied-picture") {
        let pixels = glib::Bytes::from_owned([200, 60, 90, 255].repeat(40 * 30));
        let format = gdk::MemoryFormat::R8g8b8a8;
        clipboard.set_texture(&gdk::MemoryTexture::new(40, 30, format, &pixels, 160));
    }
}

/// Previews of links, which are looked up nowhere.
struct MadeUp;

impl LinkPreviews for MadeUp {
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Option<OutgoingPreview>> {
        let drawing = picture("preview", (64, 64), 200);
        let drawing = data_url::decode(&drawing.url.expect("it is in its address"));
        let found = drawing.map(|drawing| OutgoingPreview {
            url: url.to_owned(),
            title: "The route along the river".to_owned(),
            description: Some("Twelve miles, mostly flat.".to_owned()),
            image: Some(OutgoingFile {
                name: "preview".to_owned(),
                content_type: drawing.content_type,
                data: FileData::Memory(drawing.bytes),
                size: Some((64, 64)),
                voice_note: false,
            }),
        });
        Box::pin(std::future::ready(found))
    }
}

fn is_asked_for(what: &str) -> bool {
    std::env::args().any(|argument| argument == what)
}

fn chat_with_lucia(app: &Snowdrop) -> ConversationId {
    let chats = app.stores.conversations.get();
    let chat = chats.all().find(|chat| chat.title.starts_with("Lucía"));
    chat.expect("the demo has it").id.clone()
}

/// A message to Annika does not go out, because her safety number changed.
async fn refuse_annika(app: &Snowdrop) {
    let chat = {
        let chats = app.stores.conversations.get();
        let chat = chats.all().find(|chat| chat.title.starts_with("Annika"));
        chat.expect("the demo has it").id.clone()
    };
    let draft = OutgoingDraft::text(chat, "Are you coming?");
    // It fails on the message itself.
    let _ = app.send.send(draft).await;
}

/// A picture that runs from one colour to another, as a file of the plainest kind.
fn picture(id: &str, (width, height): (u32, u32), blue: u8) -> Attachment {
    let mut bytes = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend([1, 0, 24, 0]);
    bytes.extend([0; 24]);
    let shade = |at: u32, of: u32| u8::try_from(at * 255 / of).expect("at is within");
    for y in 0..height {
        for x in 0..width {
            bytes.extend([blue, shade(x, width), shade(y, height)]);
        }
        // Each row ends on a multiple of four bytes.
        bytes.extend((0..width % 4).map(|_| 0));
    }
    let media = Media {
        content_type: "image/bmp".to_owned(),
        bytes: bytes.into(),
    };
    Attachment {
        id: id.to_owned(),
        file_name: Some(format!("{id}.bmp")),
        size: Some(media.bytes.len() as u64),
        width: Some(width),
        height: Some(height),
        url: Some(data_url::encode(&media)),
        content_type: media.content_type,
        ..Attachment::default()
    }
}

/// Four seconds without a sound.
fn video() -> Attachment {
    let is_sized = !is_asked_for("unsized");
    let media = Media {
        content_type: "video/mp4".to_owned(),
        bytes: include_bytes!("../../../../../journeys/fixtures/portrait.mp4")[..].into(),
    };
    Attachment {
        id: "portrait".to_owned(),
        file_name: Some("portrait.mp4".to_owned()),
        width: is_sized.then_some(360),
        height: is_sized.then_some(640),
        url: Some(data_url::encode(&media)),
        content_type: media.content_type,
        ..Attachment::default()
    }
}

/// A chat, and someone in it who is not the user.
fn first_other(app: &Snowdrop, title: &str) -> (ConversationId, ContactId) {
    let chats = app.stores.conversations.get();
    let chat = chats.all().find(|chat| chat.title.starts_with(title));
    let chat = chat.expect("the demo has it");
    let me = app.stores.session.get().self_id().cloned();
    let from = chat.member_ids.iter().find(|id| me.as_ref() != Some(id));
    (chat.id.clone(), from.expect("someone is there").clone())
}

/// A chat gets messages with these files, a minute apart.
async fn receive(app: &Snowdrop, title: &str, messages: impl IntoIterator<Item = Vec<Attachment>>) {
    let (chat, from) = first_other(app, title);
    app.history.ensure_loaded(&chat).await;
    for (minute, files) in (1..).zip(messages) {
        let at = START - 60_000 * (10 - minute);
        let mut message = Message::new(chat.clone(), from.clone(), at);
        message.attachments = files;
        keep(app, message).await;
    }
}

/// Has a message in the history and in the chat.
async fn keep(app: &Snowdrop, message: Message) {
    let archive = &app.app().archive;
    let kept = archive.run(move |history| history.upsert(message, |_, new| new));
    let message = kept.await.expect("it is stored").message;
    app.stores.messages.update(|m| m.append_live(message));
}

/// A sticker of a pack the user does not have, one that can't be had, and two links with cards.
async fn receive_cards(app: &Snowdrop, title: &str) {
    let lost = StickerContent {
        pack_id: "gone".to_owned(),
        sticker_id: 0,
        emoji: Some("🐢".to_owned()),
        url: None,
        backup_attachment: None,
    };
    let link = |path: &str, image| LinkPreview {
        url: format!("https://www.example.com/{path}"),
        title: Some(format!("All about {path}")),
        description: Some("What there is to know, on one page.".to_owned()),
        image: Some(image),
    };
    let (chat, from) = first_other(app, title);
    let new =
        |minute: Millis| Message::new(chat.clone(), from.clone(), START - 60_000 * (10 - minute));
    let messages = [
        Message {
            sticker: Some(lost),
            ..new(1)
        },
        Message {
            body: "https://www.example.com/hills first".to_owned(),
            previews: Some(vec![link("hills", picture("square", (300, 300), 90))]),
            ..new(2)
        },
        Message {
            body: "and https://www.example.com/sea".to_owned(),
            previews: Some(vec![link("sea", picture("banner", (1200, 630), 200))]),
            ..new(3)
        },
        Message {
            sticker: Some(snowdrop_demo::sticker("⛄")),
            ..new(4)
        },
    ];
    app.history.ensure_loaded(&chat).await;
    for message in messages {
        keep(app, message).await;
    }
}

/// Several pictures, a wide one, a document, some files that are nowhere to be had, and a video.
async fn receive_files(app: &Snowdrop, title: &str) {
    let plan = Attachment {
        id: "plan".to_owned(),
        content_type: "application/pdf".to_owned(),
        file_name: Some("plan.pdf".to_owned()),
        size: Some(120_000),
        url: Some("data:application/pdf;base64,cGxhbg==".to_owned()),
        ..Attachment::default()
    };
    let lost = |id: &str, kind: &str| Attachment {
        id: id.to_owned(),
        content_type: kind.to_owned(),
        size: Some(4_200_000),
        ..Attachment::default()
    };
    let shades = [30, 90, 150, 210, 250].into_iter().enumerate();
    let several = shades.map(|(at, blue)| picture(&format!("p{at}"), (300, 400), blue));
    let messages = [
        several.collect(),
        vec![picture("wide", (1200, 400), 90)],
        vec![plan, lost("lost", "application/zip")],
        vec![lost("gone", "image/jpeg"), lost("clip", "video/mp4")],
        vec![video()],
    ];
    receive(app, title, messages).await;
}

/// A tone that swells and fades twice a second.
fn sound(id: &str, seconds: u32, name: Option<&str>) -> Attachment {
    const RATE: u32 = 8000;
    let size = seconds * RATE * 2;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 2).to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend(size.to_le_bytes());
    for at in 0..seconds * RATE {
        let time = f64::from(at) / f64::from(RATE);
        let loud = (time * std::f64::consts::TAU).sin().powi(4);
        let tone = (time * 440.0 * std::f64::consts::TAU).sin();
        #[allow(clippy::cast_possible_truncation, reason = "from -1 to 1")]
        let sample = (tone * loud * f64::from(i16::MAX)) as i16;
        bytes.extend(sample.to_le_bytes());
    }
    let media = Media {
        content_type: "audio/wav".to_owned(),
        bytes: bytes.into(),
    };
    Attachment {
        id: id.to_owned(),
        file_name: name.map(str::to_owned),
        size: Some(media.bytes.len() as u64),
        url: Some(data_url::encode(&media)),
        content_type: media.content_type,
        ..Attachment::default()
    }
}

/// One that is broken, two that are not, and a song.
async fn receive_voice(app: &Snowdrop) {
    let broken = Attachment {
        size: Some(4),
        url: Some("data:audio/wav;base64,cGxhbg==".to_owned()),
        ..sound("broken", 0, None)
    };
    let messages = [
        vec![broken],
        vec![sound("first", 3, None)],
        vec![sound("song", 30, Some("song.wav"))],
        vec![sound("second", 2, None)],
    ];
    receive(app, "Rafferty", messages).await;
}

/// The user's own, with the votes of two others.
async fn ask(app: &Snowdrop) {
    let (chat, others) = {
        let chats = app.stores.conversations.get();
        let chat = chats.all().find(|chat| chat.title == "Book Nook");
        let chat = chat.expect("the demo has it");
        let me = app.stores.session.get().self_id().cloned();
        let others = chat.member_ids.iter().filter(|id| me.as_ref() != Some(id));
        (chat.id.clone(), others.take(2).cloned().collect::<Vec<_>>())
    };
    app.history.ensure_loaded(&chat).await;
    let poll = OutgoingPoll {
        question: "What do we read next?".to_owned(),
        options: ["The sea", "The hills", "Something short"]
            .map(str::to_owned)
            .to_vec(),
        allow_multiple: false,
    };
    let sent = app.send.send_poll(chat.clone(), poll).await;
    sent.expect("it goes out");
    app.stores.messages.update(|messages| {
        let window = messages.window(&chat).expect("it is loaded");
        let last = window.messages().last().expect("the poll is in it");
        let (id, sent_at) = (last.id.clone(), last.sent_at);
        for (option, voter_id) in others.into_iter().enumerate() {
            messages.update(&chat, &id, |message| {
                let vote = PollVote {
                    voter_id,
                    option_indexes: vec![option],
                    vote_count: 1,
                    at: sent_at + 1,
                };
                apply_poll_vote(message, vote);
            });
        }
    });
}

/// Nothing after the first messages of a chat was read.
async fn fall_behind(app: &Snowdrop) {
    let chat = chat_with_lucia(app);
    app.history.ensure_loaded(&chat).await;
    let (read, unread) = {
        let messages = app.stores.messages.get();
        let window = messages.window(&chat).expect("it is loaded");
        let me = app.stores.session.get().self_id().cloned();
        let read = window.messages().get(5).and_then(|m| m.seq);
        let me = me.expect("the demo is linked");
        (
            read,
            compute_unread(window.messages().iter().map(AsRef::as_ref), &me, read),
        )
    };
    app.stores.conversations.update(|c| {
        c.set_read_cursors([(chat.clone(), read.expect("it is stored"))]);
        c.set_unread(&chat, unread);
    });
}

/// What the journey asked for.
/// The user has a picture, "wave", and a text, "shrug". Two of Lucía's names are not theirs.
async fn receive_emoji(app: &Snowdrop) {
    let image = snowdrop_demo::emoji("wave", "sunny").attachment.url;
    let image = image.expect("it is in its address");
    let other = snowdrop_demo::emoji("party", "sunny").attachment.url;
    let own = [
        CustomEmoji::image("wave", &image),
        other
            .filter(|_| is_asked_for("taken-name"))
            .and_then(|url| CustomEmoji::image("party", &url)),
        CustomEmoji::text("shrug", r"¯\_(ツ)_/¯"),
    ];
    for emoji in own.into_iter().flatten() {
        let saved = app
            .stores
            .local
            .update(|local| local.save_custom_emoji(emoji));
        saved.expect("there is room");
    }
    for title in ["Lucía", "Marlowe"] {
        let (chat, from) = first_other(app, title);
        app.history.ensure_loaded(&chat).await;
        let texts = [
            "so :party: and :party: but no :pity: here",
            ":party: :sun:",
            "it was :party: all along",
        ];
        for (minute, body) in (1..).zip(texts) {
            let at = START - 60_000 * (10 - minute);
            let mut message = Message::new(chat.clone(), from.clone(), at);
            body.clone_into(&mut message.body);
            message.custom_emoji = Some(vec![
                snowdrop_demo::emoji("party", "sky"),
                snowdrop_demo::emoji("sun", "sunny"),
            ]);
            if minute == 3 {
                message.ranges = vec![BodyRange {
                    start: 3,
                    length: 11,
                    kind: RangeKind::Style(TextStyle::Spoiler),
                }];
            }
            keep(app, message).await;
        }
    }
    let draft = OutgoingDraft::text(chat_with_lucia(app), "bye :wave:");
    app.send.send(draft).await.expect("it goes out");
}

/// Everything that shows is on, and Lucía said something that shows all of it.
async fn switch_plugins_on(app: &Snowdrop) {
    let (chat, from) = first_other(app, "Lucía");
    app.stores.settings.update(|settings| {
        for plugin in snowdrop_plugins::ALL {
            settings.set_plugin_enabled(plugin.id, true);
        }
        let keywords = Json::String("lunch, crag".to_owned());
        settings.set_plugin_setting("keyword-alerts", "keywords", keywords);
    });
    let note = "she/her\nmet at the crag";
    app.stores.local.update(|local| local.set_note(&from, note));
    app.history.ensure_loaded(&chat).await;
    let texts = ["Lunch by the crag on Saturday?", "And a second lunch after"];
    for (minute, body) in (1..).zip(texts) {
        let mut message = Message::new(chat.clone(), from.clone(), START - 60_000 * (4 - minute));
        body.clone_into(&mut message.body);
        keep(app, message).await;
    }
}

/// As the user would on the pages of the settings.
fn choose_settings(settings: &mut Settings) {
    let (looks, behaves) = (&mut settings.appearance, &mut settings.behaviour);
    if is_asked_for("tui") {
        looks.shell = Shell::Tui;
    }
    if is_asked_for("light") {
        "linen".clone_into(&mut looks.theme_id);
    }
    if is_asked_for("large-text") {
        looks.font_size = 24;
    }
    looks.clock24h = !is_asked_for("twelve-hours");
    looks.show_avatars = !is_asked_for("no-faces");
    behaves.markdown = !is_asked_for("no-markdown");
    behaves.focus_composer_on_open = is_asked_for("writes-at-once");
    behaves.enter_to_send = !is_asked_for("shift-sends");
    if is_asked_for("keys") {
        for (command, keys) in KEYS {
            settings.set_keybind(command, Some(keys));
        }
    }
    if is_asked_for("vim") {
        const VIM: &str = "vim-mode";
        settings.set_plugin_enabled(VIM, true);
        if !is_asked_for("vim-keys-only") {
            settings.set_plugin_setting(VIM, "composer", true.into());
        }
        if is_asked_for("vim-text") {
            settings.set_plugin_setting(VIM, "navigation", false.into());
        }
        if is_asked_for("vim-semicolon") {
            settings.set_plugin_setting(VIM, "leader", ";".into());
        }
    }
}

async fn prepare(app: &Snowdrop) {
    app.stores.settings.update(choose_settings);
    if is_asked_for("emoji") {
        receive_emoji(app).await;
    }
    if is_asked_for("files") {
        receive_files(app, "Lucía").await;
        receive_files(app, "Marlowe").await;
    }
    if is_asked_for("cards") {
        receive_cards(app, "Lucía").await;
        receive_cards(app, "Marlowe").await;
    }
    if is_asked_for("voice") {
        receive_voice(app).await;
    }
    if is_asked_for("album") {
        let shades = (0..90_u8).map(|at| vec![picture(&format!("album{at}"), (60, 60), at * 2)]);
        receive(app, "Lucía", shades).await;
    }
    if is_asked_for("poll") {
        ask(app).await;
    }
    if is_asked_for("plugins") {
        switch_plugins_on(app).await;
    }
    if is_asked_for("blocked") {
        for title in ["Rafferty Obi", "Oren Blackwood", "Book Nook"] {
            let chat = {
                let chats = app.stores.conversations.get();
                chats
                    .all()
                    .find(|chat| chat.title == title)
                    .map(|chat| chat.id.clone())
            };
            assert!(app.requests.block(&chat.expect("a chat of the demo")).await);
        }
    }
    if is_asked_for("removed") {
        let refused = Error::new(ErrorKind::AccountRefused, "");
        app.stores.session.update(|s| s.mark_failed(refused));
    }
    if is_asked_for("offline") {
        app.app()
            .backend
            .disconnect()
            .await
            .expect("it goes offline");
    }
    if is_asked_for("folder") {
        app.spaces.update(|spaces| {
            let ids: Vec<_> = spaces.data().ordered_ids().take(2).cloned().collect();
            let folder = spaces.create_folder(&ids[0], &ids[1], Some("Club"));
            spaces.toggle_folder(&folder.expect("two spaces make one"));
        });
    }
    if is_asked_for("link") {
        let text = "All of it is at https://example.com/route now";
        let draft = OutgoingDraft::text(chat_with_lucia(app), text);
        app.send.send(draft).await.expect("it goes out");
    }
    if is_asked_for("aging") {
        let me = app.stores.session.get().self_id().cloned();
        let sent_at = START - EDIT_WINDOW_MS + 60_000;
        let mut message = Message::new(chat_with_lucia(app), me.expect("connected"), sent_at);
        "nearly a day ago".clone_into(&mut message.body);
        keep(app, message).await;
    }
    if is_asked_for("refused") {
        refuse_annika(app).await;
    }
    if is_asked_for("behind") {
        fall_behind(app).await;
    }
}

/// The demo under the name of the real thing, or that name with nothing behind it.
struct Posing(Demo);

impl Connection for Posing {
    fn kind(&self) -> &'static str {
        "signal-cli"
    }

    fn label(&self) -> &'static str {
        "signal-cli"
    }

    fn description(&self) -> &'static str {
        "Your Signal account, through signal-cli."
    }

    fn open(&self, environment: Environment) -> snowdrop_core::Result<Opened> {
        self.0.open(environment)
    }
}

/// What signal-cli lacks at first.
fn lacking() -> Option<ErrorKind> {
    if is_asked_for("unlinked") {
        Some(ErrorKind::NoAccount)
    } else if is_asked_for("nameless") {
        Some(ErrorKind::AccountRequired)
    } else if is_asked_for("missing") || is_asked_for("misplaced") {
        Some(ErrorKind::NotInstalled)
    } else {
        None
    }
}

/// The demo passes for the user's account.
fn is_account() -> bool {
    is_asked_for("account") || is_asked_for("removed") || lacking().is_some()
}

/// A signal-cli that is there once it was downloaded, still without an account.
fn care(phone: &Phone) -> FakeSignalCli {
    let care = FakeSignalCli::default();
    let phone = phone.clone();
    let there = move || phone.set_lacking(Some(ErrorKind::NoAccount));
    if lacking() == Some(ErrorKind::NotInstalled) {
        care.once_there.replace(Some(Rc::new(there)));
    }
    care
}

/// Leaves a moment of the day of the message to Lucía. Nothing else tells the window that it is over.
fn age(window: &gtk::Widget, app: &Rc<Snowdrop>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let app = Rc::downgrade(app);
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(app) = app.upgrade().filter(|_| key == gdk::Key::F7) else {
            return glib::Propagation::Proceed;
        };
        let chat = chat_with_lucia(&app);
        let sent_at = app.app().runtime.now() - EDIT_WINDOW_MS + 1500;
        app.stores.messages.update(|messages| {
            let newest = messages
                .window(&chat)
                .and_then(|w| w.newest_where(|_| true));
            let id = newest.expect("it is open").id.clone();
            messages.update(&chat, &id, |message| message.sent_at = sent_at);
        });
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

fn hold_phone(window: &gtk::Widget, phone: &Phone) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let phone = phone.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let is_scanned = match key {
            gdk::Key::F7 => phone.scan(true),
            gdk::Key::F8 => phone.scan(false),
            _ => false,
        };
        is_scanned.into()
    });
    window.add_controller(keys);
}

fn connections(phone: &Phone) -> Rc<[Box<dyn Connection>]> {
    let demo = Demo(snowdrop_demo::Options {
        zone: jiff::tz::TimeZone::UTC,
        latency: Duration::from_millis(if is_asked_for("slow") { 700 } else { 0 }),
        faces: is_asked_for("faces"),
        bulk: is_asked_for("long").then_some(snowdrop_demo::Bulk { messages: 400 }),
        ..snowdrop_demo::Options::default()
    });
    let posing = Posing(Demo(snowdrop_demo::Options {
        kind: "signal-cli",
        phone: phone.clone(),
        ..demo.0.clone()
    }));
    if is_account() {
        Rc::new([Box::new(posing), Box::new(demo)])
    } else if is_asked_for("signal-cli") || is_asked_for("welcome") {
        Rc::new([Box::new(demo), Box::new(posing)])
    } else {
        // What a journey has happen outside, happens to this one.
        Rc::new([Box::new(Demo(snowdrop_demo::Options {
            phone: phone.clone(),
            holds_catch_up: is_asked_for("catching-up"),
            ..demo.0
        }))])
    }
}

/// One that the app can't read yet.
fn closed_storage() -> Option<FakeStorage> {
    let passphrase_and_key = Methods {
        keyring: true,
        recovery: true,
        passphrase: true,
    };
    let (state, methods) = if is_asked_for("new") || is_asked_for("new-no-keyring") {
        (StorageState::NeedsSetup, Methods::default())
    } else if is_asked_for("locked") {
        let state = StorageState::Locked(LockedBy::KeyringLocked);
        (state, passphrase_and_key)
    } else if is_asked_for("lost") {
        let state = StorageState::Locked(LockedBy::KeyringSecretMissing);
        (state, Methods::default())
    } else if is_asked_for("second") {
        let state = StorageState::Unavailable(Unusable::AlreadyRunning);
        (state, Methods::default())
    } else if is_asked_for("old-app") {
        (StorageState::Unlocked, passphrase_and_key)
    } else {
        return None;
    };
    let storage = FakeStorage::default();
    storage.status.set(StorageStatus {
        state,
        methods,
        ..StorageStatus::default()
    });
    storage.passphrase.replace(Some(Secret::new("open sesame")));
    storage.keyring.always(Ok(!is_asked_for("new-no-keyring")));
    if is_asked_for("stubborn") {
        let stays = "~/.config/snowdrop-native: permission denied";
        storage.stays.replace(vec![stays.to_owned()]);
    }
    Some(storage)
}

/// The app that was there before, with chats. Its keyring has lost the key.
fn old_app() -> FakeOldApp {
    let old = FakeOldApp::default();
    if is_asked_for("old-app") {
        old.ways.set(Some(Methods {
            keyring: true,
            recovery: true,
            passphrase: true,
        }));
        old.brought.set(Brought {
            messages: 1234,
            waiting: 2,
            unreadable: 1,
        });
        let lost = Error::new(ErrorKind::KeyringSecretMissing, "");
        old.broken.replace(Some(lost));
    }
    old
}

/// Connects, and makes what the journey asked for once the chats are there.
async fn run(app: Rc<Snowdrop>, root: glib::WeakRef<gtk::ApplicationWindow>) {
    // Without a choice the window has the user make one.
    if is_chosen(&app) {
        let _ = app.start().await;
    }
    // The screens before the chats go on by themselves. An end, or starting over, cuts it short.
    let clock = app.app().runtime.clone();
    while !app.stores.session.get().phase().is_synced() {
        if root.upgrade().is_none() {
            return;
        }
        clock.sleep(Duration::from_millis(20)).await;
    }
    prepare(&app).await;
    if let Some(root) = root.upgrade() {
        root.add_css_class("demo-ready");
    }
}

/// Storage that is full once a journey says so.
#[derive(Debug, Default)]
struct Disk {
    records: MemoryRecords,
    is_full: Cell<bool>,
}

impl Records for Disk {
    fn get(&self, key: &str) -> Option<String> {
        self.records.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), Error> {
        if self.is_full.get() {
            return Err(Error::new(ErrorKind::Io, "no space left on device"));
        }
        self.records.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<(), Error> {
        self.records.remove(key)
    }

    fn keys(&self) -> Vec<String> {
        self.records.keys()
    }
}

/// What is there of the app at a time, and what stays when it starts over.
struct Shown {
    clock: Clock,
    records: Rc<Disk>,
    config: Rc<MemoryConfig>,
    /// What has to be opened first, and the window for it.
    gate: RefCell<Option<GateWindow>>,
    storage: RefCell<Option<Rc<FakeStorage>>>,
    now: RefCell<Option<(Rc<Snowdrop>, Window)>>,
    phone: Phone,
    desktop: Silent,
    /// The user's choice stays when the app starts over.
    has_begun: Cell<bool>,
}

impl Shown {
    fn new(clock: Clock) -> Self {
        Self {
            clock,
            records: Rc::default(),
            config: Rc::default(),
            gate: RefCell::default(),
            storage: RefCell::default(),
            now: RefCell::default(),
            phone: Phone::default(),
            desktop: Silent::default(),
            has_begun: Cell::default(),
        }
    }

    /// The settings that other programs may change.
    fn config(&self, runtime: &Runtime) -> Rc<dyn ConfigFiles> {
        static THREADS: LazyLock<tokio::runtime::Runtime> =
            LazyLock::new(|| tokio::runtime::Runtime::new().expect("threads"));
        if !is_asked_for("config-folder") {
            return Rc::clone(&self.config) as _;
        }
        let worker = Worker::new(THREADS.handle().clone());
        let folder = glib::user_runtime_dir().join("config");
        ConfigFolder::open(runtime, worker, folder, DEBOUNCE).expect("a folder of the journey")
    }

    fn open(self: &Rc<Self>, application: &gtk::Application) {
        let runtime = Runtime::new(self.clock.clone());
        let parts = Parts::new(
            runtime.clone(),
            Rc::clone(&self.records) as _,
            Some(self.config(&runtime)),
            connections(&self.phone),
            Rc::new(self.desktop.clone()),
        );
        let app = Snowdrop::new(Parts {
            storage: self
                .storage
                .borrow()
                .clone()
                .map(|storage| storage as _)
                .or_else(|| {
                    is_asked_for("encrypted").then(|| {
                        let storage = FakeStorage::default();
                        if is_asked_for("stubborn") {
                            let stays = "~/.config/snowdrop-native: permission denied";
                            storage.stays.replace(vec![stays.to_owned()]);
                        }
                        Rc::new(storage) as _
                    })
                }),
            computer: is_asked_for("encrypted").then(|| {
                let computer = FakeComputer::default();
                computer.disk.set(DiskUse {
                    used: 3 << 30,
                    available: 12 << 30,
                });
                computer.log.replace("12:00 INFO made up".to_owned());
                Rc::new(computer) as _
            }),
            signal_cli: (is_asked_for("signal-cli") || is_account())
                .then(|| Rc::new(care(&self.phone)) as _),
            is_safe: is_asked_for("safe"),
            link_previews: is_asked_for("previews").then(|| Rc::new(MadeUp) as _),
            ..parts
        });
        let app = Rc::new(app.expect("the demo opens"));
        // Nothing arrives by itself, so that a journey finds the list as it left it.
        app.stores
            .settings
            .update(|s| s.connection.mock_liveliness = false);
        self.begin_with(&app);
        let told = Rc::downgrade(&app);
        let options = Options {
            dates: DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").expect("a locale"),
            numbers: Numbers::new("en-GB").expect("a locale"),
            // A journey must not open the user's browser.
            open_link: Box::new(move |link| {
                if let Some(app) = told.upgrade() {
                    app.tell(ToastKind::Info, format!("Opened {link}"));
                }
            }),
            // Nor open a dialog of their desktop.
            choose_files: Box::new(|_, wanted, then| {
                then(match wanted {
                    Wanted::Files => made_files(),
                    Wanted::Picture | Wanted::Photo(_) => vec![made_picture()],
                    Wanted::Theme => vec![made_theme()],
                });
            }),
            // Nor write among their files.
            downloads: glib::user_runtime_dir().join("downloads"),
            // Nor be heard.
            sound: Sound::Nowhere,
            microphone: if is_asked_for("no-microphone") {
                Rc::new(Deaf::Refuses)
            } else if is_asked_for("silent-microphone") {
                Rc::new(Deaf::NeverAnswers)
            } else {
                Rc::new(Timed(runtime.clone()))
            },
            order: TitleOrder::new("en-GB").expect("a locale"),
            start_over: Box::new({
                let (this, application) = (Rc::downgrade(self), application.clone());
                move || {
                    if let Some(this) = this.upgrade() {
                        this.start_over(&application);
                    }
                }
            }),
            has_tray: false,
            safe_mode: is_asked_for("safe"),
        };
        let opened = Window::new(application, &app, options).expect("each command is there once");
        opened.root.present();
        copy(&opened.root.clipboard());
        if is_asked_for("other-window") {
            leave(application, opened.root.upcast_ref());
        }
        if is_asked_for("dragged-files") {
            drag(opened.root.upcast_ref());
        }
        if is_asked_for("aging") {
            age(opened.root.upcast_ref(), &app);
        }
        hold_phone(opened.root.upcast_ref(), &self.phone);
        let root = opened.root.downgrade();
        self.now.replace(Some((Rc::clone(&app), opened)));
        runtime.spawn(run(app, root)).detach();
    }

    /// What the user chose before, on the first start.
    fn begin_with(&self, app: &Snowdrop) {
        if self.has_begun.replace(true) {
            return;
        }
        app.stores.settings.update(|settings| {
            let connection = &mut settings.connection;
            let kind = app.app().backend.kind();
            connection.backend = (!is_asked_for("welcome")).then(|| kind.to_owned());
            if is_asked_for("misplaced") {
                "/opt/signal-cli".clone_into(&mut connection.desktop.binary_path);
            }
        });
    }

    /// Has the user open the storage first, if there is something to do about it.
    fn begin(self: &Rc<Self>, application: &gtk::Application) {
        self.phone.set_lacking(lacking());
        let Some(storage) = closed_storage() else {
            return self.open(application);
        };
        let storage = Rc::new(storage);
        self.storage.replace(Some(Rc::clone(&storage)));
        let (this, to) = (Rc::downgrade(self), application.clone());
        let gate = Gate::new(Runtime::new(self.clock.clone()), storage as _, move || {
            let (this, to) = (this.clone(), to.clone());
            Box::pin(async move {
                if let Some(this) = this.upgrade() {
                    this.go_through(&to);
                }
                Ok(())
            })
        })
        .offering(Rc::new(old_app()));
        let options = GateOptions {
            settings: Store::default(),
            open_link: Box::new(|link| println!("Opened {link}")),
            downloads: glib::user_runtime_dir().join("downloads"),
            safe_mode: is_asked_for("safe"),
        };
        let window = GateWindow::new(application, &gate, options);
        window.root.present();
        self.gate.replace(Some(window));
        glib::spawn_future_local(gate.begin());
    }

    fn go_through(self: &Rc<Self>, application: &gtk::Application) {
        let gate = self.gate.take().map(|gate| gate.root.clone());
        self.open(application);
        let Some(gate) = gate else { return };
        gate.destroy();
        let gone = gate.downgrade();
        drop(gate);
        let this = Rc::downgrade(self);
        // A journey looks whether anything still holds it.
        glib::spawn_future_local(async move {
            while gone.upgrade().is_some() {
                glib::timeout_future(Duration::from_millis(20)).await;
            }
            if let Some(this) = this.upgrade()
                && let Some((_, window)) = &*this.now.borrow()
            {
                window.root.add_css_class("demo-gate-gone");
            }
        });
    }

    fn start_over(self: &Rc<Self>, application: &gtk::Application) {
        let (this, application) = (Rc::clone(self), application.clone());
        glib::spawn_future_local(async move {
            let Some((old, root)) = this.close().await else {
                return;
            };
            this.open(&application);
            root.destroy();
            drop(root);
            // A journey looks whether anything still holds the old one.
            while old.strong_count() > 0 {
                glib::timeout_future(Duration::from_millis(20)).await;
            }
            if let Some((_, window)) = &*this.now.borrow() {
                window.root.add_css_class("demo-tidy");
            }
        });
    }

    /// The window is all that is left, without its look.
    async fn close(&self) -> Option<(Weak<Snowdrop>, gtk::ApplicationWindow)> {
        let (app, window) = self.now.take()?;
        app.close().await;
        Some((Rc::downgrade(&app), window.root.clone()))
    }

    /// Ends it all, and says what still holds the app.
    async fn end(&self) {
        // Nobody waits for anything any more.
        self.clock.runs();
        if let Some(gate) = self.gate.take() {
            let root = gate.root.clone();
            drop(gate);
            root.destroy();
            let old = root.downgrade();
            drop(root);
            return end_when(|| old.upgrade().is_none()).await;
        }
        let Some((old, root)) = self.close().await else {
            return;
        };
        root.destroy();
        drop(root);
        end_when(|| old.strong_count() == 0).await;
    }
}

/// Ends the demo once nothing holds what there was. If something goes on doing that, the journey
/// hears of it.
async fn end_when(is_free: impl Fn() -> bool) {
    for _ in 0..50 {
        if is_free() {
            std::process::exit(0);
        }
        glib::timeout_future(Duration::from_millis(20)).await;
    }
    eprintln!("something still holds what was closed");
    std::process::exit(HELD);
}

/// How the demo ends if something of it could not be freed.
const HELD: i32 = 86;
/// The signal that asks a program to end.
const TERM: i32 = 15;

fn main() -> glib::ExitCode {
    let application = gtk::Application::new(
        Some("local.snowdrop.demo"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    // A journey says when time passes.
    let clock = Clock::new(std::env::var_os("SNOWDROP_INSPECT").is_some());
    let shown = Rc::new(Shown::new(clock.clone()));
    let ends = Rc::clone(&shown);
    glib::unix_signal_add_local(TERM, move || {
        let ends = Rc::clone(&ends);
        glib::spawn_future_local(async move { ends.end().await });
        glib::ControlFlow::Break
    });
    application.connect_activate(move |application| {
        let (phone, desktop) = (shown.phone.clone(), shown.desktop.clone());
        let disk = Rc::clone(&shown.records);
        let on_screen = Rc::downgrade(&shown);
        let with = clock.clone();
        snowdrop_inspector::on_request(move |what| {
            let (demo, desktop, disk) = (phone.demo(), desktop.clone(), Rc::clone(&disk));
            let app = on_screen
                .upgrade()
                .and_then(|shown| Some(Rc::clone(&shown.now.borrow().as_ref()?.0)));
            let clock = with.clone();
            Box::pin(async move {
                if what["what"] == "notified" {
                    return Ok(desktop.0.borrow().clone().into());
                }
                if what["what"] == "disk_full" {
                    disk.is_full.set(true);
                    return Ok(serde_json::Value::Null);
                }
                if let Some(says) = what["notice"].as_str() {
                    app.ok_or("there is no app yet")?
                        .tell(ToastKind::Info, says.to_owned());
                    return Ok(serde_json::Value::Null);
                }
                let demo = demo.ok_or("there is no demo yet")?;
                let what = serde_json::from_value(what).map_err(|e| e.to_string())?;
                // No two things happen at the same moment.
                clock.pass(Duration::from_millis(1)).await;
                demo.happens(what).await
            })
        });
        let clock = clock.clone();
        snowdrop_inspector::on_pass(move |time| {
            let clock = clock.clone();
            Box::pin(async move { clock.pass(time).await })
        });
        snowdrop_inspector::waits_while(snowdrop_core::working::is_working);
        snowdrop_inspector::start().expect("the socket is ours alone");
        shown.begin(application);
    });
    // The arguments are the example's own.
    application.run_with_args(&["demo"])
}
