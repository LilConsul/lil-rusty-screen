//! From a text to the places of a board.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Dot,
    Colon,
}

impl Mark {
    pub const CHARACTERS: [char; 2] = ['.', ':'];

    fn of(character: char) -> Option<Self> {
        match character {
            '.' => Some(Self::Dot),
            ':' => Some(Self::Colon),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub character: char,
    /// In the gap to the next place. The last place has none.
    pub mark: Option<Mark>,
}

impl Place {
    const fn of(character: char) -> Self {
        Self {
            character,
            mark: None,
        }
    }
}

/// Always `cells` long, with the text at the right. A part of a number would be a wrong number, so a text
/// that is too long gives only dashes.
pub(super) fn places(text: &str, cells: usize) -> Vec<Place> {
    const EMPTY: Place = Place::of(' ');
    let mut places: Vec<Place> = Vec::new();
    for character in text.chars() {
        match Mark::of(character) {
            None => places.push(Place::of(character)),
            Some(mark) => {
                if places.last().is_none_or(|place| place.mark.is_some()) {
                    places.push(EMPTY);
                }
                if let Some(place) = places.last_mut() {
                    place.mark = Some(mark);
                }
            }
        }
    }
    if places.last().is_some_and(|place| place.mark.is_some()) {
        places.push(EMPTY);
    }
    match cells.checked_sub(places.len()) {
        Some(free) => {
            places.splice(0..0, std::iter::repeat_n(EMPTY, free));
            places
        }
        None => vec![Place::of('-'); cells],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the places with `_` for an empty one.
    fn shown(text: &str, cells: usize) -> String {
        let places = places(text, cells);
        assert_eq!(places.len(), cells, "{text}");
        assert_eq!(places[cells - 1].mark, None, "{text}");
        let mut shown = String::new();
        for Place { character, mark } in places {
            shown.push(if character == ' ' { '_' } else { character });
            match mark {
                Some(Mark::Dot) => shown.push('.'),
                Some(Mark::Colon) => shown.push(':'),
                None => {}
            }
        }
        shown
    }

    #[test]
    fn texts_are_right_aligned() {
        for (text, expected) in [
            ("", "___"),
            ("5", "__5"),
            ("-5", "_-5"),
            ("--", "_--"),
            ("5 C", "5_C"),
            ("100", "100"),
        ] {
            assert_eq!(shown(text, 3), expected);
        }
    }

    #[test]
    fn marks_take_no_place() {
        for (text, expected) in [
            ("1.5", "__1.5"),
            ("12:34", "12:34"),
            (".5", "___.5"),
            ("5.", "__5._"),
            ("1..2", "_1._.2"),
            (":", "___:_"),
        ] {
            assert_eq!(shown(text, 4), expected);
        }
    }

    #[test]
    fn a_long_text_is_all_dashes() {
        for text in ["1000", "100.0", "10 %", "100."] {
            assert_eq!(shown(text, 3), "---", "{text}");
        }
    }
}
