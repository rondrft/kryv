//! Links the program so that Windows resolves its imports from System32 only, and without debug
//! information in a release.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32, for the DLLs that load before `main` can restrict the
        // search.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
            // Even with `strip`, the program would name the file with its debug symbols.
            println!("cargo:rustc-link-arg-bins=/DEBUG:NONE");
        }
    }
}
