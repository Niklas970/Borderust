//! Embeds the program icon into borderust.exe (Task Manager, Explorer, shortcuts).

fn main() {
    println!("cargo:rerun-if-changed=borderust.rc");
    println!("cargo:rerun-if-changed=../../installer/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        embed_resource::compile("borderust.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("icon resource");
    }
}
