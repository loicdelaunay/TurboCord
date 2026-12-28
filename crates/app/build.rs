fn main() {
    println!("cargo::rerun-if-changed=../../packaging/icon.ico");
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../packaging/icon.ico");
        resource.set("ProductName", "TurboCord");
        resource.compile().expect("cannot compile the Windows resources");
    }
}
