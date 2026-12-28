//! The page about the app itself: its version, what it is made of, and the fine print.

use gtk::glib;
use gtk::prelude::*;
use snowdrop_theme::THEME_CREDITS;
use snowdrop_view::settings::about::{LEGAL, SignalCli, VERSION, link_label, packages, signal_cli};

use super::rows::{Content, Row, Way};
use crate::arrange::{Shares, arranged};
use crate::context::Context;
use crate::icon::{Icon, Mark, Shape};
use crate::line_length::in_lines_of;
use crate::parts::{flowing, let_flow, line, name};

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    page.section(None)
        .add(&Row::new(context, "about.version", Way::Below).with(&brand()));
    let section = page.section(Some("Open-source licences"));
    let packages: Vec<_> = packages().collect();
    section.say(&format!(
        "Snowdrop is built on these {} packages (and the packages they use). Thank you to their \
         authors.",
        packages.len()
    ));
    let table = Table::new("Packages", &[4, 2, 4], &["Package", "Version", "Licence"]);
    for package in packages {
        let version = cell(package.version);
        version.add_css_class("made-version");
        table.add([
            link(context, package.url, package.name).upcast(),
            version.upcast(),
            cell(package.licence).upcast(),
        ]);
    }
    let row = Row::called(context, "about.licences", "Packages", Way::Below);
    section.add(&row.with(&table.root));

    let section = page.section(Some("Colour themes"));
    section.say(
        "The built-in colour themes use the palettes of these projects (some colours are nudged \
         lighter or darker so text stays readable). Their full licence notices are in \
         THIRD_PARTY_NOTICES.md in the source.",
    );
    let row = Row::called(context, "about.themeCredits", "Palettes", Way::Below);
    section.add(&row.with(&palettes(context)));

    let runs = page.section(Some("signal-cli"));
    let row = Row::new(context, "about.signalCli", Way::Below);
    row.set_wanted(false);
    runs.add(&row);
    let section = page.section(Some("Legal"));
    let print = fine_print();
    let legal = gtk::Label::clone(&print.1);
    let print = Row::called(context, "about.legal", "The fine print", Way::Below).with(&print.0);
    section.add(&print);

    let with = context.clone();
    let found = signal_cli(&context.app);
    let work = async move {
        if let Some(found) = found.await {
            runs.say(&found.about);
            row.add(&told(&with, &found));
            row.set_wanted(true);
            legal.set_text(&credits(found.legal));
        }
    };
    context.app.app().runtime.spawn(work).detach();
    page
}

fn brand() -> gtk::Box {
    let root = gtk::Box::builder().css_classes(["made-brand"]).build();
    let mark = Mark::new(40);
    mark.set_valign(gtk::Align::Center);
    let words = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    let title = line("made-name");
    title.set_text(&format!("Snowdrop {VERSION}"));
    words.append(&title);
    words.append(&in_paragraph(
        "A community-style client for Signal, through signal-cli. MIT licence.",
    ));
    root.append(&mark);
    root.append(&words);
    root
}

/// Text that can be as wide as there is room for.
fn cell(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .yalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build()
}

/// How long a line is at most, in zeros.
const LINE: i32 = 64;

fn in_paragraph(text: &str) -> gtk::Box {
    in_lines_of(LINE, &paragraph(text))
}

fn paragraph(text: &str) -> gtk::Label {
    let paragraph = cell(text);
    paragraph.add_css_class("made-text");
    paragraph.set_halign(gtk::Align::Start);
    paragraph
}

/// Opens in the browser.
fn link(context: &Context, url: &str, text: &str) -> gtk::Box {
    let (href, says) = (
        glib::markup_escape_text(url),
        glib::markup_escape_text(text),
    );
    let label = flowing()
        .label(format!("<a href=\"{href}\">{says}</a>"))
        .use_markup(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .xalign(0.0)
        .build();
    label.set_tooltip_text(Some(url));
    let open = context.open_link.clone();
    label.connect_activate_link(move |_, link| {
        open(link);
        glib::Propagation::Stop
    });
    let root = gtk::Box::builder()
        .css_classes(["made-link"])
        .valign(gtk::Align::Start)
        .build();
    root.append(&label);
    root.append(&Icon::new(Shape::ExternalLink, 12));
    root
}

/// Lines of cells, as wide as the page.
struct Table<const N: usize> {
    root: gtk::Box,
    shares: &'static [i32; N],
}

impl<const N: usize> Table<N> {
    fn new(label: &str, shares: &'static [i32; N], titles: &[&str; N]) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["made-table"])
            .hexpand(true)
            .build();
        name(&root, label);
        let this = Self { root, shares };
        this.add(titles.map(|title| {
            let title = cell(title);
            title.add_css_class("made-title");
            title.upcast()
        }));
        this
    }

    fn add(&self, cells: [gtk::Widget; N]) {
        let line = arranged("made-line", Shares(self.shares));
        for cell in cells {
            cell.add_css_class("cell");
            line.append(&cell);
        }
        self.root.append(&line);
    }
}

fn palettes(context: &Context) -> gtk::Box {
    let titles = ["Palette", "Licence", "Copyright", "Links"];
    let table = Table::new("Colour theme palettes", &[3, 2, 5, 4], &titles);
    for credit in THEME_CREDITS {
        let links = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["made-links"])
            .build();
        for url in credit.sources {
            links.append(&link(context, url, link_label(url)));
        }
        links.append(&link(context, credit.licence_url, "Licence"));
        let copyright = credit.copyright.unwrap_or("No copyright line published");
        table.add([
            cell(credit.family).upcast(),
            cell(credit.licence).upcast(),
            cell(copyright).upcast(),
            links.upcast(),
        ]);
    }
    table.root
}

fn column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["made-legal"])
        .build()
}

fn told(context: &Context, found: &SignalCli) -> gtk::Box {
    let root = column();
    if let Some(release) = &found.release {
        root.append(&in_paragraph("Its release page:"));
        root.append(&link(context, release, release));
    }
    let path = |path: &str| format!("<tt>{}</tt>", glib::markup_escape_text(path));
    let log = found.places.log.as_deref();
    let log = log.map(|log| format!(", its log in {}", path(log)));
    let kept = paragraph("");
    kept.set_markup(&format!(
        "Its data (your linked account and keys) is kept in {}{}.",
        path(&found.places.data),
        log.unwrap_or_default()
    ));
    let_flow(&kept);
    root.append(&in_lines_of(LINE, &kept));
    root
}

fn credits(legal: &str) -> String {
    format!(
        "{legal} Inter and JetBrains Mono are used under the SIL Open Font License and are part of \
         the program. Icons are from Lucide (ISC)."
    )
}

/// The second part changes with the signal-cli that runs.
fn fine_print() -> (gtk::Box, gtk::Label) {
    let root = column();
    root.append(&in_paragraph(
        "Snowdrop is an independent project. It is not made by, affiliated with or endorsed by \
         Signal Messenger LLC or the Signal Technology Foundation. “Signal” is their trademark, \
         used here only to describe compatibility.",
    ));
    let made_of = paragraph(&credits(LEGAL));
    root.append(&in_lines_of(LINE, &made_of));
    (root, made_of)
}
