//! Writes a poll: a question, up to ten answers, and whether people may choose more than one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::State;
use gtk::gdk;
use gtk::prelude::*;
use snowdrop_domain::ConversationId;
use snowdrop_domain::poll::PollProblem;
use snowdrop_view::compose::{OptionId, PollDraft, poll_problem_text};

use crate::context::Context;
use crate::controls::{Line, Switch, Variant, button, heading};
use crate::icon::Shape;
use crate::keyed::{Drawn, Keyed};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::{icon_button, name};
use crate::style::Mark;

pub struct NewPoll(Rc<Inner>);

struct Inner {
    context: Context,
    chat: ConversationId,
    frame: Frame,
    question: Line,
    options: RefCell<Keyed<OptionId, OptionRow>>,
    error: gtk::Label,
    send: gtk::Button,
    draft: RefCell<PollDraft>,
    problem: Cell<Option<PollProblem>>,
}

/// One answer, as it is drawn.
struct Answer {
    id: OptionId,
    number: usize,
    text: String,
    left: Option<String>,
    removable: bool,
    missing: bool,
}

struct OptionRow {
    root: gtk::Box,
    line: Line,
    remove: gtk::Button,
}

impl NewPoll {
    pub fn new(context: &Context, chat: &ConversationId) -> Rc<Self> {
        let frame = Frame::new(Size::Medium, gtk::AccessibleRole::Dialog);
        frame.say("New poll", None);
        let form = &frame.body;
        form.hook("poll-create");
        form.add_css_class("poll-form");
        let draft = context.polls.of(chat);
        let question = Line::new("Question", "Ask a question");
        question.root.add_css_class("poll-ask");
        question.root.prepend(&heading("Question"));
        form.append(&question.root);
        let column = |class: &str| {
            gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes([class])
                .build()
        };
        let group = column("labelled");
        group.set_accessible_role(gtk::AccessibleRole::Group);
        name(&group, "Options");
        let rows = column("poll-answers");
        group.append(&heading("Options"));
        group.append(&rows);
        form.append(&group);
        let many = Switch::new("Allow multiple votes", draft.allow_multiple);
        form.append(&many.root);
        let error = gtk::Label::builder()
            .css_classes(["poll-error"])
            .accessible_role(gtk::AccessibleRole::Alert)
            .xalign(0.0)
            .visible(false)
            .build();
        form.append(&error);
        let (cancel, send) = (
            button("Cancel", Variant::Ghost),
            button("Send", Variant::Primary),
        );
        frame.end_with(&[&cancel, &send]);
        let with = context.clone();
        cancel.connect_clicked(move |_| dismiss(&with));
        let inner = Rc::new(Inner {
            context: context.clone(),
            chat: chat.clone(),
            frame,
            question,
            options: RefCell::new(Keyed::new(rows)),
            error,
            send,
            draft: RefCell::new(draft),
            problem: Cell::default(),
        });
        inner.listen(&many);
        inner.draw();
        Rc::new(Self(inner))
    }
}

impl Dialog for NewPoll {
    fn frame(&self) -> &Frame {
        &self.0.frame
    }

    fn first(&self) -> gtk::Widget {
        self.0.question.text.clone().upcast()
    }

    /// It goes with its chat, and waits there.
    fn refresh(&self) -> bool {
        let Inner { context, chat, .. } = &*self.0;
        let is_here = context.app.stores.ui.get().selected() == Some(chat);
        is_here && context.on_composer(|_| {})
    }
}

impl Inner {
    fn listen(self: &Rc<Self>, many: &Switch) {
        let this = Rc::downgrade(self);
        self.question.on_change(move |text| {
            if let Some(this) = this.upgrade() {
                this.change(|draft| draft.ask(text));
            }
        });
        let this = Rc::downgrade(self);
        self.question.text.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                this.focus_at(0);
            }
        });
        let this = Rc::downgrade(self);
        many.on_change(move |on| {
            if let Some(this) = this.upgrade() {
                this.change(|draft| draft.allow_multiple = on);
            }
        });
        let this = Rc::downgrade(self);
        self.send.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.send();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            let sends = is_enter && held.contains(gdk::ModifierType::CONTROL_MASK);
            if let Some(this) = this.upgrade().filter(|_| sends) {
                this.send();
            }
            sends.into()
        });
        self.frame.body.add_controller(keys);
    }

    fn change<T>(self: &Rc<Self>, change: impl FnOnce(&mut PollDraft) -> T) -> T {
        let result = change(&mut self.draft.borrow_mut());
        self.context.polls.keep(&self.chat, &self.draft.borrow());
        self.problem.set(None);
        self.draw();
        result
    }

    fn draw(self: &Rc<Self>) {
        let draft = self.draft.borrow().clone();
        let problem = self.problem.get();
        let is_of_question = matches!(
            problem,
            Some(PollProblem::QuestionMissing | PollProblem::QuestionTooLong)
        );
        let text = problem.map(poll_problem_text);
        self.question.set_text(draft.question());
        let hint = draft.question_left();
        let error = text.filter(|_| is_of_question);
        self.question
            .say(error.or(hint.as_deref()), error.is_some());
        let of_options = text.filter(|_| !is_of_question);
        self.error.set_text(of_options.unwrap_or_default());
        self.error.set_visible(of_options.is_some());
        self.send.set_sensitive(draft.is_started());
        let answers: Vec<_> = draft
            .options()
            .iter()
            .zip(1..)
            .map(|(option, number)| Answer {
                id: option.id,
                number,
                text: option.text.clone(),
                left: PollDraft::option_left(option),
                removable: draft.is_removable(option),
                missing: of_options.is_some() && option.text.trim().is_empty(),
            })
            .collect();
        let answers = answers.iter().map(|answer| (answer.id, answer));
        self.options
            .borrow_mut()
            .show(answers, |answer| self.row(answer.id));
    }

    fn row(self: &Rc<Self>, id: OptionId) -> OptionRow {
        let line = Line::new("", "");
        line.root.set_hexpand(true);
        let remove = icon_button(Shape::X, "", "poll-remove");
        remove.set_valign(gtk::Align::Start);
        let root = gtk::Box::builder().css_classes(["poll-option"]).build();
        root.append(&line.root);
        root.append(&remove);
        let this = Rc::downgrade(self);
        line.on_change(move |text| {
            if let Some(this) = this.upgrade() {
                let next = this.edit(|draft| draft.edit(id, text));
                this.focus_later(next);
            }
        });
        let this = Rc::downgrade(self);
        line.text.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                let options = this.draft.borrow().options().to_vec();
                let at = options.iter().position(|option| option.id == id);
                this.focus_at(at.unwrap_or(0) + 1);
            }
        });
        let this = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                let next = this.edit(|draft| draft.remove(id));
                this.focus_later(next);
            }
        });
        OptionRow { root, line, remove }
    }

    /// Answers with what the focus goes to, if what it is on went.
    fn edit(
        self: &Rc<Self>,
        edit: impl FnOnce(&mut PollDraft) -> Option<OptionId>,
    ) -> Option<OptionId> {
        let next = edit(&mut self.draft.borrow_mut());
        if let Some(next) = next {
            // Before what it is on goes.
            self.focus(next);
        }
        self.change(|_| ());
        next
    }

    /// It may only be there now.
    fn focus_later(&self, id: Option<OptionId>) {
        if let Some(id) = id {
            self.focus(id);
        }
    }

    fn focus(&self, id: OptionId) {
        let text = {
            let options = self.options.borrow();
            let row = options.shown().iter().find(|(of, _)| *of == id);
            row.map(|(_, row)| row.line.text.clone())
        };
        if let Some(text) = text {
            text.grab_focus_without_selecting();
            text.set_position(-1);
        }
    }

    /// The last one, if there are not as many.
    fn focus_at(&self, at: usize) {
        let id = {
            let draft = self.draft.borrow();
            let option = draft.options().get(at).or(draft.options().last());
            option.map(|option| option.id)
        };
        self.focus_later(id);
    }

    fn send(self: &Rc<Self>) {
        if !self.draft.borrow().is_started() {
            return;
        }
        let checked = self.draft.borrow().check();
        match checked {
            Ok(poll) => {
                self.context.polls.forget(&self.chat);
                dismiss(&self.context);
                self.context
                    .on_composer(|composer| composer.send_poll(poll.clone()));
            }
            Err(problem) => {
                self.problem.set(Some(problem));
                self.draw();
                // Straight to what needs putting right.
                match problem {
                    PollProblem::QuestionMissing | PollProblem::QuestionTooLong => {
                        self.question.text.grab_focus();
                    }
                    _ => self.focus_later(self.draft.borrow().first_blank()),
                }
            }
        }
    }
}

impl Drawn<Answer> for OptionRow {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, answer: &Answer) {
        let label = format!("Option {}", answer.number);
        name(&self.line.text, &label);
        self.line.text.set_placeholder_text(Some(&label));
        self.line.set_text(&answer.text);
        self.line.say(answer.left.as_deref(), false);
        self.line.field.mark("invalid", answer.missing);
        let invalid = if answer.missing {
            gtk::AccessibleInvalidState::True
        } else {
            gtk::AccessibleInvalidState::False
        };
        self.line.text.update_state(&[State::Invalid(invalid)]);
        // It keeps its place, so that all lines are as long.
        self.remove
            .set_opacity(if answer.removable { 1.0 } else { 0.0 });
        self.remove.set_sensitive(answer.removable);
        crate::parts::set_label(&self.remove, &format!("Remove option {}", answer.number));
    }
}
