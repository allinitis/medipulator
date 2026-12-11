// Windows: puts the icon (and name) into medipulator.exe. Elsewhere, nothing.
fn main() {
    println!("cargo:rerun-if-changed=packaging/icons/medipulator.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icons/medipulator.ico");
        res.set("ProductName", "Medipulator");
        res.set("FileDescription", "Medipulator");
        res.compile().expect("embedding the Windows icon");
    }
}
