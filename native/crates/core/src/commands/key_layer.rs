//! What sees a key before the shortcuts and before the widget with the focus. There is none
//! unless a plugin, such as Vim mode, adds one.

use std::fmt;
use std::rc::Rc;

use super::key_token::key_token;
use super::keybind::KeyPress;
use crate::emitter::Subscription;
use crate::list::{Entry, List};

/// The text of a field and what is selected, in UTF-16 units.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// What a field did with its own Escape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escaped {
    ReplyCancelled,
    ChatRead,
    Nothing,
}

/// A text field that a layer can edit.
pub trait TextSurface {
    /// The same for the same field: the composer has the id of its chat.
    fn id(&self) -> String;
    fn read(&self) -> TextSelection;
    /// Replaces text and selection as typing would, so that they can be undone.
    fn write(&self, next: &TextSelection);
    /// What Enter does in it.
    fn submit(&self);
    /// What Escape does in it.
    fn escape(&self) -> Escaped;
    /// Puts it on the clipboard.
    fn copy(&self, text: &str);
    /// Suggestions make sense only while text is being typed.
    fn set_suggestions_enabled(&self, enabled: bool);
}

/// What has the focus.
#[derive(Clone)]
pub enum FocusTarget {
    Nothing,
    MessageList,
    /// A message's row itself, not a button in it.
    Message,
    Composer(Rc<dyn TextSurface>),
    /// Another text field. `escape_clears`: it has something in it that its own Escape would
    /// clear first.
    Input {
        escape_clears: bool,
    },
    /// Any other control.
    Other,
}

impl fmt::Debug for FocusTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nothing => "Nothing",
            Self::MessageList => "MessageList",
            Self::Message => "Message",
            Self::Composer(_) => "Composer",
            Self::Input { .. } => "Input",
            Self::Other => "Other",
        })
    }
}

#[derive(Clone, Debug)]
pub struct KeyContext {
    pub target: FocusTarget,
    /// A dialog, menu or list of suggestions is open: the keyboard is its.
    pub is_covered: bool,
    /// Something on screen has its own use for Escape, such as cancelling an edit or a recording.
    pub is_escape_taken: bool,
    /// An input method is composing: the key is part of that.
    pub is_composing: bool,
}

/// A line of help. Other keys for the same come after a "|".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHelpItem {
    pub keys: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHelpGroup {
    pub title: String,
    pub items: Vec<KeyHelpItem>,
}

pub trait KeyLayer {
    /// Whether it takes the key, which then goes no further. `token` is the press as Vim writes
    /// it.
    fn on_key(&self, token: &str, press: &KeyPress, context: &KeyContext) -> bool;

    /// Shown among the keyboard shortcuts.
    fn help(&self) -> Vec<KeyHelpGroup> {
        Vec::new()
    }
}

/// Cheap to clone: the clones share their layers.
#[derive(Clone, Default)]
pub struct KeyLayers(List<Box<dyn KeyLayer>>);

impl fmt::Debug for KeyLayers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyLayers").finish_non_exhaustive()
    }
}

impl KeyLayers {
    /// Puts a layer on top until the answer is dropped.
    pub fn add(&self, layer: impl KeyLayer + 'static) -> Entry {
        self.0.add(Box::new(layer))
    }

    pub fn help(&self) -> Vec<KeyHelpGroup> {
        self.0.all().iter().flat_map(|layer| layer.help()).collect()
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.0.subscribe(listener)
    }

    /// Offers a key to the layers, the newest first. True: one took it.
    pub fn handle(&self, press: &KeyPress, context: &KeyContext) -> bool {
        if self.0.is_empty() || context.is_composing {
            return false;
        }
        let Some(token) = key_token(press) else {
            return false;
        };
        let layers = self.0.all();
        let mut newest_first = layers.iter().rev();
        newest_first.any(|layer| layer.on_key(&token, press, context))
    }
}
