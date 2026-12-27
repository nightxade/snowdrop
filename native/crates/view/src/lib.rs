//! What the window shows, worked out without a window: values made from the stores that the
//! widgets only have to draw, and menus with what their entries do.

mod account;
pub mod body;
pub mod dialog;
mod face;
mod hold;
mod look;
pub mod menu;
mod message;
mod overview;
mod rail;
mod reading;
mod row;
mod sections;
mod timeline;
mod walk;

pub use account::Account;
pub use face::{Face, Shape};
pub use message::{MessageRow, Problems, Quoted, Said, Snippet, Unsent};
pub use overview::Overview;
pub use rail::{FolderTile, Marks, Rail, SpaceTile, Tile};
pub use reading::{Opening, Position, Reading, pages_wanted};
pub use row::ChatRow;
pub use sections::{ChatList, Section, SectionId, ShownSection};
pub use timeline::{Line, OpenChat, Shows, SystemButton, SystemIcon, SystemRow};
