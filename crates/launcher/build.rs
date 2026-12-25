fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("icon.ico")
        .set("ProductName", "Space Battle")
        .set("FileDescription", "Lanceur de Space Battle");
    resource.compile().expect("the icon needs windres, from mingw-w64");
}
