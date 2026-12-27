//! The picker of stickers: the installed packs, and the ones sent last.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Media, PackSticker, StickerPack};
use snowdrop_core::{Store, Task, data_url};
use snowdrop_domain::message::StickerContent;

/// How many stickers are in a row.
pub const STICKER_COLUMNS: usize = 4;

/// The packs as they were listed last: the picker shows them at once while it asks again. Cheap
/// to clone.
#[derive(Clone, Default)]
pub struct StickerShelf(Rc<RefCell<Option<Rc<[StickerPack]>>>>);

impl fmt::Debug for StickerShelf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StickerShelf").finish_non_exhaustive()
    }
}

impl StickerShelf {
    /// A pack was installed: the picker is not to open without it.
    pub fn forget(&self) {
        self.0.take();
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Packs {
    Loading,
    Failed,
    Here(Rc<[StickerPack]>),
}

/// Quiet about which.
impl fmt::Debug for Packs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Failed => "Failed",
            Self::Here(_) => "Here",
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum StickerTab {
    /// The ones the user sent last.
    Recent,
    /// A pack, by its id.
    Pack(String),
}

impl fmt::Debug for StickerTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Recent => "Recent",
            Self::Pack(_) => "Pack",
        })
    }
}

/// One to pick.
#[derive(Clone, PartialEq, Eq)]
pub struct StickerCell {
    pub sticker: StickerContent,
    /// Where it came with its pack.
    pub image: Option<Media>,
}

impl fmt::Debug for StickerCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StickerCell").finish_non_exhaustive()
    }
}

/// Where a key goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

/// Dropped, it no longer waits for the packs.
pub struct StickerPicker {
    pub packs: Store<Packs>,
    app: Rc<Snowdrop>,
    shelf: StickerShelf,
    chosen: RefCell<Option<StickerTab>>,
    /// The one the keys are on.
    at: Cell<usize>,
    loading: RefCell<Option<Task>>,
}

impl fmt::Debug for StickerPicker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StickerPicker").finish_non_exhaustive()
    }
}

impl StickerCell {
    pub fn of(pack: &StickerPack, sticker: &PackSticker) -> Self {
        Self {
            sticker: StickerContent {
                pack_id: pack.id.clone(),
                sticker_id: sticker.id,
                emoji: Some(sticker.emoji.clone()).filter(|emoji| !emoji.is_empty()),
                url: None,
                backup_attachment: None,
            },
            image: sticker.image.clone(),
        }
    }

    /// As it is sent. The picture goes along where nobody could ask for it later.
    pub fn picked(&self) -> StickerContent {
        StickerContent {
            url: self.image.as_ref().map(data_url::encode),
            ..self.sticker.clone()
        }
    }

    pub fn emoji(&self) -> &str {
        self.sticker.emoji.as_deref().unwrap_or_default()
    }
}

fn cells_of(pack: &StickerPack) -> impl Iterator<Item = StickerCell> {
    let cell = |sticker| StickerCell::of(pack, sticker);
    pack.stickers.iter().map(cell)
}

impl StickerPicker {
    pub fn new(app: &Rc<Snowdrop>, shelf: &StickerShelf) -> Self {
        let known = shelf.0.borrow().clone();
        let this = Self {
            packs: Store::new(known.map_or(Packs::Loading, Packs::Here)),
            app: Rc::clone(app),
            shelf: shelf.clone(),
            chosen: RefCell::default(),
            at: Cell::default(),
            loading: RefCell::default(),
        };
        this.ask();
        this
    }

    /// Asks again, after it failed.
    pub fn retry(&self) {
        self.packs.update(|packs| *packs = Packs::Loading);
        self.ask();
    }

    fn ask(&self) {
        let (app, packs) = (Rc::clone(&self.app), self.packs.clone());
        let last = self.shelf.clone();
        let work = async move {
            let listed = match app.app().backend.sticker_packs().await {
                Ok(listed) => {
                    let listed: Rc<[StickerPack]> = listed.into();
                    last.0.replace(Some(Rc::clone(&listed)));
                    Packs::Here(listed)
                }
                Err(error) => {
                    log::warn!("the sticker packs can't be listed: {:?}", error.kind);
                    Packs::Failed
                }
            };
            // The old ones are better than none.
            let has_some = matches!(*packs.get(), Packs::Here(_));
            if !(has_some && listed == Packs::Failed) && *packs.get() != listed {
                packs.update(|packs| *packs = listed);
            }
        };
        let task = self.app.app().runtime.spawn(work);
        self.loading.replace(Some(task));
    }

    fn here(&self) -> Rc<[StickerPack]> {
        match &*self.packs.get() {
            Packs::Here(packs) => Rc::clone(packs),
            Packs::Loading | Packs::Failed => Rc::default(),
        }
    }

    /// Without the ones whose pack is not installed any more.
    fn recent(&self) -> Vec<StickerCell> {
        let packs = self.here();
        let local = self.app.stores.local.get();
        let find = |pack_id: &str, sticker_id: u64| {
            let pack = packs.iter().find(|pack| pack.id == pack_id)?;
            cells_of(pack).find(|cell| u64::from(cell.sticker.sticker_id) == sticker_id)
        };
        let recent = local.recent_stickers().iter();
        recent
            .filter_map(|recent| find(&recent.pack_id, recent.sticker_id))
            .collect()
    }

    pub fn tabs(&self) -> Vec<StickerTab> {
        let packs = self.here();
        let packs = packs.iter().map(|pack| StickerTab::Pack(pack.id.clone()));
        std::iter::once(StickerTab::Recent).chain(packs).collect()
    }

    /// The one on show: what was sent last, unless that is nothing.
    pub fn tab(&self) -> StickerTab {
        let tabs = self.tabs();
        let chosen = self.chosen.borrow().clone();
        chosen.filter(|tab| tabs.contains(tab)).unwrap_or_else(|| {
            let first = usize::from(self.recent().is_empty());
            tabs.get(first).cloned().unwrap_or(StickerTab::Recent)
        })
    }

    fn pack(&self, tab: &StickerTab) -> Option<StickerPack> {
        let StickerTab::Pack(id) = tab else {
            return None;
        };
        self.here().iter().find(|pack| pack.id == *id).cloned()
    }

    fn cells_in(&self, tab: &StickerTab) -> Vec<StickerCell> {
        match self.pack(tab) {
            Some(pack) => cells_of(&pack).collect(),
            None => self.recent(),
        }
    }

    pub fn cells(&self) -> Vec<StickerCell> {
        self.cells_in(&self.tab())
    }

    /// The sticker that stands for a pack.
    pub fn cover(&self, tab: &StickerTab) -> Option<StickerCell> {
        let pack = self.pack(tab)?;
        Some(StickerCell::of(&pack, &pack.cover))
    }

    pub fn title(&self, tab: &StickerTab) -> String {
        match self.pack(tab) {
            None => "Recent".to_owned(),
            Some(pack) if pack.title.is_empty() => "Sticker pack".to_owned(),
            Some(pack) => pack.title,
        }
    }

    pub fn author(&self) -> Option<String> {
        let pack = self.pack(&self.tab())?;
        Some(pack.author).filter(|author| !author.is_empty())
    }

    // Where the keys are

    pub fn show(&self, tab: StickerTab) {
        self.chosen.replace(Some(tab));
        self.at.set(0);
    }

    /// The sticker the keys are on.
    pub fn at(&self) -> usize {
        self.at.get().min(self.cells().len().saturating_sub(1))
    }

    pub fn take(&self, at: usize) {
        self.at.set(at);
    }

    /// Goes to another sticker, and stays at the edges.
    pub fn go(&self, step: Step) {
        let Some(last) = self.cells().len().checked_sub(1) else {
            return;
        };
        let at = self.at();
        self.at.set(match step {
            Step::Left => at.saturating_sub(1),
            Step::Right => last.min(at + 1),
            Step::Up => at.checked_sub(STICKER_COLUMNS).unwrap_or(at),
            Step::Down => last.min(at + STICKER_COLUMNS),
            Step::First => 0,
            Step::Last => last,
        });
    }

    fn beside(&self, forward: bool) -> Option<StickerTab> {
        let tabs = self.tabs();
        let at = tabs.iter().position(|tab| *tab == self.tab())?;
        let next = if forward {
            Some(at + 1)
        } else {
            at.checked_sub(1)
        };
        tabs.get(next?).cloned()
    }

    /// Goes to the next pack or the one before, and there to the same place. Says whether there
    /// was one.
    pub fn turn(&self, forward: bool) -> bool {
        let Some(tab) = self.beside(forward) else {
            return false;
        };
        let at = self.at();
        self.show(tab);
        if at < self.cells().len() {
            self.at.set(at);
        }
        true
    }

    /// What the arrows do on the row of packs.
    pub fn go_to_tab(&self, step: Step) -> bool {
        let tab = match step {
            Step::Left => self.beside(false),
            Step::Right => self.beside(true),
            Step::First => self.tabs().first().cloned(),
            Step::Last => self.tabs().last().cloned(),
            Step::Up | Step::Down => return false,
        };
        if let Some(tab) = tab {
            self.show(tab);
        }
        true
    }
}
