//! The reactions under a message: one for each emoji, with who chose it.

use std::fmt;

use snowdrop_domain::Message;
use snowdrop_domain::message_ops::summarize_reactions;

use crate::look::Look;

#[derive(Clone, PartialEq, Eq)]
pub struct Reacted {
    pub emoji: String,
    pub count: usize,
    /// The user is one of them.
    pub mine: bool,
    /// By name, the user first: "You and Ana".
    pub who: String,
}

// It has names.
impl fmt::Debug for Reacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reacted").finish_non_exhaustive()
    }
}

impl Reacted {
    pub(crate) fn all(look: &Look<'_>, message: &Message) -> Vec<Self> {
        let me = look.session.self_id();
        let groups = summarize_reactions(&message.reactions);
        let reacted = groups.into_iter().map(|group| {
            let (own, others): (Vec<_>, Vec<_>) = group
                .author_ids
                .iter()
                .copied()
                .partition(|id| me == Some(*id));
            let own_names = own.iter().map(|_| "You");
            let names = others.iter().map(|id| look.contacts.display_name(id));
            Self {
                emoji: group.emoji.to_owned(),
                count: group.author_ids.len(),
                mine: !own.is_empty(),
                who: listed(&own_names.chain(names).collect::<Vec<_>>()),
            }
        });
        reacted.collect()
    }

    /// What a screen reader calls it, with what pressing it does.
    pub fn label(&self) -> String {
        let does = if self.mine {
            "Remove your reaction"
        } else {
            "React with this"
        };
        format!("{} {}: {}. {does}", self.emoji, self.count, self.who)
    }

    pub fn tooltip(&self) -> String {
        format!("{} {} reacted", self.emoji, self.who)
    }
}

fn listed(names: &[&str]) -> String {
    match names {
        [one, two, three] => format!("{one}, {two} and {three}"),
        [one, two, more @ ..] if !more.is_empty() => {
            format!("{one}, {two} and {} others", more.len())
        }
        few => few.join(" and "),
    }
}
