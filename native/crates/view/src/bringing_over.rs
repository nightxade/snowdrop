//! The words about taking over from the app that was there before.

use snowdrop_core::old_app::{Brought, Copied};

pub const TITLE: &str = "Bring over your chats?";
pub const ABOUT: &str = "The Snowdrop you had before this one has chats on this computer. Its \
                         messages, settings, spaces and drafts can be copied here. Nothing in it \
                         changes, and it can go on being used.";
pub const ONLY_NOW: &str = "This is possible until you connect this app to an account.";
pub const DO_IT: &str = "Bring them over";
pub const GO_WITHOUT: &str = "Start without them";
pub const LOCKED: &str = "Unlock the old Snowdrop first, with what you use there.";

pub const DONE_TITLE: &str = "Your chats are here";
pub const DONE: &str = "Next, connect this app to your account. Link it like another computer: \
                        two apps can’t share one link.";
pub const GO_ON: &str = "Go on";

fn messages(count: u64) -> String {
    match count {
        1 => "1 message".to_owned(),
        _ => format!("{count} messages"),
    }
}

/// "Copying 500 of 2000 messages…"
pub fn how_far(copied: Copied) -> String {
    match copied.of {
        0 => "Opening the old Snowdrop…".to_owned(),
        of => format!("Copying {} of {}…", copied.messages, messages(of)),
    }
}

/// What came, and what did not.
pub fn what_came(brought: Brought) -> String {
    let mut all = vec![format!(
        "{} came over, with your settings.",
        messages(brought.messages)
    )];
    match brought.waiting {
        0 => {}
        1 => all.push("One that was still to be sent is marked as not sent.".to_owned()),
        waiting => all.push(format!(
            "{waiting} that were still to be sent are marked as not sent."
        )),
    }
    match brought.unreadable {
        0 => {}
        1 => all.push("One item could not be read and stayed behind.".to_owned()),
        count => all.push(format!(
            "{count} items could not be read and stayed behind."
        )),
    }
    all.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is() {
        let of = |messages, of| how_far(Copied { messages, of });
        assert_eq!(of(0, 0), "Opening the old Snowdrop…");
        assert_eq!(of(1, 1), "Copying 1 of 1 message…");
        assert_eq!(of(500, 2000), "Copying 500 of 2000 messages…");
    }

    #[test]
    fn it_says_what_did_not_come() {
        let came = |messages, waiting, unreadable| {
            what_came(Brought {
                messages,
                waiting,
                unreadable,
            })
        };
        assert_eq!(came(2, 0, 0), "2 messages came over, with your settings.");
        assert_eq!(
            came(1, 1, 1),
            "1 message came over, with your settings. One that was still to be sent is marked as \
             not sent. One item could not be read and stayed behind."
        );
        assert_eq!(
            came(9, 3, 2),
            "9 messages came over, with your settings. 3 that were still to be sent are marked as \
             not sent. 2 items could not be read and stayed behind."
        );
    }
}
