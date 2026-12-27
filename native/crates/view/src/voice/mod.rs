//! Voice notes. One plays at a time, wherever the user is in the app: its message can be scrolled
//! away or its chat left. When it ends, the next one of the chat begins.

mod note;
mod waveform;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::Media;
use snowdrop_core::turns::{Next, Turns};
use snowdrop_core::{Store, Subscription, Task, Timer};

use crate::Files;

pub use note::VoiceNote;
pub use waveform::{Levels, Wave, bars, loudness};

/// How often it is looked how far a note is.
const TICK: Duration = Duration::from_millis(100);
/// Waveforms that are remembered, and that are worked out at once.
const WAVES: usize = 1000;
const WAVES_AT_ONCE: usize = 3;

/// How much faster than it was spoken a note is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rate {
    #[default]
    Usual,
    Faster,
    Double,
    Half,
}

impl Rate {
    const fn next(self) -> Self {
        match self {
            Self::Usual => Self::Faster,
            Self::Faster => Self::Double,
            Self::Double => Self::Half,
            Self::Half => Self::Usual,
        }
    }

    pub const fn speed(self) -> f64 {
        match self {
            Self::Usual => 1.0,
            Self::Faster => 1.5,
            Self::Double => 2.0,
            Self::Half => 0.5,
        }
    }
}

/// Plays what is in memory.
pub trait Sounds {
    /// Opens a sound, which waits until it is played. `changed` is called when it gets to another
    /// state by itself. `None` if nothing can be played here.
    fn open(
        &self,
        bytes: Arc<[u8]>,
        changed: Box<dyn Fn()>,
    ) -> LocalBoxFuture<'static, Option<Box<dyn Sound>>>;

    /// Listens to a sound as fast as it can.
    fn wave(&self, bytes: Arc<[u8]>) -> LocalBoxFuture<'static, Wave>;
}

/// One sound. Dropped, it is silent.
pub trait Sound {
    fn state(&self) -> SoundState;
    fn play(&self);
    fn pause(&self);
    fn seek(&self, to: Duration);
    fn set_speed(&self, speed: f64);
    fn position(&self) -> Duration;
    fn length(&self) -> Option<Duration>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundState {
    Opening,
    Ready,
    Ended,
    Failed,
}

/// What plays, as it is shown.
#[derive(Clone, Debug, Default)]
pub struct Playback {
    pub active: Option<Active>,
    /// The note that could not be played, until another is tried.
    pub failed: Option<Rc<VoiceNote>>,
    pub rate: Rate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub note: Rc<VoiceNote>,
    pub going: Going,
    pub position: Duration,
    /// Unknown until it is open.
    pub length: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    /// It was asked to play, and is not heard yet.
    Soon,
    Playing,
    Paused,
}

impl Playback {
    /// What there is to say of this note, if it is the one.
    pub fn of(&self, note: &VoiceNote) -> Option<&Active> {
        self.active.as_ref().filter(|active| active.note.is(note))
    }

    pub fn has_failed(&self, note: &VoiceNote) -> bool {
        self.failed.as_ref().is_some_and(|failed| failed.is(note))
    }
}

/// Cheap to clone. It is silent once the last one is dropped.
#[derive(Clone)]
pub struct Voices {
    pub playback: Store<Playback>,
    inner: Rc<Inner>,
    _guards: Rc<[Subscription]>,
}

struct Inner {
    app: Rc<Snowdrop>,
    files: Files,
    sounds: Rc<dyn Sounds>,
    playback: Store<Playback>,
    sound: RefCell<Option<Box<dyn Sound>>>,
    /// Where to begin, as a part of the length, once that is known.
    begin_at: Cell<Option<f64>>,
    /// It gets the bytes, opens them, or looks for the next note.
    work: RefCell<Option<Task>>,
    tick: RefCell<Option<Timer>>,
    waves: RefCell<IndexMap<String, Rc<Wave>>>,
    listening: Rc<Turns>,
}

impl fmt::Debug for Voices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Voices").finish_non_exhaustive()
    }
}

impl Voices {
    pub fn new(files: &Files, sounds: Rc<dyn Sounds>) -> Self {
        let app = Rc::clone(files.app());
        let playback = Store::<Playback>::default();
        let inner = Rc::new(Inner {
            app,
            files: files.clone(),
            sounds,
            playback: playback.clone(),
            sound: RefCell::default(),
            begin_at: Cell::default(),
            work: RefCell::default(),
            tick: RefCell::default(),
            waves: RefCell::default(),
            listening: Turns::new(WAVES_AT_ONCE, Next::Last),
        });
        let guards = guards(&inner);
        Self {
            playback,
            inner,
            _guards: guards.into(),
        }
    }

    /// Plays a note, or goes on with it. `media` is what was sent, if it is here already; `at` is
    /// where, as a part of its length.
    pub fn play(&self, note: &VoiceNote, media: Option<Media>, at: Option<f64>) {
        let this = &self.inner;
        if this.playback.get().of(note).is_none() {
            this.start(Rc::new(note.clone()), media, at);
            return;
        }
        if let Some(at) = at {
            self.seek(at);
        }
        self.resume();
    }

    /// Goes on with the one that was paused.
    pub fn resume(&self) {
        let this = &self.inner;
        if !this.is_going(Going::Paused) {
            return;
        }
        this.set_going(Going::Soon);
        if let Some(sound) = &*this.sound.borrow() {
            sound.play();
        }
        this.hear();
    }

    pub fn pause(&self) {
        let this = &self.inner;
        if let Some(sound) = &*this.sound.borrow() {
            sound.pause();
        }
        this.tick.take();
        this.set_going(Going::Paused);
    }

    /// Goes to a part of the length of what is played or paused.
    pub fn seek(&self, to: f64) {
        self.inner.begin_at.set(Some(to.clamp(0.0, 1.0)));
        self.inner.go_there();
    }

    pub fn next_rate(&self) {
        let this = &self.inner;
        let rate = this.playback.update(|playback| {
            playback.rate = playback.rate.next();
            playback.rate
        });
        if let Some(sound) = &*this.sound.borrow() {
            sound.set_speed(rate.speed());
        }
    }

    pub fn stop(&self) {
        self.inner.stop();
    }

    /// The message of a note went out: the note is known by other names.
    pub fn is_sent_as(&self, before: &VoiceNote, now: &VoiceNote) {
        if self.playback.get().of(before).is_some() {
            self.playback.update(|playback| {
                if let Some(active) = &mut playback.active {
                    active.note = Rc::new(now.clone());
                }
            });
        }
        let waves = &self.inner.waves;
        let known = waves.borrow().get(&before.file.id).cloned();
        if let Some(wave) = known {
            waves.borrow_mut().insert(now.file.id.clone(), wave);
        }
    }

    /// Whose voice it is.
    pub fn speaker(&self, note: &VoiceNote) -> String {
        let Some(message) = &note.message else {
            return "Voice message".to_owned();
        };
        if self.inner.is_own(note) {
            return "You".to_owned();
        }
        let contacts = self.inner.app.stores.contacts.get();
        let contact = contacts.get(&message.author);
        contact.map_or_else(
            || "Unknown contact".to_owned(),
            |contact| contact.name.clone(),
        )
    }

    /// Whether it is someone else's that the user has not heard.
    pub fn is_unplayed(&self, note: &VoiceNote) -> bool {
        let stores = &self.inner.app.stores;
        let local = stores.local.get();
        let is_new = |key: String| !local.voice_note_played(&key);
        !self.inner.is_own(note) && note.played_key().is_some_and(is_new)
    }

    /// Remembers a waveform that is known without listening.
    pub fn know_wave(&self, note: &VoiceNote, wave: Rc<Wave>) {
        self.inner.know(note, wave);
    }

    /// Silences a note, if it is the one that plays.
    pub fn silence(&self, note: &VoiceNote) {
        if self.playback.get().of(note).is_some() {
            self.stop();
        }
    }

    /// The waveform of a note, if it was worked out before.
    pub fn known_wave(&self, note: &VoiceNote) -> Option<Rc<Wave>> {
        self.inner.waves.borrow().get(&note.file.id).cloned()
    }

    /// Works out the waveform of a note.
    pub async fn wave(&self, note: &VoiceNote, media: &Media) -> Option<Rc<Wave>> {
        if let Some(known) = self.known_wave(note) {
            return Some(known);
        }
        let turn = self.inner.listening.take().await?;
        let wave = Rc::new(self.inner.sounds.wave(Arc::clone(&media.bytes)).await);
        drop(turn);
        self.inner.know(note, Rc::clone(&wave));
        Some(wave)
    }
}

/// What silences a note besides the user: its message goes, or the account.
fn guards(inner: &Rc<Inner>) -> Vec<Subscription> {
    let when = |is_over: fn(&Inner) -> bool| {
        let this = Rc::downgrade(inner);
        move || {
            if let Some(this) = this.upgrade()
                && is_over(&this)
            {
                this.stop();
            }
        }
    };
    let stores = &inner.app.stores;
    vec![
        stores.messages.subscribe(when(|this| {
            let Some(note) = this.note() else {
                return false;
            };
            let messages = this.app.stores.messages.get();
            let message = messages.message(&note.chat, &note.id);
            messages.gone().contains(&note.id) || message.is_some_and(|message| message.deleted)
        })),
        stores.ui.subscribe(when(|this| {
            this.note().is_some() && this.app.stores.ui.get().signing_out()
        })),
        stores.session.subscribe(when(|this| {
            this.note().is_some() && this.app.stores.session.get().self_id().is_none()
        })),
    ]
}

impl Inner {
    fn note(&self) -> Option<Rc<VoiceNote>> {
        let playback = self.playback.get();
        playback.active.as_ref().map(|a| Rc::clone(&a.note))
    }

    fn know(&self, note: &VoiceNote, wave: Rc<Wave>) {
        let mut waves = self.waves.borrow_mut();
        waves.insert(note.file.id.clone(), wave);
        if waves.len() > WAVES {
            waves.shift_remove_index(0);
        }
    }

    fn is_own(&self, note: &VoiceNote) -> bool {
        let session = self.app.stores.session.get();
        let author = note.message.as_ref().map(|message| &message.author);
        author.is_none() || session.self_id() == author
    }

    fn is_going(&self, going: Going) -> bool {
        let playback = self.playback.get();
        playback.active.as_ref().is_some_and(|a| a.going == going)
    }

    fn change(&self, change: impl FnOnce(&mut Active)) {
        if self.playback.get().active.is_none() {
            return;
        }
        self.playback.update(|playback| {
            if let Some(active) = &mut playback.active {
                change(active);
            }
        });
    }

    fn set_going(&self, going: Going) {
        self.change(|active| active.going = going);
    }

    fn silence(&self) {
        self.tick.take();
        self.begin_at.set(None);
        // Outside of the borrow: it may still have something to say.
        let sound = self.sound.take();
        drop(sound);
    }

    fn stop(&self) {
        self.silence();
        if self.playback.get().active.is_some() {
            self.playback.update(|playback| playback.active = None);
        }
        let work = self.work.take();
        drop(work);
    }

    fn start(self: &Rc<Self>, note: Rc<VoiceNote>, media: Option<Media>, at: Option<f64>) {
        self.silence();
        self.begin_at.set(at);
        self.playback.update(|playback| {
            playback.failed = None;
            playback.active = Some(Active {
                note: Rc::clone(&note),
                going: Going::Soon,
                position: Duration::ZERO,
                length: None,
            });
        });
        let this = Rc::downgrade(self);
        let (files, sounds) = (self.files.clone(), Rc::clone(&self.sounds));
        let heard = Rc::downgrade(self);
        let changed = Box::new(move || {
            if let Some(this) = heard.upgrade() {
                this.hear();
            }
        });
        let work = async move {
            let media = match media {
                Some(media) => Some(media),
                None => files.bytes_of(&note.chat, &note.file).await,
            };
            let sound = match media {
                Some(media) => sounds.open(media.bytes, changed).await,
                None => None,
            };
            let Some(this) = this.upgrade() else { return };
            match sound {
                Some(sound) => this.opened(sound),
                None => this.fail(),
            }
        };
        self.work.replace(Some(self.app.app().runtime.spawn(work)));
    }

    fn opened(self: &Rc<Self>, sound: Box<dyn Sound>) {
        let rate = self.playback.get().rate;
        sound.set_speed(rate.speed());
        // It may have been paused meanwhile.
        if self.is_going(Going::Soon) {
            sound.play();
        }
        self.sound.replace(Some(sound));
        self.hear();
    }

    fn fail(&self) {
        let note = self.note();
        self.stop();
        self.playback.update(|playback| playback.failed = note);
    }

    /// The sound may be in another state than before.
    fn hear(self: &Rc<Self>) {
        let state = self.sound.borrow().as_ref().map(|sound| sound.state());
        match state {
            None | Some(SoundState::Opening) => {}
            Some(SoundState::Failed) => self.fail(),
            // Moved to its end by hand it stays there.
            Some(SoundState::Ended) if self.is_going(Going::Paused) => self.look(),
            Some(SoundState::Ended) => self.go_on(),
            Some(SoundState::Ready) => {
                self.go_there();
                self.look();
                if self.is_going(Going::Soon) {
                    self.was_played();
                    self.set_going(Going::Playing);
                    self.tick();
                }
            }
        }
    }

    fn was_played(&self) {
        let note = self.note().filter(|note| !self.is_own(note));
        if let Some(key) = note.and_then(|note| note.played_key()) {
            let now = self.app.app().runtime.now();
            let local = &self.app.stores.local;
            local.update(|l| l.mark_voice_note_played(&key, now));
        }
    }

    /// Goes to where it was asked to, if it is known where that is.
    fn go_there(&self) {
        {
            let sound = self.sound.borrow();
            let Some(sound) = &*sound else { return };
            let (Some(at), Some(length)) = (self.begin_at.get(), sound.length()) else {
                return;
            };
            self.begin_at.set(None);
            sound.seek(length.mul_f64(at));
        }
        self.look();
    }

    /// Looks how far it is.
    fn look(&self) {
        let (position, length) = {
            let sound = self.sound.borrow();
            let Some(sound) = &*sound else { return };
            (sound.position(), sound.length())
        };
        let same = {
            let playback = self.playback.get();
            let active = playback.active.as_ref();
            active.is_some_and(|a| a.position == position && a.length == length)
        };
        if !same {
            self.change(|active| {
                active.position = position;
                active.length = length;
            });
        }
    }

    fn tick(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let tick = self.app.app().runtime.after(TICK, move || {
            if let Some(this) = this.upgrade() {
                this.look();
                this.tick();
            }
        });
        self.tick.replace(Some(tick));
    }

    /// It came to its end.
    fn go_on(self: &Rc<Self>) {
        let Some(note) = self.note() else { return };
        self.stop();
        let this = Rc::downgrade(self);
        let app = Rc::clone(&self.app);
        let work = async move {
            let next = note.next(app).await;
            let Some((this, next)) = this.upgrade().zip(next) else {
                return;
            };
            // A stranger's is not fetched before the user asks for it.
            let message = next.message.as_ref();
            if message.is_some_and(|m| this.files.may_fetch(&next.chat, m, &next.file)) {
                this.start(Rc::new(next), None, None);
            }
        };
        self.work.replace(Some(self.app.app().runtime.spawn(work)));
    }
}
