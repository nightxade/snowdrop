//! Which links may be handed to the system's browser or mail program.

use crate::error::{Error, ErrorKind};

/// Checks `url` and hands it to `open` (the window's launcher): the one way out
/// for every link. The string that is checked is the string that is opened.
pub fn open_in_system_browser(
    url: &str,
    open: impl FnOnce(&str) -> Result<(), Error>,
) -> Result<(), Error> {
    let url = url.trim();
    if !is_external_url(url) {
        return Err(Error::new(
            ErrorKind::Config,
            "Only web and email links can be opened.",
        ));
    }
    open(url)
}

/// Web links and `mailto:` links; judged exactly as given (no trimming), so
/// what passes is what gets opened. A `mailto:` link with an `attach` or
/// `attachment` parameter is refused: some mail clients attach the named
/// local file to the draft.
pub fn is_external_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if url.len() > 4096 || url.chars().any(char::is_control) {
        return false;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return true;
    }
    lower.starts_with("mailto:") && !mailto_attaches(url)
}

/// Whether a `mailto:` URL has an `attach`/`attachment` parameter. The name is
/// percent-decoded first and compared case-insensitively afterwards, so
/// `%41ttach` is caught like `Attach`.
fn mailto_attaches(url: &str) -> bool {
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    let query = query.split('#').next().unwrap_or("");
    query.split(['&', ';']).any(|pair| {
        let name = pair.split('=').next().unwrap_or("");
        let name = percent_decode_lossy(name).trim().to_ascii_lowercase();
        matches!(name.as_str(), "attach" | "attachment")
    })
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "two hex digits make at most 255"
)]
fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_web_and_mail_links() {
        assert!(is_external_url("https://signal.org"));
        assert!(is_external_url("mailto:a@b.c"));
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "tauri://localhost",
            "smb://x",
            "https://a\nb",
        ] {
            assert!(!is_external_url(bad), "{bad}");
        }
    }

    #[test]
    fn a_link_is_judged_exactly_as_it_will_be_opened() {
        // Leading whitespace of any kind fails the check itself, so there is no
        // "check the trimmed copy, open the original" gap.
        for padded in [
            " https://signal.org",
            "\u{a0}https://signal.org",
            "\u{2003}mailto:a@b.c",
            "\thttps://x.org",
        ] {
            assert!(!is_external_url(padded), "{padded:?}");
        }
        assert!(is_external_url("HTTPS://signal.org"));
    }

    #[test]
    fn mailto_links_that_attach_a_file_are_refused() {
        for bad in [
            "mailto:a@b.c?attach=/etc/passwd",
            "mailto:a@b.c?subject=hi&attachment=/home/u/.ssh/id_rsa",
            "mailto:a@b.c?ATTACH=/x",
            "mailto:a@b.c?Attachment=/x",
            "mailto:?attach=/x",
            "mailto:a@b.c?subject=hi&Attach=/x&body=y",
            "mailto:a@b.c?%61ttach=/x",
            "mailto:a@b.c?subject=hi;attach=/x",
            "mailto:a@b.c?%41ttach=/etc/passwd",
            "mailto:a@b.c?%41TTACH=/etc/passwd",
            "mailto:a@b.c?subject=x&%41ttachment=/home/u/.ssh/id_rsa",
        ] {
            assert!(!is_external_url(bad), "{bad}");
        }
        for fine in [
            "mailto:a@b.c",
            "mailto:a@b.c?subject=hi&body=see%20attached",
            "mailto:a@b.c?subject=attach%3D1",
            "mailto:a@b.c?cc=x@y.z",
            "mailto:a@b.c#attach=1",
            "https://example.com/?attach=1",
        ] {
            assert!(is_external_url(fine), "{fine}");
        }
    }

    #[test]
    fn only_a_checked_link_reaches_the_launcher_and_as_checked() {
        let mut opened = Vec::new();
        let mut open = |url: &str| {
            open_in_system_browser(url, |u| {
                opened.push(u.to_owned());
                Ok(())
            })
        };
        assert!(open("  https://signal.org ").is_ok());
        assert!(open("file:///etc/passwd").is_err());
        assert!(open("mailto:a@b.c?attach=/x").is_err());
        assert_eq!(opened, ["https://signal.org"]);
    }
}
