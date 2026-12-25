use crate::people::{Face, People};
use anyhow::{Context as _, Result, anyhow};
use futures::channel::mpsc::UnboundedReceiver;
use gpui::Application;
use gpui_mobile::{StatusBarContentStyle, SystemChromeStyle, android::jni as mobile, packages::path_provider};
use jni::objects::JValue;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use tincan_core::{Event, Handle, Saved};

const PHONE: &str = "io.github.spreadsheets600.tincan.Phone";
const DOWNLOADS: &str = "/sdcard/Download/Tincan";

static TOLD: Mutex<String> = Mutex::new(String::new());

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("tincan"),
    );
    mobile::install_panic_hook();
    mobile::init_platform(&app);
    let Some(platform) = mobile::shared_platform() else {
        return log::error!("no Android platform to run on");
    };
    let (home, handle, events) = match open() {
        Ok(opened) => opened,
        Err(error) => return log::error!("could not open storage: {error:#}"),
    };
    Application::with_platform(platform.into_rc())
        .with_assets(crate::assets::Assets)
        .run(move |cx| crate::start(home, handle, events, cx));
    unsafe { _exit(0) }
}

unsafe extern "C" {
    fn _exit(status: std::ffi::c_int) -> !;
}

fn open() -> Result<(PathBuf, Handle, UnboundedReceiver<Event>)> {
    let home = path_provider::support_directory().map_err(|error| anyhow!(error)).context("no folder for data")?;
    let name = ask("start", "").filter(|name| !name.is_empty()).unwrap_or("Phone".into());
    show(&[DOWNLOADS.into()]);
    let first = Saved { name, downloads: DOWNLOADS.into(), ..Saved::default() };
    let (handle, events) = Handle::start(home.clone(), first)?;
    Ok((home, handle, events))
}

pub fn system_bars(dark: bool) {
    let signs = if dark { StatusBarContentStyle::Light } else { StatusBarContentStyle::Dark };
    let style = SystemChromeStyle { status_bar_style: signs, ..Default::default() };
    gpui_mobile::set_system_chrome_with_navigation_bar_style(&style, signs);
}

pub fn may_record() -> bool {
    ask("record", "").is_some_and(|answer| answer == "yes")
}

pub fn notify(tag: &str, title: &str, body: &str) {
    ask("notify", &format!("{tag}\n{title}\n{body}"));
}

pub fn show(paths: &[PathBuf]) {
    let paths: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
    ask("show", &paths.join("\n"));
}

pub fn open_file(path: &Path) {
    ask("file", &path.to_string_lossy());
}

pub fn install(package: &Path) {
    ask("install", &package.to_string_lossy());
}

pub fn open_link(url: &str) {
    ask("open", url);
}

pub fn turn(filling: bool) {
    ask("turn", if filling { "wide" } else { "" });
}

pub fn stay_with(people: &People, watching: bool) {
    let open: Vec<_> = people.faces().into_iter().filter(Face::is_open).map(|face| face.name).collect();
    let call = if people.on_call.is_some() { "call" } else { "" };
    let watching = if watching { "watching" } else { "" };
    let now = format!("{call}\n{watching}\n{}", open.join(", "));
    let mut told = TOLD.lock().unwrap();
    if *told != now {
        ask("stay", &now);
        *told = now;
    }
}

fn ask(method: &str, message: &str) -> Option<String> {
    let answer = mobile::with_env(|env| {
        let phone = mobile::find_app_class(env, PHONE)?;
        let activity = mobile::activity(env)?;
        let method = env.new_string(method).map_err(|error| error.to_string())?;
        let message = env.new_string(message).map_err(|error| error.to_string())?;
        let answer = env
            .call_static_method(
                &phone,
                jni::jni_str!("ask"),
                jni::jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&activity), JValue::Object(&method), JValue::Object(&message)],
            )
            .and_then(|answer| answer.l())
            .map_err(|error| {
                env.exception_describe();
                env.exception_clear();
                error.to_string()
            })?;
        Ok(mobile::get_string(env, &answer))
    });
    answer.inspect_err(|error| log::warn!("the phone did not {method}: {error}")).ok()
}
