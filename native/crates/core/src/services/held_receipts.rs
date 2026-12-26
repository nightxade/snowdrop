//! Receipts that came before the answer to the send they are about.
//!
//! A receipt names the time the server gave our message, which we only learn from that answer.

use std::collections::HashMap;

use snowdrop_domain::ContactId;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageStatus, ReceiptStatus, Receipts};
use snowdrop_domain::message_ops::{advance_status, apply_recipient_receipt};

const TTL: Millis = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldReceipt {
    /// The furthest anyone got.
    pub status: MessageStatus,
    pub recipients: Option<Receipts>,
    at: Millis,
}

#[derive(Debug, Default)]
pub struct HeldReceipts(HashMap<Millis, HeldReceipt>);

impl HeldReceipts {
    pub fn hold(&mut self, sent_at: Millis, from: &ContactId, status: ReceiptStatus, now: Millis) {
        self.prune(now);
        let reached = match status {
            ReceiptStatus::Delivered => MessageStatus::Delivered,
            ReceiptStatus::Read => MessageStatus::Read,
        };
        let held = self.0.entry(sent_at).or_insert_with(|| HeldReceipt {
            status: reached,
            recipients: None,
            at: now,
        });
        held.status = advance_status(held.status, reached);
        held.at = now;
        apply_recipient_receipt(&mut held.recipients, from, status, now);
    }

    /// What came for our message of `sent_at`, and lets go of it.
    pub fn take(&mut self, sent_at: Millis, now: Millis) -> Option<HeldReceipt> {
        self.prune(now);
        self.0.remove(&sent_at)
    }

    fn prune(&mut self, now: Millis) {
        self.0.retain(|_, held| now - held.at <= TTL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReceiptStatus::{Delivered, Read};

    fn held(receipts: &[(&str, ReceiptStatus, Millis)]) -> HeldReceipts {
        let mut all = HeldReceipts::default();
        for (who, status, now) in receipts {
            all.hold(100, &ContactId::from(*who), *status, *now);
        }
        all
    }

    fn recipients(held: HeldReceipt) -> Vec<(String, ReceiptStatus, Millis)> {
        let all = held.recipients.into_iter().flatten();
        all.map(|(who, r)| (who.to_string(), r.status, r.at))
            .collect()
    }

    fn expected(all: &[(&str, ReceiptStatus, Millis)]) -> Vec<(String, ReceiptStatus, Millis)> {
        all.iter()
            .map(|(who, status, at)| ((*who).to_owned(), *status, *at))
            .collect()
    }

    #[test]
    fn a_receipt_is_kept_until_taken_once() {
        let mut all = held(&[("ana", Delivered, 0)]);
        let one = all.take(100, 0).expect("held");
        assert_eq!(one.status, MessageStatus::Delivered);
        assert_eq!(recipients(one), expected(&[("ana", Delivered, 0)]));
        assert_eq!(all.take(100, 0), None);
    }

    #[test]
    fn the_row_goes_as_far_as_anyone_and_each_person_as_far_as_they_did() {
        let one = held(&[("ana", Delivered, 0), ("bo", Read, 10)]).take(100, 10);
        let one = one.expect("held");
        assert_eq!(one.status, MessageStatus::Read);
        assert_eq!(
            recipients(one),
            expected(&[("ana", Delivered, 0), ("bo", Read, 10)])
        );
        let late = held(&[("ana", Read, 0), ("ana", Delivered, 10)]).take(100, 10);
        assert_eq!(
            recipients(late.expect("held")),
            expected(&[("ana", Read, 0)])
        );
    }

    #[test]
    fn a_receipt_is_given_up_after_a_minute() {
        assert!(held(&[("ana", Delivered, 0)]).take(100, TTL).is_some());
        assert!(held(&[("ana", Delivered, 0)]).take(100, TTL + 1).is_none());
    }
}
