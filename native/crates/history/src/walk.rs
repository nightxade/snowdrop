//! The operations that have to read through history: newest first by arrival, a slice at a time,
//! so that a long one holds little, can be abandoned and can report as it goes.

use std::collections::BTreeSet;

use rusqlite::params;
use snowdrop_domain::attachments::attachment_ids_of;
use snowdrop_domain::message::MessageKind;
use snowdrop_domain::search_text::{displayed_text, fold_text};
use snowdrop_domain::{ContactId, Message};

use crate::rows::{Ctx, Raw, limit_of};
use crate::seal::Blind;
use crate::{HistoryError, Scan};

/// Rows read per slice.
pub(crate) const SLICE: usize = 500;

/// Where the walk has got to.
pub(crate) struct Walk {
    chat: Option<Blind>,
    seq: f64,
    id: Vec<u8>,
}

impl Walk {
    pub(crate) fn new(chat: Option<Blind>) -> Self {
        Self {
            chat,
            seq: f64::INFINITY,
            id: Vec::new(),
        }
    }

    /// The next rows; fewer than [`SLICE`] means there are no more.
    pub(crate) fn next(&mut self, ctx: &Ctx<'_>) -> Result<Vec<Raw>, HistoryError> {
        let rows = match self.chat {
            Some(chat) => ctx.rows(
                "SELECT id, chat, seq, body FROM messages WHERE chat = ?1 AND (seq, id) < (?2, ?3)
                 ORDER BY seq DESC, id DESC LIMIT ?4",
                params![chat, self.seq, self.id, limit_of(SLICE)],
            )?,
            None => ctx.rows(
                "SELECT id, chat, seq, body FROM messages WHERE (seq, id) < (?1, ?2)
                 ORDER BY seq DESC, id DESC LIMIT ?3",
                params![self.seq, self.id, limit_of(SLICE)],
            )?,
        };
        if let Some(last) = rows.last() {
            self.seq = last.seq;
            self.id = last.id.to_vec();
        }
        Ok(rows)
    }
}

/// Every term appears in the message as it reads on screen, case and diacritics ignored.
pub(crate) fn matches_search(
    message: &Message,
    terms: &[String],
    name_for: Option<&dyn Fn(&ContactId) -> String>,
) -> bool {
    if message.deleted || message.kind != MessageKind::Normal {
        return false;
    }
    let text = fold_text(&displayed_text(message, name_for));
    terms.iter().all(|term| text.contains(term.as_str()))
}

impl Ctx<'_> {
    pub(crate) fn attachments_in_use(
        &mut self,
        ids: &BTreeSet<String>,
        scan: &mut Scan<'_>,
    ) -> Result<BTreeSet<String>, HistoryError> {
        let mut used = BTreeSet::new();
        if ids.is_empty() {
            return Ok(used);
        }
        let mut walk = Walk::new(None);
        loop {
            scan.check()?;
            let rows = walk.next(self)?;
            for message in self.decode_all(&rows) {
                for id in attachment_ids_of(&message) {
                    if ids.contains(id) {
                        used.insert(id.to_owned());
                    }
                }
            }
            if used.len() == ids.len() || rows.len() < SLICE {
                return Ok(used);
            }
        }
    }
}
