//! The small parts everything else is made of.

use gtk::accessible::{Property, State};
use gtk::pango;
use gtk::prelude::*;

use crate::boxed;
use crate::icon::{Icon, Shape};
use crate::style::Mark;

/// Whether something in there has the focus of the window, also while the user is in another app:
/// there is no focus child then.
pub fn holds_focus(root: &impl IsA<gtk::Widget>) -> bool {
    let window = root.root().and_downcast::<gtk::Window>();
    let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
    focus.is_some_and(|focus| focus.is_ancestor(root))
}

/// The first widget in `root` that has this class.
pub fn with_class(root: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
    let mut children = std::iter::successors(root.first_child(), WidgetExt::next_sibling);
    children.find_map(|child| {
        let has = child.has_css_class(class) && child.is_visible();
        has.then(|| child.clone())
            .or_else(|| with_class(&child, class))
    })
}

/// Calls the widget `label` for a screen reader.
pub fn name(widget: &impl IsA<gtk::Accessible>, label: &str) {
    widget.update_property(&[Property::Label(label)]);
}

/// Says whether what the button opens is open.
pub fn set_expanded(button: &gtk::Button, open: bool) {
    button.update_state(&[State::Expanded(Some(open))]);
}

/// Says whether what the button stands for is chosen.
pub fn set_checked(button: &gtk::Button, on: bool) {
    let on = if on {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    };
    button.update_state(&[State::Checked(on)]);
}

/// Text on one line that takes the room there is, and is cut short where there is too little.
pub fn line(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .hexpand(true)
        // It asks for no room of its own, so nothing gets wider for a long name.
        .max_width_chars(1)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

/// No hyphen where a word goes on in the next line: it would be taken for a part of a link or a name.
pub fn unhyphenated() -> pango::AttrList {
    let list = pango::AttrList::new();
    list.insert(pango::AttrInt::new_insert_hyphens(false));
    list
}

/// Text that goes over as many lines as it needs, also in the middle of a long word.
pub fn flowing() -> gtk::builders::LabelBuilder {
    gtk::Label::builder()
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .attributes(&unhyphenated())
}

/// Makes a label that is there already [`flowing`].
pub fn let_flow(label: &gtk::Label) {
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label.set_attributes(Some(&unhyphenated()));
}

/// The same for text that is written.
pub fn let_text_flow(view: &gtk::TextView) {
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    let buffer = view.buffer();
    let tag = buffer.create_tag(None, &[("insert-hyphens", &false)]);
    let keep = move |buffer: &gtk::TextBuffer| {
        if let Some(tag) = &tag {
            buffer.apply_tag(tag, &buffer.start_iter(), &buffer.end_iter());
        }
    };
    keep(&buffer);
    buffer.connect_changed(keep);
}

/// Things beside each other, with the gap `.line` has in the look around it.
pub fn row(children: &[&gtk::Widget]) -> gtk::Box {
    let row = gtk::Box::builder().css_classes(["line"]).build();
    for child in children {
        row.append(*child);
    }
    row
}

/// A button that is only an icon. `label` is its name and its tooltip.
pub fn icon_button(shape: Shape, label: &str, class: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(&Icon::new(shape, 20))
        .css_classes(["icon-button", class, "data-icon-button"])
        .valign(gtk::Align::Center)
        .build();
    set_label(&button, label);
    button
}

/// One that shows on what it belongs to. The keyboard has the menu there instead.
pub fn hover_button(shape: Shape, label: &str) -> gtk::Button {
    let button = icon_button(shape, label, "small");
    button.set_focusable(false);
    button
}

pub fn set_label(button: &gtk::Button, label: &str) {
    button.set_tooltip_text(Some(label));
    name(button, label);
}

/// The class that gives a widget the colour of a person as `--hue`.
pub fn color_class(color: &str) -> String {
    hue_of(color).map_or_else(|| "no-hue".to_owned(), hue_class)
}

/// The class that gives a widget the palette's colour as `--hue`.
pub fn hue_class(hue: u8) -> String {
    format!("hue-{hue}")
}

/// The number of a palette colour: 3 of `var(--snowdrop-avatar-3)`.
pub fn hue_of(color: &str) -> Option<u8> {
    let number = color.strip_prefix("var(--snowdrop-avatar-")?;
    number.strip_suffix(')')?.parse().ok()
}

/// How many mentions there are. Not shown for none.
#[derive(Clone, Debug)]
pub struct Badge {
    pub root: gtk::Box,
    count: gtk::Label,
}

impl Badge {
    /// The most it counts; more is "99+".
    const MOST: u32 = 99;

    pub fn new() -> Self {
        let root = gtk::Box::builder()
            // The name of what it is on says it.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["badge"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        root.mark_as("variant", "mention");
        let count = gtk::Label::builder()
            .halign(gtk::Align::Center)
            .hexpand(true)
            .build();
        let [before, after] = ["[", "]"].map(|bracket| gtk::Label::new(Some(bracket)));
        for part in [&before, &count, &after] {
            root.append(part);
        }
        for bracket in [before, after] {
            boxed::only(&bracket);
        }
        // What is in it wants all of it, but it wants no more than that.
        root.set_hexpand(false);
        Self { root, count }
    }

    pub fn set_count(&self, count: u32) {
        let text = if count > Self::MOST {
            format!("{}+", Self::MOST)
        } else {
            count.to_string()
        };
        self.count.set_text(&text);
        self.root.set_visible(count > 0);
    }
}

pub fn set_pressed(button: &gtk::Button, is_on: bool) {
    let state = if is_on {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    };
    button.update_state(&[gtk::accessible::State::Pressed(state)]);
}

/// Said in place of a list that has nothing in it.
pub fn empty_state(shape: Shape, title: &str, body: &str) -> gtk::Box {
    let picture = gtk::Box::builder()
        .css_classes(["picture"])
        .halign(gtk::Align::Center)
        .build();
    let icon = Icon::new(shape, 20);
    icon.set_hexpand(true);
    picture.append(&icon);
    let text = |class: &str, text: &str| {
        gtk::Label::builder()
            .css_classes([class])
            .label(text)
            .wrap(true)
            .max_width_chars(1)
            .hexpand(true)
            .justify(gtk::Justification::Center)
            .build()
    };
    let state = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["empty-state"])
        .build();
    state.append(&picture);
    state.append(&text("title", title));
    state.append(&text("body", body));
    state
}

/// A shortcut, a key at a time.
pub fn key_caps(shortcut: &str) -> gtk::Box {
    let caps = gtk::Box::builder()
        .css_classes(["keys"])
        .valign(gtk::Align::Center)
        .build();
    for key in keys_of(shortcut) {
        caps.append(
            &gtk::Label::builder()
                .css_classes(["key"])
                .label(key)
                .build(),
        );
    }
    caps
}

/// "Ctrl++" is Ctrl and the plus.
fn keys_of(label: &str) -> Vec<String> {
    let (held, plus) = match label.strip_suffix('+') {
        Some(held) => (held, Some("+")),
        None => (label, None),
    };
    let keys = held.split('+').filter(|key| !key.is_empty());
    keys.chain(plus).map(str::to_owned).collect()
}

/// In place of a title bar: with none given, GTK or the desktop adds one. The window keeps its edges
/// to be resized by.
pub fn no_title_bar() -> gtk::Box {
    gtk::Box::builder().visible(false).build()
}

/// What scrolls, without being a place of its own to go to with Tab.
pub fn scrolling() -> gtk::builders::ScrolledWindowBuilder {
    gtk::ScrolledWindow::builder().focusable(false)
}

/// Lines of markup, each with a dot before it.
pub fn bullets(lines: &[&str]) -> gtk::Box {
    let all = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["bullets"])
        .accessible_role(gtk::AccessibleRole::List)
        .build();
    for line in lines {
        let item = gtk::Box::builder()
            .css_classes(["bullet"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        let dot = gtk::Label::builder()
            .label("•")
            .css_classes(["bullet-dot"])
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let text = flowing()
            .label(*line)
            .use_markup(true)
            .xalign(0.0)
            .natural_wrap_mode(gtk::NaturalWrapMode::None)
            .max_width_chars(64)
            .build();
        item.append(&dot);
        item.append(&text);
        all.append(&item);
    }
    all
}

/// A quiet word below something.
pub fn muted_note(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["muted-note"])
        .xalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build()
}

/// How much this part of its window is, in px. Without a window there is no limit.
pub fn part_of_window(widget: &impl IsA<gtk::Widget>, part: f64) -> f64 {
    let window = widget.root().map(|window| window.height());
    window.map_or(f64::INFINITY, |height| f64::from(height) * part)
}

/// Lets a list get this high, in px, before it scrolls.
#[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
pub fn limit_height(list: &gtk::ScrolledWindow, tallest: f64) {
    list.set_max_content_height(tallest.round() as i32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_palette_colour_is_known_by_its_number() {
        assert_eq!(hue_of("var(--snowdrop-avatar-12)"), Some(12));
        assert_eq!(hue_of("#123456"), None);
        assert_eq!(hue_of("var(--snowdrop-avatar-)"), None);
    }

    #[test]
    fn a_shortcut_is_drawn_key_by_key() {
        assert_eq!(keys_of("Ctrl+Shift+M"), ["Ctrl", "Shift", "M"]);
        assert_eq!(keys_of("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(keys_of("F5"), ["F5"]);
        assert_eq!(keys_of("+"), ["+"]);
    }
}
