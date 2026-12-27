//! Numbers as a locale writes them.

use std::fmt;

use icu_decimal::DecimalFormatter;
use icu_decimal::input::Decimal;
use icu_decimal::options::DecimalFormatterOptions;
use icu_locale_core::Locale;

use crate::time::DateFormatError;

/// Building one costs far more than using it.
pub struct Numbers(DecimalFormatter);

impl fmt::Debug for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Numbers").finish_non_exhaustive()
    }
}

impl Numbers {
    pub fn new(locale: &str) -> Result<Self, DateFormatError> {
        let locale = Locale::try_from_str(locale).map_err(|_| DateFormatError::UnknownLocale)?;
        DecimalFormatter::try_new((&locale).into(), DecimalFormatterOptions::default())
            .map(Self)
            .map_err(|_| DateFormatError::Unsupported)
    }

    pub fn number(&self, number: usize) -> String {
        self.0.format(&Decimal::from(number)).to_string()
    }

    /// "1 word", or "1,204 words".
    pub fn count(&self, count: usize, unit: &str) -> String {
        let number = self.number(count);
        let s = if count == 1 { "" } else { "s" };
        format!("{number} {unit}{s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_the_locale_does() {
        let english = Numbers::new("en-GB").expect("a locale");
        assert_eq!(english.count(0, "word"), "0 words");
        assert_eq!(english.count(1, "word"), "1 word");
        assert_eq!(english.count(12_045, "word"), "12,045 words");
        let german = Numbers::new("de").expect("a locale");
        assert_eq!(german.count(12_045, "word"), "12.045 words");
        assert!(Numbers::new("no such place").is_err());
    }
}
