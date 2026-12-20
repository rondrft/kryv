use std::fmt;

use rusqlite::types::{Assign, FromSql, FromSqlResult, ToSql, ValueRef};

use crate::Result;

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
                write!(f, "{}({:032x})", stringify!($name), u128::from_be_bytes(self.0))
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
