fn main() {
    println!("cargo::rerun-if-changed=../../packaging/icon.ico");
    println!("cargo::rerun-if-changed=build.rs");
    missing_parts_do_not_stop_us();
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../packaging/icon.ico");
        resource.set("ProductName", "TurboCord");
        resource.compile().expect("cannot compile the Windows resources");
    }
}

/// Sharing pictures takes parts of the system that some versions lack: the program starts all the
/// same, and `turbocord-video` looks whether they are there before it uses them.
fn missing_parts_do_not_stop_us() {
    let is = |name: &str, value: &str| std::env::var(name).as_deref() == Ok(value);
    // Older than macOS 12.3, or than the names of these that `moq-video` knows.
    // `packaging/macos/package.sh` checks the result.
    if is("CARGO_CFG_TARGET_OS", "macos") {
        for framework in ["ScreenCaptureKit", "VideoToolbox", "AVFoundation"] {
            println!("cargo::rustc-link-arg-bins=-Wl,-weak_framework,{framework}");
        }
    }
    // The editions of Windows without Media Foundation: looked for at the first call only.
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
        for library in ["mf.dll", "mfplat.dll", "mfreadwrite.dll"] {
            println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{library}");
        }
        // One of them may not be called at all, which is no reason to say anything.
        println!("cargo::rustc-link-arg-bins=/IGNORE:4199");
    }
}
