//! The hand over what can be clicked. A browser gives it to buttons; GTK's style sheets know no
//! cursors.

use gtk::prelude::*;
use gtk::{AccessibleRole, gdk};

/// Gives what can be clicked in a window or a popover the hand as the pointer comes to it, whenever
/// it was made. A cursor that something has of its own stays.
///
/// A popover is a surface of its own: its window does not hear of the pointer there.
pub fn follow(surface: &impl IsA<gtk::Widget>) {
    let motion = gtk::EventControllerMotion::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let point = |motion: &gtk::EventControllerMotion| {
        let under = motion.current_event().and_then(|event| under(&event));
        if let Some(target) = under.and_then(clickable)
            && target.cursor().is_none()
        {
            target.set_cursor_from_name(Some("pointer"));
        }
    };
    motion.connect_enter(move |motion, _, _| point(motion));
    motion.connect_motion(move |motion, _, _| point(motion));
    surface.add_controller(motion);
}

/// The widget at the place of an event.
fn under(event: &gdk::Event) -> Option<gtk::Widget> {
    let native = gtk::Native::for_surface(&event.surface()?)?;
    let ((x, y), (left, top)) = (event.position()?, native.surface_transform());
    native.pick(x - left, y - top, gtk::PickFlags::DEFAULT)
}

fn clickable(widget: gtk::Widget) -> Option<gtk::Widget> {
    let mut around = std::iter::successors(Some(widget), WidgetExt::parent);
    around.find(|widget| {
        matches!(
            widget.accessible_role(),
            AccessibleRole::Button
                | AccessibleRole::Checkbox
                | AccessibleRole::ComboBox
                | AccessibleRole::Link
                | AccessibleRole::MenuItem
                | AccessibleRole::MenuItemCheckbox
                | AccessibleRole::MenuItemRadio
                | AccessibleRole::Option
                | AccessibleRole::Radio
                | AccessibleRole::Slider
                | AccessibleRole::Switch
                | AccessibleRole::Tab
                | AccessibleRole::ToggleButton
        )
    })
}
