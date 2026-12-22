//! The `kryv` command.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process;

use kryv_cli::{Console, execute};
use kryv_core::{Kryv, SystemStore};

fn main() {
    if let Err(error) = kryv_platform::restrict_dll_search() {
        let _ = writeln!(
            io::stderr(),
            "kryv: cannot limit where DLLs are loaded from: {error}"
        );
        process::exit(1);
    }
    let code = execute(
        std::env::args_os(),
        Kryv::default_home(),
        Box::new(SystemStore),
        &mut Console,
    );
    process::exit(code);
}
