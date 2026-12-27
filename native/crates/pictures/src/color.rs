//! Photos from phones often have colours that a plain screen lacks, and say so.

use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

/// Turns pixels with the colours of `profile` into plain ones. A profile that can't be used is as
/// good as none.
pub fn to_srgb(rgba: &mut [u8], profile: &[u8]) {
    let from = ColorProfile::new_from_slice(profile).ok();
    // The pixels are red, green and blue by now, whatever the file had.
    let Some(from) = from.filter(|from| from.color_space == DataColorSpace::Rgb) else {
        return;
    };
    let (plain, options) = (ColorProfile::new_srgb(), TransformOptions::default());
    let transform = from.create_transform_8bit(Layout::Rgba, &plain, Layout::Rgba, options);
    if let Ok(transform) = transform {
        let before = rgba.to_vec();
        // It refuses only a length that is no pixels.
        let _ = transform.transform(&before, rgba);
    }
}
