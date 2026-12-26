use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use crate::runtime::{Runtime, Timer};

/// The highest count: "99999j" is 9999 times.
const MAX_COUNT: u32 = 9999;

#[derive(Clone, Debug)]
pub struct Binding<T> {
    /// Its keys, as [`super::parse_key_sequence`] gives them.
    pub keys: Vec<String>,
    /// Takes a count before it ("3j"). Otherwise one typed is ignored.
    pub countable: bool,
    pub action: T,
}

/// What came of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fed<T> {
    /// It completed a binding. The count is `None` if none was typed.
    Matched(T, Option<u32>),
    /// It is part of one, so far.
    Pending,
    /// It led nowhere, after keys that led somewhere: it is taken, as in Vim.
    Dropped,
    /// It is not for this sequencer.
    Unknown,
}

impl<T> Fed<T> {
    /// Whether the key goes no further.
    pub const fn is_taken(&self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

#[derive(Default)]
struct Typed {
    count: String,
    keys: Vec<String>,
    /// Drops what is typed when it runs out.
    timer: Option<Timer>,
}

impl Typed {
    fn is_empty(&self) -> bool {
        self.count.is_empty() && self.keys.is_empty()
    }

    fn text(&self) -> String {
        format!("{}{}", self.count, self.keys.concat())
    }
}

struct Inner<T> {
    runtime: Runtime,
    bindings: Vec<Binding<T>>,
    wait: Box<dyn Fn() -> Duration>,
    on_pending: Box<dyn Fn(&str)>,
    typed: RefCell<Typed>,
}

/// Turns keys into actions: a count, if any, then a binding's keys. An unfinished binding waits a
/// while for its next key and is then dropped.
pub struct KeySequencer<T>(Rc<Inner<T>>);

impl<T> fmt::Debug for KeySequencer<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeySequencer").finish_non_exhaustive()
    }
}

impl<T: Clone + 'static> KeySequencer<T> {
    /// `wait` is how long an unfinished binding waits, asked at every key; zero is forever.
    /// `on_pending` hears what is typed so far whenever that changes.
    pub fn new(
        runtime: Runtime,
        bindings: Vec<Binding<T>>,
        wait: impl Fn() -> Duration + 'static,
        on_pending: impl Fn(&str) + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            runtime,
            bindings,
            wait: Box::new(wait),
            on_pending: Box::new(on_pending),
            typed: RefCell::default(),
        }))
    }

    /// What is typed of an unfinished binding, such as "3g".
    pub fn pending(&self) -> String {
        self.0.typed.borrow().text()
    }

    pub fn is_pending(&self) -> bool {
        !self.0.typed.borrow().is_empty()
    }

    pub fn reset(&self) {
        self.0.reset();
    }

    pub fn feed(&self, token: &str) -> Fed<T> {
        let is_digit = token.len() == 1 && token.as_bytes()[0].is_ascii_digit();
        let keys = {
            let mut typed = self.0.typed.borrow_mut();
            typed.timer = None;
            // A first "0" is a key.
            if is_digit && typed.keys.is_empty() && (token != "0" || !typed.count.is_empty()) {
                typed.count.push_str(token);
                None
            } else {
                let mut keys = typed.keys.clone();
                keys.push(token.to_owned());
                Some(keys)
            }
        };
        let Some(keys) = keys else {
            self.arm();
            return Fed::Pending;
        };
        let bindings = &self.0.bindings;
        let is_part = |b: &Binding<T>| b.keys.len() > keys.len() && b.keys.starts_with(&keys);
        if bindings.iter().any(is_part) {
            self.0.typed.borrow_mut().keys = keys;
            self.arm();
            return Fed::Pending;
        }
        let was_pending = self.is_pending();
        let count = self.0.typed.borrow().count.clone();
        self.0.reset();
        match bindings.iter().find(|b| b.keys == keys) {
            Some(binding) => {
                let count = (binding.countable && !count.is_empty())
                    .then(|| count.parse().map_or(MAX_COUNT, |n: u32| n.min(MAX_COUNT)));
                Fed::Matched(binding.action.clone(), count)
            }
            None if was_pending => Fed::Dropped,
            None => Fed::Unknown,
        }
    }

    fn arm(&self) {
        (self.0.on_pending)(&self.pending());
        let wait = (self.0.wait)();
        if wait.is_zero() {
            return;
        }
        let inner = Rc::downgrade(&self.0);
        let timer = self.0.runtime.after(wait, move || {
            if let Some(inner) = inner.upgrade() {
                inner.reset();
            }
        });
        self.0.typed.borrow_mut().timer = Some(timer);
    }
}

impl<T> Inner<T> {
    fn reset(&self) {
        let dropped = self.typed.take();
        if !dropped.is_empty() {
            (self.on_pending)("");
        }
    }
}
