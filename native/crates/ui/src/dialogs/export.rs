//! What is told and asked before a file with every message is written.

use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::storage::Secret;
use snowdrop_view::encryption::Purpose;

use crate::context::Context;
use crate::controls::{Segments, Variant, button, on_enter};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::muted_note;
use crate::passphrase::NewPassphrase;

const WARNING: &str = "It includes message text, names, phone numbers and reactions. Keep the \
    file somewhere private, and delete it when you no longer need it. Snowdrop can’t import it \
    again yet, so it’s a copy for your own records, not a restore point.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Encrypted,
    Plain,
}

/// Without a passphrase it is to be written in the open.
type Export = Box<dyn Fn(Option<Secret>)>;

pub struct ExportHistory {
    context: Context,
    frame: Frame,
    fields: Rc<NewPassphrase>,
    cancel: gtk::Button,
    sealed: gtk::Button,
    plain: gtk::Button,
    can_encrypt: bool,
    export: Export,
}

impl ExportHistory {
    pub fn new(
        context: &Context,
        can_encrypt: bool,
        export: impl Fn(Option<Secret>) + 'static,
    ) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        let about = if can_encrypt {
            "The file contains your messages. Unless you encrypt it, anyone who has it can read \
             them."
        } else {
            "The file contains your messages, and anyone who has it can read them."
        };
        frame.say("Export message history", Some(about));
        let warning = muted_note(WARNING);
        warning.set_css_classes(&["warning-note"]);
        frame.body.append(&warning);

        let cancel = button("Cancel", Variant::Ghost);
        let sealed = button("Export encrypted", Variant::Primary);
        let plain = button("Export unencrypted", Variant::Danger);
        let go = sealed.clone();
        let fields = NewPassphrase::new("Passphrase", Purpose::Export, move |is_wrong| {
            go.set_sensitive(!is_wrong);
        });
        let choose = muted_note(
            "Choose a passphrase. You’ll need it to open the file, and Snowdrop can’t recover it \
             if it’s lost.",
        );
        fields.root.prepend(&choose);
        let open = muted_note("Unencrypted, the file is plain JSON that any program can read.");

        let turn = {
            let (fields, open) = (fields.root.clone(), open.clone());
            let (sealed, plain) = (sealed.clone(), plain.clone());
            move |kind: Kind| {
                let is_sealed = kind == Kind::Encrypted;
                for widget in [fields.upcast_ref::<gtk::Widget>(), sealed.upcast_ref()] {
                    widget.set_visible(is_sealed);
                }
                for widget in [open.upcast_ref::<gtk::Widget>(), plain.upcast_ref()] {
                    widget.set_visible(!is_sealed);
                }
            }
        };
        if can_encrypt {
            turn(Kind::Encrypted);
            let choices = [(Kind::Encrypted, "Encrypted"), (Kind::Plain, "Unencrypted")];
            let kinds = Segments::new("Export format", &choices, Kind::Encrypted);
            kinds.on_change(turn);
            frame.body.append(&kinds.root);
        } else {
            turn(Kind::Plain);
        }
        frame.body.append(&fields.root);
        frame.body.append(&open);
        frame.end_with(&[&cancel, &sealed, &plain]);

        let this = Rc::new(Self {
            context: context.clone(),
            frame,
            fields,
            cancel,
            sealed,
            plain,
            can_encrypt,
            export: Box::new(export),
        });
        this.listen();
        this
    }

    fn listen(self: &Rc<Self>) {
        let on = |button: &gtk::Button, act: fn(&Self)| {
            let this = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            });
        };
        on(&self.cancel, |this| {
            this.fields.clear();
            this.context.over.close();
        });
        on(&self.sealed, Self::seal);
        on(&self.plain, |this| this.go(None));
        let this = Rc::downgrade(self);
        // Only from the fields: writing it in the open takes the button.
        on_enter(&self.fields.root, move || {
            if let Some(this) = this.upgrade() {
                this.seal();
            }
        });
    }

    fn seal(&self) {
        match self.fields.take() {
            Some(passphrase) => self.go(Some(passphrase)),
            None => self.sealed.set_sensitive(false),
        }
    }

    fn go(&self, passphrase: Option<Secret>) {
        self.fields.clear();
        self.context.over.close();
        (self.export)(passphrase);
    }
}

impl Dialog for ExportHistory {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        if self.can_encrypt {
            self.fields.first().clone().upcast()
        } else {
            self.cancel.clone().upcast()
        }
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        false
    }
}
