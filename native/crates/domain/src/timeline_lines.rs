//! The status lines of a chat for changes that are not messages. Names are used as given: strip
//! bidi controls first.

use serde::{Deserialize, Serialize};

pub fn pinned_text(actor: &str) -> String {
    format!("{actor} pinned a message")
}

/// Someone with a saved name is named by it.
pub fn profile_change_text(old: &str, new: &str, saved_name: Option<&str>) -> String {
    match saved_name.filter(|name| !name.is_empty()) {
        Some(saved) => format!("{saved} changed their profile name from {old} to {new}."),
        None => format!("{old} changed their profile name to {new}."),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestAnswer {
    Accepted,
    Blocked,
    Unblocked,
    Reported,
}

/// The line for the user's own answer to a message request.
pub fn request_answer_text(answer: RequestAnswer, is_group: bool, person: Option<&str>) -> String {
    let what = if is_group { "the group" } else { "this person" };
    match answer {
        RequestAnswer::Accepted => match person.filter(|name| !is_group && !name.is_empty()) {
            Some(name) => format!("You accepted {name}'s message request"),
            None => "You accepted the message request".to_owned(),
        },
        RequestAnswer::Blocked => format!("You blocked {what}"),
        RequestAnswer::Unblocked => format!("You unblocked {what}"),
        RequestAnswer::Reported => "Reported as spam".to_owned(),
    }
}
