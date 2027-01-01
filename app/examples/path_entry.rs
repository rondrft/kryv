//! Does what `kryv-app` does with `PATH`, but in the registry key named by `KRYV_TEST_KEY`, for the
//! test of the installer. Only Windows has it.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{env, io};

    use kryv_app::path;
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let key = || {
        let name = env::var("KRYV_TEST_KEY").map_err(io::Error::other)?;
        Ok(RegKey::predef(HKEY_CURRENT_USER).create_subkey(name)?.0)
    };
    path::request(env::args_os().skip(1), key).unwrap_or(std::process::ExitCode::FAILURE)
}

#[cfg(not(windows))]
fn main() {}
