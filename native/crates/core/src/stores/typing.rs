//! Who is typing.

use std::collections::{BTreeMap, HashMap};

use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

/// How long "typing" lasts unless it is sent again. Clients repeat it about every 10 s and do not
/// always say when it stops; 15 s is what Signal's own apps allow.
pub const TYPING_TTL: Millis = 15_000;

#[derive(Debug, Default)]
pub struct Typing {
    /// When each person's indicator runs out.
    until: HashMap<ConversationId, BTreeMap<ContactId, Millis>>,
}

impl Typing {
    pub fn set(&mut self, chat: &ConversationId, who: &ContactId, typing: bool, now: Millis) {
        if typing {
            self.until
                .entry(chat.clone())
                .or_default()
                .insert(who.clone(), now + TYPING_TTL);
        } else if let Some(people) = self.until.get_mut(chat) {
            people.remove(who);
        }
    }

    /// Forgets the indicators that ran out; answers when the next one will.
    pub fn prune(&mut self, now: Millis) -> Option<Millis> {
        self.until.retain(|_, people| {
            people.retain(|_, until| *until > now);
            !people.is_empty()
        });
        self.until
            .values()
            .flat_map(BTreeMap::values)
            .min()
            .copied()
    }

    /// Always in the same order, so the words don't jump about.
    pub fn who(&self, chat: &ConversationId) -> Vec<ContactId> {
        self.until
            .get(chat)
            .map(|people| people.keys().cloned().collect())
            .unwrap_or_default()
    }
}

/// "Alex is typing…"; `None` when nobody is.
pub fn describe_typers<S: AsRef<str>>(names: &[S]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{} is typing…", one.as_ref())),
        [one, two] => Some(format!("{} and {} are typing…", one.as_ref(), two.as_ref())),
        _ => Some("Several people are typing…".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> ConversationId {
        ConversationId::group("c")
    }

    fn typing(events: &[(&str, bool, Millis)]) -> Typing {
        let mut typing = Typing::default();
        for (who, on, now) in events {
            typing.set(&chat(), &ContactId::from(*who), *on, *now);
        }
        typing
    }

    fn who(typing: &Typing) -> Vec<String> {
        typing
            .who(&chat())
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn people_are_listed_until_they_stop() {
        assert_eq!(who(&typing(&[("b", true, 0), ("a", true, 0)])), ["a", "b"]);
        let stopped = typing(&[("b", true, 0), ("a", true, 0), ("a", false, 1)]);
        assert_eq!(who(&stopped), ["b"]);
        assert!(who(&typing(&[("x", false, 0)])).is_empty());
    }

    #[test]
    fn an_indicator_runs_out_by_itself() {
        let mut t = typing(&[("a", true, 0), ("b", true, 5_000)]);
        assert_eq!(t.prune(TYPING_TTL - 1), Some(TYPING_TTL));
        assert_eq!(t.prune(TYPING_TTL), Some(5_000 + TYPING_TTL));
        assert_eq!(who(&t), ["b"]);
        assert_eq!(t.prune(5_000 + TYPING_TTL), None);
        assert!(who(&t).is_empty());
    }

    #[test]
    fn typing_sent_again_starts_the_time_over() {
        let mut t = typing(&[("a", true, 0), ("a", true, 10_000)]);
        t.prune(TYPING_TTL + 1);
        assert_eq!(who(&t), ["a"]);
    }

    #[test]
    fn typers_are_described() {
        assert_eq!(describe_typers::<&str>(&[]), None);
        assert_eq!(
            describe_typers(&["Alex"]).as_deref(),
            Some("Alex is typing…")
        );
        assert_eq!(
            describe_typers(&["Alex", "Sam"]).as_deref(),
            Some("Alex and Sam are typing…")
        );
        assert_eq!(
            describe_typers(&["A", "B", "C"]).as_deref(),
            Some("Several people are typing…")
        );
    }
}
