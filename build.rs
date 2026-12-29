fn main() {
    println!("cargo:rerun-if-changed=installer/digent.ico");
    #[cfg(windows)]
    if let Err(e) = winresource::WindowsResource::new().set_icon("installer/digent.ico").set("ProductName", "Digent").compile() {
        println!("cargo:warning=no icon in the program: {e}");
    }
}
