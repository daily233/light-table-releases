fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "LIGHT TABLE 检片台");
        res.set("FileDescription", "LIGHT TABLE — 视频与序列帧逐帧检视器");
        res.set("CompanyName", "Caspian");
        res.set("LegalCopyright", "Copyright © 2026 Caspian");
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}
