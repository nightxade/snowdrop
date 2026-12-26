//! A message's way out: trying to send it, and recording how that ended.

use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{Attachment, BodyRange, LinkPreview, MessageStatus};
use snowdrop_domain::message_actions::Refusal;
use snowdrop_domain::message_ops::{advance_status, merge_outgoing_commit, merge_receipts};
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_history::{History, OutboxEntry, SentMedia};

use super::super::app::closed;
use super::super::held_receipts::HeldReceipt;
use super::super::previews;
use super::super::sent_markers::SentMarker;
use super::change::{Change, Meanwhile, Ongoing};
use super::{ATTACHMENTS_LOST, IdentityBlocked, Outgoing, SendService, fresh_poll, outbox};
use crate::backend::{FileData, OutgoingContent, OutgoingFile, SendInput, SendResult};
use crate::error::{Error, ErrorKind, Outcome, Result};

/// How often recording a sent message is tried before it is only kept in memory.
const COMMIT_TRIES: usize = 3;

/// A pending row that says otherwise was acknowledged by the backend.
fn is_acknowledged(message: &Message) -> bool {
    !matches!(
        message.status,
        MessageStatus::Pending | MessageStatus::Failed
    )
}

/// The acknowledged attachment, with the size known here if the backend does not say.
pub(super) fn with_size(sent: Attachment, local: Option<&Attachment>) -> Attachment {
    Attachment {
        width: sent.width.or_else(|| local?.width),
        height: sent.height.or_else(|| local?.height),
        ..sent
    }
}

/// Whether our own copy of a sent file is kept. Of a picture, so that the viewer shows it as it was
/// sent and not the small preview; of anything the backend can't give back, as it is the only one.
fn is_original_kept(sent: &Attachment, file: &OutgoingFile) -> bool {
    let kind = file.content_type.split(';').next().unwrap_or_default();
    let picture = matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp"
    );
    picture || sent.url.is_none()
}

/// A sent message as it is to be stored.
#[derive(Clone)]
struct Landed {
    message: Message,
    /// The files to keep, by attachment.
    originals: Vec<(String, FileData)>,
}

impl Landed {
    /// Reads the files. One that is gone from the disk is not worth losing the message for.
    fn read(mut self) -> (Message, Vec<SentMedia>) {
        let mut media = Vec::new();
        for (id, data) in self.originals {
            if let Ok(data) = data.read() {
                let data = data.to_vec();
                media.push(SentMedia { id, data });
            } else {
                let attachments = self.message.attachments.iter_mut();
                attachments
                    .filter(|a| a.id == id)
                    .for_each(|a| a.original = false);
            }
        }
        (self.message, media)
    }
}

fn add_receipts(message: &mut Message, held: Option<&HeldReceipt>) {
    if let Some(held) = held {
        merge_receipts(&mut message.receipts, held.recipients.as_ref());
        message.status = advance_status(message.status, held.status);
    }
}

type Reaction = LocalBoxFuture<'static, Result<()>>;

impl SendService {
    pub(super) async fn attempt(&self, out: &Rc<Outgoing>) {
        let (ended, wait) = oneshot::channel();
        let tries = &self.0.tries;
        tries.borrow_mut().insert(out.nonce.clone(), wait.shared());
        self.deliver(out).await;
        tries.borrow_mut().remove(&out.nonce);
        // Nobody has to be waiting.
        let _ = ended.send(());
    }

    async fn deliver(&self, out: &Rc<Outgoing>) {
        let app = &self.0.app;
        out.in_flight.set(true);
        let started_at = out.requested_at.get().unwrap_or_else(|| app.runtime.now());
        // Before the backend hears of it: a row that still says so after a restart was cut off, and
        // may have gone out.
        let begun = self.change_stored(&MessageId::pending(&out.nonce), |m| {
            if !is_acknowledged(m) {
                m.status = MessageStatus::Pending;
                m.send_started = true;
            }
        });
        if let Err(error) = begun.await {
            log::error!("saving a send before it goes out failed: {error}");
        }
        if out.abandoned.get() {
            self.drop_abandoned(out, None).await;
            return;
        }
        // As it is when the message goes out, which is what the daemon applies.
        let timer = app
            .stores
            .conversations
            .get()
            .get(&out.chat)
            .map(|c| c.expire_timer_sec);
        // The chat may have been blocked while the message was being stored.
        let refused = self.refusal(&out.chat).map(Refusal::message);
        let answer = if let Some(why) = refused {
            Err(Error::refused(why))
        } else {
            let input = out.input.borrow().clone();
            let sent = app.closing.unless_closed(app.backend.send(input)).await;
            // It may have left already.
            sent.unwrap_or_else(|| Err(closed().outcome(Outcome::MaybeSent)))
        };
        match answer {
            Err(error) => self.failed(out, error, refused, started_at).await,
            Ok(_) if out.abandoned.get() => self.drop_abandoned(out, None).await,
            Ok(result) => {
                self.0.landing.borrow_mut().push(Rc::clone(out));
                self.land(out, result, timer.unwrap_or(0)).await;
                self.0.landing.borrow_mut().retain(|o| !Rc::ptr_eq(o, out));
            }
        }
    }

    async fn failed(
        &self,
        out: &Rc<Outgoing>,
        error: Error,
        refused: Option<&'static str>,
        started_at: Millis,
    ) {
        out.in_flight.set(false);
        if out.abandoned.get() {
            self.drop_abandoned(out, None).await;
            return;
        }
        let id = MessageId::pending(&out.nonce);
        let unconfirmed = error.outcome == Outcome::MaybeSent;
        let queue = out.queue.take();
        let deleted = |op: &Ongoing| matches!(op.change, Change::Delete { .. });
        if !unconfirmed && queue.iter().any(deleted) {
            // Deleted while it was on its way, and it never went out.
            self.forget(&out.nonce);
            if let Err(error) = self.discard_stored(&out.nonce).await {
                log::error!("removing an unsent message failed: {error}");
            }
            self.take_off_screen(&out.chat, &out.nonce).await;
            log::error!("send failed: {error}");
            return;
        }
        // What was done to it meanwhile. A reaction has nothing to react to. The newest edit is what
        // the next try sends, but not if this one may have gone out: then the row shows what the
        // others may have. The newest is undone first, as each goes back to what it found.
        let mut rewrite = None;
        for op in queue.iter().rev() {
            self.change_shown(&out.chat, &id, |m| {
                op.change.undo(m, &Meanwhile::default());
            });
            if let (Change::Edit(edited), false, None) = (&op.change, unconfirmed, &rewrite) {
                rewrite = Some((edited.body.clone(), edited.ranges.clone()));
            }
        }
        drop(queue);
        if let Some((body, ranges)) = &rewrite {
            rewrite_input(out, body, ranges);
        }

        let blocked = error.untrusted.clone();
        let (contacts, reason) = (blocked.clone(), refused.map(str::to_owned));
        let rewritten = rewrite.is_some();
        let mark = move |m: &mut Message| {
            m.status = MessageStatus::Failed;
            m.send_started = false;
            m.send_unconfirmed |= unconfirmed;
            if !contacts.is_empty() {
                m.blocked_by_identity = Some(contacts.clone());
            }
            if reason.is_some() {
                m.failure_reason.clone_from(&reason);
            }
            if let Some((body, ranges)) = &rewrite {
                m.body.clone_from(body);
                m.ranges.clone_from(ranges);
            }
        };
        // What the user sees counts, whether or not it can be stored.
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.update(&out.chat, &id, &mark));
        if let Err(error) = self.change_stored(&id, mark).await {
            log::error!("saving a failed send failed: {error}");
        }
        if rewritten
            && !out.abandoned.get()
            && let Err(error) = self.store_input(out).await
        {
            // The next try sends the new text from memory all the same.
            log::debug!("the new text of an unsent message was not saved: {error}");
        }
        if out.abandoned.get() {
            self.drop_abandoned(out, None).await;
            return;
        }
        log::error!("send failed: {error}");
        if !blocked.is_empty() {
            self.0.blocked.emit(&IdentityBlocked {
                chat: out.chat.clone(),
                nonce: out.nonce.clone(),
                contacts: blocked,
                started_at,
            });
        }
    }

    /// Stores what the next try is to send.
    pub(super) fn store_input(&self, out: &Outgoing) -> LocalBoxFuture<'static, Result<()>> {
        let input = out.input.borrow().clone();
        let (nonce, created_at) = (out.nonce.clone(), out.created_at);
        self.0.app.archive.run(move |h| {
            let entry = outbox::entry(nonce, created_at, &input)?;
            h.put_outbox(&entry)
        })
    }

    /// Its chat was deleted: nothing of it stays, whatever was written before that was noticed.
    async fn drop_abandoned(&self, out: &Outgoing, stored: Option<&MessageId>) {
        self.forget(&out.nonce);
        let id = MessageId::pending(&out.nonce);
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.remove(&out.chat, &[id]));
        let (nonce, stored) = (out.nonce.clone(), stored.cloned());
        let gone = self.0.app.archive.run(move |h| {
            if let Some(stored) = &stored {
                h.delete(stored)?;
            }
            h.discard_outgoing(&nonce)
        });
        if let Err(error) = gone.await {
            log::debug!("a deleted chat's last message was not removed: {error}");
        }
    }

    // Acknowledged

    async fn land(&self, out: &Rc<Outgoing>, result: SendResult, timer: u32) {
        let app = &self.0.app;
        let landed = self.build(out, &result, timer).await;
        // Nothing is written for a chat that was deleted meanwhile.
        if out.abandoned.get() {
            self.drop_abandoned(out, None).await;
            return;
        }
        let stored = match &landed {
            Ok(landed) => self.commit(&out.nonce, landed).await,
            Err(error) => Err(error.clone()),
        };
        let mut stored = match stored {
            Ok(stored) if out.abandoned.get() => {
                self.drop_abandoned(out, Some(&stored.id)).await;
                return;
            }
            Ok(stored) => stored,
            Err(_) if out.abandoned.get() => {
                self.drop_abandoned(out, None).await;
                return;
            }
            Err(error) => {
                let landed = landed.ok().map(|landed| landed.message);
                self.keep_unrecorded(out, result.sent_at, &error, landed)
                    .await;
                return;
            }
        };
        self.0.outgoing.borrow_mut().remove(&out.nonce);

        // What came for it before it was stored found no row and waits for it.
        let now = app.runtime.now();
        let early = &self.0.sync.parts().early;
        let receipts = early.receipts.borrow_mut().take(result.sent_at, now);
        let ops = early.ops.borrow_mut().take(&stored.id, now);
        // Read again in any case: receipts may have reached the stored row since.
        let settled = self.change_stored(&stored.id, move |m| {
            add_receipts(m, receipts.as_ref());
            for op in &ops {
                op(m);
            }
        });
        match settled.await {
            Ok(settled) => stored = settled.unwrap_or(stored),
            Err(error) => log::error!("finishing a sent message failed: {error}"),
        }
        if out.abandoned.get() {
            self.drop_abandoned(out, Some(&stored.id)).await;
            return;
        }
        self.keep_files(out, &stored);
        self.show_sent(out, &stored).await;
        // Writing means having seen what came before. It is a read like any other, so that the
        // senders and the user's other devices hear of it.
        self.read_chat(&out.chat).await;
        self.send_queued(out, &stored).await;
    }

    /// The message as it was sent, without what was done to it since.
    async fn build(&self, out: &Outgoing, result: &SendResult, timer: u32) -> Result<Landed> {
        let app = &self.0.app;
        let loaded = {
            let messages = app.stores.messages.get();
            messages.find_by_nonce(&out.chat, &out.nonce).cloned()
        };
        let row = if let Some(row) = loaded {
            Some(Rc::unwrap_or_clone(row))
        } else {
            let id = MessageId::pending(&out.nonce);
            app.archive.run(move |h| h.get(&id)).await?
        };
        let me = self.me()?;
        let now = app.runtime.now();
        let early = &self.0.sync.parts().early.receipts;
        let early = early.borrow_mut().take(result.sent_at, now);
        let input = out.input.borrow().clone();

        let mut message = Message {
            received_at: row.as_ref().map_or(now, |r| r.received_at),
            seq: row.as_ref().and_then(|r| r.seq),
            quote: input.quote,
            status: MessageStatus::Sent,
            nonce: Some(out.nonce.clone()),
            sent_emoji: row.as_ref().and_then(|r| r.sent_emoji.clone()),
            failed_recipients: Some(&result.failures)
                .filter(|failures| !failures.is_empty())
                .map(|failures| failures.iter().map(|f| f.recipient.clone()).collect()),
            // The user's own message disappears that long after it was sent, as on Desktop.
            expires_at: (timer > 0).then(|| result.sent_at + Millis::from(timer) * 1000),
            ..Message::new(out.chat.clone(), me, result.sent_at)
        };
        add_receipts(&mut message, early.as_ref());
        let mut originals = Vec::new();
        match input.content {
            OutgoingContent::Sticker(sticker) => message.sticker = Some(sticker),
            OutgoingContent::Poll(poll) => message.poll = Some(fresh_poll(&poll)),
            OutgoingContent::Text(text) => {
                message.body = text.body;
                message.ranges = text.ranges;
                let shown = row.map(|r| (r.attachments, r.previews));
                let (shown, previews) = shown.unwrap_or_default();
                if let Some(sent) = &result.attachments {
                    let sized = sent.iter().enumerate();
                    let sized = sized.map(|(at, a)| with_size(a.clone(), shown.get(at)));
                    message.attachments = sized.collect();
                    for (sent, file) in message.attachments.iter_mut().zip(text.files) {
                        if is_original_kept(sent, &file) {
                            sent.original = true;
                            originals.push((sent.id.clone(), file.data));
                        }
                    }
                } else {
                    message.attachments = shown;
                }
                let local = previews.iter().flatten().next();
                let local = local.and_then(|p| p.image.as_ref());
                message.previews = result.preview.clone().map(|preview| {
                    let image = preview.image.map(|image| with_size(image, local));
                    vec![LinkPreview { image, ..preview }]
                });
            }
        }
        Ok(Landed { message, originals })
    }

    /// The message has gone out, so this is worth more than one try.
    async fn commit(&self, nonce: &str, landed: &Landed) -> Result<Message> {
        let mut tries = 0;
        loop {
            let (nonce, landed) = (nonce.to_owned(), landed.clone());
            let stored = self.0.app.archive.run(move |h| {
                let (message, media) = landed.read();
                h.commit_outgoing(&nonce, &message, merge_outgoing_commit, &media)
            });
            tries += 1;
            match stored.await {
                Ok(stored) => return Ok(stored.message),
                Err(error) if tries == COMMIT_TRIES => return Err(error),
                Err(_) => {}
            }
        }
    }

    /// From now on the history has the files, or the backend does. Those that neither took stay
    /// here for this session.
    fn keep_files(&self, out: &Outgoing, sent: &Message) {
        let files = &self.0.files;
        files.release(&out.nonce);
        let input = out.input.borrow();
        let OutgoingContent::Text(text) = &input.content else {
            return;
        };
        let only_here = |a: &Attachment| !a.original && a.url.is_none();
        for (sent, file) in sent.attachments.iter().zip(&text.files) {
            if only_here(sent) {
                files.put(sent.id.clone(), file.clone());
            }
        }
        let shown = sent.previews.iter().flatten().next();
        let shown = shown.and_then(|p| p.image.as_ref());
        let local = text.preview.as_ref().and_then(|p| p.image.as_ref());
        if let (Some(shown), Some(local)) = (shown.filter(|a| only_here(a)), local) {
            files.put(shown.id.clone(), local.clone());
        }
    }

    /// Puts the real message in the place of its pending row, with what the user did to it since.
    async fn show_sent(&self, out: &Rc<Outgoing>, sent: &Message) {
        let app = &self.0.app;
        let mut shown = sent.clone();
        for op in out.queue.borrow().iter() {
            op.change.apply(&mut shown);
        }
        let stores = &app.stores;
        // What follows it under its pending id does so under the real one.
        self.0
            .sequences
            .rename(&MessageId::pending(&out.nonce), &sent.id);
        stores
            .messages
            .update(|m| m.reconcile(&out.chat, &out.nonce, shown.clone()));
        let shown = Rc::new(shown);
        stores
            .conversations
            .update(|c| c.note_latest(Rc::clone(&shown)));
        self.start_reactions(out, sent);
        self.0.sync.sent(Rc::clone(&shown));
        if let Err(error) = previews::settle_after_send(app, &shown).await {
            log::debug!("a preview stays as it is: {error}");
        }
        if let Some(at) = sent.expires_at {
            self.0.sync.expiry().note_expiry(at);
        }
    }

    async fn read_chat(&self, chat: &ConversationId) {
        let stores = &self.0.app.stores;
        // A "New" line that stood where the user had read to, with nothing unread, moves along: a
        // reply that is read as it comes starts no line. One left behind by unread messages stays.
        let marker = stores.ui.get().unread_marker(chat);
        let together = {
            let conversations = stores.conversations.get();
            let unread = conversations.unread(chat);
            marker.is_some()
                && marker == conversations.read_cursor(chat)
                && unread.count == 0
                && unread.mentions == 0
        };
        match self.0.sync.reads().mark_read(chat).await {
            Ok(receipts) => receipts.settled().await,
            Err(error) => log::error!("marking the chat read after sending failed: {error}"),
        }
        let cursor = stores.conversations.get().read_cursor(chat);
        if together && cursor.is_some() && stores.ui.get().unread_marker(chat) == marker {
            stores.ui.update(|u| u.set_unread_marker(chat, cursor));
        }
    }

    // What the user did to it while it was on its way

    /// Its reactions take their turns now, before any made on the real message.
    fn start_reactions(&self, out: &Rc<Outgoing>, sent: &Message) {
        let mut started = Vec::new();
        for (at, op) in out.queue.borrow().iter().enumerate() {
            if !matches!(op.change, Change::React { .. }) {
                continue;
            }
            let (this, out) = (self.clone(), Rc::clone(out));
            let (mut change, sent) = (op.change.clone(), sent.clone());
            let call = self.0.reactions.in_order(&sent.id.clone(), async move {
                if out.abandoned.get() {
                    return Err(Error::new(ErrorKind::Cancelled, "its chat was deleted"));
                }
                this.require_sendable(&out.chat)?;
                change.send(&this.0.app, &sent).await
            });
            started.push((at, self.run(call).boxed_local()));
        }
        out.reactions.replace(started);
    }

    async fn send_queued(&self, out: &Rc<Outgoing>, sent: &Message) {
        let mut reactions: std::collections::HashMap<usize, Reaction> =
            out.reactions.take().into_iter().collect();
        for (at, mut op) in out.queue.take().into_iter().enumerate() {
            if out.abandoned.get() {
                self.drop_abandoned(out, Some(&sent.id)).await;
                return;
            }
            let told = match reactions.remove(&at) {
                Some(reaction) => reaction.await,
                // Only where the chat still allows it.
                None => match self.require_sendable(&out.chat) {
                    Ok(()) => op.change.send(&self.0.app, sent).await,
                    Err(error) => Err(error),
                },
            };
            let done = match told {
                Ok(()) => {
                    let change = op.change.clone();
                    let stored = self.change_stored(&sent.id, move |m| change.apply(m));
                    stored.await.map(|_| ())
                }
                Err(error) => Err(error),
            };
            match done {
                Ok(()) => op.succeeded(),
                Err(error) => {
                    self.take_back(&out.chat, &sent.id, &mut op, None);
                    log::error!("{} failed: {error}", op.change.name());
                }
            }
        }
    }

    // Sent, but not stored

    /// The message went out, so it is never sent again: it shows as sent, under its real id, so
    /// that the copy the phone tells of is the same message. The next start finds a marker kept
    /// outside the history, or what the pending row says, and finishes the job.
    async fn keep_unrecorded(
        &self,
        out: &Rc<Outgoing>,
        sent_at: Millis,
        error: &Error,
        landed: Option<Message>,
    ) {
        let app = &self.0.app;
        let id = MessageId::pending(&out.nonce);
        self.0.outgoing.borrow_mut().remove(&out.nonce);
        out.in_flight.set(false);
        log::error!("recording a sent message failed, it is not sent again: {error}");
        let marker = SentMarker {
            sent_at,
            expires_at: landed.as_ref().and_then(|m| m.expires_at),
        };
        self.0.markers.set(&out.nonce, marker);
        let Some(mut message) = landed else {
            // There is no account to make the message for.
            let mark = move |m: &mut Message| {
                m.status = MessageStatus::Sent;
                m.sent_at = sent_at;
                m.send_started = false;
            };
            app.stores
                .messages
                .update(|m| m.update(&out.chat, &id, mark));
            for op in out.queue.take() {
                log::error!("{} on it is dropped", op.change.name());
                self.change_shown(&out.chat, &id, |m| {
                    op.change.undo(m, &Meanwhile::default());
                });
            }
            // It shows already.
            let _ = self.change_stored(&id, mark).await;
            return;
        };
        for attachment in &mut message.attachments {
            attachment.original = false;
        }
        let row = message.clone();
        let keep = self.change_stored(&id, move |m| {
            *m = Message {
                id: m.id.clone(),
                seq: row.seq.or(m.seq),
                ..row
            };
        });
        let _ = keep.await;
        let now = app.runtime.now();
        let early = &self.0.sync.parts().early.receipts;
        let late = early.borrow_mut().take(sent_at, now);
        add_receipts(&mut message, late.as_ref());
        self.keep_files(out, &message);
        self.show_sent(out, &message).await;
        self.send_queued(out, &message).await;
    }

    // After a restart

    /// Brings back what was not sent. It was interrupted, so it comes back as failed, to be sent
    /// again by the user and never by itself.
    pub fn restore_outbox(&self) -> impl Future<Output = Result<()>> + use<> {
        let this = self.clone();
        self.run(async move {
            let entries = this.0.app.archive.run(History::list_outbox).await?;
            for entry in entries {
                if let Err(error) = this.restore(entry).await {
                    log::error!("restoring an unsent message failed: {error}");
                }
            }
            Ok(())
        })
    }

    async fn restore(&self, entry: OutboxEntry) -> Result<()> {
        if self.outgoing(&entry.nonce).is_some() {
            return Ok(());
        }
        let app = &self.0.app;
        let id = MessageId::pending(&entry.nonce);
        let input = outbox::input(&entry);
        let lost = input.is_none();
        // Sent, but not recorded: known by the marker, or by the row itself.
        let marker = self.0.markers.get(&entry.nonce);
        let mark = move |m: &mut Message| {
            if is_acknowledged(m) {
                return;
            }
            let cut_off = std::mem::take(&mut m.send_started);
            if let Some(marker) = marker {
                m.status = MessageStatus::Sent;
                m.sent_at = marker.sent_at;
                m.expires_at = marker.expires_at.or(m.expires_at);
                return;
            }
            m.status = MessageStatus::Failed;
            m.send_unconfirmed |= cut_off;
            if lost {
                m.failure_reason = Some(ATTACHMENTS_LOST.to_owned());
            }
        };
        let row = self.change_stored(&id, mark).await?;
        if let Some(row) = row.as_ref().filter(|row| is_acknowledged(row)) {
            return self.finish_acknowledged(&entry.nonce, row).await;
        }
        if let (None, Some(input)) = (marker, &input) {
            self.0.files.hold(&entry.nonce, input);
            self.track(&entry.nonce, entry.created_at, input.clone());
        }
        let messages = &app.stores.messages;
        if row.is_some() {
            messages.update(|m| m.update(&entry.chat, &id, mark));
            return Ok(());
        }
        // Without its row it would be neither seen nor sent.
        let (Some(input), Some(me)) = (input, app.self_id()) else {
            return Ok(());
        };
        let mut row = self.row_of(&entry, &input, me)?;
        mark(&mut row);
        let nonce = entry.nonce.clone();
        let stored = app.archive.run(move |h| {
            row.seq = Some(h.allocate_seq()?);
            h.stage_outgoing(&row, &entry)?;
            Ok(row)
        });
        let row = stored.await?;
        if marker.is_some() {
            return self.finish_acknowledged(&nonce, &row).await;
        }
        messages.update(|m| m.append_live(row));
        Ok(())
    }

    /// The pending row of a stored send.
    fn row_of(&self, entry: &OutboxEntry, input: &SendInput, me: ContactId) -> Result<Message> {
        let quote = input.quote.clone();
        let mut row = Message {
            sent_at: entry.created_at,
            received_at: entry.created_at,
            ..self.pending_row(&entry.nonce, &entry.chat, me, quote)
        };
        match &input.content {
            OutgoingContent::Text(text) => {
                row.body.clone_from(&text.body);
                row.ranges.clone_from(&text.ranges);
                let files = text.files.iter().enumerate();
                let files = files.map(|(at, file)| {
                    super::draft::shown_file(file, super::draft::file_id(&entry.nonce, at))
                });
                row.attachments = files.collect::<Result<_>>()?;
            }
            OutgoingContent::Sticker(sticker) => row.sticker = Some(sticker.clone()),
            OutgoingContent::Poll(poll) => row.poll = Some(fresh_poll(poll)),
        }
        Ok(row)
    }

    /// Turns the row of a message that was sent but not recorded into the real one.
    async fn finish_acknowledged(&self, nonce: &str, row: &Message) -> Result<()> {
        let Some(me) = self.0.app.self_id() else {
            return Ok(());
        };
        let message = Message {
            id: MessageId::new(&me, row.sent_at),
            nonce: Some(nonce.to_owned()),
            ..row.clone()
        };
        let name = nonce.to_owned();
        let stored = self
            .0
            .app
            .archive
            .run(move |h| h.commit_outgoing(&name, &message, merge_outgoing_commit, &[]));
        // Its entry stays if this fails, so the next start tries again.
        let stored = stored.await?.message;
        self.0.markers.clear(nonce);
        if let Some(at) = stored.expires_at {
            self.0.sync.expiry().note_expiry(at);
        }
        let messages = &self.0.app.stores.messages;
        messages.update(|m| m.reconcile(&row.conversation_id, nonce, stored));
        Ok(())
    }
}

/// Changes the text that is to be sent.
pub(super) fn rewrite_input(out: &Outgoing, body: &str, ranges: &[BodyRange]) {
    if let OutgoingContent::Text(text) = &mut out.input.borrow_mut().content {
        body.clone_into(&mut text.body);
        ranges.clone_into(&mut text.ranges);
    }
}
