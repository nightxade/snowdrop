//! Choices of which one is taken, as radio buttons on the web: the arrows go from one to the next
//! and take it, and round from the last to the first. GTK's own go to whatever is nearest on
//! screen, which past an end is something else altogether.

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

/// Steers the check buttons in `group`, which is around all of them.
pub fn steer(group: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    // Before the buttons, which would go elsewhere.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let of = group.upcast_ref::<gtk::Widget>().downgrade();
    keys.connect_key_pressed(move |_, key, _, held| {
        let held = held & gtk::accelerator_get_default_mod_mask();
        let forward = match key {
            gdk::Key::Right | gdk::Key::KP_Right | gdk::Key::Down | gdk::Key::KP_Down => true,
            gdk::Key::Left | gdk::Key::KP_Left | gdk::Key::Up | gdk::Key::KP_Up => false,
            _ => return glib::Propagation::Proceed,
        };
        let group = of.upgrade().filter(|_| held.is_empty());
        if group.is_some_and(|group| step(&group, forward)) {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    group.add_controller(keys);
}

/// False if none of the choices has the focus.
fn step(group: &gtk::Widget, forward: bool) -> bool {
    let mut choices = Vec::new();
    collect(group, &mut choices);
    let Some(at) = choices.iter().position(WidgetExt::is_focus) else {
        return false;
    };
    let by = if forward { 1 } else { choices.len() - 1 };
    let next = &choices[(at + by) % choices.len()];
    next.set_active(true);
    next.grab_focus();
    true
}

fn collect(widget: &gtk::Widget, choices: &mut Vec<gtk::CheckButton>) {
    if let Some(choice) = widget.downcast_ref::<gtk::CheckButton>() {
        choices.push(choice.clone());
        return;
    }
    let children = std::iter::successors(widget.first_child(), WidgetExt::next_sibling);
    children
        .filter(WidgetExt::is_visible)
        .for_each(|child| collect(&child, choices));
}
