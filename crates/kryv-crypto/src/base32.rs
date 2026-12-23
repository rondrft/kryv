//! Text form of the keys that people write down.

use secrecy::SecretString;

// Crockford base32: no I, L, O or U, so a handwritten key survives transcription.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const GROUP: usize = 4;

const fn symbols(bytes: usize) -> usize {
    (bytes * 8).div_ceil(5)
}

/// Reads exactly as many bytes as `out` has, ignoring case, spaces and dashes. Returns whether the
/// text was right; otherwise `out` may be partly written.
pub(crate) fn decode(text: &str, out: &mut [u8]) -> bool {
    let mut count = 0;
    let mut bytes = 0;
    let mut buffer = 0u16;
    let mut bits = 0;
    for c in text.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
        let Some(value) = symbol_value(c) else {
            return false;
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        count += 1;
        if bits >= 8 {
            bits -= 8;
            let Some(byte) = out.get_mut(bytes) else {
                return false;
            };
            *byte = (buffer >> bits) as u8;
            bytes += 1;
            buffer &= (1 << bits) - 1;
        }
    }
    // Leftover padding bits must be zero so that each key has a single text form.
    count == symbols(out.len()) && buffer == 0
}

/// Writes bytes in dash-separated groups.
pub(crate) fn encode(bytes: &[u8]) -> SecretString {
    let symbols = symbols(bytes.len());
    // Exact capacity: converting to a boxed str must not reallocate and leave a copy.
    let mut text = String::with_capacity(symbols + (symbols - 1) / GROUP);
    let mut count = 0;
    let mut push = |index: u16| {
        if count > 0 && count % GROUP == 0 {
            text.push('-');
        }
        text.push(char::from(ALPHABET[usize::from(index & 31)]));
        count += 1;
    };
    let mut buffer = 0u16;
    let mut bits = 0;
    for byte in bytes {
        buffer = (buffer << 8) | u16::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            push(buffer >> bits);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        push(buffer << (5 - bits));
    }
    SecretString::from(text)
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
