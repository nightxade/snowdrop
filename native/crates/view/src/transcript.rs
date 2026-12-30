//! The words of several messages as one text, for a copy of them.

use snowdrop_domain::ContactId;

use crate::MessageRow;

/// Who says something, and when.
#[derive(Clone, Copy, Debug)]
pub struct Speaker<'a> {
    pub author: &'a ContactId,
    pub name: &'a str,
    pub time: &'a str,
    /// The chat has the name above this message.
    pub opens: bool,
}

impl<'a> From<&'a MessageRow> for Speaker<'a> {
    fn from(row: &'a MessageRow) -> Self {
        Self {
            author: &row.author,
            name: &row.name,
            time: &row.time,
            opens: row.opens,
        }
    }
}

/// It says who wrote what wherever that changes. Only the message the selection begins in has no
/// name: that is above what was selected.
#[derive(Clone, Debug, Default)]
pub struct Transcript {
    text: String,
    began: bool,
    /// Who was last heard, and whether their name was above a message without words since.
    speaker: Option<ContactId>,
    opened: bool,
}

impl Transcript {
    pub fn message(&mut self, speaker: Speaker<'_>, words: &str) {
        let is_first = !std::mem::replace(&mut self.began, true);
        let is_other = self.speaker.as_ref() != Some(speaker.author);
        self.opened |= speaker.opens || is_other;
        if is_first {
            self.opened = false;
        }
        self.speaker = Some(speaker.author.clone());
        if words.is_empty() {
            return;
        }
        if std::mem::take(&mut self.opened) {
            if !self.text.is_empty() {
                self.text.push('\n');
            }
            self.line(&format!("{}, {}", speaker.name, speaker.time));
        }
        self.line(words);
    }

    /// Something that happened in the chat.
    pub fn event(&mut self, words: &str) {
        self.began = true;
        // Who goes on after it is said again.
        self.speaker = None;
        self.line(words);
    }

    fn line(&mut self, words: &str) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(words);
    }

    pub fn into_text(self) -> String {
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each with who says it, `+` where that has no name above it, and the words.
    fn copied(messages: &[(&str, &str)]) -> String {
        let mut transcript = Transcript::default();
        for (who, words) in messages {
            let name = who.trim_start_matches('+');
            if name.is_empty() {
                transcript.event(words);
                continue;
            }
            let author = ContactId::from(name);
            let speaker = Speaker {
                author: &author,
                name,
                time: "Today at 9:41",
                opens: !who.starts_with('+'),
            };
            transcript.message(speaker, words);
        }
        transcript.into_text()
    }

    #[test]
    fn it_says_who_wrote_what_from_the_second_message_on() {
        let messages = [("Mia", "llo"), ("+Mia", "there"), ("Sam", "hi")];
        assert_eq!(copied(&messages), "llo\nthere\n\nSam, Today at 9:41\nhi");
    }

    #[test]
    fn a_name_above_a_message_without_words_is_for_the_next_one() {
        let messages = [("Mia", "look"), ("Sam", ""), ("+Sam", "nice")];
        assert_eq!(copied(&messages), "look\n\nSam, Today at 9:41\nnice");
    }

    #[test]
    fn a_selection_from_the_end_of_a_message_begins_with_the_next_name() {
        let messages = [("Mia", ""), ("Sam", "hi")];
        assert_eq!(copied(&messages), "Sam, Today at 9:41\nhi");
        assert_eq!(copied(&[("Mia", ""), ("+Mia", "hi")]), "hi");
    }

    #[test]
    fn what_happened_in_the_chat_is_a_line_of_its_own() {
        let messages = [("Mia", "bye"), ("", "Mia left the group."), ("+Mia", "x")];
        assert_eq!(
            copied(&messages),
            "bye\nMia left the group.\n\nMia, Today at 9:41\nx"
        );
    }
}
