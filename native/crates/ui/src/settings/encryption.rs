//! The part of the privacy page about the encryption on this computer. It is there only where the
//! app encrypts something.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::storage::{Methods, StorageStatus};
use snowdrop_view::settings::encryption::{
    Encryption, IS_LAST, Known, how_it_unlocks, passphrase, recovery_key,
};

use super::rows::{Content, Row, Section, Tone, Way};
use crate::context::Context;
use crate::controls::{Doer, Variant, button};
use crate::dialogs::confirm::{Ask, Manner, Next, ask, ask_then};
use crate::dialogs::erase::Erase;
use crate::dialogs::passphrase::SetPassphrase;
use crate::dialogs::recovery::Reveal;
use crate::icon::Shape;
use crate::parts::hover_button;

const OUTSIDE: &str = "signal-cli’s data is managed outside Snowdrop (an external daemon, or a \
    configured override) and isn’t encrypted by Snowdrop. Everything described above still is.";

struct Rows {
    context: Context,
    encryption: Encryption,
    status: Row,
    recovery: Row,
    create: Doer,
    reminder: gtk::Box,
    is_reminded: Cell<bool>,
    remove: Row,
    remove_key: gtk::Button,
    passphrase: Row,
    set_passphrase: gtk::Button,
    remove_passphrase: gtk::Button,
    keyring: Row,
    save_again: Doer,
    erase: Row,
}

pub fn add(context: &Context, page: &mut Content, encryption: Encryption) {
    let row = |id| Row::new(context, id, Way::Beside);
    let status = Row::new(context, "privacy.encryptionStatus", Way::Below);
    page.section(Some("Encryption")).add(&status);

    let section = page.section(Some("Recovery key"));
    let (reminder, dismiss) = remind(&section);
    let create = Doer::new(Shape::Key, "Create recovery key", Variant::Secondary);
    let recovery = row("privacy.recoveryKey").with(&create.button);
    let remove_key = button("Remove…", Variant::Danger);
    let remove = row("privacy.removeRecoveryKey").with(&remove_key);
    section.add(&recovery);
    section.add(&remove);

    let set_passphrase = button("", Variant::Secondary);
    let remove_passphrase = button("Remove…", Variant::Danger);
    let both = gtk::Box::builder().css_classes(["setting-buttons"]).build();
    both.append(&set_passphrase);
    both.append(&remove_passphrase);
    let passphrase = row("privacy.passphrase").with(&both);
    page.section(Some("Passphrase")).add(&passphrase);

    let save_again = Doer::new(Shape::Key, "Re-save", Variant::Secondary);
    let keyring = row("privacy.keyring")
        .about(
            "After switching keyring apps (or recovering one that was wiped), save Snowdrop's key \
             to it again.",
        )
        .with(&save_again.button);
    page.section(Some("Keyring")).add(&keyring);

    let erase_all = Doer::new(Shape::Trash, "Erase…", Variant::Danger);
    let erase = row("privacy.eraseAll")
        .about(
            "Deletes this computer's encrypted keys, signal-cli data and Snowdrop's own settings, \
             for good.",
        )
        .with(&erase_all.button);
    page.section(Some("Danger zone")).add(&erase);

    let rows = Rc::new(Rows {
        context: context.clone(),
        encryption,
        status,
        recovery,
        create,
        reminder,
        is_reminded: Cell::new(true),
        remove,
        remove_key,
        passphrase,
        set_passphrase,
        remove_passphrase,
        keyring,
        save_again,
        erase,
    });
    let on = |button: &gtk::Button, act: fn(&Rc<Rows>)| {
        let rows = Rc::downgrade(&rows);
        button.connect_clicked(move |_| {
            if let Some(rows) = rows.upgrade() {
                act(&rows);
            }
        });
    };
    on(&dismiss, |rows| {
        rows.create.button.grab_focus();
        rows.is_reminded.set(false);
        rows.draw();
    });
    on(&rows.create.button, Rows::make_key);
    on(&rows.remove_key, Rows::remove_key);
    on(&rows.set_passphrase, |rows| {
        let has_one = rows.methods().passphrase;
        let dialog = SetPassphrase::new(&rows.context, &rows.encryption, has_one);
        rows.context.over.open(dialog);
    });
    on(&rows.remove_passphrase, Rows::remove_passphrase);
    on(&rows.save_again.button, Rows::save_again);
    on(&erase_all.button, |rows| {
        let dialog = Erase::new(&rows.context, &rows.encryption);
        rows.context.over.open(dialog);
    });
    rows.draw();
    let draw = Rc::downgrade(&rows);
    page.hold(rows.encryption.known.subscribe(move || {
        if let Some(rows) = draw.upgrade() {
            rows.draw();
        }
    }));
    page.hold(rows);
}

/// Without a recovery key, losing the keyring is losing everything.
fn remind(section: &Section) -> (gtk::Box, gtk::Button) {
    let root = gtk::Box::builder()
        .css_classes(["setting-reminder"])
        .build();
    let text = gtk::Label::builder()
        .label(
            "A recovery key lets Snowdrop unlock your data if you switch keyrings or reinstall — \
             without one, losing the keyring means starting fresh.",
        )
        .xalign(0.0)
        .wrap(true)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .hexpand(true)
        .build();
    let dismiss = hover_button(Shape::X, "Dismiss");
    dismiss.set_valign(gtk::Align::Start);
    root.append(&text);
    root.append(&dismiss);
    section.lead(&root);
    (root, dismiss)
}

impl Rows {
    fn methods(&self) -> Methods {
        match &*self.encryption.known.get() {
            Known::Is(status) => status.methods,
            Known::NotYet | Known::Failed(_) => Methods::default(),
        }
    }

    fn draw(&self) {
        let known = self.encryption.known.get().clone();
        let is_known = matches!(known, Known::Is(_));
        for row in [&self.recovery, &self.passphrase, &self.keyring, &self.erase] {
            row.set_wanted(is_known);
        }
        self.remove.set_wanted(false);
        match known {
            Known::NotYet => self.status.say("Checking…"),
            Known::Failed(why) => {
                self.status.say("");
                self.status.note(Tone::Danger, Some(&why));
            }
            Known::Is(status) => self.show(status),
        }
    }

    fn show(&self, status: StorageStatus) {
        self.status.say(&how_it_unlocks(&status));
        let outside = status.is_outside.then_some(OUTSIDE);
        self.status
            .note_with(Shape::ShieldAlert, Tone::Warning, outside);

        let key = recovery_key(status.methods);
        self.reminder
            .set_visible(!key.is_set && self.is_reminded.get());
        self.recovery.say(key.about);
        self.create.say(key.change);
        self.remove.set_wanted(key.is_set);
        self.remove.say(if key.is_last {
            "This is the only way left to unlock Snowdrop — add a keyring or passphrase first."
        } else {
            "You won't be able to use it to unlock your data any more."
        });
        let passphrase = passphrase(status.methods);
        self.passphrase.say(passphrase.about);
        self.set_passphrase.set_label(passphrase.change);
        self.remove_passphrase.set_visible(passphrase.is_set);
        for (button, is_last) in [
            (&self.remove_key, key.is_last),
            (&self.remove_passphrase, passphrase.is_last),
        ] {
            button.set_sensitive(!is_last);
            button.set_tooltip_text(is_last.then_some(IS_LAST));
        }
    }

    fn make_key(self: &Rc<Self>) {
        self.recovery.note(Tone::Info, None);
        if self.methods().recovery {
            self.replace_key();
            return;
        }
        if self.create.is_busy() {
            return;
        }
        self.create.set_busy(true);
        let (this, made) = (Rc::clone(self), self.encryption.create_recovery());
        let work = async move {
            let made = made.await;
            this.create.set_busy(false);
            match made {
                // The page may have been left meanwhile. The key was not written yet.
                Ok(_) if !this.recovery.root().is_mapped() => {}
                Ok(key) => {
                    let reveal = Reveal::new(&this.context, &this.encryption, &key);
                    this.context.over.open(reveal);
                }
                Err(why) => this.recovery.note(Tone::Danger, Some(&why)),
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }

    fn replace_key(&self) {
        let question = Ask {
            title: "Replace recovery key?",
            body: "The old key keeps working until you confirm you've saved the new one. Then it \
                   stops: anyone who saved the old key won't be able to use it any more.",
            confirm: "Create new key",
            busy: "Create new key",
            manner: Manner::Careful,
        };
        let (context, encryption) = (self.context.clone(), self.encryption.clone());
        ask_then(&self.context, &question, move || {
            let (context, encryption) = (context.clone(), encryption.clone());
            Box::pin(async move {
                let key = encryption.create_recovery().await?;
                Ok(Next::Open(Reveal::new(&context, &encryption, &key)))
            })
        });
    }

    fn remove_key(self: &Rc<Self>) {
        let question = Ask {
            title: "Remove recovery key?",
            body: "Without it, losing the keyring means starting fresh: re-linking and losing \
                   this computer's message history.",
            confirm: "Remove",
            busy: "Remove",
            manner: Manner::Danger,
        };
        let (encryption, over) = (self.encryption.clone(), self.context.over.clone());
        let create = self.create.button.clone();
        ask(&self.context, &question, move || {
            let (removed, over, create) =
                (encryption.remove_recovery(), over.clone(), create.clone());
            Box::pin(async move {
                removed.await?;
                // The button that asked is gone with the key.
                over.go_back_to(create.upcast_ref());
                Ok(())
            })
        });
    }

    fn remove_passphrase(self: &Rc<Self>) {
        let question = Ask {
            title: "Remove passphrase?",
            body: "Snowdrop will no longer ask for it at launch. Make sure a keyring or recovery \
                   key can still unlock your data.",
            confirm: "Remove",
            busy: "Remove",
            manner: Manner::Danger,
        };
        let (encryption, over) = (self.encryption.clone(), self.context.over.clone());
        let add = self.set_passphrase.clone();
        ask(&self.context, &question, move || {
            let (removed, over, add) = (encryption.set_passphrase(None), over.clone(), add.clone());
            Box::pin(async move {
                removed.await?;
                over.go_back_to(add.upcast_ref());
                Ok(())
            })
        });
    }

    fn save_again(self: &Rc<Self>) {
        if self.save_again.is_busy() {
            return;
        }
        self.save_again.set_busy(true);
        self.keyring.note(Tone::Info, None);
        let (this, saved) = (Rc::clone(self), self.encryption.enroll_keyring());
        let work = async move {
            let saved = saved.await;
            this.save_again.set_busy(false);
            match saved {
                Ok(()) => {
                    let row = &this.keyring;
                    row.note_with(Shape::CircleCheck, Tone::Success, Some("Saved."));
                }
                Err(why) => this.keyring.note(Tone::Danger, Some(&why)),
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}
