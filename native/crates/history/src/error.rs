/// Why a history operation failed. None of the variants carries anything from a stored record.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("the history database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the history file could not be prepared: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "message history was written by a newer version of Snowdrop (schema {found}) and cannot be opened by this one"
    )]
    NewerSchema { found: i64 },
    /// Opening stops here, before anything is touched: rows that cannot be read are deleted in some
    /// places, and under the wrong key that would be all of them.
    #[error("the message history belongs to another key")]
    WrongKey,
    #[error("cancelled")]
    Cancelled,
    /// The serialiser's own message is dropped on purpose: it can quote the value.
    #[error("a record could not be encoded")]
    Encode,
}
