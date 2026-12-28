//! What the program is asked to do as it is started.

use snowdrop_shell::daemon_switch::Switch;

const SAFE: &str = "--safe";
const START_IN_TRAY: &str = "--start-in-tray";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arguments {
    /// Without the user's own themes, CSS and plugins, so that a broken one can be removed.
    pub is_safe: bool,
    /// Without a window, where there is a tray to open it from.
    pub starts_in_tray: bool,
    pub switch: Option<Switch>,
}

impl Arguments {
    /// What the program does not know means nothing to it.
    pub fn read(given: &[String]) -> Self {
        let has = |flag: &str| given.iter().any(|one| one == flag);
        Self {
            is_safe: has(SAFE),
            starts_in_tray: has(START_IN_TRAY),
            switch: Switch::from_args(given),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(given: &[&str]) -> Arguments {
        Arguments::read(&given.iter().map(|&one| one.to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn only_the_exact_words_count() {
        let plain = read(&["snowdrop"]);
        assert!(!plain.is_safe && !plain.starts_in_tray && plain.switch.is_none());
        assert_eq!(
            read(&["snowdrop", "--safe=1", "start-in-tray", "safe"]),
            plain
        );
        let both = read(&["snowdrop", "--start-in-tray", "--safe"]);
        assert!(both.is_safe && both.starts_in_tray);
        let switch = read(&["snowdrop", "--switch-to-daemon"]).switch;
        assert_eq!(switch, Some(Switch::ToDaemon));
    }
}
