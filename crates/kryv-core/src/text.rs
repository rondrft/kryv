/// Makes a name safe to show on one line. Names come from folders and backups made by others, so
/// they must not control a terminal, add lines that look like ours, or change the order or hide a
/// part of what is around them.
pub fn display_text(text: &str) -> String {
    text.replace(is_deceptive, "\u{fffd}")
}

fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            // Marks, embeddings, overrides and isolates that change the direction of text.
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            // Line separators that are not control characters.
            | '\u{2028}' | '\u{2029}'
            // Invisible. The joiners stay, because emoji and several scripts need them.
            | '\u{ad}' | '\u{180e}' | '\u{200b}' | '\u{2060}'..='\u{2064}' | '\u{206a}'..='\u{206f}'
            | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}'
            // Letters that are drawn as nothing or as a space.
            | '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}'
        )
}

#[cfg(test)]
mod tests {
    use super::display_text;

    #[test]
    fn deceptive_characters_are_replaced() {
        for c in [
            '\n',
            '\r',
            '\t',
            '\x1b',
            '\x7f',
            '\u{9b}',
            '\u{61c}',
            '\u{200b}',
            '\u{200e}',
            '\u{202e}',
            '\u{2028}',
            '\u{2067}',
            '\u{feff}',
            '\u{e0041}',
            '\u{ad}',
            '\u{2062}',
            '\u{206e}',
            '\u{3164}',
        ] {
            assert_eq!(display_text(&format!("a{c}b")), "a\u{fffd}b", "{c:?}");
        }
    }

    #[test]
    fn ordinary_names_stay_as_they_are() {
        for name in [
            "shop",
            "tienda ñandú",
            "متجر",
            "חנות",
            "店",
            "क्‍ष",
            "\u{1f469}\u{200d}\u{1f4bb}",
        ] {
            assert_eq!(display_text(name), name);
        }
    }
}
