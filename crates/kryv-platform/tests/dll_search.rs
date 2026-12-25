//! Its own test binary, because the restriction applies to the whole process.

#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(windows)]

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;

use kryv_platform::restrict_dll_search;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

/// Loads a DLL by name, as a program does when it does not say where the file is.
fn loads(name: &str) -> bool {
    let wide: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
    // SAFETY: the name ends with a NUL; the copies of a System32 DLL do nothing when loaded.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        return false;
    }
    // SAFETY: the module was loaded just above and is not used afterwards.
    unsafe { FreeLibrary(module) };
    true
}

#[test]
fn dlls_in_the_current_folder_are_not_loaded_once_restricted() {
    let dir = tempfile::tempdir().unwrap();
    let system = std::env::var_os("SystemRoot").unwrap();
    let original = std::path::Path::new(&system).join(r"System32\msimg32.dll");
    for name in ["planted-before.dll", "planted-after.dll"] {
        fs::copy(&original, dir.path().join(name)).unwrap();
    }
    std::env::set_current_dir(dir.path()).unwrap();

    assert!(loads("planted-before.dll"));
    restrict_dll_search().unwrap();
    assert!(!loads("planted-after.dll"));
    assert!(loads("version.dll"));

    std::env::set_current_dir(std::env::temp_dir()).unwrap();
}
