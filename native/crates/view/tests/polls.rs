//! A poll while it is written. The rules are the ones of the TypeScript's tests.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use snowdrop_domain::ConversationId;
use snowdrop_domain::poll::PollProblem;
use snowdrop_view::compose::{PollDraft, PollDrafts};

/// Types `texts` into the answers from the top.
fn of(question: &str, texts: &[&str]) -> PollDraft {
    let mut draft = PollDraft::default();
    draft.ask(question);
    for (at, text) in texts.iter().enumerate() {
        edit(&mut draft, at, text);
    }
    draft
}

fn edit(draft: &mut PollDraft, at: usize, text: &str) -> Option<usize> {
    let id = draft.options()[at].id;
    let next = draft.edit(id, text)?;
    draft.options().iter().position(|o| o.id == next)
}

fn texts(draft: &PollDraft) -> Vec<&str> {
    draft.options().iter().map(|o| &*o.text).collect()
}

#[test]
fn it_begins_with_two_blank_answers_and_grows_up_to_ten() {
    let draft = PollDraft::default();
    assert_eq!(texts(&draft), ["", ""]);
    assert!(draft.allow_multiple && !draft.is_started());
    assert!(!of("  ", &[" "]).is_started());
    assert!(of(" ? ", &[]).is_started() && of("", &["", "x"]).is_started());
    assert_eq!(texts(&of("", &["a"])), ["a", ""]);
    assert_eq!(texts(&of("", &["", "b"])), ["", "b", ""]);
    let ten = of("", &["o"; 10]);
    assert_eq!(texts(&ten), ["o"; 10]);
}

#[test]
fn an_emptied_answer_goes_and_a_blank_one_stays_at_the_end() {
    let mut draft = of("", &["a", "b", "c"]);
    assert_eq!(edit(&mut draft, 1, ""), Some(1));
    assert_eq!(texts(&draft), ["a", "c", ""]);
    let mut two = of("", &["a"]);
    assert_eq!(edit(&mut two, 0, ""), None);
    assert_eq!(texts(&two), ["", ""]);
    let mut ten = of("", &["o"; 10]);
    assert_eq!(edit(&mut ten, 2, ""), Some(2));
    assert_eq!(
        texts(&ten),
        ["o", "o", "o", "o", "o", "o", "o", "o", "o", ""]
    );
    // The last one is emptied again, with a blank one before it.
    let mut spare = of("", &["", "b", "x"]);
    assert_eq!(texts(&spare), ["", "b", "x", ""]);
    edit(&mut spare, 1, "");
    assert_eq!(texts(&spare), ["", "x", ""]);
    let mut last = of("", &["", "x"]);
    let id = last.options()[1].id;
    last.edit(id, "");
    assert_eq!(texts(&last), ["", ""]);
}

#[test]
fn an_answer_is_taken_out_but_never_below_two() {
    let mut draft = of("", &["a", "b", "c"]);
    let options = draft.options().to_vec();
    assert!(draft.is_removable(&options[0]) && !draft.is_removable(&options[3]));
    let next = draft.remove(options[0].id);
    assert_eq!(texts(&draft), ["b", "c", ""]);
    assert_eq!(next, Some(options[1].id));
    let mut two = PollDraft::default();
    let id = two.options()[0].id;
    assert_eq!(two.remove(id), None);
    assert_eq!(texts(&two), ["", ""]);
}

#[test]
fn what_is_too_long_is_cut_between_characters() {
    let family = "👨‍👩‍👧";
    let draft = of(&family.repeat(101), &[&format!("{}😀", "a".repeat(99))]);
    assert_eq!(draft.question(), family.repeat(100));
    assert_eq!(draft.options()[0].text, "a".repeat(99));
    let left = |draft: &PollDraft| PollDraft::option_left(&draft.options()[0]);
    assert_eq!(left(&draft).as_deref(), Some("1 characters left"));
    assert_eq!(draft.question_left().as_deref(), Some("0 characters left"));
    assert_eq!(left(&of("", &[&"a".repeat(69)])), None);
    assert!(left(&of("", &[&"a".repeat(70)])).is_some());
}

#[test]
fn it_is_sent_tidied_or_says_what_is_missing() {
    let poll = of(" Q? ", &["  a ", " b"]).check().unwrap();
    assert_eq!((&*poll.question, poll.allow_multiple), ("Q?", true));
    assert_eq!(poll.options, ["a", "b"]);
    let problem = |draft: PollDraft| draft.check().unwrap_err();
    assert_eq!(problem(of("", &["a", "b"])), PollProblem::QuestionMissing);
    let few = of("Q", &["a"]);
    assert_eq!(few.first_blank(), Some(few.options()[1].id));
    assert_eq!(problem(few), PollProblem::OptionsMissing);
}

#[test]
fn a_half_written_one_waits_in_its_chat() {
    let drafts = PollDrafts::default();
    let chat = ConversationId::group("g1");
    let draft = of("Where?", &["Here"]);
    drafts.keep(&chat, &draft);
    assert_eq!(drafts.of(&chat), draft);
    assert!(!drafts.of(&ConversationId::group("g2")).is_started());
    drafts.keep(&chat, &PollDraft::default());
    assert!(!drafts.of(&chat).is_started());
}
