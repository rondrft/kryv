//! Fits the text for people in the width of their terminal.

use unicode_width::UnicodeWidthStr;

/// Below this, breaking the lines makes them harder to read than what the terminal does.
const NARROWEST: usize = 24;

/// Columns where the text after a label can start, such as `ok       vault: ...`.
const LABEL: usize = 12;

/// Breaks the lines that do not fit, between words, and indents what follows under its text.
/// A path, an address or a command between backquotes stays whole, so that it can be copied.
pub fn wrap(text: &str, width: usize) -> String {
    if width < NARROWEST {
        return text.to_owned();
    }
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| wrap_line(line, width))
        .collect();
    lines.join("\n")
}

fn wrap_line(line: &str, width: usize) -> String {
    if line.width() <= width {
        return line.to_owned();
    }
    let start = line.len() - line.trim_start().len();
    let hang = label_end(line).unwrap_or(start + 2);
    let mut result = line[..start].to_owned();
    let mut column = start;
    let mut is_first = true;
    for (spaces, word) in words(&line[start..]) {
        let length = word.width();
        if !is_first && column + spaces + length > width {
            result.push('\n');
            result.push_str(&" ".repeat(hang));
            column = hang;
        } else {
            result.push_str(&" ".repeat(spaces));
            column += spaces;
        }
        result.push_str(word);
        column += length;
        is_first = false;
    }
    result
}

/// Column of the text after a label and two or more spaces, if the line starts like that.
fn label_end(line: &str) -> Option<usize> {
    let start = line.len() - line.trim_start().len();
    let gap = start + line[start..].find("  ")?;
    let end = gap + (line[gap..].len() - line[gap..].trim_start().len());
    (end <= LABEL).then_some(end)
}

/// The words of a line, each with the spaces before it. A command between backquotes is one.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let word = rest.trim_start_matches(' ');
        let spaces = rest.len() - word.len();
        let mut is_command = false;
        let end = word.find(|c| {
            is_command ^= c == '`';
            c == ' ' && !is_command
        });
        // Without its pair, a backquote is a character like any other.
        let end = match end {
            None if is_command => word.find(' '),
            end => end,
        };
        let (word, next) = word.split_at(end.unwrap_or(word.len()));
        words.push((spaces, word));
        rest = next;
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_fits_stays_as_it_is() {
        for text in ["", "Vault locked.", "  a:  b", "one\n\ntwo\n"] {
            assert_eq!(wrap(text, 40), text);
        }
        let long = "a line that is longer than the terminal";
        assert_eq!(wrap(long, 10), long);
    }

    #[test]
    fn long_lines_break_between_words_under_their_text() {
        assert_eq!(
            wrap(
                "  .env: edited on disk: FIRST_KEY, SECOND_KEY, THIRD_KEY",
                30
            ),
            "  .env: edited on disk:\n    FIRST_KEY, SECOND_KEY,\n    THIRD_KEY"
        );
        assert_eq!(
            wrap("PROBLEM  vault: the file of the vault is damaged", 30),
            "PROBLEM  vault: the file of\n         the vault is damaged"
        );
        assert_eq!(
            wrap(
                "Your recovery key opens the vault.\nKeep it safe, please.",
                24
            ),
            "Your recovery key opens\n  the vault.\nKeep it safe, please."
        );
    }

    #[test]
    fn what_the_user_copies_stays_whole() {
        let url = format!("  https://example.com/{}", "a".repeat(80));
        assert_eq!(wrap(&url, 40), url);
        assert_eq!(
            wrap(
                "hint: to use it, run `kryv project link \"my shop\"`; or stop",
                30
            ),
            "hint: to use it, run\n  `kryv project link \"my shop\"`;\n  or stop"
        );
        assert_eq!(
            wrap("a lonely ` does not join all the words", 24),
            "a lonely ` does not join\n  all the words"
        );
    }

    #[test]
    fn wide_letters_take_two_columns() {
        let text = "\u{5e97}".repeat(10) + " " + &"\u{5e97}".repeat(5);
        assert_eq!(wrap(&text, 30).lines().count(), 2);
        assert_eq!(wrap(&text, 31).lines().count(), 1);
    }

    #[test]
    fn no_line_is_wider_than_the_terminal_unless_a_word_is() {
        let text = "Pass the `kryv push` test with (several words) and  double  gaps, more or less";
        for width in NARROWEST..90 {
            let wrapped = wrap(text, width);
            assert!(
                wrapped.lines().all(|line| line.width() <= width),
                "{wrapped}"
            );
            let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(plain(&wrapped), plain(text));
        }
    }
}
