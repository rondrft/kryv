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

/// A carriage return inside single quotes. The shell of Git for Windows drops the ones that are written
/// as they are, even there.
const SHELL_RETURN: &str = r#"'"$(printf '\r')"'"#;

/// Writes the variables in a format. Fails if it cannot hold one of them exactly.
pub fn format(variables: &[(String, SecretString)], format: Format) -> Result<SecretString> {
    // No byte of a value takes more characters than a carriage return in a shell, so the buffer never
    // grows and leaves no copies.
    let size = |(key, value): &(String, SecretString)| {
        key.len() * 6 + value.expose_secret().len() * SHELL_RETURN.len() + 32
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
                if key.is_empty()
                    || key.contains(|c: char| c.is_whitespace() || c == '=')
                    || key.starts_with('#')
                {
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
                for c in value.chars() {
                    match c {
                        '\'' => text.push_str("'\\''"),
                        '\r' => text.push_str(SHELL_RETURN),
                        c => text.push(c),
                    }
                }
                text.push_str("'\n");
            }
            Format::PowerShell => {
                if !is_identifier(key) {
                    return Err(Error::InvalidKey(key.clone()));
                }
                text.extend(["$env:", key, " = '"]);
                for c in value.chars() {
                    if c == '\'' {
                        text.push_str("''");
                    } else if c.is_ascii() {
                        text.push(c);
                    } else {
                        // Windows PowerShell reads a script with the code page of the system, where
                        // the bytes of a letter such as `Ñ` can be a quote that ends the text.
                        for unit in c.encode_utf16(&mut [0; 2]) {
                            text.push_str("' + [char]0x");
                            for shift in [12, 8, 4, 0] {
                                push_hex(&mut text, *unit >> shift);
                            }
                            text.push_str(" + '");
                        }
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

/// Writes the last four bits of a number.
fn push_hex(text: &mut String, number: u16) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    text.push(char::from(DIGITS[usize::from(number & 15)]));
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
                let code = c as u16;
                text.push_str("\\u00");
                push_hex(text, code >> 4);
                push_hex(text, code);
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
            write(&[("A", "Ñ’\u{1f511}'")], Format::PowerShell).unwrap(),
            "$env:A = '' + [char]0x00d1 + '' + [char]0x2019 + '' + [char]0xd83d + '' + [char]0xdd11 \
             + ''''\n"
        );
    }

    #[test]
    fn what_a_format_cannot_hold_is_refused() {
        for value in ["a\nb", "a\rb"] {
            let result = write(&[("A", value)], Format::Docker);
            assert!(matches!(result, Err(Error::SeveralLines(_))));
        }
        for key in ["A=B", "", "#A", "A B"] {
            let result = write(&[(key, "x")], Format::Docker);
            assert!(matches!(result, Err(Error::InvalidKey(_))), "{key}");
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

    #[test]
    fn carriage_returns_are_not_written_as_they_are_for_a_shell() {
        let text = write(&[("A", "a\r\nb'\r")], Format::Shell).unwrap();
        let expected = concat!(
            r#"export A='a'"$(printf '\r')"'"#,
            "\n",
            r#"b'\'''"$(printf '\r')"''"#,
            "\n"
        );
        assert_eq!(text, expected);
    }

    /// With the shell that comes with Windows, which reads scripts with an old code page.
    #[cfg(windows)]
    #[test]
    fn windows_powershell_reads_the_same_values() {
        let value = "Ñ; exit 3 # ‘a’ 'b' $HOME `n \"\nñ€\u{1f511}";
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("values.ps1");
        let mut text = write(&[("KRYV_TEST", value)], Format::PowerShell).unwrap();
        text.push_str("[BitConverter]::ToString([Text.Encoding]::UTF8.GetBytes($env:KRYV_TEST))\n");
        std::fs::write(&script, text).unwrap();
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .output()
            .unwrap();
        let expected: Vec<String> = value.bytes().map(|byte| format!("{byte:02X}")).collect();
        let printed = String::from_utf8(output.stdout).unwrap();
        assert_eq!(printed.trim(), expected.join("-"));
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
