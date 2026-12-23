#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;

use kryv_inject::{Document, ParseErrorKind, descriptions, parse};
use proptest::prelude::*;
use secrecy::{ExposeSecret, SecretString};

fn pairs(document: &Document) -> Vec<(String, String)> {
    document
        .entries()
        .map(|entry| {
            let value = entry.value().expose_secret().to_owned();
            (entry.key().to_owned(), value)
        })
        .collect()
}

fn one(text: &str) -> String {
    let pairs = pairs(&parse(text).unwrap());
    assert_eq!(pairs.len(), 1, "{text:?}");
    pairs[0].1.clone()
}

fn text(document: &Document) -> String {
    document.render().expose_secret().to_owned()
}

#[test]
fn values_are_read() {
    for (line, value) in [
        ("K=v", "v"),
        ("K=", ""),
        ("K= \t", ""),
        ("  export   K = v  ", "v"),
        ("K=a b", "a b"),
        ("K=a#b", "a#b"),
        ("K=a #b", "a"),
        ("K= #b", ""),
        ("K=#b", "#b"),
        ("K=a=b==", "a=b=="),
        ("K=${OTHER}$X", "${OTHER}$X"),
        (r"K=C:\new\path", r"C:\new\path"),
        (r"K='C:\new # x'", r"C:\new # x"),
        (r#"K="a\nb\t\"c\"\\ \$x \q" # note"#, "a\nb\t\"c\"\\ $x \\q"),
        ("K='a\nb'", "a\nb"),
        ("K=\"a\r\nb\"", "a\r\nb"),
        ("K=`it's \"x\"`", "it's \"x\""),
        ("K=it's", "it's"),
        ("K=v\r\n", "v"),
        ("\u{feff}K=v", "v"),
        ("K=contraseña", "contraseña"),
    ] {
        assert_eq!(one(line), value, "{line:?}");
    }
    assert_eq!(parse("export=1").unwrap().get("export").unwrap().line(), 1);
    assert_eq!(parse("export = 1").unwrap().entries().count(), 1);
    assert_eq!(parse("a.b-c_1=1").unwrap().entries().count(), 1);
}

#[test]
fn errors_tell_the_line_and_never_the_content() {
    use ParseErrorKind::{ExpectedAssignment, Nul, TextAfterQuote, UnclosedQuote};
    for (text, line, kind) in [
        ("A=1\nsecret-text\n", 2, ExpectedAssignment),
        ("A='x\ny'\n\nexport secret\n", 4, ExpectedAssignment),
        ("=secret", 1, ExpectedAssignment),
        ("K KEY=secret", 1, ExpectedAssignment),
        ("É=secret", 1, ExpectedAssignment),
        ("A=1\nB=\"secret\nC=2\n", 2, UnclosedQuote),
        ("A=\"secret\\\"", 1, UnclosedQuote),
        ("A='x' secret", 1, TextAfterQuote),
        ("A=1\nB=\0secret", 2, Nul),
    ] {
        let error = parse(text).unwrap_err();
        assert_eq!((error.line, error.kind), (line, kind), "{text:?}");
        assert!(!format!("{error} {error:?}").contains("secret"));
    }
}

#[test]
fn debug_output_hides_values_and_comments() {
    let document = parse("# old=fake-one\nK=fake-two # fake-three").unwrap();
    let output = format!("{document:?}");
    assert!(output.contains('K'));
    assert!(!output.contains("fake"), "{output}");
}

#[test]
fn the_last_duplicate_wins() {
    let mut document = parse("A=1\n# c\nB=2\nA=3\nA=4\n").unwrap();
    let duplicates = document.duplicates();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].key, "A");
    assert_eq!(duplicates[0].lines, [1, 4, 5]);
    assert_eq!(document.get("A").unwrap().value().expose_secret(), "4");
    document.keep_last();
    assert_eq!(text(&document), "# c\nB=2\nA=4\n");
    assert!(document.duplicates().is_empty());
}

#[test]
fn editing_a_value_changes_nothing_else() {
    let source = "# top\r\n\r\nexport A = 'old' # note\r\nB=x #n\r\nC=\"1\"";
    let mut document = parse(source).unwrap();
    for (key, value) in [("A", "new"), ("B", "y z"), ("C", "a\"b\nc")] {
        document.set(key, &SecretString::from(value), None).unwrap();
    }
    let expected = "# top\r\n\r\nexport A = 'new' # note\r\nB=y z #n\r\nC=\"a\\\"b\\nc\"";
    assert_eq!(text(&document), expected);

    document
        .set("D", &SecretString::from("has $pace"), Some("What it is"))
        .unwrap();
    document.retain(|key| key != "B");
    let expected = "# top\r\n\r\nexport A = 'new' # note\r\nC=\"a\\\"b\\nc\"\r\n\
        # What it is\r\nD='has $pace'\r\n";
    assert_eq!(text(&document), expected);
}

#[test]
fn quotes_change_only_when_they_have_to() {
    let mut document = parse("A=\nB= # note\nC='x'\n").unwrap();
    for (key, value) in [("A", "#x"), ("B", "v"), ("C", "it's")] {
        document.set(key, &SecretString::from(value), None).unwrap();
    }
    assert_eq!(text(&document), "A=#x\nB= v # note\nC=\"it's\"\n");
    let nul = SecretString::from("a\0b");
    assert!(document.set("A", &nul, None).is_err());
    assert!(
        document
            .set("not valid", &SecretString::from("x"), None)
            .is_err()
    );
}

#[test]
fn the_layout_has_no_values() {
    let source = "# top\nA=fake\nexport B='fake' # note\nC=\"fake\nfake\"\nD=`fake`\n";
    let layout = parse(source).unwrap().layout();
    assert_eq!(*layout, "# top\nA=\nexport B='' # note\nC=\"\"\nD=``\n");
}

#[test]
fn descriptions_come_from_the_nearest_comments() {
    let example = "\
# Shop configuration

# -------- Database --------
# Host of the server.
# Use localhost in development.
DB_HOST=localhost
DB_PORT=5432 # Port it listens on
DB_NAME=
# Detached comment

API_KEY=
#######
TOKEN=x
";
    let expected = [
        (
            "DB_HOST",
            "Host of the server. Use localhost in development.",
        ),
        ("DB_PORT", "Port it listens on"),
    ];
    let expected: BTreeMap<_, _> = expected
        .iter()
        .map(|(key, text)| (key.to_string(), text.to_string()))
        .collect();
    assert_eq!(descriptions(&parse(example).unwrap()), expected);
}

fn dotenv_like() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        Just("KEY".to_owned()),
        Just("export ".to_owned()),
        Just("=".to_owned()),
        Just("\n".to_owned()),
        Just("\r\n".to_owned()),
        Just("# c".to_owned()),
        Just(" ".to_owned()),
        "['\"`\\\\$#\t\r]",
        "[a-z]{1,3}",
        any::<char>().prop_map(String::from),
    ];
    prop::collection::vec(piece, 0..24).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn whatever_parses_renders_back_unchanged(source in prop_oneof![any::<String>(), dotenv_like()]) {
        if let Ok(document) = parse(&source) {
            prop_assert_eq!(text(&document), source);
        }
    }

    #[test]
    fn a_layout_and_its_values_rebuild_the_file(source in dotenv_like()) {
        if let Ok(mut document) = parse(&source) {
            document.keep_last();
            let mut rebuilt = parse(&document.layout()).unwrap();
            for (key, value) in pairs(&document) {
                rebuilt.set(&key, &SecretString::from(value), None).unwrap();
            }
            prop_assert_eq!(pairs(&rebuilt), pairs(&document));
            let reread = parse(&text(&rebuilt)).unwrap();
            prop_assert_eq!(pairs(&reread), pairs(&document));
        }
    }

    #[test]
    fn any_value_can_be_written_and_read_back(
        values in prop::collection::btree_map("[A-Z_][A-Z0-9_.-]{0,6}", "[^\0]{0,24}", 1..5),
        comment: Option<String>,
        base in prop_oneof![Just(""), Just("# c"), Just("X='1'"), Just("\u{feff}"), Just("A=1\r\n")],
    ) {
        let mut document = parse(base).unwrap();
        for (key, value) in &values {
            let value = SecretString::from(value.as_str());
            document.set(key, &value, comment.as_deref()).unwrap();
        }
        let reread = parse(&text(&document)).unwrap();
        prop_assert!(reread.duplicates().is_empty());
        for (key, value) in &values {
            let read = reread.get(key).unwrap().value().expose_secret();
            prop_assert_eq!(read, value.as_str());
        }
    }
}

#[test]
fn a_file_of_many_keys_is_read_quickly() {
    use std::fmt::Write as _;
    use std::time::{Duration, Instant};

    // About the largest file that is read.
    let mut source = String::new();
    for number in 0..120_000 {
        writeln!(source, "K{number:x}=").unwrap();
    }
    source.push_str("K0=again\n");
    let start = Instant::now();
    let mut document = parse(&source).unwrap();
    let duplicates = document.duplicates();
    document.keep_last();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].lines, [1, 120_001]);
    // Far above what it takes, and far below what a search per key would.
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_carriage_return_does_not_start_another_variable() {
    let mut document = parse("KEY=old\nLAST=x\n").unwrap();
    let value = SecretString::from("a\rEVIL=1");
    document.set("KEY", &value, None).unwrap();
    let text = document.render();
    assert_eq!(text.expose_secret(), "KEY=\"a\\rEVIL=1\"\nLAST=x\n");
}
