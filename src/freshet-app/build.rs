fn main() {
    slint_build::compile("ui/app.slint").expect("Slint UI failed to compile");

    // Imported DLLs resolve from System32 only (LOAD_LIBRARY_SEARCH_SYSTEM32): the exe
    // also runs elevated, where the working folder and PATH are the user's.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }

    // The exe's icon and version details, as Explorer and the installer show them.
    // Built on Windows only: a cross check from another OS has no resource compiler.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../Freshet/Assets/Freshet.ico");
        res.set("ProductName", "Freshet");
        res.set("FileDescription", "Freshet");
        res.set("CompanyName", "BeepLabX");
        res.compile().expect("Windows resources failed to compile");
    }
}
