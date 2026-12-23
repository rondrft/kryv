#![no_main]

//! What happens to a value outside env files: it is written in other formats, and looked for in the
//! files of a repository.

use kryv_inject::{Format, Scanner, format};
use libfuzzer_sys::fuzz_target;
use secrecy::{ExposeSecret, SecretString};

/// Reads one text in single quotes, where `escape` stands for a quote.
fn unquote(text: &str, escape: &str) -> String {
    let inner = text.strip_prefix('\'').expect("starts with a quote");
    let inner = inner.strip_suffix('\'').expect("ends with a quote");
    assert!(!inner.replace(escape, "").contains('\''), "ends early");
    inner.replace(escape, "'")
}

fuzz_target!(|input: (&str, &[u8])| {
    let (value, content) = input;
    let variables = [("KEY".to_owned(), SecretString::from(value))];
    let write = |to| format(&variables, to).map(|text| text.expose_secret().to_owned());
    if value.contains('\0') {
        assert!(write(Format::Json).is_err() && write(Format::Shell).is_err());
    } else {
        let shell = write(Format::Shell).expect("a shell can hold it");
        let text = shell.strip_prefix("export KEY=").expect("the name");
        let text = text.strip_suffix('\n').expect("the line break");
        assert!(!text.contains('\r'), "a shell may drop it");
        let text = text.replace("'\"$(printf '\\r')\"'", "\r");
        assert_eq!(unquote(&text, "'\\''"), value);
        let json = write(Format::Json).expect("JSON can hold it");
        let body = json.strip_prefix("{\n  \"KEY\": \"").expect("the name");
        let body = body.strip_suffix("\"\n}\n").expect("the end");
        assert!(!body.contains(['\n', '\r', '\t']), "{input:?}");
        match write(Format::Docker) {
            Ok(text) => assert_eq!(text, format!("KEY={value}\n")),
            Err(_) => assert!(value.contains(['\n', '\r'])),
        }
    }

    let mut scanner = Scanner::new().expect("random bytes");
    if scanner.add(&SecretString::from(value)).is_some() {
        let mut file = content.to_vec();
        file.extend_from_slice(value.as_bytes());
        file.extend_from_slice(content);
        assert_eq!(scanner.find(&file).len(), 1, "{input:?}");
        let needle = value.trim().as_bytes();
        if !value.trim().contains('\n') {
            let is_there = content.windows(needle.len()).any(|part| part == needle);
            assert_eq!(
                scanner.find(content).len(),
                usize::from(is_there),
                "{input:?}"
            );
        }
    }
});
