//! Plays a recorded story and compares every step.

mod event;
#[path = "../../../demo/tests/common/plain.rs"]
mod plain;
mod state;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{AvatarChange, GroupChange, NewGroup, OutgoingPoll, ProfileUpdate};
use snowdrop_core::error::{Error, Outcome, Result};
use snowdrop_core::services::identities::{Loaded, Verification};
use snowdrop_core::services::send::{EditPreview, OutgoingDraft, PollOutcome};
use snowdrop_core::stores::spaces::RailEntry;
use snowdrop_domain::conversation::{GroupLinkMode, GroupPermission, MuteState};
use snowdrop_domain::message::Quote;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

use crate::common::Fixture;
use plain::{digest, plain};

#[derive(Deserialize)]
struct Story {
    latency: u64,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    acts: Vec<Value>,
    answers: Value,
    changed: BTreeMap<String, Value>,
}

type Names = Vec<(String, String)>;
type Answers = Rc<RefCell<BTreeMap<String, Value>>>;

struct Player {
    f: Fixture,
    /// What is made up at random, and the name the recording has for it.
    names: Names,
    known: BTreeMap<String, Value>,
    answers: Answers,
    /// The safety number each person's dialog shows.
    numbers: Rc<RefCell<BTreeMap<ContactId, String>>>,
    acts: usize,
}

/// Plays `story`, and stops at the first step that goes differently.
pub fn play(story: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{story}.json"));
    let text = std::fs::read_to_string(path).expect("recorded");
    let story: Story = serde_json::from_str(&text).expect("a story");
    let mut player = Player::new(Duration::from_millis(story.latency));
    for (at, step) in story.steps.into_iter().enumerate() {
        player.take(at, step);
    }
}

fn named(text: &str, names: &Names) -> String {
    let replace = |text: String, (real, name): &(String, String)| text.replace(real, name);
    names.iter().fold(text.to_owned(), replace)
}

impl Player {
    fn new(latency: Duration) -> Self {
        let mut f = Fixture::with(Rc::default(), latency);
        let settings = &f.app.stores.settings;
        settings.update(|s| s.connection.mock_liveliness = false);
        f.start().expect("the demo starts");
        Self {
            f,
            names: Names::new(),
            known: BTreeMap::new(),
            answers: Rc::default(),
            numbers: Rc::default(),
            acts: 0,
        }
    }

    fn take(&mut self, at: usize, step: Step) {
        let told = Value::from(step.acts.clone());
        for act in step.acts {
            let act = self.with_ids(&act);
            self.act(&act);
        }
        self.f.time.settle();
        self.find_names();
        let answers = json!(std::mem::take(&mut *self.answers.borrow_mut()));
        let answers = self.in_names(&answers);
        assert_eq!(answers, step.answers, "step {at}: the answers to {told}");
        let mut now = BTreeMap::new();
        for (key, value) in state::of(&self.f.app, &self.f.disk) {
            now.insert(named(&key, &self.names), self.in_names(&plain(value)));
        }
        let mut keys: Vec<&String> = now.keys().chain(self.known.keys()).collect();
        keys.extend(step.changed.keys());
        keys.sort();
        keys.dedup();
        let mut wrong = Vec::new();
        for key in keys {
            let (was, is) = (self.known.get(key), now.get(key));
            let recorded = step.changed.get(key);
            let same = match recorded {
                None => was == is,
                Some(Value::Null) => is.is_none_or(Value::is_null),
                Some(Value::String(sha)) if at == 0 => {
                    is.is_some_and(|v| *sha == format!("sha:{}", digest(&v.to_string())))
                }
                Some(value) => is == Some(value),
            };
            if !same {
                let show = |v: Option<&Value>| v.map_or("nothing".to_owned(), Value::to_string);
                let expected = recorded.or(was);
                wrong.push(format!(
                    "{key}\n    there: {}\n    here:  {}",
                    show(expected),
                    show(is)
                ));
            }
        }
        assert!(
            wrong.is_empty(),
            "step {at}, after {told}:\n  {}",
            wrong.join("\n  ")
        );
        self.known = now;
    }

    fn in_names(&self, value: &Value) -> Value {
        let text = named(&value.to_string(), &self.names);
        serde_json::from_str(&text).expect("still JSON")
    }

    /// The ids here that a recorded act means.
    fn with_ids(&self, act: &Value) -> Value {
        // The longest first: `nonce-1` is also the start of `nonce-12`.
        let mut ids: Names = self
            .names
            .iter()
            .map(|(r, n)| (n.clone(), r.clone()))
            .collect();
        ids.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        serde_json::from_str(&named(&act.to_string(), &ids)).expect("still JSON")
    }

    // What there is

    fn count(&self, prefix: &str) -> usize {
        let is_one = |name: &&(String, String)| {
            let rest = name.1.strip_prefix(prefix);
            rest.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        };
        self.names.iter().filter(is_one).count()
    }

    fn name_of(&self, real: &str) -> Option<String> {
        let found = self.names.iter().find(|(r, _)| r == real);
        found.map(|(_, name)| name.clone())
    }

    fn find_names(&mut self) {
        let app = Rc::clone(&self.f.app);
        let spaces = app.spaces.get();
        let rail = spaces.data().rail();
        let in_rail = rail.iter().flat_map(|entry| match entry {
            RailEntry::Space(id) => std::slice::from_ref(id),
            RailEntry::Folder(folder) => &folder.spaces,
        });
        for id in in_rail {
            let space = self.name_of(id.as_str()).unwrap_or_else(|| {
                let name = format!("space-{}", self.count("space-") + 1);
                self.names.push((id.as_str().to_owned(), name.clone()));
                name
            });
            let categories = spaces.data().get(id).map(|s| &s.categories);
            for (at, category) in categories.into_iter().flatten().enumerate() {
                if self.name_of(category.id.as_str()).is_none() {
                    let name = format!("{space}.{}", at + 1);
                    self.names.push((category.id.as_str().to_owned(), name));
                }
            }
        }
        let conversations = app.stores.conversations.get();
        let messages = app.stores.messages.get();
        let mut chats: Vec<&ConversationId> = conversations.all().map(|c| &c.id).collect();
        chats.sort();
        for chat in chats {
            let window = messages.window(chat).into_iter();
            let loaded = window.flat_map(snowdrop_core::stores::messages::Window::messages);
            for message in loaded.chain(conversations.last_message(chat)) {
                if let Some(nonce) = message
                    .nonce
                    .as_deref()
                    .filter(|n| self.name_of(n).is_none())
                {
                    let name = format!("nonce-{}", self.count("nonce-") + 1);
                    self.names.push((nonce.to_owned(), name));
                }
            }
        }
    }

    // What happens

    fn answer_with<T: Into<Value> + 'static>(&mut self, work: impl Future<Output = T> + 'static) {
        let at = (self.acts - 1).to_string();
        let answers = Rc::clone(&self.answers);
        let runtime = self.f.time.runtime.clone();
        let answered = async move {
            let answer = work.await.into();
            answers.borrow_mut().insert(at, answer);
        };
        runtime.spawn(answered).detach();
    }

    fn message(&self, act: &Value) -> Message {
        let messages = self.f.app.stores.messages.get();
        let found = messages.message(&of(act, "chat"), &of(act, "id"));
        Message::clone(found.expect("the message is loaded"))
    }

    fn act(&mut self, act: &Value) {
        self.acts += 1;
        let what: String = of(act, "do");
        if what == "wait" {
            self.f.advance(of(act, "ms"));
            return;
        }
        let app = Rc::clone(&self.f.app);
        match what.as_str() {
            "open" | "older" | "newer" | "present" | "read" | "select" | "jump" => {
                self.read(&what, act, &app);
            }
            "send" | "retry" | "discard" | "edit" | "poll" | "timer" | "typing" => {
                self.write(&what, act, &app);
            }
            "react" | "unsend" | "adminDelete" | "deleteForMe" | "endPoll" | "pin" | "vote" => {
                self.change(&what, act, &app);
            }
            "pinChat" | "mute" | "archive" | "markUnread" | "draft" | "note" | "command" => {
                self.arrange(&what, act, &app);
            }
            "deliver" | "event" | "fail" | "newKey" | "refuse" | "stop" | "start" | "lively" => {
                self.world(&what, act, &app);
            }
            _ => self.people(&what, act, &app),
        }
    }

    fn done(&mut self) {
        self.answer_with(async { Value::Null });
    }

    fn read(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let chat: ConversationId = of(act, "chat");
        match what {
            "open" => self.answer_with(nothing(app.history.open(&chat))),
            "older" => self.answer_with(nothing(app.history.load_older(&chat))),
            "newer" => self.answer_with(nothing(app.history.load_newer(&chat))),
            "present" => self.answer_with(nothing(app.history.jump_to_present(&chat))),
            "jump" => self.answer_with(app.history.jump_to(&chat, &of(act, "id"))),
            "read" => {
                let app = Rc::clone(app);
                self.answer_with(async move {
                    match app.sync.reads().mark_read(&chat).await {
                        Ok(receipts) => {
                            receipts.settled().await;
                            Value::Null
                        }
                        Err(error) => failed(&error),
                    }
                });
            }
            _ => {
                app.stores
                    .ui
                    .update(|ui| ui.select_conversation(&chat, None));
                self.done();
            }
        }
    }

    fn write(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let chat: ConversationId = of(act, "chat");
        match what {
            "send" => {
                let quoted: Option<MessageId> = maybe(act, "reply");
                let quote = quoted.map(|id| {
                    let messages = app.stores.messages.get();
                    let to = messages.message(&chat, &id).expect("it is loaded");
                    Quote {
                        author_id: to.author_id.clone(),
                        sent_at: to.sent_at,
                        text: to.body.clone(),
                        ranges: None,
                        attachments: None,
                        sticker: None,
                    }
                });
                let draft = OutgoingDraft {
                    mentions: maybe(act, "mentions").unwrap_or_default(),
                    quote,
                    ..OutgoingDraft::text(chat, of::<String>(act, "text"))
                };
                let sent = app.send.send(draft);
                self.answer_with(async move { answer(sent.await.map(|n| n.is_some())) });
            }
            "retry" => {
                let sent = app.send.retry(&of::<String>(act, "nonce"));
                self.answer_with(async move { answer(sent.await) });
            }
            "discard" => {
                let gone = app.send.discard(&chat, &of::<String>(act, "nonce"));
                self.answer_with(async move { answer(gone.await) });
            }
            "edit" => {
                let (id, text) = (of(act, "id"), of(act, "text"));
                let edit = app
                    .send
                    .edit(&chat, &id, text, Vec::new(), EditPreview::Keep);
                self.answer_with(async move { answer(edit.await) });
            }
            "poll" => {
                let poll = OutgoingPoll {
                    question: of(act, "question"),
                    options: of(act, "options"),
                    allow_multiple: of(act, "multiple"),
                };
                let sent = app.send.send_poll(chat, poll);
                self.answer_with(async move { answer(sent.await.map(|n| n.is_some())) });
            }
            "timer" => self.answer_with(app.send.set_expire_timer(&chat, of(act, "seconds"))),
            _ => {
                app.send.set_typing(&chat, of(act, "on"));
                self.done();
            }
        }
    }

    fn change(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let target = self.message(act);
        let poll = |outcome: Result<PollOutcome>| match outcome {
            Ok(outcome) => Value::from(kebab(&format!("{outcome:?}"))),
            Err(error) => failed(&error),
        };
        match what {
            "react" => {
                let sent = app
                    .send
                    .toggle_reaction(&target, &of::<String>(act, "emoji"));
                self.answer_with(async move { answer(sent.await) });
            }
            "unsend" => {
                let sent = app.send.delete_for_everyone(&target);
                self.answer_with(async move { answer(sent.await) });
            }
            "adminDelete" => {
                let sent = app.send.admin_delete(&target);
                self.answer_with(async move { answer(sent.await) });
            }
            "deleteForMe" => {
                let gone = app.send.delete_for_me(&target);
                self.answer_with(async move { answer(gone.await) });
            }
            "pin" => {
                let sent = app.send.pin(&target, of(act, "on"));
                self.answer_with(async move { answer(sent.await) });
            }
            "vote" => {
                let sent = app
                    .send
                    .vote_poll(&target, &of::<Vec<usize>>(act, "options"));
                self.answer_with(async move { poll(sent.await) });
            }
            _ => {
                let sent = app.send.end_poll(&target);
                self.answer_with(async move { poll(sent.await) });
            }
        }
    }

    fn people(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let chat = || -> ConversationId { of(act, "chat") };
        let who = || -> ContactId { of(act, "who") };
        match what {
            "accept" => self.answer_with(app.requests.accept(&chat())),
            "remove" => self.answer_with(app.requests.remove(&chat())),
            "block" => self.answer_with(app.requests.block(&chat())),
            "unblock" => self.answer_with(app.requests.unblock(&chat())),
            "group" => {
                let changed = app.groups.update(&chat(), group_change(&act["change"]));
                self.answer_with(async move { why(changed.await) });
            }
            "makeGroup" => {
                let made = app.groups.create(NewGroup {
                    title: of(act, "title"),
                    members: of(act, "members"),
                    avatar: None,
                });
                self.answer_with(async move {
                    match made.await {
                        Ok(id) => id.to_string(),
                        Err(refused) => refused.to_string(),
                    }
                });
            }
            "leave" => {
                let left = app.groups.leave(&chat(), of(act, "admins"));
                self.answer_with(async move { why(left.await) });
            }
            "profile" => {
                let profile = &act["profile"];
                let saved = app.profile.save(ProfileUpdate {
                    given_name: of(profile, "givenName"),
                    family_name: of(profile, "familyName"),
                    about: of(profile, "about"),
                    about_emoji: of(profile, "aboutEmoji"),
                    avatar: AvatarChange::Keep,
                });
                self.answer_with(async move { why(saved.await) });
            }
            "safety" => {
                let (loading, numbers) = (app.identities.load(who()), Rc::clone(&self.numbers));
                let who = who();
                self.answer_with(async move {
                    match loading.await {
                        Loaded::Ready(number) => {
                            numbers.borrow_mut().insert(who, number.digits);
                            "ready"
                        }
                        Loaded::None => "none",
                        Loaded::Failed => "failed",
                    }
                });
            }
            "verify" => {
                let digits = self.numbers.borrow().get(&who()).cloned();
                let marked = app.identities.verify(who(), digits.unwrap_or_default());
                self.answer_with(async move {
                    match marked.await {
                        Verification::Done => "ok",
                        Verification::Changed => "changed",
                        Verification::Failed => "failed",
                    }
                });
            }
            "unverify" => self.answer_with(app.identities.clear_verification(who())),
            "approve" => self.answer_with(app.identities.approve_all(vec![who()])),
            _ => panic!("the player does not know {what}"),
        }
    }

    fn arrange(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let chat = || -> ConversationId { of(act, "chat") };
        let on = || -> bool { of(act, "on") };
        let local = &app.stores.local;
        match what {
            "pinChat" => local.update(|l| l.set_pinned(&chat(), on())),
            "mute" => {
                let muted = if on() {
                    MuteState::Forever
                } else {
                    MuteState::Unmuted
                };
                local.update(|l| l.set_muted(&chat(), muted));
            }
            "archive" => local.update(|l| l.set_archived(&chat(), on())),
            "markUnread" => local.update(|l| l.set_marked_unread(&chat(), on())),
            "draft" => local.update(|l| l.set_draft(&chat(), &of::<String>(act, "text"))),
            "note" => local.update(|l| l.set_note(&of(act, "who"), &of::<String>(act, "text"))),
            _ => {
                let run = app.commands.execute(&of::<String>(act, "id"));
                let run = async move {
                    run.await;
                };
                self.f.time.runtime.spawn(run).detach();
            }
        }
        self.done();
    }

    fn world(&mut self, what: &str, act: &Value, app: &Rc<Snowdrop>) {
        let demo = self.f.demo();
        match what {
            "deliver" => demo.deliver(of(act, "message")),
            "event" => demo.emit(event::read(&of::<String>(act, "name"), &act["payload"])),
            "fail" => {
                let error = Error::new(of(act, "kind"), "made up");
                demo.fail_next(error.outcome(Outcome::NotSent));
            }
            "newKey" => demo.change_identity(&of(act, "who")),
            "refuse" => demo.refuse_account(),
            "stop" => {
                let app = Rc::clone(app);
                return self.answer_with(nothing(async move { app.sync.stop().await }));
            }
            "start" => {
                let app = Rc::clone(app);
                return self.answer_with(async move { answer(app.sync.start().await) });
            }
            _ => {
                let settings = &app.stores.settings;
                settings.update(|s| s.connection.mock_liveliness = of(act, "on"));
            }
        }
        self.done();
    }
}

fn of<T: DeserializeOwned>(from: &Value, field: &str) -> T {
    let value = from[field].clone();
    serde_json::from_value(value).unwrap_or_else(|e| panic!("{field} of {from}: {e}"))
}

fn maybe<T: DeserializeOwned>(from: &Value, field: &str) -> Option<T> {
    from.get(field).map(|_| of(from, field))
}

/// `NeedsLink` as the TypeScript has it: `needs-link`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.extend(letter.to_lowercase());
    }
    out
}

async fn nothing<T>(work: impl Future<Output = T>) -> Value {
    work.await;
    Value::Null
}

fn failed(error: &Error) -> Value {
    json!(format!(
        "error: {}",
        json!(error.kind).as_str().unwrap_or_default()
    ))
}

fn answer<T: Into<Value>>(result: Result<T>) -> Value {
    result.map_or_else(|error| failed(&error), Into::into)
}

fn why(result: Result<(), impl ToString>) -> Value {
    result.map_or_else(|refused| json!(refused.to_string()), |()| Value::Null)
}

fn group_change(change: &Value) -> GroupChange {
    let people = |field| maybe(change, field).unwrap_or_default();
    let permission =
        |field| -> Option<GroupPermission> { maybe(change.get("permissions")?, field) };
    GroupChange {
        title: maybe(change, "title"),
        description: maybe(change, "description"),
        avatar: None,
        add_members: people("addMemberIds"),
        remove_members: people("removeMemberIds"),
        add_admins: people("addAdminIds"),
        remove_admins: people("removeAdminIds"),
        link: maybe::<GroupLinkMode>(change, "link"),
        reset_link: maybe(change, "resetLink").unwrap_or_default(),
        who_adds_members: permission("addMembers"),
        who_edits_details: permission("editDetails"),
        who_sends: permission("sendMessages"),
    }
}
