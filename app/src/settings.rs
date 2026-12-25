//! Small files with what is not secret, next to each other and apart from the vault.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Far more than any of these files needs. A larger one is damaged, and is not worth the memory.
const LIMIT: u64 = 64 * 1024;

/// Reads a file. A missing or damaged one is like none.
pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let mut text = Vec::new();
    let file = File::open(path).ok()?;
    file.take(LIMIT + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > LIMIT {
        return None;
    }
    serde_json::from_slice(&text).ok()
}

/// Replaces a file at once, so that it is never half written.
pub fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(value)?)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_file_is_like_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.json");
        write(&path, &7).expect("a file");
        assert_eq!(read::<u32>(&path), Some(7));

        // Still valid JSON, so only its size is wrong.
        let padded = format!("7{}", " ".repeat(LIMIT as usize));
        fs::write(&path, padded).expect("a file");
        assert_eq!(read::<u32>(&path), None);
    }
}
