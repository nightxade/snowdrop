//! What is offered above the field while its user types.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::{Property, Relation, State};
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::custom_emoji::image_of;
use snowdrop_pictures::Room;
use snowdrop_view::compose::{Kind, Offered, Suggestion, Writing};

use snowdrop_view::Portraits;

use crate::avatar::Avatar;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::layout::hide;
use crate::parts::{line, scrolling};
use crate::picture::{Picture, SPARE};
use crate::style::Mark;

/// Between the field and the suggestions, in px at 100%.
const GAP: f64 = 8.0;
/// The most of its height, in px at 100%.
const TALLEST: f64 = 300.0;
/// The picture of one's own emoji, in px of the design.
const OWN: u32 = 20;

pub struct Suggestions {
    context: Context,
    writing: Rc<Writing>,
    /// They open above it, as wide as it is.
    above: glib::WeakRef<gtk::Widget>,
    popover: gtk::Popover,
    panel: gtk::Box,
    title: gtk::Label,
    query: gtk::Label,
    scroller: gtk::ScrolledWindow,
    list: gtk::Box,
    drawn: RefCell<Option<Offered>>,
    pictures: RefCell<Vec<Picture>>,
    pick: Rc<dyn Fn(usize)>,
    /// Where the pointer was seen last: a list that appears under it is not pointed at.
    pointer: Rc<Cell<Option<(f32, f32)>>>,
}

impl Suggestions {
    pub fn new(
        context: &Context,
        writing: &Rc<Writing>,
        above: &gtk::Widget,
        pick: impl Fn(usize) + 'static,
    ) -> Self {
        let title = gtk::Label::new(None);
        let query = gtk::Label::builder().css_classes(["query"]).build();
        let heading = gtk::Box::builder()
            .css_classes(["suggestions-title", "line"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        heading.append(&title);
        heading.append(&query);
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["suggestions-list"])
            .accessible_role(gtk::AccessibleRole::ListBox)
            .build();
        let scroller = scrolling()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        let panel = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        panel.append(&heading);
        panel.append(&scroller);
        panel.append(&footer());
        // The field keeps the focus and the keys.
        let popover = gtk::Popover::builder()
            .css_classes(["suggestions"])
            .child(&panel)
            .has_arrow(false)
            .autohide(false)
            .can_focus(false)
            .position(gtk::PositionType::Top)
            .halign(gtk::Align::Start)
            .build();
        crate::cursor::follow(&popover);
        popover.hook("autocomplete");
        Self {
            context: context.clone(),
            writing: Rc::clone(writing),
            above: above.downgrade(),
            popover,
            panel,
            title,
            query,
            scroller,
            list,
            drawn: RefCell::default(),
            pictures: RefCell::default(),
            pick: Rc::new(pick),
            pointer: Rc::default(),
        }
    }

    /// Shows what is offered now, or nothing.
    pub fn draw(&self) {
        let offered = self.writing.offered();
        let Some(offered) = offered else {
            if self.drawn.take().is_some() {
                self.popover.popdown();
            }
            return;
        };
        let same = self
            .drawn
            .borrow()
            .as_ref()
            .is_some_and(|drawn| drawn.items == offered.items && drawn.query == offered.query);
        if !same {
            self.fill(&offered);
        }
        mark_active(&self.list, offered.active);
        if let Some(row) = nth(&self.list, offered.active)
            && let Some(view) = self.scroller.child().and_downcast::<gtk::Viewport>()
        {
            view.scroll_to(&row, None);
        }
        self.drawn.replace(Some(offered));
        self.place();
    }

    fn fill(&self, offered: &Offered) {
        self.title.set_text(offered.title());
        self.list
            .update_property(&[Property::Label(offered.title())]);
        self.query.set_visible(offered.kind == Kind::Emoji);
        self.query.set_text(&format!(":{}", offered.query));
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let mut pictures = Vec::new();
        for (at, item) in offered.items.iter().enumerate() {
            let (row, picture) = row(&self.context.portraits, item);
            pictures.extend(picture);
            self.follow_pointer(&row, at);
            self.list.append(&row);
        }
        self.pictures.replace(pictures);
    }

    fn follow_pointer(&self, row: &gtk::Box, at: usize) {
        let motion = gtk::EventControllerMotion::new();
        let (writing, list) = (Rc::clone(&self.writing), self.list.downgrade());
        let pointer = Rc::clone(&self.pointer);
        let popover = self.popover.downgrade();
        motion.connect_motion(move |motion, x, y| {
            let (Some(list), Some(popover)) = (list.upgrade(), popover.upgrade()) else {
                return;
            };
            #[allow(clippy::cast_possible_truncation, reason = "a place in a window")]
            let at_row = gtk::graphene::Point::new(x as f32, y as f32);
            let row = motion.widget();
            let place = row.and_then(|row| row.compute_point(&popover, &at_row));
            let place = place.map(|place| (place.x(), place.y()));
            let before = pointer.replace(place);
            if before.is_some() && before != place {
                writing.point_at(at);
                mark_active(&list, at);
            }
        });
        row.add_controller(motion);
        let press = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        let pick = Rc::clone(&self.pick);
        press.connect_pressed(move |press, _, _, _| {
            press.set_state(gtk::EventSequenceState::Claimed);
            // It takes the rows away, and with them this very gesture.
            let pick = Rc::clone(&pick);
            glib::idle_add_local_once(move || pick(at));
        });
        row.add_controller(press);
    }

    fn place(&self) {
        let Some(above) = self.above.upgrade() else {
            return;
        };
        let window = above.root().and_downcast::<gtk::Window>();
        let Some(shell) = window.and_then(|window| window.child()) else {
            return;
        };
        let Some(place) = above.compute_bounds(&shell) else {
            return;
        };
        let is_open = self.popover.parent().is_some();
        if !is_open {
            self.pointer.take();
            self.popover.set_parent(&shell);
        }
        #[allow(clippy::cast_possible_truncation, reason = "a place in a window")]
        let px = |at: f64| at.round() as i32;
        let scale = self.context.scale();
        let gap = px(GAP * scale);
        self.panel.set_width_request(px(place.width().into()));
        let room = f64::from(place.y()) - 3.0 * GAP * scale;
        self.scroller
            .set_max_content_height(px((TALLEST * scale).min(room * 0.8)).max(1));
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(
            px(place.x().into()),
            px(place.y().into()),
            px(place.width().into()),
            px(place.height().into()),
        )));
        self.popover.set_offset(0, -gap);
        self.popover.popup();
    }

    /// The row Enter takes.
    fn active(&self) -> Option<gtk::Widget> {
        let active = self.drawn.borrow().as_ref()?.active;
        nth(&self.list, active)
    }
}

impl Drop for Suggestions {
    fn drop(&mut self) {
        if self.popover.parent().is_some() {
            self.popover.unparent();
        }
    }
}

fn nth(list: &gtk::Box, at: usize) -> Option<gtk::Widget> {
    let mut rows = std::iter::successors(list.first_child(), WidgetExt::next_sibling);
    rows.nth(at)
}

fn mark_active(list: &gtk::Box, active: usize) {
    let rows = std::iter::successors(list.first_child(), WidgetExt::next_sibling);
    for (at, row) in rows.enumerate() {
        row.mark("selected", at == active);
        row.update_state(&[State::Selected(Some(at == active))]);
    }
}

/// With the picture in it, which is drawn for as long as it is kept.
fn row(portraits: &Portraits, item: &Suggestion) -> (gtk::Box, Option<Picture>) {
    let row = gtk::Box::builder()
        .css_classes(["suggestion", "line"])
        .accessible_role(gtk::AccessibleRole::Option)
        .build();
    let text = |class: &str, text: &str| {
        let label = gtk::Label::new(Some(text));
        label.add_css_class(class);
        label
    };
    let mut drawn = None;
    let name = match item {
        Suggestion::Person {
            face,
            name,
            calls_themselves,
            label,
            ..
        } => {
            let avatar = Avatar::new(portraits, 24);
            avatar.draw(face);
            row.append(&avatar.root);
            row.append(&text("primary", name));
            if let Some(other) = calls_themselves {
                let secondary = line("secondary");
                secondary.set_text(other);
                row.append(&secondary);
            }
            label.clone()
        }
        Suggestion::Emoji { emoji, name } => {
            row.append(&text("suggestion-emoji", emoji));
            row.append(&text("primary", &format!(":{name}:")));
            format!(":{name}:")
        }
        Suggestion::Picture { name, url } => {
            let picture = Picture::new(gtk::ContentFit::Contain);
            if let Some(media) = image_of(url) {
                let side = OWN * SPARE * u32::try_from(row.scale_factor()).unwrap_or(1);
                picture.show(media, Room::Within(side, side), |_| {});
            }
            row.append(&picture.placed("suggestion-picture"));
            drawn = Some(picture);
            row.append(&text("primary", &format!(":{name}:")));
            format!(":{name}:")
        }
        Suggestion::Text { name, text: own } => {
            let shown = line("own-text");
            shown.set_text(own);
            row.append(&shown);
            row.append(&text("owner", &format!(":{name}:")));
            format!(":{name}:")
        }
        Suggestion::Command {
            name,
            usage,
            description,
            from,
        } => {
            let sign = Icon::new(Shape::Slash, 14);
            sign.set_halign(gtk::Align::Center);
            sign.set_hexpand(true);
            let around = gtk::Box::builder().css_classes(["slash-icon"]).build();
            around.append(&sign);
            around.set_hexpand(false);
            row.append(&around);
            row.append(&text("primary", &format!("/{name}")));
            row.append(&text("usage", usage));
            let secondary = line("secondary");
            secondary.set_text(description);
            secondary.set_hexpand(true);
            row.append(&secondary);
            row.append(&text("owner", from));
            format!("/{name} {usage} {description} {from}")
        }
    };
    row.update_property(&[Property::Label(&name)]);
    (row, drawn)
}

fn footer() -> gtk::Box {
    let footer = gtk::Box::builder()
        .css_classes(["suggestions-footer", "line"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    hide("below-760", &footer);
    let says = |text: &str| gtk::Label::new(Some(text));
    let key = |text: &str| {
        let key = says(text);
        key.add_css_class("kbd");
        key
    };
    for part in [
        key("↑"),
        key("↓"),
        says("to navigate ·"),
        key("Tab"),
        says("or"),
        key("Enter"),
        says("to pick ·"),
        key("Esc"),
        says("to dismiss"),
    ] {
        footer.append(&part);
    }
    footer
}

/// Tells a screen reader which row of `list` the keys of `field` are on.
pub fn relate(field: &gtk::TextView, suggestions: &Suggestions) {
    if let Some(row) = suggestions.active() {
        field.update_relation(&[
            Relation::Controls(&[suggestions.list.upcast_ref()]),
            Relation::ActiveDescendant(row.upcast_ref()),
        ]);
    } else {
        field.reset_relation(gtk::AccessibleRelation::ActiveDescendant);
        field.reset_relation(gtk::AccessibleRelation::Controls);
    }
}
