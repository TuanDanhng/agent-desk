fn main() {
    // generate_context! requires an icon even for an unbundled shell. Keep this
    // transparent placeholder in build output rather than adding icon scaffolding.
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let png = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 0, 2, 0, 0, 5, 0,
        1, 122, 94, 171, 63, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let icon = out.join("placeholder.png");
    std::fs::write(&icon, png).unwrap();
    let mut ico = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    let windows_icon = out.join("placeholder.ico");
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
