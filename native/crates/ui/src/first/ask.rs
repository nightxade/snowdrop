//! One question that has to be answered before the app can connect: where signal-cli is, or whose
//! it is.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib::markup_escape_text;
use gtk::prelude::*;
use snowdrop_app::Snowdrop;
use snowdrop_view::setup::{account_problem, path_problem, use_account, use_program};

use super::{Card, Shown, form};
use crate::context::Context;
use crate::controls::{Line, Variant, button, on_enter};
use crate::passphrase::labelled;

type Saving = std::pin::Pin<Box<dyn Future<Output = Result<(), String>>>>;

struct Question {
    label: &'static str,
    example: &'static str,
    done: &'static str,
    problem: fn(&str) -> Option<&'static str>,
    save: fn(&Rc<Snowdrop>, &str) -> Saving,
}

const PATH: Question = Question {
    label: "Path to signal-cli",
    example: "/usr/local/bin/signal-cli",
    done: "Use it",
    problem: path_problem,
    save: |app, path| Box::pin(use_program(app, path)),
};
const ACCOUNT: Question = Question {
    label: "Phone number",
    example: "+44 7700 900123",
    done: "Connect",
    problem: account_problem,
    save: |app, account| Box::pin(use_account(app, account)),
};

pub struct Ask {
    context: Context,
    question: Question,
    card: Card,
    line: Line,
    /// What is wrong is said once the user is done with the field.
    is_touched: Cell<bool>,
    is_busy: Cell<bool>,
}

impl Ask {
    /// There is no signal-cli to run; `why`, if that is known.
    pub fn for_path(context: &Context, why: Option<&str>) -> Rc<Self> {
        let why = why.unwrap_or("Snowdrop couldn’t find signal-cli.");
        let about = format!(
            "{} Builds of Snowdrop from its release page include signal-cli; this one doesn’t. \
             Install it (the <tt>Linux-native</tt> download needs no Java), then tell Snowdrop \
             where it is.",
            markup_escape_text(why)
        );
        Self::new(context, PATH, "signal-cli isn’t available", &about)
    }

    /// A signal-cli that was started for one account can't say which.
    pub fn for_account(context: &Context) -> Rc<Self> {
        let about = "This signal-cli daemon was started for a single account (with <tt>-a</tt>) \
                     and can’t tell Snowdrop which one. Enter the same phone number.";
        Self::new(context, ACCOUNT, "Which account is this?", about)
    }

    fn new(context: &Context, question: Question, title: &str, about: &str) -> Rc<Self> {
        let card = Card::new(None, title, "");
        card.about.set_markup(about);
        let line = Line::new(question.label, question.example);
        let field = labelled(question.label, &line);
        field.set_hexpand(true);
        let done = button(question.done, Variant::Primary);
        let form = form(&field, &done);
        card.add(&form);
        card.add(&card.error.0);
        let this = Rc::new(Self {
            context: context.clone(),
            question,
            card,
            line,
            is_touched: Cell::default(),
            is_busy: Cell::default(),
        });
        let on = |act: fn(&Rc<Self>)| {
            let with = Rc::downgrade(&this);
            move || {
                if let Some(this) = with.upgrade() {
                    act(&this);
                }
            }
        };
        let look = on(|this| {
            this.look();
        });
        this.line.on_change(move |_| look());
        let leave = on(|this| {
            this.is_touched.set(true);
            this.look();
        });
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(move |_| leave());
        this.line.text.add_controller(focus);
        let go = on(Self::go);
        on_enter(&form, go.clone());
        done.connect_clicked(move |_| go());
        this
    }

    /// Says what is wrong, and whether anything is.
    fn look(&self) -> bool {
        let problem = (self.question.problem)(&self.line.text.text());
        let said = problem.filter(|_| self.is_touched.get());
        self.line.say(said, said.is_some());
        problem.is_some()
    }

    fn go(self: &Rc<Self>) {
        self.is_touched.set(true);
        if self.look() || self.is_busy.replace(true) {
            return;
        }
        self.card.error.say(None);
        let saved = (self.question.save)(&self.context.app, &self.line.text.text());
        let this = Rc::clone(self);
        self.context.spawn(async move {
            let saved = saved.await;
            this.is_busy.set(false);
            match saved {
                Ok(()) => (this.context.start_over)(),
                Err(why) => this.card.error.say(Some(&why)),
            }
        });
    }
}

impl Shown for Ask {
    fn root(&self) -> &gtk::Box {
        &self.card.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.line.text.clone().upcast())
    }
}
