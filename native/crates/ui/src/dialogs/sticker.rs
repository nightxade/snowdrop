//! The pack a sticker is from, which the user can install here.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::StickerPack;
use snowdrop_domain::{ConversationId, MessageId};
use snowdrop_view::compose::StickerCell;
use snowdrop_view::dialog::{Pack, PackDialog, PackView};
use snowdrop_view::sticker_label;

use super::details::says;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::{empty_state, name};
use crate::style::Mark;
use crate::thumbs::{Thumb, wake_near};

const COLUMNS: i32 = 4;
/// The most a cell of the grid can be wide, in px of the design. It is as high as it is wide.
const CELL: u32 = 100;
/// The one that stands for the pack.
const COVER: u32 = 56;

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
            pack: PackDialog::new(&context.app, &sticker, &context.shelf),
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
        let thumb = |cell, side| Thumb::new(context, chat, cell, side);
        let cover = thumb(StickerCell::of(pack, &pack.cover), COVER);
        cover.wake();
        let count = says("pack-count", &count.unwrap_or_default());
        count.set_valign(gtk::Align::Center);
        count.set_wrap(false);
        let summary = gtk::Box::builder().css_classes(["pack-summary"]).build();
        summary.append(cover.root());
        summary.append(&count);

        let grid = gtk::Grid::builder()
            .css_classes(["pack-grid"])
            .column_homogeneous(true)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        let cells = pack.stickers.iter();
        let thumbs: Vec<_> = cells
            .map(|s| thumb(StickerCell::of(pack, s), CELL))
            .collect();
        for (at, (thumb, sticker)) in (0..).zip(thumbs.iter().zip(&pack.stickers)) {
            let cell = thumb.root();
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
        wake_near(&place, &grid, &thumbs, context.scale());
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
