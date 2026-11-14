fn main() {
    // The app icon is compiled into the executable (and into the window icon
    // via generate_context!): rebuild when the icon files change, or the
    // taskbar keeps showing the old one.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
