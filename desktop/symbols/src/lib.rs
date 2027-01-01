//! The font of the icons, as `gpui-material-symbols` asks for it.
#![no_std]

pub const FILE_NAME: &str = "MaterialSymbolsRounded.ttf";

pub static BYTES: &[u8] = include_bytes!("../MaterialSymbolsRounded.ttf");
