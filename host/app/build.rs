fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/jmultidisplay.ico");
            res.set("ProductName", "JMultiDisplay");
            res.set("FileDescription", "JMultiDisplay Host");
            res.set("OriginalFilename", "jmultidisplay-host.exe");
            res.compile().expect("failed to compile Windows resources");
        }
    }
}
