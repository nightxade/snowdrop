//! Writing a message.

mod composer;
mod marks;
mod mentions;
mod names;
mod quote;
mod suggest;
mod trigger;
mod writing;

pub use composer::{Answers, Around, Composer, Escaped};
pub use marks::{Mark, Replace};
pub use mentions::{Edit, Written};
pub use names::search as emoji_named;
pub use quote::quote_of;
pub use suggest::{Offered, Suggestion};
pub use trigger::{Kind, Trigger, find as trigger_at};
pub use writing::Writing;
