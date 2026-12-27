//! Exporting, freeing up space and clearing.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::app::{app_of, app_on};
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::Store;
use snowdrop_core::archive::Step as Next;
use snowdrop_core::backend::{FileData, Media, OutgoingFile, SendResult};
use snowdrop_core::computer::DiskUse;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_core::storage::Secret;
use snowdrop_core::stores::session::HistoryImport;
use snowdrop_core::testing::{FakeBackend, FakeComputer, FakeStorage, TestRuntime};
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::numbers::Numbers;
use snowdrop_view::settings::data::{
    Age, Measured, SaveFile, SentPhotos, Step, clear, disk_use, disk_words, export, import,
    recent_log, reset,
};

const NOW: i64 = 1_790_782_200_000;
const DAY: i64 = 86_400_000;

fn numbers() -> Rc<Numbers> {
    Rc::new(Numbers::new("en-GB").unwrap())
}

fn nothing() -> Value {
    json!({"spaces":{},"rail":[]})
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

/// A photo sent in a group at this time.
fn send_photo(time: &mut TestRuntime, app: &Rc<Snowdrop>, fake: &FakeBackend, at: i64) {
    let group = Conversation::group(walks(), "Walks", vec!["me".into()]);
    app.stores.conversations.update(|chats| chats.upsert(group));
    fake.send.once(Ok(SendResult {
        sent_at: at,
        attachments: Some(vec![Attachment {
            id: format!("sent{at}"),
            content_type: "image/png".into(),
            ..Attachment::default()
        }]),
        ..SendResult::default()
    }));
    let photo = OutgoingFile {
        name: "photo.png".into(),
        content_type: "image/png".into(),
        data: FileData::Memory(vec![7; 3000].into()),
        size: Some((3, 4)),
        voice_note: false,
    };
    let draft = OutgoingDraft {
        files: vec![photo],
        ..OutgoingDraft::text(walks(), "look")
    };
    let app = Rc::clone(app);
    time.block_on(async move { app.send.send(draft).await })
        .unwrap();
}

#[test]
fn photos_are_counted_asked_about_and_freed() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, fake) = app_of(&time, &nothing(), []);
    send_photo(&mut time, &app, &fake, NOW - 100 * DAY);
    send_photo(&mut time, &app, &fake, NOW - DAY);
    let photos = SentPhotos::new(&app, &numbers());
    assert_eq!(photos.now.get().about(), "Measuring…");
    assert!(!photos.now.get().can_start());
    time.settle();
    assert_eq!(photos.now.get().about(), "5.9 KB");

    photos.choose(Age::Year);
    photos.start();
    assert_eq!(photos.now.get().step, Step::Checking(0));
    time.settle();
    let none = Some(Ok("None older than a year.".to_owned()));
    assert_eq!(photos.now.get().result, none);

    photos.choose(Age::Quarter);
    assert_eq!(photos.now.get().result, None);
    photos.start();
    time.settle();
    let Step::Asking(found) = photos.now.get().step else {
        panic!("there is one");
    };
    assert_eq!(found.photos, 1);
    let (title, body) = photos.now.get().question(found, &numbers());
    assert_eq!(title, "Free up 3.0 KB?");
    assert!(body.contains("copies of 1 photo you sent more than 90 days ago."));
    photos.cancel();
    assert_eq!(photos.now.get().step, Step::Idle);

    photos.start();
    time.settle();
    photos.free();
    assert_eq!(photos.now.get().step.button(), "Freeing…");
    time.settle();
    let freed = Some(Ok("Freed 3.0 KB from 1 photo.".to_owned()));
    assert_eq!(photos.now.get().result, freed);
    assert_eq!(photos.now.get().about(), "3.0 KB");

    photos.choose(Age::All);
    photos.start();
    time.settle();
    photos.free();
    time.settle();
    assert_eq!(photos.now.get().about(), "None");
    assert!(!photos.now.get().can_choose());
}

#[test]
fn a_look_that_fails_says_so() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, fake) = app_of(&time, &nothing(), []);
    send_photo(&mut time, &app, &fake, NOW - DAY);
    let photos = SentPhotos::new(&app, &numbers());
    time.settle();
    app.app().archive.script([Next::Fail]);
    photos.start();
    time.settle();
    let why = photos.now.get().result.clone().unwrap().unwrap_err();
    assert_eq!(why, "Couldn’t free up space: the disk is full");
    assert_eq!(photos.now.get().step, Step::Idle);
}

type Saved = Rc<RefCell<Vec<(String, Media)>>>;

fn saving() -> (SaveFile, Saved) {
    let saved = Saved::default();
    let into = Rc::clone(&saved);
    let save: SaveFile = Rc::new(move |name, media| {
        into.borrow_mut().push((name, media));
        Box::pin(std::future::ready(Ok(())))
    });
    (save, saved)
}

fn toasts(app: &Snowdrop) -> Vec<String> {
    let ui = app.stores.ui.get();
    ui.toasts()
        .iter()
        .map(|toast| toast.message.clone())
        .collect()
}

#[test]
fn a_plain_export_is_named_after_the_day() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, fake) = app_of(&time, &nothing(), []);
    send_photo(&mut time, &app, &fake, NOW - DAY);
    let (save, saved) = saving();
    let doing = Store::new(None);
    export(&app, &numbers(), save, None, doing.clone());
    assert_eq!(doing.get().as_deref(), Some("Preparing…"));
    time.settle();
    assert_eq!(*doing.get(), None);
    let saved = saved.borrow();
    assert_eq!(saved[0].0, "snowdrop-history-2026-09-30.json");
    let data: Value = serde_json::from_slice(&saved[0].1.bytes).unwrap();
    assert_eq!(data["conversations"][0]["title"], "Walks");
    assert_eq!(toasts(&app), ["Exported 1 messages"]);
}

#[test]
fn an_export_with_a_passphrase_is_never_written_in_the_open() {
    let mut time = TestRuntime::starting_at(NOW);
    let storage = Rc::new(FakeStorage::default());
    let kept = Rc::clone(&storage);
    let (app, _) = app_on(&time, &nothing(), [], move |parts| {
        parts.storage = Some(kept);
    });
    let (save, saved) = saving();
    let run = |time: &mut TestRuntime| {
        let passphrase = Some(Secret::new("for the file"));
        export(
            &app,
            &numbers(),
            Rc::clone(&save),
            passphrase,
            Store::new(None),
        );
        time.settle();
    };
    storage
        .broken
        .replace(Some(Error::new(ErrorKind::Internal, "no luck")));
    run(&mut time);
    assert!(saved.borrow().is_empty());
    assert_eq!(toasts(&app), ["Export failed: no luck"]);
    run(&mut time);
    let saved = saved.borrow();
    assert_eq!(saved[0].0, "snowdrop-history-2026-09-30.snowdrop-export");
    assert!(saved[0].1.bytes.starts_with(b"sealed {"));
}

#[test]
fn the_computer_tells_of_its_disk_and_the_log() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, _) = app_of(&time, &nothing(), []);
    assert_eq!(time.block_on(disk_use(&app)), Measured::Never);
    assert_eq!(
        time.block_on(recent_log(&app)).unwrap(),
        "No log lines yet."
    );

    let computer = Rc::new(FakeComputer::default());
    let kept = Rc::clone(&computer);
    let (app, _) = app_on(&time, &nothing(), [], move |parts| {
        parts.computer = Some(kept);
    });
    computer.disk.set(DiskUse {
        used: 3 << 20,
        available: 2 << 40,
    });
    computer.log.replace("INFO it began".to_owned());
    let disk = time.block_on(disk_use(&app));
    let told = "3.0 MB of about 2.0 TB available to Snowdrop on this computer.";
    assert_eq!(disk_words(disk), told);
    assert_eq!(time.block_on(recent_log(&app)).unwrap(), "INFO it began");

    // The log follows the setting.
    assert!(!computer.is_verbose.get());
    let settings = &app.stores.settings;
    settings.update(|s| s.behaviour.verbose_logging = true);
    assert!(computer.is_verbose.get());
}

#[test]
fn an_import_is_told_while_there_is_something_to_tell() {
    let numbers = numbers();
    let of = |now: &HistoryImport| import(now, &numbers);
    assert_eq!(of(&HistoryImport::Idle), None);
    let running = of(&HistoryImport::Importing {
        percent: 40,
        imported: 12,
    });
    let running = running.unwrap();
    assert_eq!(running.percent, Some(40));
    assert!(running.about.ends_with("— 40% so far."));
    let done = of(&HistoryImport::Done { imported: 12_045 }).unwrap();
    assert!(done.about.ends_with("(12,045 messages)."));
    let failed = |detail: &str| {
        of(&HistoryImport::Failed {
            percent: 1,
            imported: 0,
            error: Error::new(ErrorKind::Unknown, detail),
        })
        .unwrap()
    };
    assert!(failed("").can_retry);
    assert_eq!(
        failed("").about,
        "Importing your phone's message history failed."
    );
    assert_eq!(failed("It stopped.").about, "It stopped.");
}

#[test]
fn clearing_and_resetting_say_what_went_wrong() {
    let mut time = TestRuntime::starting_at(NOW);
    let (app, fake) = app_of(&time, &nothing(), []);
    send_photo(&mut time, &app, &fake, NOW - DAY);
    let count = |time: &mut TestRuntime| {
        let chat = walks();
        let count = app.app().archive.run(move |history| history.count(&chat));
        time.block_on(count).unwrap()
    };
    app.app().archive.script([Next::Fail]);
    let why = time.block_on(clear(&app)).unwrap_err();
    assert_eq!(why, "Couldn’t clear the history: the disk is full");
    assert_eq!(count(&mut time), 1);
    time.block_on(clear(&app)).unwrap();
    assert_eq!(count(&mut time), 0);

    app.stores.settings.update(|s| {
        s.appearance.zoom = 1.2;
        s.appearance.strong_focus = true;
    });
    time.block_on(reset(&app)).unwrap();
    let settings = app.stores.settings.get();
    assert!((settings.appearance.zoom - 1.0).abs() < f64::EPSILON);
    assert!(settings.appearance.strong_focus);
}
