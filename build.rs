fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon-muted.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico").set_icon_with_id("assets/icon-muted.ico", "2").set("ProductName", "SiR Audio").set("FileDescription", "SiR Audio");
        res.compile().expect("embedding the icon");
    }
}
