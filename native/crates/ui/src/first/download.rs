//! There is no signal-cli yet: it is downloaded here.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::signal_cli::Received;
use snowdrop_view::setup::{Arriving, Download, how_far};

use super::disclosure::disclosure;
use super::{Card, Shown, actions, said};
use crate::controls::{Doer, Variant, button};
use crate::icon::{Icon, Shape};
use crate::meter::Meter;
use crate::parts::muted_note;

pub struct GetSignalCli {
    parts: Rc<Parts>,
    _watching: Subscription,
}

struct Parts {
    download: Download,
    card: Card,
    begin: Doer,
    coming: gtk::Box,
    meter: Meter,
    so_far: gtk::Label,
    cancel: gtk::Button,
    starting: gtk::Box,
    details: gtk::Button,
    detail: gtk::Label,
    again: Doer,
    was: Cell<Option<std::mem::Discriminant<Arriving>>>,
}

impl GetSignalCli {
    pub fn new(download: Download) -> Self {
        let card = Card::new(None, "Get signal-cli", &download.about());
        let begin = Doer::new(
            Shape::CloudDownload,
            "Download and continue",
            Variant::Primary,
        );

        let coming = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-waiting"])
            .build();
        let meter = Meter::of_progress("Downloading signal-cli");
        meter.root.set_visible(true);
        let so_far = said("first-so-far", "");
        let cancel = button("Cancel", Variant::Ghost);
        coming.append(&meter.root);
        coming.append(&so_far);
        coming.append(&actions(&[&cancel]));
        card.add(&coming);

        let starting = gtk::Box::builder()
            .css_classes(["first-status"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        let icon = Icon::new(Shape::Loader, 16);
        crate::style::Mark::mark(&icon, "spinning", true);
        starting.append(&icon);
        starting.append(&said("first-status-text", "Starting signal-cli…"));
        card.add(&starting);

        card.add(&card.error.0);
        let detail = muted_note("");
        detail.set_selectable(true);
        let details = disclosure("Details", &detail);
        card.add(&details);
        card.add(&detail);
        let again = Doer::new(Shape::RotateCw, "Try again", Variant::Primary);
        card.end_with(&[&begin.button, &again.button]);

        for button in [&begin, &again] {
            let download = download.clone();
            button.on_press(move |_| download.start());
        }
        let with = download.clone();
        cancel.connect_clicked(move |_| with.cancel());
        let parts = Rc::new(Parts {
            download,
            card,
            begin,
            coming,
            meter,
            so_far,
            cancel,
            starting,
            details,
            detail,
            again,
            was: Cell::default(),
        });
        let with = Rc::downgrade(&parts);
        let watching = parts.download.now.watch(Clone::clone, move |now| {
            if let Some(parts) = with.upgrade() {
                parts.draw(now);
            }
        });
        Self {
            parts,
            _watching: watching,
        }
    }
}

impl Parts {
    fn draw(&self, now: &Arriving) {
        let received = match now {
            Arriving::Downloading(received) => *received,
            _ => Received::default(),
        };
        self.so_far.set_text(&how_far(received));
        self.fill(received);
        let step = std::mem::discriminant(now);
        if self.was.replace(Some(step)) == Some(step) {
            return;
        }
        let is_idle = matches!(now, Arriving::NotYet);
        let is_coming = matches!(now, Arriving::Downloading(_));
        let (why, detail) = match now {
            Arriving::Failed { why, detail } => (Some(why.as_str()), detail.as_deref()),
            _ => (None, None),
        };
        self.card.about.set_visible(is_idle || why.is_some());
        self.card.error.say(why);
        self.detail.set_text(detail.unwrap_or_default());
        self.details.set_visible(detail.is_some());
        if detail.is_none() {
            self.detail.set_visible(false);
        }
        self.coming.set_visible(is_coming);
        self.starting.set_visible(matches!(now, Arriving::Starting));
        // What had the focus goes, so what comes gets it first.
        self.begin.button.set_visible(is_idle);
        self.again.button.set_visible(why.is_some());
        if let Some(first) = self.first() {
            first.grab_focus();
        }
    }

    #[allow(clippy::cast_precision_loss, reason = "a share of a bar")]
    fn fill(&self, received: Received) {
        match received.total {
            Some(total) if total > 0 => self.meter.fill(received.bytes as f64 / total as f64),
            // It moves on with what comes.
            _ if received.bytes > 0 => self.meter.root.pulse(),
            _ => self.meter.fill(0.0),
        }
    }

    fn first(&self) -> Option<gtk::Widget> {
        match *self.download.now.get() {
            Arriving::NotYet => Some(self.begin.button.clone().upcast()),
            Arriving::Downloading(_) => Some(self.cancel.clone().upcast()),
            Arriving::Starting => None,
            Arriving::Failed { .. } => Some(self.again.button.clone().upcast()),
        }
    }
}

impl Shown for GetSignalCli {
    fn root(&self) -> &gtk::Box {
        &self.parts.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        self.parts.first()
    }
}
