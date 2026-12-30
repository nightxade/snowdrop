//! Text with links, mentions, code and spoilers in it. A label draws the text, which can be
//! selected; what is behind a part of it is a widget of its own, so that it looks as the
//! stylesheet says.

mod shown;

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use gtk::glib;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use snowdrop_domain::ContactId;
use snowdrop_view::body::Piece;

use shown::Run;
pub(crate) use shown::Shown;

/// What was pressed in a text.
#[derive(Clone)]
pub enum Pressed {
    Link(String),
    Mention(ContactId),
    /// The spoiler of this number is to be uncovered.
    Spoiler(usize),
}

impl fmt::Debug for Pressed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Link(_) => "Link",
            Self::Mention(_) => "Mention",
            Self::Spoiler(_) => "Spoiler",
        })
    }
}

impl Pressed {
    fn of(run: &Run) -> Option<Self> {
        match run {
            Run::Link(href) => Some(Self::Link(href.clone())),
            Run::Mention(who) => Some(Self::Mention(who.clone())),
            Run::Spoiler(which, false) => Some(Self::Spoiler(*which)),
            Run::Spoiler(_, true) | Run::Code => None,
        }
    }
}

glib::wrapper! {
    pub struct Prose(ObjectSubclass<imp::Prose>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// As large as an emoji is among these letters.
pub fn emoji_place() -> gtk::Box {
    gtk::Box::builder().css_classes(["custom-emoji"]).build()
}

impl Prose {
    /// One that does not wrap keeps its lines, however long they are. `pressed` is told where, too.
    pub fn new(wraps: bool, pressed: impl Fn(Pressed, &gtk::Button) + 'static) -> Self {
        let prose: Self = glib::Object::new();
        let imp = prose.imp();
        imp.label.set_wrap(wraps);
        imp.pressed.replace(Some(Rc::new(pressed)));
        prose
    }

    /// How a custom emoji looks: a widget for the one of this name.
    pub fn draw_emoji_with(&self, draw: impl Fn(&str) -> gtk::Widget + 'static) {
        self.imp().draw_emoji.replace(Some(Box::new(draw)));
    }

    /// Shows no more than so many lines.
    pub fn cut_after(&self, lines: i32) {
        let label = &self.imp().label;
        label.set_lines(lines);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }

    /// Shows this text with these widgets after it. `open` are the uncovered spoilers.
    pub fn show(&self, pieces: &[Piece], open: &BTreeSet<usize>, after: Vec<gtk::Widget>) {
        self.imp().show(pieces, open, after);
    }

    /// Marks a word wherever it is in the text that is there now, in any case.
    pub fn underline(&self, word: &str) {
        self.imp().underline(word);
    }

    /// The selected part of the text, as a copy has it.
    pub fn selected(&self) -> Option<String> {
        self.imp().selected()
    }

    pub fn select_nothing(&self) {
        self.imp().label.select_region(0, 0);
    }

    /// Which part of the text the label itself has selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        self.imp().selection()
    }

    /// The text as it is there now.
    pub(crate) fn shown(&self) -> Rc<Shown> {
        Rc::clone(&self.imp().shown.borrow())
    }

    /// Where in the text a place in this widget is: the nearest there is.
    pub fn index_at(&self, x: f64, y: f64) -> usize {
        self.imp().index_at(x, y)
    }

    /// Draws a part of the text as selected, where the selection is more than this text. A label
    /// can't: one lets go of its selection as soon as another has some.
    pub fn choose(&self, part: Option<Range<usize>>) {
        self.imp().choose(part);
    }
}

mod imp {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::ops::Range;
    use std::rc::Rc;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, pango};
    use snowdrop_plugins::keyword_spans;
    use snowdrop_view::body::{Code, Look, Piece};

    use super::shown::{Run, Shown, StandIn, Width};
    use super::{Pressed, emoji_place};

    type Tell = Rc<dyn Fn(Pressed, &gtk::Button)>;
    type Draw = Box<dyn Fn(&str) -> gtk::Widget>;

    #[derive(Default)]
    #[allow(missing_debug_implementations, reason = "the wrapper type has one")]
    pub struct Prose {
        pub(super) label: gtk::Label,
        pub(super) pressed: RefCell<Option<Tell>>,
        pub(super) draw_emoji: RefCell<Option<Draw>>,
        pub(super) shown: RefCell<Rc<Shown>>,
        chosen: RefCell<Option<Range<usize>>>,
        underlined: RefCell<Vec<Range<usize>>>,
        backs: RefCell<Vec<Back>>,
        /// Those in the text, and those after it.
        widgets: RefCell<Vec<gtk::Widget>>,
        /// Never seen: what bold text looks like, and code outside of a run.
        strong: gtk::Label,
        code: gtk::Label,
        /// And the line under a word that was looked for.
        accent: gtk::Label,
        /// And what is behind a selected part.
        marker: gtk::Label,
        /// What the attributes of the text were made from, to see when the stylesheet changed it.
        drawn: RefCell<Option<Drawn>>,
        hovered: Cell<Option<usize>>,
    }

    /// What is behind a run: a button, with a part for each further line it goes over.
    struct Back {
        button: gtk::Button,
        more: Vec<gtk::Box>,
        places: Vec<gdk::Rectangle>,
    }

    /// How the stylesheet draws a part of the text.
    #[derive(Clone, PartialEq)]
    struct Style {
        color: gdk::RGBA,
        font: pango::FontDescription,
    }

    impl Style {
        fn of(widget: &impl IsA<gtk::Widget>) -> Self {
            Self {
                color: widget.color(),
                font: widget
                    .pango_context()
                    .font_description()
                    .unwrap_or_default(),
            }
        }
    }

    #[derive(Clone, PartialEq)]
    struct Drawn {
        text: Style,
        strong: Style,
        code: Style,
        accent: Style,
        backs: Vec<(Style, i32)>,
        widgets: Vec<(i32, i32, i32)>,
        hovered: Option<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Prose {
        const NAME: &'static str = "SnowdropProse";
        type Type = super::Prose;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("prose");
        }
    }

    impl ObjectImpl for Prose {
        fn constructed(&self) {
            self.parent_constructed();
            let prose = self.obj();
            self.label.add_css_class("words");
            self.label.set_xalign(0.0);
            self.label.set_wrap_mode(pango::WrapMode::WordChar);
            // As in a paragraph that is as wide as the chat, not one that hugs its text.
            self.label.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
            self.label.set_selectable(true);
            // The row is what the keyboard goes to. A selectable label that is only not focusable
            // still answers that it took the focus, and Tab goes no further.
            self.label.set_focusable(false);
            self.label.set_can_focus(false);
            self.label.set_parent(&*prose);
            self.strong.add_css_class("strong");
            self.code.add_css_class("code");
            self.accent.add_css_class("accent");
            self.marker.add_css_class("marker");
            for sample in [&self.strong, &self.code, &self.accent, &self.marker] {
                sample.set_child_visible(false);
                sample.set_parent(&*prose);
            }
            self.listen();
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Prose {
        fn root(&self) {
            self.parent_root();
            self.redraw();
        }

        fn request_mode(&self) -> gtk::SizeRequestMode {
            self.label.request_mode()
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.label.measure(orientation, for_size)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.label
                .size_allocate(&gtk::Allocation::new(0, 0, width, height), baseline);
            self.place_backs();
            self.place_widgets();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            // Another theme, zoom or font: seen here, as GTK tells nobody else, and drawn next.
            if self.drawn.borrow().as_ref() != Some(&self.look()) {
                let prose = self.obj().downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(prose) = prose.upgrade() {
                        prose.imp().redraw();
                    }
                });
            }
            self.draw_chosen(snapshot);
            self.parent_snapshot(snapshot);
        }
    }

    // What it shows

    impl Prose {
        pub(super) fn show(
            &self,
            pieces: &[Piece],
            open: &BTreeSet<usize>,
            after: Vec<gtk::Widget>,
        ) {
            let shown = Shown::new(pieces, open, after.len());
            let prose = self.obj();
            for back in self.backs.take() {
                back.button.unparent();
                back.more.iter().for_each(WidgetExt::unparent);
            }
            for widget in self.widgets.take() {
                widget.unparent();
            }
            self.hovered.set(None);
            let backs = shown
                .runs
                .iter()
                .map(|(_, run)| {
                    let button = self.back(run);
                    button.insert_before(&*prose, Some(&self.label));
                    Back {
                        button,
                        more: Vec::new(),
                        places: Vec::new(),
                    }
                })
                .collect();
            self.backs.replace(backs);
            let mut widgets: Vec<_> = {
                let draw = self.draw_emoji.borrow();
                let pictures = shown.pictures.iter().map(|(name, is_seen)| {
                    let draw = draw.as_ref().filter(|_| *is_seen);
                    draw.map_or_else(|| emoji_place().upcast(), |draw| draw(name))
                });
                pictures.collect()
            };
            widgets.extend(after);
            for widget in &widgets {
                widget.set_parent(&*prose);
            }
            self.widgets.replace(widgets);
            self.label.set_attributes(None);
            self.label.set_text(&shown.text);
            self.shown.replace(Rc::new(shown));
            self.chosen.take();
            self.underlined.take();
            self.drawn.replace(None);
            if prose.root().is_some() {
                self.redraw();
            }
        }

        pub(super) fn underline(&self, word: &str) {
            let found = keyword_spans(&self.shown.borrow().text, word);
            self.underlined.replace(found);
            self.drawn.replace(None);
            if self.obj().root().is_some() {
                self.redraw();
            }
        }

        fn back(&self, run: &Run) -> gtk::Button {
            let button = gtk::Button::builder()
                .css_classes([class_of(run)])
                .focusable(false)
                // The text over it is what the pointer finds.
                .can_target(false)
                .build();
            if let Run::Spoiler(_, open) = run {
                let state = if *open { "data-revealed" } else { "covered" };
                button.add_css_class(state);
            }
            match run {
                Run::Link(_) => button.set_accessible_role(gtk::AccessibleRole::Link),
                Run::Spoiler(_, false) => {
                    crate::parts::name(&button, "Spoiler, activate to reveal");
                }
                Run::Code | Run::Spoiler(_, true) => {
                    button.set_accessible_role(gtk::AccessibleRole::Presentation);
                }
                Run::Mention(_) => {}
            }
            if let Some(pressed) = Pressed::of(run) {
                let prose = self.obj().downgrade();
                button.connect_clicked(move |button| {
                    let Some(prose) = prose.upgrade() else {
                        return;
                    };
                    // It may take the text away with the button.
                    let tell = prose.imp().pressed.borrow().clone();
                    if let Some(tell) = tell {
                        tell(pressed.clone(), button);
                    }
                });
            }
            button
        }

        fn look(&self) -> Drawn {
            let backs = self.backs.borrow();
            let widgets = self.widgets.borrow();
            let pictures = self.shown.borrow().pictures.len();
            Drawn {
                text: Style::of(&self.label),
                strong: Style::of(&self.strong),
                code: Style::of(&self.code),
                accent: Style::of(&self.accent),
                backs: backs
                    .iter()
                    .map(|back| {
                        let padding = back.button.measure(gtk::Orientation::Horizontal, -1).0;
                        (Style::of(&back.button), padding / 2)
                    })
                    .collect(),
                widgets: widgets
                    .iter()
                    .enumerate()
                    .map(|(which, widget)| size_of(widget, which < pictures))
                    .collect(),
                hovered: self.hovered.get(),
            }
        }

        /// Gives the text its looks anew, if they are not what they were.
        fn redraw(&self) {
            let drawn = self.look();
            if self.drawn.borrow().as_ref() == Some(&drawn) {
                return;
            }
            let attributes = self.attributes(&drawn);
            self.drawn.replace(Some(drawn));
            self.label.set_attributes(Some(&attributes));
            self.obj().queue_resize();
        }

        fn attributes(&self, drawn: &Drawn) -> pango::AttrList {
            let shown = self.shown.borrow();
            let list = crate::parts::unhyphenated();
            for (at, look) in &shown.looks {
                for attribute in attributes_of(*look, drawn) {
                    insert(&list, attribute, at);
                }
                if look.bold {
                    color(&list, drawn.strong.color, at);
                }
            }
            for (which, (at, run)) in shown.runs.iter().enumerate() {
                let (style, _) = &drawn.backs[which];
                if let Run::Link(_) | Run::Mention(_) = run {
                    color(&list, style.color, at);
                }
                if let Run::Mention(_) = run {
                    let weight = pango::AttrInt::new_weight(style.font.weight());
                    insert(&list, weight.into(), at);
                }
                if matches!(run, Run::Link(_)) && drawn.hovered == Some(which) {
                    let line = pango::AttrInt::new_underline(pango::Underline::Single);
                    insert(&list, line.into(), at);
                }
            }
            for at in &*self.underlined.borrow() {
                let line = pango::AttrInt::new_underline(pango::Underline::Single);
                insert(&list, line.into(), at);
                let [red, green, blue] = parts(drawn.accent.color);
                let color = pango::AttrColor::new_underline_color(red, green, blue);
                insert(&list, color.into(), at);
            }
            let context = self.label.pango_context();
            let metrics = context.metrics(None, None);
            let (above, below) = (metrics.ascent(), metrics.descent());
            for StandIn { at, width, .. } in &shown.standing {
                let width = match width {
                    Width::Pad(run) => drawn.backs[*run].1 * pango::SCALE,
                    Width::Word(word, look) => {
                        let layout = pango::Layout::new(&context);
                        layout.set_text(word);
                        let list = pango::AttrList::new();
                        for attribute in attributes_of(*look, drawn) {
                            insert(&list, attribute, &(0..word.len()));
                        }
                        layout.set_attributes(Some(&list));
                        layout.size().0
                    }
                    Width::Widget(which) => drawn.widgets[*which].0 * pango::SCALE,
                };
                let room = pango::Rectangle::new(0, -above, width, above + below);
                insert(&list, pango::AttrShape::new(&room, &room).into(), at);
            }
            list
        }
    }

    /// The width and height of a widget in the text, and where its baseline is. An emoji is no
    /// larger than it has to be, whatever the size of its picture.
    fn size_of(widget: &gtk::Widget, is_picture: bool) -> (i32, i32, i32) {
        let pick = |(least, natural, ..): (i32, i32, i32, i32)| {
            if is_picture { least } else { natural }
        };
        let width = pick(widget.measure(gtk::Orientation::Horizontal, -1));
        let size = widget.measure(gtk::Orientation::Vertical, width);
        (width, pick(size), size.3)
    }

    fn class_of(run: &Run) -> &'static str {
        match run {
            Run::Link(_) => "link",
            Run::Mention(_) => "mention",
            Run::Code => "code",
            Run::Spoiler(..) => "spoiler",
        }
    }

    fn insert(list: &pango::AttrList, mut attribute: pango::Attribute, at: &Range<usize>) {
        // A message is at most 64 KiB.
        attribute.set_start_index(u32::try_from(at.start).unwrap_or(u32::MAX));
        attribute.set_end_index(u32::try_from(at.end).unwrap_or(u32::MAX));
        list.insert(attribute);
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a part of 1 in 16 bits"
    )]
    fn part(part: f32) -> u16 {
        (part.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16
    }

    fn parts(color: gdk::RGBA) -> [u16; 3] {
        [color.red(), color.green(), color.blue()].map(part)
    }

    fn color(list: &pango::AttrList, color: gdk::RGBA, at: &Range<usize>) {
        let [red, green, blue] = parts(color);
        insert(
            list,
            pango::AttrColor::new_foreground(red, green, blue).into(),
            at,
        );
        let alpha = pango::AttrInt::new_foreground_alpha(part(color.alpha()).max(1));
        insert(list, alpha.into(), at);
    }

    fn attributes_of(look: Look, drawn: &Drawn) -> Vec<pango::Attribute> {
        let mut attributes: Vec<pango::Attribute> = Vec::new();
        if look.code == Code::Inline {
            attributes.push(pango::AttrFontDesc::new(&drawn.code.font).into());
        }
        if look.bold {
            let weight = drawn.strong.font.weight();
            attributes.push(pango::AttrInt::new_weight(weight).into());
        }
        if look.italic {
            attributes.push(pango::AttrInt::new_style(pango::Style::Italic).into());
        }
        if look.strike {
            attributes.push(pango::AttrInt::new_strikethrough(true).into());
        }
        attributes
    }

    // Where it is

    impl Prose {
        /// Puts what is behind a run where its text is now, a part on each line.
        fn place_backs(&self) {
            let shown = self.shown.borrow();
            let layout = self.label.layout();
            let (left, top) = self.label.layout_offsets();
            for (back, (at, _)) in self.backs.borrow_mut().iter_mut().zip(&shown.runs) {
                let context = back.button.pango_context();
                let metrics = context.metrics(None, None);
                let padding = back.button.measure(gtk::Orientation::Vertical, -1).0 / 2;
                let above = px(metrics.ascent()) + padding;
                let below = px(metrics.descent()) + padding;
                back.places = parts_of(&layout, at)
                    .map(|Part { from, to, baseline }| {
                        gdk::Rectangle::new(
                            left + from,
                            top + baseline - above,
                            to - from,
                            above + below,
                        )
                    })
                    .collect();
                back.show();
            }
        }

        fn place_widgets(&self) {
            let shown = self.shown.borrow();
            let layout = self.label.layout();
            let (left, top) = self.label.layout_offsets();
            let metrics = self.label.pango_context().metrics(None, None);
            for StandIn { at, width, .. } in &shown.standing {
                let Width::Widget(which) = width else {
                    continue;
                };
                let widget = &self.widgets.borrow()[*which];
                let Some(Part { from, to, baseline }) = parts_of(&layout, at).next() else {
                    continue;
                };
                let width = to - from;
                let (_, height, own) = size_of(widget, *which < shown.pictures.len());
                let above = if own < 0 {
                    // A picture: in the middle of the letters.
                    height.midpoint(px(metrics.ascent()) - px(metrics.descent()))
                } else {
                    own
                };
                let place =
                    gtk::Allocation::new(left + from, top + baseline - above, width, height);
                widget.size_allocate(&place, -1);
            }
        }
    }

    impl Back {
        fn show(&mut self) {
            let lines = self.places.len();
            while self.more.len() + 1 < lines {
                let part = gtk::Box::builder()
                    .css_classes(self.button.css_classes())
                    .can_target(false)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let last: &gtk::Widget = self
                    .more
                    .last()
                    .map_or(self.button.upcast_ref(), Cast::upcast_ref);
                part.insert_after(&last.parent().expect("it is behind a text"), Some(last));
                self.more.push(part);
            }
            for part in self.more.drain(lines.max(1) - 1..) {
                part.unparent();
            }
            self.button.set_child_visible(lines > 0);
            let widgets = std::iter::once(self.button.upcast_ref::<gtk::Widget>())
                .chain(self.more.iter().map(Cast::upcast_ref));
            for (widget, place) in widgets.zip(&self.places) {
                // GTK asks for this before a widget is given its place.
                let least = widget.measure(gtk::Orientation::Horizontal, -1).0;
                let place = gtk::Allocation::new(
                    place.x(),
                    place.y(),
                    place.width().max(least),
                    place.height(),
                );
                widget.size_allocate(&place, -1);
            }
        }

        fn set_hovered(&self, on: bool) {
            let hover = gtk::StateFlags::PRELIGHT;
            let widgets = std::iter::once(self.button.upcast_ref::<gtk::Widget>())
                .chain(self.more.iter().map(Cast::upcast_ref));
            for widget in widgets {
                if on {
                    widget.set_state_flags(hover, false);
                } else {
                    widget.unset_state_flags(hover);
                }
            }
        }
    }

    /// The part of a run on one line, in px from the corner of the layout.
    struct Part {
        from: i32,
        to: i32,
        baseline: i32,
    }

    fn parts_of(layout: &pango::Layout, at: &Range<usize>) -> impl Iterator<Item = Part> + use<> {
        let mut parts = Vec::new();
        let index = |at: usize| i32::try_from(at).unwrap_or(i32::MAX);
        let (start, end) = (index(at.start), index(at.end));
        let mut lines = layout.iter();
        loop {
            let Some(line) = lines.line_readonly() else {
                break;
            };
            let (from, to) = (line.start_index(), line.start_index() + line.length());
            if from >= end {
                break;
            }
            if to > start {
                let left = lines.line_extents().1.x();
                let (from, to) = (
                    line.index_to_x(start.max(from), false),
                    line.index_to_x(end.min(to), false),
                );
                parts.push(Part {
                    from: px(left + from.min(to)),
                    to: px(left + from.max(to)),
                    baseline: px(lines.baseline()),
                });
            }
            if !lines.next_line() {
                break;
            }
        }
        parts.into_iter()
    }

    fn px(units: i32) -> i32 {
        (units + pango::SCALE / 2).div_euclid(pango::SCALE)
    }

    // The pointer

    impl Prose {
        fn listen(&self) {
            let prose = self.obj();
            let motion = gtk::EventControllerMotion::new();
            let of = prose.downgrade();
            motion.connect_motion(move |_, x, y| {
                if let Some(prose) = of.upgrade() {
                    let imp = prose.imp();
                    imp.hover(imp.at(x, y));
                }
            });
            let of = prose.downgrade();
            motion.connect_leave(move |_| {
                if let Some(prose) = of.upgrade() {
                    prose.imp().hover(None);
                }
            });
            prose.add_controller(motion);

            let click = gtk::GestureClick::builder()
                .button(gdk::BUTTON_PRIMARY)
                .build();
            let of = prose.downgrade();
            click.connect_released(move |_, _, x, y| {
                let Some(prose) = of.upgrade() else { return };
                let imp = prose.imp();
                // Selecting some of it is not pressing it.
                if imp.label.selection_bounds().is_none()
                    && imp.chosen.borrow().is_none()
                    && let Some(which) = imp.at(x, y)
                {
                    let button = imp.backs.borrow()[which].button.clone();
                    button.emit_clicked();
                }
            });
            // The label claims a press as the start of a selection, for all of its group.
            let own = self.label.observe_controllers();
            let selects = own.iter::<glib::Object>().flatten();
            let selects = selects.filter_map(|c| c.downcast::<gtk::Gesture>().ok());
            let selects: Vec<_> = selects.collect();
            self.label.add_controller(click.clone());
            for gesture in selects {
                gesture.group_with(&click);
            }
        }

        /// The innermost run there that does something.
        fn at(&self, x: f64, y: f64) -> Option<usize> {
            let shown = self.shown.borrow();
            let backs = self.backs.borrow();
            #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
            let (x, y) = (x as i32, y as i32);
            (0..backs.len()).rev().find(|&which| {
                let mut places = backs[which].places.iter();
                Pressed::of(&shown.runs[which].1).is_some()
                    && places.any(|place| place.contains_point(x, y))
            })
        }

        fn hover(&self, now: Option<usize>) {
            let before = self.hovered.replace(now);
            if before == now {
                return;
            }
            for (which, on) in [(before, false), (now, true)] {
                if let Some(which) = which
                    && let Some(back) = self.backs.borrow().get(which)
                {
                    back.set_hovered(on);
                }
            }
            let cursor = if now.is_some() { "pointer" } else { "text" };
            self.label.set_cursor_from_name(Some(cursor));
            self.obj().queue_draw();
        }

        pub(super) fn selected(&self) -> Option<String> {
            let part = self.selection()?;
            Some(self.shown.borrow().copied(part))
        }
    }

    // What is selected

    impl Prose {
        pub(super) fn selection(&self) -> Option<Range<usize>> {
            let (from, to) = self.label.selection_bounds()?;
            let shown = self.shown.borrow();
            // GTK counts characters.
            let byte = |at: i32| {
                let at = usize::try_from(at).unwrap_or_default();
                let mut starts = shown.text.char_indices().map(|(at, _)| at);
                starts.nth(at).unwrap_or(shown.text.len())
            };
            Some(byte(from)..byte(to))
        }

        pub(super) fn index_at(&self, x: f64, y: f64) -> usize {
            let (left, top) = self.label.layout_offsets();
            #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
            let units =
                |at: f64, from: i32| ((at - f64::from(from)) * f64::from(pango::SCALE)) as i32;
            let layout = self.label.layout();
            let (_, at, trailing) = layout.xy_to_index(units(x, left), units(y, top));
            let shown = self.shown.borrow();
            let at = usize::try_from(at).unwrap_or_default();
            let after = shown.text.get(at..).unwrap_or_default().chars();
            let trailing = usize::try_from(trailing).unwrap_or_default();
            at + after.take(trailing).map(char::len_utf8).sum::<usize>()
        }

        pub(super) fn choose(&self, part: Option<Range<usize>>) {
            let part = part.filter(|part| !part.is_empty());
            if *self.chosen.borrow() != part {
                self.chosen.replace(part);
                self.obj().queue_draw();
            }
        }

        fn draw_chosen(&self, snapshot: &gtk::Snapshot) {
            let chosen = self.chosen.borrow();
            let Some(chosen) = &*chosen else { return };
            let color = self.marker.color();
            let layout = self.label.layout();
            let index = |at: usize| i32::try_from(at).unwrap_or(i32::MAX);
            let (start, end) = (index(chosen.start), index(chosen.end));
            #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
            let px = |at: i32| at as f32 / pango::SCALE as f32;
            let (left, top) = self.label.layout_offsets();
            let (left, top) = (px(left * pango::SCALE), px(top * pango::SCALE));
            let mut lines = layout.iter();
            loop {
                let Some(line) = lines.line_readonly() else {
                    break;
                };
                let (first, last) = (line.start_index(), line.start_index() + line.length());
                if first < end && last > start {
                    let (above, below) = lines.line_yrange();
                    // More than one where the line has text in both directions.
                    let parts = line.x_ranges(start.max(first), end.min(last));
                    for part in parts.chunks_exact(2) {
                        let rectangle = gtk::graphene::Rect::new(
                            left + px(part[0]),
                            top + px(above),
                            px(part[1] - part[0]),
                            px(below - above),
                        );
                        snapshot.append_color(&color, &rectangle);
                    }
                }
                if !lines.next_line() {
                    break;
                }
            }
        }
    }
}
