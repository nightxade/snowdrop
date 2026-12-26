//! Privacy scrubbing applied by [`crate::applog`] to every log line, no
//! matter the source (Rust, the UI, or signal-cli's stderr): a log
//! file is the one place Snowdrop writes plaintext to disk outside the
//! vault, so nothing that could identify a person or unlock their data may
//! land in it unredacted.
//!
//! What's scrubbed, in order:
//! 1. Newlines (`\n`, `\r\n`, `\r`) → ` ⏎ `, so a multi-line message (a JS
//!    stack trace, a crash dump line) stays readable as separated frames
//!    instead of being smashed into one line or, worse, split into what
//!    looks like two separate log records.
//! 2. Remaining control characters (including bidi override/isolate marks),
//!    so nothing in the message can smuggle in a fake second log record or
//!    visually reorder/hide part of the line.
//! 3. `sgnl://` and `tsdevice:` URIs (they carry link keys) → `<sgnl-uri>` /
//!    `<tsdevice-uri>`; the fragment of a signal.group / signal.me /
//!    signal.art link (invite, username and sticker-pack keys) → `#<fragment>`.
//! 4. UUIDs/ACIs → `<uuid>`.
//! 5. The user's home directory prefix → `~` (it contains the username),
//!    also when URL-encoded (`%2Fhome%2Fuser`); e-mail addresses → `<email>`;
//!    safety numbers (12 groups of 5 digits, or 60 digits) → `<safety-number>`.
//! 6. Phone numbers: `+` (also `%2B`) then 7–15 digits (spaces of any kind,
//!    dashes allowed) → `<phone>`;
//!    and, without the `+`, a bare run of 10–15 digits or a `555-123-4567`
//!    grouping → `<phone>`: see [`redact_bare_phones`] for what's deliberately
//!    left alone (epoch timestamps, byte counts, versions, durations).
//! 7. Long base64/base64url runs (32+ chars: group ids, keys) → `<b64>`,
//!    including standard base64 with `/`, *except* inside a URL or file
//!    path (any `scheme://…` other than `sgnl://`): see [`redact_base64`].
//! 8. A final cap at [`MAX_LINE`] chars.
//!
//! This is a safety net, not the only line of defence: call sites should
//! still never log message bodies, contact names or raw JSON-RPC payloads
//! in the first place (lengths and types instead) — see the audit notes on
//! `process::read_loop`'s and `drain_stderr`'s own log calls.

use std::sync::OnceLock;

/// The longest a redacted line is allowed to be.
pub const MAX_LINE: usize = 2000;

fn sgnl_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)sgnl://\S+").expect("static regex"))
}

fn uuid_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
            .expect("static regex")
    })
}

/// A fragment on a signal.group / signal.me / signal.art link: it carries the
/// invite key, the username key or the sticker pack key. The host and path
/// stay readable.
fn signal_fragment_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(signal\.(?:group|me|art)(?:/[^\s#]*)?)#\S*")
            .expect("static regex")
    })
}

/// `tsdevice:/?uuid=…&pub_key=…`, the device-link URI (like `sgnl://`).
fn tsdevice_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)tsdevice:\S+").expect("static regex"))
}

fn email_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}")
            .expect("static regex")
    })
}

/// A safety number: 12 groups of 5 digits (separated by a space of any kind,
/// a dash, or the ` ⏎ ` a line break has become by then), or all 60 digits run together.
fn safety_number_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"\b\d{5}(?:(?: ⏎ |\p{Zs}|-)\d{5}){11}\b|\b\d{60}\b")
            .expect("static regex")
    })
}

/// A US-style number without a `+`: `(555) 000-1234`, or `555.000.1234`
/// standing alone (not the tail of a longer dotted number such as a version).
fn paren_phone_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\(\d{3}\)\s?\d{3}[-. ]\d{4}").expect("static regex"))
}

fn dotted_phone_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(^|[^0-9.])\d{3}\.\d{3}\.\d{4}($|[^0-9])").expect("static regex")
    })
}

/// Replaces every newline — `\n`, `\r\n` or a lone old-Mac `\r` — with
/// ` ⏎ `. Must run before `strip_controls`, which deletes `\n`/`\r`
/// themselves (they're control characters): deleting them outright is what
/// used to smash a multi-line message (a stack trace, a crash dump) into
/// one unreadable line. ` ⏎ ` is neither a control character nor one of the
/// bidi marks `strip_controls` removes, so it survives that pass intact.
fn mark_newlines(input: &str) -> String {
    input.replace("\r\n", "\n").replace(['\n', '\r'], " ⏎ ")
}

/// True for C0/C1 control characters (`char::is_control`, which already
/// covers `\n`/`\r`/`\t`) and for the Unicode bidi override/isolate marks,
/// which `is_control` doesn't: those are formatting characters, not
/// controls, but letting them through would let a malicious contact name or
/// payload visually reorder or hide parts of a log line.
fn is_stripped(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn strip_controls(input: &str) -> String {
    input.chars().filter(|c| !is_stripped(*c)).collect()
}

/// Replaces `+` followed by 7–15 digits (spaces, dashes, dots and
/// parentheses allowed between digits, as in `+1 (555) 000-1234`) with `<phone>`. Written by hand rather than as one regex: the
/// digit-count bound (not just a character-class shape) is what keeps
/// versions, ports and byte counts from ever reaching this function in the
/// first place — they don't start with `+` — while still rejecting
/// unrelated `+`-prefixed runs that are too short or too long to be a real
/// phone number.
fn redact_phones(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        // A plus: `+`, the full-width `＋`, or a URL-encoded `%2B`.
        let plus_len = match chars[i] {
            '+' | '\u{ff0b}' => 1,
            '%' if chars.get(i + 1) == Some(&'2')
                && matches!(chars.get(i + 2), Some('B' | 'b')) =>
            {
                3
            }
            _ => 0,
        };
        if plus_len == 0 {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut j = i + plus_len;
        let mut digits = 0u32;
        let mut last_digit_end = i + plus_len;
        while j < chars.len()
            && (chars[j].is_ascii_digit()
                || matches!(chars[j], '-' | '.' | '(' | ')')
                || is_space(chars[j]))
        {
            if chars[j].is_ascii_digit() {
                digits += 1;
                last_digit_end = j + 1;
            }
            j += 1;
            if digits > 15 {
                break;
            }
        }
        if (7..=15).contains(&digits) {
            out.push_str("<phone>");
            i = last_digit_end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// A space of any kind between the digits of a number: the ASCII space and the
/// Unicode space separators (no-break space, narrow no-break space, thin space,
/// ideographic space, ...), which keyboards and phone formatters do produce.
fn is_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Body characters for a candidate base64/base64url run, including the
/// standard alphabet's `/`: group ids are standard base64 and can contain
/// one. A run holding a `/` is held to a stricter test than one without (see
/// [`looks_like_base64`]) and never starts with `//` (a URL's authority), so
/// URLs and paths such as `tauri://localhost/assets/index-DFVCqG64.js` aren't
/// mistaken for key material.
fn is_base64_body(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '_' | '=' | '/')
}

/// A run is only redacted when it stands alone — not visibly part of a URL
/// or file path. The character immediately before and after it must be the
/// start/end of the string, whitespace, a quote, or one of `` =,:;()[]{} ``;
/// specifically *not* `/` (a path/URL separator) or `.` (a file extension,
/// or a domain/sentence boundary). This is what keeps the base64 rule from
/// firing on `tauri://…`, `file://…`, `http(s)://…/path`, a
/// `/home/user/.local/share/…` path, or a `name@scheme://host/file.js:1:2`
/// stack frame: the candidate run in each of those is always touching a
/// `/` or `.` on at least one side.
fn is_standalone_boundary(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '"' | '`' | '=' | ',' | ':' | ';' | '(' | ')' | '[' | ']' | '{' | '}'
                )
        }
    }
}

/// Worth treating as key material rather than an ordinary word, path
/// segment or plain number: 32+ chars, and containing either both a letter
/// and a digit, or a `+`/`=` (base64 padding/alphabet characters that are
/// otherwise rare in plain prose or identifiers). A run of pure digits (a
/// byte count) or pure letters (a long word or path segment) doesn't count.
///
/// A run containing `/` must additionally mix upper case, lower case and
/// digits (or end in `=` padding, or hold a `+`) and must not start with
/// `//`: random base64 almost always does, while relative/absolute paths and
/// URLs are usually all lower case, and `scheme://…` always starts `//`.
fn looks_like_base64(run: &[char]) -> bool {
    if run.len() < 32 {
        return false;
    }
    let has_letter = run.iter().any(char::is_ascii_alphabetic);
    let has_digit = run.iter().any(char::is_ascii_digit);
    let has_marker = run.iter().any(|c| matches!(c, '+' | '='));
    if run.contains(&'/') {
        if run.starts_with(&['/', '/']) {
            return false;
        }
        let has_upper = run.iter().any(char::is_ascii_uppercase);
        let has_lower = run.iter().any(char::is_ascii_lowercase);
        return (has_upper && has_lower && has_digit) || has_marker;
    }
    (has_letter && has_digit) || has_marker
}

/// Replaces standalone 32+-char base64/base64url-looking runs with `<b64>`.
/// Hand-written rather than one regex, like [`redact_phones`]: the `regex`
/// crate has no look-around, and "is this run standalone, not part of a URL
/// or path" is exactly a look-around question (see [`is_standalone_boundary`]).
fn redact_base64(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if !is_base64_body(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_base64_body(chars[i]) {
            i += 1;
        }
        let run = &chars[start..i];
        let before = start.checked_sub(1).map(|p| chars[p]);
        let after = chars.get(i).copied();
        if looks_like_base64(run) && is_standalone_boundary(before) && is_standalone_boundary(after)
        {
            out.push_str("<b64>");
        } else {
            out.extend(run);
        }
    }
    out
}

/// True for an epoch timestamp (seconds or milliseconds, years 2001-2033): a
/// 10- or 13-digit run starting with `1`. No real phone number looks like
/// that (a NANP national number never starts with `1`, and with the country
/// code it's 11 digits), and these show up everywhere in logs.
fn is_epoch_like(digits: &[char]) -> bool {
    matches!(digits.len(), 10 | 13) && digits[0] == '1'
}

/// Redacts phone numbers written without a leading `+`: a bare run of 10–15
/// digits, or a `ddd-ddd-dddd` / `ddd ddd dddd` grouping. Deliberately left
/// alone: anything shorter than 10 digits (so `took 1849 ms`, byte counts up
/// to 999 999 999, ports, versions, ISO dates and times), epoch timestamps
/// ([`is_epoch_like`]), runs touching a letter, `_`, or a decimal/version
/// separator (`1234567890.5`, `v12345678901-2`), and anything longer than 15
/// digits. A 10-digit number that isn't epoch-like (such as `2147483647`) is
/// redacted: an acceptable false positive in a log.
fn redact_bare_phones(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let glued = |c: Option<char>, other_side: Option<char>| -> bool {
        match c {
            Some(c) if c.is_alphanumeric() || c == '_' => true,
            Some('.' | '-') => other_side.is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    };
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // A maximal digit run, then look at what touches it.
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        let run = &chars[start..i];
        let before = start.checked_sub(1).map(|p| chars[p]);
        let after = chars.get(i).copied();
        let before2 = start.checked_sub(2).map(|p| chars[p]);
        let after2 = chars.get(i + 1).copied();
        if glued(before, before2) {
            out.extend(run);
            continue;
        }
        // `ddd-ddd-dddd` / `ddd ddd dddd`: this run is the first group.
        if run.len() == 3 && after.is_some_and(|c| c == '-' || is_space(c)) {
            let sep = after.unwrap_or('-');
            let rest = &chars[i + 1..];
            if rest.len() >= 8
                && rest[..3].iter().all(char::is_ascii_digit)
                && rest[3] == sep
                && rest[4..8].iter().all(char::is_ascii_digit)
                && !glued(rest.get(8).copied(), rest.get(9).copied())
            {
                out.push_str("<phone>");
                i += 1 + 8;
                continue;
            }
        }
        if glued(after, after2) {
            out.extend(run);
            continue;
        }
        if (10..=15).contains(&run.len()) && !is_epoch_like(run) {
            out.push_str("<phone>");
        } else {
            out.extend(run);
        }
    }
    out
}

/// Replaces the user's home directory (it contains the username) with `~`,
/// wherever it appears as a path prefix: followed by `/`, or by anything
/// that can't continue a directory name.
fn redact_home(input: &str, home: Option<&str>) -> String {
    let Some(home) = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| h.len() > 1)
    else {
        return input.to_string();
    };
    let plain = replace_home_prefix(input, home);
    // The same path inside a URL-encoded value (`%2Fhome%2Fuser`).
    let upper = replace_home_prefix(&plain, &home.replace('/', "%2F"));
    replace_home_prefix(&upper, &home.replace('/', "%2f"))
}

fn replace_home_prefix(input: &str, home: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find(home) {
        let after = &rest[at + home.len()..];
        // A `.` only continues the name when a name character follows it
        // (`/home/alice.bak`); a sentence-ending `.` does not.
        let mut following = after.chars();
        let continues_name = match following.next() {
            Some('.') => following
                .next()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')),
            Some(c) => c.is_alphanumeric() || matches!(c, '_' | '-'),
            None => false,
        };
        out.push_str(&rest[..at]);
        if continues_name {
            out.push_str(home);
        } else {
            out.push('~');
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn home_dir() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();
    HOME.get_or_init(|| std::env::var("HOME").ok().filter(|h| !h.is_empty()))
        .as_deref()
}

/// The user's home directory replaced with `~` in `input`, nothing else
/// touched: for error text that crosses IPC to the UI (see
/// [`serialize_home_redacted`]), where an account number or a path the user
/// typed must stay readable but the username in `/home/<user>/…` must not
/// travel. Same rule as the log's own step 5.
pub fn redact_home_dir(input: &str) -> String {
    redact_home(input, home_dir())
}

/// `#[serde(serialize_with = "...")]` for a `String` that goes to the UI as
/// error text: written through [`redact_home_dir`].
pub fn serialize_home_redacted<S: serde::Serializer>(
    value: &str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&redact_home_dir(value))
}

/// [`serialize_home_redacted`] for a list of strings.
pub fn serialize_home_redacted_all<S: serde::Serializer>(
    values: &[String],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = serializer.serialize_seq(Some(values.len()))?;
    for value in values {
        seq.serialize_element(&redact_home_dir(value))?;
    }
    seq.end()
}

fn cap(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

/// Redacts one log message. Idempotent-ish: running it twice is harmless
/// (the placeholders themselves never match any of the patterns above).
pub fn redact(input: &str) -> String {
    redact_with_home(input, home_dir())
}

fn redact_with_home(input: &str, home: Option<&str>) -> String {
    let newlines_marked = mark_newlines(input);
    let stripped = strip_controls(&newlines_marked);
    let no_sgnl = sgnl_re().replace_all(&stripped, "<sgnl-uri>");
    let no_tsdevice = tsdevice_re().replace_all(&no_sgnl, "<tsdevice-uri>");
    let no_fragment = signal_fragment_re().replace_all(&no_tsdevice, "${1}#<fragment>");
    let no_uuid = uuid_re().replace_all(&no_fragment, "<uuid>");
    let no_home = redact_home(&no_uuid, home);
    let no_email = email_re().replace_all(&no_home, "<email>");
    let no_safety = safety_number_re().replace_all(&no_email, "<safety-number>");
    let no_phone = redact_phones(&no_safety);
    let no_paren = paren_phone_re().replace_all(&no_phone, "<phone>");
    let no_dotted = dotted_phone_re().replace_all(&no_paren, "${1}<phone>${2}");
    let no_bare = redact_bare_phones(&no_dotted);
    let no_b64 = redact_base64(&no_bare);
    cap(&no_b64, MAX_LINE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_a_plain_phone_number() {
        assert_eq!(redact("calling +15551234567 now"), "calling <phone> now");
    }

    #[test]
    fn redacts_a_phone_number_with_spaces_and_dashes() {
        assert_eq!(redact("to +1 555-123-4567 please"), "to <phone> please");
    }

    #[test]
    fn leaves_too_short_a_number_alone() {
        // 6 digits: below the 7-digit floor.
        assert_eq!(redact("code +123456"), "code +123456");
    }

    #[test]
    fn leaves_too_long_a_number_alone() {
        // 16 digits: above the 15-digit ceiling.
        assert_eq!(redact("id +1234567890123456"), "id +1234567890123456");
    }

    #[test]
    fn redacts_a_uuid_lower_and_upper_case() {
        assert_eq!(
            redact("aci 11111111-1111-4111-8111-111111111111 linked"),
            "aci <uuid> linked"
        );
        assert_eq!(
            redact("ACI 11111111-1111-4111-8111-111111111111 linked"),
            "ACI <uuid> linked"
        );
    }

    #[test]
    fn redacts_an_sgnl_uri_whole() {
        let line = redact("open sgnl://signal.me/#p/+15551234567 to link");
        assert_eq!(line, "open <sgnl-uri> to link");
    }

    #[test]
    fn redacts_a_long_base64_run() {
        let b64 = "QWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXoxMjM0NTY=";
        assert!(b64.len() >= 32);
        assert_eq!(redact(&format!("group {b64} synced")), "group <b64> synced");
    }

    #[test]
    fn leaves_a_short_base64_like_run_alone() {
        assert_eq!(redact("key QWJjZGVmZ2g="), "key QWJjZGVmZ2g=");
    }

    #[test]
    fn leaves_a_long_run_of_pure_digits_alone() {
        // A big byte count, not base64.
        let digits = "1".repeat(40);
        assert_eq!(redact(&digits), digits);
    }

    #[test]
    fn leaves_a_long_run_of_pure_letters_alone() {
        // Not base64-looking: no digit and no +/= marker.
        let letters = "a".repeat(40);
        assert_eq!(redact(&letters), letters);
    }

    #[test]
    fn does_not_mangle_a_tauri_asset_url() {
        // The exact false positive from a real user log: this used to come
        // out as "tauri:<b64>.js:1:4460".
        let line = "tauri://localhost/assets/index-DFVCqG64.js:1:4460";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn does_not_mangle_a_js_stack_frame_crossing_a_tauri_url() {
        let line = "chooseAccount@tauri://localhost/assets/signal-cli-BNewf0fZ.js:5:10012";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn does_not_mangle_a_file_url() {
        let line = "file:///home/user/.local/share/Snowdrop/snowdrop.log";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn does_not_mangle_an_http_url_with_a_path() {
        let line = "GET https://example.com/assets/app-ab12cd34.js failed";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn does_not_mangle_a_local_share_path() {
        let line = "wrote snowdrop.log to /home/user/.local/share/Snowdrop/logs";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn still_redacts_a_uuid_and_a_phone_number_inside_a_url() {
        let line = "http://example.com/users/11111111-1111-4111-8111-111111111111/+15551234567";
        assert_eq!(redact(line), "http://example.com/users/<uuid>/<phone>");
    }

    #[test]
    fn redacts_a_standalone_base64_run_even_next_to_punctuation() {
        let b64 = "QWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXoxMjM0NTY=";
        assert_eq!(redact(&format!("(group: {b64})")), "(group: <b64>)");
    }

    #[test]
    fn leaves_timestamps_versions_ports_and_byte_counts_alone() {
        for safe in [
            "2026-10-06T09:12:03.123Z",
            "signal-cli 0.14.8",
            "listening on port 8080",
            "wrote 1048576 bytes",
        ] {
            assert_eq!(redact(safe), safe, "false positive on {safe:?}");
        }
    }

    #[test]
    fn strips_control_characters_but_keeps_newlines_as_separators() {
        // `\n` becomes a visible separator, not nothing: a multi-line
        // message must stay readable as separated frames. The other
        // control characters (tab, bell) are still stripped outright.
        assert_eq!(redact("a\nb\tc\u{0007}d"), "a ⏎ bcd");
    }

    #[test]
    fn replaces_crlf_and_lone_cr_with_the_same_separator_as_lf() {
        assert_eq!(redact("a\r\nb"), "a ⏎ b");
        assert_eq!(redact("a\rb"), "a ⏎ b");
    }

    #[test]
    fn keeps_a_multi_line_stack_trace_readable() {
        let trace = "SignalCliError: not found\n  at P (app.js:1:1)\n  at check (app.js:1:2)";
        assert_eq!(
            redact(trace),
            "SignalCliError: not found ⏎   at P (app.js:1:1) ⏎   at check (app.js:1:2)",
        );
    }

    #[test]
    fn strips_bidi_control_characters() {
        assert_eq!(redact("a\u{202E}b\u{2066}c"), "abc");
    }

    #[test]
    fn caps_line_length() {
        // Plain digits: long, but not base64 (all-digit runs are exempt)
        // and not anything else this module redacts, so the cap is the
        // only thing that can act on it.
        let long = "1".repeat(3000);
        let out = redact(&long);
        assert_eq!(out.chars().count(), MAX_LINE);
    }

    #[test]
    fn redaction_happens_before_the_length_cap() {
        // A phone number sitting right at the edge of the cap must still be
        // redacted, not left half-truncated.
        let line = format!("{}+15551234567", "a".repeat(1990));
        let out = redact(&line);
        assert!(out.contains("<phone>"), "{out}");
    }

    #[test]
    fn multiple_patterns_in_one_line_are_all_redacted() {
        let line = "from +15551234567 aci 11111111-1111-4111-8111-111111111111";
        assert_eq!(redact(line), "from <phone> aci <uuid>");
    }

    #[test]
    fn redacts_a_standard_base64_group_id_containing_slashes() {
        let id = "Ab3/dEf+gHi9JkL2mNo5PqR8sTu1VwX4yZa7BcD0eFg=";
        assert_eq!(redact(&format!("group {id} synced")), "group <b64> synced");
        let slashy = "Ab3/dEf/gHi9JkL2mNo5PqR8sTu1VwX4yZa7BcD0eFg";
        assert_eq!(
            redact(&format!("group {slashy} synced")),
            "group <b64> synced"
        );
        assert_eq!(redact(&format!("(id: {slashy})")), "(id: <b64>)");
    }

    #[test]
    fn a_slash_run_inside_a_url_is_still_left_alone() {
        for line in [
            "https://example.com/Ab3/dEf/gHi9JkL2mNo5PqR8sTu1VwX4yZa7BcD0eFg",
            "http://localhost/Ab3dEfgHi9JkL2mNo5PqR8sTu1VwX4yZa7/BcD0eFg",
            "src/core/backend/signal-cli/normalise/ranges2",
            "/usr/local/share/snowdrop/vault/blobs/aa11bb22cc",
        ] {
            assert_eq!(redact(line), line, "{line}");
        }
    }

    #[test]
    fn redacts_bare_phone_numbers() {
        assert_eq!(redact("calling 15551234567 now"), "calling <phone> now");
        assert_eq!(redact("local 5551234567."), "local <phone>.");
        assert_eq!(redact("to 555-123-4567 please"), "to <phone> please");
        assert_eq!(redact("to 555 123 4567 please"), "to <phone> please");
        assert_eq!(redact("447911123456"), "<phone>");
    }

    #[test]
    fn keeps_perf_numbers_timestamps_and_counts_readable() {
        for safe in [
            "took 1849 ms",
            "took 12345 ms (budget 20000)",
            "ts 1760912345678",
            "sent at 1760912345",
            "wrote 1048576 bytes",
            "size 987654321 bytes",
            "2026-10-06 09:12:03 up",
            "pid 123456 port 8080",
            "ratio 1234567890.5",
            "build-1234567890-x",
            "hex ab12345678901234cd",
            "id 12345678901234567890",
        ] {
            assert_eq!(redact(safe), safe, "false positive on {safe:?}");
        }
    }

    #[test]
    fn ui_error_text_helpers_replace_only_the_home_directory() {
        let Some(home) = std::env::var("HOME")
            .ok()
            .map(|h| h.trim_end_matches('/').to_string())
            .filter(|h| h.len() > 1)
        else {
            return;
        };
        #[derive(serde::Serialize)]
        struct Shape {
            #[serde(serialize_with = "serialize_home_redacted")]
            one: String,
            #[serde(serialize_with = "serialize_home_redacted_all")]
            many: Vec<String>,
        }
        let shape = Shape {
            one: format!("{home}/a +15551234567"),
            many: vec![format!("{home}/b"), "plain".into()],
        };
        let json = serde_json::to_value(&shape).unwrap();
        assert_eq!(
            json["one"], "~/a +15551234567",
            "numbers are not the home path's business"
        );
        assert_eq!(json["many"], serde_json::json!(["~/b", "plain"]));
        assert_eq!(redact_home_dir(&format!("x {home}")), "x ~");
    }

    #[test]
    fn replaces_the_home_directory_with_a_tilde() {
        let r = |s: &str| redact_with_home(s, Some("/home/alice"));
        assert_eq!(
            r("Couldn't start signal-cli (/home/alice/.local/share/x/signal-cli)"),
            "Couldn't start signal-cli (~/.local/share/x/signal-cli)"
        );
        assert_eq!(
            r("file:///home/alice/a and /home/alice"),
            "file://~/a and ~"
        );
        assert_eq!(r("vault at /home/alice, ok"), "vault at ~, ok");
        // A longer directory name that merely starts with the home path is left alone.
        assert_eq!(
            r("/home/alice2/x /home/alice-b/y"),
            "/home/alice2/x /home/alice-b/y"
        );
        assert_eq!(r("/home/bob/x"), "/home/bob/x");
        // Unknown, empty or root homes never match anything.
        assert_eq!(redact_with_home("/home/alice", None), "/home/alice");
        assert_eq!(redact_with_home("/x", Some("/")), "/x");
        assert_eq!(redact_with_home("/x", Some("")), "/x");
    }

    // ─── Links, devices, formatted numbers, safety numbers, e-mail, encoded home ───

    #[test]
    fn scrubs_the_fragment_of_signal_links() {
        for (input, expected) in [
            (
                "joined https://signal.group/#CjQKIKb4ZsQ-secret ok",
                "joined https://signal.group/#<fragment> ok",
            ),
            (
                "https://signal.me/#eu/aBcDeF123_-secretkey",
                "https://signal.me/#<fragment>",
            ),
            (
                "https://signal.art/addstickers/#pack_id=0123abcd&pack_key=00ff",
                "https://signal.art/addstickers/#<fragment>",
            ),
            ("see signal.group/#abc123", "see signal.group/#<fragment>"),
            (
                "HTTPS://SIGNAL.GROUP/#abc",
                "HTTPS://SIGNAL.GROUP/#<fragment>",
            ),
        ] {
            assert_eq!(redact(input), expected, "{input}");
        }
        let out = redact(
            "https://signal.art/addstickers/#pack_id=0123456789abcdef0123456789abcdef&pack_key=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        assert!(!out.contains("pack_key"), "{out}");
        assert!(!out.contains("0123456789abcdef"), "{out}");
    }

    #[test]
    fn leaves_signal_links_without_a_fragment_and_other_fragments_alone() {
        assert_eq!(
            redact("see https://signal.org/#section and signal.group docs"),
            "see https://signal.org/#section and signal.group docs"
        );
        assert_eq!(
            redact("GET https://signal.art/addstickers/ 200"),
            "GET https://signal.art/addstickers/ 200"
        );
    }

    #[test]
    fn scrubs_tsdevice_uris() {
        assert_eq!(
            redact("link tsdevice:/?uuid=abcDEF123&pub_key=BQsecret%2Bkey done"),
            "link <tsdevice-uri> done"
        );
        assert_eq!(redact("TSDEVICE:/?uuid=x"), "<tsdevice-uri>");
    }

    #[test]
    fn scrubs_formatted_phone_numbers() {
        for input in [
            "+1 (555) 000-1234",
            "+1.555.000.1234",
            "(555) 000-1234",
            "(555)000-1234",
            "555.000.1234",
            "+49 (0) 151 1234 5678",
            "+44 20 7946 0958",
            "+1-555-000-1234",
        ] {
            assert_eq!(
                redact(&format!("call {input} now")),
                "call <phone> now",
                "{input}"
            );
            assert_eq!(
                redact(&format!("call {input}.")),
                "call <phone>.",
                "{input} at a sentence end"
            );
        }
    }

    #[test]
    fn scrubs_safety_numbers() {
        let groups = [
            "12345", "67890", "11111", "22222", "33333", "44444", "55555", "66666", "77777",
            "88888", "99999", "00000",
        ];
        assert_eq!(
            redact(&format!("safety {}", groups.join(" "))),
            "safety <safety-number>"
        );
        // Shown four rows of three groups: newlines become " ⏎ " before this runs.
        let rows = format!(
            "{}\n{}\n{}\n{}",
            groups[0..3].join(" "),
            groups[3..6].join(" "),
            groups[6..9].join(" "),
            groups[9..12].join(" ")
        );
        assert_eq!(redact(&rows), "<safety-number>");
        assert_eq!(
            redact(&format!("fp {}", groups.concat())),
            "fp <safety-number>"
        );
        assert!(!redact(&groups.join(" ")).contains("12345"));
    }

    #[test]
    fn scrubs_email_addresses() {
        assert_eq!(
            redact("mail bob.smith+tag@example.co.uk now"),
            "mail <email> now"
        );
        assert_eq!(redact("<alice@example.com>"), "<<email>>");
    }

    #[test]
    fn scrubs_the_url_encoded_home_directory() {
        let r = |s: &str| redact_with_home(s, Some("/home/alice"));
        assert_eq!(
            r("path=%2Fhome%2Falice%2F.local%2Fshare"),
            "path=~%2F.local%2Fshare"
        );
        assert_eq!(r("path=%2fhome%2falice"), "path=~");
        assert_eq!(r("%2Fhome%2Fbob%2Fx"), "%2Fhome%2Fbob%2Fx");
        assert_eq!(r("%2Fhome%2Falice2%2Fx"), "%2Fhome%2Falice2%2Fx");
    }

    #[test]
    fn replaces_the_home_directory_at_the_end_of_a_sentence_or_group() {
        let r = |s: &str| redact_with_home(s, Some("/home/alice"));
        assert_eq!(r("nothing at /home/alice."), "nothing at ~.");
        assert_eq!(r("see /home/alice, then"), "see ~, then");
        assert_eq!(r("(in /home/alice)"), "(in ~)");
        assert_eq!(r("in /home/alice"), "in ~");
        assert_eq!(r("in /home/alice. Next"), "in ~. Next");
        assert_eq!(r("in /home/alice;"), "in ~;");
        // A longer name, or a dotted one, is still not the home directory.
        assert_eq!(
            r("/home/alicex and /home/alicex."),
            "/home/alicex and /home/alicex."
        );
        assert_eq!(r("/home/alice.bak/x"), "/home/alice.bak/x");
        assert_eq!(r("/home/alice-b."), "/home/alice-b.");
    }

    #[test]
    fn scrubs_url_encoded_plus_numbers() {
        assert_eq!(redact("to=%2B15550001234&x=1"), "to=<phone>&x=1");
        assert_eq!(redact("to=%2b15550001234&x=1"), "to=<phone>&x=1");
        assert_eq!(redact("to=%2B1%20555"), "to=%2B1%20555", "too few digits");
    }

    #[test]
    fn scrubs_numbers_separated_by_unicode_spaces() {
        for sp in ['\u{a0}', '\u{202f}', '\u{2009}', '\u{3000}'] {
            let plus = format!("x +1{sp}555{sp}000{sp}1234 y");
            assert_eq!(redact(&plus), "x <phone> y", "{sp:?}");
            let bare = format!("x 555{sp}000{sp}1234 y");
            assert_eq!(redact(&bare), "x <phone> y", "{sp:?}");
        }
        assert_eq!(redact("x \u{ff0b}15550001234 y"), "x <phone> y");
    }

    #[test]
    fn scrubs_sgnl_uris_in_any_case() {
        assert_eq!(
            redact("SGNL://linkdevice?uuid=abc&pub_key=Zm9vYmFy"),
            "<sgnl-uri>"
        );
        assert_eq!(
            redact("open Sgnl://signal.me/#p/x now"),
            "open <sgnl-uri> now"
        );
    }

    #[test]
    fn scrubs_safety_numbers_in_other_separators() {
        let groups = [
            "12345", "67890", "11111", "22222", "33333", "44444", "55555", "66666", "77777",
            "88888", "99999", "00000",
        ];
        assert_eq!(
            redact(&format!("safety {}", groups.join("-"))),
            "safety <safety-number>"
        );
        assert_eq!(
            redact(&format!("safety {}", groups.join("\u{a0}"))),
            "safety <safety-number>"
        );
        assert_eq!(
            redact(&format!("safety {}", groups.join("\u{202f}"))),
            "safety <safety-number>"
        );
    }

    #[test]
    fn does_not_over_redact_ordinary_log_text() {
        for line in [
            "signal-cli 0.13.9 started",
            "version 1.2.3.4 build 2026.11.28",
            "took 1849 ms, 2.5s total, retry in 30 s",
            "downloaded 123456789 bytes (12.3 MB)",
            "at 12:34:56 and 2026-11-28T12:34:56Z",
            "epoch 1700000000 and 1700000000123",
            "pid 12345 port 8080 attempt 3/5",
            "ip 192.168.100.1 and 10.0.0.12",
            "code 12345 67890 only two groups",
            "see 123-45-6789 and 1.5.7.9.11 and a+b=3",
            "frame handler@http://localhost:1420/src/main.ts:10:2",
            "pack id 0123abcd, no key here",
            "user@host is a prompt, not mail; so is name@",
            "range 100-200 and +5 and +1.5",
        ] {
            assert_eq!(redact(line), line, "{line}");
        }
    }
}
