//! The unread total outside the window.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_app::unread::UnreadTotal;
use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::{Conversation, MuteState};

const NOW: i64 = 1_000_000;

struct Fixture {
    time: TestRuntime,
    stores: Stores,
    told: Rc<RefCell<Vec<(u32, u32)>>>,
    total: Option<UnreadTotal>,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(NOW);
        let stores = Stores::default();
        let chats = ["walks", "books"].map(|name| {
            Conversation::group(ConversationId::group(name), name.to_owned(), Vec::new())
        });
        stores.conversations.update(|c| c.upsert_many(chats));
        let told: Rc<RefCell<Vec<_>>> = Rc::default();
        Self {
            time,
            stores,
            told,
            total: None,
        }
    }

    fn watching(mut self) -> Self {
        let into = Rc::clone(&self.told);
        let tell = move |total: snowdrop_core::stores::views::Attention| {
            into.borrow_mut().push((total.count, total.mentions));
        };
        let runtime = self.time.runtime.clone();
        self.total = Some(UnreadTotal::new(runtime, &self.stores, tell));
        self
    }

    fn unread(&self, count: u32, mentions: u32) {
        let unread = Unread { count, mentions };
        let conversations = &self.stores.conversations;
        conversations.update(|c| c.set_unread(&walks(), unread));
    }

    fn mute(&self, muted: MuteState) {
        self.stores.local.update(|l| l.set_muted(&walks(), muted));
    }

    fn after(&mut self, ms: u64) -> Vec<(u32, u32)> {
        self.time.advance(Duration::from_millis(ms));
        self.told.take()
    }
}

#[test]
fn it_is_told_at_once_and_then_once_for_a_burst() {
    let f = Fixture::new();
    f.unread(3, 0);
    let mut f = f.watching();
    assert_eq!(f.after(0), [(3, 0)]);
    f.unread(4, 0);
    f.unread(5, 1);
    assert_eq!(f.after(249), []);
    assert_eq!(f.after(1), [(5, 1)]);
    // There and back again within the wait is no news.
    f.unread(6, 1);
    f.unread(5, 1);
    assert_eq!(f.after(1000), []);
}

#[test]
fn what_the_user_sets_for_a_chat_counts_and_what_they_type_does_not() {
    let f = Fixture::new();
    f.unread(3, 0);
    let mut f = f.watching();
    f.after(0);
    f.mute(MuteState::Forever);
    assert_eq!(f.after(250), [(0, 0)]);
    f.mute(MuteState::Unmuted);
    assert_eq!(f.after(250), [(3, 0)]);
    let books = ConversationId::group("books");
    f.stores.local.update(|l| l.set_marked_unread(&books, true));
    assert_eq!(f.after(250), [(4, 0)]);
    f.stores.local.update(|l| l.set_archived(&walks(), true));
    assert_eq!(f.after(250), [(1, 0)]);
}

#[test]
fn it_is_told_when_a_timed_mute_ends() {
    let f = Fixture::new();
    f.unread(4, 0);
    f.mute(MuteState::Until(NOW + 60_000));
    let mut f = f.watching();
    assert_eq!(f.after(59_999), [(0, 0)]);
    assert_eq!(f.after(1), [(4, 0)]);

    // Muted again, for less: the earlier end counts, and nothing is left to wait for after it.
    f.mute(MuteState::Until(NOW + 70_000));
    assert_eq!(f.after(250), [(0, 0)]);
    f.mute(MuteState::Until(NOW + 65_000));
    assert_eq!(f.after(4_750), [(4, 0)]);
    assert_eq!(f.after(100_000), []);
}

#[test]
fn nothing_is_told_once_it_is_dropped() {
    let f = Fixture::new();
    f.unread(4, 0);
    f.mute(MuteState::Until(NOW + 60_000));
    let mut f = f.watching();
    f.after(0);
    f.unread(5, 1);
    f.total = None;
    assert_eq!(f.after(120_000), []);
}
