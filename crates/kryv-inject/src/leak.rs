//! Finds the values of variables in the contents of files, without keeping the values: only keyed
//! hashes of them, which are worth nothing outside this search.

use std::collections::{BTreeSet, HashMap};

use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::Result;

/// Shortest value that is searched for. Anything shorter appears everywhere by chance.
const WINDOW: usize = 8;
/// Modulus of the rolling hash, a Mersenne prime.
const PRIME: u64 = (1 << 61) - 1;
/// Bits of the table that discards nearly every position of a file.
const FILTER_BITS: u32 = 20;

/// Values to look for, numbered in the order in which they were added.
pub struct Scanner {
    /// Random, so that nobody can prepare a file that makes the search slow.
    base: u64,
    /// The base raised to the last position of the window.
    top: u64,
    key: Zeroizing<[u8; 32]>,
    filter: Vec<u64>,
    needles: HashMap<u64, Vec<Needle>>,
    count: usize,
}

struct Needle {
    number: usize,
    length: usize,
    /// Rolling hash of the whole value, and the base raised to its length.
    whole: u64,
    power: u64,
    digest: [u8; 32],
}

impl Scanner {
    /// A scanner that looks for nothing yet.
    pub fn new() -> Result<Self> {
        let base = u64::from_le_bytes(kryv_crypto::random_bytes()?) % (PRIME - 256) + 256;
        let top = (1..WINDOW).fold(1, |power, _| multiply(power, base));
        Ok(Self {
            base,
            top,
            key: Zeroizing::new(kryv_crypto::random_bytes()?),
            filter: vec![0; 1 << (FILTER_BITS - 6)],
            needles: HashMap::new(),
            count: 0,
        })
    }

    /// Adds a value and returns its number. Returns nothing if it is too short or too common for
    /// a match to mean anything.
    pub fn add(&mut self, value: &SecretString) -> Option<usize> {
        let value = value.expose_secret().trim();
        if !is_distinctive(value) {
            return None;
        }
        let number = self.count;
        self.count += 1;
        self.insert(number, value.as_bytes());
        if value.contains('\n') {
            // How a value of several lines is usually written in code and in other env files.
            let escaped = Zeroizing::new(value.replace('\r', "").replace('\n', "\\n"));
            // Without its carriage returns it may be too short.
            if escaped.len() >= WINDOW {
                self.insert(number, escaped.as_bytes());
            }
        }
        Some(number)
    }

    /// Returns the numbers of the values that appear in the contents of a file.
    pub fn find(&self, content: &[u8]) -> BTreeSet<usize> {
        let mut found = BTreeSet::new();
        if self.count == 0 || content.len() < WINDOW {
            return found;
        }
        let mut hash = self.hash(&content[..WINDOW]);
        // Everybody knows how a private key starts, and a file could repeat that everywhere. With the
        // hash of each start of the file, ruling out a place costs the same however long the value is.
        let mut starts = Vec::new();
        for start in 0.. {
            if self.may_have(hash) {
                let needles = self.needles.get(&hash).into_iter().flatten();
                for needle in needles {
                    if starts.is_empty() {
                        starts = self.starts(content);
                    }
                    if let Some(text) = content.get(start..start + needle.length)
                        && !found.contains(&needle.number)
                        && starts[start + needle.length]
                            == add(multiply(starts[start], needle.power), needle.whole)
                        && self.digest(text) == needle.digest
                    {
                        found.insert(needle.number);
                    }
                }
            }
            let Some(next) = content.get(start + WINDOW) else {
                return found;
            };
            let gone = multiply(u64::from(content[start]) + 1, self.top);
            hash = add(hash, PRIME - gone);
            hash = add(multiply(hash, self.base), u64::from(*next) + 1);
        }
        found
    }

    fn insert(&mut self, number: usize, value: &[u8]) {
        let hash = self.hash(&value[..WINDOW]);
        self.filter[slot(hash)] |= 1 << (hash % 64);
        let needle = Needle {
            number,
            length: value.len(),
            whole: self.hash(value),
            power: value.iter().fold(1, |power, _| multiply(power, self.base)),
            digest: self.digest(value),
        };
        self.needles.entry(hash).or_default().push(needle);
    }

    fn may_have(&self, hash: u64) -> bool {
        self.filter[slot(hash)] & (1 << (hash % 64)) != 0
    }

    fn hash(&self, text: &[u8]) -> u64 {
        text.iter().fold(0, |hash, byte| self.push(hash, *byte))
    }

    fn push(&self, hash: u64, byte: u8) -> u64 {
        add(multiply(hash, self.base), u64::from(byte) + 1)
    }

    /// The hash of the first bytes of a text, for every length.
    fn starts(&self, text: &[u8]) -> Vec<u64> {
        let mut starts = Vec::with_capacity(text.len() + 1);
        let mut hash = 0;
        starts.push(hash);
        for byte in text {
            hash = self.push(hash, *byte);
            starts.push(hash);
        }
        starts
    }

    fn digest(&self, text: &[u8]) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(*self.key);
        hash.update(text);
        hash.finalize().into()
    }
}

fn slot(hash: u64) -> usize {
    (hash >> 6) as usize & ((1 << (FILTER_BITS - 6)) - 1)
}

fn multiply(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    let low = (product & u128::from(PRIME)) as u64;
    add(low, (product >> 61) as u64)
}

fn add(a: u64, b: u64) -> u64 {
    let sum = a + b;
    if sum >= PRIME { sum - PRIME } else { sum }
}

/// Whether finding a value in a file means that it came from here. Words, numbers and addresses
/// without a password are in the code of any project.
fn is_distinctive(value: &str) -> bool {
    // Such as `us-east-1`.
    let is_words = value.split(['-', '_', '.', '/', ' ']).all(|part| {
        part.chars().all(|c| c.is_ascii_lowercase())
            || part.len() <= 2 && part.chars().all(|c| c.is_ascii_digit())
    });
    let is_number = |c: char| c.is_ascii_digit() || matches!(c, '-' | '.' | ':' | ',' | ' ');
    let distinct: BTreeSet<char> = value.chars().collect();
    let is_plain_address = value
        .split_once("://")
        .is_some_and(|(_, rest)| !rest.contains(['@', '?', '=']));
    value.len() >= WINDOW
        && distinct.len() >= 5
        && !(value.len() < 20 && is_words)
        && !(value.len() < 16 && value.chars().all(is_number))
        && !is_plain_address
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn common_values_are_left_out() {
        for value in [
            "",
            "true",
            "short1!",
            "production",
            "us-east-1",
            "my-service/images",
            "127.0.0.1:8080",
            "aaaaaaaaaaaaaaaa",
            "http://localhost:3000/api",
        ] {
            assert!(!is_distinctive(value), "{value}");
        }
        for value in [
            "fakeK3y9",
            "fake plum tractor umbrella",
            "postgres://user:fake@localhost/shop",
            "https://hooks.example/?token=fake",
            "1234567890123456",
        ] {
            assert!(is_distinctive(value), "{value}");
        }
    }

    #[test]
    fn values_of_several_lines_are_found_escaped_too() {
        let mut scanner = Scanner::new().unwrap();
        let value = SecretString::from("-----FAKE KEY-----\nabc123\n-----END-----\n");
        assert_eq!(scanner.add(&value), Some(0));
        let escaped = br#"KEY="-----FAKE KEY-----\nabc123\n-----END-----\n""#;
        assert_eq!(scanner.find(escaped).len(), 1);
        assert_eq!(scanner.find(value.expose_secret().as_bytes()).len(), 1);
        assert!(scanner.find(b"-----FAKE KEY-----\nabc124").is_empty());
    }

    #[test]
    fn a_value_that_gets_short_when_escaped_is_searched_as_it_is() {
        let mut scanner = Scanner::new().unwrap();
        let value = "a\r\r\r\r\nb#1";
        assert_eq!(scanner.add(&SecretString::from(value)), Some(0));
        assert_eq!(scanner.find(value.as_bytes()).len(), 1);
        assert!(scanner.find(b"a\\nb#1 and more").is_empty());
    }

    #[test]
    fn a_file_that_repeats_the_start_of_a_value_is_not_slow() {
        let mut scanner = Scanner::new().unwrap();
        let value = format!("-----BEGIN FAKE KEY-----\n{}", "Qx7z".repeat(40_000));
        scanner.add(&SecretString::from(value.as_str())).unwrap();
        let mut content = b"-----BEG".repeat(1 << 17);
        let start = std::time::Instant::now();
        assert!(scanner.find(&content).is_empty());
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        content.extend_from_slice(value.as_bytes());
        assert_eq!(scanner.find(&content).len(), 1);
    }

    proptest! {
        #[test]
        fn it_finds_exactly_what_is_there(
            values in prop::collection::vec("[aA1]{0,3}[a-cA-C0-3!]{5,12}", 1..6),
            content in prop::collection::vec(
                prop_oneof!["[aA1]{0,3}[a-cA-C0-3!]{0,12}", any::<String>()], 0..8),
            used in prop::collection::vec(any::<prop::sample::Index>(), 0..3),
        ) {
            let mut content = content.join("");
            for at in &used {
                content.push_str(at.get(&values));
            }
            let mut scanner = Scanner::new().unwrap();
            let mut expected = BTreeSet::new();
            for value in &values {
                if let Some(number) = scanner.add(&SecretString::from(value.as_str()))
                    && content.contains(value.as_str())
                {
                    expected.insert(number);
                }
            }
            prop_assert_eq!(scanner.find(content.as_bytes()), expected);
        }
    }
}
