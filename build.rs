fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico").set("ProductName", "SiR Audio").set("FileDescription", "SiR Audio");
        res.compile().expect("embedding the icon");
    }
}
