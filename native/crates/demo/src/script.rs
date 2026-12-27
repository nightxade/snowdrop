//! Writes one chat's history: what is scripted, and days of small talk around it.

use std::collections::{BTreeMap, HashSet};

use snowdrop_core::data_url::encode_component;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::markdown;
use snowdrop_domain::mentions::attach_mentions;
use snowdrop_domain::message::{
    Attachment, CustomEmojiDelivery, MENTION_PLACEHOLDER, MessageKind, MessageStatus, Quote,
    QuotedSticker, Reaction, ReceiptStatus, RecipientReceipt, StickerContent,
};
use snowdrop_domain::segments::{Spoilers, plain_text};
use snowdrop_domain::{BodyRange, ContactId, ConversationId, ConversationKind, Message};

use crate::content::{CONTENT, ChatScript, EmojiScript, FileScript, ImageKind, ScriptedMessage};
use crate::images::{picture, sticker_url};
use crate::random::Random;

pub const MINUTE: Millis = 60_000;
pub const DAY: Millis = 24 * 60 * MINUTE;
/// Small talk goes back this far, less a day: that one is for how a scripted chat began.
pub const HISTORY_DAYS: i64 = 6;

const REACTIONS: [&str; 10] = ["👍", "❤️", "😂", "🎉", "🎯", "👀", "🙏", "💯", "😮", "✨"];

pub fn base36(mut n: Millis) -> String {
    let mut digits = Vec::new();
    loop {
        let digit = u32::try_from(n % 36).unwrap_or_default();
        digits.extend(char::from_digit(digit, 36));
        n /= 36;
        if n == 0 {
            return digits.into_iter().rev().collect();
        }
    }
}

/// A line as a message's body: its markdown read, and its `{@}` made mentions.
pub fn render(
    rnd: &mut Random,
    line: &str,
    author: &ContactId,
    me: &ContactId,
    members: &[ContactId],
) -> (String, Vec<BodyRange>) {
    let others: Vec<&ContactId> = members.iter().filter(|&m| m != author && m != me).collect();
    let mut mentioned = Vec::new();
    let mut text = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("{@") {
        let (before, token) = rest.split_at(at);
        text.push_str(before);
        let to_me = token.starts_with("{@me}");
        if !to_me && !token.starts_with("{@}") {
            text.push_str("{@");
            rest = &token["{@".len()..];
            continue;
        }
        let who = if (to_me && author != me) || others.is_empty() {
            me
        } else {
            rnd.pick(&others)
        };
        mentioned.push(who.clone());
        text.push(MENTION_PLACEHOLDER);
        rest = &token[if to_me { "{@me}" } else { "{@}" }.len()..];
    }
    text.push_str(rest);
    let parsed = markdown::parse(&text);
    let ranges = attach_mentions(&parsed.body, &parsed.ranges, &mentioned);
    (parsed.body, ranges)
}

/// What only a scripted message has.
#[derive(Default)]
struct Extras {
    system: Option<&'static str>,
    file: Option<&'static FileScript>,
    sticker: Option<&'static str>,
    custom_emoji: &'static [EmojiScript],
}

struct Draft {
    author: ContactId,
    sent_at: Millis,
    text: &'static str,
    images: Vec<ImageKind>,
    /// Which draft it answers.
    reply_to: Option<usize>,
    reactions: Vec<Reaction>,
    edited: bool,
    deleted: bool,
    scripted: bool,
    extras: Extras,
}

pub struct Script<'a> {
    pub rnd: &'a mut Random,
    pub chat: &'static ChatScript,
    pub me: &'a ContactId,
    /// The user among them.
    pub members: &'a [ContactId],
    pub person: &'a dyn Fn(&str) -> ContactId,
    drafts: Vec<Draft>,
    /// Lines not said yet, so that none comes twice before all have.
    topics: Vec<&'static str>,
    casual: Vec<&'static str>,
}

fn shuffled(rnd: &mut Random, lines: &'static [String]) -> Vec<&'static str> {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    rnd.shuffle(&lines)
}

impl<'a> Script<'a> {
    pub fn new(
        rnd: &'a mut Random,
        chat: &'static ChatScript,
        me: &'a ContactId,
        members: &'a [ContactId],
        person: &'a dyn Fn(&str) -> ContactId,
    ) -> Self {
        Self {
            rnd,
            chat,
            me,
            members,
            person,
            drafts: Vec::new(),
            topics: Vec::new(),
            casual: Vec::new(),
        }
    }

    fn others(&self) -> Vec<ContactId> {
        let others = self.members.iter().filter(|id| *id != self.me);
        others.cloned().collect()
    }

    fn topic(&mut self) -> &'static str {
        if self.topics.is_empty() {
            self.topics = shuffled(self.rnd, &self.chat.lines);
        }
        self.topics.pop().unwrap_or("hello")
    }

    fn casual(&mut self) -> &'static str {
        if self.casual.is_empty() {
            self.casual = shuffled(self.rnd, &CONTENT.casual_lines);
        }
        self.casual.pop().unwrap_or("ok")
    }

    fn reactions(&mut self, author: &ContactId, sent_at: Millis, count: usize) -> Vec<Reaction> {
        let able: Vec<ContactId> = {
            let others = self.members.iter().filter(|id| *id != author);
            others.cloned().collect()
        };
        let who = self.rnd.sample(&able, count);
        who.into_iter()
            .map(|author_id| Reaction {
                emoji: (*self.rnd.pick(&REACTIONS)).to_owned(),
                author_id,
                at: sent_at + self.rnd.int(1, 30) * MINUTE,
            })
            .collect()
    }

    /// The scripted messages, with "today" beginning at `anchor`.
    pub fn add_scripted(&mut self, anchor: Millis) {
        let first = self.drafts.len();
        for (i, message) in self.chat.scripted.iter().enumerate() {
            let draft = self.scripted(message, anchor, first + i, first);
            self.drafts.push(draft);
        }
    }

    fn scripted(
        &mut self,
        message: &'static ScriptedMessage,
        anchor: Millis,
        index: usize,
        first: usize,
    ) -> Draft {
        let clock = (message.hour * 60 + message.minute) * MINUTE;
        let sent_at = anchor - message.days_ago * DAY + clock + self.rnd.int(0, 59_000);
        let reactions = message.reactions.iter().zip(1..);
        Draft {
            author: (self.person)(&message.author),
            sent_at,
            text: message.text.as_deref().unwrap_or_default(),
            images: message.images.clone(),
            reply_to: message
                .reply_to
                .and_then(|back| index.checked_sub(back))
                .filter(|at| (first..index).contains(at)),
            reactions: reactions
                .map(|((emoji, who), n)| Reaction {
                    emoji: emoji.clone(),
                    author_id: (self.person)(who),
                    at: sent_at + n * MINUTE,
                })
                .collect(),
            edited: message.edited,
            deleted: message.deleted,
            scripted: true,
            extras: Extras {
                system: message.system.as_deref(),
                file: message.file.as_ref(),
                sticker: message.sticker.as_ref().map(|s| s.emoji.as_str()),
                custom_emoji: &message.custom_emoji,
            },
        }
    }

    /// Bursts of small talk on each day.
    pub fn add_small_talk(&mut self, anchor: Millis, now: Millis) {
        let scripted_today = self.chat.scripted.iter().any(|m| m.days_ago == 0);
        for day in (0..HISTORY_DAYS).rev() {
            // What is scripted for today stays the newest.
            if day == 0 && scripted_today {
                continue;
            }
            // A quiet chat still has something said on about every other day.
            let least = if self.rnd.chance(0.5) { 1.0 } else { 0.0 };
            let much = self.chat.activity * (0.4 + self.rnd.unit() * 1.4);
            let mut bursts = f64::max(least, much.round());
            while bursts > 0.0 {
                self.burst(anchor - day * DAY, now);
                bursts -= 1.0;
            }
        }
    }

    fn burst(&mut self, midnight: Millis, now: Millis) {
        let direct = self.chat.kind == ConversationKind::Direct;
        let others = self.others();
        let hour = self.rnd.int(8, 22);
        let mut at = midnight + (hour * 60 + self.rnd.int(0, 59)) * MINUTE;
        let length = self.rnd.int(2, 9);
        let mut author = self.rnd.pick(&others).clone();
        for k in 0..length {
            if at >= now - 2 * MINUTE {
                break;
            }
            if k > 0 && !self.rnd.chance(0.35) {
                author = if self.rnd.chance(if direct { 0.45 } else { 0.22 }) {
                    self.me.clone()
                } else {
                    self.rnd.pick(&others).clone()
                };
            }
            let text = if self.rnd.chance(if direct { 0.5 } else { 0.6 }) {
                self.topic()
            } else {
                self.casual()
            };
            let mut draft = Draft {
                author: author.clone(),
                sent_at: at,
                text,
                images: Vec::new(),
                reply_to: None,
                reactions: Vec::new(),
                edited: self.rnd.chance(0.05),
                deleted: self.rnd.chance(0.02),
                scripted: false,
                extras: Extras::default(),
            };
            if self.rnd.chance(0.22) {
                let most = others.len().min(3);
                let count = self.rnd.int(1, i64::try_from(most).unwrap_or(1));
                let count = usize::try_from(count).unwrap_or(1);
                draft.reactions = self.reactions(&author, at, count);
            }
            if self.rnd.chance(0.03) {
                let kinds = [ImageKind::Peaks, ImageKind::Sunset, ImageKind::Garden];
                draft.images = vec![*self.rnd.pick(&kinds)];
            }
            let recent: Vec<usize> = (0..self.drafts.len())
                .skip(self.drafts.len().saturating_sub(5))
                .filter(|&i| !self.drafts[i].deleted)
                .collect();
            if !recent.is_empty() && self.rnd.chance(0.1) {
                draft.reply_to = Some(*self.rnd.pick(&recent));
            }
            self.drafts.push(draft);
            at += if self.rnd.chance(0.1) {
                self.rnd.int(8, 20) * MINUTE
            } else {
                self.rnd.int(15, 240) * 1000
            };
        }
    }

    /// The drafts, oldest first.
    fn in_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.drafts.len()).collect();
        order.sort_by_key(|&i| self.drafts[i].sent_at);
        order
    }

    /// Makes the newest `unread` messages other people's, so that they count as unread.
    pub fn reserve_unread(&mut self) {
        let others = self.others();
        let mut left = self.chat.unread;
        for i in self.in_order().into_iter().rev() {
            if left == 0 {
                break;
            }
            let draft = &mut self.drafts[i];
            if draft.extras.system.is_some() {
                continue;
            }
            if draft.author == *self.me {
                if draft.scripted {
                    break;
                }
                draft.author = self.rnd.pick(&others).clone();
            }
            draft.deleted = false;
            left -= 1;
        }
    }

    /// The messages, oldest first, and the send time up to which they are read.
    pub fn write(
        mut self,
        chat: &ConversationId,
        name_of: &dyn Fn(&ContactId) -> String,
    ) -> (Vec<Message>, Millis) {
        let mut used = HashSet::new();
        let mut written: BTreeMap<usize, usize> = BTreeMap::new();
        let mut messages: Vec<Message> = Vec::with_capacity(self.drafts.len());
        for i in self.in_order() {
            // Signal knows a message by its author and time.
            while !used.insert((self.drafts[i].author.clone(), self.drafts[i].sent_at)) {
                self.drafts[i].sent_at += 1;
            }
            let answered = self.drafts[i].reply_to.and_then(|to| written.get(&to));
            let quote = answered.map(|&at| quote(&messages[at], name_of));
            let message = self.message(i, chat, quote);
            written.insert(i, messages.len());
            messages.push(message);
        }
        self.show_deliveries(&mut messages);
        let read_up_to = self.read_up_to(&messages);
        (messages, read_up_to)
    }

    fn message(&mut self, i: usize, chat: &ConversationId, quote: Option<Quote>) -> Message {
        let draft = &self.drafts[i];
        let (rnd, sent_at) = (&mut *self.rnd, draft.sent_at);
        let (body, ranges) = render(rnd, draft.text, &draft.author, self.me, self.members);
        let id = base36(sent_at);
        let mut attachments: Vec<Attachment> = Vec::new();
        for (n, kind) in draft.images.iter().enumerate() {
            attachments.push(picture(rnd, *kind, format!("{id}-{n}")));
        }
        attachments.extend(draft.extras.file.map(|f| file(f, format!("{id}-f"))));
        let late = if draft.author == *self.me {
            0
        } else {
            rnd.int(200, 4000)
        };
        let system = draft.extras.system;
        let mut message = Message {
            received_at: sent_at + late,
            body,
            ranges,
            quote,
            attachments,
            sticker: draft.extras.sticker.map(sticker),
            custom_emoji: Some(draft.extras.custom_emoji)
                .filter(|emoji| !emoji.is_empty())
                .map(|emoji| delivered(emoji, &id)),
            reactions: draft.reactions.clone(),
            kind: if system.is_some() {
                MessageKind::System
            } else {
                MessageKind::Normal
            },
            system_text: system.map(str::to_owned),
            ..Message::new(chat.clone(), draft.author.clone(), sent_at)
        };
        if draft.edited && system.is_none() {
            message.edits = Some(1);
            message.edited_at = Some(sent_at + rnd.int(1, 10) * MINUTE);
        }
        if draft.deleted && system.is_none() {
            message.deleted = true;
            message.body.clear();
            message.ranges.clear();
            message.attachments.clear();
            message.reactions.clear();
            message.quote = None;
            message.sticker = None;
        }
        message
    }

    /// Leaves the user's last few messages in different states: from the newest back, read by all,
    /// read by one, delivered, and sent.
    fn show_deliveries(&self, messages: &mut [Message]) {
        let recipients = self.others();
        let own = messages.iter_mut().rev();
        let own =
            own.filter(|m| m.author_id == *self.me && m.kind == MessageKind::Normal && !m.deleted);
        let (delivered, read) = (ReceiptStatus::Delivered, ReceiptStatus::Read);
        // What the first recipient did, and what the others did.
        let progress = [
            Some((read, read)),
            Some((read, delivered)),
            Some((delivered, delivered)),
            None,
        ];
        for (message, reached) in own.zip(progress) {
            let Some((first, rest)) = reached else {
                message.status = MessageStatus::Sent;
                continue;
            };
            message.status = match first {
                ReceiptStatus::Delivered => MessageStatus::Delivered,
                ReceiptStatus::Read => MessageStatus::Read,
            };
            let receipts = recipients.iter().zip(1..).map(|(who, n)| {
                let status = if n == 1 { first } else { rest };
                let at = message.sent_at + n * 20_000;
                (who.clone(), RecipientReceipt { status, at })
            });
            message.receipts = Some(receipts.collect());
        }
    }

    fn read_up_to(&self, messages: &[Message]) -> Millis {
        let theirs = messages.iter().rev();
        let mut theirs =
            theirs.filter(|m| m.author_id != *self.me && m.kind == MessageKind::Normal);
        let first_unread = match self.chat.unread {
            0 => None,
            n => theirs.nth(n - 1),
        };
        match first_unread {
            Some(message) => message.sent_at - 1,
            None => messages.last().map_or(0, |m| m.sent_at),
        }
    }
}

fn quote(of: &Message, name_of: &dyn Fn(&ContactId) -> String) -> Quote {
    Quote {
        author_id: of.author_id.clone(),
        sent_at: of.sent_at,
        text: plain_text(&of.body, &of.ranges, name_of, Spoilers::Show),
        ranges: None,
        attachments: None,
        sticker: of.sticker.as_ref().map(|sticker| QuotedSticker {
            emoji: sticker.emoji.clone(),
        }),
    }
}

fn file(script: &FileScript, id: String) -> Attachment {
    let name = &script.file_name;
    let text = format!("Demo file \"{name}\" from the Snowdrop mock world.\n");
    Attachment {
        id,
        content_type: script.content_type.clone(),
        file_name: Some(name.clone()),
        size: Some(script.size),
        url: Some(format!(
            "data:text/plain;charset=utf-8,{}",
            encode_component(&text)
        )),
        ..Attachment::default()
    }
}

/// One of the demo's pictures as a custom emoji that came with a message.
pub fn emoji(name: &str, image: &str) -> CustomEmojiDelivery {
    let script = EmojiScript {
        name: name.to_owned(),
        image: image.to_owned(),
    };
    delivered(&[script], &format!("made-up-{name}")).remove(0)
}

/// The first sticker for this emoji in the demo's packs.
pub fn sticker(emoji: &str) -> StickerContent {
    let (pack, id) = CONTENT.sticker_for(emoji).unwrap_or(("demopack0", 0));
    StickerContent {
        pack_id: pack.to_owned(),
        sticker_id: id,
        emoji: Some(emoji.to_owned()),
        url: Some(sticker_url(emoji)),
        backup_attachment: None,
    }
}

fn delivered(emoji: &[EmojiScript], id: &str) -> Vec<CustomEmojiDelivery> {
    let emoji = emoji.iter().enumerate();
    emoji
        .map(|(i, script)| CustomEmojiDelivery {
            name: script.name.clone(),
            attachment: Attachment {
                id: format!("{id}-e{i}"),
                content_type: "image/png".to_owned(),
                file_name: Some(format!("{}.png", script.name)),
                size: Some(300),
                width: Some(48),
                height: Some(48),
                url: CONTENT.custom_emoji.get(&script.image).cloned(),
                ..Attachment::default()
            },
        })
        .collect()
}
