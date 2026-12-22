//! Reading and writing dotenv files, and running programs with variables that never reach disk.

#![forbid(unsafe_code)]

mod dotenv;
mod error;
mod files;
mod format;
mod guard;
mod leak;
mod rules;
mod run;

pub use dotenv::{Document, Duplicate, Entry, ParseError, ParseErrorKind, descriptions, parse};
pub use error::{Error, Result};
pub use files::{
    Digest, digest, discover, is_env_name, leftovers, read_example, read_file, write_new,
    write_private,
};
pub use format::{Format, format};
pub use guard::{Guard, guard};
pub use leak::Scanner;
pub use rules::{Issue, Kind, Rule, rules};
pub use run::run;
