//! Writes variables for programs that do not read `.env` files as Kryv does.

use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::{Error, Result};

/// How to write the variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// For `docker run --env-file`, which takes each line as it is and knows no quotes.
    Docker,
    /// One object with a text for each variable.
    Json,
    /// `export` lines for a POSIX shell.
    Shell,
    /// Assignments to `$env:` for PowerShell.
    PowerShell,
}

/// Writes the variables in a format. Fails if it cannot hold one of them exactly.
pub fn format(variables: &[(String, SecretString)], format: Format) -> Result<SecretString> {
    // Every character of a value takes at most six, so the buffer never grows and leaves no copies.
    let size = |(key, value): &(String, SecretString)| {
        key.len() * 6 + value.expose_secret().len() * 6 + 32
    };
    let size = variables.iter().map(size).sum::<usize>() + 8;
    let mut text = Zeroizing::new(String::with_capacity(size));
    if format == Format::Json {
        text.push('{');
    }
    for (at, (key, value)) in variables.iter().enumerate() {
        let value = value.expose_secret();
        if value.contains('\0') {
            return Err(Error::InvalidValue(key.clone()));
        }
        match format {
            Format::Docker => {
                if key.contains(char::is_whitespace) || key.starts_with('#') {
                    return Err(Error::InvalidKey(key.clone()));
                }
                if value.contains(['\n', '\r']) {
                    return Err(Error::SeveralLines(key.clone()));
                }
                text.extend([key, "=", value, "\n"]);
            }
            Format::Json => {
                text.push_str(if at == 0 { "\n  " } else { ",\n  " });
                write_json(&mut text, key);
                text.push_str(": ");
                write_json(&mut text, value);
            }
            Format::Shell => {
                if !is_identifier(key) {
                    return Err(Error::InvalidKey(key.clone()));
                }
                text.extend(["export ", key, "='"]);
                push_replacing(&mut text, value, |c| c == '\'', "'\\''");
                text.push_str("'\n");
            }
            Format::PowerShell => {
                if !is_identifier(key) {
                    return Err(Error::InvalidKey(key.clone()));
                }
                text.extend(["$env:", key, " = '"]);
                for c in value.chars() {
                    text.push(c);
                    // PowerShell takes all of these as the quote that ends the text.
                    if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
                        text.push(c);
                    }
                }
                text.push_str("'\n");
            }
        }
    }
    if format == Format::Json {
        text.push_str(if variables.is_empty() { "}\n" } else { "\n}\n" });
    }
    Ok(SecretString::from(text.as_str()))
}

fn is_identifier(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn push_replacing(text: &mut String, value: &str, is: impl Fn(char) -> bool, with: &str) {
    for c in value.chars() {
        if is(c) {
            text.push_str(with);
        } else {
            text.push(c);
        }
    }
}

fn write_json(text: &mut String, value: &str) {
    text.push('"');
    for c in value.chars() {
        match c {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            // The only others that JSON does not allow.
            c if u32::from(c) < 0x20 => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let code = c as usize;
                text.push_str("\\u00");
                text.push(char::from(HEX[code >> 4]));
                text.push(char::from(HEX[code & 15]));
            }
            c => text.push(c),
        }
    }
    text.push('"');
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn write(pairs: &[(&str, &str)], to: Format) -> Result<String> {
        let pairs: Vec<_> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), SecretString::from(*value)))
            .collect();
        format(&pairs, to).map(|text| text.expose_secret().to_owned())
    }

    #[test]
    fn values_are_written_exactly() {
        let pairs = [("A", "it's $HOME `x` \"q\" \\"), ("B", " # fake ")];
        assert_eq!(
            write(&pairs, Format::Docker).unwrap(),
            "A=it's $HOME `x` \"q\" \\\nB= # fake \n"
        );
        assert_eq!(
            write(&pairs, Format::Shell).unwrap(),
            "export A='it'\\''s $HOME `x` \"q\" \\'\nexport B=' # fake '\n"
        );
        assert_eq!(
            write(&pairs, Format::PowerShell).unwrap(),
            "$env:A = 'it''s $HOME `x` \"q\" \\'\n$env:B = ' # fake '\n"
        );
        assert_eq!(
            write(&[("A", "\u{1}\n\"")], Format::Json).unwrap(),
            "{\n  \"A\": \"\\u0001\\n\\\"\"\n}\n"
        );
        assert_eq!(write(&[], Format::Json).unwrap(), "{}\n");
        assert_eq!(
            write(&[("A", "a’b")], Format::PowerShell).unwrap(),
            "$env:A = 'a’’b'\n"
        );
    }

    #[test]
    fn what_a_format_cannot_hold_is_refused() {
        for value in ["a\nb", "a\rb"] {
            let result = write(&[("A", value)], Format::Docker);
            assert!(matches!(result, Err(Error::SeveralLines(_))));
        }
        for to in [Format::Shell, Format::PowerShell] {
            for key in ["A;rm", "A.B", "1A", "", "A B"] {
                let result = write(&[(key, "x")], to);
                assert!(matches!(result, Err(Error::InvalidKey(_))), "{key}");
            }
        }
        for to in [
            Format::Docker,
            Format::Json,
            Format::Shell,
            Format::PowerShell,
        ] {
            let result = write(&[("A", "a\0b")], to);
            assert!(matches!(result, Err(Error::InvalidValue(_))));
        }
    }

    proptest! {
        #[test]
        fn quotes_never_end_early(value in "[a-c'\\\\\n\"$` ‘’]{0,20}") {
            let shell = write(&[("A", &value)], Format::Shell).unwrap();
            let body = shell.strip_prefix("export A='").unwrap().strip_suffix("'\n").unwrap();
            prop_assert_eq!(body.replace("'\\''", "\u{0}").contains('\''), false);
            prop_assert_eq!(body.replace("'\\''", "'"), value.clone());
        }
    }
}
