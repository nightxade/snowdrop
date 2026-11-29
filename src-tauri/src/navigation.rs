//! The main webview never leaves the app. Every navigation it is about to
//! make (a link's "Open Link" from the native context menu, a file or URL
//! dropped on the window, a script setting `location`) goes through
//! [`decide`] first: the app's own pages are allowed, a web link goes to the
//! system browser instead, and everything else is refused.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, Webview};
use url::Url;

/// What to do with a navigation of the main webview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDecision {
    /// An app page: let it load.
    Allow,
    /// A web link: don't load it here, open it in the system browser.
    OpenExternal,
    /// Anything else: nothing happens.
    Refuse,
}

/// Decides what happens to a navigation to `url`. `dev` is the dev server's
/// URL when the app runs against one.
pub fn decide(url: &Url, dev: Option<&Url>) -> NavDecision {
    if is_app(url, dev) {
        return NavDecision::Allow;
    }
    match url.scheme() {
        "http" | "https" => NavDecision::OpenExternal,
        // `about:blank` too: the app has no frames and opens no blank windows.
        _ => NavDecision::Refuse,
    }
}

/// Whether `url` is a page (or a blob made by a page) of the app itself.
fn is_app(url: &Url, dev: Option<&Url>) -> bool {
    // `<a download href="blob:<app origin>/...">` is how files are saved.
    if url.scheme() == "blob" {
        return Url::parse(url.path()).is_ok_and(|inner| inner.scheme() != "blob" && is_app(&inner, dev));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let origin = (url.scheme(), url.host_str(), url.port());
    // Linux and macOS serve the built app from `tauri://localhost`, Windows
    // and Android from `http(s)://tauri.localhost`.
    if matches!(origin, ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None)) {
        return true;
    }
    dev.is_some_and(|dev| {
        dev.scheme() == url.scheme()
            && dev.host_str() == url.host_str()
            && dev.port_or_known_default() == url.port_or_known_default()
    })
}

/// The navigation guard, as a plugin (`Builder::on_navigation` is the hook
/// Tauri has for a window made from `tauri.conf.json`).
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("snowdrop-navigation")
        .on_navigation(|webview: &Webview<R>, url: &Url| {
            let dev = tauri::is_dev().then(|| webview.app_handle().config().build.dev_url.clone()).flatten();
            match decide(url, dev.as_ref()) {
                NavDecision::Allow => true,
                NavDecision::OpenExternal => {
                    // The same checks and the same code as a click on a link.
                    if let Err(error) = crate::commands::open_in_system_browser(url.as_str()) {
                        log::debug!("navigation: couldn't open a link in the system browser ({:?})", error.kind);
                    }
                    false
                }
                NavDecision::Refuse => {
                    log::debug!("navigation: refused a navigation that leaves the app");
                    false
                }
            }
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::{decide, NavDecision::{self, Allow, OpenExternal, Refuse}};
    use url::Url;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn decision(s: &str, dev: Option<&str>) -> NavDecision {
        let dev = dev.map(url);
        decide(&url(s), dev.as_ref())
    }

    #[test]
    fn the_apps_own_origins_are_allowed() {
        for ok in [
            "tauri://localhost/",
            "tauri://localhost/index.html?safe=1",
            "tauri://localhost",
            "http://tauri.localhost/",
            "https://tauri.localhost/index.html",
        ] {
            assert_eq!(decision(ok, None), Allow, "{ok}");
        }
    }

    #[test]
    fn lookalikes_of_the_app_origin_are_not_the_app() {
        assert_eq!(decision("tauri://localhost:8080/", None), Refuse);
        assert_eq!(decision("tauri://evil.example/", None), Refuse);
        assert_eq!(decision("tauri://user@localhost/", None), Refuse);
        assert_eq!(decision("http://tauri.localhost.evil.example/", None), OpenExternal);
        assert_eq!(decision("http://tauri.localhost@evil.example/", None), OpenExternal);
        assert_eq!(decision("http://tauri.localhost:8080/", None), OpenExternal);
    }

    #[test]
    fn the_dev_server_is_the_app_only_when_there_is_one() {
        assert_eq!(decision("http://localhost:5173/", Some("http://localhost:5173")), Allow);
        assert_eq!(decision("http://localhost:5173/a/b?safe=1#x", Some("http://localhost:5173")), Allow);
        assert_eq!(decision("http://localhost:5173/", None), OpenExternal);
        assert_eq!(decision("http://localhost:5174/", Some("http://localhost:5173")), OpenExternal);
        assert_eq!(decision("https://localhost:5173/", Some("http://localhost:5173")), OpenExternal);
        assert_eq!(decision("http://localhost:5173@evil.example/", Some("http://localhost:5173")), OpenExternal);
    }

    #[test]
    fn web_links_go_to_the_system_browser() {
        assert_eq!(decision("https://signal.org/en/", None), OpenExternal);
        assert_eq!(decision("http://example.com/a?b=c#d", None), OpenExternal);
        assert_eq!(decision("HTTPS://Example.COM/", None), OpenExternal);
    }

    #[test]
    fn everything_else_is_refused() {
        for bad in [
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "javascript:alert(1)",
            "about:blank",
            "ftp://example.com/x",
            "mailto:a@b.c",
            "view-source:https://example.com/",
            "ws://example.com/",
            "blob:https://evil.example/6f1a",
            "blob:null/6f1a",
        ] {
            assert_eq!(decision(bad, None), Refuse, "{bad}");
        }
    }

    #[test]
    fn a_blob_the_app_made_is_the_app() {
        // `<a download href="blob:...">` (an attachment, the recovery key) navigates to it.
        assert_eq!(decision("blob:tauri://localhost/6f1a", None), Allow);
        assert_eq!(decision("blob:http://tauri.localhost/6f1a", None), Allow);
        assert_eq!(decision("blob:http://localhost:5173/6f1a", Some("http://localhost:5173")), Allow);
        assert_eq!(decision("blob:http://localhost:5173/6f1a", None), Refuse);
    }
}
