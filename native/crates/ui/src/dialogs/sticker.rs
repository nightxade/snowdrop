//! The pack a sticker is from, which the user can install here.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gtk::accessible::State;
use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::{Media, PackSticker, StickerPack};
use snowdrop_domain::message::StickerContent;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_pictures::Room;
use snowdrop_view::dialog::{Pack, PackDialog, PackView};
use snowdrop_view::{Sticker, StickerPicture, StickerState, sticker_label};

use super::details::says;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::{empty_state, name};
use crate::picture::{Picture, SPARE};
use crate::plan::{Plan, Planned};
use crate::style::Mark;

const COLUMNS: i32 = 4;
/// The most a cell of the grid can be wide, in px of the design. It is as high as it is wide.
const CELL: u32 = 100;
/// The one that stands for the pack.
const COVER: u32 = 56;
/// How far out of view the pictures are fetched already.
const NEAR: f64 = 96.0;

pub struct PackDetails {
    context: Context,
    chat: ConversationId,
    message: MessageId,
    frame: Frame,
    pack: PackDialog,
    status: gtk::Label,
    install: gtk::Button,
    drawn: RefCell<Option<Pack>>,
    grid: RefCell<Option<Grid>>,
    watching: RefCell<Option<Subscription>>,
}

struct Grid {
    root: gtk::Box,
    _cover: Thumb,
    _thumbs: Rc<[Thumb]>,
}

/// One sticker of the pack, in a place that does not change its size.
struct Thumb(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    context: Context,
    sticker: Sticker,
    image: Option<Media>,
    side: u32,
    picture: Picture,
    source: RefCell<Option<StickerPicture>>,
    /// It was near enough to be seen.
    awake: Cell<bool>,
}

impl PackDetails {
    pub fn new(context: &Context, chat: &ConversationId, message: &MessageId) -> Option<Rc<Self>> {
        let sticker = context.app.message(chat, message)?.sticker.clone()?;
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.root.set_focusable(true);
        frame.body.hook("sticker-pack");
        frame.body.add_css_class("pack");
        let status = says("pack-status", "");
        status.set_hexpand(true);
        status.set_valign(gtk::Align::Center);
        let install = button("Install", Variant::Primary);
        frame.end_with(&[&install]);
        frame.footer.prepend(&status);
        let this = Rc::new(Self {
            context: context.clone(),
            chat: chat.clone(),
            message: message.clone(),
            frame,
            pack: PackDialog::new(&context.app, &sticker),
            status,
            install,
            drawn: RefCell::default(),
            grid: RefCell::default(),
            watching: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        this.install.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.pack.install();
            }
        });
        let with = Rc::downgrade(&this);
        let watching = this.pack.view.watch(PackView::clone, move |view| {
            if let Some(this) = with.upgrade() {
                this.draw(view);
            }
        });
        this.watching.replace(Some(watching));
        Some(this)
    }

    fn draw(self: &Rc<Self>, now: &PackView) {
        self.frame.say(now.title(), now.by().as_deref());
        let is_here = matches!(now.pack, Pack::Here(_));
        if self.drawn.borrow().as_ref() != Some(&now.pack) {
            self.fill(now);
            self.drawn.replace(Some(now.pack.clone()));
        }
        self.frame.show_footer(is_here);
        if self.status.text() != now.status() {
            self.status.set_text(now.status());
            self.status.mark("error", now.has_failed());
            if is_here {
                let priority = gtk::AccessibleAnnouncementPriority::Medium;
                self.status.announce(now.status(), priority);
            }
        }
        let icon = if now.is_installed() {
            Shape::Check
        } else {
            Shape::Download
        };
        let label = gtk::Label::new(Some(now.button()));
        let line = crate::parts::row(&[Icon::new(icon, 18).upcast_ref(), label.upcast_ref()]);
        self.install.set_child(Some(&line));
        name(&self.install, now.button());
        // Not disabled: it keeps the focus while it installs, and after.
        let closed = !now.can_install();
        self.install.mark("busy", closed);
        self.install.update_state(&[State::Disabled(closed)]);
        if is_here && self.frame.root.is_focus() {
            self.install.grab_focus();
        }
    }

    fn fill(self: &Rc<Self>, now: &PackView) {
        let body = &self.frame.body;
        while let Some(part) = body.first_child() {
            body.remove(&part);
        }
        self.grid.take();
        match &now.pack {
            Pack::Loading => {
                let loading = says("pack-status", "Loading sticker pack…");
                loading.set_accessible_role(gtk::AccessibleRole::Status);
                body.append(&loading);
            }
            Pack::Failed => {
                let state = empty_state(
                    Shape::Sticker,
                    "Couldn’t load this sticker pack",
                    "Check that Snowdrop is connected.",
                );
                state.set_vexpand(true);
                state.set_valign(gtk::Align::Center);
                let again = button("Try again", Variant::Secondary);
                again.add_css_class("small");
                again.set_halign(gtk::Align::Center);
                let this = Rc::downgrade(self);
                again.connect_clicked(move |_| {
                    if let Some(this) = this.upgrade() {
                        // The button goes, and the focus is not to go with it.
                        this.frame.root.grab_focus();
                        this.pack.load();
                    }
                });
                state.append(&again);
                body.append(&state);
            }
            Pack::Here(pack) => {
                let grid = Grid::new(&self.context, &self.chat, pack, now.count());
                body.append(&grid.root);
                self.grid.replace(Some(grid));
            }
        }
    }
}

impl Dialog for PackDetails {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.frame.root.clone().upcast()
    }

    fn refresh(&self) -> bool {
        let message = self.context.app.message(&self.chat, &self.message);
        message.is_some_and(|message| message.sticker.is_some())
    }
}

impl Grid {
    fn new(
        context: &Context,
        chat: &ConversationId,
        pack: &StickerPack,
        count: Option<String>,
    ) -> Self {
        let thumb = |sticker: &PackSticker, side| Thumb::new(context, chat, pack, sticker, side);
        let cover = thumb(&pack.cover, COVER);
        cover.0.wake();
        let count = says("pack-count", &count.unwrap_or_default());
        count.set_valign(gtk::Align::Center);
        count.set_wrap(false);
        let summary = gtk::Box::builder().css_classes(["pack-summary"]).build();
        summary.append(&cover.0.root);
        summary.append(&count);

        let grid = gtk::Grid::builder()
            .css_classes(["pack-grid"])
            .column_homogeneous(true)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        let thumbs: Vec<_> = pack.stickers.iter().map(|s| thumb(s, CELL)).collect();
        for (at, (thumb, sticker)) in (0..).zip(thumbs.iter().zip(&pack.stickers)) {
            let cell = &thumb.0.root;
            cell.set_halign(gtk::Align::Fill);
            cell.add_css_class("pack-cell");
            cell.set_accessible_role(gtk::AccessibleRole::ListItem);
            name(cell, &sticker_label(&sticker.emoji));
            grid.attach(cell, at % COLUMNS, at / COLUMNS, 1, 1);
        }
        let place = gtk::ScrolledWindow::builder()
            .child(&grid)
            .css_classes(["pack-view"])
            .hscrollbar_policy(gtk::PolicyType::Never)
            .focusable(true)
            .build();
        name(&place, "Stickers in this pack");
        let thumbs: Rc<[Thumb]> = thumbs.into();
        let wake = || {
            let (thumbs, near) = (Rc::downgrade(&thumbs), NEAR * context.scale());
            let grid = grid.downgrade();
            move |at: &gtk::Adjustment| {
                let (thumbs, grid, at) = (thumbs.clone(), grid.clone(), at.clone());
                // Once everything has its place.
                glib::idle_add_local_once(move || {
                    if let (Some(thumbs), Some(grid)) = (thumbs.upgrade(), grid.upgrade()) {
                        let seen = at.value() - near..at.value() + at.page_size() + near;
                        wake_those_in(&thumbs, &grid, &seen);
                    }
                });
            }
        };
        let at = place.vadjustment();
        at.connect_value_changed(wake());
        at.connect_changed(wake());

        let root = super::details::column("pack-body");
        root.append(&summary);
        root.append(&place);
        Self {
            root,
            _cover: cover,
            _thumbs: thumbs,
        }
    }
}

/// Fetches the pictures that are in `seen`, from the top of the grid.
fn wake_those_in(thumbs: &[Thumb], grid: &gtk::Grid, seen: &Range<f64>) {
    for thumb in thumbs.iter().filter(|thumb| !thumb.0.awake.get()) {
        let place = thumb.0.root.compute_bounds(grid);
        let is_near = place.is_some_and(|place| {
            let (top, high) = (f64::from(place.y()), f64::from(place.height()));
            high > 0.0 && top < seen.end && top + high > seen.start
        });
        if is_near {
            thumb.0.wake();
        }
    }
}

impl Thumb {
    fn new(
        context: &Context,
        chat: &ConversationId,
        pack: &StickerPack,
        sticker: &PackSticker,
        side: u32,
    ) -> Self {
        let (root, plan) = Planned::parent("pack-thumb");
        plan.set_plan(Plan::Alone(side, side), context.scale());
        let inner = Rc::new(Inner {
            root,
            context: context.clone(),
            sticker: Sticker {
                chat: chat.clone(),
                content: StickerContent {
                    pack_id: pack.id.clone(),
                    sticker_id: sticker.id,
                    emoji: Some(sticker.emoji.clone()),
                    url: None,
                    backup_attachment: None,
                },
                held: false,
            },
            image: sticker.image.clone(),
            side,
            picture: Picture::new(gtk::ContentFit::ScaleDown),
            source: RefCell::default(),
            awake: Cell::default(),
        });
        inner.put(&Icon::new(Shape::Sticker, 22));
        Self(inner)
    }
}

impl Inner {
    fn put(&self, part: &impl IsA<gtk::Widget>) {
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.root.append(part);
    }

    fn wake(self: &Rc<Self>) {
        self.awake.set(true);
        if let Some(image) = &self.image {
            self.show(image.clone());
            return;
        }
        let this = Rc::downgrade(self);
        let source = self.context.files.sticker(&self.sticker, move || {
            if let Some(this) = this.upgrade() {
                let state = this.source.borrow().as_ref().map(StickerPicture::state);
                match state {
                    Some(StickerState::Ready(media)) => this.show(media),
                    Some(StickerState::Missing) => this.fall_back(),
                    _ => {}
                }
            }
        });
        self.source.replace(Some(source));
    }

    fn show(self: &Rc<Self>, media: Media) {
        let this = Rc::downgrade(self);
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let room = Room::Within(self.side * screen, self.side * screen);
        self.picture.show(media, room, move |size| {
            if let Some(this) = this.upgrade() {
                match size {
                    Some(_) => this.put(&this.picture.root),
                    None => this.fall_back(),
                }
            }
        });
    }

    fn fall_back(&self) {
        if let Some(emoji) = self.sticker.emoji() {
            let emoji = gtk::Label::builder()
                .css_classes(["pack-emoji"])
                .label(emoji)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            self.put(&emoji);
        }
    }
}
