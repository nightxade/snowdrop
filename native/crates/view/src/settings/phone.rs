//! The settings that follow the phone, where it can be asked for them.

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::PhonePrivacyChange;
use snowdrop_core::stores::privacy::{PhonePrivacyState, effective_privacy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneSetting {
    ReadReceipts,
    TypingIndicators,
    LinkPreviews,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Followed {
    pub is_on: bool,
    /// The phone was not asked yet: it cannot be changed.
    pub is_pending: bool,
    pub note: Option<&'static str>,
}

impl PhoneSetting {
    pub fn now(self, app: &Snowdrop) -> Followed {
        let phone = app.stores.session.get().phone_privacy;
        let privacy = effective_privacy(&app.stores.settings.get().behaviour, phone);
        let is_on = match self {
            Self::ReadReceipts => privacy.send_read_receipts,
            Self::TypingIndicators => privacy.send_typing_indicators,
            Self::LinkPreviews => privacy.link_previews,
        };
        let is_signal_cli = app.app().backend.kind() == "signal-cli";
        Followed {
            is_on,
            is_pending: phone == PhonePrivacyState::Pending,
            note: match phone {
                PhonePrivacyState::Pending => Some("Checking the setting on your phone…"),
                PhonePrivacyState::Ready(_) if self.is_from_phone(app) => {
                    Some("Synced with your phone: changing it here changes it there too.")
                }
                PhonePrivacyState::Ready(_) => Some(
                    "Your phone hasn’t shared this setting yet, so this is Snowdrop’s own for now.",
                ),
                PhonePrivacyState::Unsupported if is_signal_cli => Some(
                    "This signal-cli can’t read the setting from your phone, so this is \
                     Snowdrop’s own and doesn’t follow it. Update signal-cli to follow your phone.",
                ),
                PhonePrivacyState::Unsupported => None,
            },
        }
    }

    fn is_from_phone(self, app: &Snowdrop) -> bool {
        let phone = app.stores.session.get().phone_privacy;
        let from = effective_privacy(&app.stores.settings.get().behaviour, phone).from_phone;
        match self {
            Self::ReadReceipts => from.read_receipts,
            Self::TypingIndicators => from.typing_indicators,
            Self::LinkPreviews => from.link_previews,
        }
    }

    /// On the phone if it is the phone's, and else only here.
    pub fn change(self, app: &Snowdrop, on: bool) {
        if !self.is_from_phone(app) {
            app.stores.settings.update(|settings| {
                let behaviour = &mut settings.behaviour;
                *match self {
                    Self::ReadReceipts => &mut behaviour.send_read_receipts,
                    Self::TypingIndicators => &mut behaviour.send_typing_indicators,
                    Self::LinkPreviews => &mut behaviour.link_previews,
                } = on;
            });
            return;
        }
        let mut change = PhonePrivacyChange::default();
        *match self {
            Self::ReadReceipts => &mut change.read_receipts,
            Self::TypingIndicators => &mut change.typing_indicators,
            Self::LinkPreviews => &mut change.link_previews,
        } = Some(on);
        let phone = app.sync.phone_privacy().clone();
        // It goes back to how it was when that fails.
        let update = async move {
            phone.update(change).await;
        };
        app.app().runtime.spawn(update).detach();
    }
}
