//! The extension for Chrome, Brave, Edge, and their like, which finds the videos on a page and hands them
//! over: where it is, and how the browser finds this app for it.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::system::register;

/// Who may ask, which follows from the key in the extension's manifest
pub const EXTENSION: &str = "chrome-extension://fgpajakfbkejoenmcafgojfbajibkdle/";

/// What the extension calls the app, as in its `some.js`. The installer takes it out of the registry.
const NAME: &str = "dev.some.downloader";

/// Where the browsers look for it. Brave, Vivaldi, and Opera look where Chrome does.
const BROWSERS: [&str; 3] = [
    r"Software\Google\Chrome",
    r"Software\Microsoft\Edge",
    r"Software\Chromium",
];

/// Tells the browsers where this app is, so that the extension reaches it.
pub fn introduce() -> io::Result<()> {
    let nowhere = || io::Error::other("there is no folder for it");
    let file = dirs::data_local_dir().ok_or_else(nowhere)?;
    let file = file.join("Some").join(format!("{NAME}.json"));
    let said = serde_json::json!({
        "name": NAME,
        "description": "Some",
        "path": env::current_exe()?,
        "type": "stdio",
        "allowed_origins": [EXTENSION],
    });
    fs::create_dir_all(file.parent().ok_or_else(nowhere)?)?;
    fs::write(&file, said.to_string())?;
    for browser in BROWSERS {
        let key = format!(r"{browser}\NativeMessagingHosts\{NAME}");
        register(&key, "", &file)?;
    }
    Ok(())
}

/// The folder of the extension, which the user has the browser load.
pub fn extension() -> Option<PathBuf> {
    let beside = env::current_exe().ok()?.with_file_name("extension");
    if beside.is_dir() {
        return Some(beside);
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("browser-extension");
    cfg!(debug_assertions).then_some(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_and_the_installer_know_the_app() {
        let script = include_str!("../../browser-extension/src/some.js");
        assert!(script.contains(&format!("\"{NAME}\"")));
        assert!(extension().is_some_and(|it| it.join("manifest.json").is_file()));
        let installer = include_str!("../installer/some.iss");
        let folder = r#"Source: "..\browser-extension\*"; Excludes: "\tests,\package.json,\CHANGELOG.md"; DestDir: "{app}\extension""#;
        assert!(installer.contains(folder));
        for browser in BROWSERS {
            let key = format!(r"{browser}\NativeMessagingHosts\{NAME}");
            assert!(installer.contains(&key), "{key} would stay");
        }
    }
}
