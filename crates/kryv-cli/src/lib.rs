//! Command line interface of Kryv, as a library so that tests can play the part of the user.

#![forbid(unsafe_code)]

mod account;
mod args;
mod commands;
mod failure;
mod json;
mod terminal;

use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;
use clap::error::ErrorKind;
use kryv_core::SecretStore;

use args::{Args, Command};
use failure::{Failure, code};
pub use terminal::{Console, Terminal};

type Result<T> = std::result::Result<T, Failure>;

/// Runs a command line, program name included, and returns the exit code. `home` is the data
/// folder.
pub fn execute(
    arguments: impl IntoIterator<Item = OsString>,
    home: Option<PathBuf>,
    store: Box<dyn SecretStore>,
    terminal: &mut dyn Terminal,
) -> i32 {
    let args = match Args::try_parse_from(arguments) {
        Ok(args) => args,
        Err(error) => {
            let text = error.render().to_string();
            let asked = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );
            return if asked {
                terminal.print(text.trim_end());
                code::OK
            } else {
                terminal.warn(text.trim_end());
                code::USAGE
            };
        }
    };
    let is_run = matches!(args.command, Command::Run { .. });
    match commands::dispatch(args, home, store, terminal) {
        Ok(code) => code,
        Err(failure) => {
            failure.report(terminal);
            // Any other code would look like it came from the program.
            if is_run { code::RUN } else { failure.code() }
        }
    }
}
