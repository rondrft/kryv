//! Binary layout of decrypted payloads: a version byte followed by `tag | length | bytes` fields.
//!
//! Unknown tags are an error rather than ignored: an older build that skipped a field would
//! silently drop it when saving the record again. A new field takes the next tag and is optional, so
//! that older payloads stay readable, and comes with a migration that keeps older builds out.

use zeroize::Zeroizing;

use crate::id::DeletionId;

const VERSION: u8 = 1;
const FIELD_HEADER: usize = 1 + size_of::<u32>();

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

type Result<T> = std::result::Result<T, Malformed>;

/// Encodes the present fields. Tags are the 1-based positions in `fields`.
pub(crate) fn encode<const N: usize>(fields: [Option<&[u8]>; N]) -> Result<Zeroizing<Vec<u8>>> {
    let size = fields
        .iter()
        .flatten()
        .map(|field| FIELD_HEADER + field.len())
        .sum::<usize>();
    // Full capacity up front: growing the buffer would leave plaintext in freed memory.
    let mut bytes = Zeroizing::new(Vec::with_capacity(1 + size));
    bytes.push(VERSION);
    for (tag, field) in (1..).zip(fields) {
        if let Some(field) = field {
            let len = u32::try_from(field.len()).map_err(|_| Malformed)?;
            bytes.push(tag);
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes.extend_from_slice(field);
        }
    }
    Ok(bytes)
}

/// Decodes a payload of at most `N` fields. Each payload has exactly one valid encoding.
pub(crate) fn decode<const N: usize>(bytes: &[u8]) -> Result<[Option<&[u8]>; N]> {
    let Some((&VERSION, mut rest)) = bytes.split_first() else {
        return Err(Malformed);
    };
    let mut fields = [None; N];
    let mut last_tag = 0;
    while let Some((&tag, tail)) = rest.split_first() {
        let (len, tail) = tail.split_first_chunk().ok_or(Malformed)?;
        let len = usize::try_from(u32::from_le_bytes(*len)).map_err(|_| Malformed)?;
        let (value, tail) = tail.split_at_checked(len).ok_or(Malformed)?;
        if tag <= last_tag {
            return Err(Malformed);
        }
        *fields.get_mut(usize::from(tag) - 1).ok_or(Malformed)? = Some(value);
        last_tag = tag;
        rest = tail;
    }
    Ok(fields)
}

/// Reads a mandatory text field.
pub(crate) fn text(field: Option<&[u8]>) -> Result<&str> {
    std::str::from_utf8(field.ok_or(Malformed)?).map_err(|_| Malformed)
}

/// Reads a text field that may be absent.
pub(crate) fn optional_text(field: Option<&[u8]>) -> Result<Option<String>> {
    field
        .map(|field| text(Some(field)).map(str::to_owned))
        .transpose()
}

/// Reads the id of the deletion that produced a tombstone. Only deleted records have one.
pub(crate) fn deletion(deleted: i64, field: Option<&[u8]>) -> Result<Option<DeletionId>> {
    match (deleted, field) {
        (0, None) => Ok(None),
        (1, Some(id)) => {
            let id = id.try_into().map_err(|_| Malformed)?;
            Ok(Some(DeletionId::from_bytes(id)))
        }
        _ => Err(Malformed),
    }
}

/// Reads a mandatory one-byte field.
pub(crate) fn byte(field: Option<&[u8]>) -> Result<u8> {
    match field {
        Some(&[byte]) => Ok(byte),
        _ => Err(Malformed),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn layout_is_stable() {
        let bytes = encode([Some(b"ab".as_slice()), None, Some(b"")]).unwrap();
        assert_eq!(*bytes, [1, 1, 2, 0, 0, 0, b'a', b'b', 3, 0, 0, 0, 0]);
    }

    #[test]
    fn malformed_payloads_are_rejected() {
        for bytes in [
            &[][..],
            &[0],
            &[2],
            &[1, 1],
            &[1, 1, 1, 0, 0, 0],
            &[1, 1, 0xff, 0xff, 0xff, 0xff, 0],
            &[1, 0, 0, 0, 0, 0],
            &[1, 4, 0, 0, 0, 0],
            &[1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0],
            &[1, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0],
        ] {
            assert_eq!(decode::<3>(bytes), Err(Malformed), "accepted {bytes:?}");
        }
    }

    fn near_valid_payload() -> impl Strategy<Value = Vec<u8>> {
        let field = (0u8..6, prop::collection::vec(any::<u8>(), 0..12), -1i32..2);
        (0u8..3, prop::collection::vec(field, 0..6)).prop_map(|(version, fields)| {
            let mut bytes = vec![version];
            for (tag, value, skew) in fields {
                bytes.push(tag);
                bytes.extend_from_slice(&(value.len() as i32 + skew).to_le_bytes());
                bytes.extend_from_slice(&value);
            }
            bytes
        })
    }

    proptest! {
        #[test]
        fn round_trip(fields: [Option<Vec<u8>>; 4]) {
            let fields = fields.each_ref().map(|field| field.as_deref());
            let bytes = encode(fields).unwrap();
            prop_assert_eq!(decode::<4>(&bytes), Ok(fields));
        }

        // Anything the parser accepts must be exactly what the encoder would have written.
        #[test]
        fn arbitrary_bytes_never_panic_and_are_canonical(
            bytes in prop_oneof![any::<Vec<u8>>(), near_valid_payload()],
        ) {
            if let Ok(fields) = decode::<4>(&bytes) {
                prop_assert_eq!(&*encode(fields).unwrap(), &bytes);
            }
        }

        #[test]
        fn arbitrary_text_fields_never_panic(field: Option<Vec<u8>>) {
            let field = field.as_deref();
            let _ = (text(field), optional_text(field), byte(field));
        }
    }
}
