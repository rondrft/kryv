const DOMAIN: &[u8] = b"kryv/v1/record";

/// Associated data that ties a ciphertext to the record it belongs to.
///
/// Every field is tagged and length-prefixed, so two different records can never produce the
/// same bytes.
#[derive(Debug, Clone)]
pub struct Aad(Vec<u8>);

impl Aad {
    /// Starts the associated data for version `version` of the record `id` in `table`.
    pub fn new(table: &str, id: &[u8], version: u64) -> Self {
        Self(DOMAIN.to_vec())
            .bytes(table.as_bytes())
            .bytes(id)
            .bytes(&version.to_le_bytes())
    }

    /// Binds a byte string.
    #[must_use]
    pub fn bytes(mut self, value: &[u8]) -> Self {
        self.0.push(1);
        self.0
            .extend_from_slice(&(value.len() as u64).to_le_bytes());
        self.0.extend_from_slice(value);
        self
    }

    /// Binds a byte string that may be absent. Absent and empty are distinct.
    #[must_use]
    pub fn optional(mut self, value: Option<&[u8]>) -> Self {
        match value {
            Some(value) => self.bytes(value),
            None => {
                self.0.push(0);
                self
            }
        }
    }

    /// Binds an integer.
    #[must_use]
    pub fn int(self, value: i64) -> Self {
        self.bytes(&value.to_le_bytes())
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
