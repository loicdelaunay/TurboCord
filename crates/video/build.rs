//! Only for the tests of this crate. The application does the same for itself, in its own
//! `build.rs`: what is linked is decided by the program, not by the libraries in it.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for framework in ["ScreenCaptureKit", "VideoToolbox", "AVFoundation"] {
            println!("cargo::rustc-link-arg-tests=-Wl,-weak_framework,{framework}");
        }
    }
}
