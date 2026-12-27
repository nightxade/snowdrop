//! The page about themes: all of them, and new ones from files.

use std::rc::Rc;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_theme::custom::Imported;
use snowdrop_view::settings::themes::{Outcome, Report, ThemeImport, export};
use snowdrop_view::settings::trial::TRIAL_SECONDS;

use super::plugins::{safe_mode, safe_mode_hint};
use super::rows::{Content, Row, Tone, Way};
use super::themes::Cards;
use super::trial::TrialBar;
use crate::context::Context;
use crate::controls::with_icon;
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::downloads;
use crate::icon::Shape;
use crate::picking::{Wanted, read_theme};

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    let with = context.clone();
    let cards = Cards::to_manage(context, "Themes", move |theme| {
        let (name, file) = export(&with.app, theme);
        let media = Media {
            content_type: "application/json".to_owned(),
            bytes: file.into_bytes().into(),
        };
        downloads::keep(&with, Some(name), media);
    });
    section.add(
        &Row::new(context, "themes.builtin", Way::Below)
            .about(
                "Pick one to apply it. Hover a theme to export it as a starting point for your \
                 own.",
            )
            .with(&cards.root),
    );
    page.hold(cards);

    let choose = with_icon(Shape::FileUp, "Choose file");
    let row = Row::new(context, "themes.import", Way::Beside);
    row.say_markup(&format!(
        "A JSON file with <tt>name</tt>, <tt>tokens</tt> (design token names such as \
         <tt>accent</tt> or <tt>bg-chat</tt>, with CSS values) and optional <tt>css</tt>. Tokens \
         you leave out keep Dusk’s values. An imported theme applies for {TRIAL_SECONDS} seconds \
         first, so you can back out. {}",
        safe_mode_hint("one")
    ));
    let row = row.with(&choose);
    section.add(&row);
    if context.is_safe {
        page.around(&safe_mode(
            "imported themes and Custom CSS aren’t applied until you open Snowdrop normally again.",
        ));
    }

    let import = Rc::new(ThemeImport::new(&context.app));
    let (weak, with) = (Rc::downgrade(&import), context.clone());
    choose.connect_clicked(move |button| {
        let Some(window) = button.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let (weak, with, with_files) = (weak.clone(), with.clone(), with.clone());
        let chosen = move |files: Vec<gio::File>| {
            let Some(file) = files.into_iter().next() else {
                return;
            };
            glib::spawn_future_local(async move {
                let read = read_theme(file).await;
                // The page may be gone by now, and then there is nothing to try it on.
                let Some(import) = weak.upgrade() else { return };
                match read {
                    Ok(file) => {
                        if let Some(asked) = import.open(&file) {
                            ask_to_replace(&with, &import, asked);
                        }
                    }
                    Err(why) => with.app.tell(ToastKind::Error, why),
                }
            });
        };
        (with_files.choose_files)(&window, Wanted::Theme, Box::new(chosen));
    });
    let weak = Rc::downgrade(&import);
    import.on_change(move || {
        if let Some(Report { outcome, lines }) = weak.upgrade().and_then(|import| import.report()) {
            let (shape, tone) = match outcome {
                Outcome::Done => (Shape::CircleCheck, Tone::Success),
                Outcome::Partly => (Shape::TriangleAlert, Tone::Warning),
                Outcome::Refused => (Shape::TriangleAlert, Tone::Danger),
            };
            row.note_with(shape, tone, Some(&lines.join("\n")));
        }
    });
    let answers = [ThemeImport::keep, ThemeImport::revert].map(|answer| {
        let weak = Rc::downgrade(&import);
        Box::new(move || {
            if let Some(import) = weak.upgrade() {
                answer(&import);
            }
        }) as Box<dyn Fn()>
    });
    page.hold(TrialBar::new(
        context,
        "Keep this theme?",
        import.trial(),
        choose.upcast_ref(),
        answers,
    ));
    page.hold(import);
    page
}

fn ask_to_replace(context: &Context, import: &Rc<ThemeImport>, asked: Imported) {
    let title = format!("Replace “{}”?", asked.theme.name);
    let question = Ask {
        title: &title,
        body: "You already have a theme with this id. Importing replaces it.",
        confirm: "Replace theme",
        busy: "Replace theme",
        manner: Manner::Careful,
    };
    let import = Rc::downgrade(import);
    ask(context, &question, move || {
        if let Some(import) = import.upgrade() {
            import.apply(asked.clone());
        }
        Box::pin(std::future::ready(Ok(())))
    });
}
