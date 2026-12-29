//! The page about where the messages come from.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::commands::sign_out_label;
use snowdrop_core::stores::settings::DaemonMode;
use snowdrop_view::settings::connection::{ConnectionEdits, Mood, Note, Shown, Sync, Test};
use snowdrop_view::sign_out::Flow;

use super::foot::Unsaved;
use super::rows::{Content, Piece, Row, Section, Tone, Way};
use crate::arrange::{AtMost, arranged};
use crate::context::Context;
use crate::controls::{Doer, Line, Segments, Variant};
use crate::dialogs::reload::Reload;
use crate::dialogs::sign_out::SignOut;
use crate::icon::Shape;
use crate::style::status_name;

/// The widest a field is, at 100%, in px.
const WIDTH: f64 = 440.0;

struct Written {
    row: Row,
    line: Line,
}

/// What there is to set about signal-cli.
struct Desktop {
    mode: Row,
    modes: Segments<DaemonMode>,
    installed: Row,
    download: Doer,
    program: Written,
    account: Written,
    url: Written,
    test: Row,
    try_it: Doer,
}

struct Page {
    edits: ConnectionEdits,
    flow: Flow,
    drawn: RefCell<Option<Shown>>,
    source: Row,
    /// By their place among the connections.
    sources: Segments<usize>,
    desktop: Desktop,
    liveliness: Row,
    sync: Row,
    sync_now: Doer,
    leave: Row,
    unsaved: Unsaved,
}

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    let this = Rc::new(Page::new(context, &mut page, &section));
    this.listen(context);
    this.draw();
    page.set_foot(&this.unsaved.root);
    let draw = Rc::downgrade(&this);
    page.hold(this.edits.on_change(move || {
        if let Some(this) = draw.upgrade() {
            this.draw();
        }
    }));
    this.edits.open();
    page.hold(this);
    page
}

/// A row with a field of its own below.
fn written(
    context: &Context,
    section: &Section,
    id: &str,
    label: &str,
    about: &str,
    [name, example]: [&str; 2],
) -> Written {
    let line = Line::new(name, example);
    let with = context.clone();
    let narrow = AtMost {
        width: WIDTH,
        scale: Rc::new(move || with.scale()),
    };
    let place = arranged("setting-line", narrow);
    place.append(&line.root);
    let row = Row::called(context, id, label, Way::Below)
        .about(about)
        .with(&place);
    section.add(&row);
    Written { row, line }
}

fn tone(mood: Mood) -> Tone {
    match mood {
        Mood::Plain => Tone::Info,
        Mood::Good => Tone::Success,
        Mood::Warning => Tone::Warning,
        Mood::Bad => Tone::Danger,
    }
}

/// How a thing the user asked for went.
fn say_result(row: &Row, note: Option<&Note>) {
    let Some(Note { mood, text }) = note else {
        return row.note(Tone::Info, None);
    };
    match mood {
        Mood::Plain => row.note(Tone::Info, Some(text)),
        Mood::Bad => row.note_with(Shape::CircleX, Tone::Danger, Some(text)),
        mood => row.note_with(Shape::CircleCheck, tone(*mood), Some(text)),
    }
}

impl Desktop {
    fn new(context: &Context, section: &Section) -> Self {
        let choices = [
            (DaemonMode::Spawn, "Managed by Snowdrop"),
            (DaemonMode::External, "External daemon"),
        ];
        let modes = Segments::new("Run signal-cli", &choices, DaemonMode::Spawn);
        let mode = Row::new(context, "connection.desktopMode", Way::Beside)
            .about(
                "Snowdrop starts and stops signal-cli for you. Advanced: connect to a signal-cli \
                 daemon you run yourself.",
            )
            .with(&modes.root);
        section.add(&mode);
        let download = Doer::new(Shape::CloudDownload, "Download", Variant::Secondary);
        let installed = Row::new(context, "connection.installedSignalCli", Way::Below)
            .about(
                "Downloaded automatically the first time Snowdrop needed it, straight from its own \
                 release (github.com/AsamK/signal-cli).",
            )
            .with(&download.button);
        section.add(&installed);
        let program = written(
            context,
            section,
            "connection.program",
            "Custom signal-cli path",
            "Leave empty to use the signal-cli Snowdrop downloaded (or one on your PATH). Set this \
             only to run a specific signal-cli yourself.",
            ["signal-cli path", "Find signal-cli automatically"],
        );
        let account = written(
            context,
            section,
            "connection.account",
            "One account only",
            "Optional. Runs signal-cli for this phone number or ACI alone. Leave empty to link new \
             devices and use any account it has.",
            ["One account only", "Every account"],
        );
        let url = written(
            context,
            section,
            "connection.url",
            "Daemon address",
            "A signal-cli daemon on this computer, started with signal-cli daemon --http \
             127.0.0.1:8080. Only loopback addresses are allowed: the daemon has no \
             authentication.",
            ["Daemon address", ""],
        );
        let try_it = Doer::new(Shape::PlugZap, "Test", Variant::Secondary);
        let test = Row::new(context, "connection.test", Way::Beside)
            .about(" ")
            .with(&try_it.button);
        section.add(&test);
        Self {
            mode,
            modes,
            installed,
            download,
            program,
            account,
            url,
            test,
            try_it,
        }
    }

    fn listen(&self, edits: &ConnectionEdits) {
        let to = edits.clone();
        self.download.on_press(move |_| to.download());
        let to = edits.clone();
        self.try_it.on_press(move |_| to.test());
        let to = edits.clone();
        self.modes.on_change(move |mode| to.set_mode(mode));
        let to = edits.clone();
        self.program.line.on_change(move |text| to.write_path(text));
        let to = edits.clone();
        self.account
            .line
            .on_change(move |text| to.write_account(text));
        let to = edits.clone();
        self.url.line.on_change(move |text| to.write_url(text));
    }

    fn draw(&self, now: &Shown) {
        let desktop = now.desktop.as_ref();
        let is_spawned = desktop.map(|desktop| desktop.mode == DaemonMode::Spawn);
        self.mode.set_wanted(desktop.is_some());
        self.test.set_wanted(desktop.is_some());
        for row in [&self.installed, &self.program.row, &self.account.row] {
            row.set_wanted(is_spawned == Some(true));
        }
        self.url.row.set_wanted(is_spawned == Some(false));
        let Some(desktop) = desktop else {
            return;
        };
        self.modes.set(desktop.mode);
        self.program.line.set_text(&desktop.binary_path);
        self.account.line.set_text(&desktop.account);
        self.url.line.set_text(&desktop.external_url);

        self.download.say(now.download);
        self.download.set_busy(now.is_downloading);
        say_result(&self.installed, now.installed.as_ref());
        let (mood, text) = now
            .program
            .as_ref()
            .map_or((Mood::Plain, None), |note| (note.mood, Some(&*note.text)));
        self.program.row.note(tone(mood), text);

        self.test.say(if desktop.mode == DaemonMode::Spawn {
            "Checks that this signal-cli runs. Nothing is sent."
        } else {
            "Checks the daemon answers and has an account. Nothing is sent."
        });
        let is_testing = now.probe == Test::Busy;
        self.try_it
            .say(if is_testing { "Testing…" } else { "Test" });
        self.try_it.set_busy(is_testing);
        let result = match &now.probe {
            Test::Done(note) => Some(note),
            Test::NotYet | Test::Busy => None,
        };
        say_result(&self.test, result);
    }
}

impl Page {
    fn new(context: &Context, page: &mut Content, section: &Section) -> Self {
        let edits = context.connection.clone();
        let now = edits.now();
        let kinds = now.backends.iter().map(|(_, label)| *label);
        let kinds: Vec<_> = kinds.enumerate().collect();
        let sources = Segments::new("Source", &kinds, now.source());
        let source = Row::new(context, "connection.backend", Way::Beside)
            .about(" ")
            .with(&sources.root);
        section.add(&source);
        let desktop = Desktop::new(context, section);
        let liveliness = page.switch(
            context,
            "connection.liveliness",
            "People in the demo keep chatting, typing and reacting.",
            |s| s.connection.mock_liveliness,
            |s, on| s.connection.mock_liveliness = on,
        );
        section.add(&liveliness);
        let sync_now = Doer::new(Shape::RefreshCw, Sync::Idle.label(), Variant::Secondary);
        let sync = Row::new(context, "connection.syncContactsAndGroups", Way::Beside)
            .about(
                "Asks your phone to resend your contacts, groups and block list. Useful right \
                 after linking, while Snowdrop is still catching up.",
            )
            .with(&sync_now.button);
        section.add(&sync);
        let leave = leave_row(context, section);
        let apply = Doer::new(Shape::RefreshCw, "Apply and reload", Variant::Primary);
        let unsaved = Unsaved::new(
            "Connection changes take effect after Snowdrop reloads.",
            &apply.button,
        );
        Self {
            edits,
            flow: Flow::of(&context.app),
            drawn: RefCell::default(),
            source,
            sources,
            desktop,
            liveliness,
            sync,
            sync_now,
            leave,
            unsaved,
        }
    }

    fn listen(&self, context: &Context) {
        self.desktop.listen(&self.edits);
        let edits = self.edits.clone();
        self.sync_now.on_press(move |_| edits.sync());
        let edits = self.edits.clone();
        self.sources.on_change(move |at| {
            let kind = edits.now().backends.get(at).map(|(kind, _)| kind.clone());
            if let Some(kind) = kind {
                edits.choose(&kind);
            }
        });
        let edits = self.edits.clone();
        self.unsaved
            .discard
            .connect_clicked(move |_| edits.discard());
        let with = context.clone();
        self.unsaved
            .save
            .connect_clicked(move |_| with.over.open(Reload::new(&with)));
    }

    fn draw(&self) {
        let now = self.edits.now();
        if self.drawn.borrow().as_ref() == Some(&now) {
            return;
        }
        let (what, status, how) = now.running;
        self.source.say_pieces(&[
            Piece::Plain("Now using "),
            Piece::Strong(what),
            Piece::Plain(": "),
            Piece::Is(status_name(status), how),
        ]);
        self.sources.set(now.source());
        self.desktop.draw(&now);
        self.liveliness.set_wanted(now.is_demo);
        self.sync.set_wanted(now.sync.is_some());
        let sync = now.sync.unwrap_or_default();
        self.sync_now.say(sync.label());
        self.sync_now.set_busy(sync == Sync::Busy);
        match now.user.as_deref() {
            Some(user) => self.leave.say_pieces(&[
                Piece::Plain("Signed in as "),
                Piece::Strong(user),
                Piece::Plain("."),
            ]),
            None if self.flow == Flow::Demo => self.leave.say("Return to the Welcome screen."),
            None => self.leave.say("Signed in; account unknown."),
        }
        self.unsaved.show(now.is_changed, || {
            self.sources
                .root
                .child_focus(gtk::DirectionType::TabForward);
        });
        self.drawn.replace(Some(now));
    }
}

fn leave_row(context: &Context, section: &Section) -> Row {
    let label = match Flow::of(&context.app) {
        Flow::Demo => "Leave the demo",
        Flow::Account => "Sign out",
    };
    let kind = context.app.app().backend.kind();
    let leave = Doer::new(Shape::LogOut, sign_out_label(kind), Variant::Danger);
    let row = Row::called(context, "connection.signOut", label, Way::Beside)
        .about(" ")
        .with(&leave.button);
    section.add(&row);
    let with = context.clone();
    leave.on_press(move |_| {
        with.over
            .open(SignOut::new(&with, |context| context.over.close()));
    });
    row
}
