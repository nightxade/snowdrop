//! The page about the look.

use gtk::prelude::*;
use snowdrop_core::commands::core_ids as core;
use snowdrop_core::stores::settings::Settings;
use snowdrop_domain::color::initials_for;
use snowdrop_domain::time::{Clock, format_clock};
use snowdrop_theme::ACCENT_PRESETS;
use snowdrop_theme::engine::Shell;
use snowdrop_theme::zoom::{FONT_SIZES, ZOOM_STEPS, nearest_font_size, nearest_zoom, zoom_percent};
use snowdrop_view::settings::look::{SAMPLES, Sample, accent_warning};

use super::colour::ColourField;
use super::rows::{Content, Row, Tone, Way};
use super::themes::{Picker, current};
use crate::boxed;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::parts::{hue_class, name};

const WALLPAPER_GUIDE: &str =
    "https://github.com/nightxade/snowdrop/blob/main/docs/THEMING.md#match-your-wallpaper";

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    theme(context, &mut page);
    let layout = page.section(Some("Layout"));
    let row = Row::new(context, "appearance.shell", Way::Beside).about(
        "TUI boxes every region with a titled border, monospace type and a status line. Colours \
         and theme are unchanged.",
    );
    layout.add(&page.segments(
        context,
        row,
        &[(Shell::Standard, "Standard"), (Shell::Tui, "TUI")],
        |s| s.appearance.shell,
        |s, shell| s.appearance.shell = shell,
    ));
    messages(context, &mut page);
    size(context, &mut page);
    page
}

fn theme(context: &Context, page: &mut Content) {
    let section = page.section(None);
    let picker = Picker::new(context, "Theme");
    let row = Row::new(context, "appearance.theme", Way::Below);
    row.say_markup(&format!(
        "Snowdrop can also <a href=\"{WALLPAPER_GUIDE}\">follow your wallpaper’s colours</a>."
    ));
    row.add(&picker.root);
    section.add(&row);
    page.hold(picker);

    let store = &context.app.stores.settings;
    let row = Row::new(context, "appearance.accent", Way::Below).about(
        "Used for selection, buttons and your mentions. Hover and pressed shades are derived from \
         it.",
    );
    let into = store.clone();
    let field = ColourField::new("Accent colour", ACCENT_PRESETS, move |accent| {
        into.update(|s| s.appearance.accent = Some(accent));
    });
    row.add(&field.root);
    let reset = button("", Variant::Ghost);
    reset.add_css_class("small");
    reset.set_halign(gtk::Align::Start);
    let says = gtk::Label::new(None);
    let line = gtk::Box::builder().css_classes(["with-icon"]).build();
    line.append(&Icon::new(Shape::RotateCcw, 14));
    line.append(&says);
    reset.set_child(Some(&line));
    let into = store.clone();
    reset.connect_clicked(move |_| into.update(|s| s.appearance.accent = None));
    row.add(&reset);
    section.add(&row);
    let select = |s: &Settings| (current(s), s.appearance.accent.clone());
    page.watch(context, select, move |(theme, accent)| {
        let accent = accent.as_deref();
        field.set(accent.unwrap_or(&theme.preview[3]));
        reset.set_visible(accent.is_some());
        let label = format!("Use {}’s accent", theme.name);
        says.set_text(&label);
        name(&reset, &label);
        row.note(Tone::Warning, accent_warning(theme, accent).as_deref());
    });
}

fn messages(context: &Context, page: &mut Content) {
    let section = page.section(Some("Messages"));
    let row = Row::new(context, "appearance.preview", Way::Below);
    let place = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["look-preview"])
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    name(&place, "Preview");
    row.add(&place);
    section.add(&row);
    let with = context.clone();
    let select = |s: &Settings| {
        let look = &s.appearance;
        (look.shell, look.show_avatars, look.clock24h)
    };
    page.watch(context, select, move |&(shell, pictures, is_24h)| {
        let is_tui = shell == Shell::Tui;
        row.say(if is_tui {
            "TUI always shows messages one line per row."
        } else {
            ""
        });
        while let Some(child) = place.first_child() {
            place.remove(&child);
        }
        place.append(&boxed::title("preview"));
        let clock = if is_24h { Clock::H24 } else { Clock::H12 };
        for sample in &SAMPLES {
            let at = with.app.app().runtime.now() - sample.ago;
            let time = format_clock(at, clock, with.dates.zone());
            place.append(&if is_tui {
                line(sample, &time)
            } else {
                message(sample, &time, pictures)
            });
        }
    });

    section.add(&page.switch(
        context,
        "appearance.showAvatars",
        "A picture beside the first message of each sender, and beside people in replies, polls, \
         message details and search.",
        |s| s.appearance.show_avatars,
        |s, on| s.appearance.show_avatars = on,
    ));
    section.add(&page.switch(
        context,
        "appearance.splitHome",
        "Home lists them in two sections instead of one, most recent first.",
        |s| s.appearance.split_home_by_type,
        |s, on| s.appearance.split_home_by_type = on,
    ));
    let row = Row::new(context, "appearance.clock", Way::Beside);
    section.add(&page.segments(
        context,
        row,
        &[(false, "12-hour"), (true, "24-hour")],
        |s| s.appearance.clock24h,
        |s, on| s.appearance.clock24h = on,
    ));
}

fn text(class: &str, says: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(says)
        .xalign(0.0)
        .build()
}

fn wrapped(says: &str) -> gtk::Label {
    let label = text("look-text", says);
    label.set_wrap(true);
    label.set_max_width_chars(1);
    label.set_hexpand(true);
    label
}

fn line(sample: &Sample, time: &str) -> gtk::Box {
    let row = gtk::Box::builder().css_classes(["look-message"]).build();
    let said = wrapped(sample.text);
    for part in [
        text("look-time", time),
        text("look-name", sample.name),
        said,
    ] {
        part.set_valign(gtk::Align::Baseline);
        row.append(&part);
    }
    row
}

fn message(sample: &Sample, time: &str, pictures: bool) -> gtk::Box {
    let row = gtk::Box::builder().css_classes(["look-message"]).build();
    let gutter = gtk::Box::builder()
        .css_classes(["look-gutter"])
        .valign(gtk::Align::Start)
        .build();
    if pictures {
        let face = gtk::Label::builder()
            .css_classes(["avatar", "avatar-40", &hue_class(sample.hue)])
            .label(initials_for(sample.name))
            .build();
        gutter.append(&face);
    }
    let head = gtk::Box::builder().css_classes(["look-head"]).build();
    for part in [
        text("look-name", sample.name),
        text("look-time", &format!("Today at {time}")),
    ] {
        part.set_valign(gtk::Align::Baseline);
        head.append(&part);
    }
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["look-body"])
        .build();
    body.append(&head);
    body.append(&wrapped(sample.text));
    row.append(&gutter);
    row.append(&body);
    row
}

fn size(context: &Context, page: &mut Content) {
    let section = page.section(Some("Size"));
    let sizes = FONT_SIZES.map(|px| (px, format!("{px} px")));
    let sizes = sizes.each_ref().map(|(px, label)| (*px, label.as_str()));
    // A list and no slider: it changes the size of everything, so that a slider would move away
    // from under the pointer.
    let row = Row::new(context, "appearance.fontSize", Way::Beside);
    let row = page.select(
        context,
        row,
        &sizes,
        |s| nearest_font_size(s.appearance.font_size.into()),
        |s, px| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "one of the few sizes there are"
            )]
            let px = px as u8;
            s.appearance.font_size = px;
        },
    );
    section.add(&row);
    page.watch(
        context,
        |s| s.appearance.shell,
        move |shell| {
            let more = match shell {
                Shell::Tui => " The TUI layout uses slightly smaller text throughout.",
                Shell::Standard => "",
            };
            row.say(&format!(
                "Sets the message text size; the interface scales to match.{more}"
            ));
        },
    );

    let steps = ZOOM_STEPS.map(|zoom| (zoom, format!("{}%", zoom_percent(zoom))));
    let steps = steps
        .each_ref()
        .map(|(zoom, label)| (*zoom, label.as_str()));
    let row = Row::new(context, "appearance.zoom", Way::Beside);
    let row = page.select(
        context,
        row,
        &steps,
        |s| nearest_zoom(s.appearance.zoom),
        |s, zoom| s.appearance.zoom = zoom,
    );
    section.add(&row);
    let commands = context.app.commands.clone();
    let keys = move |s: &Settings| {
        [core::ZOOM_IN, core::ZOOM_OUT, core::ZOOM_RESET].map(|id| {
            let keys = commands.shortcut(id, &s.keybinds);
            keys.map(|keys| keys.label())
        })
    };
    page.watch(context, keys, move |[larger, smaller, reset]| {
        let key = |keys: &str| format!("<tt>{}</tt>", gtk::glib::markup_escape_text(keys));
        let steps = larger
            .as_deref()
            .zip(smaller.as_deref())
            .map(|(larger, smaller)| {
                let reset = reset.as_deref();
                let reset =
                    reset.map_or_else(String::new, |reset| format!(", {} resets it", key(reset)));
                format!(
                    " {} and {} step it anywhere in the app{reset}.",
                    key(larger),
                    key(smaller)
                )
            });
        let steps = steps.unwrap_or_default();
        let says = format!("Scales everything, like browser zoom.{steps}");
        row.say_markup(&says);
    });
}
