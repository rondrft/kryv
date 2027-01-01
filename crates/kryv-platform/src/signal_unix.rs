use std::env;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How often [`send_signal`] looks whether the receiver is gone.
const POLL: Duration = Duration::from_millis(50);

/// A signal without any data that only the current user can send. It exists until it is dropped or the
/// process ends.
pub struct Signal {
    listener: UnixListener,
    /// Says that somebody receives the signal. The system frees it even if the process is killed.
    _lock: File,
}

impl Signal {
    /// Starts to receive a signal. Fails if any process already receives it.
    pub fn receive(name: &str) -> io::Result<Self> {
        let path = socket(name)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(ErrorKind::AlreadyExists.into()),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        // With the lock, whatever is there was left by a process that ended.
        match fs::remove_file(&path) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(Self {
            listener: UnixListener::bind(path)?,
            _lock: lock,
        })
    }

    /// Sleeps until the signal arrives.
    pub fn wait(&self) -> io::Result<()> {
        self.listener.accept().map(drop)
    }
}

/// Sends a signal without waiting. Returns whether somebody receives it.
pub fn notify_signal(name: &str) -> io::Result<bool> {
    match UnixStream::connect(socket(name)?) {
        Ok(_) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Sends a signal and waits until its receiver is gone. Returns whether nothing receives it any
/// more, which is also true if nothing did.
pub fn send_signal(name: &str, timeout: Duration) -> io::Result<bool> {
    if !notify_signal(name)? {
        return Ok(true);
    }
    let start = Instant::now();
    while is_received(&socket(name)?)? {
        if start.elapsed() > timeout {
            return Ok(false);
        }
        thread::sleep(POLL);
    }
    Ok(true)
}

fn is_received(socket: &Path) -> io::Result<bool> {
    let lock = File::options()
        .write(true)
        .open(socket.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn socket(name: &str) -> io::Result<PathBuf> {
    if name.is_empty() || name.contains('/') {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(folder()?.join(format!("{name}.socket")))
}

/// The folder of the session, which only the user can open. Without one there is no signal: in a folder that
/// everybody shares, another user could take its name.
fn folder() -> io::Result<PathBuf> {
    let absolute = |variable| {
        env::var_os(variable)
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
            .ok_or(ErrorKind::Unsupported)
    };
    let folder = if cfg!(target_os = "macos") {
        // macOS deletes what stays for some days in its temporary folder.
        let folder = absolute("HOME")?.join("Library/Application Support/Kryv/run");
        crate::unix::create_private_folder(&folder)?;
        folder
    } else {
        absolute("XDG_RUNTIME_DIR")?
    };
    if fs::metadata(&folder)?.mode() & 0o077 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(folder)
}
