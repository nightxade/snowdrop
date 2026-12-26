//! `data:` URLs: small pictures and files kept where an address is expected.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::backend::Media;

pub fn encode(media: &Media) -> String {
    let kind = &media.content_type;
    format!("data:{kind};base64,{}", STANDARD.encode(&media.bytes))
}

/// The file in a `data:` URL, whose bytes are in base64 or percent-encoded.
pub fn decode(url: &str) -> Option<Media> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    let mut head = head.split(';');
    let content_type = head.next().unwrap_or_default().to_owned();
    let bytes = if head.any(|part| part == "base64") {
        STANDARD.decode(data).ok()?
    } else {
        decode_percent(data)?
    };
    Some(Media {
        content_type,
        bytes: bytes.into(),
    })
}

/// Percent-encodes all but the characters `encodeURIComponent` keeps.
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            for digit in [byte >> 4, byte & 0xf] {
                out.extend(char::from_digit(u32::from(digit), 16).map(|c| c.to_ascii_uppercase()));
            }
        }
    }
    out
}

fn decode_percent(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        if *first != b'%' {
            out.push(*first);
            continue;
        }
        let [high, low, tail @ ..] = tail else {
            return None;
        };
        let digit = |byte: u8| char::from(byte).to_digit(16);
        out.push(u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()?);
        rest = tail;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(url: &str) -> Option<(String, String)> {
        let media = decode(url)?;
        let text = String::from_utf8(media.bytes.to_vec()).expect("text");
        Some((media.content_type, text))
    }

    #[test]
    fn both_kinds_are_read() {
        let is = |kind: &str, text: &str| Some((kind.to_owned(), text.to_owned()));
        assert_eq!(text("data:image/png;base64,aGk="), is("image/png", "hi"));
        assert_eq!(
            text("data:image/webp;name=a;base64,aGk="),
            is("image/webp", "hi")
        );
        let svg = "<svg a=\"1\">é🌸%,;</svg>";
        let url = format!("data:image/svg+xml;charset=utf-8,{}", encode_component(svg));
        assert_eq!(text(&url), is("image/svg+xml", svg));
        assert_eq!(text("data:,"), is("", ""));
    }

    #[test]
    fn what_is_broken_is_not() {
        for url in [
            "",
            "https://example.com/a,b",
            "data:image/png;base64",
            "data:image/png;base64,a",
            "data:text/plain,50%",
            "data:text/plain,%2",
            "data:text/plain,%zz",
            "data:text/plain,%+1",
        ] {
            assert_eq!(decode(url), None, "{url}");
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let media = Media {
            content_type: "image/png".to_owned(),
            bytes: vec![0, 1, 254, 255].into(),
        };
        assert_eq!(encode(&media), "data:image/png;base64,AAH+/w==");
        assert_eq!(decode(&encode(&media)), Some(media));
    }
}
