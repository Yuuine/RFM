//! Embeds the Windows application icon (resource ID 1) into `RFM.exe`.
//!
//! GPUI's Windows backend loads icon resource ID 1 for the window class icon,
//! so this covers the taskbar, Alt+Tab and the executable icon in Explorer.

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.rc");
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    embed_resource::compile("assets/app-icon.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
