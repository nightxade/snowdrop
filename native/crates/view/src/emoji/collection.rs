//! The user's own emoji: what is in the collection, and what can go into it.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::Media;
use snowdrop_core::data_url;
use snowdrop_core::stores::custom_emoji::{
    CUSTOM_EMOJI_MAX_BYTES, CUSTOM_EMOJI_TEXT_MAX_LENGTH, CustomEmoji, EmojiBody, is_emoji_name,
};
use snowdrop_domain::text::lowercase;

/// The longest side of a picture, in pixels.
const LONGEST: u32 = 1024;
/// What a picture for an emoji can be.
pub const KINDS: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

const BAD_NAME: &str = "Name your emoji using 1–32 lowercase letters, numbers, +, - or _.";
const TAKEN: &str = "That name is already in your collection. Choose another.";

/// Opens a picture somewhere else than here, and says how large it is, if it is one.
type Measure = dyn Fn(Media) -> LocalBoxFuture<'static, Option<(u32, u32)>>;

/// Cheap to clone.
#[derive(Clone)]
pub struct Collection {
    app: Rc<Snowdrop>,
    measure: Rc<Measure>,
}

impl fmt::Debug for Collection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collection").finish_non_exhaustive()
    }
}

/// Why a picture can't be an emoji.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAnEmoji {
    TooLarge,
    Kind,
    Dimensions,
    Unreadable,
}

impl NotAnEmoji {
    /// About a file the user chose.
    pub const fn of_chosen(self) -> &'static str {
        match self {
            Self::TooLarge => "Choose an image smaller than 256 KB.",
            Self::Kind => "Choose a PNG, JPEG, GIF or WebP image.",
            Self::Dimensions => "Choose an image no larger than 1024 × 1024 pixels.",
            Self::Unreadable => "This file could not be opened as an image.",
        }
    }

    /// About one that someone else sent.
    pub const fn of_received(self) -> &'static str {
        match self {
            Self::TooLarge => "This emoji is over 256 KB, so it can’t be added.",
            Self::Kind => "This image isn’t a PNG, JPEG, GIF or WebP, so it can’t be added.",
            Self::Dimensions => {
                "This emoji is larger than 1024 × 1024 pixels, so it can’t be added."
            }
            Self::Unreadable => "This image couldn’t be read, so it can’t be added.",
        }
    }
}

impl Collection {
    pub fn new(
        app: &Rc<Snowdrop>,
        measure: impl Fn(Media) -> LocalBoxFuture<'static, Option<(u32, u32)>> + 'static,
    ) -> Self {
        Self {
            app: Rc::clone(app),
            measure: Rc::new(measure),
        }
    }

    pub(super) fn app(&self) -> &Rc<Snowdrop> {
        &self.app
    }

    pub fn is_empty(&self) -> bool {
        self.app.stores.local.get().custom_emoji().is_empty()
    }

    /// Those with this in their name.
    pub fn found(&self, name: &str) -> Vec<CustomEmoji> {
        let name = lowercase(name);
        let local = self.app.stores.local.get();
        let found = local.custom_emoji().iter();
        found
            .filter(|e| e.name().contains(&*name))
            .cloned()
            .collect()
    }

    pub(super) fn has(&self, name: &str) -> bool {
        let local = self.app.stores.local.get();
        local.custom_emoji().iter().any(|e| e.name() == name)
    }

    /// The name under which this very picture is there.
    pub(super) fn name_of(&self, image: &str) -> Option<String> {
        let local = self.app.stores.local.get();
        let mut all = local.custom_emoji().iter();
        let same = all.find(|e| match e.body() {
            EmojiBody::Image(own) => payload(own) == payload(image),
            EmojiBody::Text(_) => false,
        });
        same.map(|e| e.name().to_owned())
    }

    /// What is wrong with `name` for a new one.
    pub fn name_problem(&self, name: &str) -> Option<&'static str> {
        if !is_emoji_name(name) {
            Some(BAD_NAME)
        } else if self.has(name) {
            Some(TAKEN)
        } else {
            None
        }
    }

    /// The picture as it is stored, if it can be an emoji.
    pub fn check(&self, media: Media) -> impl Future<Output = Result<String, NotAnEmoji>> + use<> {
        let measure = Rc::clone(&self.measure);
        async move {
            if media.bytes.len() > CUSTOM_EMOJI_MAX_BYTES {
                return Err(NotAnEmoji::TooLarge);
            }
            if !KINDS.contains(&media.content_type.as_str()) {
                return Err(NotAnEmoji::Kind);
            }
            let size = measure(media.clone()).await;
            let (width, height) = size.ok_or(NotAnEmoji::Unreadable)?;
            if width.max(height) > LONGEST {
                return Err(NotAnEmoji::Dimensions);
            }
            Ok(data_url::encode(&media))
        }
    }

    /// Never in the place of another. The error is for the user.
    pub fn save_image(&self, name: &str, image: &str) -> Result<(), String> {
        self.save(name, CustomEmoji::image(name, image), BAD_NAME)
    }

    pub fn save_text(&self, name: &str, text: &str) -> Result<(), String> {
        let refused = format!("Use 1–{CUSTOM_EMOJI_TEXT_MAX_LENGTH} characters, no line breaks.");
        self.save(name, CustomEmoji::text(name, text), &refused)
    }

    fn save(&self, name: &str, emoji: Option<CustomEmoji>, refused: &str) -> Result<(), String> {
        if let Some(problem) = self.name_problem(name) {
            return Err(problem.to_owned());
        }
        let emoji = emoji.ok_or_else(|| refused.to_owned())?;
        let local = &self.app.stores.local;
        let saved = local.update(|local| local.save_custom_emoji(emoji));
        saved.map_err(|full| full.to_string())
    }

    /// Checks a picture the user chose, and stores it.
    pub fn add_image(
        &self,
        name: &str,
        media: Media,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let (this, name) = (self.clone(), name.to_owned());
        let account = self.app.app().self_id();
        async move {
            if let Some(problem) = this.name_problem(&name) {
                return Err(problem.to_owned());
            }
            let image = this.check(media).await;
            let image = image.map_err(|why| why.of_chosen().to_owned())?;
            // Not into another account that the user went to meanwhile.
            if this.app.app().self_id() != account {
                return Ok(());
            }
            this.save_image(&name, &image)
        }
    }

    pub fn remove(&self, name: &str) {
        let local = &self.app.stores.local;
        local.update(|local| local.remove_custom_emoji(name));
    }
}

/// What two copies of one picture share, whatever kind they say they are.
fn payload(url: &str) -> &str {
    url.split_once(',').map_or(url, |(_, payload)| payload)
}
