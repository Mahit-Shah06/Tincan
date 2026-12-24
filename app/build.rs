fn main() {
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("../assets/icon.ico")
            .compile()
            .expect("the icon goes into the exe");
    }
    println!("cargo:rerun-if-changed=../assets/icon.ico");
}
