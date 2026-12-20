pub(crate) mod audit;
pub(crate) mod env_file;
pub(crate) mod location;
pub(crate) mod project;
pub(crate) mod variable;

use crate::{Error, Result};

fn check_rev(expected: u32, current: u32) -> Result<()> {
    if expected != current {
        return Err(Error::Conflict { expected, current });
    }
    Ok(())
}
