fn main() {
    println!("cargo:rerun-if-changed=assets/icons/RustyToys.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/RustyToys.ico");
        res.set("ProductName", "RustyToys");
        res.set("CompanyName", "ZAZW27");
        res.set("FileDescription", "RustyToys");
        res.set("LegalCopyright", "MIT License - ZAZW27");
        // Ignore gracefully if rc.exe isn't on minimal CI environments
        let _ = res.compile();
    }
}
