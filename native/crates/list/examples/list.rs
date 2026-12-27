//! A chat-like list to try the widget on. Keys: `a` a row arrives, `p` 50 older ones, `g` a row
//! above the view grows, `s` it shrinks, `m` go to row 200, `e` go to the end, `f` focus row 200,
//! `d` what arrives is not to be followed any more.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_list::{Align, List, RowKey};

fn key(n: i32) -> RowKey {
    n.to_string().into()
}

fn row(text: &str) -> gtk::Widget {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        // Only a selectable label takes the focus.
        .selectable(true)
        .css_classes(["row"])
        .build()
        .upcast()
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("local.snowdrop.list"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    app.connect_activate(|app| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        let made = Rc::new(Cell::new(0));
        let repeats: Rc<RefCell<HashMap<i32, usize>>> = Rc::default();
        let list = List::new(glib::clone!(
            #[strong]
            made,
            #[strong]
            repeats,
            move |key| {
                made.set(made.get() + 1);
                let n: i32 = key.parse().expect("keys are numbers");
                let words = n.rem_euclid(23).unsigned_abs() as usize;
                let text = "lorem ipsum dolor ".repeat(*repeats.borrow().get(&n).unwrap_or(&words));
                row(&format!("{n} {text}"))
            }
        ));
        list.set_space_after(20.0);
        let rows = Rc::new(RefCell::new((0..400).collect::<Vec<i32>>()));
        let show = {
            let (list, rows) = (list.clone(), Rc::clone(&rows));
            move || list.set_rows(rows.borrow().iter().copied().map(key).collect())
        };
        show();

        let info = gtk::Label::builder().css_classes(["info"]).build();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let presses = Cell::new(0);
        keys.connect_key_pressed(glib::clone!(
            #[strong]
            list,
            #[weak]
            info,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, pressed, _, _| {
                match pressed {
                    gdk::Key::a => rows.borrow_mut().push(1000 + presses.get()),
                    gdk::Key::b => {
                        rows.borrow_mut().push(2000 + presses.get());
                        show();
                        rows.borrow_mut().push(3000 + presses.get());
                    }
                    gdk::Key::p => {
                        rows.borrow_mut().splice(0..0, -50..0);
                    }
                    gdk::Key::g | gdk::Key::s => {
                        let words = if pressed == gdk::Key::g { 200 } else { 0 };
                        repeats.borrow_mut().insert(199, words);
                        list.remake_row(&key(199));
                    }
                    gdk::Key::m => list.go_to(&key(200), Align::Center),
                    gdk::Key::n => list.go_to(&key(200), Align::Nearest),
                    gdk::Key::u => list.scroll_by(-200.0),
                    gdk::Key::t => {
                        list.go_to(&key(200), Align::Center);
                        list.scroll_by(-40.0);
                    }
                    gdk::Key::e => list.go_to_end(),
                    gdk::Key::d => list.set_follows(false),
                    gdk::Key::f => {
                        let row = list.row(&key(200)).expect("it is in view");
                        assert!(row.grab_focus());
                    }
                    _ => return glib::Propagation::Proceed,
                }
                show();
                presses.set(presses.get() + 1);
                let (presses, made) = (presses.get(), Rc::clone(&made));
                // Say so only once the list has been laid out again.
                info.add_tick_callback(move |info, _| {
                    info.set_text(&format!("{presses} done, {} made", made.get()));
                    glib::ControlFlow::Break
                });
                glib::Propagation::Stop
            }
        ));

        let scrolled = gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .css_classes(["scroller"])
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&scrolled);
        content.append(&info);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .child(&content)
            .build();
        window.add_controller(keys);
        window.maximize();
        window.present();
    });
    app.run()
}
