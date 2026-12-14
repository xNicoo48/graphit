//! Embeds the app icon into the Windows executable. Does nothing elsewhere.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/graphit.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/graphit.ico");
        res.set("ProductName", "Graphit");
        res.set("FileDescription", "Graphit – SSH-Client");
        if let Err(e) = res.compile() {
            // Without the resource compiler the build still works, just without an icon.
            println!("cargo:warning=Icon konnte nicht eingebettet werden: {e}");
        }
    }
}
