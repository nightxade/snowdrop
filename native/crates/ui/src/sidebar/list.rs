//! The list of chats in its sections, or the archive.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::graphene::Point;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::spaces::CategoryId;
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::ConversationId;
use snowdrop_view::dropped::row_at;
use snowdrop_view::menu::category_menu;
use snowdrop_view::{ChatList, SectionId, ShownSection};

use super::anchor::Anchor;
use super::row::{Listed, Row, Variant};
use crate::context::Context;
use crate::drag::in_window;
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::menu::{self, Menu, Side};
use crate::parts::{
    empty_state, hover_button, icon_button, line, name, row, set_expanded, set_label,
};
use crate::roving::{Roving, make_item};
use crate::skeleton::{bar, face};
use crate::style::Mark;

const NOTHING_IN_HOME: &str = "Conversations appear here as soon as someone messages you.";
const NOTHING_IN_SPACE: &str = "Move a group here with right-click → Move to space.";
/// How wide the names are while the chats load, in percent of the row.
const COMING: [i32; 7] = [72, 55, 80, 62, 48, 70, 58];
const ABOUT_ARCHIVED: &str =
    "These chats are archived and will only appear in the list if new messages are received.";

/// A row is made anew where it looks different.
type RowKey = (Variant, ConversationId);
type Rows = Keyed<RowKey, Row>;

/// How the rest of the window gets at the list.
#[derive(Clone, Default)]
pub struct Handle(Rc<RefCell<Weak<Parts>>>);

impl Handle {
    /// The row of a chat has the focus.
    pub fn is_on_row(&self) -> bool {
        let parts = self.0.borrow().upgrade();
        parts.is_some_and(|parts| parts.focused_row().is_some())
    }

    /// The focus is in the list, or in what is above it.
    pub fn contains(&self, widget: &gtk::Widget) -> bool {
        let parts = self.0.borrow().upgrade();
        let pane = parts.and_then(|parts| {
            parts
                .roving
                .ancestor(gtk::ScrolledWindow::static_type())?
                .parent()
        });
        pane.is_some_and(|pane| widget.is_ancestor(&pane))
    }

    /// Gives the row of a chat the focus, if there is one.
    pub fn focus_row(&self, chat: &ConversationId) -> bool {
        let parts = self.0.borrow().upgrade();
        parts.is_some_and(|parts| parts.row_of(chat).is_some_and(|row| row.grab_focus()))
    }

    /// The open chat is gone: gives the focus to the row beside where its own was.
    pub fn focus_beside_gone(&self) -> bool {
        let parts = self.0.borrow().upgrade();
        parts.is_some_and(|parts| {
            let open = parts.open.borrow();
            let mut beside = open.iter().flat_map(Spot::neighbours);
            let row = beside.find_map(|chat| parts.row_of(chat));
            row.is_some_and(|row| row.grab_focus())
        })
    }

    /// Gives the focus to what Tab comes to.
    pub fn focus_list(&self) -> bool {
        let parts = self.0.borrow().upgrade();
        parts.is_some_and(|parts| parts.roving.focus_tab_stop())
    }

    pub fn scroller(&self) -> Option<gtk::ScrolledWindow> {
        let parts = self.0.borrow().upgrade()?;
        Some(parts.scroller.clone())
    }

    /// Shows where a chat that is let go there lands, if it does in the list.
    pub fn show_drop(&self, at: Option<Point>) -> Option<Landing> {
        self.0.borrow().upgrade()?.show_drop(at)
    }
}

/// A place in a category.
pub struct Landing {
    pub category: CategoryId,
    /// The chats it shows, which are not all of them while it is closed,
    pub shown: Vec<ConversationId>,
    /// and the one of these it comes before.
    pub at: usize,
}

pub fn list(context: &Context) -> (gtk::ScrolledWindow, Subscription) {
    let parts = Rc::new(Parts::new(context));
    context.chats.0.replace(Rc::downgrade(&parts));
    let scroller = parts.scroller.clone();
    let watching = context.overview.chats.watch(ChatList::clone, move |chats| {
        parts.show(chats);
    });
    (scroller, watching)
}

/// What the user opened and closed.
type Arranged = (Place, bool, Vec<bool>);

pub struct Parts {
    context: Context,
    scroller: gtk::ScrolledWindow,
    anchor: Anchor<Arranged>,
    /// Until the chats are known.
    coming: gtk::Box,
    roving: Roving,
    /// Everything but the archive.
    chats: gtk::Box,
    empty: gtk::Box,
    nothing_home: gtk::Box,
    nothing_space: gtk::Box,
    sections: RefCell<Keyed<(Place, SectionId), Section>>,
    entry: gtk::Button,
    count: gtk::Label,
    archive: Archive,
    /// Where a dragged chat will land.
    drop_line: gtk::Box,
    /// The archive opened or closed: the keyboard goes with it.
    move_focus: Rc<Cell<bool>>,
    /// Where the open chat is, or was before it went.
    open: RefCell<Option<Spot>>,
}

struct Archive {
    root: gtk::Box,
    back: gtk::Button,
    hint: gtk::Label,
    rows: RefCell<Rows>,
    empty: gtk::Box,
}

impl Parts {
    fn new(context: &Context) -> Self {
        let move_focus: Rc<Cell<bool>> = Rc::default();
        let nothing_home = empty_state(Shape::Inbox, "Nothing here yet", NOTHING_IN_HOME);
        let nothing_space = empty_state(Shape::Inbox, "Nothing here yet", NOTHING_IN_SPACE);
        let empty = vertical();
        empty.append(&nothing_home);
        empty.append(&nothing_space);
        let sections = vertical();
        let count = gtk::Label::builder().css_classes(["count"]).build();
        let label = line("label");
        label.set_text("Archived chats");
        let entry = gtk::Button::builder()
            .css_classes(["archive-entry"])
            .child(&row(&[
                Icon::new(Shape::Archive, 16).upcast_ref(),
                label.upcast_ref(),
                count.upcast_ref(),
                Icon::new(Shape::ChevronRight, 14).upcast_ref(),
            ]))
            .build();
        make_item(&entry);
        let (with, moving) = (context.clone(), Rc::clone(&move_focus));
        entry.connect_clicked(move |_| {
            moving.set(true);
            let ui = &with.app.stores.ui;
            ui.update(|ui| {
                let here = ui.place().clone();
                ui.set_archive_open_in(Some(here));
            });
        });
        let chats = vertical();
        chats.append(&empty);
        chats.append(&sections);
        chats.append(&entry);
        let archive = Archive::new(context, &move_focus);
        let all = vertical();
        all.add_css_class("chat-list");
        all.append(&chats);
        all.append(&archive.root);
        let (roving, coming) = (Roving::new(&all), coming());
        roving.set_visible(false);
        let either = vertical();
        either.append(&coming);
        either.append(&roving);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&either)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        scroller.hook("conversation-list");
        Self {
            context: context.clone(),
            scroller,
            anchor: Anchor::new(),
            coming,
            roving,
            chats,
            empty,
            nothing_home,
            nothing_space,
            sections: RefCell::new(Keyed::new(sections)),
            entry,
            count,
            archive,
            drop_line: gtk::Box::builder().css_classes(["drop-line"]).build(),
            move_focus,
            open: RefCell::default(),
        }
    }

    fn show(&self, chats: &ChatList) {
        let left = self.focused_row();
        let closed = chats.sections.iter().map(|section| section.collapsed);
        let arranged = (
            chats.place.clone(),
            chats.archive.is_some(),
            closed.collect(),
        );
        let seen = self.anchor.look(&self.scroller, arranged, || self.spans());
        let home = chats.place == Place::Home;
        let variant = if home {
            Variant::Home
        } else {
            Variant::Channel
        };
        let busy = gtk::accessible::State::Busy(chats.busy);
        self.roving.update_state(&[busy]);
        let label = match (&chats.archive, home) {
            (Some(_), _) => "Archived chats",
            (None, true) => "Home conversations",
            (None, false) => "Space conversations",
        };
        name(&self.roving, label);
        self.roving.set_visible(chats.ready);
        self.coming.set_visible(!chats.ready);

        self.empty.set_visible(chats.is_empty());
        self.nothing_home.set_visible(home);
        self.nothing_space.set_visible(!home);
        let models: Vec<_> = chats
            .sections
            .iter()
            .map(|section| ListedSection {
                section,
                place: &chats.place,
                selected: chats.selected.as_ref(),
                variant,
            })
            .collect();
        self.sections.borrow_mut().show(
            models
                .iter()
                .map(|model| ((model.place.clone(), model.section.id.clone()), model)),
            |model| Section::new(&self.context, model),
        );
        self.entry.set_visible(chats.archived > 0);
        self.count.set_text(&chats.archived.to_string());
        name(&self.entry, &format!("Archived chats, {}", chats.archived));

        let in_archive = chats.archive.is_some();
        self.archive.show(&self.context, chats, variant);
        self.archive.root.set_visible(in_archive);
        self.chats.set_visible(!in_archive);

        self.roving.set_tab_stop(self.tab_stop(in_archive).as_ref());
        if let Some(seen) = seen {
            seen.keep(&self.scroller, &self.roving, || self.spans());
        }
        self.settle_focus(chats, left);
        if let Some(open) = self.spot(|row| row.selected.get()) {
            self.open.replace(Some(open));
        }
    }

    fn show_drop(&self, at: Option<Point>) -> Option<Landing> {
        let is_in = |widget: &gtk::Widget, at: Point| {
            in_window(widget).is_some_and(|place| place.contains_point(&at))
        };
        let at = at.filter(|at| is_in(self.scroller.upcast_ref(), *at));
        let sections = self.sections.borrow();
        let mut landing = None;
        for ((_, id), section) in sections.shown() {
            let here = match id {
                SectionId::Category(category) if landing.is_none() => at
                    .filter(|at| is_in(section.root.upcast_ref(), *at))
                    .map(|at| (category, at)),
                _ => None,
            };
            section.root.mark("drop-active", here.is_some());
            let invites = section.is_empty.get() && here.is_none();
            section.invitation.set_visible(invites);
            if let Some((category, at)) = here {
                landing = Some(section.landing(category, at, &self.drop_line));
            }
        }
        if landing.is_none() {
            self.drop_line.unparent();
        }
        landing
    }

    /// Where each row is in the list, from the top to the bottom.
    fn spans(&self) -> Vec<(ConversationId, (f64, f64))> {
        let mut spans = Vec::new();
        self.with_rows(|(_, chat), row| {
            let place = row.button.is_mapped().then_some(&row.button);
            let place = place.and_then(|button| button.compute_bounds(&self.roving));
            if let Some(place) = place {
                let top = f64::from(place.y());
                spans.push((chat.clone(), (top, top + f64::from(place.height()))));
            }
            None::<()>
        });
        spans
    }

    /// The open chat, or else the first row; the first heading when no row shows.
    fn tab_stop(&self, in_archive: bool) -> Option<gtk::Widget> {
        if in_archive {
            let rows = self.archive.rows.borrow();
            let first = rows.shown().first();
            return first.map(|(_, row)| row.button.clone().upcast());
        }
        let sections = self.sections.borrow();
        let find = |wanted: fn(&Row) -> bool| {
            sections.shown().iter().find_map(|(_, section)| {
                let rows = section.rows.borrow();
                let row = rows.shown().iter().find(|(_, row)| wanted(row));
                row.map(|(_, row)| row.button.clone().upcast())
            })
        };
        find(|row| row.selected.get()).or_else(|| find(|_| true))
    }

    fn with_rows<T>(&self, mut look: impl FnMut(&RowKey, &Row) -> Option<T>) -> Option<T> {
        let sections = self.sections.borrow();
        let of_section = sections.shown().iter().find_map(|(_, section)| {
            let rows = section.rows.borrow();
            rows.shown().iter().find_map(|(key, row)| look(key, row))
        });
        of_section.or_else(|| {
            let rows = self.archive.rows.borrow();
            rows.shown().iter().find_map(|(key, row)| look(key, row))
        })
    }

    /// The row with the focus, among those shown.
    fn focused_row(&self) -> Option<Spot> {
        self.spot(|row| row.button.is_focus())
    }

    fn spot(&self, is_it: impl Fn(&Row) -> bool) -> Option<Spot> {
        let (mut order, mut at) = (Vec::new(), None);
        self.with_rows(|(_, chat), row| {
            if row.button.is_mapped() {
                if is_it(row) {
                    at = Some(order.len());
                }
                order.push(chat.clone());
            }
            None::<()>
        });
        Some(Spot { at: at?, order })
    }

    /// The row of a chat, if it is shown.
    fn row_of(&self, chat: &ConversationId) -> Option<gtk::Button> {
        self.with_rows(|(_, id), row| {
            let is_it = id == chat && row.button.is_mapped();
            is_it.then(|| row.button.clone())
        })
    }

    /// After a change the focus is never left on something that is gone.
    fn settle_focus(&self, chats: &ChatList, left: Option<Spot>) {
        if self.move_focus.replace(false) {
            if chats.archive.is_some() {
                self.archive.back.grab_focus();
            } else if !(self.entry.is_visible() && self.entry.grab_focus()) {
                self.roving.focus_tab_stop();
            }
            return;
        }
        let Some(left) = left else { return };
        let shown: Vec<&ConversationId> = chats.order().collect();
        if shown.contains(&left.chat()) {
            // Under another heading it is another widget.
            if let Some(row) = self.row_of(left.chat()) {
                row.grab_focus();
            }
            return;
        }
        let next = left
            .neighbours()
            .find(|chat| shown.contains(chat))
            .and_then(|chat| self.row_of(chat));
        match next {
            Some(row) => {
                row.grab_focus();
            }
            None => {
                self.roving.focus_tab_stop();
            }
        }
    }
}

/// The place of a row among those that were shown.
struct Spot {
    order: Vec<ConversationId>,
    at: usize,
}

impl Spot {
    fn chat(&self) -> &ConversationId {
        &self.order[self.at]
    }

    /// The rows after it, nearest first, then those before it.
    fn neighbours(&self) -> impl Iterator<Item = &ConversationId> {
        let (before, after) = self.order.split_at(self.at);
        after.iter().skip(1).chain(before.iter().rev())
    }
}

impl Archive {
    fn new(context: &Context, move_focus: &Rc<Cell<bool>>) -> Self {
        let back = icon_button(Shape::ArrowLeft, "Back to conversations", "small");
        let (with, moving) = (context.clone(), Rc::clone(move_focus));
        back.connect_clicked(move |_| {
            moving.set(true);
            let ui = &with.app.stores.ui;
            ui.update(|ui| ui.set_archive_open_in(None));
        });
        let title = line("title");
        title.set_text("Archived chats");
        let header = gtk::Box::builder().css_classes(["archive-header"]).build();
        header.append(&back);
        header.append(&title);
        let hint = gtk::Label::builder()
            .css_classes(["archive-hint"])
            .label(ABOUT_ARCHIVED)
            .wrap(true)
            .max_width_chars(1)
            .xalign(0.0)
            .build();
        let empty = empty_state(
            Shape::Archive,
            "No archived chats",
            "Archive a chat from its menu to tuck it away here.",
        );
        let rows = vertical();
        let root = vertical();
        root.append(&header);
        root.append(&empty);
        root.append(&hint);
        root.append(&rows);
        Self {
            root,
            back,
            hint,
            rows: RefCell::new(Keyed::new(rows)),
            empty,
        }
    }

    fn show(&self, context: &Context, chats: &ChatList, variant: Variant) {
        let rows = chats.archive.as_deref().unwrap_or_default();
        self.empty.set_visible(rows.is_empty());
        self.hint.set_visible(!rows.is_empty());
        show_rows(&self.rows, context, rows, chats.selected.as_ref(), variant);
    }
}

struct ListedSection<'a> {
    section: &'a ShownSection,
    place: &'a Place,
    selected: Option<&'a ConversationId>,
    variant: Variant,
}

struct Section {
    context: Context,
    root: gtk::Box,
    toggle: gtk::Button,
    title: gtk::Label,
    list: gtk::Box,
    rows: RefCell<Rows>,
    /// It is an open category with nothing in it, and says what to do about that.
    is_empty: Cell<bool>,
    invitation: gtk::Label,
}

impl Section {
    fn new(context: &Context, model: &ListedSection<'_>) -> Self {
        let chevron = Icon::new(Shape::ChevronDown, 12);
        chevron.add_css_class("chevron");
        let title = line("title");
        let toggle = gtk::Button::builder()
            .css_classes(["section-toggle"])
            .child(&row(&[chevron.upcast_ref(), title.upcast_ref()]))
            .hexpand(true)
            .build();
        make_item(&toggle);
        let (with, place, id) = (
            context.clone(),
            model.place.clone(),
            model.section.id.clone(),
        );
        toggle.connect_clicked(move |_| {
            with.app.spaces.update(|spaces| match (&place, &id) {
                (_, SectionId::Home(section)) => spaces.toggle_home_section(*section),
                (Place::Space(space), SectionId::Category(category)) => {
                    spaces.toggle_category(space, category);
                }
                // Home has no categories.
                (Place::Home, SectionId::Category(_)) => {}
            });
        });
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        header.hook("section-header");
        header.append(&toggle);
        if let (Place::Space(space), SectionId::Category(category)) =
            (model.place, &model.section.id)
        {
            let (space, category) = (space.clone(), category.clone());
            let heading = title.clone();
            let options = move |context: &Context| {
                Menu::new(
                    format!("{} options", heading.text()),
                    category_menu(&context.app, &space, &category),
                )
            };
            menu::on_right_click(&toggle, context, options.clone());
            let more = hover_button(Shape::Ellipsis, "");
            more.add_css_class("section-more");
            menu::on_click(&more, context, Side::Bottom, options);
            header.append(&more);
            let shown = more.downgrade();
            title.connect_label_notify(move |title| {
                if let Some(more) = shown.upgrade() {
                    set_label(&more, &format!("{} options", title.text()));
                }
            });
        }
        let rows = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        let invitation = gtk::Label::builder()
            .css_classes(["empty-category"])
            .label("Drag conversations here, or use ⋯ → Move to category")
            .wrap(true)
            .max_width_chars(1)
            .justify(gtk::Justification::Center)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Region)
            .css_classes(["chat-section"])
            .build();
        root.append(&header);
        root.append(&rows);
        root.append(&invitation);
        Self {
            context: context.clone(),
            root,
            toggle,
            title,
            list: rows.clone(),
            rows: RefCell::new(Keyed::new(rows)),
            is_empty: Cell::default(),
            invitation,
        }
    }
}

impl Section {
    /// Where a chat let go at this height lands, with the line there.
    fn landing(&self, category: &CategoryId, at: Point, line: &gtk::Box) -> Landing {
        let rows = self.rows.borrow();
        let (mut shown, mut middles, mut roots) = (Vec::new(), Vec::new(), Vec::new());
        for ((_, chat), row) in rows.shown() {
            if let Some(place) = in_window(&row.button) {
                shown.push(chat.clone());
                middles.push(f64::from(place.center().y()));
                roots.push(row.root());
            }
        }
        let to = row_at(&middles, at.y().into());
        let above = to.checked_sub(1).and_then(|above| roots.get(above));
        if line.parent().as_ref() != Some(self.list.upcast_ref()) {
            line.unparent();
            self.list.insert_child_after(line, above);
        } else if line.prev_sibling().as_ref() != above {
            self.list.reorder_child_after(line, above);
        }
        Landing {
            category: category.clone(),
            shown,
            at: to,
        }
    }
}

impl Drawn<ListedSection<'_>> for Section {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, model: &ListedSection<'_>) {
        let section = model.section;
        name(&self.root, &section.title);
        self.title.set_text(&section.title);
        self.toggle.mark("collapsed", section.collapsed);
        set_expanded(&self.toggle, !section.collapsed);
        let empty = section.rows.is_empty() && !section.collapsed;
        self.is_empty
            .set(empty && model.variant == Variant::Channel);
        self.invitation.set_visible(self.is_empty.get());
        show_rows(
            &self.rows,
            &self.context,
            &section.rows,
            model.selected,
            model.variant,
        );
    }
}

fn show_rows(
    shown: &RefCell<Rows>,
    context: &Context,
    chats: &[snowdrop_view::ChatRow],
    selected: Option<&ConversationId>,
    variant: Variant,
) {
    let models: Vec<_> = chats
        .iter()
        .map(|chat| Listed {
            chat,
            selected: selected == Some(&chat.chat),
        })
        .collect();
    shown.borrow_mut().show(
        models
            .iter()
            .map(|model| ((variant, model.chat.chat.clone()), model)),
        |model| Row::new(context, model.chat, variant),
    );
}

fn coming() -> gtk::Box {
    let root = vertical();
    root.add_css_class("list-skeleton");
    root.hook("list-skeleton");
    root.update_state(&[gtk::accessible::State::Busy(true)]);
    name(&root, "Loading conversations");
    let heading = gtk::Box::builder()
        .css_classes(["skeleton", "heading"])
        .halign(gtk::Align::Start)
        .build();
    root.append(&heading);
    for width in COMING {
        let lines = vertical();
        lines.add_css_class("skeleton-lines");
        lines.set_hexpand(true);
        lines.set_valign(gtk::Align::Center);
        lines.append(&bar(width));
        let below = bar(width * 7 / 10);
        below.add_css_class("below");
        lines.append(&below);
        let row = gtk::Box::builder().css_classes(["skeleton-row"]).build();
        row.append(&face());
        row.append(&lines);
        root.append(&row);
    }
    root
}

fn vertical() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 0)
}
