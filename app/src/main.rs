#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod can;
mod cord;
mod input;
mod people;
mod screen;
mod sheet;
mod shelf;
mod talk;
mod theme;
mod ui;

use anyhow::{Context as _, Result};
use gpui::{
    Bounds, Pixels, Size, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size,
};
use std::path::PathBuf;
use tincan_core::{Handle, Saved};

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,tincan=info")).init();
    let home = match std::env::var_os("TINCAN_HOME") {
        Some(home) => PathBuf::from(home),
        None => {
            let folders = directories::ProjectDirs::from("", "", "tincan");
            folders.context("There is no home folder to keep data in.")?.data_dir().into()
        }
    };
    let downloads = directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(PathBuf::from));
    let first = Saved {
        name: whoami::realname().or_else(|_| whoami::username()).unwrap_or_else(|_| "Me".into()),
        downloads: downloads.unwrap_or_else(|| home.join("downloads")),
        ..Saved::default()
    };
    let (handle, events) = Handle::start(home, first)?;
    gpui_platform::application().with_assets(assets::Assets).run(move |cx| {
        if let Err(error) = cx.text_system().add_fonts(assets::fonts().map(Into::into).into()) {
            log::error!("loading fonts: {error}");
        }
        theme::follow_system(cx);
        input::bind_keys(cx);
        sheet::bind_keys(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, first_size(), cx))),
            window_min_size: Some(size(px(380.), px(560.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Tincan".into()),
                appears_transparent: ui::wants_own_frame(),
                ..Default::default()
            }),
            window_decorations: ui::wants_own_frame().then_some(WindowDecorations::Client),
            app_id: Some("tincan".into()),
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
    });
    Ok(())
}

fn first_size() -> Size<Pixels> {
    let asked = std::env::var("TINCAN_SIZE").ok().and_then(|text| {
        let (width, height) = text.split_once('x')?;
        Some(size(px(width.parse().ok()?), px(height.parse().ok()?)))
    });
    asked.unwrap_or(size(px(1120.), px(780.)))
}
