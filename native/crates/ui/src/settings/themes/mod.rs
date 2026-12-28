//! Themes to choose from, each shown in its own colours.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::settings::Settings;
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::{Theme, builtin_themes, color, dusk, find_theme, group_by_family};
use snowdrop_view::settings::look::kind_name;
use snowdrop_view::settings::themes::delete;

use crate::arrange::{Tiles, arranged};
use crate::canvas::{Canvas, Pen, colour};
use crate::choices;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, name, set_expanded};
use crate::style::Mark;

/// The colours of the two people in the picture of a theme, those of the palette's 7 and 1.
const PEOPLE: [&str; 2] = ["avatar-7", "avatar-1"];

pub fn own_themes(settings: &Settings) -> Vec<Theme> {
    settings
        .custom_themes
        .iter()
        .map(CustomTheme::to_theme)
        .collect()
}

/// The theme that is on.
pub fn current(settings: &Settings) -> Theme {
    find_theme(&settings.appearance.theme_id, &own_themes(settings)).clone()
}

/// A theme's four colours side by side.
fn stripes(theme: &Theme) -> impl Fn(&Pen<'_>, f32, f32) + 'static + use<> {
    let colours = theme.preview.each_ref().map(|hex| colour(hex));
    move |pen: &Pen<'_>, width: f32, height: f32| {
        let quarter = width / 4.0;
        for (at, colour) in (0u8..).zip(&colours) {
            pen.fill([quarter * f32::from(at), 0.0, quarter, height], 0.0, colour);
        }
    }
}

struct Colours {
    rail: gdk::RGBA,
    sidebar: gdk::RGBA,
    chat: gdk::RGBA,
    text: gdk::RGBA,
    accent: gdk::RGBA,
    faint: gdk::RGBA,
    muted: gdk::RGBA,
    selected: gdk::RGBA,
    field: gdk::RGBA,
    people: [gdk::RGBA; 2],
}

impl Colours {
    fn of(theme: &Theme) -> Self {
        let [rail, chat, text, accent] = &theme.preview;
        let mix = |a: &str, b: &str, share| {
            colour(&color::mix(a, b, share).unwrap_or_else(|| a.to_owned()))
        };
        let sidebar = color::mix(rail, chat, 0.55).unwrap_or_else(|| rail.clone());
        let people = PEOPLE.map(|token| {
            let token = snowdrop_theme::tokens::Token::from_name(token);
            colour(token.map_or("#808080", snowdrop_theme::tokens::Token::default_value))
        });
        Self {
            rail: colour(rail),
            sidebar: colour(&sidebar),
            chat: colour(chat),
            text: colour(text),
            accent: colour(accent),
            faint: mix(text, chat, 0.28),
            muted: mix(text, chat, 0.55),
            selected: colour(text).with_alpha(0.12),
            field: mix(text, chat, 0.09),
            people,
        }
    }

    /// Snowdrop in small: the rail, the chats, two messages and the field below. `px` is how much
    /// a px of the design is.
    fn draw(&self, pen: &Pen<'_>, width: f32, height: f32) {
        let px = height / 104.0;
        let (rail, sidebar) = (width * 0.14, width * 0.3);
        pen.fill([0.0, 0.0, width, height], 0.0, &self.chat);
        pen.fill([0.0, 0.0, rail, height], 0.0, &self.rail);
        pen.fill([rail, 0.0, sidebar, height], 0.0, &self.sidebar);
        let tile = 13.0 * px;
        let left = (rail - tile) / 2.0;
        for at in 0u8..3 {
            let top = 7.0 * px + f32::from(at) * (tile + 5.0 * px);
            if at == 0 {
                for (around, colour) in [(2.5, &self.accent), (1.5, &self.rail)] {
                    let around = around * px;
                    let side = tile + 2.0 * around;
                    let place = [left - around, top - around, side, side];
                    pen.fill(place, 4.0 * px + around, colour);
                }
            }
            let colour = if at == 0 { &self.accent } else { &self.faint };
            pen.fill([left, top, tile, tile], 4.0 * px, colour);
        }

        let line = |x: f32, y: f32, wide: f32, colour: &gdk::RGBA| {
            pen.fill([x, y, wide, 4.0 * px], 2.0 * px, colour);
        };
        let (x, wide) = (rail + 6.0 * px, sidebar - 12.0 * px);
        for (at, share) in (0u8..).zip([0.7, 0.6, 0.8, 0.5]) {
            let y = 8.0 * px + f32::from(at) * 10.0 * px;
            if at == 1 {
                let row = [x - 3.0 * px, y - 3.0 * px, wide + 6.0 * px, 10.0 * px];
                pen.fill(row, 2.0 * px, &self.selected);
            }
            let colour = if at == 1 { &self.muted } else { &self.faint };
            line(x, y, wide * share, colour);
        }

        let (x, right) = (rail + sidebar + 8.0 * px, width - 8.0 * px);
        let text = x + 17.0 * px;
        let mut y = 8.0 * px;
        for (person, lines) in self.people.iter().zip([&[0.9, 0.6][..], &[0.75]]) {
            pen.fill([x, y, 12.0 * px, 12.0 * px], 6.0 * px, person);
            line(text, y, (right - text) * 0.34, &self.text);
            let mut below = y;
            for share in lines {
                below += 7.0 * px;
                line(text, below, (right - text) * share, &self.muted);
            }
            y = (below + 4.0 * px).max(y + 12.0 * px) + 8.0 * px;
        }
        let field = [x, height - 20.0 * px, right - x, 14.0 * px];
        pen.fill(field, 4.0 * px, &self.field);
        let send = 8.0 * px;
        let place = [right - send - 3.0 * px, height - 17.0 * px, send, send];
        pen.fill(place, 2.0 * px, &self.accent);
    }
}

/// Every theme as a card, by family.
pub struct Cards {
    pub root: gtk::Box,
    _watching: Subscription,
}

struct Shown {
    root: gtk::Box,
    context: Context,
    /// The user's own, as they are drawn.
    own: RefCell<Option<Vec<Theme>>>,
    cards: RefCell<Vec<(String, gtk::CheckButton)>>,
    /// Set where themes are managed.
    export: Option<Export>,
}

type Export = Rc<dyn Fn(&Theme)>;

impl Cards {
    pub fn new(context: &Context, label: &str) -> Self {
        Self::build(context, label, None)
    }

    /// The same, each with a button to export it. The user's own can be deleted too.
    pub fn to_manage(context: &Context, label: &str, export: impl Fn(&Theme) + 'static) -> Self {
        Self::build(context, label, Some(Rc::new(export)))
    }

    fn build(context: &Context, label: &str, export: Option<Export>) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["theme-groups"])
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        choices::steer(&root);
        name(&root, label);
        let shown = Shown {
            root: root.clone(),
            context: context.clone(),
            own: RefCell::default(),
            cards: RefCell::default(),
            export,
        };
        let select = |settings: &Settings| {
            let own = own_themes(settings);
            (
                find_theme(&settings.appearance.theme_id, &own).id.clone(),
                own,
            )
        };
        let watching = context
            .app
            .stores
            .settings
            .watch(select, move |(on, own)| shown.draw(on, own));
        Self {
            root,
            _watching: watching,
        }
    }
}

impl Shown {
    fn draw(&self, on: &str, own: &[Theme]) {
        if self.own.borrow().as_deref() != Some(own) {
            self.build(own);
            self.own.replace(Some(own.to_vec()));
        }
        for (id, card) in &*self.cards.borrow() {
            if id == on {
                card.set_active(true);
            }
        }
    }

    fn build(&self, own: &[Theme]) {
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        let mut cards = Vec::new();
        let first = gtk::CheckButton::new();
        let families = group_by_family(builtin_themes());
        let families = families
            .into_iter()
            .map(|(name, themes)| (name, themes, false));
        let imported = (!own.is_empty()).then(|| ("Imported", own.iter().collect(), true));
        for (family, themes, is_own) in families.chain(imported) {
            let group = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["theme-group"])
                .accessible_role(gtk::AccessibleRole::Group)
                .build();
            name(&group, family);
            let heading = gtk::Label::builder()
                .css_classes(["theme-family"])
                .label(family)
                .xalign(0.0)
                .build();
            group.append(&heading);
            let with = self.context.clone();
            let tiles = Tiles {
                narrowest: 148.0,
                gap: 12.0,
                scale: Rc::new(move || with.scale()),
            };
            let grid = arranged("theme-cards", tiles);
            for theme in themes {
                let card = self.card(theme, is_own);
                card.set_group(Some(&first));
                match &self.export {
                    Some(export) => grid.append(&self.managed(&card, theme, is_own, export)),
                    None => grid.append(&card),
                }
                cards.push((theme.id.clone(), card));
            }
            group.append(&grid);
            self.root.append(&group);
        }
        self.cards.replace(cards);
    }

    /// A card with what can be done with it over its corner, once it is pointed at.
    fn managed(
        &self,
        card: &gtk::CheckButton,
        theme: &Theme,
        is_own: bool,
        export: &Export,
    ) -> gtk::Overlay {
        let actions = gtk::Box::builder()
            .css_classes(["theme-actions"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .build();
        let action = |shape: Shape, label: &str| {
            let button = icon_button(shape, &format!("{label} {}", theme.name), "small");
            button.set_child(Some(&Icon::new(shape, 16)));
            actions.append(&button);
            button
        };
        let (export, exported) = (Rc::clone(export), theme.clone());
        action(Shape::Download, "Export").connect_clicked(move |_| export(&exported));
        if is_own {
            let (app, id) = (Rc::clone(&self.context.app), theme.id.clone());
            action(Shape::Trash, "Delete").connect_clicked(move |_| {
                // Not while its own button is still being clicked.
                let (app, id) = (Rc::clone(&app), id.clone());
                gtk::glib::idle_add_local_once(move || delete(&app, &id));
            });
        }
        let root = gtk::Overlay::builder()
            .child(card)
            .css_classes(["theme-managed"])
            .build();
        root.add_overlay(&actions);
        root
    }

    fn card(&self, theme: &Theme, is_own: bool) -> gtk::CheckButton {
        let colours = Colours::of(theme);
        let preview = Canvas::new("theme-preview", move |pen, width, height| {
            colours.draw(pen, width, height);
        });
        let called = gtk::Label::builder()
            .css_classes(["theme-name"])
            .label(&theme.name)
            .wrap(true)
            .max_width_chars(1)
            .xalign(0.0)
            .hexpand(true)
            .build();
        let kind = if is_own {
            "Imported"
        } else {
            kind_name(theme.kind)
        };
        let kind = gtk::Label::builder()
            .css_classes(["theme-kind"])
            .label(kind)
            .build();
        let text = gtk::Box::builder().css_classes(["theme-text"]).build();
        text.append(&called);
        text.append(&kind);
        let inside = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["theme-inside"])
            .hexpand(true)
            .build();
        inside.append(&preview);
        inside.append(&text);
        let card = gtk::CheckButton::builder()
            .child(&inside)
            .css_classes(["theme-card"])
            .build();
        name(&card, &theme.name);
        let (id, settings) = (theme.id.clone(), self.context.app.stores.settings.clone());
        card.connect_toggled(move |card| {
            card.mark("checked", card.is_active());
            if card.is_active() && settings.get().appearance.theme_id != id {
                settings.update(|settings| settings.appearance.theme_id.clone_from(&id));
            }
        });
        card
    }
}

/// The theme that is on, which opens the cards below it.
pub struct Picker {
    pub root: gtk::Box,
    _watching: [Subscription; 2],
}

impl Picker {
    pub fn new(context: &Context, label: &str) -> Self {
        let swatch = Canvas::new("theme-swatch", stripes(dusk()));
        swatch.set_valign(gtk::Align::Center);
        let text = |class| gtk::Label::builder().css_classes([class]).build();
        let (called, kind) = (text("theme-name"), text("theme-picker-kind"));
        kind.set_hexpand(true);
        kind.set_xalign(0.0);
        let chevron = Icon::new(Shape::ChevronDown, 16);
        let line = gtk::Box::builder()
            .css_classes(["theme-picker-line"])
            .build();
        line.append(&swatch);
        line.append(&called);
        line.append(&kind);
        line.append(&chevron);
        let button = gtk::Button::builder()
            .css_classes(["theme-picker"])
            .child(&line)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["theme-picking"])
            .hexpand(true)
            .build();
        root.append(&button);
        let stores = &context.app.stores;
        let ui = stores.ui.clone();
        button.connect_clicked(move |_| ui.update(|ui| ui.set_themes_open(!ui.themes_open())));

        let named = button.clone();
        let label = label.to_owned();
        let theme = stores.settings.watch(current, move |theme| {
            swatch.draw(stripes(theme));
            called.set_text(&theme.name);
            kind.set_text(kind_name(theme.kind));
            let kind = kind_name(theme.kind);
            name(&named, &format!("{label} {} {kind}", theme.name));
        });
        let (into, opens, with) = (root.clone(), button.clone(), context.clone());
        let cards: RefCell<Option<Cards>> = RefCell::default();
        let label = "Theme";
        let open = stores
            .ui
            .watch(snowdrop_core::stores::ui::Ui::themes_open, move |&open| {
                opens.mark("open", open);
                set_expanded(&opens, open);
                if let Some(gone) = cards.take() {
                    into.remove(&gone.root);
                }
                if open {
                    let shown = Cards::new(&with, label);
                    into.append(&shown.root);
                    cards.replace(Some(shown));
                }
            });
        Self {
            root,
            _watching: [theme, open],
        }
    }
}
