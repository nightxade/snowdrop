//! Taking in themes from files, each on trial first.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::ui::{NewToast, ToastAction, ToastKind};
use snowdrop_theme::Theme;
use snowdrop_theme::custom::{CustomTheme, Imported, export_copy, export_theme, import_theme_file};
use snowdrop_theme::gtk_css::Origin;

use super::css::left_out;
use super::trial::Trial;

/// So many of the reasons a file was refused for are said.
const REASONS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Done, but not all of it.
    Partly,
    Refused,
}

/// What became of the last file, a line for each thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub lines: Vec<String>,
}

/// What undoing an import takes.
struct Tried {
    id: String,
    /// The theme that was on.
    before: String,
    /// The user's own theme with the same id that made way for it.
    replaced: Option<CustomTheme>,
}

/// Dropped, it takes back what is still on trial.
pub struct ThemeImport(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    trial: Trial,
    tried: RefCell<Option<Tried>>,
    report: RefCell<Option<Report>>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl fmt::Debug for ThemeImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThemeImport").finish_non_exhaustive()
    }
}

impl ThemeImport {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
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
                tried: RefCell::default(),
                report: RefCell::default(),
                changed: RefCell::default(),
            }
        }))
    }

    /// `changed` hears of a new report.
    pub fn on_change(&self, changed: impl Fn() + 'static) {
        self.0.changed.replace(Some(Box::new(changed)));
    }

    pub fn trial(&self) -> &Trial {
        &self.0.trial
    }

    pub fn report(&self) -> Option<Report> {
        self.0.report.borrow().clone()
    }

    /// Takes in a file. Gives it back if it would replace a theme of the user's: they are asked
    /// first, and [`Self::apply`] does it.
    pub fn open(&self, file: &[u8]) -> Option<Imported> {
        match import_theme_file(file) {
            Err(refused) => {
                let lines = refused.errors.iter().take(REASONS);
                self.0.say(Report {
                    outcome: Outcome::Refused,
                    lines: lines.map(ToString::to_string).collect(),
                });
            }
            Ok(imported) if self.0.own(&imported.theme.id).is_some() => return Some(imported),
            Ok(imported) => self.apply(imported),
        }
        None
    }

    pub fn apply(&self, Imported { theme, warnings }: Imported) {
        let inner = &self.0;
        let missing = left_out(&theme.css, Origin::Theme).len();
        let things = if missing == 1 { "thing" } else { "things" };
        let missing = (missing > 0)
            .then(|| format!("Left out {missing} {things} in its CSS that this version can’t do."));
        // One that is still on trial ends first, so that this one goes back to what was there
        // before either.
        inner.restore();
        let replaced = inner.own(&theme.id);
        let verb = if replaced.is_some() {
            "Replaced"
        } else {
            "Imported"
        };
        let outcome = if warnings.is_empty() && missing.is_none() {
            Outcome::Done
        } else {
            Outcome::Partly
        };
        let first = format!("{verb} “{}” and switched to it.", theme.name);
        let settings = &inner.app.stores.settings;
        inner.tried.replace(Some(Tried {
            id: theme.id.clone(),
            before: settings.get().appearance.theme_id.clone(),
            replaced,
        }));
        settings.update(|settings| {
            settings.appearance.theme_id.clone_from(&theme.id);
            settings.save_custom_theme(theme);
        });
        // Colours alone can hide everything too.
        inner.trial.begin();
        inner.say(Report {
            outcome,
            lines: std::iter::once(first)
                .chain(warnings)
                .chain(missing)
                .collect(),
        });
    }

    pub fn keep(&self) {
        self.0.tried.take();
        self.0.trial.end();
    }

    pub fn revert(&self) {
        self.0.revert();
    }
}

impl Drop for ThemeImport {
    fn drop(&mut self) {
        self.0.restore();
    }
}

impl Inner {
    fn own(&self, id: &str) -> Option<CustomTheme> {
        let settings = self.app.stores.settings.get();
        let own = settings.custom_themes.iter().find(|theme| theme.id == id);
        own.cloned()
    }

    /// Puts back what was there before the one on trial. Another theme that the user went to
    /// meanwhile stays on.
    fn restore(&self) {
        let tried = self.tried.take();
        self.trial.end();
        let Some(Tried {
            id,
            before,
            replaced,
        }) = tried
        else {
            return;
        };
        self.app.stores.settings.update(|settings| {
            if settings.appearance.theme_id == id {
                settings.appearance.theme_id = before;
            }
            match replaced {
                Some(theme) => settings.save_custom_theme(theme),
                None => settings.remove_custom_theme(&id),
            }
        });
    }

    fn revert(&self) {
        self.restore();
        self.say(Report {
            outcome: Outcome::Partly,
            lines: vec!["Reverted. The imported theme was not kept.".to_owned()],
        });
    }

    fn say(&self, report: Report) {
        self.report.replace(Some(report));
        if let Some(changed) = &*self.changed.borrow() {
            changed();
        }
    }
}

/// A theme as a file to start one's own from: its name, and what is in it. The names of the themes
/// that come with the app are taken, so one of those becomes a copy.
pub fn export(app: &Snowdrop, theme: &Theme) -> (String, String) {
    let settings = app.stores.settings.get();
    let is_own = settings.custom_themes.iter().any(|own| own.id == theme.id);
    let (id, file) = if is_own {
        (theme.id.clone(), export_theme(theme))
    } else {
        (format!("{}-copy", theme.id), export_copy(theme))
    };
    (format!("{id}.snowdrop-theme.json"), file)
}

/// Takes a theme of the user's away. Nothing is asked, as it can be undone.
pub fn delete(app: &Snowdrop, id: &str) {
    let settings = app.stores.settings.clone();
    let own = settings
        .get()
        .custom_themes
        .iter()
        .find(|t| t.id == id)
        .cloned();
    let Some(gone) = own else { return };
    settings.update(|settings| settings.remove_custom_theme(id));
    let toast = NewToast {
        action: Some(ToastAction {
            label: "Undo".to_owned(),
            run: Rc::new({
                let gone = gone.clone();
                move || settings.update(|settings| settings.save_custom_theme(gone.clone()))
            }),
        }),
        ..NewToast::new(
            ToastKind::Info,
            format!("Deleted the theme “{}”", gone.name),
        )
    };
    app.stores.ui.update(|ui| ui.push_toast(toast));
}
