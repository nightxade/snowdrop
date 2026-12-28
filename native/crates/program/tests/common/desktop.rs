//! The user's desktop as the program finds it on the bus: a tray, and someone who shows
//! notifications.

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::unused_self,
    clippy::used_underscore_binding,
    reason = "as D-Bus has them, and its macro takes them"
)]

use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use snowdrop_journey::WAIT_LIMIT;
use zbus::blocking::{Connection, Proxy, connection};
use zbus::interface;
use zbus::zvariant::{OwnedValue, Value};

#[derive(Default)]
struct Told {
    icon: Option<String>,
    notified: Vec<(String, String)>,
}

type Shared = Arc<Mutex<Told>>;

struct Tray(Shared);

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Tray {
    fn register_status_notifier_item(&self, service: &str) {
        self.0.lock().unwrap().icon = Some(service.to_owned());
    }
}

struct Notifications(Shared);

#[interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    fn notify(
        &self,
        _program: &str,
        replaces: u32,
        _icon: &str,
        title: &str,
        body: &str,
        _actions: Vec<String>,
        _hints: std::collections::HashMap<String, OwnedValue>,
        _stays: i32,
    ) -> u32 {
        let mut told = self.0.lock().unwrap();
        told.notified.push((title.to_owned(), body.to_owned()));
        if replaces == 0 {
            u32::try_from(told.notified.len()).unwrap()
        } else {
            replaces
        }
    }

    fn close_notification(&self, _id: u32) {}

    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".to_owned()]
    }
}

#[track_caller]
fn eventually<T>(what: &str, there: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + WAIT_LIMIT;
    loop {
        if let Some(there) = there() {
            return there;
        }
        assert!(Instant::now() < end, "waited for {what}");
        sleep(Duration::from_millis(10));
    }
}

pub struct Desktop {
    bus: Connection,
    told: Shared,
}

impl Desktop {
    pub fn on(address: &str) -> Self {
        let told = Shared::default();
        let bus = connection::Builder::address(address)
            .unwrap()
            .serve_at("/StatusNotifierWatcher", Tray(Arc::clone(&told)))
            .unwrap()
            .serve_at(
                "/org/freedesktop/Notifications",
                Notifications(Arc::clone(&told)),
            )
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .build()
            .unwrap();
        Self { bus, told }
    }

    /// What the program told the desktop, once it is there.
    #[track_caller]
    fn told<T>(&self, what: &str, there: impl Fn(&Told) -> Option<T>) -> T {
        eventually(what, || there(&self.told.lock().unwrap()))
    }

    fn icon(&self, path: &'static str, interface: &'static str) -> Proxy<'static> {
        let icon = self.told("the icon", |told| told.icon.clone());
        Proxy::new(&self.bus, icon, path, interface).unwrap()
    }

    /// What the icon says when it is pointed at.
    pub fn icon_says(&self) -> String {
        let icon = self.icon("/StatusNotifierItem", "org.kde.StatusNotifierItem");
        icon.get_property("Title").unwrap()
    }

    #[track_caller]
    pub fn wait_until_icon_says(&self, what: &str) {
        let is_so = || (self.icon_says() == what).then_some(());
        eventually(&format!("the icon to say {what:?}"), is_so);
    }

    pub fn click_icon(&self) {
        let icon = self.icon("/StatusNotifierItem", "org.kde.StatusNotifierItem");
        icon.call::<_, _, ()>("Activate", &(0, 0)).unwrap();
    }

    /// Chooses the entry with this label.
    pub fn choose(&self, label: &str) {
        let menu = self.icon("/MenuBar", "com.canonical.dbusmenu");
        let id = (1..9).find(|id| {
            let found = menu.call::<_, _, OwnedValue>("GetProperty", &(*id, "label"));
            found.is_ok_and(|found| <&str>::try_from(&found).is_ok_and(|found| found == label))
        });
        let event = (id.unwrap(), "clicked", Value::from(0), 0u32);
        menu.call::<_, _, ()>("Event", &event).unwrap();
    }

    /// Waits until a notification says this.
    #[track_caller]
    pub fn notified(&self, text: &str) {
        let what = format!("a notification of {text}");
        eventually(&what, || self.has_notified(text).then_some(()));
    }

    pub fn has_notified(&self, text: &str) -> bool {
        let told = self.told.lock().unwrap();
        told.notified.iter().any(|(_, body)| body.contains(text))
    }
}
