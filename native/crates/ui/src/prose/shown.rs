//! The text of a message as a label takes it: what of it has something drawn behind it, and what
//! stands in it for something that is not text.

use std::collections::BTreeSet;
use std::ops::Range;

use snowdrop_domain::ContactId;
use snowdrop_domain::text::{graphemes, is_space};
use snowdrop_view::body::{Code, Kind, Look, Piece};

/// In the text for something that is not in it. A line can break on both sides of it.
const STAND_IN: char = '\u{fffc}';
/// The room at the ends of what has a background. No line breaks between it and the text.
const PAD: char = '\u{a0}';
/// A hidden word longer than this can be broken, as it could be if it was shown.
const LONGEST: usize = 16;

#[derive(Default)]
pub struct Shown {
    pub text: String,
    /// The looks of the text, without those of what is hidden.
    pub looks: Vec<(Range<usize>, Look)>,
    /// What has something behind it, the outer one before what is in it.
    pub runs: Vec<(Range<usize>, Run)>,
    /// In the order of the text.
    pub standing: Vec<StandIn>,
    /// The emoji that are pictures, and whether each can be seen. Their widgets are the first ones.
    pub pictures: Vec<(String, bool)>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Run {
    Link(String),
    Mention(ContactId),
    Code,
    /// Which one, and whether it was uncovered.
    Spoiler(usize, bool),
}

pub struct StandIn {
    /// The one character it is.
    pub at: Range<usize>,
    pub width: Width,
    /// What a copy of the text has there.
    copied: String,
}

/// How wide a stand-in is.
pub enum Width {
    /// As the padding of the run that starts or ends there.
    Pad(usize),
    /// As a hidden word would be. It is only here to be measured.
    Word(String, Look),
    /// As one of the widgets: those of the pictures, and then what follows the text.
    Widget(usize),
}

impl Shown {
    /// `open` are the spoilers that were uncovered, `after` is how many widgets follow the text.
    pub fn new(pieces: &[Piece], open: &BTreeSet<usize>, after: usize) -> Self {
        let mut writer = Writer::default();
        for piece in pieces {
            writer.piece(piece, open);
        }
        writer.end_code();
        writer.end_spoiler();
        for widget in 0..after {
            let widget = writer.shown.pictures.len() + widget;
            writer.stand_in(STAND_IN, Width::Widget(widget));
        }
        writer.shown
    }

    /// What a copy of a part of the text has in it: nothing hidden, and the name of an emoji that
    /// is a picture.
    pub fn copied(&self, part: Range<usize>) -> String {
        let mut copied = String::with_capacity(part.len());
        let mut from = part.start;
        for StandIn {
            at, copied: word, ..
        } in &self.standing
        {
            if at.start >= from && at.end <= part.end {
                copied.push_str(&self.text[from..at.start]);
                copied.push_str(word);
                from = at.end;
            }
        }
        copied.push_str(&self.text[from..part.end]);
        copied
    }
}

#[derive(Default)]
struct Writer {
    shown: Shown,
    /// Where the parts still being written are among the runs.
    code: Option<usize>,
    spoiler: Option<(usize, usize)>,
}

impl Writer {
    fn piece(&mut self, piece: &Piece, open: &BTreeSet<usize>) {
        let Look { code, spoiler, .. } = piece.look;
        if self.spoiler.map(|(which, _)| which) != spoiler {
            self.end_code();
            self.end_spoiler();
            self.spoiler = spoiler.map(|which| {
                let run = Run::Spoiler(which, open.contains(&which));
                (which, self.begin(run))
            });
        }
        if spoiler.is_some_and(|which| !open.contains(&which)) {
            match &piece.kind {
                Kind::Emoji(name) => self.picture(name, String::new(), false),
                _ => self.hidden(&piece.text, piece.look),
            }
            return;
        }
        if (code == Code::Inline) != self.code.is_some() {
            self.end_code();
            if code == Code::Inline {
                let run = self.begin(Run::Code);
                self.stand_in(PAD, Width::Pad(run));
                self.code = Some(run);
            }
        }
        match &piece.kind {
            Kind::Text => self.text(&piece.text, piece.look),
            Kind::Emoji(name) => self.picture(name, piece.text.clone(), true),
            Kind::Link(href) => {
                let run = self.begin(Run::Link(href.clone()));
                self.text(&piece.text, piece.look);
                self.end(run);
            }
            Kind::Mention(who) => {
                let run = self.begin(Run::Mention(who.clone()));
                self.stand_in(PAD, Width::Pad(run));
                self.text(&piece.text, piece.look);
                self.stand_in(PAD, Width::Pad(run));
                self.end(run);
            }
        }
    }

    fn begin(&mut self, run: Run) -> usize {
        let at = self.shown.text.len();
        self.shown.runs.push((at..at, run));
        self.shown.runs.len() - 1
    }

    fn end(&mut self, run: usize) {
        self.shown.runs[run].0.end = self.shown.text.len();
    }

    fn end_code(&mut self) {
        if let Some(run) = self.code.take() {
            self.stand_in(PAD, Width::Pad(run));
            self.end(run);
        }
    }

    fn end_spoiler(&mut self) {
        if let Some((_, run)) = self.spoiler.take() {
            self.end(run);
        }
    }

    fn text(&mut self, text: &str, look: Look) {
        let from = self.shown.text.len();
        // It would end the text for GTK, which is written in C.
        self.shown.text.extend(text.chars().filter(|c| *c != '\0'));
        let look = Look {
            spoiler: None,
            ..look
        };
        if look != Look::default() {
            self.shown.looks.push((from..self.shown.text.len(), look));
        }
    }

    /// Blanks as wide as the words, so that nothing moves when they are uncovered. The words
    /// themselves are not in the text, and so in no copy of it either.
    fn hidden(&mut self, text: &str, look: Look) {
        let mut word = String::new();
        let mut length = 0;
        for grapheme in graphemes(text) {
            let is_blank = grapheme.chars().all(is_space);
            if is_blank || length == LONGEST {
                self.hidden_word(&mut word, look);
                length = 0;
            }
            if is_blank {
                self.shown.text.push_str(grapheme);
            } else {
                word.push_str(grapheme);
                length += 1;
            }
        }
        self.hidden_word(&mut word, look);
    }

    fn hidden_word(&mut self, word: &mut String, look: Look) {
        if !word.is_empty() {
            self.stand_in(STAND_IN, Width::Word(std::mem::take(word), look));
        }
    }

    fn picture(&mut self, name: &str, copied: String, is_seen: bool) {
        let widget = self.shown.pictures.len();
        self.shown.pictures.push((name.to_owned(), is_seen));
        self.stand_in(STAND_IN, Width::Widget(widget));
        if let Some(it) = self.shown.standing.last_mut() {
            it.copied = copied;
        }
    }

    fn stand_in(&mut self, char: char, width: Width) {
        let from = self.shown.text.len();
        self.shown.text.push(char);
        let at = from..self.shown.text.len();
        self.shown.standing.push(StandIn {
            at,
            width,
            copied: String::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use snowdrop_domain::message::RangeKind;
    use snowdrop_domain::{BodyRange, TextStyle};
    use snowdrop_view::body::{Body, Drawing};

    use super::*;

    fn styled(body: &str, styles: &[(&str, TextStyle)]) -> Vec<Piece> {
        let ranges: Vec<_> = styles
            .iter()
            .map(|(part, style)| {
                let start = body.find(part).expect("it is in the text");
                BodyRange {
                    start: i64::try_from(start).expect("a short text"),
                    length: i64::try_from(part.len()).expect("a short text"),
                    kind: RangeKind::Style(*style),
                }
            })
            .collect();
        let drawing = Drawing {
            name_of: &|_| "Mia".to_owned(),
            has_emoji: &|name| name == "party",
            links: true,
        };
        Body::new(body, &ranges, &drawing).pieces
    }

    fn all(shown: &Shown) -> String {
        shown.copied(0..shown.text.len())
    }

    fn at(shown: &Shown, run: &Run) -> Vec<String> {
        let runs = shown.runs.iter().filter(|(_, r)| r == run);
        runs.map(|(at, _)| shown.copied(at.clone())).collect()
    }

    #[test]
    fn what_is_hidden_is_in_no_copy_until_it_is_uncovered() {
        let spoiler = [("in the end", TextStyle::Spoiler)];
        let pieces = styled("He dies in the end, sorry", &spoiler);
        let hidden = Shown::new(&pieces, &BTreeSet::new(), 0);
        assert!(!hidden.text.contains("end"), "{}", hidden.text);
        assert_eq!(all(&hidden), "He dies   , sorry");
        assert_eq!(hidden.standing.len(), 3);
        let open = Shown::new(&pieces, &BTreeSet::from([0]), 0);
        assert_eq!(all(&open), "He dies in the end, sorry");
        assert_eq!(at(&open, &Run::Spoiler(0, true)), ["in the end"]);
    }

    #[test]
    fn nothing_leads_out_of_what_is_hidden() {
        let body = "see https://example.com/a now";
        let spoiler = [("https://example.com/a", TextStyle::Spoiler)];
        let pieces = styled(body, &spoiler);
        let hidden = Shown::new(&pieces, &BTreeSet::new(), 0);
        assert_eq!(hidden.runs.len(), 1);
        // A long word can be broken, hidden or not.
        assert_eq!(hidden.standing.len(), 2);
        let open = Shown::new(&pieces, &BTreeSet::from([0]), 0);
        let link = Run::Link("https://example.com/a".to_owned());
        assert_eq!(at(&open, &link), ["https://example.com/a"]);
    }

    #[test]
    fn code_is_one_run_whatever_is_in_it() {
        let styles = [
            ("cargo test --all", TextStyle::Monospace),
            ("test", TextStyle::Bold),
        ];
        let shown = Shown::new(
            &styled("run cargo test --all!", &styles),
            &BTreeSet::new(),
            0,
        );
        assert_eq!(at(&shown, &Run::Code), ["cargo test --all"]);
        assert_eq!(all(&shown), "run cargo test --all!");
        // The room at both ends.
        assert_eq!(shown.standing.len(), 2);
    }

    #[test]
    fn what_follows_the_text_is_not_copied() {
        let shown = Shown::new(&styled("hi there", &[]), &BTreeSet::new(), 2);
        assert_eq!(all(&shown), "hi there");
        assert_eq!(shown.copied(3..5), "th");
        assert!(matches!(shown.standing[1].width, Width::Widget(1)));
    }

    #[test]
    fn a_picture_is_copied_as_its_name_unless_it_is_hidden() {
        let pieces = styled("a :party: b :party:", &[("b :party:", TextStyle::Spoiler)]);
        let shown = Shown::new(&pieces, &BTreeSet::new(), 1);
        let party = |is_seen| ("party".to_owned(), is_seen);
        assert_eq!(shown.pictures, [party(true), party(false)]);
        assert_eq!(all(&shown), "a :party:  ");
        let widgets = shown.standing.iter().filter_map(|it| match it.width {
            Width::Widget(which) => Some(which),
            _ => None,
        });
        assert_eq!(widgets.collect::<Vec<_>>(), [0, 1, 2]);
        let open = Shown::new(&pieces, &BTreeSet::from([0]), 0);
        assert_eq!(all(&open), "a :party: b :party:");
    }

    #[test]
    fn a_text_goes_on_after_a_zero() {
        let shown = Shown::new(&styled("before\0after", &[]), &BTreeSet::new(), 0);
        assert_eq!(shown.text, "beforeafter");
    }
}
