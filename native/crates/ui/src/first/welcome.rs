//! The first run: the choice between the user's account and the demo.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::Snowdrop;
use snowdrop_view::setup::{Next, use_demo, use_signal};

use super::{Shown, said};
use crate::context::Context;
use crate::controls::Alert;
use crate::icon::{Icon, Shape};
use crate::parts::name;

const LEDE: &str = "A quiet, private home for your Signal conversations: spaces for your groups, a \
                    sidebar for everything else, and a shortcut to all of it. Nothing leaves this \
                    computer.";
const HOW: &str = "Link this computer to your phone with a QR code. Nothing to install: Snowdrop \
                   runs signal-cli for you.";
const FOOTNOTE: &str = "Works with Signal through signal-cli. Snowdrop is an independent project, \
                        not made by or affiliated with Signal.";

pub struct Welcome {
    root: gtk::Box,
    account: gtk::Button,
}

/// Text in the middle, in lines of up to so many letters.
fn centred(class: &str, text: &str, longest: i32) -> gtk::Label {
    let label = said(class, text);
    label.set_xalign(0.5);
    label.set_justify(gtk::Justification::Center);
    label.set_halign(gtk::Align::Center);
    label.set_max_width_chars(longest);
    label.set_natural_wrap_mode(gtk::NaturalWrapMode::Word);
    label
}

fn choice() -> gtk::Button {
    let title = "Use your Signal account";
    let icon = gtk::Box::builder()
        .css_classes(["welcome-icon"])
        .halign(gtk::Align::Start)
        .build();
    let phone = Icon::new(Shape::Smartphone, 20);
    phone.set_hexpand(true);
    phone.set_halign(gtk::Align::Center);
    icon.append(&phone);
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["welcome-text"])
        .build();
    text.append(&said("welcome-title", title));
    text.append(&said("welcome-body", HOW));
    let inside = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["welcome-inside"])
        .build();
    inside.append(&icon);
    inside.append(&text);
    let button = gtk::Button::builder()
        .child(&inside)
        .css_classes(["welcome-choice"])
        .build();
    name(&button, title);
    button.update_property(&[gtk::accessible::Property::Description(HOW)]);
    button
}

fn demo() -> gtk::Button {
    let label = "Not ready to link? Try the demo first";
    let line = gtk::Box::builder()
        .css_classes(["welcome-demo-row"])
        .build();
    line.append(&Icon::new(Shape::Sparkles, 14));
    line.append(&gtk::Label::new(Some(label)));
    let button = gtk::Button::builder()
        .child(&line)
        .css_classes(["welcome-demo"])
        .halign(gtk::Align::Center)
        .build();
    name(&button, label);
    button
}

impl Welcome {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-column"])
            .build();
        root.append(&centred("welcome-lede", LEDE, 46));
        let choices = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["welcome-choices"])
            .build();
        let (account, demo) = (choice(), demo());
        choices.append(&account);
        let prompt = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["welcome-prompt"])
            .build();
        prompt.append(&demo);
        prompt.append(&centred("welcome-hint", "Nothing is sent anywhere.", 46));
        choices.append(&prompt);
        let error = Alert::new();
        error.0.add_css_class("first-error");
        choices.append(&error.0);
        root.append(&choices);
        root.append(&centred("welcome-footnote", FOOTNOTE, 52));

        let is_busy = Rc::<Cell<bool>>::default();
        let go = |choose: fn(&Rc<Snowdrop>) -> Choosing| {
            let (context, error, is_busy) = (context.clone(), error.clone(), Rc::clone(&is_busy));
            move |_: &gtk::Button| {
                if is_busy.replace(true) {
                    return;
                }
                let chosen = choose(&context.app);
                let (with, error, is_busy) = (context.clone(), error.clone(), Rc::clone(&is_busy));
                context.spawn(async move {
                    let chosen = chosen.await;
                    is_busy.set(false);
                    match chosen {
                        Ok(Next::Start) => with.connect(),
                        Ok(Next::StartOver) => (with.start_over)(),
                        Err(why) => error.say(Some(&why)),
                    }
                });
            }
        };
        account.connect_clicked(go(|app| Box::pin(use_signal(app))));
        demo.connect_clicked(go(|app| Box::pin(use_demo(app))));
        Self { root, account }
    }
}

type Choosing = std::pin::Pin<Box<dyn Future<Output = Result<Next, String>>>>;

impl Shown for Welcome {
    fn root(&self) -> &gtk::Box {
        &self.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.account.clone().upcast())
    }
}
