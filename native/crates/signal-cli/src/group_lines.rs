//! The plain-text line for a changed timer, as every backend words it.

use snowdrop_domain::time::format_duration;

/// "Disappearing messages", with or without who did it.
pub(crate) fn timer_sentence(actor: Option<&str>, seconds: u32) -> String {
    let duration = || format_duration(i64::from(seconds));
    match (actor, seconds) {
        (None, 0) => "Disappearing messages were turned off.".to_owned(),
        (None, _) => format!("Disappearing messages were set to {}.", duration()),
        (Some(who), 0) => format!("{who} turned off disappearing messages."),
        (Some(who), _) => format!("{who} set disappearing messages to {}.", duration()),
    }
}
