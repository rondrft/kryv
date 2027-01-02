//! Links the program so that Windows resolves its imports from System32 only, without debug information in
//! a release, and with its name and version in the properties of the file.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32, for the DLLs that load before `main` can restrict the
        // search.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
            // Even with `strip`, the program would name the file with its debug symbols.
            println!("cargo:rustc-link-arg-bins=/DEBUG:NONE");
        }
        #[cfg(windows)]
        describe();
    }
}

/// The same properties as the application. The versions come from the package.
#[cfg(windows)]
fn describe() {
    let mut resource = tauri_winres::WindowsResource::new();
    resource
        .set("ProductName", "Kryv")
        .set("FileDescription", "Command of Kryv")
        .set("CompanyName", "The Kryv contributors")
        .set("LegalCopyright", "Copyright (c) The Kryv contributors");
    if let Err(error) = resource.compile_for(&["kryv"]) {
        panic!("the properties of the program cannot be compiled: {error}");
    }
}
