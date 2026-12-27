//! The user's own profile, and what they changed of it without saving yet.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{AvatarChange, Media, ProfileUpdate};
use snowdrop_core::{Emitter, Subscription};
use snowdrop_domain::color::initials_for;
use snowdrop_domain::contact::{Contact, format_phone};
use snowdrop_domain::profile::{ABOUT_LIMIT, FieldLimit, NAME_LIMIT, normalize_profile_text};
use snowdrop_domain::text::{graphemes, truncate_to_limits};

use crate::dialog::group::Left;
use crate::face::Face;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    GivenName,
    FamilyName,
    About,
}

impl Field {
    const fn limit(self) -> FieldLimit {
        match self {
            Self::GivenName | Self::FamilyName => NAME_LIMIT,
            Self::About => ABOUT_LIMIT,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Texts {
    given_name: String,
    family_name: String,
    about: String,
    emoji: String,
}

impl Texts {
    fn of(me: &Contact) -> Self {
        let given = me.profile_given_name.as_ref().or(me.profile_name.as_ref());
        let or_empty = |text: Option<&String>| text.cloned().unwrap_or_default();
        Self {
            given_name: or_empty(given),
            family_name: or_empty(me.profile_family_name.as_ref()),
            about: or_empty(me.about.as_ref()),
            emoji: or_empty(me.about_emoji.as_ref()),
        }
    }

    /// As it is saved.
    fn tidy(&self) -> Self {
        let about = normalize_profile_text(&self.about);
        Self {
            given_name: normalize_profile_text(&self.given_name),
            family_name: normalize_profile_text(&self.family_name),
            // An emoji only goes with some text.
            emoji: if about.is_empty() {
                String::new()
            } else {
                self.emoji.clone()
            },
            about,
        }
    }
}

/// What was typed, and only that: the rest follows the profile, so a change made on the phone
/// shows, and saving does not undo it.
#[derive(Clone, Default)]
struct Edits {
    given_name: Option<String>,
    family_name: Option<String>,
    about: Option<String>,
    emoji: Option<String>,
    photo: Option<AvatarChange>,
}

impl Edits {
    fn over(&self, saved: &Texts) -> Texts {
        let or = |edit: &Option<String>, saved: &String| edit.as_ref().unwrap_or(saved).clone();
        Texts {
            given_name: or(&self.given_name, &saved.given_name),
            family_name: or(&self.family_name, &saved.family_name),
            about: or(&self.about, &saved.about),
            emoji: or(&self.emoji, &saved.emoji),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Nothing,
    ReadingPhoto,
    Saving,
    /// Until something is changed again.
    Saved,
}

/// The page of the user's profile. What is changed stays until it is saved or discarded, also
/// while the page is closed. Cheap to clone.
#[derive(Clone)]
pub struct ProfileEdits(Rc<Inner>);

struct Inner {
    app: Rc<Snowdrop>,
    state: RefCell<State>,
    changed: Emitter<()>,
}

#[derive(Default)]
struct State {
    edits: Edits,
    doing: Doing,
    problem: Option<String>,
}

/// What the page shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    pub face: Face,
    /// A new photo that is not saved yet.
    pub photo: Option<Media>,
    pub phone: Option<String>,
    pub account: String,
    pub given_name: String,
    pub family_name: String,
    pub about: String,
    pub emoji: String,
    pub is_changed: bool,
    pub doing: Doing,
    pub problem: Option<String>,
    pub needs_name: bool,
    pub hint: &'static str,
}

impl fmt::Debug for ProfileEdits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileEdits").finish_non_exhaustive()
    }
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shown")
            .field("is_changed", &self.is_changed)
            .field("doing", &self.doing)
            .finish_non_exhaustive()
    }
}

impl Shown {
    pub fn is_saving(&self) -> bool {
        self.doing == Doing::Saving
    }

    /// Nothing can be saved, picked or discarded just now.
    pub fn is_busy(&self) -> bool {
        matches!(self.doing, Doing::Saving | Doing::ReadingPhoto)
    }

    pub fn can_save(&self) -> bool {
        self.is_changed && !self.needs_name && !self.is_busy()
    }

    pub const fn status(&self) -> &'static str {
        match self.doing {
            Doing::Saved => "Saved.",
            Doing::ReadingPhoto => "Preparing photo…",
            Doing::Nothing | Doing::Saving => "",
        }
    }

    /// How much room there is left in a field, once that is worth knowing.
    pub fn left(&self, field: Field) -> Option<Left> {
        let text = match field {
            Field::GivenName => &self.given_name,
            Field::FamilyName => &self.family_name,
            Field::About => &self.about,
        };
        Left::within(text, field.limit())
    }
}

impl ProfileEdits {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        Self(Rc::new(Inner {
            app: Rc::clone(app),
            state: RefCell::default(),
            changed: Emitter::default(),
        }))
    }

    /// `changed` is called when what [`Self::now`] gives may have changed.
    pub fn on_change(&self, changed: impl Fn() + 'static) -> [Subscription; 2] {
        let changed = Rc::new(changed);
        let too = Rc::clone(&changed);
        [
            self.0.changed.subscribe(move |()| changed()),
            self.0.app.stores.session.subscribe(move || too()),
        ]
    }

    /// The page was opened: what it said last is old.
    pub fn open(&self) {
        let mut state = self.0.state.borrow_mut();
        state.problem = None;
        if state.doing == Doing::Saved {
            state.doing = Doing::Nothing;
        }
    }

    /// `None` until it is known who the user is.
    pub fn now(&self) -> Option<Shown> {
        let session = self.0.app.stores.session.get();
        let me = session.me.as_ref()?;
        let state = self.0.state.borrow();
        let saved = Texts::of(me);
        let texts = state.edits.over(&saved);
        let tidy = texts.tidy();
        let is_changed = state.edits.photo.is_some() || tidy != saved.tidy();
        let has_name = !tidy.given_name.is_empty();
        let mut face = Face::of_user(Some(me));
        if has_name {
            face.initials = initials_for(&tidy.given_name);
        }
        let photo = match &state.edits.photo {
            Some(AvatarChange::Set(photo)) => Some(photo.clone()),
            Some(AvatarChange::Remove) => {
                face.portrait = None;
                None
            }
            Some(AvatarChange::Keep) | None => None,
        };
        Some(Shown {
            face,
            photo,
            phone: me.number.as_deref().map(format_phone),
            account: me.id.to_string(),
            given_name: texts.given_name,
            family_name: texts.family_name,
            about: texts.about,
            emoji: texts.emoji,
            is_changed,
            doing: state.doing,
            problem: state.problem.clone(),
            needs_name: is_changed && !has_name,
            hint: if self.0.app.app().backend.kind() == "mock" {
                "This is the demo profile. Changes stay in this demo."
            } else {
                "Saved to your Signal profile, and your phone is told to pick it up."
            },
        })
    }

    /// Something was typed. What is too long loses its end.
    pub fn write(&self, field: Field, text: &str) {
        let one_line: String;
        let text = if field == Field::About {
            one_line = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
            &one_line
        } else {
            text
        };
        let limit = field.limit();
        let text = truncate_to_limits(text, limit.bytes, limit.graphemes).to_owned();
        self.edit(|edits| match field {
            Field::GivenName => edits.given_name = Some(text),
            Field::FamilyName => edits.family_name = Some(text),
            Field::About => {
                if text.is_empty() {
                    edits.emoji = Some(String::new());
                }
                edits.about = Some(text);
            }
        });
    }

    /// The one emoji that goes with the text about them. An empty one takes it away.
    pub fn pick_emoji(&self, emoji: &str) {
        let first = graphemes(emoji).next().unwrap_or_default().to_owned();
        self.edit(|edits| edits.emoji = Some(first));
    }

    pub fn remove_photo(&self) {
        self.edit(|edits| edits.photo = Some(AvatarChange::Remove));
    }

    /// `None`: one is being read. The error is for the user.
    pub fn photo(&self, read: Option<Result<Media, String>>) {
        {
            let mut state = self.0.state.borrow_mut();
            state.problem = None;
            state.doing = Doing::Nothing;
            match read {
                None => state.doing = Doing::ReadingPhoto,
                Some(Ok(photo)) => state.edits.photo = Some(AvatarChange::Set(photo)),
                Some(Err(why)) => state.problem = Some(why),
            }
        }
        self.0.changed.emit(&());
    }

    fn edit(&self, edit: impl FnOnce(&mut Edits)) {
        {
            let mut state = self.0.state.borrow_mut();
            edit(&mut state.edits);
            state.problem = None;
            if state.doing == Doing::Saved {
                state.doing = Doing::Nothing;
            }
        }
        self.0.changed.emit(&());
    }

    pub fn discard(&self) {
        self.edit(|edits| *edits = Edits::default());
    }

    pub fn save(&self) {
        if !self.now().is_some_and(|now| now.can_save()) {
            return;
        }
        let update = {
            let session = self.0.app.stores.session.get();
            let Some(me) = &session.me else { return };
            let mut state = self.0.state.borrow_mut();
            state.doing = Doing::Saving;
            state.problem = None;
            let texts = state.edits.over(&Texts::of(me)).tidy();
            ProfileUpdate {
                given_name: texts.given_name,
                family_name: texts.family_name,
                about: texts.about,
                about_emoji: texts.emoji,
                avatar: state.edits.photo.clone().unwrap_or(AvatarChange::Keep),
            }
        };
        self.0.changed.emit(&());
        let saving = self.0.app.profile.save(update);
        let this = self.clone();
        let save = async move {
            let saved = saving.await;
            {
                let mut state = this.0.state.borrow_mut();
                match saved {
                    Ok(()) => {
                        state.edits = Edits::default();
                        state.doing = Doing::Saved;
                    }
                    Err(why) => {
                        state.doing = Doing::Nothing;
                        state.problem = Some(why.to_string());
                    }
                }
            }
            this.0.changed.emit(&());
        };
        self.0.app.app().runtime.spawn(save).detach();
    }
}
