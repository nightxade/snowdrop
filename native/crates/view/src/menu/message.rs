//! The menu of a message.

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::backend::Feature;
use snowdrop_core::stores::ui::{DeleteFor, MessageDialog, Modal};
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::message_actions::{MessagePermissions, retry_copy};
use snowdrop_domain::segments::{Spoilers, plain_text};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, markdown_writer};
use snowdrop_plugins::ToolKind;

use super::{Choice, Entry, Glyph, Item, submenu};

/// Empty for a message that is gone.
pub fn message_menu(app: &Snowdrop, chat: &ConversationId, id: &MessageId) -> Vec<Entry> {
    let Some(message) = app.message(chat, id) else {
        return Vec::new();
    };
    let may = app.permissions(&message);
    let of = Of {
        app,
        message: &message,
    };
    let mut entries = of.unsent(&may);
    entries.extend(of.reactions(&may));
    entries.extend(of.doing(&may));
    entries.extend(of.received(&may));
    entries.extend(of.copying(&may));
    entries.extend(tools(app, &message));
    let id = Choice::Copy {
        text: message.id.to_string(),
        what: "message ID",
    };
    entries.extend([
        Entry::Separator,
        Item::new("Copy message ID", id).icon(Glyph::Hash).into(),
    ]);
    entries.extend(of.deleting(&may));
    // Where a group of entries is empty, one line is enough, and none at the top.
    entries.dedup_by(|next, entry| *next == Entry::Separator && *entry == Entry::Separator);
    if entries.first() == Some(&Entry::Separator) {
        entries.remove(0);
    }
    entries
}

struct Of<'a> {
    app: &'a Snowdrop,
    message: &'a Message,
}

impl Of<'_> {
    fn act(&self, label: &str, icon: Glyph, what: OnMessage) -> Item {
        let Message {
            conversation_id: chat,
            id,
            ..
        } = self.message;
        Item::act(label, Action::Message(chat.clone(), id.clone(), what)).icon(icon)
    }

    fn ask(&self, label: &str, icon: Glyph, dialog: MessageDialog) -> Item {
        let modal = Modal::Message {
            chat: self.message.conversation_id.clone(),
            message: self.message.id.clone(),
            dialog,
        };
        Item::open(label, modal).icon(icon)
    }

    fn unsent(&self, may: &MessagePermissions) -> Vec<Entry> {
        let Some(nonce) = self.message.nonce.as_ref().filter(|_| may.can_retry) else {
            return Vec::new();
        };
        let retry = Action::Retry(nonce.clone());
        let discard = Action::Discard(self.message.conversation_id.clone(), nonce.clone());
        vec![
            Item::act(retry_copy(self.message).menu_label, retry)
                .icon(Glyph::RotateCw)
                .into(),
            Item::act("Delete", discard)
                .icon(Glyph::Trash)
                .danger()
                .into(),
            Entry::Separator,
        ]
    }

    fn reactions(&self, may: &MessagePermissions) -> Option<Entry> {
        if !may.can_react {
            return None;
        }
        let Message {
            conversation_id: chat,
            id,
            ..
        } = self.message;
        let local = self.app.stores.local.get();
        let mut entries: Vec<Entry> = local
            .quick_reactions()
            .into_iter()
            .map(|emoji| {
                let react = OnMessage::React(emoji.to_owned());
                Item::act(emoji, Action::Message(chat.clone(), id.clone(), react)).into()
            })
            .collect();
        entries.push(Entry::Separator);
        entries.push(Item::new("More reactions…", Choice::PickReaction(id.clone())).into());
        let reactions = submenu("Add reaction", Glyph::SmilePlus, entries);
        Some(Entry::Submenu(reactions))
    }

    fn doing(&self, may: &MessagePermissions) -> impl Iterator<Item = Entry> {
        let message = self.message;
        let pinned = message.pinned == Some(true);
        let forward = Modal::Forward {
            chat: message.conversation_id.clone(),
            messages: vec![message.id.clone()],
        };
        let (pin, icon) = if pinned {
            ("Unpin message", Glyph::PinOff)
        } else {
            ("Pin message", Glyph::Pin)
        };
        [
            (
                may.can_reply,
                self.act("Reply", Glyph::Reply, OnMessage::Reply),
            ),
            (
                may.can_forward,
                Item::open("Forward", forward).icon(Glyph::Forward),
            ),
            (
                may.can_edit,
                self.act("Edit message", Glyph::Pencil, OnMessage::Edit),
            ),
            (
                may.can_pin,
                self.ask(pin, icon, MessageDialog::Pin(!pinned)),
            ),
            (
                may.can_end_poll,
                self.ask("End poll", Glyph::CircleStop, MessageDialog::EndPoll),
            ),
            (
                may.can_show_details,
                self.ask("Message details", Glyph::Info, MessageDialog::Details),
            ),
        ]
        .into_iter()
        .filter(|(may, _)| *may)
        .map(|(_, item)| item.into())
    }

    /// What came with it and can be kept.
    fn received(&self, may: &MessagePermissions) -> Vec<Entry> {
        let message = self.message;
        if message.kind != MessageKind::Normal || message.deleted {
            return Vec::new();
        }
        let mut entries = Vec::new();
        if message.sticker.is_some() && self.app.app().can(Feature::Stickers) {
            let pack = MessageDialog::StickerPack;
            entries.push(self.ask("View sticker pack", Glyph::Sticker, pack).into());
        }
        // The user's own are theirs already.
        let emoji = message.custom_emoji.as_deref().filter(|_| !may.own);
        let add = |label: &str, name: &str| {
            let dialog = MessageDialog::Emoji(name.to_owned());
            self.ask(label, Glyph::Smile, dialog)
        };
        match emoji.unwrap_or_default() {
            [] => {}
            [one] => {
                let label = format!("Add :{}: to my emoji", one.name);
                entries.push(add(&label, &one.name).into());
            }
            several => {
                let items = several.iter().map(|one| {
                    let label = format!(":{}:", one.name);
                    let item = Item {
                        icon: None,
                        ..add(&label, &one.name)
                    };
                    item.into()
                });
                let several = submenu("Add to my emoji", Glyph::Smile, items.collect());
                entries.push(Entry::Submenu(several));
            }
        }
        entries
    }

    fn copying(&self, may: &MessagePermissions) -> Vec<Entry> {
        if !may.can_copy {
            return Vec::new();
        }
        let [text, markdown] = [
            copy_text(self.app, self.message),
            copy_markdown(self.app, self.message),
        ];
        vec![
            Entry::Separator,
            Item::new("Copy text", text).icon(Glyph::Copy).into(),
            Item::new("Copy as Markdown", markdown)
                .icon(Glyph::FileCode)
                .into(),
        ]
    }

    fn deleting(&self, may: &MessagePermissions) -> Vec<Entry> {
        if !may.can_delete {
            return Vec::new();
        }
        let delete = |label: &str, whom: DeleteFor| {
            let item = self.ask(label, Glyph::Trash, MessageDialog::Delete(whom));
            Entry::from(item.danger())
        };
        let mut entries = vec![Entry::Separator];
        if may.can_delete_for_everyone {
            entries.push(delete("Delete for everyone", DeleteFor::Everyone));
        }
        if may.can_admin_delete {
            let whom = DeleteFor::EveryoneAsAdmin;
            entries.push(delete("Delete for everyone (admin)", whom));
        }
        entries.push(delete("Delete for me", DeleteFor::Me));
        entries
    }
}

/// What plugins add to the menu.
fn tools(app: &Snowdrop, message: &Message) -> Vec<Entry> {
    let tools = app.plugins.slots.tools_for(message).into_iter();
    let tools = tools.filter(|tool| tool.in_menu);
    let items = tools.map(|tool| match tool.kind {
        ToolKind::CopyMarkdown => {
            let copy = copy_markdown(app, message);
            Item::new("Copy as Markdown", copy).icon(Glyph::FileCode)
        }
        ToolKind::CountWords => Item::new("Word count", count_words(message)).icon(Glyph::Sigma),
    });
    std::iter::once(Entry::Separator)
        .chain(items.map(Entry::from))
        .collect()
}

pub fn count_words(message: &Message) -> Choice {
    Choice::CountWords(message.body.clone())
}

pub fn copy_text(app: &Snowdrop, message: &Message) -> Choice {
    let contacts = app.stores.contacts.get();
    let name_of = |id: &ContactId| contacts.display_name(id).to_owned();
    Choice::Copy {
        text: plain_text(&message.body, &message.ranges, &name_of, Spoilers::Show),
        what: "message text",
    }
}

pub fn copy_markdown(app: &Snowdrop, message: &Message) -> Choice {
    let contacts = app.stores.contacts.get();
    let name_of = |id: &ContactId| contacts.display_name(id).to_owned();
    Choice::Copy {
        text: markdown_writer::write(&message.body, &message.ranges, &name_of).text,
        what: "Markdown",
    }
}
