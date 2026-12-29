fn main() {
    println!("cargo:rerun-if-changed=../assets");
    winresource::WindowsResource::new()
        .set_icon("../assets/icon.ico")
        .set_manifest_file("../assets/app.manifest")
        .compile()
        .expect("the icon and the manifest are linked");
}
