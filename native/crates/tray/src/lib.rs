//! The icon in the system tray, with the number of unread messages on it.
//!
//! On Linux the tray is asked for over D-Bus, without a library: the ready-made ones bring GTK 3,
//! which cannot be in one program with GTK 4. Other systems have no tray here yet.

mod badge;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod menu;

use std::fmt;

/// What the user asks for at the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// A click on it: the window, or away with it if it is in front.
    Toggle,
    Show,
    MarkAllRead,
    Quit,
}

/// The icon, until dropped.
pub struct Tray {
    #[cfg(target_os = "linux")]
    icon: linux::Icon,
}

impl fmt::Debug for Tray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tray")
            .field("is_there", &self.is_there())
            .finish()
    }
}

#[cfg(target_os = "linux")]
impl Tray {
    /// Puts the icon up as soon as there is a tray, and again whenever a new one comes. `tell` is
    /// called on another thread.
    pub fn start(tell: impl Fn(Wish) + Send + Sync + 'static) -> Self {
        Self {
            icon: linux::Icon::start(None, Box::new(tell)),
        }
    }

    /// Whether a tray shows the icon. Blocks for a moment while that is not known yet.
    pub fn is_there(&self) -> bool {
        self.icon.is_there()
    }

    pub fn set_unread(&self, count: u32) {
        self.icon.set_unread(count);
    }
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::unused_self, reason = "as where there is a tray")]
impl Tray {
    pub fn start(_: impl Fn(Wish) + Send + Sync + 'static) -> Self {
        Self {}
    }

    pub fn is_there(&self) -> bool {
        false
    }

    pub fn set_unread(&self, _: u32) {}
}
