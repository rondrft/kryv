pub(crate) mod audit;
pub(crate) mod env_file;
pub(crate) mod file_state;
pub(crate) mod location;
pub(crate) mod project;
pub(crate) mod scan_root;
pub(crate) mod variable;

use rusqlite::Connection;
use zeroize::Zeroizing;

use crate::seal::Keys;
use crate::{Error, Result};

pub(crate) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    project::verify(conn, keys)?;
    env_file::verify(conn, keys)?;
    variable::verify(conn, keys)?;
    crate::sync::verify(conn, keys)
}

/// A record as another device needs it: with everything but the revision, which each device counts.
pub(crate) struct Contents {
    /// The project of an env file, the env file of a variable, or the variable of a previous value.
    pub(crate) parent: Option<[u8; 16]>,
    pub(crate) updated_at: i64,
    pub(crate) is_deleted: bool,
    /// The decrypted payload.
    pub(crate) body: Zeroizing<Vec<u8>>,
}

fn check_rev(expected: u32, current: u32) -> Result<()> {
    if expected != current {
        return Err(Error::Conflict { expected, current });
    }
    Ok(())
}
