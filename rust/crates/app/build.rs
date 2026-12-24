fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").ok().as_deref() == Some("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/screenstop.ico");
        if let Err(err) = res.compile() {
            println!("cargo:warning=icon resource skipped: {err}");
        }
    }
}
