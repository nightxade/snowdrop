//! Everyone and everything in the demo.

use std::collections::BTreeMap;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use snowdrop_core::stores::spaces::SpaceSeed;
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, GroupPermissions};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageKind, SystemAction};
use snowdrop_domain::time::start_of_day;
use snowdrop_domain::{ContactId, ConversationId, ConversationKind, Message, MessageId};

use crate::content::{CONTENT, ChatScript, ImageKind, Person};
use crate::images::picture;
use crate::random::Random;
use crate::script::{DAY, HISTORY_DAYS, MINUTE, Script, base36};

#[derive(Debug)]
pub struct WorldOptions {
    pub seed: u32,
    /// Everything happened before this.
    pub now: Millis,
    /// Whose days the messages are placed in.
    pub zone: TimeZone,
    pub bulk: Option<Bulk>,
}

/// A long past for the first chat, to measure scrolling with.
#[derive(Clone, Copy, Debug)]
pub struct Bulk {
    pub messages: usize,
}

#[derive(Debug)]
pub struct Chat {
    pub conversation: Conversation,
    /// Oldest first.
    pub history: Vec<Message>,
    pub read_up_to: Millis,
    /// What people here might say next.
    pub lines: Vec<&'static str>,
}

impl Chat {
    /// One in which nothing was said yet.
    pub(crate) fn new(conversation: Conversation) -> Self {
        Self {
            conversation,
            history: Vec::new(),
            read_up_to: 0,
            lines: CONTENT.casual_lines.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug)]
pub struct World {
    pub me: ContactId,
    /// The user among them.
    pub contacts: IndexMap<ContactId, Contact>,
    pub chats: IndexMap<ConversationId, Chat>,
    /// People and chats by their names in the script, such as `ines` and `dm-ines`.
    pub people: BTreeMap<String, ContactId>,
    pub keys: BTreeMap<String, ConversationId>,
    pub lively: Vec<ConversationId>,
    /// How the demo's user arranged things.
    pub spaces: Vec<SpaceSeed>,
    pub pinned: Vec<ConversationId>,
    pub muted: Vec<ConversationId>,
    /// Whose safety number changed without the user having accepted it.
    pub changed_keys: Vec<ContactId>,
}

/// 555-01xx numbers are kept for fiction.
fn number(index: usize) -> String {
    format!("+1202555{index:04}")
}

fn contact(rnd: &mut Random, person: &Person, index: usize) -> Contact {
    let id = rnd.uuid();
    Contact {
        name: person.name.clone(),
        color: color_for_id(&id),
        id: id.into(),
        number: person.shares_number.then(|| number(100 + index)),
        profile_name: person.profile_name.clone(),
        about: person.about.clone(),
        about_emoji: person.about_emoji.clone(),
        profile_sharing: person.profile_sharing,
        is_self: index == 0,
        in_contacts: index > 0,
        ..Contact::default()
    }
}

fn stranger(rnd: &mut Random, name: &str, index: usize, about: Option<(&str, &str)>) -> Contact {
    let id = rnd.uuid();
    Contact {
        name: name.to_owned(),
        profile_name: Some(name.to_owned()),
        color: color_for_id(&id),
        id: id.into(),
        number: Some(number(300 + index)),
        about: about.map(|(text, _)| text.to_owned()),
        about_emoji: about
            .map(|(_, emoji)| emoji.to_owned())
            .filter(|emoji| !emoji.is_empty()),
        ..Contact::default()
    }
}

/// When the script's "today" begins: a day earlier while some of it is still to come.
fn today(now: Millis, zone: &TimeZone) -> Millis {
    let scripted = CONTENT.conversations.iter().flat_map(|c| &c.scripted);
    let latest = scripted
        .filter(|m| m.days_ago == 0)
        .map(|m| (m.hour * 60 + m.minute + 2) * MINUTE)
        .max()
        .unwrap_or(0);
    let midnight = |at| start_of_day(at, zone).unwrap_or(at);
    let today = midnight(now);
    if now - today < latest {
        midnight(today - DAY / 2)
    } else {
        today
    }
}

fn text(chat: &ConversationId, author: &ContactId, sent_at: Millis, body: &str) -> Message {
    Message {
        body: body.to_owned(),
        ..Message::new(chat.clone(), author.clone(), sent_at)
    }
}

impl World {
    pub fn new(options: &WorldOptions) -> Self {
        let now = options.now;
        // Who exists must not depend on the time: spaces are saved with these ids.
        let mut ids = Random::new(options.seed);
        let mut rnd = Random::new(options.seed ^ 0x9e37_79b9);

        let people = std::iter::once(&CONTENT.me).chain(&CONTENT.people);
        let (mut contacts, mut keys) = (IndexMap::new(), BTreeMap::new());
        for (i, person) in people.enumerate() {
            let contact = contact(&mut ids, person, i);
            keys.insert(person.key.clone(), contact.id.clone());
            contacts.insert(contact.id.clone(), contact);
        }
        let mut world = Self {
            me: keys[&CONTENT.me.key].clone(),
            contacts,
            chats: IndexMap::new(),
            people: keys,
            keys: BTreeMap::new(),
            lively: Vec::new(),
            spaces: Vec::new(),
            pinned: Vec::new(),
            muted: Vec::new(),
            changed_keys: Vec::new(),
        };

        let anchor = today(now, &options.zone);
        for (i, script) in CONTENT.conversations.iter().enumerate() {
            let group = ids.base64(32);
            let bulk = options.bulk.filter(|_| i == 0);
            world.add_chat(&mut rnd, script, &group, anchor, now, bulk);
        }
        world.arrange();
        world.add_requests(options.seed, now);
        world.change_key("annika");
        world
    }

    fn person(&self, key: &str) -> ContactId {
        self.people[key].clone()
    }

    fn everyone(&self, keys: &[String]) -> Vec<ContactId> {
        keys.iter().map(|key| self.person(key)).collect()
    }

    fn add_chat(
        &mut self,
        rnd: &mut Random,
        script: &'static ChatScript,
        group_id: &str,
        anchor: Millis,
        now: Millis,
        bulk: Option<Bulk>,
    ) {
        let peers = self.everyone(&script.members);
        let mut conversation = if script.kind == ConversationKind::Direct {
            Conversation::direct(&self.me, &peers[0], self.name_of(&peers[0]))
        } else {
            let members = std::iter::once(self.me.clone()).chain(peers).collect();
            let title = script.title.as_deref().unwrap_or("Group");
            let group = Conversation::group(ConversationId::group(group_id), title, members);
            self.with_group_state(group, script)
        };
        let id = conversation.id.clone();

        let person = |key: &str| self.person(key);
        let mut lines = Script::new(rnd, script, &self.me, &conversation.member_ids, &person);
        lines.add_small_talk(anchor, now);
        lines.add_scripted(anchor);
        lines.reserve_unread();
        let (mut history, read_up_to) = lines.write(&id, &|who| self.name_of(who));

        conversation.description.clone_from(&script.description);
        conversation.expire_timer_sec = script.expire_timer_sec;
        conversation.history_archived = script.history_archived;
        conversation.last_activity_at = history
            .last()
            .map_or(now - HISTORY_DAYS * DAY, |m| m.sent_at);
        if let Some(bulk) = bulk {
            let authors = [&self.me, &conversation.member_ids[1]];
            let before = history.first().map_or(now, |m| m.sent_at);
            let mut past = long_past(rnd, &id, authors, before, bulk.messages);
            past.append(&mut history);
            history = past;
        }

        self.keys.insert(script.key.clone(), id.clone());
        let marks = [
            (script.lively, &mut self.lively),
            (script.pinned, &mut self.pinned),
            (script.muted, &mut self.muted),
        ];
        for (marked, chats) in marks {
            if marked {
                chats.push(id.clone());
            }
        }
        let lines = script.lines.iter().chain(&CONTENT.casual_lines);
        let chat = Chat {
            conversation,
            history,
            read_up_to,
            lines: lines.map(String::as_str).collect(),
        };
        self.chats.insert(id, chat);
    }

    fn with_group_state(&self, group: Conversation, script: &ChatScript) -> Conversation {
        let state = &script.group;
        let usual = GroupPermissions::default();
        Conversation {
            admin_ids: self.everyone(&script.admins),
            permissions: Some(GroupPermissions {
                add_member: state.permissions.add_member.unwrap_or(usual.add_member),
                edit_details: state.permissions.edit_details.unwrap_or(usual.edit_details),
                send_messages: state
                    .permissions
                    .send_messages
                    .unwrap_or(usual.send_messages),
            }),
            pending_member_ids: Some(self.everyone(&state.pending)),
            requesting_member_ids: Some(self.everyone(&state.requesting)),
            banned_ids: Some(Vec::new()),
            invite_link: state
                .link
                .then(|| format!("https://signal.group/#demo-{}", script.key)),
            ..group
        }
    }

    fn arrange(&mut self) {
        let chats = |keys: &[String]| keys.iter().map(|key| self.keys[key].clone()).collect();
        let spaces = CONTENT.spaces.iter().map(|space| SpaceSeed {
            name: space.name.clone(),
            emoji: Some(space.emoji.clone()),
            categories: space
                .categories
                .iter()
                .map(|c| (c.name.clone(), chats(&c.conversations)))
                .collect(),
        });
        self.spaces = spaces.collect();
    }

    /// Two message requests: a stranger's first message, with a picture, and a group a stranger
    /// added the user to. They come from a random source of their own, so that the rest of the
    /// world does not depend on them.
    fn add_requests(&mut self, seed: u32, now: Millis) {
        let rnd = &mut Random::new(seed ^ 0x2b7e_1516);

        let about = ("Pots, plants and the occasional pun", "🪴");
        let marlowe = stranger(rnd, "Marlowe Quist", 0, Some(about));
        let chat = Conversation::direct(&self.me, &marlowe.id, &marlowe.name);
        let first = now - 95 * MINUTE;
        let mut photo = text(
            &chat.id,
            &marlowe.id,
            first + 5 * MINUTE,
            "Is there still a spot in the Thursday wheel class? Here is my last attempt at a bowl.",
        );
        let photo_id = format!("request-{}", base36(first));
        photo.attachments = vec![picture(rnd, ImageKind::Palette, photo_id)];
        let hello = text(
            &chat.id,
            &marlowe.id,
            first,
            "Hi Juniper! I got your number from the pottery studio noticeboard.",
        );
        self.add_request("request-dm", chat, vec![hello, photo]);

        let wren = stranger(rnd, "Wren Calloway", 1, Some(("Kiln keeper", "")));
        let odile = stranger(rnd, "Odile Ferreira", 2, None);
        let members = vec![self.me.clone(), wren.id.clone(), odile.id.clone()];
        let id = ConversationId::group(&rnd.base64(32));
        let mut group = Conversation::group(id, "Thursday Wheel Club", members);
        group.description =
            Some("Open throwing night, kiln share on the first of the month".to_owned());
        group.admin_ids = vec![wren.id.clone()];
        let first = now - 3 * 60 * MINUTE;
        let added = Message {
            kind: MessageKind::System,
            system_text: Some(format!("{} added you to the group.", wren.name)),
            ..text(&group.id, &wren.id, first, "")
        };
        let welcome = text(
            &group.id,
            &wren.id,
            first + 2 * MINUTE,
            "Welcome! We throw on Thursdays at 7, and the kiln share is five a head.",
        );
        self.add_request("request-group", group, vec![added, welcome]);

        for contact in [marlowe, wren, odile] {
            self.contacts.insert(contact.id.clone(), contact);
        }
    }

    /// All of it unread.
    fn add_request(&mut self, key: &str, mut conversation: Conversation, history: Vec<Message>) {
        let id = conversation.id.clone();
        let times = (history.first(), history.last());
        let (first, last) = times
            .0
            .zip(times.1)
            .map_or((0, 0), |(a, b)| (a.sent_at, b.sent_at));
        conversation.last_activity_at = last;
        self.keys.insert(key.to_owned(), id.clone());
        let chat = Chat {
            history,
            read_up_to: first - 1,
            ..Chat::new(conversation)
        };
        self.chats.insert(id, chat);
    }

    /// Someone's safety number changed: a line at the end of their chat says so, and messages to
    /// them wait until the user accepts it.
    fn change_key(&mut self, key: &str) {
        let who = self.person(key);
        let name = self.name_of(&who);
        let Some(chat) = self.chats.get_mut(&ConversationId::direct(&who)) else {
            return;
        };
        let sent_at = chat.history.last().map_or(0, |m| m.sent_at) + 1;
        let line = Message {
            id: MessageId::system(&who, sent_at, "decrypt"),
            kind: MessageKind::System,
            system_text: Some(format!("Safety Number with {name} has changed")),
            system_action: Some(SystemAction::SafetyNumber {
                contact_id: who.clone(),
            }),
            ..text(&chat.conversation.id, &who, sent_at, "")
        };
        chat.history.push(line);
        self.changed_keys.push(who);
    }

    pub fn name_of(&self, who: &ContactId) -> String {
        let contact = self.contacts.get(who);
        contact.map_or_else(|| "Unknown".to_owned(), |c| c.name.clone())
    }

    /// The other person of a direct chat.
    pub(crate) fn peer<'a>(&self, conversation: &'a Conversation) -> Option<&'a ContactId> {
        let mut others = conversation.member_ids.iter().filter(|id| **id != self.me);
        others
            .next()
            .filter(|_| conversation.kind == ConversationKind::Direct)
    }

    pub(crate) fn append(&mut self, message: Message) {
        // A deleted chat has no history to keep it in.
        if let Some(chat) = self.chats.get_mut(&message.conversation_id) {
            let last = &mut chat.conversation.last_activity_at;
            *last = (*last).max(message.sent_at);
            chat.history.push(message);
        }
    }
}

/// `count` older messages, a minute and a half apart: some long, some with a picture.
fn long_past(
    rnd: &mut Random,
    chat: &ConversationId,
    authors: [&ContactId; 2],
    before: Millis,
    count: usize,
) -> Vec<Message> {
    const STEP: Millis = 90_000;
    const LONG_EVERY: usize = 7;
    const PICTURE_EVERY: usize = 23;
    const LONG: [&str; 3] = [
        "Catching up after being out for a bit: here's the longer version, since a couple of people asked for more context than the one-line summary above — happy to go deeper on any of this if it's useful.",
        "Quick recap of where we landed, written out in full this time so it is easy to point people at later instead of reconstructing it from several separate messages.",
        "Not blocking anyone on this, just leaving a note here so future readers have the reasoning written down instead of only the decision.",
    ];
    let kinds = [
        ImageKind::Peaks,
        ImageKind::Sunset,
        ImageKind::Bars,
        ImageKind::Palette,
        ImageKind::Garden,
    ];
    let start = before - Millis::try_from(count).unwrap_or(0) * STEP;
    let times = (0..count).zip((0..).map(|i| start + i * STEP));
    times
        .map(|(i, sent_at)| {
            let body = if i % LONG_EVERY == 0 {
                *rnd.pick(&LONG)
            } else {
                rnd.pick(&CONTENT.casual_lines).as_str()
            };
            let mut message = text(chat, authors[i % 2], sent_at, body);
            if i % PICTURE_EVERY == 0 {
                let kind = kinds[i / PICTURE_EVERY % kinds.len()];
                let id = format!("bulk-{}", base36(sent_at));
                message.attachments = vec![picture(rnd, kind, id)];
            }
            message
        })
        .collect()
}
