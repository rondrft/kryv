use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegCloseKey,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `watch_user_key` and is closed only here.
        unsafe { RegCloseKey(self.0) };
    }
}

/// Calls `changed` after each change to the values of a registry key of the current user. The
/// thread sleeps in between, and it returns only if the key cannot be watched.
pub fn watch_user_key(path: &str, mut changed: impl FnMut()) -> io::Result<()> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut key = ptr::null_mut();
    // SAFETY: the path ends in zero and both pointers outlive the call.
    check(unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_NOTIFY, &mut key) })?;
    let key = Key(key);
    loop {
        // SAFETY: the key is open, and without an event the call waits for the change itself.
        check(unsafe {
            RegNotifyChangeKeyValue(key.0, 0, REG_NOTIFY_CHANGE_LAST_SET, ptr::null_mut(), 0)
        })?;
        changed();
    }
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
