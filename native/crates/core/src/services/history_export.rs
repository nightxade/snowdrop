//! Settings, Data & Storage: everything stored, as JSON, so that people can keep their history
//! (signal-cli keeps none). Written a page at a time on the history's thread, never built whole.
//!
//! What is kept is the chat as it was said: who, when, what, reactions, edits, polls. It is built
//! from a list of fields, so that one added to a message later stays out until added here. Left
//! out: anything holding bytes or a URL, and the app's own bookkeeping. Disappearing messages are
//! left out too: the sender chose for them not to last.

use std::io::{self, Write};
use std::rc::Rc;

use jiff::Timestamp;
use serde::Serialize;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message::{
    BodyRange, MessageKind, MessageStatus, PollContent, QuotedAttachment, Reaction,
};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::From;

use super::App;
use crate::error::{Error, ErrorKind, Result};

const PAGE: usize = 500;

/// A file is listed, never embedded.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct File<'a> {
    content_type: &'a str,
    #[serde(rename = "fileName", skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Quoted<'a> {
    author_id: &'a ContactId,
    sent_at: Millis,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ranges: Option<&'a [BodyRange]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<&'a [QuotedAttachment]>,
}

/// The link is in the body; its picture is left out.
#[derive(Serialize)]
struct Preview<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
}

/// Named, never its picture.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sticker<'a> {
    pack_id: &'a str,
    #[serde(rename = "stickerId")]
    id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    emoji: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry<'a> {
    id: &'a MessageId,
    conversation_id: &'a ConversationId,
    author_id: &'a ContactId,
    sent_at: Millis,
    received_at: Millis,
    body: &'a str,
    ranges: &'a [BodyRange],
    reactions: &'a [Reaction],
    status: MessageStatus,
    kind: MessageKind,
    attachments: Vec<File<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edits: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edited_at: Option<Millis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted_by: Option<&'a ContactId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view_once: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    poll: Option<&'a PollContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<Quoted<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previews: Option<Vec<Preview<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sticker: Option<Sticker<'a>>,
}

/// `None` for a disappearing message.
fn exported(m: &Message) -> Option<Entry<'_>> {
    if m.expires_at.is_some() || m.expires_after_read_ms.is_some() {
        return None;
    }
    Some(Entry {
        id: &m.id,
        conversation_id: &m.conversation_id,
        author_id: &m.author_id,
        sent_at: m.sent_at,
        received_at: m.received_at,
        body: &m.body,
        ranges: &m.ranges,
        reactions: &m.reactions,
        status: m.status,
        kind: m.kind,
        attachments: m
            .attachments
            .iter()
            .map(|a| File {
                content_type: &a.content_type,
                name: a.file_name.as_deref(),
                size: a.size,
            })
            .collect(),
        edits: m.edits,
        edited_at: m.edited_at,
        deleted: m.deleted.then_some(true),
        deleted_by: m.deleted_by.as_ref(),
        system_text: m.system_text.as_deref(),
        pinned: m.pinned,
        view_once: m.view_once.then_some(true),
        poll: m.poll.as_ref(),
        quote: m.quote.as_ref().map(|q| Quoted {
            author_id: &q.author_id,
            sent_at: q.sent_at,
            text: &q.text,
            ranges: q.ranges.as_deref(),
            attachments: q.attachments.as_deref(),
        }),
        previews: m.previews.as_ref().map(|previews| {
            previews
                .iter()
                .map(|p| Preview {
                    title: p.title.as_deref(),
                    description: p.description.as_deref(),
                })
                .collect()
        }),
        sticker: m.sticker.as_ref().map(|s| Sticker {
            pack_id: &s.pack_id,
            id: s.sticker_id,
            emoji: s.emoji.as_deref(),
        }),
    })
}

#[derive(Serialize)]
struct Account<'a> {
    id: &'a ContactId,
    name: &'a str,
}

#[derive(Serialize)]
struct Person<'a> {
    id: &'a ContactId,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<&'a str>,
}

/// `value` as indented JSON, its lines after the first moved `depth` steps in.
fn json(value: &impl Serialize, depth: usize) -> io::Result<String> {
    let text = serde_json::to_string_pretty(value)?;
    // A line break is never part of a string, which has it escaped.
    Ok(text.replace('\n', &format!("\n{}", "  ".repeat(depth))))
}

/// An array written one entry at a time.
struct List {
    depth: usize,
    any: bool,
}

impl List {
    fn open(out: &mut impl Write, depth: usize) -> io::Result<Self> {
        out.write_all(b"[")?;
        Ok(Self { depth, any: false })
    }

    /// Begins an entry.
    fn next(&mut self, out: &mut impl Write) -> io::Result<()> {
        let comma = if self.any { "," } else { "" };
        self.any = true;
        write!(out, "{comma}\n{}", "  ".repeat(self.depth + 1))
    }

    fn close(self, out: &mut impl Write) -> io::Result<()> {
        if self.any {
            write!(out, "\n{}", "  ".repeat(self.depth))?;
        }
        out.write_all(b"]")
    }
}

fn day(now: Millis) -> String {
    let at = Timestamp::from_millisecond(now).unwrap_or_default();
    at.strftime("%Y-%m-%d").to_string()
}

fn head(out: &mut impl Write, now: Millis, me: Option<&Contact>) -> io::Result<()> {
    let at = Timestamp::from_millisecond(now).unwrap_or_default();
    let account = me.map(|me| Account {
        id: &me.id,
        name: &me.name,
    });
    write!(
        out,
        "{{\n  \"format\": \"snowdrop-history\",\n  \"version\": 1,\n  \"exportedAt\": \
         \"{}\",\n  \"account\": {},\n  \"conversations\": ",
        at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ"),
        json(&account, 1)?
    )
}

fn chat_head(out: &mut impl Write, chat: &Conversation) -> io::Result<()> {
    let kind = match chat.kind {
        ConversationKind::Direct => "direct",
        ConversationKind::Group => "group",
    };
    write!(
        out,
        "{{\n      \"id\": {},\n      \"kind\": \"{kind}\",\n      \"title\": {},\n      \
         \"messages\": ",
        json(&chat.id, 3)?,
        json(&chat.title, 3)?
    )
}

/// How many of them were written.
fn entries(out: &mut impl Write, list: &mut List, page: &[Message]) -> io::Result<usize> {
    let mut count = 0;
    for message in page.iter().filter_map(exported) {
        list.next(out)?;
        out.write_all(json(&message, list.depth + 1)?.as_bytes())?;
        count += 1;
    }
    Ok(count)
}

fn tail(out: &mut impl Write, contacts: &[Rc<Contact>]) -> io::Result<()> {
    out.write_all(b",\n  \"contacts\": ")?;
    let mut list = List::open(out, 1)?;
    for contact in contacts {
        list.next(out)?;
        let person = Person {
            id: &contact.id,
            name: &contact.name,
            number: contact.number.as_deref().filter(|n| !n.is_empty()),
        };
        out.write_all(json(&person, 2)?.as_bytes())?;
    }
    list.close(out)?;
    out.write_all(b"\n}")?;
    out.flush()
}

fn failed(error: &io::Error) -> Error {
    Error::new(ErrorKind::Io, error.to_string())
}

/// What was exported.
#[derive(Debug)]
pub struct Exported<W> {
    pub out: W,
    pub messages: usize,
    /// The day, as in "2026-09-30".
    pub day: String,
}

/// Writes every chat's stored history, oldest first, to `out`, which comes back. `on_progress`
/// hears how many chats of how many are done.
pub fn export_history<W: Write + Send + 'static, P: FnMut(usize, usize) + 'static>(
    app: &Rc<App>,
    mut out: W,
    mut on_progress: P,
) -> impl Future<Output = Result<Exported<W>>> + use<W, P> {
    let app = Rc::clone(app);
    let now = app.runtime.now();
    async move {
        let chats: Vec<Rc<Conversation>> = app.stores.conversations.get().all().cloned().collect();
        let me = app.stores.session.get().me.clone();
        head(&mut out, now, me.as_ref()).map_err(|e| failed(&e))?;
        let mut listed = List::open(&mut out, 1).map_err(|e| failed(&e))?;
        let (total, mut count) = (chats.len(), 0);
        for (done, chat) in chats.into_iter().enumerate() {
            listed
                .next(&mut out)
                .and_then(|()| chat_head(&mut out, &chat))
                .map_err(|e| failed(&e))?;
            let mut messages = List::open(&mut out, 3).map_err(|e| failed(&e))?;
            let mut from = From::Oldest;
            loop {
                let id = chat.id.clone();
                let (returned, still_open, written) = app
                    .archive
                    .run(move |history| {
                        let page = history.page(&id, from, PAGE)?;
                        let written = entries(&mut out, &mut messages, &page);
                        let next = page
                            .last()
                            .and_then(|m| m.seq)
                            .filter(|_| page.len() == PAGE);
                        Ok((out, messages, written.map(|written| (written, next))))
                    })
                    .await?;
                (out, messages) = (returned, still_open);
                let (written, next) = written.map_err(|e| failed(&e))?;
                count += written;
                match next {
                    Some(last) => from = From::After(last),
                    None => break,
                }
            }
            messages
                .close(&mut out)
                .and_then(|()| out.write_all(b"\n    }"))
                .map_err(|e| failed(&e))?;
            on_progress(done + 1, total);
        }
        let contacts: Vec<Rc<Contact>> = app.stores.contacts.get().all().cloned().collect();
        listed
            .close(&mut out)
            .and_then(|()| tail(&mut out, &contacts))
            .map_err(|e| failed(&e))?;
        Ok(Exported {
            out,
            messages: count,
            day: day(now),
        })
    }
}
