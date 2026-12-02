fn main() {
    println!("cargo:rerun-if-changed=icon.png");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let png = include_bytes!("icon.png");
    let icon =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("icon.png");
    let mut ico = vec![0, 0, 1, 0, 1, 0, png[19], png[23], 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png);
    let windows_icon = out.join("agent-desk.ico");
    std::fs::write(&windows_icon, ico).unwrap();
    tauri_build::try_build(
        tauri_build::Attributes::new().windows_attributes(
            tauri_build::WindowsAttributes::new().window_icon_path(windows_icon),
        ),
    )
    .expect("Tauri build configuration failed");
    // JSON-escape the absolute path (notably backslashes on Windows).
    let icon = icon
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    println!("cargo:rustc-env=TAURI_CONFIG={{\"bundle\":{{\"icon\":[\"{icon}\"]}}}}");
}
