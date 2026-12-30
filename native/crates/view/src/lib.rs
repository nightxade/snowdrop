//! What the window shows, worked out without a window: values made from the stores that the
//! widgets only have to draw, and menus with what their entries do.

mod account;
mod announcer;
mod at_hand;
pub mod banner;
pub mod body;
pub mod bringing_over;
pub mod compose;
pub mod dialog;
pub mod dropped;
mod each_minute;
mod elsewhere;
pub mod emoji;
pub mod encryption;
mod face;
mod files;
mod foot;
pub mod forward;
mod found;
mod gallery;
pub mod gate;
mod header;
mod hold;
pub mod linking;
mod look;
mod members;
pub mod menu;
mod message;
pub mod new_message;
mod overview;
mod pills;
mod playing;
mod poll;
mod portraits;
mod preview;
mod profile;
mod rail;
mod reactions;
mod reading;
mod row;
mod search;
mod search_all;
mod sections;
pub mod settings;
pub mod setup;
mod shortcuts;
pub mod sign_out;
mod snippet;
mod start;
mod status_line;
pub mod switcher;
mod timeline;
mod transcript;
mod until;
mod voice;
mod walk;

pub use account::Account;
pub use announcer::Announcer;
pub use at_hand::{HoverBar, Stroke, ages_in, quick_delete};
pub use each_minute::EachMinute;
pub use elsewhere::waits_elsewhere;
pub use face::{Face, Portrait, Shape};
pub use files::{
    ANSWER_WITHIN, Attached, EmojiPictures, EmojiText, Failure, File, FileSays, FileState, Files,
    Frame, Offer, OnceGone, Sticker, StickerPicture, StickerState, Viewer, Viewing, Written,
    file_title, fitted, is_media, sticker_label,
};
pub use foot::{Foot, Request};
pub use found::{Found, Listing, Results, What};
pub use gallery::{
    Gallery, GalleryKind, More, Shared, SharedLink, SharedThen, SharedWhat, TABS, Tab, nothing_for,
};
pub use header::{Details, Header, Setting, Timer, ask_for_trust};
pub use members::{Line as MemberLine, Member, Members, Pending, Spot, after_gone, member_menu};
pub use message::{Beside, BesideKind, MessageRow, Problems, Quoted, Said, Snippet, Unsent};
pub use overview::Overview;
pub use pills::{Around, Goal, Latest, Pills};
pub use playing::{player_time, spoken_time};
pub use poll::{Answers, Poll, PollOption};
pub use portraits::{Glimpse, Portraits};
pub use preview::{Preview, PreviewPicture};
pub use profile::{Profile, ask_for_trust_in};
pub use rail::{FolderTile, Marks, Rail, SpaceTile, Tile};
pub use reactions::Reacted;
pub use reading::{Divider, Opening, Position, Reading, began_to_send, pages_wanted};
pub use row::ChatRow;
pub use search::{Search, Searched};
pub use search_all::{Everywhere, FoundMessage, SearchAll};
pub use sections::{ChatList, Section, SectionId, ShownSection};
pub use shortcuts::{Shortcut, shortcuts, vim_keys};
pub use snippet::Snippet as Excerpt;
pub use start::{Intro, Start};
pub use status_line::{Status, StatusLine};
pub use timeline::{Line, OpenChat, Shows, SystemButton, SystemIcon, SystemRow};
pub use transcript::{Speaker, Transcript};
pub use voice::{
    Active, Going, Levels, Playback, Rate, Sound, SoundState, Sounds, VoiceNote, Voices, Wave,
    bars, loudness,
};
