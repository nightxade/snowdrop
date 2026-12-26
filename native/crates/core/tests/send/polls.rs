use snowdrop_core::backend::{Event, Feature, MessageRef, OutgoingPoll};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::services::send::PollOutcome::{self, Done, Failed, Ignored};
use snowdrop_domain::Message;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{MessageKind, MessageStatus, PollContent, PollVote};

use crate::fixture::*;

fn draft() -> OutgoingPoll {
    OutgoingPoll {
        question: "  Where to?  ".into(),
        options: vec!["Crag".into(), " ".into(), "Gym".into()],
        allow_multiple: false,
    }
}

fn vote_of(who: &str, options: &[usize], count: u32) -> PollVote {
    PollVote {
        voter_id: who.into(),
        option_indexes: options.to_vec(),
        vote_count: count,
        at: NOW,
    }
}

/// A poll in the chat, with three answers.
fn poll_by(
    f: &mut Fixture,
    who: &str,
    sent_at: Millis,
    change: impl Fn(&mut PollContent),
) -> Message {
    let mut poll = PollContent {
        question: "Where to eat?".into(),
        options: vec!["a".into(), "b".into(), "c".into()],
        allow_multiple: true,
        ended: false,
        ended_at: None,
        votes: Vec::new(),
    };
    change(&mut poll);
    let message = Message {
        poll: Some(poll),
        ..message_from(who, sent_at, "")
    };
    f.deliver(message.clone());
    f.shown(&message.id).unwrap()
}

fn vote(f: &mut Fixture, poll: &Message, options: &[usize]) -> PollOutcome {
    f.wait(f.send.vote_poll(poll, options)).unwrap()
}

fn votes(f: &Fixture, poll: &Message) -> Vec<(String, Vec<usize>, u32)> {
    let poll = f.shown(&poll.id).unwrap().poll.unwrap();
    let votes = poll.votes.into_iter();
    votes
        .map(|v| (v.voter_id.to_string(), v.option_indexes, v.vote_count))
        .collect()
}

#[test]
fn a_poll_is_sent_tidied_and_again_after_a_failure_and_a_restart() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.wait(f.send.send_poll(chat(), draft())).unwrap();
    let failed = f.last();
    assert_eq!(
        (failed.status, failed.body.as_str()),
        (MessageStatus::Failed, "")
    );
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    f.wait(f.send.retry("n1")).unwrap();
    let sent = f.history().remove(0);
    assert_eq!(sent.status, MessageStatus::Sent);
    let poll = sent.poll.unwrap();
    assert_eq!(
        (poll.question.as_str(), poll.options),
        ("Where to?", vec!["Crag".into(), "Gym".into()])
    );
    assert!(!poll.allow_multiple && poll.votes.is_empty() && !poll.ended);
}

#[test]
fn a_poll_needs_two_answers_and_a_backend_that_has_them() {
    let mut f = Fixture::new();
    let lonely = OutgoingPoll {
        options: vec!["only one".into()],
        ..draft()
    };
    let error = f.wait(f.send.send_poll(chat(), lonely)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::User);
    let theirs = poll_by(&mut f, "ana", NOW, |_| ());
    let mine = poll_by(&mut f, "me", NOW + 1, |_| ());
    f.backend
        .features
        .set([Feature::Pins].into_iter().collect());
    assert_eq!(f.wait(f.send.send_poll(chat(), draft())).unwrap(), None);
    assert_eq!(vote(&mut f, &theirs, &[0]), Ignored);
    assert_eq!(f.wait(f.send.end_poll(&mine)).unwrap(), Ignored);
    assert!(f.asked("end").is_empty());
}

#[test]
fn a_vote_that_beats_the_answer_to_the_poll_counts() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send_poll(chat(), draft()));
    f.emit(&Event::PollVote {
        chat: chat(),
        target: MessageRef {
            author: "me".into(),
            sent_at: SENT,
        },
        vote: vote_of("bo", &[1], 1),
        server_at: None,
    });
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let poll = f.last();
    assert_eq!(votes(&f, &poll), [("bo".into(), vec![1], 1)]);
}

#[test]
fn a_vote_shows_at_once_and_counts_up() {
    let mut f = Fixture::new();
    let poll = poll_by(&mut f, "ana", NOW, |_| ());
    let id = poll.id.to_string();
    for (options, count) in [(&[0, 2][..], 1), (&[1], 2), (&[], 3)] {
        assert_eq!(vote(&mut f, &poll, options), Done);
        assert_eq!(f.asked("vote"), [format!("vote {id} {options:?} #{count}")]);
        assert_eq!(votes(&f, &poll), [("me".into(), options.to_vec(), count)]);
        let stored = f.stored(&poll.id).unwrap().poll.unwrap();
        assert_eq!(stored.votes[0].vote_count, count);
    }
}

#[test]
fn a_vote_that_cannot_be_sent_is_taken_back() {
    let mut f = Fixture::new();
    let voted = poll_by(&mut f, "ana", NOW, |p| {
        p.votes = vec![vote_of("me", &[1], 4)];
    });
    let fresh = poll_by(&mut f, "ana", NOW + 1, |_| ());
    f.backend.vote_poll.always(Err(no()));
    assert_eq!(vote(&mut f, &voted, &[0]), Failed);
    assert_eq!(votes(&f, &voted), [("me".into(), vec![1], 4)]);
    assert_eq!(
        f.stored(&voted.id).unwrap().poll.unwrap().votes[0].vote_count,
        4
    );
    assert_eq!(vote(&mut f, &fresh, &[0]), Failed);
    assert!(votes(&f, &fresh).is_empty());
}

#[test]
fn a_vote_the_poll_would_not_take_is_not_sent() {
    let mut f = Fixture::new();
    let open = poll_by(&mut f, "ana", NOW, |_| ());
    let single = poll_by(&mut f, "ana", NOW + 1, |p| p.allow_multiple = false);
    let ended = poll_by(&mut f, "ana", NOW + 2, |p| p.ended = true);
    let pending = Message {
        id: snowdrop_domain::MessageId::pending("x"),
        ..open.clone()
    };
    for (poll, options) in [
        (&open, &[5][..]),
        (&open, &[0, 0]),
        (&open, &[]),
        (&single, &[0, 1]),
        (&ended, &[0]),
        (&pending, &[0]),
    ] {
        assert_eq!(vote(&mut f, poll, options), Ignored);
    }
    assert!(f.asked("vote").is_empty());
}

#[test]
fn only_the_newest_answer_waits_for_the_one_on_its_way() {
    let mut f = Fixture::new();
    let poll = poll_by(&mut f, "ana", NOW, |_| ());
    let slow = f.backend.vote_poll.held();
    let first = f.begin(f.send.vote_poll(&poll, &[0]));
    assert_eq!(vote(&mut f, &poll, &[1]), Ignored);
    assert_eq!(vote(&mut f, &poll, &[2]), Ignored);
    assert_eq!(votes(&f, &poll), [("me".into(), vec![2], 3)]);
    assert_eq!(f.asked("vote").len(), 1);
    slow.send(Ok(())).unwrap();
    f.settle();
    assert_eq!(first.take().unwrap().unwrap(), Done);
    let told = f.asked("vote");
    assert!(told.len() == 1 && told[0].ends_with("[2] #3"), "{told:?}");
}

#[test]
fn an_answer_changed_back_meanwhile_is_not_sent() {
    let mut f = Fixture::new();
    let poll = poll_by(&mut f, "ana", NOW, |_| ());
    let slow = f.backend.vote_poll.held();
    f.begin(f.send.vote_poll(&poll, &[0]));
    vote(&mut f, &poll, &[1]);
    vote(&mut f, &poll, &[0]);
    slow.send(Ok(())).unwrap();
    f.settle();
    assert_eq!(f.asked("vote").len(), 1);
    // The order the answers are named in is no change.
    vote(&mut f, &poll, &[0, 2]);
    assert_eq!(f.asked("vote").len(), 1);
    assert_eq!(vote(&mut f, &poll, &[2, 0]), Ignored);
    assert!(f.asked("vote").is_empty());
}

#[test]
fn a_failure_with_another_answer_waiting_goes_back_to_what_was_accepted() {
    let mut f = Fixture::new();
    let poll = poll_by(&mut f, "ana", NOW, |_| ());
    assert_eq!(vote(&mut f, &poll, &[0]), Done);
    let slow = f.backend.vote_poll.held();
    let second = f.begin(f.send.vote_poll(&poll, &[1]));
    vote(&mut f, &poll, &[2]);
    slow.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(second.take().unwrap().unwrap(), Failed);
    assert_eq!(votes(&f, &poll), [("me".into(), vec![0], 1)]);
    // One from the phone that is newer than all of ours stays.
    let slow = f.backend.vote_poll.held();
    f.begin(f.send.vote_poll(&poll, &[1]));
    f.emit(&Event::PollVote {
        chat: chat(),
        target: MessageRef::to(&poll),
        vote: vote_of("me", &[2], 9),
        server_at: None,
    });
    slow.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(votes(&f, &poll), [("me".into(), vec![2], 9)]);
}

#[test]
fn ending_a_poll_shows_at_once_and_says_so_in_the_chat() {
    let mut f = Fixture::new();
    let mine = poll_by(&mut f, "me", NOW + 40, |_| ());
    let slow = f.backend.end_poll.held();
    let ending = f.begin(f.send.end_poll(&mine));
    assert!(f.shown(&mine.id).unwrap().poll.unwrap().ended);
    assert_eq!(f.list().len(), 1);
    slow.send(Ok(())).unwrap();
    f.settle();
    assert_eq!(ending.take().unwrap().unwrap(), Done);
    assert!(f.stored(&mine.id).unwrap().poll.unwrap().ended);
    let line = f
        .list()
        .into_iter()
        .find(|m| m.kind == MessageKind::System)
        .unwrap();
    assert_eq!(
        line.system_text.as_deref(),
        Some("You ended the poll: Where to eat?")
    );
    assert_eq!(f.wait(f.send.end_poll(&mine)).unwrap(), Ignored);
}

#[test]
fn an_end_that_cannot_be_sent_opens_the_poll_again() {
    let mut f = Fixture::new();
    let mine = poll_by(&mut f, "me", NOW + 40, |_| ());
    f.backend.end_poll.once(Err(no()));
    assert_eq!(f.wait(f.send.end_poll(&mine)).unwrap(), Failed);
    assert!(!f.shown(&mine.id).unwrap().poll.unwrap().ended);
    assert_eq!(f.list().len(), 1);
}

#[test]
fn only_the_author_ends_a_poll() {
    let mut f = Fixture::new();
    let theirs = poll_by(&mut f, "ana", NOW, |_| ());
    assert_eq!(f.wait(f.send.end_poll(&theirs)).unwrap(), Ignored);
    assert!(f.asked("end poll").is_empty());
}
