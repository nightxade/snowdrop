//! Which keys are Vim's: those that go through the app, where nothing is written, and those that
//! edit the text of a composer. Each composer keeps its mode, undo and register while the user is
//! in other chats.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::commands::key_layer::{
    FocusTarget, KeyContext, KeyHelpGroup, KeyLayer, TextSelection, TextSurface,
};
use snowdrop_core::commands::{
    Binding, Commands, Fed, KeyPress, KeySequencer, navigation_ids as navigation,
    parse_key_sequence,
};
use snowdrop_core::runtime::Timer;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_core::{Emitter, Runtime};
use snowdrop_domain::ConversationId;
use snowdrop_vim::{Effect, Mode, Place, Vim};

use super::keymap::{BINDINGS, Does, NavBinding, Reach, TOGGLE_NOTIFICATIONS, help};
use crate::Host;

type Surface = Rc<dyn TextSurface>;

/// What the user set.
#[derive(Clone, Copy)]
struct Options {
    navigation: bool,
    composer: bool,
    start: Mode,
    leader: &'static str,
}

/// What is shown of the mode of a composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub mode: Mode,
    /// The keys typed so far, such as "d2" or "g".
    pub pending: String,
    /// Where the block is, in UTF-16 units. In the Visual modes that is the end that moves.
    pub cursor: usize,
}

struct Sequencers {
    leader: &'static str,
    messages: KeySequencer<Does>,
    composer: KeySequencer<Does>,
    /// From a button or a row of a list.
    others: KeySequencer<Does>,
}

struct Inner {
    host: Host,
    runtime: Runtime,
    commands: Commands,
    keys: RefCell<Sequencers>,
    states: RefCell<HashMap<String, Vim>>,
    surfaces: RefCell<HashMap<String, Surface>>,
    /// Typed of a binding of the app.
    pending: Rc<RefCell<String>>,
    /// Where typing begins in the composer that gets the focus next.
    begins: Cell<Option<Place>>,
    forgets: RefCell<Option<Timer>>,
    /// Commands that wait for those before them: "5J" is five, one after the other.
    queue: RefCell<VecDeque<(&'static str, u32)>>,
    is_busy: Cell<bool>,
    changed: Emitter<()>,
    lets_go: Emitter<()>,
}

/// Cheap to clone: the clones are the same.
#[derive(Clone)]
pub struct VimMode(Rc<Inner>);

impl fmt::Debug for VimMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VimMode").finish_non_exhaustive()
    }
}

impl VimMode {
    pub(crate) fn new(host: &Host) -> Self {
        let changed = Emitter::default();
        let pending = Rc::default();
        let leader = host.settings.choice("leader");
        let keys = Sequencers::new(host, leader, &pending, &changed);
        Self(Rc::new(Inner {
            host: host.clone(),
            runtime: host.runtime.clone(),
            commands: host.commands.clone(),
            keys: RefCell::new(keys),
            states: RefCell::default(),
            surfaces: RefCell::default(),
            pending,
            begins: Cell::default(),
            forgets: RefCell::default(),
            queue: RefCell::default(),
            is_busy: Cell::default(),
            changed,
            lets_go: Emitter::default(),
        }))
    }

    /// `None` while texts are not edited this way, which is so until the user wants it.
    pub fn shown(&self, field: &str) -> Option<Shown> {
        let options = self.options();
        let states = self.0.states.borrow();
        let state = states.get(field);
        options.composer.then(|| Shown {
            mode: state.map_or(options.start, Vim::mode),
            pending: match state.map(|vim| vim.pending().concat()) {
                Some(keys) if !keys.is_empty() => keys,
                _ => self.0.pending.borrow().clone(),
            },
            cursor: state.map_or(0, Vim::cursor),
        })
    }

    /// Speaks when [`Self::shown`] may be different.
    pub fn changed(&self) -> &Emitter<()> {
        &self.0.changed
    }

    /// Speaks when nothing is to have the focus.
    pub fn lets_go(&self) -> &Emitter<()> {
        &self.0.lets_go
    }

    /// Whether composers are edited by Vim's keys.
    pub fn has_modes(&self) -> bool {
        self.options().composer
    }

    /// A chat that is opened gets the focus on its messages, whatever opened it and whatever the
    /// user set for that otherwise.
    pub fn lands_on_messages(&self) -> bool {
        self.options().navigation
    }

    /// A composer got the focus.
    pub fn focused(&self, surface: &Surface) {
        let begins = self.0.begins.take();
        if !self.options().composer {
            // I, A and gi say where writing goes on. For i and a that is where the caret is.
            if let Some(place @ (Place::Start | Place::End)) = begins {
                let field = surface.read();
                let mut vim = Vim::new(&field.text, field.end, Mode::Normal);
                vim.enter_insert(place, None);
                surface.write(&caret_in(&vim));
            }
            return;
        }
        let mut vim = self.state_of(surface);
        let mode = vim.mode();
        if let Some(place) = begins {
            vim.enter_insert(place, None);
        }
        if begins.is_some() && mode == Mode::Insert {
            surface.write(&caret_in(&vim));
        }
        self.keep(surface, mode, vim, true);
    }

    /// The user clicked into a composer or selected something in it.
    pub fn clicked(&self, surface: &Surface) {
        if !self.options().composer {
            return;
        }
        let vim = self.state_of(surface);
        if vim.mode() != Mode::Insert {
            self.keep(surface, vim.mode(), vim, true);
        }
    }

    /// An input method begins to put something together. It would replace the character under the
    /// block, so typing begins before it.
    pub fn composing(&self, surface: &Surface) {
        if !self.options().composer {
            return;
        }
        let mut vim = self.state_of(surface);
        let mode = vim.mode();
        if mode != Mode::Insert {
            self.0.keys.borrow().composer.reset();
            vim.enter_insert(Place::Cursor, Some(vec!["i".to_owned()]));
            self.keep(surface, mode, vim, true);
        }
    }

    /// Leaves every field as it would be without this.
    pub(crate) fn release(&self) {
        let states = self.0.states.take();
        for (id, surface) in self.0.surfaces.take() {
            surface.set_suggestions_enabled(true);
            if states
                .get(&id)
                .is_some_and(|vim| vim.mode() != Mode::Insert)
            {
                let field = surface.read();
                surface.write(&TextSelection {
                    end: field.start,
                    ..field
                });
            }
        }
        self.0.changed.emit(&());
    }

    /// The settings changed.
    pub(crate) fn follow_settings(&self) {
        if self.options().composer {
            self.0.changed.emit(&());
        } else {
            self.release();
        }
    }

    pub(crate) fn stop(&self) {
        self.0.keys.borrow().reset();
        self.0.queue.borrow_mut().clear();
        self.release();
    }

    fn options(&self) -> Options {
        let settings = &self.0.host.settings;
        Options {
            navigation: settings.flag("navigation"),
            composer: settings.flag("composer"),
            start: if settings.flag("startInInsert") {
                Mode::Insert
            } else {
                Mode::Normal
            },
            leader: settings.choice("leader"),
        }
    }

    // Keys of the app

    fn on_nav_key(&self, token: &str, press: &KeyPress) -> bool {
        let is_pending = self.0.keys.borrow().messages.is_pending();
        if token == "<Esc>" {
            self.0.keys.borrow().messages.reset();
            return is_pending;
        }
        // A letter that means nothing does nothing: else it would be written into the composer.
        // Space stays the button's or the list's.
        self.feed(|keys| &keys.messages, token) || (is_letter(token, press) && token != " ")
    }

    fn on_other_key(&self, token: &str) -> bool {
        if token != "<Esc>" {
            return self.feed(|keys| &keys.others, token);
        }
        if self.0.keys.borrow().others.is_pending() {
            self.0.keys.borrow().others.reset();
        } else {
            self.focus_messages();
        }
        true
    }

    /// Without an open chat there are none, and nothing gets the focus: that is where the keys of
    /// the app work, too.
    fn focus_messages(&self) {
        let messages = self.0.commands.get(navigation::FOCUS_MESSAGES);
        if messages.is_some_and(|command| command.is_enabled()) {
            self.0.execute(navigation::FOCUS_MESSAGES);
        } else {
            self.0.lets_go.emit(&());
        }
    }

    /// Whether these keys have a use for this one. What it completes is done.
    fn feed(&self, which: fn(&Sequencers) -> &KeySequencer<Does>, token: &str) -> bool {
        let fed = which(&self.0.keys.borrow()).feed(token);
        let is_taken = fed.is_taken();
        // After the keys are free again: it may lead to more of them.
        if let Fed::Matched(does, count) = fed {
            self.does(does, count);
        }
        is_taken
    }

    fn does(&self, does: Does, count: Option<u32>) {
        let into = |command, place| {
            self.0.begins.set(Some(place));
            self.0.execute(command);
            self.0.begins.set(None);
        };
        match does {
            Does::Run(command) => self.run(command, count.unwrap_or(1).max(1)),
            Does::Insert(place) => into(navigation::FOCUS_COMPOSER, place),
            Does::RunIntoInsert(command) => into(command, Place::Cursor),
            Does::ToggleNotifications => {
                self.0.execute(TOGGLE_NOTIFICATIONS);
                let is_on = {
                    let settings = self.0.host.stores.settings.get();
                    settings.notifications.enabled
                };
                let now = if is_on { "on" } else { "off" };
                self.0.host.toast(format!("Desktop notifications {now}"));
            }
        }
    }

    fn run(&self, command: &'static str, times: u32) {
        if times == 1 && !self.0.is_busy.get() {
            self.0.execute(command);
            return;
        }
        self.0.queue.borrow_mut().push_back((command, times));
        if self.0.is_busy.replace(true) {
            return;
        }
        let this = Rc::downgrade(&self.0);
        let work = async move {
            while let Some(inner) = this.upgrade() {
                let Some((command, times)) = inner.queue.borrow_mut().pop_front() else {
                    inner.is_busy.set(false);
                    return;
                };
                let commands = inner.commands.clone();
                drop(inner);
                for _ in 0..times {
                    // One that can't be run or failed ends its repetition.
                    if this.strong_count() == 0 || !commands.execute(command).await {
                        break;
                    }
                }
            }
        };
        self.0.runtime.spawn(work).detach();
    }

    /// Without the keys of the app, a letter typed elsewhere goes into the composer. In Normal
    /// mode it would be a command there, so typing begins, after what is there.
    fn arm_for_letter(&self, token: &str, press: &KeyPress, start: Mode) {
        if token == " " || !is_letter(token, press) {
            return;
        }
        let selected = self.0.host.stores.ui.get().selected().cloned();
        let Some(chat) = selected.as_ref().map(ConversationId::as_str) else {
            return;
        };
        let mode = self.0.states.borrow().get(chat).map_or(start, Vim::mode);
        if mode == Mode::Insert {
            return;
        }
        self.0.begins.set(Some(Place::End));
        // The composer gets the focus with this same key, or not at all.
        let this = Rc::downgrade(&self.0);
        let forgets = self.0.runtime.after(Duration::ZERO, move || {
            if let Some(this) = this.upgrade() {
                this.begins.set(None);
            }
        });
        self.0.forgets.replace(Some(forgets));
    }

    // The text of a composer

    fn state_of(&self, surface: &Surface) -> Vim {
        let id = surface.id();
        let field = surface.read();
        let state = self.0.states.borrow().get(&id).cloned();
        self.0.surfaces.borrow_mut().insert(id, Rc::clone(surface));
        match state {
            Some(mut vim) => {
                vim.sync(&field.text, field.start, field.end);
                vim
            }
            None => Vim::new(&field.text, field.end, self.options().start),
        }
    }

    fn on_composer_key(&self, token: &str, press: &KeyPress, surface: &Surface) -> bool {
        let mut vim = self.state_of(surface);
        let options = self.options();
        let mode = vim.mode();
        let is_normal = mode == Mode::Normal;
        if is_normal && self.0.keys.borrow().composer.is_pending() {
            // Part of a binding of the app, such as "]u".
            self.keep(surface, mode, vim, false);
            if token == "<Esc>" {
                self.0.keys.borrow().composer.reset();
            } else {
                self.feed(|keys| &keys.composer, token);
            }
            return true;
        }
        // As the leader these no longer repeat a search in the line, unless they are part of a
        // command.
        let is_leader = matches!(token, ";" | ",") && token == options.leader;
        let is_free = is_normal && vim.pending().is_empty();
        if is_free && is_leader && options.navigation && self.feed(|keys| &keys.composer, token) {
            self.keep(surface, mode, vim, false);
            return true;
        }
        // Enter sends, whatever is set for Insert mode, so this is the other one.
        let is_new_line = is_normal && token == "<CR>" && press.shift;
        let fed = vim.feed(if is_new_line { "<S-CR>" } else { token });
        self.keep(surface, mode, vim, fed.is_taken);
        for effect in fed.effects {
            self.take_effect(surface, effect);
        }
        let mut is_taken = fed.is_taken;
        if is_normal && options.navigation {
            for token in fed.unknown {
                is_taken |= self.feed(|keys| &keys.composer, &token);
            }
        }
        is_taken
    }

    /// Shows in the field what became of its text, which was in this `mode`.
    fn keep(&self, surface: &Surface, mode: Mode, vim: Vim, writes: bool) {
        let next = if vim.mode() == Mode::Insert {
            (mode != Mode::Insert).then(|| caret_in(&vim))
        } else {
            let (start, end) = vim.selection();
            let text = vim.text().to_owned();
            let next = TextSelection { text, start, end };
            (next != surface.read()).then_some(next)
        };
        if let Some(next) = next.filter(|_| writes) {
            surface.write(&next);
        }
        surface.set_suggestions_enabled(vim.mode() == Mode::Insert);
        self.0.states.borrow_mut().insert(surface.id(), vim);
        self.0.changed.emit(&());
    }

    fn take_effect(&self, surface: &Surface, effect: Effect) {
        match effect {
            Effect::Submit => surface.submit(),
            Effect::Copy(text) => {
                surface.copy(&text);
                self.0
                    .host
                    .tell(ToastKind::Success, "Copied to clipboard".to_owned());
            }
            Effect::Escape => surface.leave(),
            Effect::Mode(_) => {}
        }
    }
}

impl KeyLayer for VimMode {
    fn on_key(&self, token: &str, press: &KeyPress, context: &KeyContext) -> bool {
        let options = self.options();
        if self.0.keys.borrow().leader != options.leader {
            let Inner {
                host,
                pending,
                changed,
                ..
            } = &*self.0;
            let keys = Sequencers::new(host, options.leader, pending, changed);
            let before = self.0.keys.replace(keys);
            before.reset();
        }
        if context.is_covered || (context.is_escape_taken && token == "<Esc>") {
            self.0.keys.borrow().reset();
            return false;
        }
        match &context.target {
            FocusTarget::Composer(surface) => {
                options.composer && self.on_composer_key(token, press, surface)
            }
            // Its own Escape comes first.
            FocusTarget::Input { escape_clears } => {
                let leaves = options.navigation && token == "<Esc>" && !escape_clears;
                if leaves {
                    self.focus_messages();
                }
                leaves
            }
            _ if !options.navigation => {
                if options.composer {
                    self.arm_for_letter(token, press, options.start);
                }
                false
            }
            FocusTarget::Nothing | FocusTarget::MessageList | FocusTarget::Message => {
                self.on_nav_key(token, press)
            }
            FocusTarget::Other => self.on_other_key(token),
        }
    }

    fn help(&self) -> Vec<KeyHelpGroup> {
        let options = self.options();
        help(options.leader, options.composer)
    }
}

impl Inner {
    /// It sees itself through, and reports its own failure.
    fn execute(&self, command: &str) {
        drop(self.commands.execute(command));
    }
}

impl Sequencers {
    fn new(
        host: &Host,
        leader: &'static str,
        pending: &Rc<RefCell<String>>,
        changed: &Emitter<()>,
    ) -> Self {
        let of = |fits: fn(&NavBinding) -> bool| {
            let bindings = BINDINGS.iter().filter(|binding| fits(binding));
            let bindings = bindings.map(|binding| Binding {
                keys: parse_key_sequence(binding.keys, leader),
                countable: binding.is_countable,
                action: binding.does,
            });
            let settings = host.settings.clone();
            let wait = move || Duration::from_secs_f64(settings.number("timeout") / 1000.0);
            let (pending, changed) = (Rc::clone(pending), changed.clone());
            let on_pending = move |typed: &str| {
                typed.clone_into(&mut pending.borrow_mut());
                changed.emit(&());
            };
            KeySequencer::new(host.runtime.clone(), bindings.collect(), wait, on_pending)
        };
        Self {
            leader,
            messages: of(|_| true),
            composer: of(|binding| binding.reach == Reach::Composer),
            others: of(|binding| binding.reach == Reach::Anywhere),
        }
    }

    fn reset(&self) {
        for keys in [&self.messages, &self.composer, &self.others] {
            keys.reset();
        }
    }
}

fn caret_in(vim: &Vim) -> TextSelection {
    TextSelection {
        text: vim.text().to_owned(),
        start: vim.cursor(),
        end: vim.cursor(),
    }
}

/// It would write something, where something can be written.
fn is_letter(token: &str, press: &KeyPress) -> bool {
    !press.ctrl && !press.alt && !press.meta && token.chars().count() == 1
}
