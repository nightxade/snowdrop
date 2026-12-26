//! What a running signal-cli can do beyond upstream's. Nothing advertises Snowdrop's patches
//! (patches/signal-cli), so it is read from the version: a patched build calls itself
//! `snowdrop-history.N`, and each addition needs a level of N.

use snowdrop_core::backend::{Feature, Features};

/// The level each feature arrived at.
const FEATURES: [(Feature, u64); 10] = [
    // Level 10 could send custom emoji but not receive them.
    (Feature::CustomEmojiDelivery, 11),
    // 0014. signal-cli's own capability flag predates it and is set on any build.
    (Feature::AttachmentBackfill, 14),
    // 0017.
    (Feature::StickerPackInstall, 17),
    // 0018.
    (Feature::PhonePrivacy, 18),
    // 0019: reading can be synced without a receipt to the sender.
    (Feature::ReadSync, 19),
    // 0020.
    (Feature::CatchingUpSignal, 21),
    // 0020 from build 23: before, the signal could come after the first queued messages.
    (Feature::OrderedCatchingUp, 23),
    // 0027.
    (Feature::DeleteSync, 27),
    // 0028.
    (Feature::AttachmentDelete, 28),
    // 0030: before it a data URI of some 14 MB crashed signal-cli.
    (Feature::LargeRequests, 30),
];

/// 0016: a sticker that only the phone's history has can be fetched.
const HISTORY_STICKER_PACK_LEVEL: u64 = 15;

fn patch_level(version: &str) -> Option<u64> {
    const MARK: &str = "snowdrop-history.";
    version.match_indices(MARK).find_map(|(at, _)| {
        let rest = &version[at + MARK.len()..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let digits = &rest[..end];
        (!digits.is_empty()).then(|| digits.parse().unwrap_or(u64::MAX))
    })
}

/// Every feature the version has that depends on the build: none for an unknown one.
pub fn features_for_version(version: Option<&str>) -> Features {
    let level = version.and_then(patch_level);
    FEATURES
        .into_iter()
        .filter(|&(_, needed)| level.is_some_and(|level| level >= needed))
        .map(|(feature, _)| feature)
        .collect()
}

pub fn supports_history_sticker_pack(version: Option<&str>) -> bool {
    version
        .and_then(patch_level)
        .is_some_and(|level| level >= HISTORY_STICKER_PACK_LEVEL)
}
