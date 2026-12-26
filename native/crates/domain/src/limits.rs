//! What may be attached to a message, so that the composer, forwarding, sending and the backend
//! agree on what is too much.

use serde::{Deserialize, Serialize};

/// Largest file sent or downloaded through the daemon's JSON API.
pub const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;

/// Most files one message carries.
pub const MAX_ATTACHMENTS: usize = 32;

/// What one received message may carry; the rest is dropped.
pub const MAX_RECEIVED_PREVIEWS: usize = 1;
pub const MAX_RECEIVED_QUOTE_ATTACHMENTS: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AttachmentProblem {
    TooLarge,
    Empty,
    TooMany,
}

/// Why a file of this size cannot be attached.
pub fn attachment_problem(size: u64) -> Option<AttachmentProblem> {
    match size {
        0 => Some(AttachmentProblem::Empty),
        _ if size > MAX_ATTACHMENT_BYTES => Some(AttachmentProblem::TooLarge),
        _ => None,
    }
}

fn quoted(name: Option<&str>) -> String {
    match name {
        Some(name) if !name.is_empty() => format!("“{name}”"),
        _ => "This file".to_owned(),
    }
}

fn count_text() -> String {
    format!("a message has at most {MAX_ATTACHMENTS} files")
}

fn size_text() -> String {
    format!("{} MB", MAX_ATTACHMENT_BYTES / (1024 * 1024))
}

/// The sentence for one refused file.
pub fn attachment_problem_message(name: Option<&str>, problem: AttachmentProblem) -> String {
    let file = quoted(name);
    match problem {
        AttachmentProblem::TooMany => format!("{file} isn’t added: {}.", count_text()),
        AttachmentProblem::TooLarge => {
            format!("{file} is over {}, so it can’t be sent.", size_text())
        }
        AttachmentProblem::Empty => format!("{file} is empty."),
    }
}

/// Up to three names read out; more are counted.
fn name_list(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|&name| quoted(Some(name))).collect();
    match quoted.as_slice() {
        [one] => one.clone(),
        [first @ .., last] if quoted.len() <= 3 => format!("{} and {last}", first.join(", ")),
        _ => format!("{} files", quoted.len()),
    }
}

/// The sentences for the files a drop or pick refused.
pub fn rejected_files_message(rejected: &[(&str, AttachmentProblem)]) -> String {
    [
        AttachmentProblem::TooLarge,
        AttachmentProblem::Empty,
        AttachmentProblem::TooMany,
    ]
    .into_iter()
    .filter_map(|problem| {
        let names: Vec<&str> = rejected
            .iter()
            .filter(|(_, p)| *p == problem)
            .map(|&(name, _)| name)
            .collect();
        match names.as_slice() {
            [] => None,
            [one] => Some(attachment_problem_message(Some(one), problem)),
            _ => {
                let files = name_list(&names);
                Some(match problem {
                    AttachmentProblem::TooLarge => {
                        format!("{files} are over {}, so they can’t be sent.", size_text())
                    }
                    AttachmentProblem::Empty => format!("{files} are empty."),
                    AttachmentProblem::TooMany => {
                        format!("{files} aren’t added: {}.", count_text())
                    }
                })
            }
        }
    })
    .collect::<Vec<_>>()
    .join(" ")
}
