//! What the user types to find something in a list.

/// Its words, in lower case.
#[derive(Clone, Default)]
pub struct Search(Vec<String>);

impl Search {
    pub fn new(text: &str) -> Self {
        let words = text.split_whitespace();
        Self(words.map(str::to_lowercase).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether every word is in one of the texts.
    pub fn finds(&self, texts: &[&str]) -> bool {
        let texts: Vec<_> = texts.iter().map(|text| text.to_lowercase()).collect();
        let is_there = |word: &String| texts.iter().any(|text| text.contains(word));
        self.0.iter().all(is_there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_somewhere() {
        let finds =
            |text: &str| Search::new(text).finds(&["Crimson Hour", "A rainy night", "Їжак"]);
        assert!(finds("") && finds("NIGHT crim") && finds("їЖАК"));
        assert!(!finds("crimson day"));
        // A word does not go over the end of a text.
        assert!(!finds("houra"));
        assert!(Search::new("  ").is_empty() && !Search::new(" a ").is_empty());
    }
}
