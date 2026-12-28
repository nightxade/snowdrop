//! From GTK's key presses to the app's shortcuts.

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::commands::key_layer::{FocusTarget, KeyContext};
use snowdrop_core::commands::{Focus, KeyPress};
use snowdrop_list::List;

use crate::context::Context;
use crate::popover;

/// A key, its number on the keyboard, and what is held with it.
pub type Pressed = (gdk::Key, u32, gdk::ModifierType);

/// Runs the command a key press is for, when nothing that has the focus took the key.
pub fn listen(window: &gtk::Window, context: &Context) {
    window.add_controller(controller(window, context, true));
}

/// The same for a popover: keys do not leave one while it is open.
pub fn listen_in(popover: &gtk::Popover, window: &gtk::Window, context: &Context) {
    popover.add_controller(controller(window, context, false));
}

/// `writes`: a letter that means nothing where the focus is goes into the composer.
fn controller(window: &gtk::Window, context: &Context, writes: bool) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    let context = context.clone();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |keys, key, code, held| {
            if context.is_setting_up() {
                return glib::Propagation::Proceed;
            }
            let focus = focus_in(&window, &context);
            if run_in(&window, &context, focus, (key, code, held)) {
                return glib::Propagation::Stop;
            }
            let is_free = writes && !focus.is_typing && !focus.is_dialog_open;
            let is_letter = is_free && is_letter(key, held) && !context.prefers_messages();
            let below = context.chat.below().filter(|_| is_letter);
            below.is_some_and(|below| below.type_into(keys)).into()
        }
    ));
    keys
}

/// Runs the command of a key, if there is one. Asked by what has keys of its own from GTK, which
/// would take them before the window hears of them.
pub fn run(widget: &impl IsA<gtk::Widget>, context: &Context, pressed: Pressed) -> bool {
    let window = widget.root().and_downcast::<gtk::Window>();
    window.is_some_and(|window| run_in(&window, context, focus_in(&window, context), pressed))
}

fn run_in(window: &gtk::Window, context: &Context, focus: Focus, pressed: Pressed) -> bool {
    let (key, code, held) = pressed;
    let display = gtk::prelude::WidgetExt::display(window);
    let press = key_press(key, code, held, numbers_keys_as_evdev(&display));
    let command = {
        let settings = context.app.stores.settings.get();
        let commands = &context.app.commands;
        commands.for_press(&press, focus, &settings.keybinds)
    };
    let Some(command) = command else { return false };
    popover::close_all(window);
    context.execute(&command.id);
    true
}

/// Offers each key to the plugins that have keys of their own, before anything else sees it.
pub fn offer(window: &gtk::Window, context: &Context) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let context = context.clone();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, code, held| {
            if context.is_setting_up() {
                return glib::Propagation::Proceed;
            }
            let layers = &context.app.plugins.slots.keys;
            let press = key_press(key, code, held, false);
            layers.handle(&press, &around(&window, &context)).into()
        }
    ));
    window.add_controller(keys);
}

fn around(window: &gtk::Window, context: &Context) -> KeyContext {
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    let mut is_composing = false;
    let target = focus.as_ref().map_or(FocusTarget::Nothing, |focus| {
        let writes = context.writes_in(focus);
        if let Some((surface, composes)) = writes {
            is_composing = composes;
            FocusTarget::Composer(surface)
        } else if is_text_field(focus) {
            let escape_clears = !is_empty(focus);
            FocusTarget::Input { escape_clears }
        } else if focus.is::<List>() {
            FocusTarget::MessageList
        } else if focus.has_css_class("message-row") {
            FocusTarget::Message
        } else {
            FocusTarget::Other
        }
    });
    let is_where_it_has_a_use = || {
        let mut up = std::iter::successors(focus.clone(), WidgetExt::parent);
        up.any(|widget| {
            widget.has_css_class("chat-search") || widget.has_css_class("sd-voice-draft")
        })
    };
    let (rows, below) = (context.chat.rows(), context.chat.below());
    KeyContext {
        target,
        is_covered: focus_in(window, context).is_dialog_open
            || context.behind_side.is_cut_off()
            || popover::is_any_open(window),
        is_escape_taken: rows.is_some_and(|rows| rows.is_editing())
            || below.is_some_and(|below| below.is_recording())
            || is_where_it_has_a_use(),
        is_composing,
    }
}

fn is_empty(field: &gtk::Widget) -> bool {
    if let Some(field) = field.downcast_ref::<gtk::Text>() {
        return field.text_length() == 0;
    }
    let field = field.downcast_ref::<gtk::TextView>();
    field.is_none_or(|field| field.buffer().char_count() == 0)
}

fn focus_in(window: &gtk::Window, context: &Context) -> Focus {
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    Focus {
        is_typing: focus.is_some_and(|widget| is_text_field(&widget)),
        is_dialog_open: context.app.stores.ui.get().modal().is_some() || context.viewer.is_open(),
    }
}

/// Space is no letter here: it presses buttons.
fn is_letter(key: gdk::Key, held: gdk::ModifierType) -> bool {
    let shift = gdk::ModifierType::SHIFT_MASK;
    let held = held & gtk::accelerator_get_default_mod_mask();
    let letter = key.to_unicode();
    (held - shift).is_empty() && letter.is_some_and(|c| !c.is_control() && c != ' ')
}

pub fn is_text_field(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::Text>() || widget.is::<gtk::TextView>()
}

/// Only there does a key's number say where it is on the keyboard.
fn numbers_keys_as_evdev(display: &gdk::Display) -> bool {
    matches!(
        display.type_().name(),
        "GdkWaylandDisplay" | "GdkX11Display"
    )
}

/// What was pressed, for one who asks what the keys are and does not run their command.
pub fn pressed(widget: &impl IsA<gtk::Widget>, (key, code, held): Pressed) -> KeyPress {
    let display = gtk::prelude::WidgetExt::display(widget);
    key_press(key, code, held, numbers_keys_as_evdev(&display))
}

fn key_press(key: gdk::Key, code: u32, held: gdk::ModifierType, evdev: bool) -> KeyPress {
    KeyPress {
        key: name_of(key),
        physical: evdev.then(|| on_us_keyboard(code)).flatten(),
        ctrl: held.contains(gdk::ModifierType::CONTROL_MASK),
        meta: held.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK),
        alt: held.contains(gdk::ModifierType::ALT_MASK),
        shift: held.contains(gdk::ModifierType::SHIFT_MASK),
    }
}

/// The key as the web names it.
fn name_of(key: gdk::Key) -> String {
    use gdk::Key;
    let name = match key {
        Key::Return | Key::KP_Enter | Key::ISO_Enter => "Enter",
        Key::Escape => "Escape",
        Key::Tab | Key::KP_Tab | Key::ISO_Left_Tab => "Tab",
        Key::BackSpace => "Backspace",
        Key::Delete | Key::KP_Delete => "Delete",
        Key::Insert | Key::KP_Insert => "Insert",
        Key::Up | Key::KP_Up => "ArrowUp",
        Key::Down | Key::KP_Down => "ArrowDown",
        Key::Left | Key::KP_Left => "ArrowLeft",
        Key::Right | Key::KP_Right => "ArrowRight",
        Key::Home | Key::KP_Home => "Home",
        Key::End | Key::KP_End => "End",
        Key::Page_Up | Key::KP_Page_Up => "PageUp",
        Key::Page_Down | Key::KP_Page_Down => "PageDown",
        Key::Shift_L | Key::Shift_R => "Shift",
        Key::Control_L | Key::Control_R => "Control",
        Key::Alt_L | Key::Alt_R => "Alt",
        Key::ISO_Level3_Shift => "AltGraph",
        Key::Meta_L | Key::Meta_R | Key::Super_L | Key::Super_R => "Meta",
        Key::Menu => "ContextMenu",
        _ => {
            return match key.to_unicode() {
                Some(c) if !c.is_control() => c.to_string(),
                // F5 and the like have the same name in both.
                _ => key.name().map(Into::into).unwrap_or_default(),
            };
        }
    };
    name.to_owned()
}

/// What the key with this number types on a US keyboard without Shift. X11 and Wayland count from
/// 8 where the kernel counts from 0.
fn on_us_keyboard(code: u32) -> Option<char> {
    let rows = [
        (10, "1234567890-="),
        (24, "qwertyuiop[]"),
        (38, "asdfghjkl;'`"),
        (51, "\\zxcvbnm,./"),
        (65, " "),
    ];
    rows.iter().find_map(|(first, keys)| {
        let at = usize::try_from(code.checked_sub(*first)?).ok()?;
        keys.chars().nth(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_named_as_on_the_web() {
        let none = gdk::ModifierType::empty();
        let name = |key| key_press(key, 0, none, true).key;
        assert_eq!(name(gdk::Key::Up), "ArrowUp");
        assert_eq!(name(gdk::Key::K), "K");
        assert_eq!(name(gdk::Key::comma), ",");
        assert_eq!(name(gdk::Key::eacute), "é");
        assert_eq!(name(gdk::Key::F5), "F5");
        assert_eq!(name(gdk::Key::space), " ");
    }

    #[test]
    fn a_key_is_also_known_by_its_place() {
        let shift = gdk::ModifierType::SHIFT_MASK;
        // Shift+1 on a French keyboard.
        let press = key_press(gdk::Key::_1, 10, shift, true);
        assert_eq!((press.physical, press.shift), (Some('1'), true));
        let at = |code| key_press(gdk::Key::a, code, shift, true).physical;
        assert_eq!(
            [24, 45, 59, 61, 48, 49, 51].map(at),
            ['q', 'k', ',', '/', '\'', '`', '\\'].map(Some)
        );
        assert_eq!([9, 22, 36, 37, 50, 62, 66].map(at), [None; 7]);
        assert_eq!(key_press(gdk::Key::a, 24, shift, false).physical, None);
    }
}
