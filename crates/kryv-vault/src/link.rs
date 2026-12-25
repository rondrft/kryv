//! Layout of a link of the chain of changes.
//!
//! The server stores it without understanding it. It is authenticated with a key that the server does
//! not have, so once the code is right, another device of the user wrote it.

pub(crate) const MAX_ENTRIES: usize = 500;

const MAGIC: [u8; 3] = *b"KL\x01";
const HEADER: usize = MAGIC.len() + 16 + 8 + 32 + 16 + 8 + 4;
const ENTRY: usize = 16 + 16 + 8 + 1 + 32;

const DELETED: u8 = 1;
const HISTORY: u8 = 2;
const PURGED: u8 = 4;

/// One group of changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) account: [u8; 16],
    pub(crate) seq: u64,
    /// Hash of the previous link and its code.
    pub(crate) previous: [u8; 32],
    pub(crate) device: [u8; 16],
    /// When it was sent, in Unix milliseconds. Only to show it.
    pub(crate) at: i64,
    pub(crate) entries: Vec<Entry>,
}

/// What a link says about a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The id that the server sees.
    pub(crate) id: [u8; 16],
    /// The id of its project that the server sees.
    pub(crate) project: [u8; 16],
    pub(crate) rev: u64,
    pub(crate) flags: Flags,
    /// Hash of its encrypted contents, or zeros if they were removed.
    pub(crate) hash: [u8; 32],
}

/// What the server knows about a record, besides its size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    pub(crate) is_deleted: bool,
    /// A previous value, which the server forgets after some time.
    pub(crate) is_history: bool,
    /// The user stopped synchronizing its project.
    pub(crate) is_purged: bool,
}

impl Flags {
    pub(crate) fn bits(self) -> u8 {
        let mut bits = 0;
        for (is_set, bit) in [
            (self.is_deleted, DELETED),
            (self.is_history, HISTORY),
            (self.is_purged, PURGED),
        ] {
            if is_set {
                bits |= bit;
            }
        }
        bits
    }

    fn from_bits(bits: u8) -> Option<Self> {
        let flags = Self {
            is_deleted: bits & DELETED != 0,
            is_history: bits & HISTORY != 0,
            is_purged: bits & PURGED != 0,
        };
        (flags.bits() == bits).then_some(flags)
    }
}

impl Link {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER + self.entries.len() * ENTRY);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&self.account);
        bytes.extend_from_slice(&self.seq.to_le_bytes());
        bytes.extend_from_slice(&self.previous);
        bytes.extend_from_slice(&self.device);
        bytes.extend_from_slice(&self.at.to_le_bytes());
        bytes.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.id);
            bytes.extend_from_slice(&entry.project);
            bytes.extend_from_slice(&entry.rev.to_le_bytes());
            bytes.push(entry.flags.bits());
            bytes.extend_from_slice(&entry.hash);
        }
        bytes
    }

    /// Returns nothing unless the bytes are exactly what [`to_bytes`](Self::to_bytes) writes.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes.strip_prefix(&MAGIC)?;
        let account = take(&mut rest)?;
        let seq = u64::from_le_bytes(take(&mut rest)?);
        let previous = take(&mut rest)?;
        let device = take(&mut rest)?;
        let at = i64::from_le_bytes(take(&mut rest)?);
        let count = usize::try_from(u32::from_le_bytes(take(&mut rest)?)).ok()?;
        if count == 0 || count > MAX_ENTRIES || rest.len() != count * ENTRY {
            return None;
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let id = take(&mut rest)?;
            let project = take(&mut rest)?;
            let rev = u64::from_le_bytes(take(&mut rest)?);
            let [bits] = take(&mut rest)?;
            entries.push(Entry {
                id,
                project,
                rev,
                flags: Flags::from_bits(bits)?,
                hash: take(&mut rest)?,
            });
        }
        Some(Self {
            account,
            seq,
            previous,
            device,
            at,
            entries,
        })
    }
}

fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (value, tail) = rest.split_first_chunk()?;
    *rest = tail;
    Some(*value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn link(count: usize) -> Link {
        let entry = |at: usize| Entry {
            id: [at as u8; 16],
            project: [9; 16],
            rev: at as u64 + 1,
            flags: Flags::from_bits((at % 8) as u8).unwrap(),
            hash: [7; 32],
        };
        Link {
            account: [1; 16],
            seq: 3,
            previous: [2; 32],
            device: [4; 16],
            at: -5,
            entries: (0..count).map(entry).collect(),
        }
    }

    #[test]
    fn a_link_round_trips() {
        for count in [1, 8, MAX_ENTRIES] {
            let link = link(count);
            assert_eq!(Link::from_bytes(&link.to_bytes()), Some(link));
        }
        for count in [0, MAX_ENTRIES + 1] {
            assert_eq!(Link::from_bytes(&link(count).to_bytes()), None);
        }
    }

    #[test]
    fn anything_else_is_refused() {
        let bytes = link(2).to_bytes();
        for len in 0..bytes.len() {
            assert_eq!(
                Link::from_bytes(&bytes[..len]),
                None,
                "accepted {len} bytes"
            );
        }
        let longer = [bytes.as_slice(), &[0]].concat();
        assert_eq!(Link::from_bytes(&longer), None);
        let mut flags = bytes;
        flags[HEADER + 40] = 8;
        assert_eq!(Link::from_bytes(&flags), None);
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            let whole = [MAGIC.as_slice(), &bytes].concat();
            for bytes in [&bytes, &whole] {
                if let Some(link) = Link::from_bytes(bytes) {
                    prop_assert_eq!(&link.to_bytes(), bytes);
                }
            }
        }
    }
}
