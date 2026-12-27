//! The window on the demo account. Nothing is stored. With `folder` the first two spaces are in a
//! folder, with `slow` every call takes a while, and with `offline` the connection is lost once
//! the chats are there. With `link` Lucía's chat gets a message with an address in it, and with
//! `behind` it was read long ago. With `refused` a message to Annika did not go out. With `files`
//! Lucía and Marlowe, whom the user does not know, sent some. It is always the same afternoon: the
//! demo makes up its messages from the time.

use std::cell::OnceCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_app::connections::{Connection, Demo};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::backend::Media;
use snowdrop_core::records::MemoryRecords;
use snowdrop_core::runtime::Platform;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_core::stores::conversations::compute_unread;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::MemoryConfig;
use snowdrop_core::{Runtime, data_url};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_ui::{Options, Sound, Window, runtime};

/// 30 September 2026, 15:30 UTC.
const START: Millis = 1_790_782_200_000;

/// The main loop, with a clock that was set to `START` when the program began.
struct Afternoon {
    main_loop: Runtime,
    ahead: Millis,
}

impl Afternoon {
    fn new() -> Self {
        let main_loop = runtime();
        let ahead = START - main_loop.now();
        Self { main_loop, ahead }
    }
}

impl Platform for Afternoon {
    fn now(&self) -> Millis {
        self.main_loop.now() + self.ahead
    }

    fn after(&self, delay: Duration, then: Box<dyn FnOnce()>) {
        let main_loop = self.main_loop.clone();
        self.spawn(Box::pin(async move {
            main_loop.sleep(delay).await;
            then();
        }));
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.main_loop.spawn(task).detach();
    }
}

struct Silent;

impl Desktop for Silent {
    fn show(&self, _: &str, _: &str, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(std::future::ready(true))
    }

    fn close(&self, _: &str) {}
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
    let media = Media {
        content_type: "video/mp4".to_owned(),
        bytes: include_bytes!("../../../../journeys/fixtures/portrait.mp4")[..].into(),
    };
    Attachment {
        id: "portrait".to_owned(),
        file_name: Some("portrait.mp4".to_owned()),
        width: Some(360),
        height: Some(640),
        url: Some(data_url::encode(&media)),
        content_type: media.content_type,
        ..Attachment::default()
    }
}

/// A chat gets messages with files: several pictures, a wide one, a document, some that are
/// nowhere to be had, and a video.
async fn receive_files(app: &Snowdrop, title: &str) {
    let (chat, from) = {
        let chats = app.stores.conversations.get();
        let chat = chats.all().find(|chat| chat.title.starts_with(title));
        let chat = chat.expect("the demo has it");
        let me = app.stores.session.get().self_id().cloned();
        let from = chat.member_ids.iter().find(|id| me.as_ref() != Some(id));
        (chat.id.clone(), from.expect("someone is there").clone())
    };
    app.history.ensure_loaded(&chat).await;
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
    for (minute, files) in (1..).zip(messages) {
        let at = START - 60_000 * (10 - minute);
        let mut message = Message::new(chat.clone(), from.clone(), at);
        message.attachments = files;
        app.stores.messages.update(|m| m.append_live(message));
    }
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

fn main() -> glib::ExitCode {
    let application = gtk::Application::new(
        Some("local.snowdrop.demo"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    let window: Rc<OnceCell<Window>> = Rc::default();
    application.connect_activate(move |application| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        let runtime = Runtime::new(Afternoon::new());
        let demo = Demo(snowdrop_demo::Options {
            zone: jiff::tz::TimeZone::UTC,
            latency: Duration::from_millis(if is_asked_for("slow") { 700 } else { 0 }),
            ..snowdrop_demo::Options::default()
        });
        let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(demo)]);
        let app = Snowdrop::new(Parts::new(
            runtime.clone(),
            Rc::new(MemoryRecords::default()),
            Rc::new(MemoryConfig::default()),
            connections,
            Rc::new(Silent),
        ));
        let app = Rc::new(app.expect("the demo opens"));
        // Nothing arrives by itself, so that a journey finds the list as it left it.
        app.stores
            .settings
            .update(|s| s.connection.mock_liveliness = false);
        let told = Rc::downgrade(&app);
        let options = Options {
            dates: DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").expect("a locale"),
            // A journey must not open the user's browser.
            open_link: Box::new(move |link| {
                if let Some(app) = told.upgrade() {
                    app.tell(ToastKind::Info, format!("Opened {link}"));
                }
            }),
            // Nor write among their files.
            downloads: glib::user_runtime_dir().join("downloads"),
            // Nor be heard.
            sound: Sound::Nowhere,
            order: TitleOrder::new("en-GB").expect("a locale"),
            safe_mode: false,
        };
        let opened = Window::new(application, &app, options).expect("each command is there once");
        opened.root.present();
        let root = opened.root.downgrade();
        assert!(window.set(opened).is_ok(), "it is activated once");
        runtime
            .spawn(async move {
                app.start().await.expect("the demo starts");
                if is_asked_for("files") {
                    receive_files(&app, "Lucía").await;
                    receive_files(&app, "Marlowe").await;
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
                    let draft = OutgoingDraft::text(chat_with_lucia(&app), text);
                    app.send.send(draft).await.expect("it goes out");
                }
                if is_asked_for("refused") {
                    refuse_annika(&app).await;
                }
                if is_asked_for("behind") {
                    fall_behind(&app).await;
                }
                if let Some(root) = root.upgrade() {
                    root.add_css_class("demo-ready");
                }
            })
            .detach();
    });
    // The arguments are the example's own.
    application.run_with_args(&["demo"])
}
