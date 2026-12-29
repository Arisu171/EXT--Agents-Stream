//! Puts the icon and the version details into the Windows program.

const ICON: &str = "../../assets/ico/app.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set("ProductName", "Easier Codex")
        .set("FileDescription", "Easier Codex")
        .set("LegalCopyright", "Copyright (c) 2026 orias");
    resource.compile().unwrap_or_else(|err| panic!("cannot add {ICON} to the program: {err}"));
}
