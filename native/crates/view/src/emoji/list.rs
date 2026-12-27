//! All the emoji there are, from emojibase's data (MIT). `native/oracle/emoji.golden.tsx` writes
//! `list.tsv`: a line for each group, and one for each emoji in it.

use std::sync::LazyLock;

use super::Emoji;

const LIST: &str = include_str!("list.tsv");

/// A version of Unicode's emoji: 13.1 is `(13, 1)`.
type Version = (u8, u8);

#[derive(Debug)]
pub struct Known {
    pub text: &'static str,
    pub label: &'static str,
    label_lower: String,
    /// Other words to find it by, all in lower case.
    tags: Vec<String>,
    pub group: usize,
    pub since: Version,
    pub is_country: bool,
    /// The same in each skin tone, or none.
    tones: Vec<&'static str>,
}

pub static GROUPS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| LIST.lines().filter_map(group).collect());

pub static EMOJI: LazyLock<Vec<Known>> = LazyLock::new(|| {
    let mut groups = 0;
    LIST.lines()
        .filter_map(|line| {
            if group(line).is_some() {
                groups += 1;
                return None;
            }
            known(line, groups - 1)
        })
        .collect()
});

fn group(line: &str) -> Option<&str> {
    line.strip_prefix("# ")
}

fn known(line: &'static str, group: usize) -> Option<Known> {
    let mut fields = line.split('\t');
    let (text, since, label) = (fields.next()?, fields.next()?, fields.next()?);
    let tags = fields.next().unwrap_or_default();
    let tones = fields.next().unwrap_or_default();
    let number = since.trim_end_matches('f');
    let (major, minor) = number.split_once('.').unwrap_or((number, "0"));
    Some(Known {
        text,
        label,
        label_lower: label.to_lowercase(),
        tags: tags.split('|').map(str::to_lowercase).collect(),
        group,
        since: (major.parse().ok()?, minor.parse().ok()?),
        is_country: number != since,
        tones: tones.split_whitespace().collect(),
    })
}

impl Known {
    /// 0 is no tone.
    pub fn in_tone(&self, tone: usize) -> Emoji {
        let toned = tone.checked_sub(1).and_then(|tone| self.tones.get(tone));
        Emoji {
            text: toned.copied().unwrap_or(self.text),
            label: self.label,
        }
    }

    /// How well it fits a search; not at all is 0. What it is called counts for more than any
    /// other word.
    pub fn fits(&self, search: &str) -> usize {
        let named = usize::from(self.label_lower.contains(search));
        let tags = self.tags.iter().filter(|tag| tag.contains(search));
        10 * named + tags.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_understood() {
        assert_eq!(GROUPS.len(), 9);
        assert_eq!(EMOJI.len() + GROUPS.len(), LIST.lines().count());
        let hand = EMOJI.iter().find(|known| known.label == "Waving hand");
        let hand = hand.expect("the list has it");
        assert_eq!(hand.since, (0, 6));
        assert_eq!(hand.in_tone(5).text, "👋🏿");
    }

    #[test]
    fn an_emoji_without_other_words_is_not_found_by_none() {
        assert!(EMOJI.iter().all(|known| !known.tags.is_empty()));
    }
}
