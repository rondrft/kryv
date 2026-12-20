pub(crate) mod audit;
pub(crate) mod env_file;
pub(crate) mod file_state;
pub(crate) mod location;
pub(crate) mod project;
pub(crate) mod scan_root;
pub(crate) mod variable;

use rusqlite::Connection;

use crate::seal::Keys;
use crate::{Error, Result};

pub(crate) fn verify(conn: &Connection, keys: &Keys) -> Result<()> {
    project::verify(conn, keys)?;
    env_file::verify(conn, keys)?;
    variable::verify(conn, keys)
}

fn check_rev(expected: u32, current: u32) -> Result<()> {
    if expected != current {
        return Err(Error::Conflict { expected, current });
    }
    Ok(())
}
