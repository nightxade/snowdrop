//! Previews of the links the user writes.

use futures_util::future::LocalBoxFuture;

use crate::backend::OutgoingPreview;

/// Looks a link up on the web. Without one no previews are made.
pub trait LinkPreviews {
    /// `None` where there is nothing to show, whatever the reason: to the user a link without a
    /// preview is nothing wrong.
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Option<OutgoingPreview>>;
}
