//! The privacy settings the phone shares with this computer: reading them, and changing them from
//! Settings, at once and taken back if the phone's account refuses.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use super::App;
use crate::backend::{Feature, PhonePrivacy, PhonePrivacyChange};
use crate::runtime::{Task, Timer};
use crate::stores::privacy::PhonePrivacyState;

/// Until a read works nothing that depends on the settings is sent, so a few quick tries cover a
/// signal-cli that is still starting. After those the wait doubles, and it never gives up.
const RETRY: Duration = Duration::from_secs(3);
const QUICK_RETRIES: u32 = 8;
const RETRY_MAX: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
enum Setting {
    ReadReceipts,
    TypingIndicators,
    LinkPreviews,
}

use Setting::{LinkPreviews, ReadReceipts, TypingIndicators};
const SETTINGS: [Setting; 3] = [ReadReceipts, TypingIndicators, LinkPreviews];

impl Setting {
    fn of(self, values: &mut PhonePrivacy) -> &mut Option<bool> {
        match self {
            ReadReceipts => &mut values.read_receipts,
            TypingIndicators => &mut values.typing_indicators,
            LinkPreviews => &mut values.link_previews,
        }
    }

    fn in_change(self, change: PhonePrivacyChange) -> Option<bool> {
        match self {
            ReadReceipts => change.read_receipts,
            TypingIndicators => change.typing_indicators,
            LinkPreviews => change.link_previews,
        }
    }
}

/// What is known of one setting. Changes are numbered in the order they were made.
#[derive(Default)]
struct Track {
    /// What the server last said, by a read or by taking a change, and the change that was. A
    /// failed change goes back to this, never to another that was not confirmed.
    confirmed: Option<(Option<bool>, u64)>,
    last_change: u64,
    unanswered: BTreeSet<u64>,
}

struct Inner {
    app: Rc<App>,
    tracks: RefCell<[Track; 3]>,
    changes: Cell<u64>,
    /// The latest read wins; the answer to an older one is ignored.
    reads: Cell<u64>,
    retries: Cell<u32>,
    /// One report per outage.
    reported: Cell<bool>,
    retry: RefCell<Option<Timer>>,
    retrying: RefCell<Option<Task>>,
}

/// Cheap to clone: the clones are the same service.
#[derive(Clone)]
pub struct PhonePrivacyService(Rc<Inner>);

impl fmt::Debug for PhonePrivacyService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhonePrivacyService")
            .finish_non_exhaustive()
    }
}

impl PhonePrivacyService {
    pub fn new(app: Rc<App>) -> Self {
        Self(Rc::new(Inner {
            app,
            tracks: RefCell::default(),
            changes: Cell::new(0),
            reads: Cell::new(0),
            retries: Cell::new(0),
            reported: Cell::new(false),
            retry: RefCell::default(),
            retrying: RefCell::default(),
        }))
    }

    fn state(&self) -> PhonePrivacyState {
        self.0.app.stores.session.get().phone_privacy
    }

    fn set_state(&self, state: PhonePrivacyState) {
        if self.state() != state {
            let session = &self.0.app.stores.session;
            session.update(|s| s.phone_privacy = state);
        }
    }

    /// Reads the settings, or marks them as not to be had. After a failure they stay as they are
    /// and it tries again by itself.
    pub async fn refresh(&self) {
        self.0.retries.set(0);
        self.read().await;
    }

    async fn read(&self) {
        let this = &self.0;
        if !this.app.can(Feature::PhonePrivacy) {
            self.set_state(PhonePrivacyState::Unsupported);
            return;
        }
        // A signal-cli that can tell them now: they are unknown, not the local ones.
        if self.state() == PhonePrivacyState::Unsupported {
            self.set_state(PhonePrivacyState::Pending);
        }
        let read = self.next_read();
        let answer = this.app.backend.phone_privacy().await;
        if read != this.reads.get() {
            return;
        }
        match answer {
            Ok(mut values) => {
                this.retries.set(0);
                this.reported.set(false);
                this.retry.take();
                for (setting, track) in SETTINGS.into_iter().zip(&mut *this.tracks.borrow_mut()) {
                    // Newer than every change made so far.
                    track.confirmed = Some((*setting.of(&mut values), this.changes.get()));
                }
                self.set_state(PhonePrivacyState::Ready(values));
            }
            Err(error) => {
                if !this.reported.replace(true) {
                    log::error!("reading the phone's privacy settings failed: {error}");
                }
                self.read_later();
            }
        }
    }

    fn next_read(&self) -> u64 {
        self.0.reads.set(self.0.reads.get() + 1);
        self.0.reads.get()
    }

    fn read_later(&self) {
        let retries = self.0.retries.replace(self.0.retries.get() + 1);
        let doublings = retries.saturating_sub(QUICK_RETRIES).min(10);
        let wait = (RETRY * 2_u32.pow(doublings)).min(RETRY_MAX);
        let weak = Rc::downgrade(&self.0);
        let timer = self.0.app.runtime.after(wait, move || {
            let Some(this) = weak.upgrade().map(Self) else {
                return;
            };
            let again = this.clone();
            let task = this.0.app.runtime.spawn(async move { again.read().await });
            this.0.retrying.replace(Some(task));
        });
        self.0.retry.replace(Some(timer));
    }

    /// Changes them on the user's account. `false`: they are not known, so the local setting is the
    /// one to change, or the change failed.
    pub async fn update(&self, change: PhonePrivacyChange) -> bool {
        let this = &self.0;
        let PhonePrivacyState::Ready(before) = self.state() else {
            return false;
        };
        if !this.app.can(Feature::PhonePrivacyUpdate) {
            return false;
        }
        let mine = this.changes.get() + 1;
        this.changes.set(mine);
        // The answer to a read already on its way would undo this.
        self.next_read();
        let mut shown = before;
        self.each(change, |setting, wanted, track| {
            track.last_change = mine;
            track.unanswered.insert(mine);
            let shown = setting.of(&mut shown);
            track.confirmed.get_or_insert((*shown, 0));
            *shown = Some(wanted);
        });
        self.set_state(PhonePrivacyState::Ready(shown));

        let answer = this.app.backend.update_phone_privacy(change).await;
        if let Err(error) = &answer {
            log::error!("changing a privacy setting failed: {error}");
        }
        let now = self.state();
        let mut settled = match now {
            PhonePrivacyState::Ready(values) => values,
            _ => PhonePrivacy::default(),
        };
        self.each(change, |setting, wanted, track| {
            track.unanswered.remove(&mine);
            let shown = setting.of(&mut settled);
            if answer.is_ok() {
                // An older change may be answered after a newer one.
                if track.confirmed.is_none_or(|(_, change)| mine > change) {
                    track.confirmed = Some((Some(wanted), mine));
                }
                // With nothing else on its way, what is shown is what the phone has.
                if track.unanswered.is_empty() {
                    *shown = track.confirmed.and_then(|(value, _)| value);
                }
            } else if track.last_change == mine && *shown == Some(wanted) {
                *shown = track.confirmed.and_then(|(value, _)| value);
            }
        });
        if matches!(now, PhonePrivacyState::Ready(_)) {
            self.set_state(PhonePrivacyState::Ready(settled));
        }
        answer.is_ok()
    }

    fn each(&self, change: PhonePrivacyChange, mut f: impl FnMut(Setting, bool, &mut Track)) {
        for (setting, track) in SETTINGS.into_iter().zip(&mut *self.0.tracks.borrow_mut()) {
            if let Some(wanted) = setting.in_change(change) {
                f(setting, wanted, track);
            }
        }
    }

    /// The connection closes: no more tries, and an answer still on its way does not count.
    pub fn stop(&self) {
        self.next_read();
        self.0.retry.take();
        self.0.retrying.take();
    }
}
