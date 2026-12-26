//! A long list placed by the row being read, not by a scroll offset.
//!
//! An ordinary scrolled list says how far it is from the top, so anything that changes above the
//! reader moves the page under them. Here the place is a row and where that row is in the view
//! ([`Anchor`]), or the end of the list. Rows can be added, removed or change height anywhere, and
//! what is being read stays where it is. Only rows near the view exist as widgets.

mod place;
mod widget;

pub use place::{Anchor, Places, Row, View};
pub use widget::{Align, List, RowKey};
