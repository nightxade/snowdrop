//! Who is in a group, what can be done with them, and the card of a person.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::BTreeMap;
use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_core::backend::{Feature, IdentityTrust};
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::stores::ui::{GroupDialog, MemberAction, Modal, Place};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, GroupMemberLabel};
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::menu::{Choice, Entry, Item};
use snowdrop_view::{
    Member, MemberLine, Members, Pending, Profile, Spot, after_gone, ask_for_trust_in, member_menu,
};

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn person(id: &str, name: &str) -> Contact {
    Contact {
        id: id.into(),
        name: name.to_owned(),
        color: "#123456".to_owned(),
        is_self: id == "me",
        ..Contact::default()
    }
}

fn on(member: &str, action: MemberAction) -> Choice {
    let member = member.into();
    Choice::Act(Action::Open(Modal::Group {
        chat: walks(),
        dialog: GroupDialog::Member { member, action },
    }))
}

impl Here {
    /// A group of four, whose admin is Édith.
    fn new() -> Self {
        let time = TestRuntime::starting_at(1_790_770_800_000);
        let features = [Feature::Groups, Feature::Blocking, Feature::SafetyNumbers];
        let (app, backend) = app_of(&time, &json!({}), features);
        app.stores.contacts.update(|c| {
            c.upsert_many([
                person("me", "Sam Park"),
                person("bo", "bo Lind"),
                person("ed", "Édith Roy"),
                person("fa", "Farid Aziz"),
            ]);
        });
        let ids = ["me", "fa", "ed", "bo"].map(ContactId::from);
        let mut group = Conversation::group(walks(), "Walks", ids.into());
        group.admin_ids = vec!["ed".into()];
        app.stores.conversations.update(|c| c.upsert(group));
        backend.take_asked();
        Self { time, app, backend }
    }

    fn change(&self, change: impl FnOnce(&mut Conversation)) {
        let conversations = &self.app.stores.conversations;
        let mut changed = (**conversations.get().get(&walks()).unwrap()).clone();
        change(&mut changed);
        conversations.update(|c| c.upsert(changed));
    }

    fn know(&self, contact: Contact) {
        self.app
            .stores
            .contacts
            .update(|c| c.upsert_many([contact]));
    }

    fn members(&self) -> Members {
        let order = TitleOrder::new("en-GB").unwrap();
        Members::of(&self.app, &walks(), &order).unwrap()
    }

    fn member(&self, id: &str) -> Member {
        let people = self.members().people;
        let mut rows = people.iter().filter_map(MemberLine::row);
        rows.find(|member| member.id == id.into()).unwrap().clone()
    }

    fn menu(&self, who: &str) -> Vec<Entry> {
        member_menu(&self.app, &walks(), &who.into())
    }

    fn profile(&self, who: &str) -> Profile {
        Profile::of(&self.app, &who.into(), Some(&walks()))
    }
}

fn lines<T>(lines: &[MemberLine<T>], name: impl Fn(&T) -> String) -> Vec<String> {
    let line = |line: &MemberLine<T>| match line {
        MemberLine::Heading(title, count) => format!("{title} {count}"),
        MemberLine::Row(row) => name(row),
    };
    lines.iter().map(line).collect()
}

fn people(members: &Members) -> Vec<String> {
    lines(&members.people, |member| member.name.clone())
}

fn pending(members: &Members) -> Vec<String> {
    lines(&members.pending, |pending| {
        let answers = pending.answers.iter().map(|answer| answer.label.as_str());
        format!(
            "{}: {}",
            pending.name,
            answers.collect::<Vec<_>>().join(", ")
        )
    })
}

fn labels(entries: &[Entry]) -> Vec<&str> {
    let labels = entries.iter().filter_map(|entry| match entry {
        Entry::Item(item) => Some(item.label.as_str()),
        Entry::Separator => Some("-"),
        Entry::Submenu(_) => None,
    });
    labels.collect()
}

fn choice<'a>(entries: &'a [Entry], label: &str) -> &'a Choice {
    let items = entries.iter().filter_map(|entry| match entry {
        Entry::Item(item) => Some(item),
        Entry::Submenu(_) | Entry::Separator => None,
    });
    let mut found = items.filter(|item| item.label == label);
    &found.next().unwrap().choice
}

#[test]
fn admins_come_first_and_everyone_by_name() {
    let here = Here::new();
    let all = [
        "Admins 1",
        "Édith Roy",
        "Members 3",
        "bo Lind",
        "Farid Aziz",
        "Sam Park",
    ];
    assert_eq!(people(&here.members()), all);
    // Without an admin there is no heading for them.
    here.change(|group| group.admin_ids.clear());
    let none = [
        "Members 4",
        "bo Lind",
        "Édith Roy",
        "Farid Aziz",
        "Sam Park",
    ];
    assert_eq!(people(&here.members()), none);
}

#[test]
fn someone_who_is_not_known_still_counts() {
    let here = Here::new();
    here.change(|group| group.member_ids.push("new".into()));
    let last = ["Farid Aziz", "Sam Park", "Unknown contact"];
    let people = people(&here.members());
    assert_eq!(people[2], "Members 4");
    assert_eq!(people[4..], last);
}

#[test]
fn a_direct_chat_has_no_members() {
    let here = Here::new();
    let me = "me".into();
    let chat = Conversation::direct(&me, &"bo".into(), "bo Lind");
    let id = chat.id.clone();
    here.app.stores.conversations.update(|c| c.upsert(chat));
    let order = TitleOrder::new("en-GB").unwrap();
    assert!(Members::of(&here.app, &id, &order).is_none());
}

#[test]
fn a_member_says_who_they_are() {
    let here = Here::new();
    here.know(Contact {
        about: Some("Out walking".to_owned()),
        about_emoji: Some("🥾".to_owned()),
        ..person("bo", "bo Lind")
    });
    let label = GroupMemberLabel {
        emoji: Some("🧭".to_owned()),
        label: Some("Guide".to_owned()),
    };
    here.change(|group| {
        group.member_labels = Some(BTreeMap::from([("bo".into(), label)]));
    });
    let bo = here.member("bo");
    assert_eq!(bo.label.as_deref(), Some("🧭 Guide"));
    assert_eq!(bo.about_emoji.as_deref(), Some("🥾"));
    assert_eq!(bo.says(), "bo Lind, 🧭 Guide, Out walking");
    assert_eq!(here.member("me").says(), "Sam Park (you)");
}

#[test]
fn only_an_admin_sees_requests_and_can_answer() {
    let here = Here::new();
    here.know(person("gus", "Gus\u{202e} Holt"));
    here.change(|group| {
        group.requesting_member_ids = Some(vec!["gus".into()]);
        group.pending_member_ids = Some(vec!["ivy".into()]);
    });
    let members = here.members();
    assert!(members.add.is_none());
    assert_eq!(pending(&members), ["Invited 1", "Unknown contact: "]);
    // There is nothing to press on that one.
    let first = members.spots();
    assert_eq!(first.len(), 4);

    here.change(|group| group.admin_ids.push("me".into()));
    let members = here.members();
    assert_eq!(members.add.as_ref().unwrap().label, "Add members");
    assert_eq!(
        pending(&members),
        [
            "Requests 1",
            "Gus\u{202e} Holt: Approve request from Gus Holt, Deny request from Gus Holt",
            "Invited 1",
            "Unknown contact: Revoke invite for Unknown contact",
        ]
    );
    let rows: Vec<&Pending> = members.pending.iter().filter_map(MemberLine::row).collect();
    let does = |answer: &Item| answer.choice.clone();
    let gus: Vec<Choice> = rows[0].answers.iter().map(does).collect();
    let answers = [MemberAction::Approve, MemberAction::Deny].map(|action| on("gus", action));
    assert_eq!(gus, answers);
    assert_eq!(does(&rows[1].answers[0]), on("ivy", MemberAction::Revoke));
    assert_eq!(members.spots().len(), 6);
}

#[test]
fn the_focus_goes_to_the_next_row_that_is_left() {
    let member = |id: &str| Spot::Member(id.into());
    let pending = |id: &str| Spot::Pending(id.into());
    let before = [member("a"), member("b"), pending("x"), pending("y")];
    // To the next, and over whoever went with it.
    let now = [member("a"), pending("y")];
    assert_eq!(after_gone(&before, &now, &member("b")), Some(pending("y")));
    // Let in while someone else still waits.
    let now = [member("a"), member("b"), member("x"), pending("y")];
    assert_eq!(after_gone(&before, &now, &pending("x")), Some(pending("y")));
    // The last one: to their new row.
    let now = [member("a"), member("b"), pending("x"), member("y")];
    assert_eq!(after_gone(&before, &now, &pending("y")), Some(member("y")));
    // Or back.
    let now = [member("a"), member("b")];
    assert_eq!(after_gone(&before, &now, &pending("y")), Some(member("b")));
    assert_eq!(after_gone(&before, &[], &pending("y")), None);
    assert_eq!(after_gone(&before, &now, &member("z")), None);
}

#[test]
fn a_member_has_a_menu() {
    let here = Here::new();
    here.know(Contact {
        number: Some("+12025550123".to_owned()),
        ..person("bo", "bo Lind")
    });
    let menu = here.menu("bo");
    let all = [
        "Profile",
        "Message",
        "Copy phone number",
        "View safety number",
        "-",
        "Block",
    ];
    assert_eq!(labels(&menu), all);
    assert_eq!(*choice(&menu, "Profile"), Choice::ShowProfile("bo".into()));
    let copy = Choice::Copy {
        text: "+1 202 555 0123".to_owned(),
        what: "phone number",
    };
    assert_eq!(*choice(&menu, "Copy phone number"), copy);
    assert_eq!(labels(&here.menu("me")), ["Profile"]);
}

#[test]
fn an_admin_can_do_more() {
    let here = Here::new();
    here.change(|group| group.admin_ids.push("me".into()));
    let menu = here.menu("bo");
    assert_eq!(labels(&menu)[5..], ["-", "Make admin", "Remove from group"]);
    assert_eq!(
        *choice(&menu, "Make admin"),
        on("bo", MemberAction::MakeAdmin)
    );
    assert_eq!(
        *choice(&menu, "Remove from group"),
        on("bo", MemberAction::Remove)
    );
    let menu = here.menu("ed");
    let demote = on("ed", MemberAction::RemoveAdmin);
    assert_eq!(*choice(&menu, "Remove as admin"), demote);
    // Not to themselves.
    assert_eq!(labels(&here.menu("me")), ["Profile"]);
}

#[test]
fn a_message_begins_the_chat_in_home() {
    let here = Here::new();
    let menu = here.menu("bo");
    let Choice::Act(open) = choice(&menu, "Message") else {
        panic!("it does something else");
    };
    here.app.act(open.clone());
    let ui = here.app.stores.ui.get();
    assert_eq!(ui.selected(), Some(&ConversationId::direct(&"bo".into())));
    assert_eq!(*ui.place(), Place::Home);
}

#[test]
fn a_card_tells_who_someone_is() {
    let here = Here::new();
    let bo = here.profile("bo");
    assert!(bo.about.is_none() && bo.phone.is_none() && bo.roles.is_empty());
    assert_eq!(bo.message.unwrap().label, "Message");
    assert_eq!(bo.safety.unwrap().label, "View safety number");
    assert_eq!(bo.block.unwrap().label, "Block");
    here.know(Contact {
        profile_name: Some("Edie".to_owned()),
        number: Some("+12025550123".to_owned()),
        about: Some("Out walking".to_owned()),
        about_emoji: Some("🥾".to_owned()),
        blocked: true,
        ..person("ed", "Édith Roy")
    });
    let ed = here.profile("ed");
    assert_eq!(ed.profile_name.as_deref(), Some("Edie"));
    assert_eq!(ed.roles, ["Group admin", "Blocked"]);
    assert_eq!(ed.about.as_deref(), Some("🥾 Out walking"));
    assert_eq!(ed.phone.as_deref(), Some("+1 202 555 0123"));
    assert_eq!(ed.block.unwrap().label, "Unblock");
    // Only the group it was opened from counts.
    let ed = Profile::of(&here.app, &"ed".into(), None);
    assert_eq!(ed.roles, ["Blocked"]);

    let me = here.profile("me");
    assert!(me.is_self && me.message.is_none() && me.safety.is_none() && me.block.is_none());
}

#[test]
fn a_card_says_who_was_verified() {
    let mut here = Here::new();
    ask_for_trust_in(&here.app, &"bo".into());
    ask_for_trust_in(&here.app, &"me".into());
    here.time.settle();
    assert_eq!(here.backend.take_asked().len(), 1);
    assert!(!here.profile("bo").verified);
    let trust = KnownTrust::Key(IdentityTrust::Verified);
    here.app
        .stores
        .identities
        .update(|i| i.set_trust(&"bo".into(), trust));
    assert!(here.profile("bo").verified);
    ask_for_trust_in(&here.app, &"bo".into());
    here.time.settle();
    assert!(here.backend.take_asked().is_empty());
}
