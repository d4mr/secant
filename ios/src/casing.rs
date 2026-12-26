//! Capitals for a spelling checker's suggestions. Asked about "Wrogn",
//! UIKit puts the capital where it was in the wrong word ("groWn"). It is
//! asked in small letters, and the capitals go back on here.

/// How a word is written, for writing its replacements the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Casing {
    /// "wrogn", "iPhnoe": as it stands.
    AsIs,
    /// "Wrogn"
    First,
    /// "WROGN"
    All,
}

impl Casing {
    pub fn of(word: &str) -> Casing {
        let mut letters = word.chars().filter(|c| c.is_alphabetic());
        let first = letters.next().is_some_and(char::is_uppercase);
        let rest: Vec<char> = letters.collect();
        if !first || rest.is_empty() {
            Casing::AsIs
        } else if rest.iter().all(|c| c.is_uppercase()) {
            Casing::All
        } else if rest.iter().any(|c| c.is_uppercase()) {
            Casing::AsIs
        } else {
            Casing::First
        }
    }

    /// `word` written this way. One with capitals of its own ("iPhone",
    /// "Paris") keeps them.
    pub fn write(self, word: &str) -> String {
        match self {
            Casing::All => word.to_uppercase(),
            Casing::First if !word.chars().any(char::is_uppercase) => {
                let mut letters = word.chars();
                letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
            }
            _ => word.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Casing;

    #[test]
    fn suggestions_are_written_as_the_word_was() {
        let write = |word: &str, better: &str| Casing::of(word).write(better);
        assert_eq!(write("Wrogn", "grown"), "Grown");
        assert_eq!(write("wrogn", "grown"), "grown");
        assert_eq!(write("WROGN", "grown"), "GROWN");
        assert_eq!(write("Iphnoe", "iPhone"), "iPhone");
        assert_eq!(write("parsi", "Paris"), "Paris");
        assert_eq!(write("iPhnoe", "iPhone"), "iPhone");
        assert_eq!(write("Écoel", "école"), "École");
        assert_eq!(write("I", "a"), "a");
        assert_eq!(write("Dont", "don't"), "Don't");
        assert_eq!(write("", ""), "");
    }
}
