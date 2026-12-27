//! The pack a sticker is from, which the user can install.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, StickerPack};
use snowdrop_core::{Store, Task};
use snowdrop_domain::message::StickerContent;

use crate::compose::StickerShelf;

/// What is known of the pack.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Pack {
    #[default]
    Loading,
    Failed,
    Here(Rc<StickerPack>),
}

/// Quiet about which.
impl fmt::Debug for Pack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Failed => "Failed",
            Self::Here(_) => "Here",
        })
    }
}

/// How far the user's wish to have it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Install {
    #[default]
    NotYet,
    Going,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackView {
    pub pack: Pack,
    install: Install,
    /// The backend can install packs.
    supported: bool,
}

/// The dialog. Dropped, it no longer waits; an installation that has begun goes on.
pub struct PackDialog {
    pub view: Store<PackView>,
    app: Rc<Snowdrop>,
    sticker: StickerContent,
    shelf: StickerShelf,
    loading: RefCell<Option<Task>>,
}

impl fmt::Debug for PackDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackDialog").finish_non_exhaustive()
    }
}

impl PackView {
    fn known(&self) -> Option<&StickerPack> {
        match &self.pack {
            Pack::Here(pack) => Some(pack),
            Pack::Loading | Pack::Failed => None,
        }
    }

    pub fn title(&self) -> &str {
        let title = self.known().map(|pack| pack.title.as_str());
        title
            .filter(|title| !title.is_empty())
            .unwrap_or("Sticker pack")
    }

    pub fn by(&self) -> Option<String> {
        let author = self.known().map(|pack| &pack.author);
        let author = author.filter(|author| !author.is_empty())?;
        Some(format!("By {author}"))
    }

    /// "12 stickers", once it is there.
    pub fn count(&self) -> Option<String> {
        Some(match self.known()?.stickers.len() {
            1 => "1 sticker".to_owned(),
            count => format!("{count} stickers"),
        })
    }

    pub fn is_installed(&self) -> bool {
        self.install == Install::Done || self.known().is_some_and(|pack| pack.installed)
    }

    pub fn has_failed(&self) -> bool {
        self.install == Install::Failed
    }

    pub fn can_install(&self) -> bool {
        self.supported && self.install != Install::Going && !self.is_installed()
    }

    /// What is said beside the button.
    pub fn status(&self) -> &'static str {
        match self.install {
            Install::Going => "Installing…",
            Install::Done => "Installed. It’s in your sticker picker.",
            Install::Failed => "Couldn’t install this pack. Check your connection and try again.",
            Install::NotYet if self.is_installed() => "This pack is in your sticker picker.",
            Install::NotYet if !self.supported => {
                "Installing from here needs a newer signal-cli. You can install it in the Signal \
                 app."
            }
            Install::NotYet => "Also adds the pack on your phone.",
        }
    }

    pub fn button(&self) -> &'static str {
        match self.install {
            _ if self.is_installed() => "Installed",
            Install::Going => "Installing…",
            Install::Failed => "Try again",
            Install::NotYet | Install::Done => "Install",
        }
    }
}

impl PackDialog {
    pub fn new(app: &Rc<Snowdrop>, sticker: &StickerContent, shelf: &StickerShelf) -> Self {
        let this = Self {
            view: Store::new(PackView {
                pack: Pack::Loading,
                install: Install::NotYet,
                supported: app.app().can(Feature::StickerPackInstall),
            }),
            app: Rc::clone(app),
            sticker: sticker.clone(),
            shelf: shelf.clone(),
            loading: RefCell::default(),
        };
        this.load();
        this
    }

    /// Asks for the pack, again if that failed.
    pub fn load(&self) {
        self.view.update(|view| view.pack = Pack::Loading);
        let (app, view) = (Rc::clone(&self.app), self.view.clone());
        let sticker = self.sticker.clone();
        let work = async move {
            let pack = app.app().backend.sticker_pack(&sticker).await;
            let pack = match pack {
                Ok(pack) => Pack::Here(Rc::new(pack)),
                Err(error) => {
                    log::warn!("a sticker pack can't be loaded: {:?}", error.kind);
                    Pack::Failed
                }
            };
            view.update(|view| view.pack = pack);
        };
        let task = self.app.app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }

    /// The phone gets it too.
    pub fn install(&self) {
        if !self.view.get().can_install() {
            return;
        }
        self.view.update(|view| view.install = Install::Going);
        let (app, view) = (Rc::clone(&self.app), self.view.clone());
        let (sticker, listed) = (self.sticker.clone(), self.shelf.clone());
        let work = async move {
            let installed = app.app().backend.install_sticker_pack(&sticker).await;
            let install = match installed {
                Ok(()) => {
                    listed.forget();
                    Install::Done
                }
                Err(error) => {
                    log::warn!("a sticker pack can't be installed: {:?}", error.kind);
                    Install::Failed
                }
            };
            view.update(|view| view.install = install);
        };
        self.app.app().runtime.spawn(work).detach();
    }
}
