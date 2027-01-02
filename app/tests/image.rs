#![allow(clippy::unwrap_used, missing_docs)]
#![cfg(all(target_env = "msvc", target_pointer_width = "64"))]

#[path = "../../tests/support/windows_image.rs"]
mod windows_image;

use windows_image::{Image, is_c_runtime};

#[test]
fn the_application_resolves_its_imports_from_system32_only() {
    let image = Image::read(env!("CARGO_BIN_EXE_kryv-app"));
    assert_eq!(image.dependent_load_flags(), 0x800);
}

#[test]
fn the_application_needs_no_c_runtime_installed() {
    let dlls = Image::read(env!("CARGO_BIN_EXE_kryv-app")).imported_dlls();
    assert!(dlls.contains(&"kernel32.dll".to_owned()), "{dlls:?}");
    assert!(!dlls.iter().any(|dll| is_c_runtime(dll)), "{dlls:?}");
}

#[test]
fn the_application_says_its_name_and_version() {
    let image = Image::read(env!("CARGO_BIN_EXE_kryv-app"));
    for (name, value) in [
        ("ProductName", "Kryv"),
        ("ProductVersion", env!("CARGO_PKG_VERSION")),
        ("FileVersion", env!("CARGO_PKG_VERSION")),
    ] {
        assert!(image.has_property(name, value), "{name}");
    }
}
