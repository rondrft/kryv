use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use secrecy::{ExposeSecret, SecretString};

use crate::{Error, Result};

/// Runs a program in `folder` with extra environment variables and waits for it. The variables override the
/// inherited ones and exist only in the memory of the two processes. Outside Windows it returns only if it
/// fails, because the program takes the place of this process.
pub fn run(
    program: &OsStr,
    arguments: &[OsString],
    folder: &Path,
    variables: Vec<(String, SecretString)>,
) -> Result<ExitStatus> {
    let mut command = Command::new(find_program(program, folder)?);
    command.args(arguments).current_dir(folder);
    for (key, value) in &variables {
        if key.is_empty() || key.contains(['=', '\0']) {
            return Err(Error::InvalidKey(key.clone()));
        }
        if value.expose_secret().contains('\0') {
            return Err(Error::InvalidValue(key.clone()));
        }
        command.env(key, value.expose_secret());
    }
    start(command, variables)
}

#[cfg(windows)]
fn start(mut command: Command, variables: Vec<(String, SecretString)>) -> Result<ExitStatus> {
    // Ctrl+C is for the program; this process has to outlive it to report its exit code.
    kryv_platform::leave_ctrl_c_to_children()?;
    let mut child = command.spawn()?;
    // The program may run for hours; the values are not needed here any more.
    drop((command, variables));
    Ok(child.wait()?)
}

/// The program takes the place of this one, so every signal and its exit code are its own.
#[cfg(unix)]
fn start(mut command: Command, _: Vec<(String, SecretString)>) -> Result<ExitStatus> {
    Err(std::os::unix::process::CommandExt::exec(&mut command).into())
}

/// Finds a program like a shell would, so that `mvn` finds `mvn.cmd`. The current folder is not
/// searched: a cloned project could contain a program with the name of a common tool.
fn find_program(program: &OsStr, folder: &Path) -> Result<PathBuf> {
    let path = Path::new(program);
    let not_found = || Error::ProgramNotFound(path.display().to_string());
    if path.components().count() > 1 || path.is_absolute() {
        return with_extension(&folder.join(path)).ok_or_else(not_found);
    }
    let folders = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .find_map(|folder| with_extension(&folder.join(path)))
        .ok_or_else(not_found)
}

#[cfg(windows)]
fn with_extension(path: &Path) -> Option<PathBuf> {
    const RUNNABLE: [&str; 4] = ["com", "exe", "bat", "cmd"];
    let has_extension = path.extension().is_some_and(|found| {
        RUNNABLE
            .iter()
            .any(|known| found.eq_ignore_ascii_case(known))
    });
    if has_extension && path.is_file() {
        return Some(path.to_owned());
    }
    RUNNABLE.iter().find_map(|extension| {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(extension);
        Some(PathBuf::from(name)).filter(|path| path.is_file())
    })
}

#[cfg(unix)]
fn with_extension(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let is_program = path
        .metadata()
        .is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0);
    is_program.then(|| path.to_owned())
}
