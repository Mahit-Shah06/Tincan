#[cfg(target_os = "android")]
mod android;
mod app;
mod assets;
mod card;
mod clock;
mod cord;
mod crop;
mod gaze;
mod glide;
mod hunt;
mod input;
#[cfg(target_os = "linux")]
mod keys;
mod linen;
mod links;
#[cfg(target_os = "linux")]
mod login;
mod mention;
mod offline;
#[cfg(windows)]
mod over;
mod pane;
#[cfg(windows)]
mod pc;
mod peek;
mod people;
#[cfg(target_os = "linux")]
mod perch;
mod photo;
mod reel;
mod screen;
mod sheet;
mod shelf;
mod side;
#[cfg(windows)]
mod small;
mod smile;
mod sticker;
mod stitch;
mod swipe;
mod talk;
mod theme;
mod ui;
mod unfold;
mod writing;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, Bounds, Pixels, Size, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size,
};
use std::path::PathBuf;
use tincan_core::{Event, Handle};

#[cfg(not(target_os = "android"))]
static AGAIN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(not(target_os = "android"))]
pub fn run() -> anyhow::Result<()> {
    use anyhow::Context as _;

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,tincan=info")).init();
    let home = match std::env::var_os("TINCAN_HOME") {
        Some(home) => PathBuf::from(home),
        None => {
            let folders = directories::ProjectDirs::from("", "", "tincan");
            folders.context("There is no home folder to keep data in.")?.data_dir().into()
        }
    };
    #[cfg(target_os = "linux")]
    if keys::is_told_elsewhere(&home) {
        return Ok(());
    }
    #[cfg(windows)]
    let (news, heard) = futures::channel::mpsc::unbounded();
    #[cfg(windows)]
    if !pc::is_first(&home, news.clone()) {
        return Ok(());
    }
    let downloads = directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(PathBuf::from));
    let first = tincan_core::Saved {
        name: whoami::realname().or_else(|_| whoami::username()).unwrap_or_else(|_| "Me".into()),
        downloads: downloads.unwrap_or_else(|| home.join("downloads")),
        ..Default::default()
    };
    let (handle, events) = Handle::start(home.clone(), first)?;
    gpui_platform::application().with_assets(assets::Assets).run(move |cx| {
        start(
            home,
            handle,
            events,
            #[cfg(windows)]
            (news, heard),
            cx,
        );
    });
    match AGAIN.get() {
        Some(program) => start_again(program),
        None => Ok(()),
    }
}

#[cfg(unix)]
#[cfg(not(target_os = "android"))]
fn start_again(program: &std::path::Path) -> anyhow::Result<()> {
    Err(std::os::unix::process::CommandExt::exec(&mut std::process::Command::new(program)).into())
}

#[cfg(windows)]
fn start_again(program: &std::path::Path) -> anyhow::Result<()> {
    std::process::Command::new(program).arg(pc::AGAIN).spawn()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_again(root: gpui::Entity<app::Root>, cx: &mut App) {
    let opened = cx.open_window(window_options(cx), move |window, cx| {
        root.update(cx, |root, cx| root.attach(window, cx));
        root
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opened.await {
            log::error!("no window: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

fn start(
    home: PathBuf,
    handle: Handle,
    events: UnboundedReceiver<Event>,
    #[cfg(windows)] (news, heard): (futures::channel::mpsc::UnboundedSender<pc::News>, UnboundedReceiver<pc::News>),
    cx: &mut App,
) {
    cx.set_app_identity("io.github.spreadsheets600.tincan", "Tincan");
    if let Err(error) = cx.text_system().add_fonts(assets::fonts().map(Into::into).into()) {
        log::error!("loading fonts: {error}");
    }
    input::bind_keys(cx);
    sheet::bind_keys(cx);
    let options = window_options(cx);
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            app::Root::new(
                home,
                handle,
                events,
                #[cfg(windows)]
                pc::Pc::new(news, heard, window, cx),
                window,
                cx,
            )
        })
    })
    .detach_and_log_err(cx);
    #[cfg(target_os = "linux")]
    cx.set_quit_mode(gpui::QuitMode::Explicit);
    #[cfg(not(target_os = "linux"))]
    cx.on_window_closed(|cx, _| {
        if !cx.windows().iter().any(|window| window.downcast::<app::Root>().is_some()) {
            cx.quit();
        }
    })
    .detach();
    cx.activate(true);
}

fn window_options(cx: &App) -> WindowOptions {
    let bounds =
        (!cfg!(target_os = "android")).then(|| WindowBounds::Windowed(Bounds::centered(None, first_size(), cx)));
    WindowOptions {
        window_bounds: bounds,
        #[cfg(windows)]
        show: !pc::starts_hidden(),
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
    }
}

fn first_size() -> Size<Pixels> {
    let asked = std::env::var("TINCAN_SIZE").ok().and_then(|text| {
        let (width, height) = text.split_once('x')?;
        Some(size(px(width.parse().ok()?), px(height.parse().ok()?)))
    });
    asked.unwrap_or(size(px(1120.), px(780.)))
}
