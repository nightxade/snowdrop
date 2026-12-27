//! Text that is being written in a chat: what is in the field, who it mentions, and what is offered
//! for it.

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::Emitter;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::conversation::DraftMention;
use snowdrop_domain::{ContactId, ConversationId};

use super::mentions::{Edit, Written};
use super::suggest::{Offered, Suggestion, Suggestions};

pub struct Writing {
    /// The user changed the text.
    pub changed: Emitter<()>,
    /// The text is another one than the user wrote: the field is to show it.
    pub replaced: Emitter<()>,
    app: Rc<Snowdrop>,
    chat: ConversationId,
    order: Rc<TitleOrder>,
    written: RefCell<Written>,
    /// "/me" and the like can be written here.
    has_commands: bool,
    suggestions: RefCell<Suggestions>,
}

impl fmt::Debug for Writing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Writing").finish_non_exhaustive()
    }
}

impl Writing {
    pub fn new(
        app: &Rc<Snowdrop>,
        chat: ConversationId,
        order: Rc<TitleOrder>,
        written: Written,
        has_commands: bool,
    ) -> Self {
        Self {
            changed: Emitter::default(),
            replaced: Emitter::default(),
            app: Rc::clone(app),
            chat,
            order,
            written: RefCell::new(written),
            has_commands,
            suggestions: RefCell::default(),
        }
    }

    pub fn text(&self) -> String {
        self.written.borrow().text().to_owned()
    }

    pub fn is_empty(&self) -> bool {
        self.written.borrow().text().is_empty()
    }

    /// See [`Written::kept`].
    pub fn kept(&self) -> Vec<DraftMention> {
        self.written.borrow().kept()
    }

    /// See [`Written::outgoing`].
    pub fn outgoing(&self) -> (String, Vec<ContactId>) {
        self.written.borrow().outgoing()
    }

    /// The text changed in the field, by hand or by [`Self::take`].
    pub fn edit(&self, edit: Edit<'_>) {
        self.written.borrow_mut().edit(edit);
        self.changed.emit(&());
    }

    /// Puts another text in place of this one, which is the answer.
    pub fn replace(&self, written: Written) -> Written {
        let before = self.written.replace(written);
        self.suggestions.take();
        self.replaced.emit(&());
        before
    }

    /// The caret moved, or the text changed. `None` while the text does not have the focus.
    pub fn caret_at(&self, caret: Option<usize>) {
        let written = self.written.borrow();
        let mut suggestions = self.suggestions.borrow_mut();
        suggestions.follow(
            &self.app,
            &self.chat,
            &self.order,
            written.text(),
            caret,
            self.has_commands,
        );
    }

    pub fn offered(&self) -> Option<Offered> {
        self.suggestions.borrow().offered().cloned()
    }

    pub fn go(&self, down: bool) {
        self.suggestions.borrow_mut().go(down);
    }

    pub fn point_at(&self, item: usize) {
        self.suggestions.borrow_mut().point_at(item);
    }

    pub fn dismiss(&self) {
        self.suggestions.borrow_mut().dismiss();
    }

    /// Puts what was offered into the text. `replace` changes the field, which reports that here
    /// as an edit.
    pub fn take(&self, item: usize, replace: impl FnOnce(Range<usize>, &str)) {
        let Some(offered) = self.offered() else {
            return;
        };
        let Some(taken) = offered.items.get(item) else {
            return;
        };
        let at = offered.place.start;
        replace(offered.place, &taken.text());
        if let Suggestion::Person { who, label, .. } = taken {
            self.written.borrow_mut().pick(at, label, who);
            self.changed.emit(&());
        }
    }
}
