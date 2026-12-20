use std::fmt;
use std::str::FromStr;

use rusqlite::types::{Assign, FromSql, FromSqlResult, ToSql, ValueRef};

use crate::Result;

/// The text is not an id, which has 32 hexadecimal digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("malformed id")]
pub struct MalformedId;

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Generates a random id.
            pub fn generate() -> Result<Self> {
                Ok(Self(kryv_crypto::random_bytes()?))
            }

            /// Rebuilds an id from its bytes.
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Returns the bytes of the id.
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:032x}", u128::from_be_bytes(self.0))
            }
        }

        impl FromStr for $name {
            type Err = MalformedId;

            fn from_str(text: &str) -> std::result::Result<Self, MalformedId> {
                let is_hex = text.bytes().all(|byte| byte.is_ascii_hexdigit());
                if text.len() != 32 || !is_hex {
                    return Err(MalformedId);
                }
                let id = u128::from_str_radix(text, 16).map_err(|_| MalformedId)?;
                Ok(Self(id.to_be_bytes()))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                FromSql::column_result(value).map(Self)
            }
        }

        impl ToSql for $name {
            fn to_sql(&self, target: Assign) -> rusqlite::Result<()> {
                self.0.to_sql(target)
            }
        }
    };
}

id!(
    /// Identifies a project across devices.
    ProjectId
);
id!(
    /// Identifies an env file.
    EnvFileId
);
id!(
    /// Identifies a variable.
    VariableId
);
id!(
    /// Identifies a previous value of a variable.
    VersionId
);
id!(
    /// Identifies a watched root folder.
    ScanRootId
);
id!(
    /// Groups the records deleted by one operation, so that they can be restored together.
    DeletionId
);
id!(
    /// Identifies an installation of Kryv.
    DeviceId
);
