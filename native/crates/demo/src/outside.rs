//! What happens away from this computer: on the phone, at other people's and on the server. The
//! journeys have it happen.
//!
//! Chats and people go by their names in the script (`dm-priya`, `ines`), and a message by what it
//! says: the newest in the chat that is so.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use snowdrop_core::backend::{
    ChatBackend, DeletedForMe, Edited, Event, MessageRef, PhoneAnswer, ReceiptKind,
};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::conversation::{ConnectionStatus, Conversation, GroupPermission};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, BodyRange, MENTION_PLACEHOLDER, RangeKind, Reaction};
use snowdrop_domain::{ContactId, ConversationId, Message};

use crate::backend::{DemoBackend, Inner};
use crate::content::ImageKind;
use crate::images::picture;

/// In JSON, `what` says which it is, whatever level that is on here.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Outside {
    Happens(Happening),
    /// How the demo behaves from now on.
    Demo(Control),
}

/// What the app hears of. While there is no connection it waits.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Happening {
    ToMessage {
        chat: String,
        text: String,
        #[serde(flatten)]
        what: MessageChange,
    },
    ToGroup {
        chat: String,
        #[serde(flatten)]
        what: GroupChange,
    },
    Other(News),
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum MessageChange {
    Edited {
        to: String,
    },
    /// By its author, for everyone.
    Deleted,
    /// By the user, on the phone only.
    DeletedForMe,
    Reacted {
        from: String,
        emoji: String,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum GroupChange {
    /// The user left it on the phone.
    Left,
    Removed {
        who: String,
    },
    /// Someone else let them in, or they were asked by them.
    Added {
        who: String,
    },
    Admin {
        who: String,
        is_admin: bool,
    },
    /// Nobody else can write there any more.
    AdminsOnly,
    /// Nor change what it is called.
    AdminsEdit,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case", deny_unknown_fields)]
pub enum News {
    Message(Arriving),
    Typing {
        chat: String,
        typing: bool,
    },
    /// Someone got all that the user wrote there, or read it.
    Receipts {
        chat: String,
        read: bool,
    },
    /// The user read the chat on the phone.
    ReadThere {
        chat: String,
    },
    /// The user answered a request there.
    Answered {
        chat: String,
        answer: Answer,
    },
    Renamed {
        who: String,
        name: String,
    },
    /// Only in their own profile: the user calls them something else.
    ProfileRenamed {
        who: String,
        name: String,
    },
    CatchingUp,
    CaughtUp,
    /// The phone took the account away from this computer.
    Refused,
}

/// Messages from someone. More than one are numbered: "hello 1", "hello 2".
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Arriving {
    chat: String,
    text: String,
    /// The first member who is not the user, if nobody is named.
    from: Option<String>,
    #[serde(default = "one")]
    count: u32,
    picture: Option<Picture>,
    /// Who is named where the text has U+FFFC.
    mentions: Option<String>,
    /// So long after it was read it disappears.
    goes_after_ms: Option<Millis>,
}

const fn one() -> u32 {
    1
}

/// A picture that comes with a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picture {
    Plain,
    /// Its size is not known before it is there.
    OfUnknownSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Accept,
    Delete,
    Block,
    Unblock,
}

impl From<Answer> for PhoneAnswer {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Accept => Self::Accept,
            Answer::Delete => Self::Delete,
            Answer::Block => Self::Block,
            Answer::Unblock => Self::UnblockAndAccept,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    /// The connection is lost. What happens now is heard of when it is back.
    Gone,
    Back,
    /// Nothing but what the connection is said to be.
    Connection {
        status: ConnectionStatus,
    },
    /// Something takes that much longer.
    Slow {
        call: Slow,
        ms: u64,
    },
    /// The next thing the user does fails.
    Fails,
    /// Asks how often the phone was told what the user has read.
    ReadsTaken,
}

/// What can take longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slow {
    History,
    Send,
    Answer,
    /// That others got or read what the user writes, unless a journey has it happen.
    Receipts,
}

/// The error is for whoever wrote the journey.
type Told<T = ()> = Result<T, String>;

impl DemoBackend {
    /// Has it happen, and gives what was asked for, if anything was.
    pub async fn happens(&self, what: Outside) -> Told<Value> {
        let this = &self.0;
        match what {
            Outside::Happens(what) => this.hears_of(what)?,
            Outside::Demo(Control::Gone) => {
                this.missed.borrow_mut().get_or_insert_default();
                self.disconnect().await.map_err(|error| error.detail)?;
            }
            Outside::Demo(Control::Back) => self.is_back().await?,
            Outside::Demo(Control::Connection { status }) => this.set_status(status),
            Outside::Demo(Control::Slow { call, ms }) => {
                let delay = match call {
                    Slow::History => &this.history_delay,
                    Slow::Send => &this.send_delay,
                    Slow::Answer => &this.answer_delay,
                    Slow::Receipts => &this.receipts_delay,
                };
                delay.set(Duration::from_millis(ms));
            }
            Outside::Demo(Control::Fails) => {
                self.fail_next(Error::new(
                    ErrorKind::Internal,
                    "The journey asked for this",
                ));
            }
            Outside::Demo(Control::ReadsTaken) => return Ok(this.reads_taken.get().into()),
        }
        Ok(Value::Null)
    }

    async fn is_back(&self) -> Told {
        let this = &self.0;
        this.set_status(ConnectionStatus::Connecting);
        this.round_trip().await;
        let missed = this.missed.take().ok_or("the connection was not gone")?;
        this.set_status(ConnectionStatus::Online);
        for what in missed {
            this.happens(what)?;
        }
        // Not before what waited, unlike on the first connection.
        this.emitter.emit(&Event::CaughtUp(None));
        Ok(())
    }
}

impl Inner {
    /// At once, or when the connection is back.
    fn hears_of(&self, what: Happening) -> Told {
        if let Some(missed) = &mut *self.missed.borrow_mut() {
            missed.push(what);
            return Ok(());
        }
        self.happens(what)
    }

    fn happens(&self, what: Happening) -> Told {
        match what {
            Happening::ToMessage { chat, text, what } => self.to_message(&chat, &text, what),
            Happening::ToGroup { chat, what } => self.to_group(&chat, what),
            Happening::Other(news) => self.other(news),
        }
    }

    fn to_message(&self, chat: &str, text: &str, what: MessageChange) -> Told {
        let (chat, target) = self.said(chat, text)?;
        self.emit(match what {
            MessageChange::Edited { to } => Event::Edited(Box::new(Edited {
                chat,
                target,
                body: to,
                ranges: Vec::new(),
                edited_at: self.stamp(),
                server_at: None,
                previews: Vec::new(),
            })),
            MessageChange::Deleted => Event::Deleted {
                chat,
                target,
                by_admin: None,
            },
            MessageChange::DeletedForMe => Event::DeletedForMe(Box::new(DeletedForMe {
                messages: vec![(chat, target)],
                ..DeletedForMe::default()
            })),
            MessageChange::Reacted { from, emoji } => Event::Reaction {
                chat,
                target,
                reaction: Reaction {
                    emoji,
                    author_id: self.who(&from)?,
                    at: self.stamp(),
                },
                remove: false,
                server_at: None,
            },
        });
        Ok(())
    }

    fn to_group(&self, chat: &str, what: GroupChange) -> Told {
        let mut group = self
            .group(&self.chat(chat)?)
            .map_err(|error| error.detail)?;
        match what {
            GroupChange::Left => {
                takes_out(&mut group, &self.me());
                group.left = true;
            }
            GroupChange::Removed { who } => takes_out(&mut group, &self.who(&who)?),
            GroupChange::Added { who } => {
                let who = self.who(&who)?;
                let waiting = [
                    &mut group.pending_member_ids,
                    &mut group.requesting_member_ids,
                ];
                for waiting in waiting.into_iter().flatten() {
                    waiting.retain(|id| *id != who);
                }
                group.member_ids.push(who);
            }
            GroupChange::Admin { who, is_admin } => {
                let who = self.who(&who)?;
                group.admin_ids.retain(|id| *id != who);
                if is_admin {
                    group.admin_ids.push(who);
                }
            }
            GroupChange::AdminsOnly => {
                let permissions = group.permissions.get_or_insert_default();
                permissions.send_messages = GroupPermission::OnlyAdmins;
            }
            GroupChange::AdminsEdit => {
                let permissions = group.permissions.get_or_insert_default();
                permissions.edit_details = GroupPermission::OnlyAdmins;
            }
        }
        self.put_chat(group);
        Ok(())
    }

    fn other(&self, news: News) -> Told {
        self.emit(match news {
            News::Message(messages) => return self.arrive(&messages),
            News::Renamed { who, name } => {
                let who = self.who(&who)?;
                self.rename_profile(&who, &name);
                self.change_contact(Some(&who), |contact| contact.name = name);
                return Ok(());
            }
            News::ProfileRenamed { who, name } => {
                self.rename_profile(&self.who(&who)?, &name);
                return Ok(());
            }
            News::Typing { chat, typing } => {
                let chat = self.chat(&chat)?;
                let who = self.other_member(&chat)?;
                Event::Typing { chat, who, typing }
            }
            News::Receipts { chat, read } => {
                let chat = self.chat(&chat)?;
                let me = self.me();
                let own = self.messages(&chat, |message| message.author_id == me);
                Event::Receipt {
                    from: self.other_member(&chat)?,
                    sent_ats: own.into_iter().map(|message| message.sent_at).collect(),
                    kind: if read {
                        ReceiptKind::Read
                    } else {
                        ReceiptKind::Delivered
                    },
                }
            }
            News::ReadThere { chat } => {
                let me = self.me();
                Event::ReadElsewhere {
                    messages: self.messages(&self.chat(&chat)?, |m| m.author_id != me),
                    at: Some(self.runtime.now()),
                }
            }
            News::Answered { chat, answer } => Event::RequestAnswered {
                chat: self.chat(&chat)?,
                also_known_as: None,
                answer: answer.into(),
                at: self.runtime.now(),
            },
            News::CatchingUp => Event::CatchingUp(None),
            News::CaughtUp => Event::CaughtUp(None),
            News::Refused => Event::AccountRefused,
        });
        Ok(())
    }

    fn rename_profile(&self, who: &ContactId, name: &str) {
        let (given, family) = name.split_once(' ').unwrap_or((name, ""));
        self.change_contact(Some(who), |contact| {
            contact.profile_given_name = Some(given.to_owned());
            contact.profile_family_name = Some(family.to_owned()).filter(|name| !name.is_empty());
            contact.profile_name = Some(name.to_owned());
        });
    }

    fn arrive(&self, messages: &Arriving) -> Told {
        let chat = self.chat(&messages.chat)?;
        let author = match &messages.from {
            Some(name) => self.who(name)?,
            None => self.other_member(&chat)?,
        };
        let mentioned = messages.mentions.as_ref().map(|name| self.who(name));
        let ranges: Vec<_> = mentioned
            .transpose()?
            .and_then(|who| mention_in(&messages.text, who))
            .into_iter()
            .collect();
        for number in 1..=messages.count {
            let at = self.stamp();
            self.deliver(Message {
                body: if messages.count == 1 {
                    messages.text.clone()
                } else {
                    format!("{} {number}", messages.text)
                },
                attachments: messages
                    .picture
                    .map(|p| self.shows(p, at))
                    .into_iter()
                    .collect(),
                ranges: ranges.clone(),
                expires_after_read_ms: messages.goes_after_ms,
                ..Message::new(chat.clone(), author.clone(), at)
            });
        }
        Ok(())
    }

    fn shows(&self, what: Picture, at: Millis) -> Attachment {
        let id = format!("arrived-{at}");
        let mut shown = picture(&mut self.random.borrow_mut(), ImageKind::Sunset, id);
        if what == Picture::OfUnknownSize {
            (shown.width, shown.height) = (None, None);
        }
        shown
    }

    fn chat(&self, name: &str) -> Told<ConversationId> {
        let world = self.world.borrow();
        let known = world.keys.get(name).cloned();
        known.ok_or_else(|| format!("no chat is called {name}"))
    }

    /// `me` is the user.
    fn who(&self, name: &str) -> Told<ContactId> {
        if name == "me" {
            return Ok(self.me());
        }
        let world = self.world.borrow();
        let known = world.people.get(name).cloned();
        known.ok_or_else(|| format!("nobody is called {name}"))
    }

    fn other_member(&self, chat: &ConversationId) -> Told<ContactId> {
        let world = self.world.borrow();
        let members = world.chats.get(chat).map(|c| &c.conversation.member_ids);
        let other = members.and_then(|all| all.iter().find(|id| **id != world.me));
        other
            .cloned()
            .ok_or_else(|| "nobody else is there".to_owned())
    }

    fn messages(&self, chat: &ConversationId, is: impl Fn(&Message) -> bool) -> Vec<MessageRef> {
        let world = self.world.borrow();
        let history = world.chats.get(chat).map(|c| &c.history);
        let those = history.into_iter().flatten().filter(|m| is(m));
        those
            .map(|m| MessageRef {
                author: m.author_id.clone(),
                sent_at: m.sent_at,
            })
            .collect()
    }

    fn said(&self, chat: &str, text: &str) -> Told<(ConversationId, MessageRef)> {
        let chat = self.chat(chat)?;
        let newest = self.messages(&chat, |m| m.body == text).pop();
        let newest = newest.ok_or_else(|| format!("nobody said {text}"))?;
        Ok((chat, newest))
    }
}

fn mention_in(text: &str, who: ContactId) -> Option<BodyRange> {
    let place = text
        .encode_utf16()
        .position(|unit| char::from_u32(unit.into()) == Some(MENTION_PLACEHOLDER))?;
    Some(BodyRange {
        start: i64::try_from(place).ok()?,
        length: 1,
        kind: RangeKind::Mention(who),
    })
}

fn takes_out(group: &mut Conversation, who: &ContactId) {
    group.member_ids.retain(|id| id != who);
    group.admin_ids.retain(|id| id != who);
}
