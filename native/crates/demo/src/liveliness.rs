//! Makes the demo feel lived in: every few seconds someone types, says something or reacts.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_core::Timer;
use snowdrop_core::backend::{Event, MessageRef};
use snowdrop_domain::message::{MessageKind, Reaction};
use snowdrop_domain::{ContactId, ConversationId, Message};

use crate::backend::Inner;
use crate::script::render;

const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🎯", "🎉", "👀"];

#[derive(Default)]
pub(crate) struct Liveliness {
    running: Cell<bool>,
    next: Cell<u64>,
    /// Everything still to happen; dropping it is how it is called off.
    timers: RefCell<HashMap<u64, Timer>>,
}

impl Inner {
    pub(crate) fn set_lively(self: &Rc<Self>, lively: bool) {
        if self.liveliness.running.replace(lively) == lively {
            return;
        }
        if lively {
            self.next_moment();
        } else {
            self.liveliness.timers.take();
        }
    }

    pub(crate) fn is_lively(&self) -> bool {
        self.liveliness.running.get()
    }

    /// Has the other person of a direct chat answer in a while.
    pub(crate) fn answer(self: &Rc<Self>, chat: &ConversationId) {
        if !self.is_lively() {
            return;
        }
        let Some(who) = self.someone_in(chat) else {
            return;
        };
        let typing = self.random.borrow_mut().int(1_500, 4_000);
        self.type_and_send(chat.clone(), who, typing);
    }

    fn later(self: &Rc<Self>, ms: i64, then: impl FnOnce(&Rc<Self>) + 'static) {
        let id = self.liveliness.next.get();
        self.liveliness.next.set(id + 1);
        let weak: Weak<Self> = Rc::downgrade(self);
        let delay = Duration::from_millis(ms.unsigned_abs());
        let timer = self.runtime.after(delay, move || {
            if let Some(this) = weak.upgrade() {
                this.liveliness.timers.borrow_mut().remove(&id);
                then(&this);
            }
        });
        self.liveliness.timers.borrow_mut().insert(id, timer);
    }

    fn next_moment(self: &Rc<Self>) {
        let wait = self.random.borrow_mut().int(4_000, 9_000);
        self.later(wait, |this| {
            this.moment();
            this.next_moment();
        });
    }

    fn someone_in(&self, chat: &ConversationId) -> Option<ContactId> {
        let world = self.world.borrow();
        let members = &world.chats.get(chat)?.conversation.member_ids;
        let others: Vec<&ContactId> = members.iter().filter(|id| **id != world.me).collect();
        (!others.is_empty()).then(|| (*self.random.borrow_mut().pick(&others)).clone())
    }

    fn moment(self: &Rc<Self>) {
        let chat = {
            let world = self.world.borrow();
            if world.lively.is_empty() {
                return;
            }
            self.random.borrow_mut().pick(&world.lively).clone()
        };
        let Some(who) = self.someone_in(&chat) else {
            return;
        };
        let what = self.random.borrow_mut().unit();
        if what < 0.65 {
            let typing = self.random.borrow_mut().int(1_500, 4_500);
            self.type_and_send(chat, who, typing);
        } else if what < 0.9 {
            self.react(&chat, who);
        } else {
            // Starts typing, and thinks better of it.
            self.typing(&chat, &who, true);
            let typing = self.random.borrow_mut().int(1_000, 3_000);
            self.later(typing, move |this| this.typing(&chat, &who, false));
        }
    }

    fn typing(&self, chat: &ConversationId, who: &ContactId, typing: bool) {
        self.emitter.emit(&Event::Typing {
            chat: chat.clone(),
            who: who.clone(),
            typing,
        });
    }

    fn type_and_send(self: &Rc<Self>, chat: ConversationId, who: ContactId, typing: i64) {
        self.typing(&chat, &who, true);
        self.later(typing, move |this| {
            let said = {
                let world = this.world.borrow();
                let Some(place) = world.chats.get(&chat) else {
                    return;
                };
                let rnd = &mut *this.random.borrow_mut();
                let line = *rnd.pick(&place.lines);
                render(rnd, line, &who, &world.me, &place.conversation.member_ids)
            };
            this.typing(&chat, &who, false);
            let (body, ranges) = said;
            this.deliver(Message {
                body,
                ranges,
                ..Message::new(chat, who, this.runtime.now())
            });
        });
    }

    fn react(&self, chat: &ConversationId, who: ContactId) {
        let (target, reaction) = {
            let mut world = self.world.borrow_mut();
            let Some(place) = world.chats.get_mut(chat) else {
                return;
            };
            let recent = place.history.len().saturating_sub(6);
            let fit = |i: &usize| {
                let message = &place.history[*i];
                message.kind == MessageKind::Normal && !message.deleted
            };
            let recent: Vec<usize> = (recent..place.history.len()).filter(fit).collect();
            if recent.is_empty() {
                return;
            }
            let rnd = &mut *self.random.borrow_mut();
            let message = &mut place.history[*rnd.pick(&recent)];
            let reaction = Reaction {
                emoji: (*rnd.pick(&REACTIONS)).to_owned(),
                author_id: who,
                at: self.runtime.now(),
            };
            message
                .reactions
                .retain(|r| r.author_id != reaction.author_id);
            message.reactions.push(reaction.clone());
            (MessageRef::to(message), reaction)
        };
        self.emitter.emit(&Event::Reaction {
            chat: chat.clone(),
            target,
            reaction,
            remove: false,
            server_at: None,
        });
    }
}
