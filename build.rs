fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/genbrot.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/genbrot.ico")
            .set("FileDescription", "GenBrot")
            .set("ProductName", "GenBrot")
            .set("OriginalFilename", "genbrot.exe")
            .compile()
            .expect("Windows icon and version resources");
    }
}
