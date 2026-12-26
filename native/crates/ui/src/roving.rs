//! A list the keyboard enters once: Tab goes to one item of it and then on, the arrows go from
//! item to item.

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

/// The class of what the arrows stop at.
const ITEM: &str = "data-roving-item";

glib::wrapper! {
    pub struct Roving(ObjectSubclass<imp::Roving>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Roving {
    /// Around `child`, whose items [`make_item`] marked.
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let list: Self = glib::Object::new();
        child.set_parent(&list);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            list,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, held| {
                let held = held & gtk::accelerator_get_default_mod_mask();
                let shift = held == gdk::ModifierType::SHIFT_MASK;
                if (held.is_empty() || shift) && list.step(key) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        list.add_controller(keys);
        list
    }

    /// What Tab goes to; the first item if there is none.
    pub fn set_tab_stop(&self, item: Option<&gtk::Widget>) {
        self.imp().tab_stop.set(item);
    }

    /// Gives the focus to what Tab goes to. False if there is nothing.
    pub fn focus_tab_stop(&self) -> bool {
        let stop = self.imp().tab_stop.upgrade();
        stop.filter(|stop| stop.is_mapped() && stop.is_ancestor(self))
            .or_else(|| self.items().into_iter().next())
            .is_some_and(|item| item.grab_focus())
    }

    fn items(&self) -> Vec<gtk::Widget> {
        fn collect(widget: &gtk::Widget, items: &mut Vec<gtk::Widget>) {
            if widget.has_css_class(ITEM) {
                items.push(widget.clone());
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if widget.is_visible() {
                    collect(&widget, items);
                }
                child = widget.next_sibling();
            }
        }
        let mut items = Vec::new();
        collect(self.upcast_ref(), &mut items);
        items
    }

    fn step(&self, key: gdk::Key) -> bool {
        let items = self.items();
        let Some(last) = items.len().checked_sub(1) else {
            return false;
        };
        let current = items.iter().position(gtk::Widget::is_focus);
        let next = match (key, current) {
            (gdk::Key::End | gdk::Key::KP_End, _) => last,
            (gdk::Key::Down | gdk::Key::KP_Down, Some(at)) => last.min(at + 1),
            (gdk::Key::Up | gdk::Key::KP_Up, Some(at)) => at.saturating_sub(1),
            (
                gdk::Key::Home
                | gdk::Key::KP_Home
                | gdk::Key::Down
                | gdk::Key::KP_Down
                | gdk::Key::Up
                | gdk::Key::KP_Up,
                _,
            ) => 0,
            _ => return false,
        };
        // The scrolled window around it brings the focus into view.
        items[next].grab_focus();
        true
    }
}

/// Makes the arrows stop at `widget`.
pub fn make_item(widget: &impl IsA<gtk::Widget>) {
    widget.add_css_class(ITEM);
}

mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct Roving {
        pub(super) tab_stop: glib::WeakRef<gtk::Widget>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Roving {
        const NAME: &'static str = "SnowdropRoving";
        type Type = super::Roving;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Roving {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Roving {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            use gtk::DirectionType::{TabBackward, TabForward};
            let list = self.obj();
            match direction {
                TabForward | TabBackward if list.focus_child().is_some() => false,
                TabForward | TabBackward => list.focus_tab_stop(),
                _ => self.parent_focus(direction),
            }
        }
    }
}
