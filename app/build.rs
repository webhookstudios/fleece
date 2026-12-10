// Gives the Windows program its icon and file details. Nothing to do on other systems.
fn main() {
    println!("cargo:rerun-if-changed=../packaging/icons/fleece.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../packaging/icons/fleece.ico");
        res.set("ProductName", "Fleece");
        res.set("FileDescription", "Fleece");
        res.set("CompanyName", "webhookstudios");
        res.set("LegalCopyright", "webhookstudios. GPL-2.0-or-later.");
        if let Err(e) = res.compile() {
            println!("cargo:warning=No Windows icon: {e}");
        }
    }
}
