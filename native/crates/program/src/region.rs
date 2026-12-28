//! How the user's part of the world writes dates and numbers, and sorts names.

use gtk::glib;
use jiff::tz::TimeZone;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::numbers::Numbers;
use snowdrop_domain::time::DateFormat;

/// When the system names none that is known.
const USUAL: &str = "en-US";

#[derive(Debug)]
pub struct Region {
    pub dates: DateFormat,
    pub numbers: Numbers,
    pub order: TitleOrder,
}

impl Region {
    /// As the system is set up.
    pub fn of_the_system() -> Self {
        let names = glib::language_names();
        let locales = names.iter().filter_map(|name| tag(name));
        let mut known = locales.filter_map(|locale| Self::new(&locale));
        let region = known.next().or_else(|| Self::new(USUAL));
        region.expect("English is always there")
    }

    fn new(locale: &str) -> Option<Self> {
        Some(Self {
            dates: DateFormat::new(TimeZone::system(), locale).ok()?,
            numbers: Numbers::new(locale).ok()?,
            order: TitleOrder::new(locale)?,
        })
    }
}

/// `en_GB.UTF-8` as the web writes it: `en-GB`. `C` is no language.
fn tag(name: &str) -> Option<String> {
    let name = name.split(['.', '@']).next()?;
    (name != "C" && name != "POSIX" && !name.is_empty()).then(|| name.replace('_', "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_systems_names_become_locales() {
        assert_eq!(tag("en_GB.UTF-8").as_deref(), Some("en-GB"));
        assert_eq!(tag("sr_RS@latin").as_deref(), Some("sr-RS"));
        assert_eq!(tag("de").as_deref(), Some("de"));
        assert_eq!(tag("C.UTF-8"), None);
        assert_eq!(tag("C"), None);
    }

    #[test]
    fn there_is_one_for_what_the_system_says_and_for_the_usual() {
        assert!(Region::new("de-DE").is_some());
        assert!(Region::new(USUAL).is_some());
        assert!(Region::new("no such place").is_none());
    }
}
