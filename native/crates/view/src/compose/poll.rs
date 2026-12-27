//! A poll while it is written: its answers grow and shrink as the user types.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use snowdrop_core::backend::OutgoingPoll;
use snowdrop_domain::ConversationId;
use snowdrop_domain::poll::{
    POLL_MAX_OPTIONS, POLL_MIN_OPTIONS, POLL_OPTION_MAX, POLL_QUESTION_MAX, PollProblem,
    poll_problem,
};
use snowdrop_domain::text::{graphemes, trim, utf16_len};

/// From here on it is said how many characters are left.
const COUNT_FROM: usize = 30;

/// Tells an answer from the others, wherever it moves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OptionId(u64);

#[derive(Clone, PartialEq, Eq)]
pub struct PollOption {
    pub id: OptionId,
    pub text: String,
}

/// There is always a blank answer to type into, up to the most there can be.
#[derive(Clone, PartialEq, Eq)]
pub struct PollDraft {
    question: String,
    options: Vec<PollOption>,
    pub allow_multiple: bool,
    made: u64,
}

/// Quiet about what it asks.
impl fmt::Debug for PollDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PollDraft").finish_non_exhaustive()
    }
}

impl fmt::Debug for PollOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PollOption").field(&self.id).finish()
    }
}

impl Default for PollDraft {
    fn default() -> Self {
        let mut draft = Self {
            question: String::new(),
            options: Vec::new(),
            allow_multiple: true,
            made: 0,
        };
        for _ in 0..POLL_MIN_OPTIONS {
            draft.add_blank();
        }
        draft
    }
}

fn is_blank(option: &PollOption) -> bool {
    trim(&option.text).is_empty()
}

fn left(max: usize, used: usize) -> Option<String> {
    let left = max.saturating_sub(used);
    (left <= COUNT_FROM).then(|| format!("{left} characters left"))
}

impl PollDraft {
    pub fn question(&self) -> &str {
        &self.question
    }

    pub fn options(&self) -> &[PollOption] {
        &self.options
    }

    fn position(&self, id: OptionId) -> Option<usize> {
        self.options.iter().position(|option| option.id == id)
    }

    fn add_blank(&mut self) {
        let id = OptionId(self.made);
        self.made += 1;
        let text = String::new();
        self.options.push(PollOption { id, text });
    }

    fn end_with_blank(&mut self) {
        let has_blank = self.options.last().is_some_and(is_blank);
        if !has_blank && self.options.len() < POLL_MAX_OPTIONS {
            self.add_blank();
        }
    }

    /// Cut where it gets too long.
    pub fn ask(&mut self, question: &str) {
        self.question = graphemes(question).take(POLL_QUESTION_MAX).collect();
    }

    /// Changes one answer. One that is emptied goes, unless there would be too few; the answer
    /// is then what is in its place, for the focus.
    pub fn edit(&mut self, id: OptionId, text: &str) -> Option<OptionId> {
        let at = self.position(id)?;
        let mut room = POLL_OPTION_MAX;
        let fits = graphemes(text).take_while(|part| {
            let size = utf16_len(part);
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        });
        self.options[at].text = fits.collect();
        let is_last = at + 1 == self.options.len();
        let emptied = is_blank(&self.options[at]);
        let can_go = self.options.len() > POLL_MIN_OPTIONS;
        match (emptied, is_last) {
            (false, true) => self.end_with_blank(),
            (true, false) if can_go => return self.take_out(at),
            // The blank one before it is enough.
            (true, true) if can_go && is_blank(&self.options[at - 1]) => {
                return self.take_out(at);
            }
            _ => {}
        }
        None
    }

    /// Takes one out, unless there would be too few. The answer is what is in its place.
    pub fn remove(&mut self, id: OptionId) -> Option<OptionId> {
        let at = self.position(id)?;
        (self.options.len() > POLL_MIN_OPTIONS).then(|| self.take_out(at))?
    }

    fn take_out(&mut self, at: usize) -> Option<OptionId> {
        self.options.remove(at);
        self.end_with_blank();
        let now = self.options.get(at).or(self.options.last());
        now.map(|option| option.id)
    }

    /// Only one with something to lose has a button for it.
    pub fn is_removable(&self, option: &PollOption) -> bool {
        self.options.len() > POLL_MIN_OPTIONS && !is_blank(option)
    }

    /// Something is written, so it can be sent.
    pub fn is_started(&self) -> bool {
        !trim(&self.question).is_empty() || !self.options.iter().all(is_blank)
    }

    pub fn question_left(&self) -> Option<String> {
        left(POLL_QUESTION_MAX, graphemes(&self.question).count())
    }

    pub fn option_left(option: &PollOption) -> Option<String> {
        left(POLL_OPTION_MAX, utf16_len(&option.text))
    }

    /// The first blank one.
    pub fn first_blank(&self) -> Option<OptionId> {
        let blank = self.options.iter().find(|option| is_blank(option));
        blank.map(|option| option.id)
    }

    /// As it is sent, or what is to be put right first.
    pub fn check(&self) -> Result<OutgoingPoll, PollProblem> {
        let poll = OutgoingPoll {
            question: self.question.clone(),
            options: self.options.iter().map(|o| o.text.clone()).collect(),
            allow_multiple: self.allow_multiple,
        };
        let poll = poll.tidied();
        poll_problem(&poll.question, &poll.options).map_or(Ok(poll), Err)
    }
}

pub fn poll_problem_text(problem: PollProblem) -> &'static str {
    match problem {
        PollProblem::QuestionMissing => "Poll question is required",
        PollProblem::QuestionTooLong => "Question is too long",
        PollProblem::OptionsMissing => "Poll requires at least 2 options",
        PollProblem::TooManyOptions => "Poll can have at most 10 options",
        PollProblem::OptionTooLong => "Option is too long",
    }
}

/// The polls that are half written, for as long as the app runs. Cheap to clone.
#[derive(Clone, Default)]
pub struct PollDrafts(Rc<RefCell<BTreeMap<ConversationId, PollDraft>>>);

impl fmt::Debug for PollDrafts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PollDrafts").finish_non_exhaustive()
    }
}

impl PollDrafts {
    pub fn of(&self, chat: &ConversationId) -> PollDraft {
        self.0.borrow().get(chat).cloned().unwrap_or_default()
    }

    pub fn keep(&self, chat: &ConversationId, draft: &PollDraft) {
        if draft.is_started() {
            self.0.borrow_mut().insert(chat.clone(), draft.clone());
        } else {
            self.forget(chat);
        }
    }

    pub fn forget(&self, chat: &ConversationId) {
        self.0.borrow_mut().remove(chat);
    }
}
