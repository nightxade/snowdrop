//! Chats that cannot be written in.

use snowdrop_core::backend::OutgoingPoll;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::services::send::{OutgoingDraft, PollOutcome};
use snowdrop_domain::conversation::{GroupPermission, GroupPermissions};
use snowdrop_domain::message::{MessageStatus, StickerContent};

use crate::fixture::*;

fn sticker() -> StickerContent {
    StickerContent {
        pack_id: "p".into(),
        sticker_id: 1,
        emoji: None,
        url: None,
        backup_attachment: None,
    }
}

fn poll() -> OutgoingPoll {
    OutgoingPoll {
        question: "q?".into(),
        options: vec!["a".into(), "b".into()],
        allow_multiple: false,
    }
}

fn admins_only(f: &Fixture) {
    f.change_chat(|c| {
        c.admin_ids = vec!["ana".into()];
        c.permissions = Some(GroupPermissions {
            add_member: GroupPermission::EveryMember,
            edit_details: GroupPermission::EveryMember,
            send_messages: GroupPermission::OnlyAdmins,
        });
    });
}

#[test]
fn nothing_is_sent_or_stored_for_a_blocked_left_or_announcement_chat() {
    let refusing: [fn(&Fixture); 3] = [
        |f| f.block(true),
        |f| f.change_chat(|c| c.left = true),
        admins_only,
    ];
    for refuse in refusing {
        let mut f = Fixture::new();
        refuse(&f);
        let errors = [
            f.try_text("hello").unwrap_err(),
            f.wait(f.send.send_sticker(chat(), sticker(), None))
                .unwrap_err(),
            f.wait(f.send.send_poll(chat(), poll())).unwrap_err(),
        ];
        assert!(
            errors
                .iter()
                .all(|e| e.kind == ErrorKind::User && !e.detail.is_empty())
        );
        assert!(f.asked("send").is_empty() && f.list().is_empty() && f.outbox().is_empty());
    }
}

#[test]
fn a_failed_message_waits_until_the_chat_is_unblocked() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.text("flaky");
    f.asked("");
    f.block(true);
    assert_eq!(
        f.wait(f.send.retry("n1")).unwrap_err().kind,
        ErrorKind::User
    );
    assert_eq!(f.last().status, MessageStatus::Failed);
    assert!(f.asked("send").is_empty());
    f.block(false);
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.last().status, MessageStatus::Sent);
}

#[test]
fn nothing_is_changed_in_a_blocked_chat() {
    let mut f = Fixture::new();
    f.deliver(message_from("ana", NOW - 1, "theirs"));
    let theirs = f.last();
    let mine = f.sent_text("mine");
    f.backend.send.always(Ok(sent(SENT + 1)));
    let nonce = f.wait(f.send.send_poll(chat(), poll())).unwrap().unwrap();
    let poll = f.row(&nonce).unwrap();
    let before = f.list();
    f.asked("");
    f.block(true);
    assert!(!f.edit(&mine.id, "changed"));
    assert!(!f.wait(f.send.react(&mine, "👍", false)).unwrap());
    assert!(!f.wait(f.send.toggle_reaction(&mine, "👍")).unwrap());
    assert!(!f.wait(f.send.pin(&mine, true)).unwrap());
    assert!(!f.wait(f.send.delete_for_everyone(&mine)).unwrap());
    assert!(!f.wait(f.send.admin_delete(&theirs)).unwrap());
    assert_eq!(
        f.wait(f.send.vote_poll(&poll, &[0])).unwrap(),
        PollOutcome::Failed
    );
    assert_eq!(f.wait(f.send.end_poll(&poll)).unwrap(), PollOutcome::Failed);
    assert_eq!(f.asked(""), [""; 0]);
    assert_eq!(f.list(), before);
    f.block(false);
    assert!(f.wait(f.send.react(&mine, "👍", false)).unwrap());
}

#[test]
fn the_timer_is_changed_where_the_chat_can_be_even_by_someone_who_cannot_write() {
    let mut f = Fixture::new();
    f.block(true);
    assert!(!f.wait(f.send.set_expire_timer(&chat(), 60)));
    f.change_chat(|c| {
        c.blocked = false;
        c.left = true;
    });
    assert!(!f.wait(f.send.set_expire_timer(&chat(), 60)));
    assert!(f.asked("timer").is_empty());
    f.change_chat(|c| c.left = false);
    admins_only(&f);
    assert!(f.wait(f.send.set_expire_timer(&chat(), 60)));
    assert_eq!(f.asked("timer"), ["timer group:walks 60"]);
    f.backend.set_expire_timer.once(Err(no()));
    assert!(!f.wait(f.send.set_expire_timer(&chat(), 60)));
}

#[test]
fn a_change_that_waited_on_the_send_is_dropped_if_the_chat_was_blocked_since() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "on its way")));
    let pending = f.last();
    assert!(f.wait(f.send.react(&pending, "👍", false)).unwrap());
    assert!(f.edit(&pending.id, "changed"));
    f.block(true);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert!(f.asked("react").is_empty() && f.asked("edit").is_empty());
    let row = f.last();
    assert!(row.reactions.is_empty());
    assert_eq!(row.body, "on its way");
}
