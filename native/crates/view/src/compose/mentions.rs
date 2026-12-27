//! A text being written, with the people mentioned in it.
//!
//! A mention is text that can be read ("@Mira Okafor") at a place that is known. Only what was
//! picked from the list is one: a name typed by hand is not. One whose text is changed is no
//! mention any more.

use std::fmt;
use std::ops::Range;

use snowdrop_domain::ContactId;
use snowdrop_domain::conversation::DraftMention;
use snowdrop_domain::text::is_letter_or_number;

/// What stands for a mention in a message.
const PLACEHOLDER: &str = "\u{fffc}";
/// How many mentions that went are kept, in case their text comes back.
const MOST_GONE: usize = 20;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Written {
    text: String,
    /// In the order of the text.
    mentions: Vec<Mention>,
    /// Those whose text went, for when an undo or a paste brings it back.
    gone: Vec<Mention>,
}

#[derive(Clone, PartialEq, Eq)]
struct Mention {
    /// The byte it starts at.
    at: usize,
    /// With the "@".
    label: String,
    who: ContactId,
}

/// A change of the text, in bytes.
#[derive(Clone, Copy)]
pub struct Edit<'a> {
    pub at: usize,
    pub removed: usize,
    pub inserted: &'a str,
    /// It is an undo, a redo, a paste or a drop: a mention that comes back with it is one again.
    /// Typing a name never makes one, or someone who was taken out would be told.
    pub brings_back: bool,
}

/// Quiet about what is written.
impl fmt::Debug for Written {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Written").finish_non_exhaustive()
    }
}

impl fmt::Debug for Edit<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Edit").finish_non_exhaustive()
    }
}

impl Mention {
    fn place(&self) -> Range<usize> {
        self.at..self.at + self.label.len()
    }
}

/// Whether a label that ends at `end` ends with a word: "@Sam" is not in "@Sammy".
fn ends_word(text: &str, end: usize) -> bool {
    !text[end..]
        .chars()
        .next()
        .is_some_and(|next| next == '_' || is_letter_or_number(next))
}

/// Where these labels are, the longest one first where two begin alike.
fn places<'a>(text: &str, labels: impl Iterator<Item = &'a str>) -> Vec<(usize, &'a str)> {
    // The "@" alone is no label.
    let mut labels: Vec<&str> = labels.filter(|label| label.len() > 1).collect();
    labels.sort_by_key(|label| std::cmp::Reverse(label.len()));
    labels.dedup();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(next) = text[from..].chars().next() {
        let is_here = |label: &&&str| {
            text[from..].starts_with(**label) && ends_word(text, from + label.len())
        };
        if let Some(label) = labels.iter().find(is_here) {
            found.push((from, *label));
            from += label.len();
        } else {
            from += next.len_utf8();
        }
    }
    found
}

impl Written {
    /// A text that was kept with [`Self::kept`]: the nth name in it is the nth that was kept.
    pub fn of(text: String, kept: &[DraftMention]) -> Self {
        let labels = kept.iter().map(|mention| mention.label.as_str());
        let mut seen: Vec<&str> = Vec::new();
        let mentions = places(&text, labels).into_iter().filter_map(|(at, label)| {
            let nth = seen.iter().filter(|before| **before == label).count();
            seen.push(label);
            let who = kept.iter().filter(|m| m.label == label).nth(nth)?;
            (!who.id.as_ref().is_empty()).then(|| Mention {
                at,
                label: label.to_owned(),
                who: who.id.clone(),
            })
        });
        let mentions = mentions.collect();
        Self {
            text,
            mentions,
            gone: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The mentions to keep beside the text. A name that is only text has an entry with nobody in
    /// it, so that the others are still the nth of theirs.
    pub fn kept(&self) -> Vec<DraftMention> {
        let labels = self.mentions.iter().map(|mention| mention.label.as_str());
        let kept = places(&self.text, labels).into_iter().map(|(at, label)| {
            let mention = self.mentions.iter().find(|mention| mention.at == at);
            DraftMention {
                id: mention.map_or_else(|| ContactId::from(""), |mention| mention.who.clone()),
                label: label.to_owned(),
            }
        });
        kept.collect()
    }

    /// The text as it is sent, and who the placeholders in it stand for.
    pub fn outgoing(&self) -> (String, Vec<ContactId>) {
        let mut out = String::with_capacity(self.text.len());
        let mut from = 0;
        for mention in &self.mentions {
            let place = mention.place();
            out.push_str(&self.text[from..place.start]);
            out.push_str(PLACEHOLDER);
            from = place.end;
        }
        out.push_str(&self.text[from..]);
        let who = self.mentions.iter().map(|mention| mention.who.clone());
        (out, who.collect())
    }

    pub fn edit(&mut self, edit: Edit<'_>) {
        let changed = edit.at..edit.at + edit.removed;
        let moved = |at: usize| at - edit.removed + edit.inserted.len();
        let labels = self.mentions.iter().chain(&self.gone);
        let labels: Vec<String> = labels.map(|mention| mention.label.clone()).collect();
        let labels = || labels.iter().map(String::as_str);
        // Names that were there already, as text, do not become mentions.
        let is_untouched =
            |place: &Range<usize>| place.end <= changed.start || place.start >= changed.end;
        let after = |place: &Range<usize>| {
            if place.end <= changed.start {
                place.start
            } else {
                moved(place.start)
            }
        };
        let old: Vec<usize> = places(&self.text, labels())
            .into_iter()
            .map(|(at, label)| at..at + label.len())
            .filter(is_untouched)
            .map(|place| after(&place))
            .collect();

        self.text.replace_range(changed.clone(), edit.inserted);
        let mut kept = Vec::with_capacity(self.mentions.len());
        for mention in std::mem::take(&mut self.mentions) {
            let place = mention.place();
            let at = if is_untouched(&place) {
                after(&place)
            } else {
                changed.start.min(place.start)
            };
            let mention = Mention { at, ..mention };
            if is_untouched(&place) && ends_word(&self.text, mention.place().end) {
                kept.push(mention);
            } else {
                self.gone.push(mention);
            }
        }
        self.mentions = kept;
        if self.text.is_empty() {
            // Written anew, a name is not to become who was meant by it before.
            self.gone.clear();
        } else if edit.brings_back {
            for (at, label) in places(&self.text, labels()) {
                if !old.contains(&at) {
                    self.bring_back(at, label);
                }
            }
        }
        let too_many = self.gone.len().saturating_sub(MOST_GONE);
        self.gone.drain(..too_many);
    }

    /// The nearest that went and had this name is mentioned here again.
    fn bring_back(&mut self, at: usize, label: &str) {
        let gone = self.gone.iter().enumerate();
        let same = gone.filter(|(_, mention)| mention.label == label);
        let nearest = same.min_by_key(|(_, mention)| mention.at.abs_diff(at));
        if let Some((nearest, _)) = nearest {
            let mention = self.gone.remove(nearest);
            self.insert(Mention { at, ..mention });
        }
    }

    /// The name that is in the text at `at` now means this person.
    pub fn pick(&mut self, at: usize, label: &str, who: &ContactId) {
        self.mentions.retain(|mention| mention.at != at);
        self.insert(Mention {
            at,
            label: label.to_owned(),
            who: who.clone(),
        });
    }

    fn insert(&mut self, mention: Mention) {
        let place = self.mentions.partition_point(|m| m.at < mention.at);
        self.mentions.insert(place, mention);
    }
}
