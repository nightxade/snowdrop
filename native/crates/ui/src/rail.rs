//! The spaces down the side.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::graphene::Point;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::session::Session;
use snowdrop_core::stores::spaces::{FolderId, SpaceId};
use snowdrop_core::stores::ui::{Modal, Place};
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_view::dropped::{Landing, RailDrag};
use snowdrop_view::menu::folder_menu;
use snowdrop_view::{FolderTile, Marks, Rail as Model, SpaceTile, Tile};

use crate::boxed::{self, Unboxed};
use crate::context::Context;
use crate::drag::{Carried, in_window, on_drag};
use crate::icon::{self, Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::menu::{self, Menu};
use crate::parts::{Badge, hue_class, line, name, scrolling, set_expanded, set_label};
use crate::roving::{Roving, make_item};
use crate::sidebar::space_options;
use crate::style::Mark;

/// How many of its spaces a closed folder shows.
const PREVIEWED: usize = 4;

/// How the rest of the window gets at the tiles.
#[derive(Clone, Default)]
pub struct Handle(Rc<RefCell<Weak<Tiles>>>);

impl Handle {
    fn tiles(&self) -> Option<Rc<Tiles>> {
        self.0.borrow().upgrade()
    }

    pub fn contains(&self, widget: &gtk::Widget) -> bool {
        let tiles = self.tiles();
        tiles.is_some_and(|tiles| widget.is_ancestor(&tiles.roving))
    }

    /// Gives the focus to the tile of the open place.
    pub fn focus_open(&self) -> bool {
        let tiles = self.tiles();
        tiles.is_some_and(|tiles| tiles.roving.focus_tab_stop())
    }

    pub fn scroller(&self) -> Option<gtk::ScrolledWindow> {
        Some(self.tiles()?.scroller.clone())
    }

    /// Marks the tile a chat that is let go there falls on, and says which it is.
    pub fn show_drop(&self, at: Option<Point>) -> Option<Place> {
        self.tiles()?.show_drop(at)
    }
}

/// Home and the tiles below it.
struct Tiles {
    context: Context,
    scroller: gtk::ScrolledWindow,
    roving: Roving,
    home: Item,
    /// Around the tiles that can be moved.
    list: gtk::Box,
    shown: RefCell<Keyed<Key, Entry>>,
    /// The one that is dragged, and where it would land now.
    dragged: RefCell<Option<(RailDrag, Landing)>>,
}

pub struct Rail {
    pub root: gtk::Box,
    _watching: Vec<Subscription>,
}

impl Rail {
    pub fn new(context: &Context) -> Self {
        let home = Item::new("accent");
        home.show(&icon::Mark::new(26));
        home.on_click(context, |context| context.go_to(Place::Home));

        let separator = gtk::Box::builder()
            .css_classes(["rail-separator"])
            .accessible_role(gtk::AccessibleRole::Separator)
            .halign(gtk::Align::Center)
            .build();
        boxed::follow(&separator, |separator, is_boxed| {
            separator.set_halign(across(is_boxed));
        });
        let add = Item::new("quiet");
        add.show(&Icon::new(Shape::Plus, 22));
        add.sign.set_text("+");
        add.say("Create a space", Marks::default());
        add.on_click(context, |context| {
            let ui = &context.app.stores.ui;
            ui.update(|ui| ui.open_modal(Modal::CreateSpace { chats: Vec::new() }));
        });

        let tiles = vertical("");
        let list = vertical("rail-list");
        list.append(&home.root);
        list.append(&separator);
        list.append(&tiles);
        list.append(&add.root);
        let roving = Roving::new(&list);
        let scroller = scrolling()
            .child(&roving)
            .hscrollbar_policy(gtk::PolicyType::Never)
            // It scrolls, and shows no bar.
            .vscrollbar_policy(gtk::PolicyType::External)
            .vexpand(true)
            .build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Navigation)
            .hexpand(false)
            .build();
        root.hook("rail");
        name(&root, "Spaces");
        root.append(&boxed::title("spaces"));
        root.append(&scroller);
        let (dot, health) = health_dot(context);
        root.append(&dot);

        let tiles = Rc::new(Tiles {
            context: context.clone(),
            scroller,
            roving,
            home,
            list: tiles.clone(),
            shown: RefCell::new(Keyed::new(tiles)),
            dragged: RefCell::default(),
        });
        context.rail.0.replace(Rc::downgrade(&tiles));
        let drawing = context
            .overview
            .rail
            .watch(Model::clone, move |rail| tiles.draw(rail));
        Self {
            root,
            _watching: vec![drawing, health],
        }
    }
}

impl Tiles {
    fn draw(&self, rail: &Model) {
        self.home.say("Home", rail.home);
        self.home.select(rail.place == Place::Home);
        let models: Vec<_> = rail
            .tiles
            .iter()
            .map(|tile| Placed {
                tile,
                place: &rail.place,
            })
            .collect();
        let keys: Vec<_> = rail.tiles.iter().map(Key::of).collect();
        let is_same = {
            let shown = self.shown.borrow();
            shown.shown().iter().map(|(key, _)| key).eq(&keys)
        };
        if !is_same && self.dragged.borrow().is_some() {
            // The places are no longer what they were when it began.
            self.context.drag.cancel();
        }
        let mut shown = self.shown.borrow_mut();
        let focused = focused(shown.shown());
        shown.show(keys.into_iter().zip(&models), |model| {
            Entry::new(&self.context, model.tile)
        });
        if let Some((drag, landing)) = &*self.dragged.borrow() {
            shown.arrange(&drag.order(*landing));
        }
        let selected = shown.shown().iter().find_map(|(_, entry)| entry.selected());
        let stop = selected.as_ref().unwrap_or(self.home.button.upcast_ref());
        self.roving.set_tab_stop(Some(stop));
        // A tile that opens, closes or changes folder is another widget, and has the focus on.
        // By now GTK may have put it anywhere.
        if let Some((id, button)) = focused
            && !button.is_focus()
        {
            match find(shown.shown(), &id) {
                Some(button) => button.grab_focus(),
                None => self.roving.focus_tab_stop(),
            };
        }
    }

    fn show_drop(&self, at: Option<Point>) -> Option<Place> {
        let is_at = |widget: &gtk::Button| {
            let place = at.and_then(|at| Some((in_window(widget)?, at)));
            place.is_some_and(|(place, at)| place.contains_point(&at))
        };
        let shown = self.shown.borrow();
        let buttons = shown.shown().iter();
        let buttons = buttons.flat_map(|(key, entry)| entry.buttons(key));
        let spaces = buttons.filter_map(|(id, button)| match id {
            Id::Space(id) => Some((Place::Space(id), button)),
            Id::Folder(_) => None,
        });
        let mut found = None;
        for (place, button) in spaces.chain([(Place::Home, self.home.button.clone())]) {
            let is_here = found.is_none() && is_at(&button);
            button.mark("drop", is_here);
            if is_here {
                found = Some(place);
            }
        }
        found
    }

    /// Shows the tiles as they are when the dragged one lands there.
    fn show_landing(&self, landing: Landing) {
        let mut dragged = self.dragged.borrow_mut();
        let Some((drag, now)) = dragged.as_mut().filter(|(_, now)| *now != landing) else {
            return;
        };
        *now = landing;
        let shown = self.shown.borrow();
        shown.arrange(&drag.order(landing));
        for (at, (_, entry)) in shown.shown().iter().enumerate() {
            entry.button().mark("drop", landing == Landing::In(at));
        }
    }
}

/// A space or a folder that is dragged along the rail.
struct CarriedTile {
    tiles: Rc<Tiles>,
    root: gtk::Widget,
    /// Where the pointer took it, among the tiles.
    from: Cell<Option<f32>>,
}

/// Lets a tile be dragged by its button.
fn moves(context: &Context, button: &gtk::Button, root: &impl IsA<gtk::Widget>) {
    let root = root.upcast_ref::<gtk::Widget>().downgrade();
    on_drag(button, context, move |context| {
        let (tiles, root) = (context.rail.tiles()?, root.upgrade()?);
        let drag = {
            let shown = tiles.shown.borrow();
            let from = shown.roots().iter().position(|tile| *tile == root)?;
            let spots = shown.roots().iter().map(|tile| {
                let place = tile.compute_bounds(&tiles.list).unwrap_or_default();
                (place.y().into(), place.height().into())
            });
            let is_space = matches!(shown.shown()[from].1, Entry::Space(_));
            (
                RailDrag::new(spots.collect(), from, is_space),
                Landing::At(from),
            )
        };
        tiles.dragged.replace(Some(drag));
        Some(Rc::new(CarriedTile {
            tiles,
            root,
            from: Cell::default(),
        }))
    });
}

impl Carried for CarriedTile {
    fn shown(&self) -> gtk::Widget {
        self.root.clone()
    }

    fn is_upright(&self) -> bool {
        true
    }

    fn scrolls(&self) -> Vec<gtk::ScrolledWindow> {
        vec![self.tiles.scroller.clone()]
    }

    fn over(&self, at: Point) {
        // The picture was taken: its place is left free.
        self.root.mark("dragging", true);
        let root = self.root.root();
        let Some(at) = root.and_then(|root| root.compute_point(&self.tiles.list, &at)) else {
            return;
        };
        let landing = {
            let dragged = self.tiles.dragged.borrow();
            let from = self.from.get().unwrap_or(at.y());
            self.from.set(Some(from));
            let by = f64::from(at.y() - from);
            dragged.as_ref().map(|(drag, _)| drag.moved(by))
        };
        if let Some(landing) = landing {
            self.tiles.show_landing(landing);
        }
    }

    fn end(&self, dropped: Option<Point>) {
        self.root.mark("dragging", false);
        let dragged = self.tiles.dragged.take();
        let Some((drag, landing)) = dragged else {
            return;
        };
        let action = {
            let shown = self.tiles.shown.borrow();
            for (_, entry) in shown.shown() {
                entry.button().mark("drop", false);
            }
            let order: Vec<_> = (0..shown.shown().len()).collect();
            shown.arrange(&order);
            let rail = self.tiles.context.overview.rail.get();
            dropped.and_then(|_| drag.land(landing, &rail.tiles))
        };
        if let Some(action) = action {
            self.tiles.context.act(&action);
        }
    }
}

/// A closed folder and an open one are different widgets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Space(SpaceId),
    Folder(FolderId, bool),
}

impl Key {
    fn of(tile: &Tile) -> Self {
        match tile {
            Tile::Space(space) => Self::Space(space.id.clone()),
            Tile::Folder(folder) => Self::Folder(folder.id.clone(), folder.collapsed),
        }
    }
}

/// What a tile stands for, wherever on the rail it is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Id {
    Space(SpaceId),
    Folder(FolderId),
}

fn focused(shown: &[(Key, Entry)]) -> Option<(Id, gtk::Button)> {
    let mut buttons = shown.iter().flat_map(|(key, entry)| entry.buttons(key));
    buttons.find(|(_, button)| button.is_focus())
}

fn find(shown: &[(Key, Entry)], id: &Id) -> Option<gtk::Button> {
    let mut buttons = shown.iter().flat_map(|(key, entry)| entry.buttons(key));
    let (_, button) = buttons.find(|(at, _)| at == id)?;
    Some(button)
}

/// A tile, and what is shown beside the rail.
struct Placed<'a, T> {
    tile: &'a T,
    place: &'a Place,
}

/// Something on the rail.
enum Entry {
    Space(SpaceItem),
    Closed(ClosedFolder),
    Open(Box<OpenFolder>),
}

impl Entry {
    fn new(context: &Context, tile: &Tile) -> Self {
        match tile {
            Tile::Space(space) => {
                let item = SpaceItem::new(context, space);
                moves(context, &item.0.button, &item.0.root);
                Self::Space(item)
            }
            Tile::Folder(folder) if folder.collapsed => {
                Self::Closed(ClosedFolder::new(context, folder))
            }
            Tile::Folder(folder) => Self::Open(Box::new(OpenFolder::new(context, folder))),
        }
    }

    fn button(&self) -> &gtk::Button {
        match self {
            Self::Space(space) => &space.0.button,
            Self::Closed(folder) => &folder.item.button,
            Self::Open(folder) => &folder.head.button,
        }
    }

    /// Its own button and those of the spaces in it.
    fn buttons(&self, key: &Key) -> Vec<(Id, gtk::Button)> {
        let (own, spaces) = match self {
            Self::Space(space) => (&space.0, Vec::new()),
            Self::Closed(folder) => (&folder.item, Vec::new()),
            Self::Open(folder) => {
                let spaces = folder.spaces.borrow();
                let spaces = spaces.shown().iter();
                let button = |(id, item): &(SpaceId, SpaceItem)| {
                    (Id::Space(id.clone()), item.0.button.clone())
                };
                (&folder.head, spaces.map(button).collect())
            }
        };
        let id = match key {
            Key::Space(id) => Id::Space(id.clone()),
            Key::Folder(id, _) => Id::Folder(id.clone()),
        };
        let mut buttons = vec![(id, own.button.clone())];
        buttons.extend(spaces);
        buttons
    }

    /// The button that stands for the open place, if it is in here.
    fn selected(&self) -> Option<gtk::Widget> {
        match self {
            Self::Space(space) => space.0.selected(),
            Self::Closed(folder) => folder.item.selected(),
            Self::Open(folder) => {
                let spaces = folder.spaces.borrow();
                spaces.shown().iter().find_map(|(_, s)| s.0.selected())
            }
        }
    }
}

impl Drawn<Placed<'_, Tile>> for Entry {
    fn root(&self) -> gtk::Widget {
        match self {
            Self::Space(space) => space.root(),
            Self::Closed(folder) => folder.item.root.clone().upcast(),
            Self::Open(folder) => folder.root.clone().upcast(),
        }
    }

    fn draw(&self, model: &Placed<'_, Tile>) {
        let place = model.place;
        match (self, model.tile) {
            (Self::Space(item), Tile::Space(tile)) => item.draw(&Placed { tile, place }),
            (Self::Closed(item), Tile::Folder(folder)) => item.draw(folder, place),
            (Self::Open(item), Tile::Folder(folder)) => item.draw(folder, place),
            // Its key says which it is.
            _ => {}
        }
    }
}

/// One tile with its marks. A tile keeps its shape: it fills with its colour on hover, has a ring
/// when it is selected and a pip at the edge when something in it is unread.
#[derive(Clone)]
struct Item {
    root: gtk::Overlay,
    button: gtk::Button,
    /// The face is in here.
    face: gtk::Box,
    /// In the boxed layout its name is in place of the face, after a sign for the open one.
    sign: gtk::Label,
    called: gtk::Label,
    pip: Rc<Unboxed>,
    badge: Rc<Badge>,
    selected: Rc<Cell<bool>>,
}

impl Item {
    fn new(tone: &str) -> Self {
        let button = gtk::Button::builder()
            .css_classes(["tile"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .build();
        make_item(&button);
        let face = gtk::Box::builder().halign(gtk::Align::Center).build();
        boxed::never(&face);
        let sign = gtk::Label::builder()
            .css_classes(["tile-mark"])
            .xalign(0.0)
            .build();
        let called = line("tile-name");
        let named = gtk::Box::builder()
            .css_classes(["tile-line"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        named.append(&sign);
        named.append(&called);
        boxed::only(&named);
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        inside.append(&face);
        inside.append(&named);
        button.set_child(Some(&inside));
        boxed::follow(&button, |button, is_boxed| {
            button.set_halign(across(is_boxed));
        });
        let pip = gtk::Box::builder()
            .css_classes(["pip"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        let badge = Badge::new();
        badge.root.set_can_target(false);
        boxed::follow(&badge.root, |badge, is_boxed| {
            badge.set_valign(if is_boxed {
                gtk::Align::Center
            } else {
                gtk::Align::End
            });
        });
        let root = gtk::Overlay::builder()
            .css_classes(["rail-item", tone])
            .child(&button)
            .build();
        root.add_overlay(&pip);
        root.add_overlay(&badge.root);
        Self {
            root,
            button,
            face,
            sign,
            called,
            pip: Rc::new(Unboxed::new(&pip)),
            badge: Rc::new(badge),
            selected: Rc::default(),
        }
    }

    fn on_click(&self, context: &Context, run: impl Fn(&Context) + 'static) {
        let context = context.clone();
        self.button.connect_clicked(move |_| run(&context));
    }

    /// What stands for it, in place of the one before.
    fn show(&self, face: &impl IsA<gtk::Widget>) {
        if let Some(before) = self.face.first_child() {
            self.face.remove(&before);
        }
        let face = face.as_ref();
        face.set_hexpand(true);
        self.face.append(face);
    }

    fn say(&self, label: &str, marks: Marks) {
        self.called.set_text(label);
        self.button.set_tooltip_text(Some(label));
        name(&self.button, &marks.label(label));
        self.root.mark("unread", marks.unread);
        self.pip.set_visible(marks.unread);
        self.root.mark("mentions", marks.mentions > 0);
        self.badge.set_count(marks.mentions);
    }

    fn select(&self, selected: bool) {
        self.selected.set(selected);
        if !self.root.has_css_class("quiet") {
            self.sign.set_text(if selected { "●" } else { "" });
        }
        self.root.mark("selected", selected);
        self.button.mark("selected", selected);
    }

    fn selected(&self) -> Option<gtk::Widget> {
        self.selected.get().then(|| self.button.clone().upcast())
    }
}

/// In the boxed layout each is as wide as the list.
fn across(is_boxed: bool) -> gtk::Align {
    if is_boxed {
        gtk::Align::Fill
    } else {
        gtk::Align::Center
    }
}

/// Gives `widget` and what is in it a colour of the palette, in place of the one before.
fn set_hue(widget: &impl IsA<gtk::Widget>, hue: Option<u8>) {
    let hue = hue.map(hue_class);
    for class in widget.css_classes() {
        if class.starts_with("hue-") {
            widget.remove_css_class(&class);
        }
    }
    if let Some(class) = hue {
        widget.add_css_class(&class);
    }
}

struct SpaceItem(Item);

impl SpaceItem {
    fn new(context: &Context, space: &SpaceTile) -> Self {
        let item = Item::new("hue");
        item.root.add_css_class("space");
        let id = space.id.clone();
        item.on_click(context, move |context| {
            context.go_to(Place::Space(id.clone()));
        });
        let id = space.id.clone();
        menu::on_right_click(&item.button, context, move |context| {
            space_options(context, &id)
        });
        Self(item)
    }
}

impl Drawn<Placed<'_, SpaceTile>> for SpaceItem {
    fn root(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn draw(&self, model: &Placed<'_, SpaceTile>) {
        let space = model.tile;
        self.0.say(&space.name, space.marks);
        self.0
            .select(matches!(model.place, Place::Space(id) if *id == space.id));
        set_hue(&self.0.root, Some(space.hue));
        let class = if space.emoji.is_some() {
            "emoji"
        } else {
            "initials"
        };
        let face = gtk::Label::builder()
            .label(space.face())
            .css_classes([class])
            .build();
        self.0.show(&face);
    }
}

fn toggles(context: &Context, item: &Item, folder: &FolderTile) {
    let id = folder.id.clone();
    item.on_click(context, move |context| {
        context.app.spaces.update(|s| s.toggle_folder(&id));
    });
    let (id, button) = (folder.id.clone(), item.button.downgrade());
    menu::on_right_click(&item.button, context, move |context| {
        let label = button.upgrade().and_then(|button| button.tooltip_text());
        Menu::new(
            format!("{} options", label.unwrap_or_default()),
            folder_menu(&context.app, &id),
        )
    });
    set_expanded(&item.button, !folder.collapsed);
}

/// One tile with a look at the first spaces in it.
struct ClosedFolder {
    item: Item,
}

impl ClosedFolder {
    fn new(context: &Context, folder: &FolderTile) -> Self {
        let item = Item::new("hue");
        toggles(context, &item, folder);
        moves(context, &item.button, &item.root);
        Self { item }
    }

    fn draw(&self, folder: &FolderTile, place: &Place) {
        let label = format!("{} folder, {} spaces", folder.name, folder.spaces.len());
        self.item.say(&label, folder.marks);
        self.item.select(folder.holds(place));
        set_hue(&self.item.root, folder.hue);
        let preview = vertical("folder-preview");
        preview.set_halign(gtk::Align::Center);
        preview.set_valign(gtk::Align::Center);
        let first = &folder.spaces[..folder.spaces.len().min(PREVIEWED)];
        for pair in first.chunks(2) {
            let row = gtk::Box::builder().css_classes(["folder-preview"]).build();
            for space in pair {
                let mini = gtk::Label::builder()
                    .label(space.small_face())
                    .css_classes(["mini"])
                    .build();
                set_hue(&mini, Some(space.hue));
                row.append(&mini);
            }
            preview.append(&row);
        }
        self.item.show(&preview);
    }
}

/// The folder's own tile and those of its spaces, held together by a bracket.
struct OpenFolder {
    root: gtk::Overlay,
    head: Item,
    spaces: RefCell<Keyed<SpaceId, SpaceItem>>,
    context: Context,
}

impl OpenFolder {
    fn new(context: &Context, folder: &FolderTile) -> Self {
        let head = Item::new("accent");
        head.root.add_css_class("folder-head");
        head.show(&Icon::new(Shape::FolderOpen, 22));
        toggles(context, &head, folder);
        let spaces = vertical("");
        let tiles = vertical("folder-open");
        tiles.append(&head.root);
        tiles.append(&spaces);
        let bracket = gtk::Box::builder()
            .css_classes(["folder-bracket"])
            .halign(gtk::Align::End)
            .can_target(false)
            .build();
        let root = gtk::Overlay::builder()
            .child(&tiles)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_overlay(&bracket);
        moves(context, &head.button, &root);
        Self {
            root,
            head,
            spaces: RefCell::new(Keyed::new(spaces)),
            context: context.clone(),
        }
    }

    fn draw(&self, folder: &FolderTile, place: &Place) {
        name(&self.root, &format!("{} folder", folder.name));
        // What is new shows on the spaces' own tiles.
        self.head.say(&folder.label(), Marks::default());
        set_hue(&self.root, folder.hue);
        if folder.hue.is_some() {
            self.root.add_css_class("tinted");
        } else {
            self.root.remove_css_class("tinted");
        }
        let models: Vec<_> = folder
            .spaces
            .iter()
            .map(|tile| Placed { tile, place })
            .collect();
        let keyed = models.iter().map(|model| (model.tile.id.clone(), model));
        let make = |model: &Placed<'_, SpaceTile>| SpaceItem::new(&self.context, model.tile);
        self.spaces.borrow_mut().show(keyed, make);
    }
}

fn vertical(class: &str) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if !class.is_empty() {
        column.add_css_class(class);
    }
    column
}

/// What the dot under the tiles says; there is none while all is well.
fn trouble(session: &Session) -> Option<ConnectionStatus> {
    match session.link() {
        ConnectionStatus::Online => None,
        // It has not tried yet.
        ConnectionStatus::Offline if !session.phase().is_synced() => None,
        status => Some(status),
    }
}

fn health_dot(context: &Context) -> (gtk::Button, Subscription) {
    let dot = gtk::Button::builder()
        .css_classes(["health-dot"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let with = context.clone();
    dot.connect_clicked(move |_| with.retry());
    let shown = dot.clone();
    let watching = context.app.stores.session.watch(trouble, move |trouble| {
        shown.set_visible(trouble.is_some());
        let (status, label) = match trouble {
            None => return,
            Some(ConnectionStatus::Connecting) => ("connecting", "Connecting…"),
            Some(ConnectionStatus::Error) => ("error", "Connection problem — click to retry"),
            Some(_) => ("offline", "Offline — click to retry"),
        };
        shown.mark_as("status", status);
        shown.set_sensitive(status != "connecting");
        set_label(&shown, label);
    });
    (dot, watching)
}
