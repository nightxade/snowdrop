//! How far a sound or a video is.

use std::time::Duration;

fn parts(time: Duration) -> (u64, u64, u64) {
    let seconds = time.as_secs();
    (seconds / 3600, seconds % 3600 / 60, seconds % 60)
}

/// `m:ss`, or `h:mm:ss` from an hour up.
pub fn player_time(time: Duration) -> String {
    match parts(time) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// The same in words, for a screen reader.
pub fn spoken_time(time: Duration) -> String {
    let (h, m, s) = parts(time);
    let all = [(h, "hour"), (m, "minute"), (s, "second")];
    let said: Vec<_> = all
        .into_iter()
        .filter(|(n, unit)| *n > 0 || (time.as_secs() == 0 && *unit == "second"))
        .map(|(n, unit)| format!("{n} {unit}{}", if n == 1 { "" } else { "s" }))
        .collect();
    said.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_and_said() {
        for (seconds, written, said) in [
            (0, "0:00", "0 seconds"),
            (9, "0:09", "9 seconds"),
            (61, "1:01", "1 minute 1 second"),
            (120, "2:00", "2 minutes"),
            (3605, "1:00:05", "1 hour 5 seconds"),
        ] {
            let time = Duration::from_secs(seconds);
            assert_eq!(player_time(time), written);
            assert_eq!(spoken_time(time), said);
        }
        assert_eq!(player_time(Duration::from_millis(1999)), "0:01");
    }
}
