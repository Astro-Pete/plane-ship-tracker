fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Plane and Ship Tracker")
        .set("FileDescription", "Plane and Ship Tracker")
        .compile()
        .expect("could not add the icon");
}
