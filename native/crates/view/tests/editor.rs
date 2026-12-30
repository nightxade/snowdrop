//! Editing a message in its place, and the previews of links in what is written.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::cassette::Cassette;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use common::app::app_with;
use futures_util::future::{LocalBoxFuture, ready};
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::backend::{EditResult, FileData, OutgoingFile, OutgoingPreview};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, LinkPreview};
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_view::compose::{
    Composer, Edit, EditGuard, Editor, LinkCard, LinkPicture, Staging, Writing,
};

const NOW: Millis = 1_790_770_800_000;
const REST: Duration = Duration::from_millis(600);
const NOT_SAVED: &str = "Couldn't save the edit. Your text is still here; try again, or cancel.";

/// Finds a title for every address but those with "nothing" in them.
#[derive(Default)]
struct Web(RefCell<Vec<String>>);

impl LinkPreviews for Web {
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Option<OutgoingPreview>> {
        self.0.borrow_mut().push(url.to_owned());
        let found = (!url.contains("nothing")).then(|| OutgoingPreview {
            url: url.to_owned(),
            title: "A page".to_owned(),
            description: None,
            image: Some(OutgoingFile {
                name: "preview".to_owned(),
                content_type: "image/png".to_owned(),
                data: FileData::Memory([1, 2, 3][..].into()),
                size: None,
                voice_note: false,
            }),
        });
        Box::pin(ready(found))
    }
}

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    web: Rc<Web>,
    chat: ConversationId,
    /// How many messages there are: each has a time of its own, and so an id.
    written: Cell<Millis>,
    _guard: EditGuard,
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
        let web = Rc::new(Web::default());
        let (app, backend) = app_with(&time, &spaces, [], Some(Rc::clone(&web) as _));
        let chat = ConversationId::group("g1");
        let members = ["me", "sam"].map(Into::into).to_vec();
        let group = Conversation::group(chat.clone(), "Walks", members);
        app.stores.conversations.update(|c| c.upsert(group));
        app.stores.local.update(|l| l.mark_accepted(&chat, 1));
        let sam = Contact {
            id: "sam".into(),
            name: "Sam".to_owned(),
            ..Contact::default()
        };
        app.stores.contacts.update(|c| c.upsert_many([sam]));
        let messages = &app.stores.messages;
        messages.update(|m| m.replace_window(&chat, Vec::new(), false, false));
        backend.edit.always(Ok(EditResult {
            sent_at: NOW,
            preview: None,
        }));
        Self {
            _guard: EditGuard::new(&app, &chat),
            time,
            app,
            backend,
            web,
            chat,
            written: Cell::new(0),
        }
    }

    /// The user wrote this, and edits it now.
    fn edits(&self, body: &str, change: impl FnOnce(&mut Message)) -> (MessageId, Editor) {
        let mut message = Message::new(
            self.chat.clone(),
            "me".into(),
            NOW - 1000 + self.written.get(),
        );
        self.written.set(self.written.get() + 1);
        body.clone_into(&mut message.body);
        change(&mut message);
        let id = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.append_live(message));
        self.act(&id, OnMessage::Edit);
        let editor = self.editor(&id);
        (id, editor)
    }

    /// The editor of a row that has just come.
    fn editor(&self, id: &MessageId) -> Editor {
        let order = Rc::new(TitleOrder::new("en").unwrap());
        let message = self.message(id);
        Editor::new(&self.app, order, &message)
    }

    fn message(&self, id: &MessageId) -> Rc<Message> {
        self.app.message(&self.chat, id).unwrap()
    }

    fn act(&self, id: &MessageId, what: OnMessage) {
        let action = Action::Message(self.chat.clone(), id.clone(), what);
        self.app.act(action);
    }

    /// What was typed into editors that closed before it was saved.
    fn kept(&self) -> Vec<String> {
        let ui = self.app.stores.ui.get();
        let drafts = ui.parked_drafts(&self.chat);
        drafts.filter_map(|edit| edit.draft.clone()).collect()
    }

    fn is_editing(&self) -> bool {
        self.app.stores.ui.get().editing().is_some()
    }

    fn toasts(&self) -> Vec<String> {
        let ui = self.app.stores.ui.get();
        ui.toasts().iter().map(|t| t.message.clone()).collect()
    }

    /// The edits that went out.
    fn went_out(&self) -> Vec<String> {
        let asked = self.backend.take_asked();
        asked
            .into_iter()
            .filter(|a| a.starts_with("edit "))
            .collect()
    }
}

/// Puts another text in place of all there is, as typing it does.
fn writes(writing: &Writing, text: &str) {
    writing.edit(Edit {
        at: 0,
        removed: writing.text().len(),
        inserted: text,
        brings_back: false,
    });
}

fn page(url: &str) -> LinkPreview {
    LinkPreview {
        url: url.to_owned(),
        title: Some("Its own".to_owned()),
        description: None,
        image: Some(Attachment {
            id: "banner".to_owned(),
            content_type: "image/png".to_owned(),
            ..Attachment::default()
        }),
    }
}

#[test]
fn an_edit_is_saved_without_the_blanks_around_it() {
    let mut here = Here::new();
    let (id, editor) = here.edits("befor", |_| {});
    assert_eq!(editor.writing.text(), "befor");
    let done = Rc::new(Cell::new(0));
    let counts = Rc::clone(&done);
    let _done = editor
        .done
        .subscribe(move |()| counts.set(counts.get() + 1));
    writes(&editor.writing, "  before\n\n");
    editor.save();
    // Pressed twice it is saved once.
    editor.save();
    here.time.settle();
    assert_eq!(here.message(&id).body, "before");
    assert_eq!(here.went_out().len(), 1);
    assert_eq!((done.get(), here.is_editing()), (1, false));
}

#[test]
fn nothing_goes_out_when_nothing_changed() {
    let mut here = Here::new();
    for (now, elsewhere) in [("same ", "same"), ("  ", "same"), ("newer", "newer")] {
        let (id, editor) = here.edits("same", |_| {});
        assert!(here.is_editing());
        let messages = &here.app.stores.messages;
        // It may have been edited on the phone since.
        messages.update(|m| m.update(&here.chat, &id, |m| elsewhere.clone_into(&mut m.body)));
        writes(&editor.writing, now);
        editor.save();
        here.time.settle();
        assert!(!here.is_editing(), "after {now:?}");
        assert_eq!(here.went_out(), Vec::<String>::new());
        let messages = &here.app.stores.messages;
        messages.update(|m| m.remove(&here.chat, &[id]));
    }
}

#[test]
fn what_cannot_be_saved_stays_with_the_reason() {
    let mut here = Here::new();
    let (id, editor) = here.edits("one", |_| {});
    writes(&editor.writing, "two");
    here.backend.edit.once(Err(Error::unsupported("no")));
    editor.save();
    here.time.settle();
    assert_eq!(editor.problem.get().as_deref(), Some(NOT_SAVED));
    assert!(here.is_editing());
    assert_eq!(editor.writing.text(), "two");
    assert_eq!(here.message(&id).body, "one");
    // Again, and it is said no more.
    editor.save();
    assert_eq!(*editor.problem.get(), None);
    here.time.settle();
    assert_eq!(here.message(&id).body, "two");

    let (_, editor) = here.edits("three", |_| {});
    writes(&editor.writing, &"a".repeat(70_000));
    editor.save();
    here.time.settle();
    let why = editor.problem.get().clone().unwrap();
    assert!(why.contains("too long"), "{why}");
}

#[test]
fn a_message_can_become_too_old_while_it_is_edited() {
    let mut here = Here::new();
    let (_, editor) = here.edits("one", |_| {});
    writes(&editor.writing, "two");
    here.time.advance(Duration::from_secs(24 * 60 * 60));
    editor.save();
    here.time.settle();
    let why = editor.problem.get().clone();
    assert_eq!(
        why.as_deref(),
        Some("Messages can only be edited for 24 hours.")
    );
    assert_eq!(here.went_out(), Vec::<String>::new());
}

#[test]
fn what_was_typed_outlives_the_row() {
    let here = Here::new();
    let (id, editor) = here.edits("hi", |_| {});
    writes(&editor.writing, "@S");
    editor.writing.caret_at(Some(2));
    editor.writing.take(0, |place, with| {
        editor.writing.edit(Edit {
            at: place.start,
            removed: place.len(),
            inserted: with,
            brings_back: false,
        });
    });
    let (_, mentions) = editor.writing.outgoing();
    assert_eq!(mentions, ["sam".into()]);
    // Its row left the screen and came back.
    drop(editor);
    let editor = here.editor(&id);
    assert_eq!(editor.writing.text(), "@Sam ");
    assert_eq!(editor.writing.outgoing().1, ["sam".into()]);
    editor.cancel();
    assert!(!here.is_editing());
    here.act(&id, OnMessage::Edit);
    assert_eq!(here.editor(&id).writing.text(), "hi");
}

#[test]
fn a_late_answer_leaves_another_edit_alone() {
    let mut here = Here::new();
    let answer = here.backend.edit.held();
    let (_, first) = here.edits("one", |_| {});
    writes(&first.writing, "two");
    first.save();
    here.time.settle();
    let (_, second) = here.edits("three", |_| {});
    writes(&second.writing, "four");
    let _ = answer.send(Ok(EditResult {
        sent_at: NOW,
        preview: None,
    }));
    here.time.settle();
    assert!(here.is_editing());
    assert_eq!(second.writing.text(), "four");
    // It is saved: nothing is left to go on with.
    assert_eq!(here.kept(), Vec::<String>::new());
}

#[test]
fn an_edit_that_fails_after_its_editor_closed_says_so() {
    let mut here = Here::new();
    let answer = here.backend.edit.held();
    let (_, first) = here.edits("one", |_| {});
    writes(&first.writing, "two");
    first.save();
    here.time.settle();
    let (_, second) = here.edits("three", |_| {});
    let _ = answer.send(Err(Error::new(ErrorKind::Unknown, "no")));
    here.time.settle();
    assert_eq!(*second.problem.get(), None);
    assert_eq!(here.kept(), ["two"]);
    let ui = here.app.stores.ui.get();
    let said: Vec<_> = ui.toasts().iter().map(|toast| &*toast.message).collect();
    assert_eq!(
        said,
        ["Couldn't save the edit. Edit the message again: your text is still there."]
    );
}

#[test]
fn a_cancelled_edit_that_fails_promises_no_text() {
    let mut here = Here::new();
    let answer = here.backend.edit.held();
    let (_, editor) = here.edits("one", |_| {});
    writes(&editor.writing, "two");
    editor.save();
    here.time.settle();
    editor.cancel();
    let _ = answer.send(Err(Error::new(ErrorKind::Unknown, "no")));
    here.time.settle();
    let ui = here.app.stores.ui.get();
    let said: Vec<_> = ui.toasts().iter().map(|toast| &*toast.message).collect();
    assert_eq!(said, ["Couldn't save the edit."]);
}

#[test]
fn an_edit_ends_with_its_message_and_with_its_chat() {
    let here = Here::new();
    let messages = &here.app.stores.messages;
    let (id, _editor) = here.edits("one", |_| {});
    messages.update(|m| m.update(&here.chat, &id, |m| m.deleted = true));
    assert!(!here.is_editing());
    assert_eq!(here.toasts(), ["This message was deleted"]);
    // Gone altogether, as after "delete for me".
    let (id, _editor) = here.edits("two", |_| {});
    messages.update(|m| m.remove(&here.chat, &[id]));
    assert!(!here.is_editing());
    assert_eq!(here.toasts().len(), 2);
    // Nothing can be sent there any more. The bar below says so.
    let (_, _editor) = here.edits("three", |_| {});
    let mut group = here
        .app
        .stores
        .conversations
        .get()
        .get(&here.chat)
        .unwrap()
        .as_ref()
        .clone();
    group.left = true;
    here.app.stores.conversations.update(|c| c.upsert(group));
    assert!(!here.is_editing());
    assert_eq!(here.toasts().len(), 2);
}

// Previews of links

const OWN: &str = "https://example.com/own";

#[test]
fn the_messages_own_preview_goes_along_while_its_link_is_there() {
    let mut here = Here::new();
    let previewed = |message: &mut Message| message.previews = Some(vec![page(OWN)]);
    let (_, editor) = here.edits(&format!("see {OWN}"), previewed);
    {
        let card = editor.link.card.get();
        let Some(LinkCard::Found(card)) = &*card else {
            panic!("{card:?}");
        };
        assert_eq!((&*card.host, &*card.title), ("example.com", "Its own"));
        assert!(matches!(card.picture, Some(LinkPicture::Sent(_))));
    }
    writes(&editor.writing, &format!("look at {OWN}"));
    here.time.advance(REST);
    assert!(here.web.0.borrow().is_empty());
    // Without the link there is no card, and with it there is one again.
    writes(&editor.writing, "look");
    assert_eq!(*editor.link.card.get(), None);
    writes(&editor.writing, OWN);
    assert!(editor.link.card.get().is_some());
    // The user takes it off, and it stays off when the row comes back.
    editor.link.dismiss();
    assert_eq!(*editor.link.card.get(), None);
    let id = here.app.stores.ui.get().editing().unwrap().message.clone();
    assert_eq!(*here.editor(&id).link.card.get(), None);
    editor.save();
    here.time.settle();
    assert_eq!(here.message(&id).previews, None);
}

#[test]
fn a_new_link_is_looked_up_once_the_text_rests() {
    let mut here = Here::new();
    let (id, editor) = here.edits("one", |_| {});
    writes(&editor.writing, "https://example.com/a");
    here.time.advance(REST / 2);
    writes(&editor.writing, "https://www.example.com/ab");
    assert_eq!(*editor.link.card.get(), Some(LinkCard::Fetching));
    here.time.advance(REST);
    here.time.settle();
    assert_eq!(*here.web.0.borrow(), ["https://www.example.com/ab"]);
    {
        let card = editor.link.card.get();
        let Some(LinkCard::Found(card)) = &*card else {
            panic!("{card:?}");
        };
        assert_eq!((&*card.host, &*card.title), ("example.com", "A page"));
        assert!(matches!(card.picture, Some(LinkPicture::Fetched(_))));
    }
    // More words around the same link change nothing.
    writes(&editor.writing, "at https://www.example.com/ab now");
    here.time.advance(REST);
    assert_eq!(here.web.0.borrow().len(), 1);
    editor.save();
    here.time.settle();
    let went = here.went_out();
    assert!(went[0].contains("A page"), "{went:?}");
    drop(editor);

    // One that is still being looked up does not go along.
    here.act(&id, OnMessage::Edit);
    let editor = here.editor(&id);
    writes(&editor.writing, "https://example.com/late");
    editor.save();
    here.time.settle();
    let went = here.went_out();
    assert!(went[0].contains("preview: None"), "{went:?}");
}

#[test]
fn a_message_with_files_has_no_preview() {
    let mut here = Here::new();
    let with_file = |message: &mut Message| {
        message.previews = Some(vec![page(OWN)]);
        message.attachments = vec![Attachment::default()];
    };
    let (_, editor) = here.edits(OWN, with_file);
    assert_eq!(*editor.link.card.get(), None);
    writes(&editor.writing, "https://example.com/other");
    here.time.advance(REST);
    assert!(here.web.0.borrow().is_empty());
}

#[test]
fn a_new_message_takes_the_preview_of_its_first_link_along() {
    let mut here = Here::new();
    let order = Rc::new(TitleOrder::new("en").unwrap());
    let composer = Composer::new(
        &here.app,
        here.chat.clone(),
        order,
        Staging::new(&here.app),
        Rc::new(Cassette::default()),
    );
    writes(&composer.writing, "https://example.com/nothing");
    here.time.advance(REST);
    here.time.settle();
    // A card that says there is nothing helps nobody.
    assert_eq!(*composer.link.card.get(), None);
    writes(
        &composer.writing,
        "https://example.com/a and https://example.com/b",
    );
    here.time.advance(REST);
    here.time.settle();
    composer.send();
    assert_eq!(*composer.link.card.get(), None);
    here.time.settle();
    let sent = here.backend.take_asked().join("\n");
    assert!(sent.contains("A page"), "{sent}");
    assert_eq!(here.web.0.borrow().len(), 2);
    // Taken off, it is not looked up again; without a link that is forgotten.
    writes(&composer.writing, "https://example.com/a");
    composer.link.dismiss();
    here.time.advance(REST);
    assert_eq!(*composer.link.card.get(), None);
    assert_eq!(here.web.0.borrow().len(), 2);
    writes(&composer.writing, "");
    writes(&composer.writing, "https://example.com/a");
    assert_eq!(*composer.link.card.get(), Some(LinkCard::Fetching));
}

#[test]
fn nothing_is_looked_up_when_previews_are_off() {
    let mut here = Here::new();
    let (_, editor) = here.edits("one", |_| {});
    let settings = &here.app.stores.settings;
    settings.update(|s| s.behaviour.link_previews = false);
    writes(&editor.writing, "https://example.com/a");
    here.time.advance(REST);
    assert!(here.web.0.borrow().is_empty());
    assert_eq!(*editor.link.card.get(), None);
    settings.update(|s| s.behaviour.link_previews = true);
    assert_eq!(*editor.link.card.get(), Some(LinkCard::Fetching));
}
