//! Voice notes: one plays at a time, the next one follows, and what silences them. The sounds are
//! the test's own; the waveforms are those of the TypeScript (`native/oracle`).

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use common::app::app_of;
use futures_util::future::{LocalBoxFuture, ready};
use serde::Deserialize;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media, MessageRef};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Seq;
use snowdrop_domain::message::Attachment;
use snowdrop_domain::{ContactId, ConversationId, Message};
use snowdrop_view::{
    Active, Files, Going, Levels, Rate, Sound, SoundState, Sounds, VoiceNote, Voices, Wave, bars,
};

// Waveforms

#[derive(Deserialize)]
struct Case {
    input: Clip,
    output: Drawn,
}

#[derive(Deserialize)]
struct Clip {
    parts: Vec<Part>,
    bars: usize,
}

#[derive(Deserialize)]
struct Part {
    samples: usize,
    loud: f32,
}

#[derive(Deserialize)]
struct Drawn {
    levels: Vec<u8>,
    bars: Vec<f64>,
}

#[test]
fn a_waveform_is_that_of_the_typescript() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/waveforms.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    for Case { input, output } in cases {
        let mut levels = Levels::default();
        for part in &input.parts {
            let sample = |at: usize| {
                if at.is_multiple_of(5) {
                    -part.loud
                } else {
                    part.loud
                }
            };
            let samples: Vec<_> = (0..part.samples).map(sample).collect();
            // In pieces, as a decoder gives them.
            samples.chunks(333).for_each(|piece| levels.push(piece));
        }
        let levels = levels.finish();
        assert_eq!(levels, output.levels);
        let drawn = bars(&levels, input.bars);
        assert_eq!(drawn.len(), output.bars.len());
        for (drawn, expected) in drawn.iter().zip(output.bars) {
            assert!((drawn - expected).abs() < 1e-9, "{drawn} {expected}");
        }
    }
}

// Playback

struct Tape {
    state: Cell<SoundState>,
    position: Cell<Duration>,
    speed: Cell<f64>,
    did: RefCell<Vec<&'static str>>,
    changed: Box<dyn Fn()>,
}

impl Tape {
    fn is_now(&self, state: SoundState) {
        self.state.set(state);
        (self.changed)();
    }
}

/// Ten seconds of whatever it was given.
struct Playing(Rc<Tape>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.did.borrow_mut().push("gone");
    }
}

impl Sound for Playing {
    fn state(&self) -> SoundState {
        self.0.state.get()
    }

    fn play(&self) {
        self.0.did.borrow_mut().push("play");
    }

    fn pause(&self) {
        self.0.did.borrow_mut().push("pause");
    }

    fn seek(&self, to: Duration) {
        self.0.position.set(to);
    }

    fn set_speed(&self, speed: f64) {
        self.0.speed.set(speed);
    }

    fn position(&self) -> Duration {
        self.0.position.get()
    }

    fn length(&self) -> Option<Duration> {
        (self.0.state.get() != SoundState::Opening).then_some(Duration::from_secs(10))
    }
}

#[derive(Default)]
struct Tapes {
    all: RefCell<Vec<Rc<Tape>>>,
    waves: Cell<usize>,
}

impl Sounds for Tapes {
    fn open(
        &self,
        _: Arc<[u8]>,
        changed: Box<dyn Fn()>,
    ) -> LocalBoxFuture<'static, Option<Box<dyn Sound>>> {
        let tape = Rc::new(Tape {
            state: Cell::new(SoundState::Opening),
            position: Cell::default(),
            speed: Cell::default(),
            did: RefCell::default(),
            changed,
        });
        self.all.borrow_mut().push(Rc::clone(&tape));
        Box::pin(ready(Some(Box::new(Playing(tape)) as Box<dyn Sound>)))
    }

    fn wave(&self, _: Arc<[u8]>) -> LocalBoxFuture<'static, Wave> {
        self.waves.set(self.waves.get() + 1);
        Box::pin(ready(Wave::default()))
    }
}

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    tapes: Rc<Tapes>,
    voices: Voices,
    chat: ConversationId,
}

const HOUR: i64 = 3_600_000;

fn sound(id: &str, name: Option<&str>) -> Attachment {
    Attachment {
        id: id.to_owned(),
        content_type: "audio/aac".to_owned(),
        file_name: name.map(str::to_owned),
        ..Attachment::default()
    }
}

fn some_bytes() -> Media {
    Media {
        content_type: "audio/aac".to_owned(),
        bytes: vec![1, 2, 3].into(),
    }
}

fn here_in(chat: ConversationId, conversation: Conversation) -> Here {
    let time = TestRuntime::starting_at(common::NOW);
    let spaces = json!({ "spaces": {}, "rail": [] });
    let (app, backend) = app_of(&time, &spaces, [Feature::Attachments]);
    app.stores
        .conversations
        .update(|c| c.upsert_many([conversation]));
    backend.attachment.always(Ok(Some(some_bytes())));
    backend.take_asked();
    let tapes = Rc::<Tapes>::default();
    let files = Files::new(Rc::clone(&app));
    let voices = Voices::new(&files, Rc::clone(&tapes) as _);
    Here {
        time,
        app,
        backend,
        tapes,
        voices,
        chat,
    }
}

fn here() -> Here {
    let chat = ConversationId::group("walks");
    let members = vec!["me".into(), "bo".into()];
    let group = Conversation::group(chat.clone(), "Walks".to_owned(), members);
    let here = here_in(chat, group);
    let local = &here.app.stores.local;
    local.update(|l| l.mark_accepted(&here.chat, 1));
    here
}

impl Here {
    fn message(&self, who: &str, number: i32, files: Vec<Attachment>) -> Message {
        Message {
            seq: Some(Seq::from(number)),
            attachments: files,
            ..Message::new(self.chat.clone(), who.into(), HOUR * i64::from(number))
        }
    }

    /// Bo's note, a word, a song, and notes of both.
    fn notes(&self) -> Vec<Message> {
        vec![
            self.message("bo", 1, vec![sound("one", None)]),
            self.message("bo", 2, vec![]),
            self.message("bo", 3, vec![sound("song", Some("song.mp3"))]),
            self.message("me", 4, vec![sound("two", None)]),
            self.message("bo", 5, vec![sound("three", None)]),
        ]
    }

    fn show(&self, messages: Vec<Message>, more_after: bool) {
        let store = &self.app.stores.messages;
        store.update(|m| m.replace_window(&self.chat, messages, false, more_after));
    }

    fn store(&mut self, messages: Vec<Message>) {
        let kept = self.app.app().archive.run(move |h| {
            for message in messages {
                h.upsert(message, |_, new| new)?;
            }
            Ok(())
        });
        self.time.block_on(kept).unwrap();
    }

    fn active(&self) -> Option<Active> {
        self.voices.playback.get().active.clone()
    }

    /// The file that plays, or will, and how far that is.
    fn now(&self) -> Option<(String, Going)> {
        let active = self.active()?;
        Some((active.note.file.id.clone(), active.going))
    }

    fn tape(&self, number: usize) -> Rc<Tape> {
        Rc::clone(&self.tapes.all.borrow()[number])
    }

    /// The one that was opened last is ready.
    fn last_is(&mut self, state: SoundState) {
        self.time.settle();
        let tape = Rc::clone(self.tapes.all.borrow().last().unwrap());
        tape.is_now(state);
        self.time.settle();
    }
}

fn note(message: &Message) -> VoiceNote {
    VoiceNote {
        chat: message.conversation_id.clone(),
        id: message.id.clone(),
        message: Some(MessageRef::to(message)),
        file: message.attachments[0].clone(),
    }
}

#[allow(clippy::unnecessary_wraps, reason = "to compare with what may be none")]
fn is(id: &str, going: Going) -> Option<(String, Going)> {
    Some((id.to_owned(), going))
}

#[test]
fn a_note_is_heard_once_it_is_open_and_counts_as_played_then() {
    let mut here = here();
    let notes = here.notes();
    let first = note(&notes[0]);
    here.show(notes, false);
    assert!(here.voices.is_unplayed(&first));
    here.voices.play(&first, None, None);
    assert_eq!(here.now(), is("one", Going::Soon));
    here.time.settle();
    assert_eq!(here.backend.take_asked(), ["attachment one"]);
    assert!(here.voices.is_unplayed(&first));
    here.last_is(SoundState::Ready);
    assert_eq!(here.now(), is("one", Going::Playing));
    assert!(!here.voices.is_unplayed(&first));
    assert_eq!(here.active().unwrap().length, Some(Duration::from_secs(10)));
    // How far it is, while it plays.
    here.tape(0).position.set(Duration::from_secs(2));
    here.time.advance(Duration::from_millis(100));
    assert_eq!(here.active().unwrap().position, Duration::from_secs(2));
}

#[test]
fn an_own_note_is_never_unplayed_and_what_is_here_is_not_fetched() {
    let mut here = here();
    let own = note(&here.notes()[3]);
    assert!(!here.voices.is_unplayed(&own));
    here.voices.play(&own, Some(some_bytes()), None);
    here.last_is(SoundState::Ready);
    assert!(here.backend.take_asked().is_empty());
    let local = here.app.stores.local.get();
    assert!(!local.voice_note_played(&format!("me\0{}", 4 * HOUR)));
}

#[test]
fn one_plays_at_a_time() {
    let mut here = here();
    let notes = here.notes();
    here.voices.play(&note(&notes[0]), None, None);
    here.last_is(SoundState::Ready);
    here.voices.play(&note(&notes[4]), None, None);
    assert_eq!(here.tape(0).did.take(), ["play", "gone"]);
    here.last_is(SoundState::Ready);
    assert_eq!(here.now(), is("three", Going::Playing));
}

#[test]
fn it_pauses_and_goes_on_from_there() {
    let mut here = here();
    let first = note(&here.notes()[0]);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    here.voices.pause();
    assert_eq!(here.now(), is("one", Going::Paused));
    here.voices.resume();
    assert_eq!(here.now(), is("one", Going::Playing));
    here.voices.pause();
    here.voices.play(&first, None, None);
    assert_eq!(here.now(), is("one", Going::Playing));
    let did = here.tape(0).did.take();
    assert_eq!(did, ["play", "pause", "play", "pause", "play"]);
    assert_eq!(here.tapes.all.borrow().len(), 1);
}

#[test]
fn paused_while_it_opens_it_stays_silent() {
    let mut here = here();
    let first = note(&here.notes()[0]);
    here.voices.play(&first, None, None);
    here.voices.pause();
    here.last_is(SoundState::Ready);
    assert_eq!(here.now(), is("one", Going::Paused));
    assert!(here.voices.is_unplayed(&first));
    assert!(here.tape(0).did.borrow().is_empty());
    here.voices.resume();
    assert_eq!(here.now(), is("one", Going::Playing));
}

#[test]
fn it_begins_where_it_was_asked_to_and_goes_where_it_is_sent() {
    let mut here = here();
    let first = note(&here.notes()[0]);
    here.voices.play(&first, None, Some(0.25));
    here.last_is(SoundState::Opening);
    assert_eq!(here.tape(0).position.get(), Duration::ZERO);
    here.last_is(SoundState::Ready);
    assert_eq!(here.active().unwrap().position, Duration::from_millis(2500));
    for (to, place) in [(0.5, 5), (7.0, 10), (-1.0, 0)] {
        here.voices.seek(to);
        assert_eq!(here.active().unwrap().position, Duration::from_secs(place));
    }
}

#[test]
fn the_speed_goes_round_and_is_kept_for_the_next_note() {
    let mut here = here();
    let notes = here.notes();
    here.voices.play(&note(&notes[0]), None, None);
    here.last_is(SoundState::Ready);
    let mut speeds = Vec::new();
    for _ in 0..5 {
        here.voices.next_rate();
        speeds.push(here.tape(0).speed.get().to_string());
    }
    assert_eq!(speeds, ["1.5", "2", "0.5", "1", "1.5"]);
    assert_eq!(here.voices.playback.get().rate, Rate::Faster);
    here.voices.play(&note(&notes[4]), None, None);
    here.time.settle();
    assert_eq!(here.tape(1).speed.get().to_string(), "1.5");
}

#[test]
fn what_cannot_be_played_says_so_until_the_next_try() {
    let mut here = here();
    let first = note(&here.notes()[0]);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Failed);
    assert_eq!(here.now(), None);
    assert!(here.voices.playback.get().has_failed(&first));
    here.voices.play(&first, None, None);
    assert!(!here.voices.playback.get().has_failed(&first));
    here.voices.stop();
    let gone = Error::new(ErrorKind::User, "Could not find attachment with ID: one");
    here.backend.attachment.always(Err(gone));
    here.voices.play(&first, None, None);
    here.time.settle();
    assert!(here.voices.playback.get().has_failed(&first));
    assert!(here.voices.is_unplayed(&first));
}

// The one after it

#[test]
fn the_next_note_follows_and_after_the_last_there_is_silence() {
    let mut here = here();
    let notes = here.notes();
    let first = note(&notes[0]);
    here.show(notes, false);
    here.voices.play(&first, None, None);
    for id in ["one", "two", "three"] {
        here.last_is(SoundState::Ready);
        assert_eq!(here.now(), is(id, Going::Playing));
        here.last_is(SoundState::Ended);
    }
    assert_eq!(here.now(), None);
}

#[test]
fn one_that_was_moved_to_its_end_stays_there() {
    let mut here = here();
    let notes = here.notes();
    let first = note(&notes[0]);
    here.show(notes, false);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    here.voices.pause();
    here.voices.seek(1.0);
    here.last_is(SoundState::Ended);
    assert_eq!(here.now(), is("one", Going::Paused));
    assert_eq!(here.active().unwrap().position, Duration::from_secs(10));
}

#[test]
fn it_says_whose_voice_it_is() {
    let here = here();
    let notes = here.notes();
    assert_eq!(here.voices.speaker(&note(&notes[3])), "You");
    assert_eq!(here.voices.speaker(&note(&notes[0])), "Unknown contact");
}

#[test]
fn a_deleted_note_is_passed_over() {
    let mut here = here();
    let mut notes = here.notes();
    let first = note(&notes[0]);
    notes[3].deleted = true;
    here.show(notes, false);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    here.last_is(SoundState::Ended);
    assert_eq!(here.now(), is("three", Going::Soon));
}

#[test]
fn the_next_one_is_found_in_the_history() {
    let mut here = here();
    let first = here.message("bo", 1, vec![sound("one", None)]);
    let mut all = vec![first.clone()];
    all.extend((2..80).map(|n| here.message("bo", n, vec![])));
    all.push(here.message("bo", 80, vec![sound("far", None)]));
    here.store(all);
    // The reader is elsewhere, and then where the note is but not the next one.
    for shown in [vec![], vec![first.clone()]] {
        here.show(shown, true);
        here.voices.play(&note(&first), None, None);
        here.last_is(SoundState::Ready);
        here.last_is(SoundState::Ended);
        assert_eq!(here.now(), is("far", Going::Soon));
        here.voices.stop();
    }
}

#[test]
fn a_strangers_next_note_waits_for_the_user() {
    let stranger = ContactId::from("stranger");
    let chat = ConversationId::direct(&stranger);
    let conversation = Conversation::direct(&"me".into(), &stranger, "Someone");
    let mut here = here_in(chat, conversation);
    let messages: Vec<_> = [(1, "one"), (2, "two")]
        .map(|(n, id)| here.message("stranger", n, vec![sound(id, None)]))
        .into();
    let first = note(&messages[0]);
    here.show(messages, false);
    here.voices.play(&first, Some(some_bytes()), None);
    here.last_is(SoundState::Ready);
    here.last_is(SoundState::Ended);
    assert_eq!(here.now(), None);
    assert!(here.backend.take_asked().is_empty());
}

#[test]
fn a_note_started_meanwhile_is_not_replaced() {
    let mut here = here();
    let notes = here.notes();
    let (first, last) = (note(&notes[0]), note(&notes[4]));
    here.show(notes, false);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    here.tape(0).is_now(SoundState::Ended);
    here.voices.play(&last, None, None);
    here.time.settle();
    assert_eq!(here.now(), is("three", Going::Soon));
}

// What silences it

#[test]
fn it_stops_when_its_message_goes_but_not_for_another() {
    let mut here = here();
    let notes = here.notes();
    let (first, own, last) = (note(&notes[0]), note(&notes[3]), note(&notes[4]));
    here.show(notes, false);
    let messages = here.app.stores.messages.clone();
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    messages.update(|m| m.remove(&here.chat, std::slice::from_ref(&last.id)));
    assert_eq!(here.now(), is("one", Going::Playing));
    messages.update(|m| m.update(&here.chat, &first.id, |m| m.deleted = true));
    assert_eq!(here.now(), None);
    here.voices.play(&own, None, None);
    here.last_is(SoundState::Ready);
    messages.update(|m| m.remove(&here.chat, std::slice::from_ref(&own.id)));
    assert_eq!(here.now(), None);
}

#[test]
fn it_goes_on_when_its_chat_is_left_and_stops_when_the_user_signs_out() {
    let mut here = here();
    let notes = here.notes();
    let first = note(&notes[0]);
    here.show(notes, false);
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    let stores = here.app.stores.clone();
    stores.messages.update(|m| m.close_window(&here.chat));
    assert_eq!(here.now(), is("one", Going::Playing));
    stores.ui.update(|ui| ui.set_signing_out(true));
    assert_eq!(here.now(), None);
    stores.ui.update(|ui| ui.set_signing_out(false));
    here.voices.play(&first, None, None);
    here.last_is(SoundState::Ready);
    stores.session.update(|session| session.me = None);
    assert_eq!(here.now(), None);
    // The sound itself, not only what is shown of it.
    assert!(here.tape(1).did.borrow().contains(&"gone"));
}

#[test]
fn an_own_note_plays_on_when_it_is_sent() {
    let mut here = here();
    let before = note(&here.notes()[3]);
    here.voices.play(&before, Some(some_bytes()), None);
    here.last_is(SoundState::Ready);
    let mut sent = before.clone();
    sent.file.id = "sent".to_owned();
    here.voices.is_sent_as(&before, &sent);
    assert_eq!(here.now(), is("sent", Going::Playing));
    assert_eq!(here.tapes.all.borrow().len(), 1);
}

#[test]
fn a_waveform_is_worked_out_once() {
    let mut here = here();
    let first = note(&here.notes()[0]);
    assert!(here.voices.known_wave(&first).is_none());
    for _ in 0..2 {
        let (voices, first) = (here.voices.clone(), first.clone());
        let wave = async move { voices.wave(&first, &some_bytes()).await };
        assert!(here.time.block_on(wave).is_some());
    }
    assert_eq!(here.tapes.waves.get(), 1);
}

#[test]
fn a_recording_is_heard_before_it_is_sent_and_nothing_follows_it() {
    let mut here = here();
    here.show(here.notes(), false);
    let draft = VoiceNote::unsent(here.chat.clone(), 1);
    assert_eq!(here.voices.speaker(&draft), "Voice message");
    assert!(!here.voices.is_unplayed(&draft));
    here.voices.play(&draft, Some(some_bytes()), None);
    here.last_is(SoundState::Ready);
    assert!(here.active().is_some());
    here.last_is(SoundState::Ended);
    assert_eq!(here.active(), None);

    // Only it is silenced when it goes.
    here.voices.play(&draft, Some(some_bytes()), None);
    here.voices
        .silence(&VoiceNote::unsent(here.chat.clone(), 2));
    assert!(here.active().is_some());
    here.voices.silence(&draft);
    assert_eq!(here.active(), None);
}
