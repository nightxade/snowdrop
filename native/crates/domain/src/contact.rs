//! A person.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ids::ContactId;
use crate::message::is_false;
use crate::text::is_space;

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts, not states"
)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: ContactId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// The best name there is: nickname or contact name, else profile name, else number.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    /// The two halves of the profile name; the editor needs them apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_given_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_family_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about_emoji: Option<String>,
    /// A CSS colour, from [`crate::color::color_for_id`].
    pub color: String,
    /// A picture already held (a photo just set). Others are fetched by [`crate::avatar::AvatarRef`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_avatar: bool,
    /// Changes when the photo may have changed, so a shown one is fetched again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_version: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_self: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub blocked: bool,
    /// Removed from the list on the phone.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unregistered: bool,
    /// Chatted with, or their message request accepted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub profile_sharing: bool,
    /// Saved on the phone, under a name the user or their address book gave.
    #[serde(default, skip_serializing_if = "is_false")]
    pub in_contacts: bool,
}

/// A number in groups that can be read: "+1 202 555 0106". Anything else stays as it is.
pub fn format_phone(number: &str) -> String {
    let plain: String = number
        .chars()
        .filter(|c| *c != '-' && !is_space(*c))
        .collect();
    let digits = plain.strip_prefix('+').unwrap_or_default();
    let is_number = digits.bytes().all(|digit| digit.is_ascii_digit());
    if !is_number || !(7..=15).contains(&digits.len()) {
        return number.to_owned();
    }
    if digits.len() == 11 && digits.starts_with('1') {
        return format!("+1 {} {} {}", &digits[1..4], &digits[4..7], &digits[7..]);
    }
    // How long a country's code is takes a list to know. Two digits is the most common.
    let (country, rest) = digits.split_at(2);
    let mut out = format!("+{country}");
    for (at, digit) in rest.char_indices() {
        if (rest.len() - at) % 3 == 0 || at == 0 {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped() {
        assert_eq!(format_phone("+12025550106"), "+1 202 555 0106");
        assert_eq!(format_phone("+31 5550-10642"), "+31 555 010 642");
        assert_eq!(format_phone("+3155501064"), "+31 55 501 064");
        assert_eq!(format_phone("mira.01"), "mira.01");
        assert_eq!(format_phone("+123"), "+123");
        assert_eq!(format_phone(""), "");
    }
}
