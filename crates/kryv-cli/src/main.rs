//! The `kryv` command.

#![forbid(unsafe_code)]

use std::process;

use kryv_cli::{Console, execute};
use kryv_core::{Kryv, SystemStore};

fn main() {
    let code = execute(
        std::env::args_os(),
        Kryv::default_home(),
        Box::new(SystemStore),
        &mut Console,
    );
    process::exit(code);
}
