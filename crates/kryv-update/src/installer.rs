use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kryv_sync::Transport;

use crate::{Error, Release, Result, get};

/// An installer that is exactly the one of the manifest. While this exists, no program can change it.
#[derive(Debug)]
pub struct Installer {
    path: PathBuf,
    _file: File,
}

impl Installer {
    /// Downloads the installer of a version. `folder` is only for this, and whatever is in it is deleted.
    pub fn download(transport: &dyn Transport, release: &Release, folder: &Path) -> Result<Self> {
        let download = &release.download;
        let size = usize::try_from(download.size).map_err(|_| Error::WrongInstaller)?;
        let bytes = match get(transport, &download.url, size) {
            // Longer than it should.
            Err(Error::Untrusted) => return Err(Error::WrongInstaller),
            bytes => bytes?,
        };
        if bytes.len() != size || kryv_crypto::sha256(&[&bytes]) != download.sha256 {
            return Err(Error::WrongInstaller);
        }
        clear(folder)?;
        fs::create_dir_all(folder)?;
        let path = folder.join(format!("kryv-{}-setup.exe", release.version));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        // Another program could have changed it before this, so what counts is what is read from now on.
        let mut file = locked(&path)?;
        let mut bytes = Vec::with_capacity(size);
        file.read_to_end(&mut bytes)?;
        if kryv_crypto::sha256(&[&bytes]) != download.sha256 {
            drop(file);
            clear(folder)?;
            return Err(Error::WrongInstaller);
        }
        Ok(Self { path, _file: file })
    }

    /// Starts it, and does not wait. It asks the user what to do, and closes Kryv when it needs to.
    pub fn start(&self) -> Result<()> {
        Command::new(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Deletes what an earlier update left. An installer that is still running stays.
pub(crate) fn clear(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Opens a file that others can read and run, and not change, move or delete.
#[cfg(windows)]
fn locked(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[cfg(not(windows))]
fn locked(path: &Path) -> io::Result<File> {
    File::open(path)
}
