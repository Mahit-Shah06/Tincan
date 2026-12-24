use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "arrow-left",
    "arrow-up",
    "bell-off",
    "check",
    "circle-check",
    "clipboard-paste",
    "clock",
    "copy",
    "download",
    "file",
    "folder",
    "flame",
    "folder-open",
    "frown",
    "heart",
    "headphones",
    "heart-handshake",
    "info",
    "laptop",
    "laugh",
    "link",
    "list",
    "log-out",
    "maximize",
    "mic",
    "mic-off",
    "minimize",
    "minus",
    "monitor-up",
    "monitor-x",
    "moon",
    "paperclip",
    "party-popper",
    "pause",
    "pencil",
    "phone",
    "phone-off",
    "play",
    "plus",
    "qr-code",
    "reply",
    "search",
    "settings",
    "shield-check",
    "smartphone",
    "square",
    "thumbs-up",
    "trash-2",
    "unplug",
    "user-plus",
    "users",
    "volume-2",
    "volume-x",
    "x",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
    }
}

pub fn fonts() -> [&'static [u8]; 5] {
    [
        include_bytes!("../assets/fonts/Gabarito-SemiBold.ttf"),
        include_bytes!("../assets/fonts/Gabarito-ExtraBold.ttf"),
        include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf"),
        include_bytes!("../assets/fonts/InstrumentSans-Medium.ttf"),
        include_bytes!("../assets/fonts/InstrumentSans-SemiBold.ttf"),
    ]
}
