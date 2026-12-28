//! The page about what is stored: how much, a copy of it, and doing away with it.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::stores::session::Session;
use snowdrop_view::settings::data::{
    Age, Measured, Photos, SaveFile, SentPhotos, Step, clear, disk_use, disk_words, export, import,
    recent_log, reset,
};

use super::rows::{Content, Row, Section, Tone, Way};
use crate::context::Context;
use crate::controls::{Doer, Variant, with_icon};
use crate::dialogs::confirm::{Ask, Manner, Next, ask, ask_then};
use crate::dialogs::export::ExportHistory;
use crate::downloads;
use crate::icon::Shape;
use crate::meter::Meter;
use crate::parts::{holds_focus, muted_note};
use crate::select::Select;

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    room(context, &section);
    let exports = export_row(context, &mut page);
    sent_photos(context, &mut page, &section, &exports.1);
    section.add(&exports.0);
    import_row(context, &mut page, &section);
    diagnostics(context, &mut page);
    danger(context, &mut page);
    page
}

fn room(context: &Context, section: &Section) {
    let row = Row::new(context, "data.usage", Way::Below).about(&disk_words(Measured::NotYet));
    let meter = Meter::of_room("Storage used");
    meter.root.set_visible(false);
    row.add(&meter.root);
    section.add(&row);
    let measured = disk_use(&context.app);
    let work = async move {
        let disk = measured.await;
        row.say(&disk_words(disk));
        if let Measured::Is(disk) = disk {
            #[allow(clippy::cast_precision_loss, reason = "it is a share, drawn small")]
            let share = disk.used as f64 / disk.available.max(1) as f64;
            meter.fill(share);
            meter.root.set_visible(true);
        }
    };
    context.app.app().runtime.spawn(work).detach();
}

struct SentRows {
    context: Context,
    photos: Rc<SentPhotos>,
    kept: Row,
    free: Row,
    ages: Select<Age>,
    go: Doer,
    meter: Meter,
    /// Where the focus goes when there is nothing left to free.
    beside: gtk::Button,
}

fn sent_photos(context: &Context, page: &mut Content, section: &Section, beside: &gtk::Button) {
    let photos = SentPhotos::new(&context.app, &context.numbers);
    let kept = Row::new(context, "data.sentPhotos", Way::Beside);
    let ages = Select::new("Photos to free up", "", &Age::ALL);
    let go = Doer::new(Shape::ImageDown, Step::Idle.button(), Variant::Secondary);
    let both = gtk::Box::builder().css_classes(["setting-buttons"]).build();
    both.append(&ages.root);
    both.append(&go.button);
    let free = Row::new(context, "data.freeUp", Way::Beside)
        .about(
            "Removes the full-quality copies of photos you sent. They stay in your chats at \
             preview quality. Photos you send later are kept in full again.",
        )
        .with(&both);
    let meter = Meter::of_progress("Freeing up space");
    free.add(&meter.root);
    section.add(&kept);
    section.add(&free);

    let choose = Rc::clone(&photos);
    ages.on_change(move |age| choose.choose(age));
    let start = Rc::clone(&photos);
    go.button.connect_clicked(move |_| start.start());
    let rows = Rc::new(SentRows {
        context: context.clone(),
        photos,
        kept,
        free,
        ages,
        go,
        meter,
        beside: beside.clone(),
    });
    rows.draw();
    let draw = Rc::downgrade(&rows);
    page.hold(rows.photos.now.subscribe(move || {
        if let Some(rows) = draw.upgrade() {
            rows.draw();
        }
    }));
    page.hold(rows);
}

impl SentRows {
    fn draw(self: &Rc<Self>) {
        let photos: Photos = self.photos.now.get().clone();
        self.kept.say(&photos.about());
        self.ages.set(photos.age);
        self.go.say(photos.step.button());
        let is_busy = photos.step.percent().is_some();
        if is_busy != self.go.is_busy() {
            self.go.set_busy(is_busy);
        }
        self.meter.show(photos.step.percent());
        let held = holds_focus(self.free.root());
        self.ages.root.set_sensitive(photos.can_choose());
        self.go.button.set_sensitive(is_busy || photos.can_start());
        if held && !holds_focus(self.free.root()) {
            let next = if photos.can_choose() {
                self.ages.root.upcast_ref::<gtk::Widget>()
            } else {
                self.beside.upcast_ref()
            };
            next.grab_focus();
        }
        match &photos.result {
            None => self.free.note(Tone::Info, None),
            Some(Ok(done)) => self.free.note(Tone::Success, Some(done)),
            Some(Err(why)) => self.free.note(Tone::Danger, Some(why)),
        }
        if matches!(photos.step, Step::Asking(_)) {
            // Those who hear of this change come first.
            let this = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(this) = this.upgrade() {
                    this.ask();
                }
            });
        }
    }

    fn ask(&self) {
        let photos = self.photos.now.get().clone();
        let Step::Asking(found) = photos.step else {
            return;
        };
        self.photos.cancel();
        let (title, body) = photos.question(found, &self.context.numbers);
        let question = Ask {
            title: &title,
            body: &body,
            confirm: "Free up space",
            busy: "Free up space",
            manner: Manner::Danger,
        };
        let photos = Rc::clone(&self.photos);
        ask(&self.context, &question, move || {
            photos.free();
            Box::pin(std::future::ready(Ok(())))
        });
    }
}

const EXPORT: &str = "Saves the messages stored on this computer to a file";
const EXPORTED: &str = "It’s a copy for your own records: Snowdrop can’t import it, and anyone \
    with an unencrypted file can read your messages. Disappearing messages are left out, and \
    attachments are listed by name and type only.";
const EXPORT_DEMO: &str = "Saves the demo’s messages as plain JSON (the demo regenerates its \
    history each launch). Disappearing messages and attachment files are left out.";

fn export_row(context: &Context, page: &mut Content) -> (Row, gtk::Button) {
    let can_encrypt = context.app.storage.is_some();
    let about = if can_encrypt {
        format!("{EXPORT}, encrypted with a passphrase or as plain JSON. {EXPORTED}")
    } else if context.app.app().backend.kind() == "mock" {
        EXPORT_DEMO.to_owned()
    } else {
        format!("{EXPORT} as plain JSON. {EXPORTED}")
    };
    let go = Doer::new(Shape::Download, "Export…", Variant::Secondary);
    let row = Row::new(context, "data.export", Way::Beside)
        .about(&about)
        .with(&go.button);
    let with = context.clone();
    go.on_press(move |_| {
        let context = with.clone();
        let dialog = ExportHistory::new(&with, can_encrypt, move |passphrase| {
            let to = context.clone();
            let save: SaveFile = Rc::new(move |name, media| {
                Box::pin(downloads::write(&to.downloads, Some(name), media))
                    as LocalBoxFuture<'_, _>
            });
            let (numbers, doing) = (&context.numbers, context.exporting.clone());
            export(&context.app, numbers, save, passphrase, doing);
        });
        with.over.open(dialog);
    });
    let button = go.button.clone();
    let says = row.clone();
    page.hold(
        context
            .exporting
            .watch(Clone::clone, move |now: &Option<String>| {
                says.say(now.as_deref().unwrap_or(&about));
                if now.is_some() != go.is_busy() {
                    go.set_busy(now.is_some());
                }
            }),
    );
    (row, button)
}

fn import_row(context: &Context, page: &mut Content, section: &Section) {
    let retry = Doer::new(Shape::RefreshCw, "Retry", Variant::Secondary);
    let row = Row::new(context, "data.historyImport", Way::Beside).with(&retry.button);
    let meter = Meter::of_progress("Importing message history");
    row.add(&meter.root);
    section.add(&row);
    let app = Rc::clone(&context.app);
    retry.on_press(move |again| {
        again.set_busy(true);
        let (run, again) = (app.import.start(), again.clone());
        let work = async move {
            run.await;
            again.set_busy(false);
        };
        app.app().runtime.spawn(work).detach();
    });
    let numbers = Rc::clone(&context.numbers);
    page.hold(context.app.stores.session.watch(
        |session: &Session| session.history_import.clone(),
        move |now| {
            let now = import(now, &numbers);
            row.set_wanted(now.is_some());
            if let Some(now) = now {
                row.say(&now.about);
                meter.show(now.percent);
                retry.button.set_visible(now.can_retry);
            }
        },
    ));
}

fn diagnostics(context: &Context, page: &mut Content) {
    let section = page.section(Some("Diagnostics"));
    section.add(&page.switch(
        context,
        "data.diagnosticsVerbose",
        "Keeps a more detailed log for a while, to help track down a problem. Turn it off again \
         once you’re done — it uses a little more disk and battery.",
        |s| s.behaviour.verbose_logging,
        |s, on| s.behaviour.verbose_logging = on,
    ));
    let copy = with_icon(Shape::Copy, "Copy");
    let row = Row::new(context, "data.diagnosticsCopyLog", Way::Beside)
        .about(
            "Copies the last part of the log to your clipboard — handy when reporting a problem.",
        )
        .with(&copy);
    section.add(&row);
    let app = Rc::clone(&context.app);
    row.on_press(&copy, move |row| {
        row.note(Tone::Success, None);
        let (log, row, clipboard) = (recent_log(&app), row.clone(), row.root().clipboard());
        let work = async move {
            match log.await {
                Ok(log) => {
                    clipboard.set_text(&log);
                    row.note(Tone::Success, Some("Copied."));
                }
                Err(_) => row.note(Tone::Danger, Some("Could not copy the log.")),
            }
        };
        app.app().runtime.spawn(work).detach();
    });
    if let Some(computer) = context.app.computer.clone() {
        let open = with_icon(Shape::FolderOpen, "Open");
        open.connect_clicked(move |_| computer.open_log_folder());
        section.add(
            &Row::new(context, "data.diagnosticsOpenFolder", Way::Beside)
                .about("Opens the folder holding snowdrop.log in your file manager.")
                .with(&open),
        );
    }
    section.end(&muted_note(
        "Logs stay on this computer, never contain message text, phone numbers or account IDs, \
         and are deleted by Settings → Privacy & security → Erase all local data.",
    ));
}

type Done = LocalBoxFuture<'static, Result<(), String>>;

/// A question whose answer has the app start over. It stays busy until then.
fn on_asked(
    context: &Context,
    button: &gtk::Button,
    question: Ask<'static>,
    run: impl Fn(&Context) -> Done + 'static,
) {
    let (context, run) = (context.clone(), Rc::new(run));
    button.connect_clicked(move |_| {
        let (with, run) = (context.clone(), Rc::clone(&run));
        ask_then(&context, &question, move || {
            let (done, start_over) = (run(&with), Rc::clone(&with.start_over));
            Box::pin(async move {
                done.await?;
                start_over();
                Ok(Next::End)
            })
        });
    });
}

fn danger(context: &Context, page: &mut Content) {
    let section = page.section(Some("Danger zone"));
    let clears = Doer::new(Shape::Trash, "Clear…", Variant::Danger);
    section.add(
        &Row::new(context, "data.clear", Way::Beside)
            .about(
                "Deletes every message stored on this computer. Your phone and other devices keep \
                 theirs; spaces, notes and settings stay.",
            )
            .with(&clears.button),
    );
    let question = Ask {
        title: "Clear all message history?",
        body: "Messages stored on this computer are deleted for good, unless you exported them. \
               Snowdrop reloads afterwards.",
        confirm: "Clear history",
        busy: "Clear history",
        manner: Manner::Danger,
    };
    on_asked(context, &clears.button, question, |context| {
        Box::pin(clear(&context.app))
    });
    let resets = Doer::new(Shape::RotateCcw, "Reset…", Variant::Danger);
    section.add(
        &Row::new(context, "data.reset", Way::Beside)
            .about(
                "Theme, appearance, keybinds, plugins and Custom CSS go back to their defaults. \
                 Messages, spaces, privacy, notification and accessibility settings and the \
                 connection are kept.",
            )
            .with(&resets.button),
    );
    let question = Ask {
        title: "Reset all settings?",
        body: "Your theme, appearance, keybinds, plugin choices and Custom CSS are reset. Your \
               privacy, notification and accessibility settings are kept. Snowdrop reloads \
               afterwards.",
        confirm: "Reset settings",
        busy: "Reset settings",
        manner: Manner::Danger,
    };
    on_asked(context, &resets.button, question, |context| {
        Box::pin(reset(&context.app))
    });
}
