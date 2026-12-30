//! How the overview follows the stores: when it tells, and what holds still.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::Store;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::spaces::{SpaceInput, Spaces, SpacesData};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::Overview;

struct Window {
    time: TestRuntime,
    stores: Stores,
    spaces: Store<Spaces>,
    overview: Overview,
}

fn chat(peer: &str, at: Millis) -> Conversation {
    Conversation {
        last_activity_at: at,
        ..Conversation::direct(&"me".into(), &ContactId::from(peer), peer)
    }
}

fn id(peer: &str) -> ConversationId {
    ConversationId::direct(&peer.into())
}

const NEW: Unread = Unread {
    count: 1,
    mentions: 0,
};

/// Ana, then Bo, on a connection that is up.
fn window() -> Window {
    let mut time = TestRuntime::starting_at(1000);
    let stores = Stores::default();
    let mut n = 0;
    let new_id = Box::new(move |what: &'static str| {
        n += 1;
        format!("{what}-{n}")
    });
    let spaces = Store::new(Spaces::new(SpacesData::default(), new_id));
    let order = TitleOrder::new("en-GB").expect("a locale");
    let overview = Overview::new(time.runtime.clone(), &stores, &spaces, Rc::new(order), true);
    stores
        .conversations
        .update(|c| c.upsert_many([chat("ana", 2), chat("bo", 1)]));
    stores.session.update(|s| {
        s.set_link(ConnectionStatus::Online);
        s.mark_synced();
    });
    time.settle();
    Window {
        time,
        stores,
        spaces,
        overview,
    }
}

fn shown(window: &Window) -> Vec<ConversationId> {
    window.overview.chats.get().order().cloned().collect()
}

#[test]
fn a_burst_of_changes_is_told_once_and_a_draft_not_at_all() {
    let mut window = window();
    let told = Rc::new(Cell::new(0));
    let count = Rc::clone(&told);
    let _watching = window
        .overview
        .chats
        .subscribe(move || count.set(count.get() + 1));
    window.stores.conversations.update(|c| {
        c.bump_activity(&id("bo"), 5);
    });
    window
        .stores
        .conversations
        .update(|c| c.set_unread(&id("ana"), NEW));
    assert_eq!(told.get(), 0);
    window.time.settle();
    assert_eq!(told.get(), 1);
    assert_eq!(shown(&window), [id("bo"), id("ana")]);

    window
        .stores
        .local
        .update(|l| l.set_draft(&id("ana"), "hello"));
    window.time.settle();
    assert_eq!(told.get(), 1);
}

#[test]
fn a_timed_mute_ends_on_the_list_by_itself() {
    let mut window = window();
    window.stores.local.update(|l| {
        l.set_muted(&id("ana"), MuteState::Until(61_000));
        l.set_muted(&id("bo"), MuteState::Until(31_000));
    });
    window.time.settle();
    let muted = |window: &Window| -> Vec<bool> {
        let chats = window.overview.chats.get();
        chats.sections[0].rows.iter().map(|row| row.muted).collect()
    };
    assert_eq!(muted(&window), [true, true]);
    window.time.advance(Duration::from_secs(30));
    assert_eq!(muted(&window), [true, false]);
    window.time.advance(Duration::from_secs(30));
    assert_eq!(muted(&window), [false, false]);
}

#[test]
fn the_archive_is_shown_in_place_of_its_list() {
    let mut window = window();
    window
        .stores
        .local
        .update(|l| l.set_archived(&id("ana"), true));
    window.time.settle();
    assert_eq!(shown(&window), [id("bo")]);
    assert_eq!(window.overview.chats.get().archived, 1);

    let open = |place| window.stores.ui.update(|ui| ui.set_archive_open_in(place));
    open(Some(Place::Space("elsewhere".into())));
    window.time.settle();
    assert_eq!(shown(&window), [id("bo")]);
    let open = |place| window.stores.ui.update(|ui| ui.set_archive_open_in(place));
    open(Some(Place::Home));
    window.time.settle();
    assert_eq!(shown(&window), [id("ana")]);
    assert_eq!(window.overview.next_in_list(true), Some(id("ana")));
}

#[test]
fn a_list_with_only_archived_chats_is_not_empty() {
    let mut window = window();
    window
        .stores
        .conversations
        .update(|c| c.remove_many(&[id("bo")]));
    window
        .stores
        .local
        .update(|l| l.set_archived(&id("ana"), true));
    window.time.settle();
    assert!(!window.overview.chats.get().is_empty());
    window
        .stores
        .conversations
        .update(|c| c.remove_many(&[id("ana")]));
    window.time.settle();
    assert!(window.overview.chats.get().is_empty());
}

#[test]
fn home_is_split_as_soon_as_the_setting_says_so() {
    let mut window = window();
    let settings = &window.stores.settings;
    settings.update(|s| s.appearance.split_home_by_type = true);
    window.time.settle();
    let chats = window.overview.chats.get();
    let titles: Vec<_> = chats.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Direct Messages"]);
}

/// Archived chats are left out of a space's list as they are out of Home's.
#[test]
fn a_space_lists_what_is_filed_in_it_and_not_archived() {
    let mut window = window();
    let space = window.spaces.update(|spaces| {
        spaces.create_space(&SpaceInput {
            name: "Trips",
            chats: &[id("ana"), id("bo"), id("nobody-known")],
            ..SpaceInput::default()
        })
    });
    let local = &window.stores.local;
    local.update(|l| l.set_archived(&id("ana"), true));
    let ui = &window.stores.ui;
    ui.update(|ui| ui.select_place(Place::Space(space)));
    window.time.settle();
    assert_eq!(shown(&window), [id("bo")]);
    assert_eq!(window.overview.chats.get().archived, 1);
}

#[test]
fn a_mute_from_before_the_window_opened_ends_too() {
    let mut window = window();
    let local = &window.stores.local;
    local.update(|l| l.set_muted(&id("ana"), MuteState::Until(2000)));
    let order = TitleOrder::new("en-GB").expect("a locale");
    let runtime = window.time.runtime.clone();
    let late = Overview::new(
        runtime,
        &window.stores,
        &window.spaces,
        Rc::new(order),
        true,
    );
    let muted = || late.chats.get().sections[0].rows[0].muted;
    assert!(muted());
    window.time.advance(Duration::from_secs(1));
    assert!(!muted());
}

/// Two keys can come before the list was drawn again.
#[test]
fn stepping_starts_from_the_chat_open_now() {
    let window = window();
    let open = |chat| {
        let ui = &window.stores.ui;
        ui.update(|ui| ui.select_conversation(&chat, None));
    };
    open(id("bo"));
    assert_eq!(window.overview.next_in_list(false), Some(id("ana")));
    open(id("ana"));
    assert_eq!(window.overview.next_in_list(false), None);
    assert_eq!(window.overview.next_in_list(true), Some(id("bo")));
}

/// With no chat open, what is new in the place on screen comes first, in both directions.
#[test]
fn the_next_unread_is_looked_for_from_the_place_on_screen() {
    let window = window();
    let space = window.spaces.update(|spaces| {
        spaces.create_space(&SpaceInput {
            name: "Trips",
            chats: &[id("bo")],
            ..SpaceInput::default()
        })
    });
    let conversations = &window.stores.conversations;
    conversations.update(|c| {
        c.set_unread(&id("ana"), NEW);
        c.set_unread(&id("bo"), NEW);
    });
    let show = |place: &Place| window.stores.ui.update(|ui| ui.select_place(place.clone()));
    let trips = Place::Space(space);
    show(&trips);
    for forward in [true, false] {
        let next = window.overview.next_unread(forward);
        assert_eq!(next, Some((trips.clone(), id("bo"))));
    }
    show(&Place::Home);
    let next = |forward| window.overview.next_unread(forward);
    assert_eq!(next(true), Some((Place::Home, id("ana"))));
    assert_eq!(next(false), Some((Place::Home, id("bo"))));
}

#[test]
fn the_first_chats_ever_are_held_as_they_come() {
    let mut window = window();
    let Stores {
        conversations,
        session,
        ..
    } = &window.stores;
    conversations.update(|c| c.remove_many(&[id("ana"), id("bo")]));
    session.update(|s| s.set_catching_up(true));
    conversations.update(|c| c.upsert_many([chat("cass", 2), chat("dee", 1)]));
    conversations.update(|c| c.bump_activity(&id("dee"), 9));
    window.time.settle();
    assert_eq!(shown(&window), [id("cass"), id("dee")]);
}

#[test]
fn a_chat_leaves_the_archive_at_once_for_the_user_but_not_for_a_message() {
    let mut window = window();
    let local = &window.stores.local;
    local.update(|l| l.set_archived(&id("ana"), true));
    local.update(|l| l.set_archived(&id("bo"), true));
    let session = &window.stores.session;
    session.update(|s| s.set_catching_up(true));
    window.time.settle();

    let Stores {
        conversations,
        local,
        session,
        ..
    } = &window.stores;
    conversations.update(|c| c.bump_activity(&id("ana"), 9));
    local.update(|l| l.unarchive(&id("ana")));
    local.update(|l| l.set_archived(&id("bo"), false));
    window.time.settle();
    assert_eq!(shown(&window), [id("bo")]);
    // Pinning it is the user's doing.
    local.update(|l| l.set_pinned(&id("ana"), true));
    window.time.settle();
    assert_eq!(shown(&window), [id("ana"), id("bo")]);
    local.update(|l| l.set_pinned(&id("ana"), false));
    session.update(|s| s.set_catching_up(false));
    window.time.settle();
    assert_eq!(shown(&window), [id("ana"), id("bo")]);
}

/// Every change counts, not only what was there when the list was next drawn.
#[test]
fn what_arrives_right_after_the_catch_up_began_is_already_held_back() {
    let mut window = window();
    let Stores {
        conversations,
        session,
        ..
    } = &window.stores;
    session.update(|s| s.set_catching_up(true));
    conversations.update(|c| {
        c.bump_activity(&id("bo"), 9);
        c.set_unread(&id("bo"), NEW);
    });
    window.time.settle();
    assert_eq!(shown(&window), [id("ana"), id("bo")]);
    assert!(!window.overview.rail.get().home.unread);
    assert!(!window.overview.chats.get().sections[0].rows[1].unread);
}

/// The first messages come in while the chats themselves are still being listed and counted.
#[test]
fn the_first_catch_up_holds_the_list_as_the_first_sync_left_it() {
    let mut window = window();
    let Stores {
        conversations,
        session,
        ..
    } = &window.stores;
    session.update(snowdrop_core::stores::session::Session::mark_stopped);
    session.update(|s| s.set_catching_up(true));
    conversations.update(|c| c.set_unread(&id("bo"), NEW));
    conversations.update(|c| c.bump_activity(&id("bo"), 9));
    window.time.settle();
    assert!(!window.overview.chats.get().ready);
    window
        .stores
        .session
        .update(snowdrop_core::stores::session::Session::mark_synced);
    window
        .stores
        .conversations
        .update(|c| c.set_unread(&id("ana"), NEW));
    window.time.settle();
    let chats = window.overview.chats.get();
    let rows: Vec<_> = chats.sections[0]
        .rows
        .iter()
        .map(|row| (row.chat.clone(), row.unread))
        .collect();
    assert_eq!(rows, [(id("bo"), true), (id("ana"), false)]);
}
