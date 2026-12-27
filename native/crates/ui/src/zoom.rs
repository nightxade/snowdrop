//! Ctrl with the wheel zooms the window, and the level shows for a moment.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::settings_tiers::step_zoom_setting;
use snowdrop_core::stores::ui::Ui;
use snowdrop_core::{Subscription, Timer};
use snowdrop_theme::zoom::Direction;

use crate::context::Context;
use crate::parts::name;
use crate::style::Mark;

const SHOWS: Duration = Duration::from_millis(1200);

/// The part of a notch that is enough, so that a light touch gets there.
const ENOUGH: f64 = 0.5;
/// After so many milliseconds without any it starts anew.
const PAUSE: u32 = 300;
/// What a notch comes to where a touchpad counts px.
const NOTCH: f64 = 100.0;

/// The turns of a wheel, some of them only part of a notch.
#[derive(Debug, Default)]
struct Wheel {
    turned: Cell<f64>,
    at: Cell<u32>,
}

impl Wheel {
    /// Down is positive, and zooms out.
    fn turn(&self, by: f64, now: u32) -> Option<Direction> {
        if now.wrapping_sub(self.at.replace(now)) > PAUSE {
            self.turned.set(0.0);
        }
        let turned = self.turned.get() + by;
        if turned.abs() < ENOUGH {
            self.turned.set(turned);
            return None;
        }
        self.turned.set(0.0);
        Some(if turned < 0.0 {
            Direction::In
        } else {
            Direction::Out
        })
    }
}

/// Before anything under the pointer scrolls.
pub fn listen(window: &impl IsA<gtk::Widget>, context: &Context) {
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (wheel, with) = (Wheel::default(), context.clone());
    scroll.connect_scroll(move |scroll, _, by| {
        let held = scroll.current_event_state();
        if !held.contains(gdk::ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        let by = match scroll.unit() {
            gdk::ScrollUnit::Surface => by / NOTCH,
            _ => by,
        };
        if let Some(direction) = wheel.turn(by, scroll.current_event_time()) {
            let stores = &with.app.stores;
            step_zoom_setting(&stores.settings, &stores.ui, Some(direction));
        }
        glib::Propagation::Stop
    });
    window.add_controller(scroll);
}

/// The level, above everything else.
pub struct Notice {
    pub root: gtk::Box,
    _watching: Subscription,
}

impl Notice {
    pub fn new(context: &Context) -> Self {
        let level = gtk::Label::builder().css_classes(["zoom-level"]).build();
        let root = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .can_target(false)
            .visible(false)
            .build();
        root.hook("zoom-notice");
        name(&root, "Zoom");
        root.append(&level);
        let (shown, with) = (root.clone(), context.clone());
        let going: Rc<RefCell<Option<Timer>>> = Rc::default();
        let watching = context.app.stores.ui.watch(Ui::zoom_notice, move |notice| {
            shown.set_visible(notice.is_some());
            let Some(notice) = notice else { return };
            let text = format!("{}%", notice.percent);
            level.set_text(&text);
            shown.announce(&text, gtk::AccessibleAnnouncementPriority::Medium);
            let ui = with.app.stores.ui.clone();
            let hide = move || ui.update(Ui::hide_zoom_notice);
            let timer = with.app.app().runtime.after(SHOWS, hide);
            going.replace(Some(timer));
        });
        Self {
            root,
            _watching: watching,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_is_a_step_and_so_are_many_small_turns() {
        let wheel = Wheel::default();
        assert_eq!(wheel.turn(-1.0, 1000), Some(Direction::In));
        assert_eq!(wheel.turn(1.0, 1001), Some(Direction::Out));
        let small: Vec<_> = (0..5).map(|n| wheel.turn(-0.125, 1010 + n)).collect();
        assert_eq!(small, [None, None, None, Some(Direction::In), None]);
    }

    #[test]
    fn after_a_pause_it_starts_anew() {
        let wheel = Wheel::default();
        assert_eq!(wheel.turn(0.4, 1000), None);
        assert_eq!(wheel.turn(0.4, 1301), None);
        assert_eq!(wheel.turn(0.4, 1601), Some(Direction::Out));
    }
}
