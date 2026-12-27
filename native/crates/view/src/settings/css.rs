//! The user's own CSS: applied as it is written, but only kept when they say so.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use snowdrop_app::Snowdrop;
use snowdrop_core::Timer;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_domain::text::Utf16Text;
use snowdrop_theme::custom::MAX_CSS;
use snowdrop_theme::gtk_css::{Origin, Problem, translate};
use snowdrop_theme::sanitize::{removed_summary, sanitize_user_css};

use super::trial::Trial;

/// It is applied once nothing was typed for so long.
const PAUSE: Duration = Duration::from_millis(300);

/// Dropped, it takes back what is still on trial.
pub struct OwnCss(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    trial: Trial,
    draft: RefCell<String>,
    /// What a revert goes back to.
    kept: RefCell<String>,
    /// It was too much.
    refused: Cell<bool>,
    pending: RefCell<Option<Timer>>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl fmt::Debug for OwnCss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnCss").finish_non_exhaustive()
    }
}

impl OwnCss {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        let saved = app.stores.settings.get().custom_css.clone();
        Self(Rc::new_cyclic(|this: &Weak<Inner>| {
            let this = this.clone();
            let runtime = app.app().runtime.clone();
            Inner {
                app: Rc::clone(app),
                trial: Trial::new(runtime, move || {
                    if let Some(this) = this.upgrade() {
                        this.revert();
                    }
                }),
                draft: RefCell::new(saved.clone()),
                kept: RefCell::new(saved),
                refused: Cell::default(),
                pending: RefCell::default(),
                changed: RefCell::default(),
            }
        }))
    }

    pub fn on_change(&self, changed: impl Fn() + 'static) {
        self.0.changed.replace(Some(Box::new(changed)));
    }

    pub fn trial(&self) -> &Trial {
        &self.0.trial
    }

    pub fn draft(&self) -> String {
        self.0.draft.borrow().clone()
    }

    /// What is in the field now.
    pub fn write(&self, css: &str) {
        let inner = &self.0;
        let is_too_much = Utf16Text::new(css).len() > MAX_CSS;
        inner.refused.set(is_too_much);
        if is_too_much {
            inner.tell();
            return;
        }
        css.clone_into(&mut inner.draft.borrow_mut());
        // No CSS hides nothing, and what was kept has nothing to go back to.
        if css.trim().is_empty() || *inner.kept.borrow() == css {
            inner.trial.end();
        } else {
            inner.trial.begin();
        }
        let this = Rc::downgrade(inner);
        let runtime = &inner.app.app().runtime;
        let timer = runtime.after(PAUSE, move || {
            if let Some(this) = this.upgrade() {
                this.apply();
                this.tell();
            }
        });
        inner.pending.replace(Some(timer));
        inner.tell();
    }

    pub fn keep(&self) {
        let inner = &self.0;
        inner.apply();
        inner.kept.replace(inner.draft.borrow().clone());
        inner.trial.end();
        inner.tell();
    }

    pub fn revert(&self) {
        self.0.revert();
    }

    pub fn clear(&self) {
        let inner = &self.0;
        inner.refused.set(false);
        inner.draft.take();
        inner.kept.take();
        inner.trial.end();
        inner.apply();
        inner.tell();
        inner
            .app
            .tell(ToastKind::Info, "Custom CSS cleared".to_owned());
    }

    /// How it is doing.
    pub fn state(&self) -> String {
        let draft = self.0.draft.borrow();
        if self.0.pending.borrow().is_some() {
            return "Applying…".to_owned();
        }
        if draft.is_empty() {
            return "Empty".to_owned();
        }
        let lines = draft.split('\n').count();
        let s = if lines == 1 { "" } else { "s" };
        format!("Applied · {lines} line{s}")
    }

    /// What is wrong with it, if anything is.
    pub fn problem(&self) -> Option<String> {
        if self.0.refused.get() {
            return Some(format!(
                "That CSS is too large ({} kB max), so it was not applied. Your CSS was left as it \
                 was.",
                MAX_CSS / 1000
            ));
        }
        let removed = sanitize_user_css(&self.0.draft.borrow()).removed;
        removed_summary(removed.len()).map(|summary| {
            format!(
                "{summary} (@import, url(), image-set()). Custom CSS can’t load anything from the \
                 internet: that would tell other servers when you use Snowdrop. Paste styles in \
                 directly; images can be data: URLs."
            )
        })
    }
}

impl OwnCss {
    /// What of it has no counterpart here, a line for each, once it is applied.
    pub fn left_out(&self) -> Vec<String> {
        if self.0.pending.borrow().is_some() {
            return Vec::new();
        }
        left_out(&self.0.draft.borrow(), Origin::Custom)
    }
}

/// What of a style sheet the window can't do, a line for each.
pub(super) fn left_out(css: &str, origin: Origin) -> Vec<String> {
    let safe = sanitize_user_css(css).css;
    let problems = translate(&safe, origin, 1.0).problems;
    let line = |problem: &Problem| {
        let Problem {
            line, what, why, ..
        } = problem;
        format!("Line {line}: {what} — {why}")
    };
    problems.iter().map(line).collect()
}

impl Drop for OwnCss {
    fn drop(&mut self) {
        let inner = &self.0;
        if inner.trial.left().is_some() {
            inner.go_back();
        } else if inner.pending.borrow().is_some() {
            inner.apply();
        }
    }
}

impl Inner {
    fn apply(&self) {
        self.pending.take();
        let css = self.draft.borrow().clone();
        let settings = &self.app.stores.settings;
        if settings.get().custom_css != css {
            settings.update(|settings| settings.custom_css = css);
        }
    }

    fn go_back(&self) {
        self.draft.replace(self.kept.borrow().clone());
        self.trial.end();
        self.apply();
    }

    fn revert(&self) {
        self.go_back();
        self.tell();
        let what = "Custom CSS reverted: it was not kept";
        self.app.tell(ToastKind::Info, what.to_owned());
    }

    fn tell(&self) {
        if let Some(changed) = &*self.changed.borrow() {
            changed();
        }
    }
}
