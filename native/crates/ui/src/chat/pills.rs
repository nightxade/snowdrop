//! The two pills over the messages: what is new above, and the way to the latest.

use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::Pills;

use crate::boxed;
use crate::icon::{Icon, Shape};
use crate::style::Mark;

pub struct Floating {
    pub news: gtk::Box,
    pub latest: gtk::Button,
    says_news: gtk::Label,
    says_latest: gtk::Label,
}

/// What a press on them does.
pub struct Presses {
    pub go_to_news: Rc<dyn Fn()>,
    pub mark_read: Rc<dyn Fn()>,
    pub go_to_latest: Rc<dyn Fn()>,
}

impl Floating {
    pub fn new(presses: Presses) -> Self {
        let says_news = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let jump = button("bar-jump", &says_news, presses.go_to_news);
        jump.set_hexpand(true);
        let read = gtk::Box::builder().css_classes(["line"]).build();
        read.append(&boxed::sign("in-short", "mark read"));
        let whole = gtk::Label::new(Some("Mark as read"));
        let checks = Icon::new(Shape::CheckCheck, 16);
        for part in [whole.upcast_ref::<gtk::Widget>(), checks.upcast_ref()] {
            boxed::never(part);
            read.append(part);
        }
        let news = gtk::Box::builder()
            .css_classes(["news-bar"])
            .valign(gtk::Align::Start)
            .overflow(gtk::Overflow::Hidden)
            .visible(false)
            .build();
        news.hook("new-messages-bar");
        boxed::follow(&news, |news, is_boxed| {
            news.set_halign(if is_boxed {
                gtk::Align::End
            } else {
                gtk::Align::Fill
            });
        });
        news.append(&jump);
        news.append(&boxed::sign("bar-separator", "│"));
        news.append(&button("bar-read", &read, presses.mark_read));

        let says_latest = gtk::Label::new(None);
        let line = gtk::Box::builder().css_classes(["line"]).build();
        line.append(&says_latest);
        let arrow = Icon::new(Shape::ArrowDown, 16);
        boxed::never(&arrow);
        line.append(&arrow);
        let latest = button("jump", &line, presses.go_to_latest);
        boxed::follow(&latest, |latest, is_boxed| {
            latest.set_halign(if is_boxed {
                gtk::Align::End
            } else {
                gtk::Align::Center
            });
        });
        latest.set_valign(gtk::Align::End);
        latest.set_visible(false);
        latest.set_tooltip_text(Some("Jump to latest"));
        latest.hook("jump-to-present");
        Self {
            news,
            latest,
            says_news,
            says_latest,
        }
    }

    pub fn draw(&self, pills: &Pills) {
        if let Some(news) = &pills.news {
            self.says_news.set_text(news);
        }
        self.news.set_visible(pills.news.is_some());
        if let Some(latest) = &pills.latest {
            self.says_latest.set_text(&latest.label);
            self.latest.mark("new", latest.has_news);
        }
        self.latest.set_visible(pills.latest.is_some());
    }
}

fn button(class: &str, child: &impl IsA<gtk::Widget>, press: Rc<dyn Fn()>) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes([class])
        .child(child)
        .build();
    button.connect_clicked(move |_| press());
    button
}
