//! Writing a message.

mod composer;
mod editor;
mod link;
mod marks;
mod mentions;
mod names;
mod quote;
mod staging;
mod suggest;
mod trigger;
mod writing;

pub use composer::{Answers, Around, Composer, Escaped};
pub use editor::{EditGuard, Editor};
pub use link::{FoundLink, Link, LinkCard, LinkPicture};
pub use marks::{Mark, Replace};
pub use mentions::{Edit, Written};
pub use names::search as emoji_named;
pub use quote::quote_of;
pub use staging::{Picked, StagedFile, StagedId, Staging};
pub use suggest::{Offered, Suggestion};
pub use trigger::{Kind, Trigger, find as trigger_at};
pub use writing::Writing;
