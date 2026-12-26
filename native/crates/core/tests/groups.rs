//! Making, changing and leaving groups.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;

use snowdrop_core::backend::{Feature, GroupChange, NewGroup};
use snowdrop_core::services::App;
use snowdrop_core::services::groups::{GroupFailure, GroupService};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::{ContactId, ConversationId};

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    service: GroupService,
}

fn me() -> ContactId {
    "me".into()
}

fn sync() -> ConversationId {
    ConversationId::group("design-sync")
}

/// A group of three, run by `admins`.
fn design_sync(admins: &[&str]) -> Conversation {
    Conversation {
        member_ids: vec![me(), "ana".into(), "sol".into()],
        admin_ids: admins.iter().map(|&a| a.into()).collect(),
        ..common::group("design-sync")
    }
}

fn title(title: &str) -> GroupChange {
    GroupChange {
        title: Some(title.into()),
        ..GroupChange::default()
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with([Feature::Groups], &["me"])
    }

    fn with(features: impl IntoIterator<Item = Feature>, admins: &[&str]) -> Self {
        let time = TestRuntime::starting_at(1_000_000);
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        app.stores
            .conversations
            .update(|c| c.upsert(design_sync(admins)));
        let service = GroupService::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            service,
        }
    }

    fn update(&mut self, change: GroupChange) -> Result<(), GroupFailure> {
        let work = self.service.update(&sync(), change);
        self.time.block_on(work)
    }

    fn leave(&mut self, admins: &[&str]) -> Result<(), GroupFailure> {
        let work = self
            .service
            .leave(&sync(), admins.iter().map(|&a| a.into()).collect());
        self.time.block_on(work)
    }

    fn group(&self) -> Conversation {
        Conversation::clone(self.app.stores.conversations.get().get(&sync()).unwrap())
    }
}

fn said(result: Result<(), GroupFailure>) -> String {
    result.map_or_else(|e| e.to_string(), |()| String::new())
}

#[test]
fn the_title_and_description_are_tidied_before_they_are_sent() {
    let mut f = Fixture::new();
    let change = GroupChange {
        description: Some("  plans  ".into()),
        ..title("  Design\ncrew ")
    };
    f.update(change).unwrap();
    let sent = GroupChange {
        description: Some("plans".into()),
        ..title("Design crew")
    };
    assert_eq!(
        f.backend.take_asked(),
        [format!("group {} {sent:?}", sync())]
    );
}

#[test]
fn a_bad_name_or_description_is_refused_and_nothing_is_sent() {
    let mut f = Fixture::new();
    let long = GroupChange {
        description: Some("d".repeat(481)),
        ..GroupChange::default()
    };
    let cases = [
        (title("   "), "A group needs a name."),
        (title(&"n".repeat(33)), "That group name is too long."),
        (long, "That description is too long."),
    ];
    for (change, sentence) in cases {
        assert_eq!(said(f.update(change)), sentence);
    }
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn what_the_user_may_not_do_is_refused() {
    let admin = |change: fn(&mut GroupChange)| {
        let mut it = GroupChange::default();
        change(&mut it);
        it
    };
    let cases = [
        admin(|c| c.remove_members = vec!["me".into()]),
        admin(|c| c.remove_admins = vec!["me".into()]),
        admin(|c| c.remove_members = vec!["sol".into()]),
        admin(|c| c.add_admins = vec!["sol".into()]),
        admin(|c| c.reset_link = true),
    ];
    // Not an admin of this group: only the first two are refused for touching the user.
    let mut f = Fixture::with([Feature::Groups], &["ana"]);
    for change in cases {
        assert_eq!(
            said(f.update(change)),
            "You can't make that change in this group."
        );
    }
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn leaving_the_only_admin_spot_needs_a_successor() {
    let mut f = Fixture::new();
    assert_eq!(
        said(f.leave(&["me", "stranger"])),
        "Choose at least one new admin before you leave."
    );
    f.app
        .stores
        .local
        .update(|l| l.set_draft(&sync(), "unsent"));
    f.leave(&["sol", "stranger"]).unwrap();
    assert_eq!(f.backend.take_asked(), [format!("leave {} sol", sync())]);
    let group = f.group();
    assert!(group.left);
    assert!(!group.member_ids.contains(&me()));
    assert!(group.admin_ids.is_empty());
    assert_eq!(f.app.stores.local.get().draft(&sync()), "");
    assert_eq!(
        said(f.leave(&[])),
        "You can't make that change in this group."
    );
}

#[test]
fn with_another_admin_nobody_needs_to_be_named() {
    let mut f = Fixture::with([Feature::Groups], &["me", "ana"]);
    f.leave(&["sol"]).unwrap();
    assert_eq!(f.backend.take_asked(), [format!("leave {} ", sync())]);
}

#[test]
fn a_connection_without_groups_says_so() {
    let mut f = Fixture::with([], &["me"]);
    assert!(!f.service.available());
    assert_eq!(
        said(f.update(title("x"))),
        "Groups can't be changed with this connection."
    );
    assert_eq!(
        said(f.leave(&[])),
        "Groups can't be left with this connection."
    );
    let work = f.service.create(NewGroup {
        title: "x".into(),
        members: Vec::new(),
        avatar: None,
    });
    assert_eq!(
        f.time.block_on(work).unwrap_err().to_string(),
        "Groups can't be made with this connection."
    );
}

#[test]
fn a_backend_error_is_told_in_plain_words() {
    let cases = [
        (
            ErrorKind::RateLimited,
            "Signal is limiting group changes right now. Wait a little, then try again.",
        ),
        (
            ErrorKind::User,
            "Signal refused that change. The group may have changed: close this and try again.",
        ),
        (
            ErrorKind::Unregistered,
            "Someone you chose is not on Signal.",
        ),
        (
            ErrorKind::Unreachable,
            "Couldn't reach Signal. Check your connection and try again.",
        ),
        (
            ErrorKind::Internal,
            "That didn't work. Check your connection and try again.",
        ),
    ];
    for (kind, sentence) in cases {
        let mut f = Fixture::new();
        f.backend
            .update_group
            .once(Err(Error::new(kind, "secret detail")));
        assert_eq!(said(f.update(title("x"))), sentence);
    }
}

#[test]
fn a_change_waits_for_the_one_before_and_is_checked_again() {
    let mut f = Fixture::new();
    let slow = f.backend.update_group.held();
    let first = f.service.update(&sync(), title("one"));
    let second = f.service.update(&sync(), title("two"));
    f.time.settle();
    assert_eq!(f.backend.take_asked().len(), 1);
    f.app.stores.conversations.update(|c| {
        c.upsert(Conversation {
            left: true,
            ..design_sync(&["me"])
        });
    });
    slow.send(Ok(())).unwrap();
    f.time.block_on(first).unwrap();
    assert_eq!(
        said(f.time.block_on(second)),
        "You can't make that change in this group."
    );
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_new_group_is_listed_and_accepted() {
    let mut f = Fixture::new();
    let made = common::group("new");
    f.backend.create_group.once(Ok(Some(made.clone())));
    let new = |title: &str| NewGroup {
        title: title.into(),
        members: vec!["ana".into()],
        avatar: None,
    };
    let work = f.service.create(new(" Book\nclub "));
    assert_eq!(f.time.block_on(work).unwrap(), made.id);
    assert_eq!(
        f.backend.take_asked(),
        [format!("create {:?}", new("Book club"))]
    );
    assert!(f.app.stores.conversations.get().get(&made.id).is_some());
    assert!(f.app.stores.local.get().accepted_here(&made.id));
    let work = f.service.create(new("  "));
    assert_eq!(
        f.time.block_on(work).unwrap_err().to_string(),
        "A group needs a name."
    );
}
