//! The files of a message: their words are those of the TypeScript (`native/oracle`), and what is
//! fetched, when, and from whom.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media, MessageRef};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::session::{Backfill, BackfillStatus};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::{ContactId, ConversationId, Message};
use snowdrop_history::SentMedia;
use snowdrop_view::{
    ANSWER_WITHIN, Attached, Failure, File, FileSays, FileState, Files, Frame, Offer, OnceGone,
    Viewer, fitted, is_media,
};

#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

fn golden<I: DeserializeOwned, O: DeserializeOwned>(name: &str) -> Vec<Case<I, O>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let cases: Vec<_> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    cases
}

fn failure(name: &str) -> Failure {
    match name {
        "missing-on-disk" => Failure::Missing,
        "expired" => Failure::Expired,
        "download-failed" => Failure::Download,
        "timeout" => Failure::Timeout,
        "too-large" => Failure::TooLarge,
        "media-decode" => Failure::Unreadable,
        "backfill-failed" => Failure::PhoneHasNone,
        "backfill-timeout" => Failure::PhoneIsSilent,
        "backfill-send-failed" => Failure::NotAsked,
        refused => {
            assert!(refused.starts_with("rpc-error:"), "{refused}");
            Failure::Refused
        }
    }
}

fn some_bytes() -> Media {
    Media {
        content_type: "image/png".to_owned(),
        bytes: vec![1, 2, 3].into(),
    }
}

#[derive(Deserialize)]
struct Shown {
    file: Value,
    pending: bool,
    state: String,
    phone: bool,
}

#[test]
fn a_file_says_what_the_typescript_one_does() {
    for Case { input, output } in golden::<Shown, Value>("files") {
        let mut file = input.file;
        file["id"] = json!("a");
        let file: Attachment = serde_json::from_value(file).unwrap();
        let state = match input.state.as_str() {
            "held" => FileState::Held,
            "loading" => FileState::Loading,
            "backfilling" => FileState::FromPhone,
            "ready" => FileState::Ready(some_bytes()),
            "unavailable" => FileState::Unavailable,
            failed => FileState::Failed(failure(failed)),
        };
        let offer = match &state {
            FileState::Held => Some(Offer::Download),
            _ if input.phone => Some(Offer::FromPhone),
            FileState::Failed(why) if why.can_retry() => Some(Offer::Retry),
            _ => None,
        };
        let title = snowdrop_view::file_title(&file);
        let is_tile = is_media(&file);
        let is_ready = matches!(state, FileState::Ready(_));
        let says = if is_tile {
            FileSays::tile
        } else {
            FileSays::card
        };
        let says = says(&file, &state, offer, input.pending);
        let mut buttons: Vec<_> = offer
            .map(|offer| match offer {
                Offer::Download => format!("Download {title}"),
                other => other.label().to_owned(),
            })
            .into_iter()
            .collect();
        if is_ready && !is_tile {
            buttons.push("Download".to_owned());
        }
        let label = if is_ready && is_tile {
            format!("Open {title}")
        } else {
            title.to_owned()
        };
        let seen = json!({
            "label": label, "says": says.says, "detail": says.detail, "buttons": buttons,
        });
        assert_eq!(
            seen, output,
            "{file:?} {state:?} pending: {}",
            input.pending
        );
    }
}

#[test]
fn a_picture_is_as_large_as_the_typescript_one() {
    #[derive(Deserialize)]
    struct Size {
        width: Option<u32>,
        height: Option<u32>,
    }
    for Case { input, output } in golden::<Size, (u32, u32)>("file-sizes") {
        let file = Attachment {
            width: input.width,
            height: input.height,
            ..Attachment::default()
        };
        assert_eq!(fitted(&file), output, "{:?}", (file.width, file.height));
    }
}

#[test]
fn a_failure_is_told_apart_as_in_the_typescript() {
    #[derive(Deserialize)]
    struct Failed {
        kind: String,
        message: String,
    }
    for Case { input, output } in golden::<Failed, String>("file-failures") {
        let kind: ErrorKind = serde_json::from_value(json!(input.kind)).unwrap();
        let error = Error::new(kind, input.message);
        assert_eq!(Failure::of(&error), failure(&output), "{error}");
    }
}

// What is fetched

const ANA: &str = "ana";

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    files: Files,
    changes: Rc<Cell<usize>>,
}

fn picture(id: &str) -> Attachment {
    Attachment {
        id: id.to_owned(),
        content_type: "image/png".to_owned(),
        ..Attachment::default()
    }
}

fn attached(sent_at: Millis, files: impl Into<Rc<[Attachment]>>) -> Attached {
    Attached {
        chat: ConversationId::group("g1"),
        message: MessageRef {
            author: ContactId::from(ANA),
            sent_at,
        },
        files: files.into(),
        pending: false,
        held: false,
    }
}

impl Here {
    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(1000);
        let (app, backend) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), features);
        backend.take_asked();
        Self {
            time,
            files: Files::new(Rc::clone(&app)),
            app,
            backend,
            changes: Rc::default(),
        }
    }

    fn new() -> Self {
        Self::with([Feature::Attachments, Feature::AttachmentBackfill])
    }

    fn show(&self, all: &Attached) -> File {
        let count = Rc::clone(&self.changes);
        let changed = move || count.set(count.get() + 1);
        self.files.show(all, &all.files[0], changed)
    }

    fn view(&self, all: &Rc<Attached>, id: &str) -> Viewer {
        let count = Rc::clone(&self.changes);
        let changed = move || count.set(count.get() + 1);
        let frames = Frame::of_message(all, "Ana");
        Viewer::new(&self.files, frames, id, OnceGone::Next, changed)
    }

    /// Keeps a copy of the user's own file.
    fn keep(&mut self, id: &str, data: Vec<u8>) {
        let media = [SentMedia {
            id: id.to_owned(),
            data,
        }];
        let sent = Message::new(ConversationId::group("g1"), ContactId::from("me"), 5);
        let kept = self
            .app
            .app()
            .archive
            .run(move |h| h.commit_outgoing("n", &sent, |_, sent| sent.clone(), &media));
        self.time.block_on(kept).unwrap();
    }

    /// Shows a file that is gone from here.
    fn gone(&mut self, sent_at: Millis) -> File {
        let gone = Error::new(ErrorKind::User, "Could not find attachment with ID: p");
        self.backend.attachment.always(Err(gone));
        let file = self.show(&attached(sent_at, [picture("p")]));
        self.time.settle();
        assert_eq!(file.state(), FileState::Failed(Failure::Missing));
        file
    }

    fn phone_says(&mut self, sent_at: Millis, status: BackfillStatus) {
        let answer = Backfill {
            status,
            attachment_ids: vec!["p".to_owned()],
        };
        let key = (ContactId::from(ANA), sent_at);
        let session = &self.app.stores.session;
        session.update(|s| s.backfills.insert(key, answer));
        self.time.settle();
    }

    fn asked(&self) -> Vec<String> {
        self.backend.take_asked()
    }
}

const ASKED: &str = "ask phone group:g1 ana:5 p";

#[test]
fn a_file_is_fetched_when_it_is_shown_and_once() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let file = here.show(&attached(5, [picture("p")]));
    assert_eq!(file.state(), FileState::Loading);
    here.time.settle();
    assert_eq!(file.media(), Some(some_bytes()));
    assert_eq!(here.changes.get(), 1);
    assert_eq!(here.asked(), ["attachment p"]);
}

#[test]
fn what_came_with_the_message_needs_nobody() {
    let here = Here::with([]);
    let enclosed = Attachment {
        url: Some("data:image/png;base64,AQID".to_owned()),
        ..picture("p")
    };
    let file = here.show(&attached(5, [enclosed]));
    assert_eq!(file.media(), Some(some_bytes()));
    // The bytes are all there is, so there is nothing to fetch again.
    file.is_unreadable();
    assert_eq!(file.state(), FileState::Failed(Failure::Unreadable));
    file.accept();
    assert_eq!(file.media(), Some(some_bytes()));
    assert!(here.asked().is_empty());
}

#[test]
fn an_address_of_a_page_that_is_gone_is_passed_over() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let stale = Attachment {
        url: Some("blob:http://localhost/1".to_owned()),
        ..picture("p")
    };
    let file = here.show(&attached(5, [stale]));
    here.time.settle();
    assert_eq!(file.media(), Some(some_bytes()));
}

#[test]
fn nothing_can_fetch_it_without_a_backend_for_files() {
    let here = Here::with([]);
    let file = here.show(&attached(5, [picture("p")]));
    assert_eq!(file.state(), FileState::Unavailable);
    assert_eq!(file.offer(), None);
}

#[test]
fn what_nobody_looks_at_any_more_is_not_waited_for() {
    let mut here = Here::new();
    let answer = here.backend.attachment.held();
    let file = here.show(&attached(5, [picture("p")]));
    here.time.settle();
    drop(file);
    here.time.settle();
    assert!(answer.is_canceled());
    assert_eq!(here.changes.get(), 0);
}

#[test]
fn a_failure_offers_another_try_that_uses_no_cache() {
    let mut here = Here::new();
    let failed = Error::new(ErrorKind::Unreachable, "");
    here.backend.attachment.once(Err(failed));
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let file = here.show(&attached(5, [picture("p")]));
    here.time.settle();
    assert_eq!(file.state(), FileState::Failed(Failure::Download));
    assert_eq!(file.offer(), Some(Offer::Retry));
    file.accept();
    assert_eq!(file.state(), FileState::Loading);
    here.time.settle();
    assert_eq!(file.media(), Some(some_bytes()));
    assert_eq!(here.asked(), ["attachment p", "attachment p afresh"]);
}

#[test]
fn bytes_that_are_no_picture_are_fetched_again_once() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let file = here.show(&attached(5, [picture("p")]));
    here.time.settle();
    file.is_unreadable();
    assert_eq!(file.state(), FileState::Loading);
    here.time.settle();
    file.is_unreadable();
    assert_eq!(file.state(), FileState::Failed(Failure::Unreadable));
    file.accept();
    here.time.settle();
    file.is_unreadable();
    // Not by itself again.
    assert_eq!(file.state(), FileState::Failed(Failure::Unreadable));
    assert_eq!(here.asked().len(), 3);
}

#[test]
fn the_users_own_file_comes_from_the_copy_kept_here() {
    let mut here = Here::new();
    here.keep("p", vec![1, 2, 3]);
    let own = |id: &str| Attachment {
        original: true,
        ..picture(id)
    };
    let file = here.show(&attached(5, [own("p")]));
    here.time.settle();
    assert_eq!(file.media(), Some(some_bytes()));
    assert!(here.asked().is_empty());
    // One whose copy is gone may still be had from the backend.
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let lost = here.show(&attached(6, [own("q")]));
    here.time.settle();
    assert!(lost.media().is_some());
    assert_eq!(here.asked(), ["attachment q"]);
}

// Held back

#[test]
fn a_strangers_file_waits_until_it_is_let_in() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let request = Attached {
        held: true,
        ..attached(5, [picture("p"), picture("q")])
    };
    let file = here.show(&request);
    let other = here.files.show(&request, &request.files[1], || {});
    here.time.settle();
    assert_eq!(file.state(), FileState::Held);
    assert_eq!(file.offer(), Some(Offer::Download));
    assert!(here.asked().is_empty());
    file.accept();
    here.time.settle();
    assert!(file.media().is_some());
    assert_eq!(other.state(), FileState::Held);
    assert_eq!(here.asked(), ["attachment p"]);
    // It stays let in when its message comes on screen again.
    drop(file);
    let again = here.show(&request);
    here.time.settle();
    assert!(again.media().is_some());
}

#[test]
fn what_came_with_a_strangers_message_waits_too() {
    let here = Here::new();
    let enclosed = Attachment {
        url: Some("data:image/png;base64,AQID".to_owned()),
        ..picture("p")
    };
    let request = Attached {
        held: true,
        ..attached(5, [enclosed])
    };
    assert_eq!(here.show(&request).state(), FileState::Held);
}

#[test]
fn accepting_lets_everything_in_and_blocking_holds_it_back() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let request = Attached {
        held: true,
        ..attached(5, [picture("p")])
    };
    let file = here.show(&request);
    file.set_held(false);
    here.time.settle();
    assert!(file.media().is_some());
    file.set_held(true);
    assert_eq!(file.state(), FileState::Held);
}

// From the phone

#[test]
fn the_phone_is_asked_only_when_the_user_says_so() {
    let mut here = Here::new();
    let file = here.gone(5);
    drop(here.gone(5));
    assert_eq!(here.asked(), ["attachment p", "attachment p"]);
    assert_eq!(file.offer(), Some(Offer::FromPhone));
    file.accept();
    here.time.settle();
    assert_eq!(file.state(), FileState::FromPhone);
    assert_eq!(here.asked(), [ASKED]);
    let local = here.app.stores.local.get();
    assert_eq!(local.backfill_requested("ana\u{0}5"), Some(1000));
}

#[test]
fn a_backend_that_cannot_ask_offers_nothing() {
    let mut here = Here::with([Feature::Attachments]);
    let file = here.gone(5);
    assert_eq!(file.offer(), None);
}

#[test]
fn the_file_is_fetched_when_the_phone_has_it() {
    let mut here = Here::new();
    // It had none the last time it was asked.
    here.phone_says(5, BackfillStatus::Failed);
    let file = here.gone(5);
    file.accept();
    here.time.settle();
    assert_eq!(file.state(), FileState::FromPhone);
    here.phone_says(5, BackfillStatus::Pending);
    assert_eq!(file.state(), FileState::FromPhone);
    here.backend.attachment.always(Ok(Some(some_bytes())));
    here.phone_says(5, BackfillStatus::Ready);
    assert_eq!(file.media(), Some(some_bytes()));
}

#[test]
fn a_phone_without_it_can_be_asked_again() {
    let mut here = Here::new();
    let file = here.gone(5);
    here.asked();
    file.accept();
    here.time.settle();
    here.phone_says(5, BackfillStatus::Failed);
    assert_eq!(file.state(), FileState::Failed(Failure::PhoneHasNone));
    assert_eq!(file.offer(), Some(Offer::Retry));
    file.accept();
    here.time.settle();
    assert_eq!(file.state(), FileState::FromPhone);
    assert_eq!(here.asked(), [ASKED, ASKED]);
    // It finds it after having said that it has none.
    here.phone_says(5, BackfillStatus::Failed);
    here.backend.attachment.always(Ok(Some(some_bytes())));
    here.phone_says(5, BackfillStatus::Ready);
    assert!(file.media().is_some());
}

#[test]
fn a_silent_phone_is_waited_for_two_minutes() {
    let mut here = Here::new();
    let file = here.gone(5);
    file.accept();
    here.time.advance(ANSWER_WITHIN - Duration::from_millis(1));
    assert_eq!(file.state(), FileState::FromPhone);
    here.time.advance(Duration::from_millis(1));
    assert_eq!(file.state(), FileState::Failed(Failure::PhoneIsSilent));
    // Too late: the user was told.
    here.phone_says(5, BackfillStatus::Ready);
    assert_eq!(file.state(), FileState::Failed(Failure::PhoneIsSilent));
}

#[test]
fn a_question_that_did_not_go_out_can_be_asked_again() {
    let mut here = Here::new();
    let file = here.gone(5);
    here.asked();
    let failed = Error::new(ErrorKind::Unreachable, "");
    here.backend.backfill.once(Err(failed));
    file.accept();
    here.time.settle();
    assert_eq!(file.state(), FileState::Failed(Failure::NotAsked));
    file.accept();
    here.time.settle();
    assert_eq!(file.state(), FileState::FromPhone);
    assert_eq!(here.asked(), [ASKED, ASKED]);
}

#[test]
fn the_phone_gets_three_questions_at_once() {
    let mut here = Here::new();
    let files: Vec<_> = (1..=5).map(|at| here.gone(at)).collect();
    here.asked();
    files.iter().for_each(File::accept);
    here.time.settle();
    assert!(files.iter().all(|f| f.state() == FileState::FromPhone));
    assert_eq!(here.asked().len(), 3);
    here.phone_says(2, BackfillStatus::Failed);
    assert_eq!(here.asked(), ["ask phone group:g1 ana:4 p"]);
    // One that nobody looks at any more gives up its turn too.
    drop(files);
    here.time.settle();
    let next = here.gone(6);
    here.asked();
    next.accept();
    here.time.settle();
    assert_eq!(here.asked(), ["ask phone group:g1 ana:6 p"]);
}

// Looked at one by one

fn three() -> Rc<Attached> {
    let document = Attachment {
        content_type: "application/pdf".to_owned(),
        ..picture("doc")
    };
    let named = Attachment {
        file_name: Some("b.png".to_owned()),
        ..picture("b")
    };
    let clip = Attachment {
        content_type: "video/mp4".to_owned(),
        ..picture("c")
    };
    Rc::new(attached(5, [picture("a"), document, named, clip]))
}

#[test]
fn the_viewer_goes_round_the_pictures_and_fetches_only_the_one_on_show() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let viewer = here.view(&three(), "b");
    let says = viewer.says();
    assert_eq!((&*says.title, &*says.caption), ("b.png", "Ana · 2 of 3"));
    assert_eq!(says.missing, Some(("Loading attachment…", None)));
    here.time.settle();
    assert_eq!(viewer.state(), FileState::Ready(some_bytes()));
    assert_eq!(viewer.says().missing, None);
    assert_eq!(here.asked(), ["attachment b"]);

    viewer.next();
    assert!(viewer.says().is_video);
    // On to the next before that one is here.
    viewer.next();
    here.time.settle();
    let says = viewer.says();
    assert_eq!(
        (&*says.title, &*says.caption),
        ("Attachment", "Ana · 1 of 3")
    );
    viewer.previous();
    assert_eq!(viewer.says().caption, "Ana · 3 of 3");
}

#[test]
fn one_alone_has_nowhere_to_go() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let viewer = here.view(&Rc::new(attached(5, [picture("p")])), "p");
    here.time.settle();
    viewer.next();
    viewer.previous();
    here.time.settle();
    let says = viewer.says();
    assert_eq!((&*says.caption, says.is_one_of_many), ("Ana", false));
    assert_eq!(here.asked(), ["attachment p"]);
}

#[test]
fn the_viewer_shows_an_own_picture_as_it_was_sent() {
    let mut here = Here::with([]);
    here.keep("p", vec![9, 9]);
    let own = Attachment {
        original: true,
        url: Some("data:image/png;base64,AQID".to_owned()),
        ..picture("p")
    };
    let all = Rc::new(attached(5, [own]));
    let viewer = here.view(&all, "p");
    // The small one until then.
    assert_eq!(viewer.state(), FileState::Ready(some_bytes()));
    here.time.settle();
    let original = Media {
        bytes: vec![9, 9].into(),
        ..some_bytes()
    };
    assert_eq!(viewer.state(), FileState::Ready(original));
    // And again if the original can't be shown.
    viewer.is_unreadable();
    assert_eq!(viewer.state(), FileState::Ready(some_bytes()));
    // The chat makes do with the small one.
    let tile = here.show(&all);
    here.time.settle();
    assert_eq!(tile.media(), Some(some_bytes()));
}

#[test]
fn the_viewer_says_what_is_missing_and_what_to_do() {
    let mut here = Here::new();
    let request = Rc::new(Attached {
        held: true,
        ..attached(5, [picture("p")])
    });
    let gone = Error::new(ErrorKind::User, "Could not find attachment with ID: p");
    here.backend.attachment.always(Err(gone));
    let viewer = here.view(&request, "p");
    let missing = |viewer: &Viewer| viewer.says().missing.unwrap();
    let held = ("Not downloaded yet", Some(Offer::Download));
    assert_eq!(missing(&viewer), held);
    viewer.accept();
    here.time.settle();
    let gone = ("Not on this device", Some(Offer::FromPhone));
    assert_eq!(missing(&viewer), gone);
    viewer.accept();
    assert_eq!(missing(&viewer), ("Getting it from your phone…", None));
}

#[test]
fn the_viewer_follows_its_message() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let sending = Rc::new(Attached {
        pending: true,
        ..attached(5, [picture("a"), picture("b")])
    });
    let of = |all: Attached| Frame::of_message(&Rc::new(all), "Ana");
    let viewer = here.view(&sending, "b");
    here.time.settle();
    here.asked();
    // It went out: the same picture has another name.
    let sent = attached(6, [picture("a1"), picture("b1")]);
    assert!(viewer.follow(of(sent)));
    here.time.settle();
    assert!(here.asked().is_empty());
    assert_eq!(viewer.says().caption, "Ana · 2 of 2");
    // The one on show went.
    assert!(viewer.follow(of(attached(6, [picture("a1")]))));
    here.time.settle();
    assert_eq!(viewer.says().caption, "Ana");
    assert_eq!(here.asked(), ["attachment a1"]);
    // So did the last.
    assert!(!viewer.follow(of(attached(6, []))));
}

/// Pictures of messages of their own, as in the gallery.
fn run(all: &[Attached]) -> Vec<Frame> {
    let frame = |all: &Attached| Frame {
        key: format!("m{}", all.message.sent_at),
        all: Rc::new(all.clone()),
        file: all.files[0].clone(),
        caption: format!("Ana · at {}", all.message.sent_at),
    };
    all.iter().map(frame).collect()
}

#[test]
fn the_viewer_goes_from_message_to_message() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let [a, b, c] = [(5, "a"), (6, "b"), (7, "c")].map(|(at, id)| attached(at, [picture(id)]));
    let all = run(&[c.clone(), b.clone(), a]);
    let viewer = Viewer::new(&here.files, all, "m6", OnceGone::Nothing, || {});
    here.time.settle();
    assert_eq!((&*viewer.says().caption, viewer.left()), ("Ana · at 6", 1));
    // More came in after it, and one before it.
    let d = attached(8, [picture("d")]);
    let older = attached(4, [picture("z")]);
    let more = run(&[d, c.clone(), b, attached(5, [picture("a")]), older]);
    assert!(viewer.follow(more));
    assert_eq!((&*viewer.says().caption, viewer.left()), ("Ana · at 6", 2));
    assert_eq!(here.asked(), ["attachment b"]);
    viewer.next();
    here.time.settle();
    assert_eq!(viewer.says().caption, "Ana · at 5");
    assert_eq!(here.asked(), ["attachment a"]);
    // Nothing takes the place of the one that is deleted.
    assert!(!viewer.follow(run(&[c])));
}

#[test]
fn in_the_gallery_nothing_else_is_taken_for_one_that_is_deleted() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(some_bytes())));
    let sending = Attached {
        pending: true,
        ..attached(6, [picture("mine")])
    };
    let other = attached(5, [picture("other")]);
    let all = run(&[sending, other.clone()]);
    let viewer = Viewer::new(&here.files, all, "m6", OnceGone::Nothing, || {});
    here.time.settle();
    assert!(!viewer.follow(run(&[other])));
}
