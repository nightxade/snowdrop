//! The icon as a `StatusNotifierItem`, which the trays of Linux desktops look for.

#![allow(
    clippy::needless_pass_by_value,
    clippy::used_underscore_binding,
    reason = "as D-Bus hands them over, and its macro takes them"
)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, connection};
use zbus::interface;
use zbus::zvariant::ObjectPath;

use crate::Wish;
use crate::badge::{Picture, icon};
use crate::menu::Menu;

pub type Tell = dyn Fn(Wish) + Send + Sync;

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/MenuBar";
const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

/// How long it can take to find out whether there is a tray. A desktop answers at once.
const PATIENCE: Duration = Duration::from_secs(2);

/// Whether there is a tray, once that is known.
#[derive(Default)]
struct Presence {
    is_there: Mutex<Option<bool>>,
    known: Condvar,
}

impl Presence {
    fn set(&self, is_there: bool) {
        let mut now = self.is_there.lock().unwrap_or_else(PoisonError::into_inner);
        *now = Some(is_there);
        self.known.notify_all();
    }

    fn get(&self) -> bool {
        let now = self.is_there.lock().unwrap_or_else(PoisonError::into_inner);
        let (now, _) = self
            .known
            .wait_timeout_while(now, PATIENCE, |now| now.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        now.unwrap_or(false)
    }
}

#[derive(Default)]
struct Shared {
    unread: AtomicU32,
    presence: Presence,
    /// Closed with the icon.
    bus: OnceLock<Connection>,
}

pub struct Icon(Arc<Shared>);

impl Icon {
    /// On the bus with this address, or on the user's own.
    pub fn start(address: Option<String>, tell: Box<Tell>) -> Self {
        let shared = Arc::<Shared>::default();
        let of = Arc::clone(&shared);
        let started = thread::Builder::new().name("tray".into()).spawn(move || {
            if let Err(error) = run(&of, address.as_deref(), tell.into()) {
                log::info!("there is no tray icon: {error}");
            }
            of.presence.set(false);
        });
        if let Err(error) = started {
            log::warn!("there will be no tray icon: {error}");
            shared.presence.set(false);
        }
        Self(shared)
    }

    pub fn is_there(&self) -> bool {
        self.0.presence.get()
    }

    pub fn set_unread(&self, count: u32) {
        if self.0.unread.swap(count, Ordering::Relaxed) == count {
            return;
        }
        // Before there is one, the tray asks for the number when it comes.
        let Some(bus) = self.0.bus.get() else { return };
        for changed in ["NewIcon", "NewToolTip", "NewTitle"] {
            let told = bus.emit_signal(None::<()>, ITEM, ITEM_INTERFACE, changed, &());
            if let Err(error) = told {
                log::warn!("the tray could not be told of a change: {error}");
            }
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        if let Some(bus) = self.0.bus.get() {
            // It ends the thread, too. Failing means that it is closed already.
            let _ = bus.clone().close();
        }
    }
}

/// Runs until the connection is closed.
fn run(shared: &Arc<Shared>, address: Option<&str>, tell: Arc<Tell>) -> zbus::Result<()> {
    let name = format!("{ITEM_INTERFACE}-{}-1", std::process::id());
    let item = Item {
        shared: Arc::clone(shared),
        tell: Arc::clone(&tell),
        icon: icon(),
    };
    let bus = match address {
        Some(address) => connection::Builder::address(address),
        None => connection::Builder::session(),
    };
    let bus = bus?
        .serve_at(ITEM, item)?
        .serve_at(MENU, Menu(tell))?
        .name(name.as_str())?
        .build()?;
    // Listened for before the first look, so that none comes unnoticed in between.
    let owners = DBusProxy::new(&bus)?;
    let changes = owners.receive_name_owner_changed_with_args(&[(0, WATCHER)])?;
    // It is there once: this runs once.
    let _ = shared.bus.set(bus.clone());
    shared.presence.set(register(&bus, &name));
    for change in changes {
        let has_owner = change.args()?.new_owner().is_some();
        shared.presence.set(has_owner && register(&bus, &name));
    }
    Ok(())
}

/// Asks the tray to show the icon. `false`: there is none.
fn register(bus: &Connection, name: &str) -> bool {
    let method = "RegisterStatusNotifierItem";
    let asked = bus.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), method, &name);
    if let Err(error) = &asked {
        log::info!("no tray takes the icon: {error}");
    }
    asked.is_ok()
}

struct Item {
    shared: Arc<Shared>,
    tell: Arc<Tell>,
    icon: Picture,
}

/// Width, height, and the pixels with how much they cover first.
type Pixmap = (i32, i32, Vec<u8>);

fn pixmap(picture: &Picture) -> Option<Pixmap> {
    let pixels = picture.rgba.chunks_exact(4);
    Some((
        i32::try_from(picture.width).ok()?,
        i32::try_from(picture.height).ok()?,
        pixels.flat_map(|p| [p[3], p[0], p[1], p[2]]).collect(),
    ))
}

impl Item {
    fn unread(&self) -> u32 {
        self.shared.unread.load(Ordering::Relaxed)
    }

    fn says(&self) -> String {
        match self.unread() {
            0 => "Snowdrop".to_owned(),
            count => format!("Snowdrop — {count} unread"),
        }
    }
}

#[interface(name = "org.kde.StatusNotifierItem")]
#[allow(clippy::unused_self, reason = "as D-Bus calls them")]
impl Item {
    fn activate(&self, _x: i32, _y: i32) {
        (self.tell)(Wish::Toggle);
    }

    /// The middle button, which does nothing.
    fn secondary_activate(&self, _x: i32, _y: i32) {}

    /// The tray shows the menu itself.
    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &'static str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "snowdrop"
    }

    #[zbus(property)]
    fn title(&self) -> String {
        self.says()
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    /// By name there is none: it has the number on it.
    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        let badged = self.icon.clone().with_badge(self.unread());
        pixmap(&badged).into_iter().collect()
    }

    /// An icon and its pixels, which it has none of, then the title and more words.
    #[zbus(property)]
    fn tool_tip(&self) -> (&'static str, Vec<Pixmap>, String, &'static str) {
        ("", Vec::new(), self.says(), "")
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, Sender, channel};

    use snowdrop_journey::Bus;
    use zbus::blocking::Proxy;
    use zbus::names::BusName;
    use zbus::zvariant::{OwnedValue, Value};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    /// The desktop's part: it is told of each icon.
    struct Watcher(Mutex<Sender<String>>);

    #[interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, service: &str) {
            let told = self.0.lock().expect("whole");
            told.send(service.to_owned()).expect("a test listens");
        }
    }

    fn desktop(bus: &Bus) -> (Connection, Receiver<String>) {
        let (told, icons) = channel();
        let desktop = connection::Builder::address(bus.address())
            .and_then(|b| b.serve_at(WATCHER_PATH, Watcher(told.into())))
            .and_then(|b| b.name(WATCHER))
            .and_then(connection::Builder::build)
            .expect("a desktop");
        (desktop, icons)
    }

    fn start(bus: &Bus) -> (Icon, Receiver<Wish>) {
        let (tell, wishes) = channel();
        let tell = Mutex::new(tell);
        let tell = move |wish| {
            tell.lock()
                .expect("whole")
                .send(wish)
                .expect("a test listens");
        };
        let icon = Icon::start(Some(bus.address().to_owned()), Box::new(tell));
        (icon, wishes)
    }

    fn proxy<'a>(desktop: &Connection, icon: &'a str, path: &'a str, of: &'a str) -> Proxy<'a> {
        Proxy::new(desktop, icon, path, of).expect("it is there")
    }

    #[test]
    fn the_desktop_shows_the_icon_and_the_number_on_it() {
        let bus = Bus::start().expect("a bus");
        let (desktop, icons) = desktop(&bus);
        let (icon, wishes) = start(&bus);
        assert!(icon.is_there());
        let name = icons.recv_timeout(LIMIT).expect("it is told of the icon");
        let item = proxy(&desktop, &name, ITEM, ITEM_INTERFACE);
        let says = || item.get_property::<String>("Title").expect("it has one");
        let looks = || {
            item.get_property::<Vec<Pixmap>>("IconPixmap")
                .expect("it has one")
        };
        assert_eq!(says(), "Snowdrop");
        let plain = looks();
        assert_eq!(
            (plain[0].0, plain[0].1, plain[0].2.len()),
            (128, 128, 128 * 128 * 4)
        );

        let mut news = item
            .receive_signal("NewIcon")
            .expect("it can be listened to");
        icon.set_unread(3);
        news.next().expect("the desktop is told");
        // It asks each time, or it would go on with what it has.
        let item = proxy(&desktop, &name, ITEM, ITEM_INTERFACE);
        assert_eq!(
            item.get_property::<String>("Title").expect("it has one"),
            "Snowdrop — 3 unread"
        );
        assert_ne!(
            item.get_property::<Vec<Pixmap>>("IconPixmap")
                .expect("it has one"),
            plain
        );

        item.call::<_, _, ()>("Activate", &(0, 0))
            .expect("it can be clicked");
        assert_eq!(wishes.recv_timeout(LIMIT), Ok(Wish::Toggle));

        // With the icon goes its name.
        drop(icon);
        let names = DBusProxy::new(&desktop).expect("the bus is there");
        let name = BusName::try_from(name.as_str()).expect("a name");
        let end = std::time::Instant::now() + LIMIT;
        while names
            .name_has_owner(name.clone())
            .expect("the bus is there")
        {
            assert!(std::time::Instant::now() < end, "the icon stays");
            thread::sleep(Duration::from_millis(10));
        }
    }

    type Properties = HashMap<String, OwnedValue>;
    type Entries = Vec<(i32, Properties)>;
    type Layout = (i32, Properties, Vec<OwnedValue>);

    #[test]
    fn each_entry_of_the_menu_tells_what_it_is_for() {
        let bus = Bus::start().expect("a bus");
        let (desktop, icons) = desktop(&bus);
        let (_icon, wishes) = start(&bus);
        let name = icons.recv_timeout(LIMIT).expect("it is told of the icon");
        let menu = proxy(&desktop, &name, MENU, "com.canonical.dbusmenu");

        let (_, layout): (u32, Layout) = menu
            .call("GetLayout", &(0, -1, Vec::<String>::new()))
            .expect("it has a menu");
        assert_eq!(layout.2.len(), 4);
        let entries: Entries = menu
            .call(
                "GetGroupProperties",
                &(Vec::<i32>::new(), Vec::<String>::new()),
            )
            .expect("it has entries");
        let labels = entries.iter().filter_map(|(id, properties)| {
            let label = <&str>::try_from(properties.get("label")?).ok()?;
            Some((*id, label))
        });
        let labels: Vec<_> = labels.collect();
        let says = [
            (1, "Show Snowdrop"),
            (2, "Mark all as read"),
            (4, "Quit Snowdrop"),
        ];
        assert_eq!(labels, says);

        for (id, wish) in [(1, Wish::Show), (2, Wish::MarkAllRead), (4, Wish::Quit)] {
            let event = (id, "clicked", Value::from(0), 0u32);
            menu.call::<_, _, ()>("Event", &event)
                .expect("it can be chosen");
            assert_eq!(wishes.recv_timeout(LIMIT), Ok(wish));
        }
        // Pointing at one chooses nothing.
        let event = (1, "hovered", Value::from(0), 0u32);
        menu.call::<_, _, ()>("Event", &event)
            .expect("it can be pointed at");
        assert!(wishes.try_recv().is_err());
    }

    #[test]
    fn the_icon_comes_once_there_is_a_tray_and_comes_back_with_a_new_one() {
        let bus = Bus::start().expect("a bus");
        let (icon, _wishes) = start(&bus);
        assert!(!icon.is_there());
        for _ in 0..2 {
            let (desktop, icons) = desktop(&bus);
            icons.recv_timeout(LIMIT).expect("it is told of the icon");
            let end = std::time::Instant::now() + LIMIT;
            while !icon.is_there() {
                assert!(std::time::Instant::now() < end, "the icon does not know");
            }
            desktop.close().expect("it can end");
            while icon.is_there() {
                assert!(std::time::Instant::now() < end, "the icon does not know");
            }
        }
    }

    #[test]
    fn without_a_bus_there_is_no_tray() {
        let icon = Icon::start(Some("unix:path=/nowhere".into()), Box::new(|_| ()));
        assert!(!icon.is_there());
        icon.set_unread(3);
    }
}
