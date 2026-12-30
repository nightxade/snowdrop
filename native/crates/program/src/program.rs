//! What the window shows from the start to the end: the storage's screens while it is closed, then
//! the app.

use std::cell::{Cell, RefCell};
use std::future::pending;
use std::path::Path;
use std::process::Command;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_channel::mpsc;
use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_app::commands::mark_all_read;
use snowdrop_app::unread::UnreadTotal;
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::config::ConfigFiles;
use snowdrop_core::old_app::OldApp;
use snowdrop_core::records::Records;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::storage::{Storage, StorageState};
use snowdrop_core::{Result, Runtime, Store, Subscription};
use snowdrop_desktop::{EncryptedStorage, FromTheWeb, SystemNotifications, ThisComputer};
use snowdrop_shell::notifications::Notifications;
use snowdrop_shell::open_link::open_in_system_browser;
use snowdrop_shell::startup;
use snowdrop_tray::{Tray, Wish};
use snowdrop_ui::{
    ChooseFiles, GateOptions, GateWindow, Options, Recorder, RecordsFrom, Sound, Window, runtime,
};
use snowdrop_view::gate::Gate;
use snowdrop_view::setup::is_chosen;

use crate::Outside;
use crate::arguments::Arguments;
use crate::basis::Basis;
use crate::freezes::Freezes;
use crate::old_app::FromOldApp;
use crate::region::Region;

/// How long the storage may take to open before there is a window that says so.
const UNNOTICED: Duration = Duration::from_millis(300);
/// How often a program that is to start in the tray looks for one.
const TRAY_LOOKS_AGAIN: Duration = Duration::from_millis(250);
/// How long the end waits for the last changes to be stored.
const STORING: Duration = Duration::from_secs(3);
/// How long starting over waits for the old connection to end.
const LETTING_GO: Duration = Duration::from_secs(10);

/// The app in its window.
struct Open {
    app: Rc<Snowdrop>,
    window: Window,
    _unread: UnreadTotal,
    _freezes: Freezes,
}

enum Shown {
    Nothing,
    Gate(GateWindow),
    App(Box<Open>),
}

impl Shown {
    fn window(&self) -> Option<&gtk::ApplicationWindow> {
        match self {
            Self::Nothing => None,
            Self::Gate(gate) => Some(&gate.root),
            Self::App(open) => Some(&open.window.root),
        }
    }
}

pub struct Program {
    /// Itself, for what it hands out.
    this: Weak<Self>,
    application: gtk::Application,
    runtime: Runtime,
    basis: Basis,
    outside: Rc<Outside>,
    desktop: Rc<SystemNotifications>,
    tray: Tray,
    /// Kept while the app starts over: a change may still be on its way to the disk.
    records: RefCell<Option<Rc<dyn Records>>>,
    shown: RefCell<Shown>,
    is_safe: Cell<bool>,
    /// The user does not want what the old app has.
    is_without_old_app: Cell<bool>,
    is_ending: Cell<bool>,
    starts_again: Cell<bool>,
    _notices: Subscription,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").finish_non_exhaustive()
    }
}

impl Program {
    pub fn start(
        application: &gtk::Application,
        outside: &Rc<Outside>,
        arguments: Arguments,
    ) -> Result<Rc<Self>> {
        let runtime = runtime();
        let basis = Basis::new(&runtime, arguments.switch)?;
        startup::mark("setup complete");
        let desktop = Rc::new(SystemNotifications::new(Notifications::default()));
        let told = Rc::clone(&desktop);
        let notices = basis.feed.notices().subscribe(move |notice| {
            drop(told.show("snowdrop-switch", &notice.title, &notice.body));
        });
        let (wish, wishes) = mpsc::unbounded();
        let tray = Tray::start(move |wished| {
            // Nobody hears it any more at the end.
            let _ = wish.unbounded_send(wished);
        });
        let this = Rc::new_cyclic(|this| Self {
            this: this.clone(),
            application: application.clone(),
            runtime,
            basis,
            outside: Rc::clone(outside),
            desktop,
            tray,
            records: RefCell::default(),
            shown: RefCell::new(Shown::Nothing),
            is_safe: Cell::new(arguments.is_safe),
            is_without_old_app: Cell::default(),
            is_ending: Cell::default(),
            starts_again: Cell::default(),
            _notices: notices,
        });
        this.follow(wishes);
        this.run(async move |this| {
            this.begin(arguments.starts_in_tray).await;
            if arguments.starts_in_tray && !this.tray_comes().await {
                log::warn!("--start-in-tray is ignored: there is no tray to start in");
                // Unless the user has found it.
                if this.window().is_some_and(|window| !window.is_visible()) {
                    this.come_forward();
                }
            }
        });
        Ok(this)
    }

    /// When the user logs in, the bar with the tray can start later than this.
    async fn tray_comes(&self) -> bool {
        let comes = async {
            while !self.tray.is_there() {
                self.runtime.sleep(TRAY_LOOKS_AGAIN).await;
            }
        };
        let within = self.outside.tray_within;
        self.runtime.timeout(within, comes).await.is_some()
    }

    /// Does this beside everything else, while the program is there.
    fn run(&self, work: impl AsyncFnOnce(Rc<Self>) + 'static) {
        let this = self.this.clone();
        // Without a window yet, GTK would think that the program is done.
        let stays = self.application.hold();
        glib::spawn_future_local(async move {
            if let Some(this) = this.upgrade() {
                work(this).await;
            }
            drop(stays);
        });
    }

    /// Calls this with the program, for as long as there is one.
    fn with(&self, does: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let this = self.this.clone();
        move || {
            if let Some(this) = this.upgrade() {
                does(&this);
            }
        }
    }

    fn storage(&self) -> Rc<dyn Storage> {
        let this = self.this.clone();
        let restart = move || -> LocalBoxFuture<'static, Result<()>> {
            if let Some(this) = this.upgrade() {
                this.starts_again.set(true);
                this.quit();
            }
            // The program ends before there is an answer.
            Box::pin(pending())
        };
        Rc::new(EncryptedStorage::new(
            self.basis.worker.clone(),
            self.basis.storage.clone(),
            self.basis.service.clone(),
            restart,
        ))
    }

    // What the window shows

    /// The storage usually opens by itself, and quickly: then the app is the first thing to see.
    async fn begin(&self, is_hidden: bool) {
        let storage = self.storage();
        let status = self.runtime.timeout(UNNOTICED, storage.status()).await;
        let is_open = matches!(status, Some(Ok(status)) if status.state == StorageState::Unlocked);
        if is_open {
            startup::mark("storage opened by the shell");
            if self.old_app().look().await.is_some() {
                return self.show_gate(storage, is_hidden);
            }
            match self.open_app(is_hidden).await {
                Ok(()) => return,
                // The gate tries again, and says what is wrong.
                Err(error) => log::error!("opening the app failed: {error}"),
            }
        }
        self.show_gate(storage, is_hidden);
    }

    fn old_app(&self) -> FromOldApp {
        FromOldApp(self.this.clone())
    }

    pub fn goes_without_old_app(&self) -> bool {
        self.is_without_old_app.get()
    }

    pub fn go_without_old_app(&self) {
        self.is_without_old_app.set(true);
    }

    fn show_gate(&self, storage: Rc<dyn Storage>, is_hidden: bool) {
        let this = self.this.clone();
        let gate = Gate::new(self.runtime.clone(), storage, move || {
            let this = this.clone();
            Box::pin(async move {
                let Some(this) = this.upgrade() else {
                    return Ok(());
                };
                let is_hidden = this.window().is_some_and(|window| !window.is_visible());
                this.open_app(is_hidden).await
            })
        })
        .offering(Rc::new(self.old_app()));
        let options = GateOptions {
            settings: Store::new(self.basis.look()),
            open_link: Box::new(self.opens_links()),
            downloads: downloads(),
            safe_mode: self.is_safe.get(),
        };
        let before = self.clear();
        let window = GateWindow::new(&self.application, &gate, options);
        self.show(Shown::Gate(window), is_hidden);
        take_down(before);
        glib::spawn_future_local(gate.begin());
    }

    /// Opens the app in the place of what is shown now.
    async fn open_app(&self, is_hidden: bool) -> Result<()> {
        let records = self.open_records().await?;
        startup::mark("storage opened");
        let app = Rc::new(Snowdrop::new(self.parts(records))?);
        let before = self.clear();
        let window = Window::new(&self.application, &app, self.options())
            .expect("each command is there once");
        let unread = self.shows_unread(&app, &window.root);
        let freezes = Freezes::watch(&app, &window.root);
        let runs = Rc::clone(&app);
        let open = Open {
            app,
            window,
            _unread: unread,
            _freezes: freezes,
        };
        self.show(Shown::App(Box::new(open)), is_hidden);
        take_down(before);
        startup::mark("first render");
        // Without a choice the window has the user make one.
        if is_chosen(&runs) {
            glib::spawn_future_local(async move {
                if let Err(error) = runs.start().await {
                    // The window says it.
                    log::warn!("connecting failed: {:?}", error.kind);
                }
            });
        }
        Ok(())
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    pub async fn open_records(&self) -> Result<Rc<dyn Records>> {
        let open = self.records.borrow().clone();
        if let Some(records) = open {
            return Ok(records);
        }
        let records = Rc::new(self.basis.open_records(&self.runtime).await?);
        self.records.replace(Some(Rc::clone(&records) as _));
        Ok(records)
    }

    fn parts(&self, records: Rc<dyn Records>) -> Parts {
        let (basis, worker) = (&self.basis, &self.basis.worker);
        let logs = basis.dirs.log_file.parent().unwrap_or(&basis.dirs.data_dir);
        let computer = ThisComputer::new(
            worker.clone(),
            basis.dirs.data_dir.clone(),
            logs.to_owned(),
            Rc::new(show_folder),
        );
        let link_previews = self.outside.link_previews.clone();
        let link_previews = link_previews.unwrap_or_else(|| Rc::new(FromTheWeb(worker.clone())));
        let config = basis
            .config
            .clone()
            .map(|folder| folder as Rc<dyn ConfigFiles>);
        Parts {
            link_previews: Some(link_previews),
            storage: Some(self.storage()),
            computer: Some(Rc::new(computer)),
            signal_cli: Some(basis.signal_cli()),
            is_safe: self.is_safe.get(),
            ..Parts::new(
                self.runtime.clone(),
                records,
                config,
                basis.connections(),
                Rc::clone(&self.desktop) as Rc<dyn Desktop>,
            )
        }
    }

    fn options(&self) -> Options {
        let region = Region::of_the_system();
        Options {
            order: region.order,
            dates: region.dates,
            numbers: region.numbers,
            open_link: Box::new(self.opens_links()),
            choose_files: self.chooses_files(),
            downloads: downloads(),
            start_over: Box::new(self.with(Self::start_over)),
            sound: Sound::Speakers,
            microphone: Rc::new(Recorder(RecordsFrom::Microphone)),
            has_tray: self.tray.is_there(),
            safe_mode: self.is_safe.get(),
        }
    }

    /// Lets go of what is shown, but for its window: that stays until there is another, because the
    /// program ends with its last one. Its style must be gone before there is a new one.
    fn clear(&self) -> Option<gtk::ApplicationWindow> {
        let before = self.shown.replace(Shown::Nothing);
        before.window().cloned()
    }

    fn show(&self, next: Shown, is_hidden: bool) {
        if let Some(window) = next.window() {
            let closes = self.with(Self::close_window);
            window.connect_close_request(move |_| {
                closes();
                glib::Propagation::Stop
            });
            if !is_hidden {
                window.present();
            }
        }
        self.shown.replace(next);
    }

    fn window(&self) -> Option<gtk::ApplicationWindow> {
        self.shown.borrow().window().cloned()
    }

    fn app(&self) -> Option<Rc<Snowdrop>> {
        match &*self.shown.borrow() {
            Shown::App(open) => Some(Rc::clone(&open.app)),
            _ => None,
        }
    }

    /// Has the number of unread messages in the title and on the tray.
    fn shows_unread(&self, app: &Snowdrop, window: &gtk::ApplicationWindow) -> UnreadTotal {
        let (this, window) = (self.this.clone(), window.downgrade());
        UnreadTotal::new(self.runtime.clone(), &app.stores, move |total| {
            if let Some(window) = window.upgrade() {
                window.set_title(Some(&title(total.count)));
            }
            if let Some(this) = this.upgrade() {
                this.tray.set_unread(total.count);
            }
        })
    }

    /// Another connection was chosen: what the app is made of is chosen as it opens.
    fn start_over(&self) {
        self.run(async |this| {
            let Some(app) = this.app() else { return };
            if this
                .runtime
                .timeout(LETTING_GO, app.close())
                .await
                .is_none()
            {
                log::error!("the old connection did not end in time; going on without it");
            }
            drop(app);
            let is_hidden = this.window().is_some_and(|window| !window.is_visible());
            // Done with the demo, say: what the old app has is still to be had.
            if this.old_app().look().await.is_some() {
                return this.show_gate(this.storage(), is_hidden);
            }
            if let Err(error) = this.open_app(is_hidden).await {
                log::error!("opening the app again failed: {error}");
                this.show_gate(this.storage(), is_hidden);
            }
        });
    }

    // What is asked for from outside

    /// The user started the program while it runs.
    pub fn started_again(&self, arguments: Arguments) {
        if arguments.is_safe && !self.is_safe.replace(true) {
            self.start_over();
        }
        if arguments.switch.is_some() {
            // Nothing may run on the account while it changes hands.
            drop(self.desktop.show(
                "snowdrop-switch",
                "Snowdrop did not switch",
                "Quit Snowdrop first (tray icon, Quit), then start it again with that option.",
            ));
        }
        if !arguments.starts_in_tray {
            self.come_forward();
        }
    }

    fn follow(&self, mut wishes: mpsc::UnboundedReceiver<Wish>) {
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            while let Some(wish) = wishes.next().await {
                let Some(this) = this.upgrade() else { return };
                match wish {
                    Wish::Toggle => this.toggle(),
                    Wish::Show => this.come_forward(),
                    Wish::Quit => this.quit(),
                    Wish::MarkAllRead => {
                        if let Some(app) = this.app() {
                            mark_all_read(&this.runtime, &app.stores, app.sync.reads());
                        }
                    }
                }
            }
        });
    }

    fn come_forward(&self) {
        if let Some(window) = self.window() {
            window.unminimize();
            window.present();
        }
    }

    fn toggle(&self) {
        match self.window() {
            Some(window) if window.is_visible() && window.is_active() => window.set_visible(false),
            _ => self.come_forward(),
        }
    }

    // The end

    /// The user closes the window: the app goes on in the tray, if there is one and they want that.
    fn close_window(&self) {
        let app = self.app();
        let stays = app.is_some_and(|app| app.stores.settings.get().behaviour.close_to_tray);
        match self.window() {
            Some(window) if stays && self.tray.is_there() => window.set_visible(false),
            _ => self.quit(),
        }
    }

    /// Stores what was changed last, and ends the program.
    fn quit(&self) {
        if self.is_ending.replace(true) {
            return;
        }
        self.run(async |this| {
            if let Some(app) = this.app() {
                let stored = async {
                    app.stop_waiting().await;
                    if app.persist().await.is_err() | app.app().archive.idle().await.is_err() {
                        log::warn!("not everything could be stored before the end");
                    }
                };
                if this.runtime.timeout(STORING, stored).await.is_none() {
                    log::warn!("storing the last changes took too long; ending without them");
                }
            }
            take_down(this.clear());
            this.application.quit();
        });
    }

    /// Ends what has no window, and starts the program anew if that was asked for.
    pub fn end(&self) {
        self.basis.end();
        if self.starts_again.get() {
            start_again();
        }
    }

    // What the user's desktop does

    fn chooses_files(&self) -> Box<ChooseFiles> {
        let outside = Rc::clone(&self.outside);
        Box::new(move |window, wanted, then| (outside.choose_files)(window, wanted, then))
    }

    fn opens_links(&self) -> impl Fn(&str) + 'static {
        let this = self.this.clone();
        move |link| {
            let window = this.upgrade().and_then(|this| this.window());
            let opened = open_in_system_browser(link, |link| {
                let launcher = gtk::UriLauncher::new(link);
                launcher.launch(window.as_ref(), gio::Cancellable::NONE, |opened| {
                    if let Err(error) = opened {
                        log::warn!("a link could not be opened: {error}");
                    }
                });
                Ok(())
            });
            if let Err(error) = opened {
                log::warn!("a link was not opened: {}", error.message);
            }
        }
    }
}

fn take_down(window: Option<gtk::ApplicationWindow>) {
    if let Some(window) = window {
        window.destroy();
    }
}

fn title(unread: u32) -> String {
    match unread {
        0 => "Snowdrop".to_owned(),
        count => format!("Snowdrop ({count})"),
    }
}

fn downloads() -> std::path::PathBuf {
    glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(glib::home_dir)
}

fn show_folder(folder: &Path) {
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(folder)));
    launcher.launch(gtk::Window::NONE, gio::Cancellable::NONE, |shown| {
        if let Err(error) = shown {
            log::warn!("a folder could not be shown: {error}");
        }
    });
}

/// The same program, with the same arguments, as a new one: the storage opens once in each.
fn start_again() {
    let Ok(program) = std::env::current_exe() else {
        return log::error!("starting again failed: it is not known where the program is");
    };
    let mut again = Command::new(program);
    again.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    let error = {
        use std::os::unix::process::CommandExt;
        // It takes the place of this one, which holds no lock any more then.
        again.exec()
    };
    #[cfg(not(unix))]
    let Err(error) = again.spawn() else { return };
    log::error!("starting again failed: {error}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_counts_what_is_unread() {
        assert_eq!(title(0), "Snowdrop");
        assert_eq!(title(3), "Snowdrop (3)");
    }
}
