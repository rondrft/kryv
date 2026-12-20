use secrecy::{ExposeSecret, SecretString};

use crate::random::{KEY_LEN, Key, random_key, try_key};
use crate::{Error, Result};

// Crockford base32: no I, L, O or U, so a handwritten key survives transcription.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SYMBOLS: usize = (KEY_LEN * 8).div_ceil(5);
const GROUP: usize = 4;
const TEXT_LEN: usize = SYMBOLS + SYMBOLS / GROUP - 1;

/// A random 256-bit key that unlocks the vault when the master password is lost.
#[derive(Debug)]
pub struct RecoveryKey(Key);

impl RecoveryKey {
    /// Generates a new recovery key.
    pub fn generate() -> Result<Self> {
        random_key().map(Self)
    }

    /// Parses the text form, ignoring case, spaces and dashes.
    pub fn parse(text: &str) -> Result<Self> {
        try_key(|key| {
            let mut symbols = 0;
            let mut bytes = 0;
            let mut buffer = 0u16;
            let mut bits = 0;
            for c in text.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
                buffer = (buffer << 5) | symbol_value(c).ok_or(Error::MalformedRecoveryKey)?;
                bits += 5;
                symbols += 1;
                if bits >= 8 {
                    bits -= 8;
                    *key.get_mut(bytes).ok_or(Error::MalformedRecoveryKey)? =
                        (buffer >> bits) as u8;
                    bytes += 1;
                    buffer &= (1 << bits) - 1;
                }
            }
            // Leftover padding bits must be zero so that each key has a single text form.
            if symbols != SYMBOLS || buffer != 0 {
                return Err(Error::MalformedRecoveryKey);
            }
            Ok(())
        })
        .map(Self)
    }

    /// Returns the text form to show to the user once, in dash-separated groups.
    pub fn to_display(&self) -> SecretString {
        // Exact capacity: converting to a boxed str must not reallocate and leave a copy.
        let mut text = String::with_capacity(TEXT_LEN);
        let mut symbols = 0;
        let mut push = |index: u16| {
            if symbols > 0 && symbols % GROUP == 0 {
                text.push('-');
            }
            text.push(char::from(ALPHABET[usize::from(index & 31)]));
            symbols += 1;
        };
        let mut buffer = 0u16;
        let mut bits = 0;
        for byte in self.0.expose_secret() {
            buffer = (buffer << 8) | u16::from(*byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                push(buffer >> bits);
            }
            buffer &= (1 << bits) - 1;
        }
        push(buffer << (5 - bits));
        SecretString::from(text)
    }

    pub(crate) fn key(&self) -> &Key {
        &self.0
    }
}

fn symbol_value(c: char) -> Option<u16> {
    let c = match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    };
    ALPHABET
        .iter()
        .position(|symbol| char::from(*symbol) == c)
        .map(|value| value as u16)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn from_bytes(bytes: [u8; KEY_LEN]) -> RecoveryKey {
        RecoveryKey(
            try_key(|key| {
                *key = bytes;
                Ok(())
            })
            .unwrap(),
        )
    }

    #[test]
    fn text_form_is_stable() {
        let zeros = from_bytes([0; KEY_LEN]).to_display();
        assert_eq!(zeros.expose_secret(), ["0000"; 13].join("-"));
        let ones = from_bytes([0xff; KEY_LEN]).to_display();
        assert_eq!(
            ones.expose_secret(),
            format!("{}-ZZZG", ["ZZZZ"; 12].join("-"))
        );
        assert_eq!(ones.expose_secret().len(), TEXT_LEN);
    }

    #[test]
    fn look_alike_characters_are_accepted() {
        let text = format!("  oOiI lL11 {}", "0".repeat(SYMBOLS - 8));
        let same = format!("00111111{}", "0".repeat(SYMBOLS - 8));
        assert_eq!(
            RecoveryKey::parse(&text).unwrap().0.expose_secret(),
            RecoveryKey::parse(&same).unwrap().0.expose_secret()
        );
    }

    #[test]
    fn malformed_text_is_rejected() {
        for text in [
            String::new(),
            "0".repeat(SYMBOLS - 1),
            "0".repeat(SYMBOLS + 1),
            "0".repeat(SYMBOLS * 2),
            "U".repeat(SYMBOLS),
            "é".repeat(SYMBOLS),
            format!("{}1", "0".repeat(SYMBOLS - 1)),
        ] {
            assert!(RecoveryKey::parse(&text).is_err(), "accepted {text:?}");
        }
    }

    proptest! {
        #[test]
        fn text_round_trip(bytes: [u8; KEY_LEN]) {
            let text = from_bytes(bytes).to_display();
            let parsed = RecoveryKey::parse(&text.expose_secret().to_lowercase()).unwrap();
            prop_assert_eq!(parsed.0.expose_secret(), &bytes);
        }

        #[test]
        fn arbitrary_text_never_panics(text: String) {
            let _ = RecoveryKey::parse(&text);
        }
    }
}
