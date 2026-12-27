//! What the dialogs about a group say and send.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, GroupChange, Media};
use snowdrop_core::stores::ui::{GroupDialog, MemberAction, Modal};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{
    Conversation, GroupLinkMode, GroupPermission, GroupPermissions,
};
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::dialog::group::{
    Doing, GroupForm, GroupLink, GroupRules, Left, NOT_CHANGEABLE, People, Rule, Usable, why_not,
};
use snowdrop_view::dialog::{Question, answer};

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    order: TitleOrder,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn about(dialog: GroupDialog) -> Modal {
    Modal::Group {
        chat: walks(),
        dialog,
    }
}

fn member(who: &str, action: MemberAction) -> Modal {
    about(GroupDialog::Member {
        member: who.into(),
        action,
    })
}

impl Here {
    /// A group of us, an admin, with Ana and Bo. Cy asked to join, Di is invited and Eli banned;
    /// Fay is nothing to it.
    fn new() -> Self {
        let mut time = TestRuntime::starting_at(common::NOW);
        let spaces = json!({"spaces": {}, "rail": []});
        let (app, backend) = app_of(&time, &spaces, [Feature::Groups]);
        time.settle();
        let people = [
            ("ana", "Ana Lima"),
            ("bo", "Bo Lind"),
            ("cy", "Cy Young"),
            ("di", "Di Park"),
            ("eli", "Eli Stone"),
            ("fay", "Fay Moss"),
        ];
        app.stores.contacts.update(|c| {
            c.upsert_many(people.map(|(id, name)| Contact {
                id: id.into(),
                name: name.to_owned(),
                ..Contact::default()
            }));
        });
        let ids = |ids: &[&str]| ids.iter().map(|&id| id.into()).collect::<Vec<ContactId>>();
        let group = Conversation {
            admin_ids: ids(&["me"]),
            requesting_member_ids: Some(ids(&["cy"])),
            pending_member_ids: Some(ids(&["di"])),
            banned_ids: Some(ids(&["eli"])),
            description: Some("Every Sunday".to_owned()),
            ..Conversation::group(walks(), "Walks", ids(&["me", "bo", "ana"]))
        };
        app.stores.conversations.update(|c| c.upsert(group));
        backend.take_asked();
        Self {
            time,
            app,
            backend,
            order: TitleOrder::new("en").unwrap(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Conversation)) {
        let conversations = &self.app.stores.conversations;
        let mut group = (**conversations.get().get(&walks()).unwrap()).clone();
        change(&mut group);
        conversations.update(|c| c.upsert(group));
    }

    fn names(&self, people: &People, query: &str) -> Vec<String> {
        let list = people.list(&self.app, &self.order, query);
        list.all.into_iter().map(|pick| pick.name).collect()
    }
}

#[test]
fn the_name_is_cut_and_only_what_changed_is_sent() {
    let here = Here::new();
    let mut form = GroupForm::edit(&here.app, &walks()).unwrap();
    assert_eq!(
        (form.title(), form.description()),
        ("Walks", "Every Sunday")
    );
    assert_eq!(form.change(), GroupChange::default());
    assert_eq!(form.face(&here.app).initials, "W");
    form.set_title("  Walks ");
    form.set_description("Every Sunday\n");
    assert_eq!(form.change(), GroupChange::default());
    form.set_title(&"é".repeat(40));
    assert_eq!(form.title(), "é".repeat(32));
    let left = |count, is_little| Some(Left { count, is_little });
    assert_eq!(form.title_left(), left(0, true));
    form.set_title(&"é".repeat(16));
    assert_eq!(form.title_left(), left(16, false));
    form.set_title(&"é".repeat(15));
    assert_eq!(form.title_left(), None);
    let change = form.change();
    assert!(change.title.is_some() && change.description.is_none());
    form.set_title(" ");
    assert!(!form.has_name());
    form.set_description("");
    assert_eq!(form.change().description.as_deref(), Some(""));
    let photo = Media {
        content_type: "image/jpeg".to_owned(),
        bytes: [1, 2].into(),
    };
    form.photo = Some(photo.clone());
    assert_eq!(form.change().avatar, Some(photo));
}

#[test]
fn a_new_group_has_the_initials_of_its_name() {
    let here = Here::new();
    let mut form = GroupForm::default();
    assert_eq!(form.face(&here.app).initials, "?");
    form.set_title("Sunday Walks");
    assert_eq!(form.face(&here.app).initials, "SW");
}

#[test]
fn people_are_picked_from_all_contacts() {
    let here = Here::new();
    let mut people = People::contacts();
    assert_eq!(here.names(&people, "").len(), 6);
    assert_eq!(here.names(&people, "lim"), ["Ana Lima"]);
    let list = people.list(&here.app, &here.order, " zzz ");
    assert_eq!(list.nothing, "Nothing matches “zzz”.");
    people.pick(&"fay".into(), true);
    people.pick(&"ana".into(), true);
    // Those that are picked are told whatever is searched for, in the order of the list.
    let list = people.list(&here.app, &here.order, "zzz");
    let picked: Vec<_> = list.picked.iter().map(|(_, name)| &**name).collect();
    assert_eq!((list.count, picked), (2, vec!["Ana Lima", "Fay Moss"]));
    people.pick(&"fay".into(), false);
    assert_eq!(people.picked(), ["ana".into()]);
}

#[test]
fn who_is_in_the_group_already_cannot_be_added() {
    let here = Here::new();
    let mut people = People::joining(&walks());
    let list = people.list(&here.app, &here.order, "");
    let fixed: Vec<_> = list
        .all
        .iter()
        .map(|pick| (&*pick.name, pick.about.as_deref(), pick.picked))
        .collect();
    assert_eq!(
        fixed,
        [
            ("Ana Lima", Some("In this group"), true),
            ("Bo Lind", Some("In this group"), true),
            ("Cy Young", Some("Asking to join"), true),
            ("Di Park", Some("Invited"), true),
            ("Eli Stone", Some("Banned from this group"), true),
            ("Fay Moss", None, false),
        ]
    );
    people.pick(&"fay".into(), true);
    assert_eq!(people.count(), 1);
    // Someone else added them meanwhile.
    here.change(|group| group.member_ids.push("fay".into()));
    people.catch_up(&here.app);
    assert_eq!(people.count(), 0);
}

#[test]
fn the_only_admin_leaves_the_group_to_another() {
    let mut here = Here::new();
    let question = Question::of(&here.app, &about(GroupDialog::Leave)).unwrap();
    assert_eq!(question.title, "Leave “Walks”?");
    assert!(question.needs_admin && question.careful);
    let mut people = People::successors(&walks());
    assert_eq!(here.names(&people, ""), ["Ana Lima", "Bo Lind"]);
    people.pick(&"bo".into(), true);
    let app = Rc::clone(&here.app);
    let leaving = answer(app, about(GroupDialog::Leave), people.picked());
    here.time.block_on(leaving).unwrap();
    assert_eq!(here.backend.take_asked(), ["leave group:walks bo"]);

    here.change(|group| {
        group.left = false;
        group.member_ids.push("me".into());
        group.admin_ids = vec!["ana".into()];
    });
    let question = Question::of(&here.app, &about(GroupDialog::Leave)).unwrap();
    assert!(!question.needs_admin);
    assert!(question.body.starts_with("You will no longer"));
}

#[test]
fn an_admin_is_asked_before_someone_is_changed() {
    let mut here = Here::new();
    let cases = [
        (
            "ana",
            MemberAction::Remove,
            "Remove Ana Lima from the group?",
        ),
        ("ana", MemberAction::MakeAdmin, "Make Ana Lima an admin?"),
        (
            "cy",
            MemberAction::Approve,
            "Approve request from Cy Young?",
        ),
        ("cy", MemberAction::Deny, "Deny request from Cy Young?"),
        ("di", MemberAction::Revoke, "Revoke the invite for Di Park?"),
    ];
    for (who, action, title) in cases {
        let modal = member(who, action);
        let question = Question::of(&here.app, &modal).unwrap();
        assert_eq!(question.title, title);
        assert!(!question.refused);
        assert_eq!(why_not(&here.app, &modal), None);
        let asked = answer(Rc::clone(&here.app), modal, Vec::new());
        here.time.block_on(asked).unwrap();
        let sent = here.backend.take_asked();
        assert!(sent.len() == 1 && sent[0].contains(who), "{sent:?}");
    }
    here.backend
        .update_group
        .once(Err(Error::new(ErrorKind::RateLimited, "")));
    let modal = member("ana", MemberAction::Remove);
    let asked = answer(Rc::clone(&here.app), modal, Vec::new());
    assert_eq!(
        here.time.block_on(asked),
        Err("Signal is limiting group changes right now. Wait a little, then try again.".into())
    );
}

#[test]
fn what_can_no_longer_be_done_says_why() {
    let here = Here::new();
    let says = |modal: &Modal| why_not(&here.app, modal);
    let demote = member("ana", MemberAction::RemoveAdmin);
    let already = "That person is no longer in this group, or is no longer an admin.";
    assert_eq!(says(&demote), Some(already));
    assert!(Question::of(&here.app, &demote).unwrap().refused);
    let approve = member("cy", MemberAction::Approve);
    here.change(|group| group.requesting_member_ids = None);
    assert_eq!(says(&approve), Some("That request is no longer there."));
    here.change(|group| group.admin_ids.clear());
    for dialog in [
        GroupDialog::Edit,
        GroupDialog::AddMembers,
        GroupDialog::Link,
        GroupDialog::Permissions,
    ] {
        assert_eq!(says(&about(dialog)), Some(NOT_CHANGEABLE));
    }
    assert_eq!(says(&approve), Some(NOT_CHANGEABLE));
    assert_eq!(says(&about(GroupDialog::Leave)), None);
    here.change(|group| group.left = true);
    let left = Some("You are no longer in this group.");
    assert_eq!(says(&about(GroupDialog::Leave)), left);

    let usable = Usable::default();
    // One that never could be used stays, to be read.
    assert!(!usable.has_ended(false));
    assert!(!usable.has_ended(true));
    assert!(usable.has_ended(false));
    assert!(!usable.has_ended(false));
}

#[test]
fn the_link_is_turned_on_set_and_reset() {
    let mut here = Here::new();
    let link = GroupLink::new(&here.app, &walks());
    let shown = link.shown().unwrap();
    assert!(shown.link.is_none() && shown.mode.is_none() && !shown.is_locked);
    link.set(GroupLinkMode::Approval);
    assert!(link.shown().unwrap().is_locked);
    // One at a time.
    link.set(GroupLinkMode::On);
    here.time.settle();
    assert_eq!(here.backend.take_asked().len(), 1);
    assert_eq!(link.shown().unwrap().mode, Some(GroupLinkMode::Approval));
    link.turn(false);
    here.time.settle();
    link.turn(true);
    here.time.settle();
    let sent = here.backend.take_asked();
    assert!(sent[0].contains("Some(Off)") && sent[1].contains("Some(Approval)"));
    let done = Rc::new(Cell::new(false));
    let tell = Rc::clone(&done);
    link.reset(move || tell.set(true));
    here.time.settle();
    assert!(done.get() && here.backend.take_asked()[0].contains("reset_link: true"));
    here.change(|group| group.admin_ids.clear());
    assert!(link.shown().unwrap().is_locked);
}

#[test]
fn a_rule_keeps_its_old_value_until_signal_agrees() {
    let mut here = Here::new();
    let rules = GroupRules::new(&here.app, &walks());
    let shown = rules.shown().unwrap();
    assert!(!shown.can_change);
    assert!(shown.locked.unwrap().starts_with("Signal hasn’t shared"));
    let every = GroupPermission::EveryMember;
    here.change(|group| {
        group.permissions = Some(GroupPermissions {
            add_member: every,
            edit_details: every,
            send_messages: every,
        });
    });
    let answer = here.backend.update_group.held();
    rules.change(Rule::SendMessages, GroupPermission::OnlyAdmins);
    let shown = rules.shown().unwrap();
    assert!(!shown.can_change && shown.locked.is_none());
    assert_eq!(
        (shown.changing, shown.now[2]),
        (Some(Rule::SendMessages), every)
    );
    here.time.settle();
    answer
        .send(Err(Error::new(ErrorKind::Unreachable, "")))
        .unwrap();
    here.time.settle();
    let shown = rules.shown().unwrap();
    assert!(shown.can_change && shown.changing.is_none());
    let why = "Couldn't reach Signal. Check your connection and try again.";
    assert_eq!(rules.doing.failure().as_deref(), Some(why));
    here.change(|group| group.admin_ids.clear());
    let shown = rules.shown().unwrap();
    assert_eq!(shown.locked, Some("Only admins can change these."));
}

#[test]
fn one_thing_is_done_at_a_time() {
    let mut here = Here::new();
    let (doing, count) = (Doing::default(), Rc::new(Cell::new(0)));
    for _ in 0..2 {
        let count = Rc::clone(&count);
        doing.run(
            &here.app,
            || async { Ok(()) },
            move |()| count.set(count.get() + 1),
        );
    }
    assert!(doing.is_busy());
    here.time.settle();
    assert!(!doing.is_busy());
    assert_eq!(count.get(), 1);
}
