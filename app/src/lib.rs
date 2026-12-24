#[cfg(target_os = "android")]
mod android;
mod app;
mod assets;
mod card;
mod clock;
mod cord;
mod input;
mod linen;
mod people;
mod photo;
mod screen;
mod sheet;
mod shelf;
mod side;
mod stitch;
mod talk;
mod theme;
mod ui;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, Bounds, Pixels, Size, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size,
};
use tincan_core::{Event, Handle};

#[cfg(not(target_os = "android"))]
pub fn run() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use std::path::PathBuf;

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,tincan=info")).init();
    let home = match std::env::var_os("TINCAN_HOME") {
        Some(home) => PathBuf::from(home),
        None => {
            let folders = directories::ProjectDirs::from("", "", "tincan");
            folders.context("There is no home folder to keep data in.")?.data_dir().into()
        }
    };
    let downloads = directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(PathBuf::from));
    let first = tincan_core::Saved {
        name: whoami::realname().or_else(|_| whoami::username()).unwrap_or_else(|_| "Me".into()),
        downloads: downloads.unwrap_or_else(|| home.join("downloads")),
        ..Default::default()
    };
    let (handle, events) = Handle::start(home, first)?;
    gpui_platform::application().with_assets(assets::Assets).run(move |cx| start(handle, events, cx));
    Ok(())
}

fn start(handle: Handle, events: UnboundedReceiver<Event>, cx: &mut App) {
    if let Err(error) = cx.text_system().add_fonts(assets::fonts().map(Into::into).into()) {
        log::error!("loading fonts: {error}");
    }
    input::bind_keys(cx);
    sheet::bind_keys(cx);
    let bounds =
        (!cfg!(target_os = "android")).then(|| WindowBounds::Windowed(Bounds::centered(None, first_size(), cx)));
    let options = WindowOptions {
        window_bounds: bounds,
        window_min_size: Some(size(px(380.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Tincan".into()),
            appears_transparent: ui::wants_own_frame(),
            ..Default::default()
        }),
        window_decorations: ui::wants_own_frame().then_some(WindowDecorations::Client),
        app_id: Some("tincan".into()),
        #[cfg(target_os = "linux")]
        icon: image::load_from_memory(include_bytes!("../../assets/icon.png")).ok().map(|icon| icon.to_rgba8().into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| cx.new(|cx| app::Root::new(handle, events, window, cx)))
        .detach_and_log_err(cx);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    cx.activate(true);
}

fn first_size() -> Size<Pixels> {
    let asked = std::env::var("TINCAN_SIZE").ok().and_then(|text| {
        let (width, height) = text.split_once('x')?;
        Some(size(px(width.parse().ok()?), px(height.parse().ok()?)))
    });
    asked.unwrap_or(size(px(1120.), px(780.)))
}
