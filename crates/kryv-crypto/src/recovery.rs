use secrecy::{ExposeSecret, SecretString};

use crate::random::{Key, random_key, try_key};
use crate::{Error, Result, base32};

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
            if !base32::decode(text, key) {
                return Err(Error::MalformedRecoveryKey);
            }
            Ok(())
        })
        .map(Self)
    }

    /// Returns the text form to show to the user once, in dash-separated groups.
    pub fn to_display(&self) -> SecretString {
        base32::encode(self.0.expose_secret())
    }

    pub(crate) fn key(&self) -> &Key {
        &self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    use crate::random::KEY_LEN;

    const SYMBOLS: usize = 52;
    const TEXT_LEN: usize = 64;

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
