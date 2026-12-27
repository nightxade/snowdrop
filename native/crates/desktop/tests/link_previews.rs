//! What the shell refuses to look up is a link without a preview.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_desktop::{FromTheWeb, Worker};
use tokio::runtime::Handle;

#[tokio::test(flavor = "multi_thread")]
async fn nothing_on_this_computer_is_asked() {
    let listening = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listening.set_nonblocking(true).unwrap();
    let port = listening.local_addr().unwrap().port();
    let previews = FromTheWeb(Worker::new(Handle::current()));
    for url in ["no address", &format!("https://127.0.0.1:{port}/")] {
        assert_eq!(previews.fetch(url).await, None);
    }
    assert!(listening.accept().is_err());
}
