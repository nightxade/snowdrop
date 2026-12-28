//! The composer of a chat: drafts, answers, and what comes back when a message can't be sent.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use common::cassette::Cassette;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::backend::{Feature, FileData, OutgoingFile, OutgoingPoll};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::StickerContent;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::Foot;
use snowdrop_view::compose::{
    Back, Composer, Edit, Hears, NotRecorded, Outcome, Phase, Picked, Staging, Suggestion,
};

const NOW: Millis = 1_790_770_800_000;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    chat: ConversationId,
    staging: Staging,
    microphone: Rc<Cassette>,
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
        let (app, backend) = app_of(&time, &spaces, []);
        let chat = ConversationId::group("g1");
        let members = ["me", "bo", "sam", "sam2"].map(Into::into).to_vec();
        let group = Conversation::group(chat.clone(), "Walks", members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&chat, 1));
        let people = [("bo", "Bo"), ("sam", "Sam"), ("sam2", "Sam")].map(|(id, name)| Contact {
            number: Some(format!("+1202555{:0>4}", id.len())),
            id: id.into(),
            name: name.to_owned(),
            ..Contact::default()
        });
        app.stores.contacts.update(|c| c.upsert_many(people));
        Self {
            staging: Staging::new(&app),
            microphone: Rc::default(),
            time,
            app,
            backend,
            chat,
        }
    }

    fn composer(&self) -> Composer {
        let order = Rc::new(TitleOrder::new("en").unwrap());
        Composer::new(
            &self.app,
            self.chat.clone(),
            order,
            self.staging.clone(),
            Rc::clone(&self.microphone) as _,
        )
    }

    /// Someone wrote this.
    fn wrote(&self, who: &str, body: &str, ago: Millis) -> MessageId {
        let mut message = Message::new(self.chat.clone(), who.into(), NOW - ago);
        body.clone_into(&mut message.body);
        let id = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.append_live(message));
        id
    }

    fn open_window(&self) {
        let messages = &self.app.stores.messages;
        messages.update(|m| m.replace_window(&self.chat, Vec::new(), false, false));
    }

    fn answer(&self, id: &MessageId) {
        let action = Action::Message(self.chat.clone(), id.clone(), OnMessage::Reply);
        self.app.act(action);
    }

    fn draft(&self) -> String {
        self.app.stores.local.get().draft(&self.chat).to_owned()
    }

    /// The texts in the chat that were written here.
    fn shown(&self) -> Vec<Rc<Message>> {
        let messages = self.app.stores.messages.get();
        let window = messages.window(&self.chat).unwrap();
        let mine = window
            .messages()
            .iter()
            .filter(|m| m.author_id == "me".into());
        mine.cloned().collect()
    }
}

/// Types at the end.
fn types(composer: &Composer, text: &str) {
    composer.writing.edit(Edit {
        at: composer.writing.text().len(),
        removed: 0,
        inserted: text,
        brings_back: false,
    });
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
}

/// Takes what is offered first, as the text field would.
fn takes(composer: &Composer, item: usize) {
    composer.writing.take(item, |place, with| {
        composer.writing.edit(Edit {
            at: place.start,
            removed: place.len(),
            inserted: with,
            brings_back: false,
        });
    });
}

#[test]
fn a_message_is_sent_without_the_blanks_around_it() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    let replaced = Rc::new(Cell::new(0));
    let count = Rc::clone(&replaced);
    let _watching = composer
        .writing
        .replaced
        .subscribe(move |()| count.set(count.get() + 1));
    types(&composer, "  \n ");
    composer.send();
    assert_eq!(replaced.get(), 0, "blanks are nothing to send");
    types(&composer, "hello \n\n");
    assert_eq!(here.draft(), "  \n hello \n\n");
    composer.send();
    assert_eq!(
        (composer.writing.text().as_str(), here.draft().as_str()),
        ("", "")
    );
    assert_eq!(replaced.get(), 1);
    here.time.settle();
    let shown = here.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].body, "hello");
}

#[test]
fn someone_picked_from_the_list_is_mentioned_and_someone_typed_is_not() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "@Bo and @b");
    let offered = composer.writing.offered().unwrap();
    assert_eq!(offered.title(), "Members");
    takes(&composer, 0);
    assert_eq!(composer.writing.text(), "@Bo and @Bo ");
    // Opened anew, the draft still knows which of them was picked.
    drop(composer);
    let composer = here.composer();
    composer.send();
    here.time.settle();
    let sent = here.shown().remove(0);
    assert_eq!(sent.body, "@Bo and \u{fffc}");
    assert_eq!(sent.ranges.len(), 1);
}

#[test]
fn a_command_is_offered_at_the_start_and_keeps_what_follows_it() {
    let here = Here::new();
    let composer = here.composer();
    let names = || {
        let offered = composer.writing.offered();
        let items = offered.into_iter().flat_map(|offered| offered.items);
        let names = items.map(|item| match item {
            Suggestion::Command { name, .. } => name,
            _ => "",
        });
        names.collect::<Vec<_>>()
    };
    types(&composer, "/");
    assert_eq!(composer.writing.offered().unwrap().title(), "Commands");
    assert_eq!(names(), ["me", "shrug", "spoiler", "tableflip", "unflip"]);
    types(&composer, "S");
    assert_eq!(names(), ["shrug", "spoiler"]);
    types(&composer, "hr oh well");
    assert!(names().is_empty(), "the name is over");
    composer.writing.caret_at(Some(3));
    takes(&composer, 0);
    assert_eq!(composer.writing.text(), "/shrug oh well");
    let settings = &here.app.stores.settings;
    settings.update(|settings| settings.set_plugin_enabled("slash-basics", false));
    composer.writing.caret_at(Some(3));
    assert!(names().is_empty(), "the plugin was switched off");
}

#[test]
fn a_command_sends_what_it_says() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "/me");
    composer.send();
    let error = composer.around.get().error.clone();
    assert_eq!(error.as_deref(), Some("Usage: /me <action>"));
    assert_eq!(composer.writing.text(), "/me", "it can be finished");

    types(&composer, " waves at @Bo");
    takes(&composer, 0);
    composer.send();
    here.time.settle();
    let sent = here.shown().remove(0);
    let me = here.app.stores.session.get().me.clone().unwrap().name;
    assert_eq!(sent.body, format!("{me} waves at \u{fffc}"));
    assert_eq!(sent.ranges.len(), 2, "in italics, and with whom");
}

#[test]
fn a_command_nobody_knows_is_a_message() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "/nothing of the kind");
    composer.send();
    here.time.settle();
    assert_eq!(here.shown().remove(0).body, "/nothing of the kind");
}

#[test]
fn two_people_of_one_name_can_be_told_apart() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    let offered = composer.writing.offered().unwrap();
    let labels = offered.items.iter().map(|item| match item {
        Suggestion::Person { label, .. } => label.as_str(),
        _ => "",
    });
    let labels: Vec<_> = labels.collect();
    assert_eq!(labels, ["@Bo", "@Sam (0003)", "@Sam (0004)"]);
}

#[test]
fn the_arrows_go_around_and_escape_ends_it_until_something_else_is_typed() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    composer.writing.go(false);
    assert_eq!(composer.writing.offered().unwrap().active, 2);
    composer.writing.go(true);
    assert_eq!(composer.writing.offered().unwrap().active, 0);
    composer.writing.go(true);
    // The caret did not move: the choice stands.
    composer.writing.caret_at(Some(1));
    assert_eq!(composer.writing.offered().unwrap().active, 1);
    types(&composer, "s");
    assert_eq!(composer.writing.offered().unwrap().active, 0);
    composer.writing.dismiss();
    types(&composer, "a");
    assert_eq!(composer.writing.offered(), None);
    types(&composer, " :smile");
    assert_eq!(
        composer.writing.offered().unwrap().title(),
        "Emoji matching"
    );
    composer.writing.caret_at(None);
    assert_eq!(composer.writing.offered(), None);
}

#[test]
fn an_answer_goes_with_the_message_and_is_given_up_when_what_it_answers_is_deleted() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    let answers = composer.around.get().answers.clone();
    assert_eq!(answers.unwrap().name, "Bo");
    types(&composer, "at 7");
    composer.send();
    here.time.settle();
    assert!(composer.around.get().answers.is_none());
    let sent = here.shown().remove(0);
    assert_eq!(sent.quote.as_ref().unwrap().text, "when?");

    let other = here.wrote("bo", "where?", 4_000);
    here.answer(&other);
    types(&composer, "here");
    let messages = &here.app.stores.messages;
    messages.update(|m| m.remove(&here.chat, &[other]));
    assert!(composer.around.get().answers.is_none());
    assert_eq!(composer.writing.text(), "here");
}

#[test]
fn an_answer_is_kept_when_its_message_only_leaves_the_loaded_part() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    here.open_window();
    assert_eq!(composer.around.get().answers.as_ref().unwrap().name, "Bo");
    types(&composer, "at 7");
    composer.send();
    here.time.settle();
    assert_eq!(here.shown()[0].quote.as_ref().unwrap().text, "when?");
}

/// Too long for a message, which is refused before there is one.
fn too_long() -> String {
    "x".repeat(300_000)
}

#[test]
fn what_can_not_be_sent_comes_back_with_its_answer_and_says_why() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    here.answer(&question);
    types(&composer, &too_long());
    composer.send();
    assert_eq!(composer.writing.text(), "");
    here.time.settle();
    assert_eq!(composer.writing.text().len(), 300_000);
    let around = composer.around.get().clone();
    assert_eq!(around.answers.unwrap().name, "Bo");
    assert_eq!(around.error.unwrap(), "This message is too long to send.");
    types(&composer, "y");
    assert!(composer.around.get().error.is_none());
}

#[test]
fn nothing_newer_is_written_over_by_what_comes_back() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, &too_long());
    composer.send();
    types(&composer, "newer");
    here.time.settle();
    assert_eq!(composer.writing.text(), "newer");

    // It comes back into a composer that was opened meanwhile.
    types(&composer, &too_long());
    composer.send();
    drop(composer);
    let composer = here.composer();
    assert_eq!(composer.writing.text(), "");
    here.time.settle();
    assert!(composer.writing.text().len() > 300_000);
}

#[test]
fn a_message_that_failed_stays_in_the_chat_and_not_in_the_composer() {
    let mut here = Here::new();
    here.open_window();
    let down = Error::new(ErrorKind::SendFailed, "down");
    here.backend.send.always(Err(down));
    let composer = here.composer();
    types(&composer, "hello");
    composer.send();
    here.time.settle();
    assert_eq!(composer.writing.text(), "");
    assert_eq!(here.shown().len(), 1);
    assert!(composer.around.get().error.is_none());
}

#[test]
fn escape_leads_back_to_what_is_answered_and_else_to_the_newest_message() {
    let mut here = Here::new();
    here.open_window();
    let question = here.wrote("bo", "when?", 5_000);
    let composer = here.composer();
    let is_answer = || here.app.stores.ui.get().reply(&here.chat).is_some();
    let local = &here.app.stores.local;
    let is_marked = || {
        let local = local.get();
        local
            .conversation(&here.chat)
            .is_some_and(|c| c.marked_unread)
    };
    local.update(|l| l.set_marked_unread(&here.chat, true));
    here.answer(&question);
    // The answer goes with the first, but it takes one more for the chat to be read.
    assert_eq!(composer.leave(), Back::ToAnswered(question.clone()));
    assert!(!is_answer());
    assert!(is_marked());
    here.answer(&question);
    types(&composer, "x");
    assert_eq!(composer.leave(), Back::ToAnswered(question.clone()));
    assert!(is_answer());
    composer.cancel_answer();
    assert_eq!(composer.leave(), Back::ToNewest);
    assert!(is_marked());
    assert_eq!(composer.writing.text(), "x");
    composer.writing.edit(Edit {
        at: 0,
        removed: 1,
        inserted: "",
        brings_back: false,
    });
    assert_eq!(composer.leave(), Back::ToNewest);
    here.time.settle();
    assert!(!is_marked());
    assert_eq!(composer.leave(), Back::ToNewest);
}

#[test]
fn the_newest_message_that_can_be_edited_is_opened_from_an_empty_composer() {
    let here = Here::new();
    here.open_window();
    let day = 24 * 60 * 60 * 1000;
    here.wrote("me", "too old", 3 * day);
    let composer = here.composer();
    assert_eq!(composer.edit_last(), None);
    let mine = here.wrote("me", "mine", 9_000);
    here.wrote("bo", "theirs", 8_000);
    types(&composer, "x");
    assert_eq!(composer.edit_last(), None);
    here.app
        .stores
        .local
        .update(|l| l.set_draft(&here.chat, ""));
    let composer = here.composer();
    assert_eq!(composer.edit_last(), Some(mine.clone()));
    assert_eq!(here.app.stores.ui.get().editing().unwrap().message, mine);
}

#[test]
fn who_is_typing_is_said() {
    let here = Here::new();
    let composer = here.composer();
    assert_eq!(composer.around.get().placeholder, "Message #Walks");
    let typing = |who: &str, on| {
        let typing = &here.app.stores.typing;
        typing.update(|t| t.set(&here.chat, &who.into(), on, NOW));
    };
    typing("me", true);
    assert_eq!(composer.around.get().typing, None);
    typing("bo", true);
    typing("sam", true);
    let said = composer.around.get().typing.clone().unwrap();
    assert_eq!(said, "Bo and Sam are typing…");
}

#[test]
fn a_group_that_was_left_has_no_composer() {
    let here = Here::new();
    let (foot, _watching) = Foot::follow(&here.app, &here.chat);
    assert_eq!(*foot.get(), Some(Foot::Composer));
    let group = here.app.stores.conversations.get().get(&here.chat).cloned();
    let group = group.unwrap().as_ref().clone();
    let left = Conversation {
        left: true,
        ..group.clone()
    };
    here.app.stores.conversations.update(|c| c.upsert(left));
    assert_eq!(*foot.get(), Some(Foot::Left));
    let blocked = Conversation {
        blocked: true,
        ..group
    };
    here.app.stores.conversations.update(|c| c.upsert(blocked));
    let now = foot.get().clone();
    let Some(Foot::Request(request)) = now else {
        panic!("it is blocked");
    };
    assert!(request.blocked);
    assert_eq!(request.detail.unwrap(), "Group · 4 members");
}

#[test]
fn after_two_mentions_a_third_is_offered() {
    let here = Here::new();
    let composer = here.composer();
    types(&composer, "@");
    takes(&composer, 0);
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
    types(&composer, "and @");
    takes(&composer, 1);
    composer
        .writing
        .caret_at(Some(composer.writing.text().len()));
    assert_eq!(composer.writing.text(), "@Bo and @Sam (0003) ");
    types(&composer, "@");
    assert!(composer.writing.offered().is_some());
}

// Files

fn picked(name: &str, bytes: u64) -> Picked {
    Picked {
        file: OutgoingFile {
            name: name.to_owned(),
            content_type: "image/png".to_owned(),
            data: FileData::Memory([1, 2][..].into()),
            size: None,
            voice_note: false,
        },
        bytes,
    }
}

fn names(here: &Here) -> Vec<String> {
    let files = here.staging.files(&here.chat);
    files
        .iter()
        .map(|staged| staged.file.name.clone())
        .collect()
}

#[test]
fn files_go_out_without_text_and_wait_in_their_chat_until_then() {
    let mut here = Here::new();
    here.open_window();
    here.wrote("me", "before", 1000);
    let composer = here.composer();
    composer.attach(vec![picked("a.png", 2), picked("b.png", 2)]);
    // Another chat was opened meanwhile.
    drop(composer);
    let composer = here.composer();
    assert_eq!(names(&here), ["a.png", "b.png"]);
    // It is not empty: Up does not edit, and Escape does not mark as read.
    assert_eq!(composer.edit_last(), None);
    let first = here.staging.files(&here.chat)[0].id;
    here.staging.measured(&here.chat, first, (40, 30));
    let second = here.staging.files(&here.chat)[1].id;
    composer.detach(second);
    composer.send();
    assert_eq!(names(&here), Vec::<String>::new());
    here.time.settle();
    let shown = here.shown();
    let sent = shown.iter().find(|m| !m.attachments.is_empty()).unwrap();
    assert_eq!(sent.body, "");
    let file = &sent.attachments[0];
    assert_eq!((file.width, file.height), (Some(40), Some(30)));
}

#[test]
fn what_cannot_be_sent_is_not_added_and_named() {
    let here = Here::new();
    let composer = here.composer();
    composer.attach(vec![picked("none.png", 0), picked("some.png", 2)]);
    assert_eq!(names(&here), ["some.png"]);
    let says = || composer.around.get().error.clone().unwrap();
    assert_eq!(says(), "“none.png” is empty.");
    composer.attach(vec![picked("more.png", 2); 32]);
    assert_eq!(names(&here).len(), 32);
    assert_eq!(
        says(),
        "“more.png” isn’t added: a message has at most 32 files."
    );
}

#[test]
fn files_come_back_when_nothing_went_out_unless_there_are_others() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    // It is gone from the disk.
    let gone = || {
        let mut gone = picked("gone.png", 2);
        gone.file.data = FileData::Disk("/nowhere/at/all".into());
        vec![gone]
    };
    composer.attach(gone());
    composer.send();
    here.time.settle();
    assert_eq!(names(&here), ["gone.png"]);
    assert!(composer.around.get().error.is_some());
    composer.send();
    composer.attach(vec![picked("other.png", 2)]);
    here.time.settle();
    assert_eq!(names(&here), ["other.png"]);
}

#[test]
fn a_deleted_chat_takes_its_files_along() {
    let here = Here::new();
    here.composer().attach(vec![picked("a.png", 2)]);
    let stores = &here.app.stores;
    // It only left the list.
    stores
        .conversations
        .update(|c| c.remove_many(std::slice::from_ref(&here.chat)));
    assert_eq!(names(&here), ["a.png"]);
    stores.local.update(|l| l.mark_deleted(&here.chat, NOW));
    let other = Conversation::group(ConversationId::group("g2"), "Other", Vec::new());
    stores.conversations.update(|c| c.upsert(other));
    assert_eq!(names(&here), Vec::<String>::new());
}

// Stickers and polls

fn turtle() -> StickerContent {
    StickerContent {
        pack_id: "ab12".to_owned(),
        sticker_id: 7,
        emoji: Some("🐢".to_owned()),
        url: None,
        backup_attachment: None,
    }
}

#[test]
fn a_sticker_goes_at_once_with_the_answer_and_without_the_draft() {
    let mut here = Here::new();
    here.open_window();
    let theirs = here.wrote("bo", "look", 1000);
    let composer = here.composer();
    types(&composer, "half a thou");
    here.answer(&theirs);
    composer.send_sticker(turtle());
    here.time.settle();
    let shown = here.shown();
    let sent = shown.iter().find(|m| m.sticker.is_some()).unwrap();
    assert!(sent.quote.is_some());
    assert_eq!(here.draft(), "half a thou");
    assert_eq!(composer.around.get().answers, None);
    let local = here.app.stores.local.get();
    assert_eq!(local.recent_stickers()[0].sticker_id, 7);
}

#[test]
fn a_sticker_that_did_not_go_out_gives_the_answer_back() {
    let mut here = Here::new();
    here.open_window();
    let theirs = here.wrote("bo", "look", 1000);
    let composer = here.composer();
    here.answer(&theirs);
    // The chat can't be sent into any more.
    here.app.stores.conversations.update(|c| {
        let mut chat = Conversation::clone(c.get(&here.chat).unwrap());
        chat.blocked = true;
        c.upsert(chat);
    });
    composer.send_sticker(turtle());
    here.time.settle();
    assert!(composer.around.get().answers.is_some());
    assert!(composer.around.get().error.is_some());
}

#[test]
fn a_poll_goes_out_unless_the_connection_has_none() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "still here");
    let poll = OutgoingPoll {
        question: "Where?".to_owned(),
        options: vec!["Here".to_owned(), "There".to_owned()],
        allow_multiple: false,
    };
    composer.send_poll(poll.clone());
    here.time.settle();
    let error = composer.around.get().error.clone();
    assert_eq!(error.as_deref(), Some("This connection can't send polls."));
    here.backend
        .features
        .set([Feature::Polls].into_iter().collect());
    composer.send_poll(poll);
    here.time.settle();
    assert_eq!(composer.around.get().error, None);
    let shown = here.shown();
    assert!(shown.iter().any(|message| message.poll.is_some()));
    assert_eq!(here.draft(), "still here");
}

// Voice notes

const ALONE: &str = "A voice message must have only one attachment.";

fn error(composer: &Composer) -> Option<String> {
    composer.around.get().error.clone()
}

fn phase(composer: &Composer) -> Phase {
    composer.recording.get().phase
}

fn note() -> Picked {
    Picked {
        bytes: 3,
        file: OutgoingFile {
            name: "a.txt".to_owned(),
            content_type: "text/plain".to_owned(),
            data: FileData::Memory(b"abc"[..].into()),
            size: None,
            voice_note: false,
        },
    }
}

impl Here {
    /// It records already.
    fn recording(&mut self) -> Composer {
        self.open_window();
        let composer = self.composer();
        composer.record();
        self.time.settle();
        assert_eq!(phase(&composer), Phase::Recording);
        composer
    }

    fn voice_notes(&self) -> Vec<Rc<Message>> {
        let mut shown = self.shown();
        shown.retain(|m| m.attachments.iter().any(|file| file.voice_note));
        shown
    }
}

#[test]
fn a_voice_note_is_recorded_and_sent() {
    let mut here = Here::new();
    here.open_window();
    let theirs = here.wrote("bo", "how was it?", 1000);
    let composer = here.composer();
    here.answer(&theirs);
    composer.record();
    assert_eq!(phase(&composer), Phase::Starting);
    here.time.settle();
    assert_eq!(
        composer.recording.get().since,
        Some(here.app.app().runtime.now())
    );
    here.microphone.speaks(1);
    here.microphone.speaks(2);
    assert_eq!(composer.recording.get().levels, [120, 120]);
    composer.finish_recording(Outcome::Send);
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert_eq!(phase(&composer), Phase::Idle);
    let sent = here.voice_notes().remove(0);
    assert!(sent.quote.is_some());
    assert_eq!(sent.body, "");
    let file = &sent.attachments[0];
    assert_eq!(file.file_name.as_deref(), Some("voice-note.mp3"));
    assert_eq!(file.content_type, "audio/mpeg");
    assert!(here.staging.files(&here.chat).is_empty());
}

#[test]
fn a_recording_that_is_kept_waits_alone_and_is_sent_later() {
    let mut here = Here::new();
    let composer = here.recording();
    here.microphone.speaks(3);
    composer.finish_recording(Outcome::Keep);
    here.time.settle();
    assert!(!here.microphone.is_on());
    let kept = here.staging.voice(&here.chat).unwrap();
    assert_eq!(kept.wave.unwrap().levels, [10, 200]);
    // Nothing goes with it, and no other takes its place.
    composer.attach(vec![note()]);
    assert_eq!(error(&composer).as_deref(), Some(ALONE));
    composer.record();
    here.time.settle();
    assert_eq!(phase(&composer), Phase::Idle);
    assert_eq!(here.staging.files(&here.chat).len(), 1);
    composer.send();
    here.time.settle();
    assert_eq!(here.voice_notes().len(), 1);
    assert!(here.staging.files(&here.chat).is_empty());
    assert_eq!(error(&composer), None);
}

#[test]
fn a_recording_that_is_stopped_is_kept_if_there_is_any() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    composer.record();
    composer.stop_recording();
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert_eq!(phase(&composer), Phase::Idle);
    assert!(here.staging.voice(&here.chat).is_none());
    composer.record();
    here.time.settle();
    here.microphone.speaks(3);
    composer.stop_recording();
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert!(here.staging.voice(&here.chat).is_some());
    assert!(here.voice_notes().is_empty());
}

#[test]
fn a_recording_is_thrown_away() {
    let mut here = Here::new();
    let composer = here.recording();
    here.microphone.speaks(5);
    composer.cancel_recording();
    assert!(!here.microphone.is_on());
    assert_eq!(phase(&composer), Phase::Idle);
    // Before the microphone was on.
    composer.record();
    composer.cancel_recording();
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert_eq!(phase(&composer), Phase::Idle);
    // Before it was finished.
    composer.record();
    here.time.settle();
    here.microphone.speaks(5);
    composer.finish_recording(Outcome::Send);
    assert_eq!(phase(&composer), Phase::Finishing);
    composer.cancel_recording();
    here.time.settle();
    // A slip of the hand.
    composer.record();
    here.time.settle();
    composer.finish_recording(Outcome::Send);
    here.time.settle();
    assert_eq!(phase(&composer), Phase::Idle);
    assert!(here.voice_notes().is_empty());
    assert!(here.staging.files(&here.chat).is_empty());
    assert_eq!(error(&composer), None);
}

#[test]
fn whoever_goes_to_another_chat_is_not_listened_to() {
    let mut here = Here::new();
    let composer = here.recording();
    here.microphone.speaks(5);
    drop(composer);
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert!(here.staging.files(&here.chat).is_empty());
}

#[test]
fn after_an_hour_the_recording_is_kept() {
    let mut here = Here::new();
    let composer = here.recording();
    here.microphone.speaks(3599);
    assert!(here.microphone.is_on());
    here.microphone.speaks(3600);
    here.time.settle();
    assert!(!here.microphone.is_on());
    assert!(here.staging.voice(&here.chat).is_some());
    let says = "Recording stopped at the one hour limit. Send it or cancel.";
    assert_eq!(error(&composer).as_deref(), Some(says));
}

#[test]
fn what_keeps_it_from_being_recorded_is_said() {
    let mut here = Here::new();
    let composer = here.recording();
    here.microphone.speaks(5);
    here.microphone.hears(Hears::Broke);
    assert!(!here.microphone.is_on());
    assert_eq!(phase(&composer), Phase::Idle);
    let says = "The voice recorder stopped working. Try again.";
    assert_eq!(error(&composer).as_deref(), Some(says));

    here.microphone
        .fails
        .replace(Some(NotRecorded::NoMicrophone));
    composer.record();
    here.time.settle();
    assert_eq!(phase(&composer), Phase::Idle);
    let says = "No microphone found. Connect one and try again.";
    assert_eq!(error(&composer).as_deref(), Some(says));
}

#[test]
fn nothing_is_recorded_over_what_is_there() {
    let mut here = Here::new();
    here.open_window();
    let composer = here.composer();
    types(&composer, "hello");
    composer.record();
    assert_eq!(phase(&composer), Phase::Idle);
    assert_eq!(error(&composer), None);
    composer.writing.edit(Edit {
        at: 0,
        removed: 5,
        inserted: "",
        brings_back: false,
    });
    composer.attach(vec![note()]);
    composer.record();
    assert_eq!(phase(&composer), Phase::Idle);
    assert_eq!(error(&composer).as_deref(), Some(ALONE));
    let first = here.staging.files(&here.chat)[0].id;
    composer.detach(first);
    composer.record();
    here.time.settle();
    composer.attach(vec![note()]);
    assert!(here.staging.files(&here.chat).is_empty());
    assert_eq!(phase(&composer), Phase::Recording);
}

#[test]
fn a_recording_is_not_lost_with_the_message_it_answers() {
    let mut here = Here::new();
    here.open_window();
    let theirs = here.wrote("bo", "how was it?", 1000);
    let composer = here.composer();
    here.answer(&theirs);
    composer.record();
    here.time.settle();
    here.microphone.speaks(4);
    // Deleted with nobody looking.
    here.app
        .stores
        .ui
        .update(|ui| ui.set_reply(&here.chat, Some(MessageId::pending("gone")), None));
    composer.finish_recording(Outcome::Send);
    here.time.settle();
    assert!(here.voice_notes().is_empty());
    assert!(here.staging.voice(&here.chat).is_some());
    assert!(error(&composer).unwrap().contains("is gone"));
}
