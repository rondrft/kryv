//! What a `.env.example` says that the values have to be. The rules are words at the start of a
//! comment, so that the team shares them and every other tool ignores them:
//!
//! ```text
//! # Where payments go. The next line is not part of the description.
//! # @required @type=url
//! PAYMENTS_URL=
//! ```

use std::collections::BTreeMap;
use std::fmt;

use regex::{Regex, RegexBuilder};

use crate::Document;
use crate::dotenv::comments;

/// Memory that the compiled form of a pattern may take; building it takes a few times more. The
/// example comes with the repository, which nobody has reviewed, and can have thousands, so each one
/// is built only to check a value and forgotten afterwards.
///
/// The same pattern takes about twice as much when another crate of the build turns on more features
/// of `regex`, as in the programs that are released. This leaves room for `\w{64}` there too, because
/// each `\w` stands for all the letters of Unicode.
const PATTERN_SIZE: usize = 4 * 1024 * 1024;

/// Longest text of a pattern, in bytes. `PATTERN_SIZE` only counts after the whole text has been read,
/// and that takes up to 13 KiB for each byte of it.
const PATTERN_LENGTH: usize = 1000;

/// What a value has to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A whole number.
    Integer,
    /// A number, with decimals or not.
    Number,
    /// `true` or `false`, `1` or `0`, `yes` or `no`, `on` or `off`.
    Boolean,
    /// An address with a scheme and a host.
    Url,
    /// An email address.
    Email,
    /// A network port.
    Port,
    /// One of these.
    OneOf(Vec<String>),
}

/// What is wrong with a value. Never says what the value is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// It is required, and missing or empty.
    Required,
    /// It is not of the kind that the example asks for.
    NotA(Kind),
    /// It does not match the pattern of the example.
    Pattern,
    /// The example has a rule for it that Kryv cannot read.
    BadRule(String),
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Required => f.write_str("is required and has no value"),
            Self::NotA(Kind::Integer) => f.write_str("is not a whole number"),
            Self::NotA(Kind::Number) => f.write_str("is not a number"),
            Self::NotA(Kind::Boolean) => f.write_str("is not true or false"),
            Self::NotA(Kind::Url) => f.write_str("is not a URL"),
            Self::NotA(Kind::Email) => f.write_str("is not an email address"),
            Self::NotA(Kind::Port) => f.write_str("is not a port number"),
            Self::NotA(Kind::OneOf(choices)) => {
                write!(f, "is not one of {}", choices.join(", "))
            }
            Self::Pattern => f.write_str("does not match the pattern of the example"),
            Self::BadRule(name) => write!(f, "has a {name} in the example that is not valid"),
        }
    }
}

/// The rules for one variable.
#[derive(Debug, Clone, Default)]
pub struct Rule {
    /// Whether it has to be there with a value. Nothing if the example does not say.
    pub is_required: Option<bool>,
    kind: Option<Kind>,
    pattern: Option<String>,
    bad: Option<String>,
}

impl Rule {
    /// Returns the first thing that is wrong with a value.
    pub fn check(&self, value: &str) -> Option<Issue> {
        if let Some(bad) = &self.bad {
            return Some(Issue::BadRule(bad.clone()));
        }
        let pattern = match self.pattern.as_deref().map(build) {
            None => None,
            Some(Some(pattern)) => Some(pattern),
            Some(None) => return Some(Issue::BadRule("@pattern".to_owned())),
        };
        if value.is_empty() {
            return (self.is_required == Some(true)).then_some(Issue::Required);
        }
        if let Some(kind) = &self.kind
            && !kind.accepts(value)
        {
            return Some(Issue::NotA(kind.clone()));
        }
        (!pattern?.is_match(value)).then_some(Issue::Pattern)
    }

    fn read(&mut self, word: &str) {
        let (name, argument) = word.split_once('=').unwrap_or((word, ""));
        match (name, argument) {
            ("@required", "") => self.is_required = Some(true),
            ("@optional", "") => self.is_required = Some(false),
            ("@type", kind) => match Kind::parse(kind) {
                Some(kind) => self.kind = Some(kind),
                None => self.bad = Some(name.to_owned()),
            },
            ("@pattern", pattern) if !pattern.is_empty() => {
                self.pattern = Some(pattern.to_owned());
            }
            _ => self.bad = Some(name.to_owned()),
        }
    }
}

/// Nothing if the pattern is not valid or goes over a limit.
fn build(pattern: &str) -> Option<Regex> {
    if pattern.len() > PATTERN_LENGTH {
        return None;
    }
    RegexBuilder::new(pattern)
        .size_limit(PATTERN_SIZE)
        .build()
        .ok()
}

impl Kind {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "integer" => Self::Integer,
            "number" => Self::Number,
            "boolean" => Self::Boolean,
            "url" => Self::Url,
            "email" => Self::Email,
            "port" => Self::Port,
            _ => {
                let choices = text.strip_prefix("enum(")?.strip_suffix(')')?;
                let choices = choices.split(',').map(|choice| choice.trim().to_owned());
                let choices: Vec<String> = choices.filter(|choice| !choice.is_empty()).collect();
                return (!choices.is_empty()).then_some(Self::OneOf(choices));
            }
        })
    }

    fn accepts(&self, value: &str) -> bool {
        match self {
            Self::Integer => {
                let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
                !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
            }
            Self::Number => value.parse::<f64>().is_ok_and(f64::is_finite),
            Self::Boolean => {
                let value = value.to_ascii_lowercase();
                ["true", "false", "1", "0", "yes", "no", "on", "off"].contains(&value.as_str())
            }
            Self::Url => value.split_once("://").is_some_and(|(scheme, rest)| {
                scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                    && scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                    && !rest.is_empty()
                    && !rest.contains(char::is_whitespace)
            }),
            Self::Email => value.split_once('@').is_some_and(|(user, host)| {
                !user.is_empty()
                    && !host.is_empty()
                    && !host.contains('@')
                    && !value.contains(char::is_whitespace)
            }),
            Self::Port => value.parse::<u16>().is_ok_and(|port| port > 0),
            Self::OneOf(choices) => choices.iter().any(|choice| choice == value),
        }
    }
}

/// Reads the rules of every variable of a `.env.example` that has some.
pub fn rules(example: &Document) -> BTreeMap<String, Rule> {
    let mut found = BTreeMap::new();
    for (key, lines) in comments(example) {
        let mut rule = None;
        for words in lines.into_iter().filter_map(|line| split(line).0) {
            let rule = rule.get_or_insert_with(Rule::default);
            words.iter().for_each(|word| rule.read(word));
        }
        if let Some(rule) = rule {
            found.insert(key.to_owned(), rule);
        }
    }
    found
}

/// Separates the rules at the start of a comment from the description that follows. A pattern takes
/// the rest of the line, because it can have spaces.
pub(crate) fn split(comment: &str) -> (Option<Vec<&str>>, &str) {
    const NAMES: [&str; 4] = ["@required", "@optional", "@type", "@pattern"];
    let mut words = Vec::new();
    let mut rest = comment.trim();
    loop {
        let end = if rest.starts_with("@type=enum(") {
            rest.find(')').map_or(rest.len(), |at| at + 1)
        } else if rest.starts_with("@pattern=") {
            rest.len()
        } else {
            rest.find(char::is_whitespace).unwrap_or(rest.len())
        };
        let (word, after) = rest.split_at(end);
        // Any other word with that sign is part of the text, such as `@example.com addresses`.
        if !NAMES.contains(&word.split('=').next().unwrap_or_default()) {
            break;
        }
        words.push(word);
        rest = after.trim_start();
    }
    ((!words.is_empty()).then_some(words), rest)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{descriptions, parse};

    fn check(rule: &str, value: &str) -> Option<Issue> {
        let example = parse(&format!("# {rule}\nKEY=\n")).unwrap();
        rules(&example)["KEY"].check(value)
    }

    #[test]
    fn values_are_checked() {
        for (rule, good, bad) in [
            (
                "@type=integer",
                &["0", "-12", "+3"][..],
                &["1.5", "-", "x"][..],
            ),
            ("@type=number", &["1.5", "-2e3"], &["inf", "NaN", "1,5"]),
            ("@type=boolean", &["true", "OFF", "1"], &["2", "si"]),
            (
                "@type=url",
                &["https://a.example/x?y", "postgres://u:p@h/db"],
                &["a.example", "://x", "https://", "https://a b"],
            ),
            (
                "@type=email",
                &["a@b.example"],
                &["a", "@b", "a@", "a@b@c", "a @b"],
            ),
            ("@type=port", &["1", "65535"], &["0", "65536", "http"]),
            (
                "@type=enum(dev, prod)",
                &["dev", "prod"],
                &["test", "dev, prod"],
            ),
            ("@pattern=^sk_[a-z ]+$", &["sk_a b"], &["pk_a", "sk_"]),
        ] {
            for value in good {
                assert_eq!(check(rule, value), None, "{rule} {value}");
            }
            for value in bad {
                let issue = check(rule, value);
                assert!(
                    matches!(issue, Some(Issue::NotA(_) | Issue::Pattern)),
                    "{rule} {value}"
                );
            }
            // Nobody said that it was required.
            assert_eq!(check(rule, ""), None);
        }
        assert_eq!(check("@required", ""), Some(Issue::Required));
        assert_eq!(check("@required", "x"), None);
        assert_eq!(check("@optional @type=port", ""), None);
    }

    #[test]
    fn rules_that_cannot_be_read_are_reported() {
        for rule in [
            "@type=color",
            "@type",
            "@type=enum()",
            "@pattern=(",
            "@pattern=",
            "@required=maybe",
            "@pattern=(((a{1000}){1000}){1000})",
        ] {
            assert!(
                matches!(check(rule, "x"), Some(Issue::BadRule(_))),
                "{rule}"
            );
        }
    }

    #[test]
    fn ordinary_patterns_fit_in_the_limit() {
        for (pattern, value) in [
            (r"^\w{6}$", "abc123"),
            (r"^\w{8,64}$", "abcdefgh"),
            (r"^\w{64}$", &"é".repeat(64)),
            (r"^[\w-]{36}$", &"a-".repeat(18)),
        ] {
            let rule = format!("@pattern={pattern}");
            assert_eq!(check(&rule, value), None, "{rule}");
            assert_eq!(check(&rule, "no"), Some(Issue::Pattern), "{rule}");
        }
    }

    #[test]
    fn patterns_over_a_limit_are_refused() {
        let bad = Some(Issue::BadRule("@pattern".to_owned()));
        for pattern in [r"\w{256}", r"(\w{50}){50}"] {
            assert_eq!(check(&format!("@pattern={pattern}"), "x"), bad, "{pattern}");
        }
        let longest = "a".repeat(PATTERN_LENGTH);
        assert_eq!(check(&format!("@pattern={longest}"), &longest), None);
        assert_eq!(check(&format!("@pattern={longest}a"), "x"), bad);
    }

    #[test]
    fn rules_are_not_part_of_the_description() {
        let example = parse(
            "# Where payments go\n# @required @type=url\nA=\n\
             # @type=enum(a, b) Which one\nB=\n\
             C= # @required\n\
             # @example.com addresses\nD=\n\
             # @pattern=^a b$\n\nE=\n",
        )
        .unwrap();
        let found = descriptions(&example);
        assert_eq!(found["A"], "Where payments go");
        assert_eq!(found["B"], "Which one");
        assert_eq!(found.get("C"), None);
        assert_eq!(found["D"], "@example.com addresses");
        let rules = rules(&example);
        let keys: Vec<&str> = rules.keys().map(String::as_str).collect();
        assert_eq!(keys, ["A", "B", "C"]);
        assert_eq!(rules["C"].is_required, Some(true));
    }

    #[test]
    fn thousands_of_patterns_cost_nothing_until_they_are_used() {
        let lines = (0..10_000).map(|at| format!("# @pattern=\\w{{5}}\nKEY_{at}=\n"));
        let example = parse(&lines.collect::<String>()).unwrap();
        let start = std::time::Instant::now();
        let rules = rules(&example);
        assert_eq!(rules["KEY_7"].check("no"), Some(Issue::Pattern));
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }

    proptest! {
        #[test]
        fn no_comment_makes_them_fail(
            comment in "(@(required|optional|type|pattern)?[=(]?[ -~é]{0,12} ?){0,4}",
            value in any::<String>(),
        ) {
            if let Ok(example) = parse(&format!("# {comment}\nKEY=\n")) {
                let _ = descriptions(&example);
                if let Some(rule) = rules(&example).get("KEY") {
                    let _ = rule.check(&value);
                    let marked = rule.check(&format!("\u{1}{value}"));
                    let text = marked.map(|issue| issue.to_string()).unwrap_or_default();
                    prop_assert!(!text.contains('\u{1}'), "the message has the value");
                }
            }
        }
    }
}
