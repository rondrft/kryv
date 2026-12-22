//! The `kryv` command.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process;

use kryv_cli::{Console, execute};
use kryv_core::{Kryv, SystemStore, hide_panic_messages};

fn main() {
    hide_panic_messages();
    let protected = kryv_platform::restrict_dll_search()
        .and_then(|()| kryv_platform::keep_heap_out_of_crash_reports());
    if let Err(error) = protected {
        let _ = writeln!(io::stderr(), "kryv: cannot protect this process: {error}");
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
