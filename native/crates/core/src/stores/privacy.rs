//! Where the privacy settings sent with come from.
//!
//! Signal keeps read receipts, typing indicators and link previews as account settings that the
//! primary device owns and linked devices follow.

use super::settings::Behaviour;
use crate::backend::PhonePrivacy;

/// What the backend can say about the phone's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhonePrivacyState {
    /// It cannot (the demo, or a signal-cli without the patch): the local settings apply.
    #[default]
    Unsupported,
    /// It can, but has not yet: nothing that depends on these is sent.
    Pending,
    /// A value the phone has not sent falls back to the local one.
    Ready(PhonePrivacy),
}

/// Which settings follow the phone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FromPhone {
    pub read_receipts: bool,
    pub typing_indicators: bool,
    pub link_previews: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub struct EffectivePrivacy {
    pub send_read_receipts: bool,
    pub send_typing_indicators: bool,
    pub link_previews: bool,
    /// Signal shows other people's receipts only while your own are on, so a phone with them off
    /// hides the marks whatever the display setting says.
    pub show_read_receipts: bool,
    pub from_phone: FromPhone,
    /// False until the first read from the phone.
    pub settled: bool,
}

/// The one place the local settings and the phone's are combined.
pub fn effective_privacy(behaviour: &Behaviour, phone: PhonePrivacyState) -> EffectivePrivacy {
    let known = match phone {
        PhonePrivacyState::Pending => {
            return EffectivePrivacy {
                send_read_receipts: false,
                send_typing_indicators: false,
                link_previews: false,
                show_read_receipts: behaviour.show_read_receipts,
                from_phone: FromPhone::default(),
                settled: false,
            };
        }
        PhonePrivacyState::Ready(values) => values,
        PhonePrivacyState::Unsupported => PhonePrivacy::default(),
    };
    EffectivePrivacy {
        send_read_receipts: known.read_receipts.unwrap_or(behaviour.send_read_receipts),
        send_typing_indicators: known
            .typing_indicators
            .unwrap_or(behaviour.send_typing_indicators),
        link_previews: known.link_previews.unwrap_or(behaviour.link_previews),
        show_read_receipts: behaviour.show_read_receipts && known.read_receipts != Some(false),
        from_phone: FromPhone {
            read_receipts: known.read_receipts.is_some(),
            typing_indicators: known.typing_indicators.is_some(),
            link_previews: known.link_previews.is_some(),
        },
        settled: true,
    }
}
