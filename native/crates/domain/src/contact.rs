//! A person.

use serde::{Deserialize, Serialize};

use crate::ids::ContactId;
use crate::message::is_false;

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
    pub avatar_url: Option<String>,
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
