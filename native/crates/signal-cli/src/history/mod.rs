//! The history a phone transfers when a computer is linked, as our types. Its records are
//! protobuf written as JSON: unset fields are left out, and 64-bit numbers are strings.

mod content;
mod directory;
mod messages;
mod page;
mod record;

pub use directory::BackupDirectory;
pub use messages::{BackupItem, backup_message};
pub use page::{
    ArchivePage, DirectoryLoad, DirectoryStep, Entry, HistoryFill, OUTGOING_SCAN_PAGES, PAGE_SIZE,
    ReadState, boundary_cursor, chat_params, check_chat_page, has_outgoing, latest_message_at,
    parse_page, parse_read_states, read_params,
};
pub use record::{backup_uuid, decimal, hex_bytes, sent_time, uint32};
