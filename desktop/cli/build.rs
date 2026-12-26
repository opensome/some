//! Gives the program its icon and the name Windows' firewall asks about it with.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon("../assets/icon.ico")
            .set("FileDescription", "Some (terminal)")
            .set("ProductName", "Some")
            .compile()
            .expect("the icon is built into the program");
    }
}
