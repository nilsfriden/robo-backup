// Icon and version on the exe. Skipped on Linux, where the project only builds for testing.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico").set("ProductName", "Robo-Backup").set("FileDescription", "Robo-Backup");
        r.compile().unwrap();
    }
}
