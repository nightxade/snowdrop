//! What a backend can do beyond the common core.

/// One thing a menu or a service decides on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Feature {
    // Fixed per adapter
    History,
    /// A phone's archive is behind the history.
    HistoryArchive,
    Pins,
    Polls,
    AdminDelete,
    ConversationSettings,
    Groups,
    Lookup,
    MessageRequests,
    Blocking,
    SafetyNumbers,
    /// Files arrive without their bytes and are asked for.
    Attachments,
    Avatars,
    Stickers,
    StickerImages,
    Profile,
    PhonePrivacyUpdate,
    ContactSync,
    DeviceLinking,
    // Known once connected: they depend on the signal-cli that is running
    ReadSync,
    CustomEmojiDelivery,
    PhonePrivacy,
    /// It says when a catch-up starts, so its end can be relied on too.
    CatchingUpSignal,
    /// That signal also comes before every message of the new connection.
    OrderedCatchingUp,
    StickerPackInstall,
    AttachmentBackfill,
    DeleteSync,
    AttachmentDelete,
    /// One request may be long enough for a 100 MB file.
    LargeRequests,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features(u32);

impl Features {
    pub fn has(self, feature: Feature) -> bool {
        self.0 & (1 << feature as u8) != 0
    }

    #[must_use]
    pub fn with(self, feature: Feature) -> Self {
        Self(self.0 | (1 << feature as u8))
    }

    #[must_use]
    pub fn without(self, feature: Feature) -> Self {
        Self(self.0 & !(1 << feature as u8))
    }

    #[must_use]
    pub fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl FromIterator<Feature> for Features {
    fn from_iter<I: IntoIterator<Item = Feature>>(features: I) -> Self {
        features.into_iter().fold(Self::default(), Self::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_are_kept_apart_from_first_to_last() {
        let some = Features::from_iter([Feature::History, Feature::LargeRequests]);
        assert!(some.has(Feature::History) && some.has(Feature::LargeRequests));
        assert!(!some.has(Feature::HistoryArchive) && !some.has(Feature::AttachmentDelete));
        assert!(
            some.and(Features::default().with(Feature::Pins))
                .has(Feature::Pins)
        );
        assert!(!Features::default().has(Feature::History));
        let fewer = some.without(Feature::History);
        assert!(!fewer.has(Feature::History) && fewer.has(Feature::LargeRequests));
    }
}
