use crate::app::Root;
use crate::small::Small;
use crate::ui::*;
use anyhow::{Context as _, Result};
use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender},
};
use gpui::{prelude::*, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::{Arc, Mutex},
    thread::{self, Thread},
    time::Duration,
};
use tincan_core::{Command, Play};
use tray_icon::{
    Icon, MouseButton as Button, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, RECT, WAIT_OBJECT_0},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_LOOP, SND_NODEFAULT},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW},
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetShellWindow,
                GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, LWA_ALPHA, SW_HIDE, SW_SHOW,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes,
                SetWindowLongPtrW, SetWindowPos, ShowWindowAsync, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use windows_registry::CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Tincan";
const HIDDEN: &str = "--hidden";
const LOOKS_AGAIN: Duration = Duration::from_millis(10);
const LETS_GO: Duration = Duration::from_millis(200);
const ESCAPE: u16 = 0x1B;
const EITHER_SIDE: std::ops::RangeInclusive<u16> = 0x10..=0x12;

pub enum News {
    Open,
    Quit,
    Key(u16, bool),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Does {
    Talk,
    Mute,
    Deafen,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Nothing,
    For([Option<u16>; 3]),
    Any,
}

pub struct Pc {
    look: Arc<Mutex<Look>>,
    watcher: Thread,
    pub picking: Option<Does>,
    letting_go: Task<()>,
    minding: Option<Task<()>>,
    small: Option<Task<Result<WindowHandle<Small>>>>,
    is_ringing: bool,
    _tray: Option<TrayIcon>,
}

pub fn is_first(home: &Path, news: UnboundedSender<News>) -> bool {
    let mut name = DefaultHasher::new();
    home.hash(&mut name);
    let name = HSTRING::from(format!("tincan-{:x}", name.finish()));
    let Ok(called) = (unsafe { CreateEventW(None, false, false, &name) }) else { return true };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY).ok();
            SetEvent(called).ok();
        }
        return false;
    }
    let called = called.0 as usize;
    thread::spawn(move || {
        while unsafe { WaitForSingleObject(HANDLE(called as *mut _), INFINITE) } == WAIT_OBJECT_0 {
            if news.unbounded_send(News::Open).is_err() {
                return;
            }
        }
    });
    true
}

pub fn starts_hidden() -> bool {
    std::env::args().any(|word| word == HIDDEN)
}

fn starts_with_computer() -> bool {
    CURRENT_USER.open(RUN).and_then(|key| key.get_string(NAME)).is_ok()
}

fn start_with_computer(on: bool) -> Result<()> {
    let key = CURRENT_USER.create(RUN)?;
    if !on {
        return Ok(key.remove_value(NAME)?);
    }
    let program = std::env::current_exe()?;
    Ok(key.set_string(NAME, format!("\"{}\" {HIDDEN}", program.display()))?)
}

fn tray(news: UnboundedSender<News>) -> Result<TrayIcon> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))?;
    let icon = icon.resize_exact(32, 32, image::imageops::FilterType::Triangle).into_rgba8();
    let icon = Icon::from_rgba(icon.into_raw(), 32, 32)?;
    let menu = Menu::new();
    menu.append_items(&[
        &MenuItem::with_id("open", "Open Tincan", true, None),
        &MenuItem::with_id("quit", "Quit", true, None),
    ])?;
    let chosen = news.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        chosen.unbounded_send(if event.id == "quit" { News::Quit } else { News::Open }).ok();
    })));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click { button: Button::Left, button_state: MouseButtonState::Up, .. } = event {
            news.unbounded_send(News::Open).ok();
        }
    }));
    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false);
    Ok(tray.with_tooltip(NAME).with_icon(icon).build()?)
}

fn watch(look: &Mutex<Look>, news: &UnboundedSender<News>) {
    let mut down = HashSet::new();
    loop {
        let looks_for = *look.lock().unwrap();
        let keys: Vec<u16> = match looks_for {
            Look::Nothing => {
                down.clear();
                thread::park();
                continue;
            }
            Look::For(keys) => keys.into_iter().flatten().collect(),
            Look::Any => (4..255).filter(|key| *key != ESCAPE && !EITHER_SIDE.contains(key)).collect(),
        };
        for key in keys {
            let is_down = unsafe { GetAsyncKeyState(key.into()) } < 0;
            if is_down == down.contains(&key) {
                continue;
            }
            if is_down {
                down.insert(key)
            } else {
                down.remove(&key)
            };
            if news.unbounded_send(News::Key(key, is_down)).is_err() {
                return;
            }
        }
        thread::sleep(LOOKS_AGAIN);
    }
}

fn key_name(key: u16) -> String {
    match key {
        4 => return "Middle mouse button".into(),
        5 => return "Mouse button 4".into(),
        6 => return "Mouse button 5".into(),
        _ => {}
    }
    let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) };
    let is_extended = u32::from(scan > 0xFF);
    let mut name = [0; 64];
    let length = unsafe { GetKeyNameTextW(((scan & 0xFF) << 16 | is_extended << 24) as i32, &mut name) };
    match length {
        1.. => String::from_utf16_lossy(&name[..length as usize]),
        _ => format!("Key {key}"),
    }
}

fn is_covered_by_a_game() -> bool {
    let front = unsafe { GetForegroundWindow() };
    let (mut owner, mut desktop) = (0, 0);
    let has_frame = unsafe {
        GetWindowThreadProcessId(front, Some(&mut owner));
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut desktop));
        GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    };
    if has_frame || [0, desktop, std::process::id()].contains(&owner) {
        return false;
    }
    let mut window = RECT::default();
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let is_known = unsafe {
        let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
        GetWindowRect(front, &mut window).is_ok() && GetMonitorInfoW(monitor, &mut about).as_bool()
    };
    let screen = about.rcMonitor;
    let covers_corner = window.left <= screen.left && window.top <= screen.top;
    is_known && covers_corner && window.right >= screen.right && window.bottom >= screen.bottom
}

fn ring(on: bool) {
    let (sound, how) = match on {
        true => (w!("Notification.Looping.Call"), SND_ALIAS | SND_ASYNC | SND_LOOP | SND_NODEFAULT),
        false => (PCWSTR::null(), SND_FLAGS(0)),
    };
    unsafe { PlaySoundW(sound, None, how) }.ok().ok();
}

pub fn chime() {
    let how = SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
    unsafe { PlaySoundW(w!("Notification.IM"), None, how) }.ok().ok();
}

fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn hide(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe { ShowWindowAsync(hwnd, SW_HIDE) }.ok().ok();
    }
}

pub fn show(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe { ShowWindowAsync(hwnd, SW_SHOW) }.ok().ok();
    }
    window.activate_window();
}

fn float_over_games(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    let through = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    let stays = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !(WS_CAPTION.0 as isize) | WS_POPUP.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        SetWindowPos(hwnd, None, 0, 0, 0, 0, stays).ok();
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | through.0 as isize);
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).ok();
    }
}

impl Pc {
    pub fn new(
        news: UnboundedSender<News>,
        mut heard: UnboundedReceiver<News>,
        window: &Window,
        cx: &mut Context<Root>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(news) = heard.next().await {
                if this.update_in(cx, |root, window, cx| root.learn(news, window, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        let look = Arc::new(Mutex::new(Look::Nothing));
        let (looks, tells) = (look.clone(), news.clone());
        let tray = tray(news).inspect_err(|error| log::error!("no icon by the clock: {error:#}")).ok();
        Self {
            look,
            watcher: thread::spawn(move || watch(&looks, &tells)).thread().clone(),
            picking: None,
            letting_go: Task::ready(()),
            minding: None,
            small: None,
            is_ringing: false,
            _tray: tray,
        }
    }
}

impl Root {
    fn learn(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Open => show(window),
            News::Quit => cx.quit(),
            News::Key(key, true) if self.pc.picking.is_some() => self.pick(key, cx),
            News::Key(key, down) => self.pressed(key, down, cx),
        }
    }

    fn pick(&mut self, key: u16, cx: &mut Context<Self>) {
        let Some(does) = self.pc.picking.take() else { return };
        self.change_play(|play| {
            for other in [&mut play.talk, &mut play.mute, &mut play.deafen] {
                other.take_if(|other| *other == key);
            }
            play.push |= does == Does::Talk;
            *key_for(play, does) = Some(key);
        });
        cx.notify();
    }

    fn change_play(&mut self, change: impl FnOnce(&mut Play)) {
        let play = &mut self.people.saved.play;
        change(play);
        play.push &= play.talk.is_some();
        self.handle.tell(Command::Play(play.clone()));
        self.watch_keys();
    }

    fn pressed(&mut self, key: u16, down: bool, cx: &mut Context<Self>) {
        let play = &self.people.saved.play;
        if play.push && play.talk == Some(key) {
            if down {
                self.pc.letting_go = Task::ready(());
                return self.handle.tell(Command::Hold(false));
            }
            self.pc.letting_go = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LETS_GO).await;
                this.update(cx, |root, _| root.handle.tell(Command::Hold(true))).ok();
            });
        } else if down && play.mute == Some(key) {
            self.toggle_mute(cx);
        } else if down && play.deafen == Some(key) {
            self.toggle_deaf(cx);
        }
    }

    pub fn watch_keys(&mut self) {
        let play = &self.people.saved.play;
        let look = match (self.pc.picking, self.people.on_call) {
            (Some(_), _) => Look::Any,
            (_, Some(_)) => Look::For([play.talk.filter(|_| play.push), play.mute, play.deafen]),
            _ => Look::Nothing,
        };
        let before = std::mem::replace(&mut *self.pc.look.lock().unwrap(), look);
        if before != look {
            self.pc.watcher.unpark();
        }
    }

    pub fn keep_up(&mut self, cx: &mut Context<Self>) {
        self.watch_keys();
        let rings = self.people.ringing().is_some() && !self.is_busy();
        if std::mem::replace(&mut self.pc.is_ringing, rings) != rings {
            ring(rings);
        }
        match (self.people.on_call.is_some(), self.pc.minding.is_some()) {
            (true, false) => {
                self.pc.minding = Some(cx.spawn(async move |this, cx| {
                    while this.update(cx, |root, cx| root.mind_the_game(cx)).is_ok() {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                    }
                }));
            }
            (false, true) => {
                self.pc.minding = None;
                self.mind_the_game(cx);
            }
            _ => {}
        }
    }

    fn mind_the_game(&mut self, cx: &mut Context<Self>) {
        let place = self.people.on_call.filter(|_| !self.people.saved.play.bare && is_covered_by_a_game());
        match (place, self.pc.small.is_some()) {
            (Some(place), false) => {
                let (root, voices) = (cx.entity(), self.voices(place));
                let options = Small::options();
                self.pc.small = Some(cx.open_window(options, |window, cx| {
                    float_over_games(window);
                    cx.new(|cx| Small::new(root, voices, cx))
                }));
            }
            (None, true) => {
                let small = self.pc.small.take();
                cx.spawn(async move |_, cx| match small?.await {
                    Ok(small) => small.update(cx, |_, window, _| window.remove_window()).ok(),
                    Err(error) => {
                        log::error!("no small window: {error:#}");
                        None
                    }
                })
                .detach();
            }
            _ => {}
        }
    }

    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.people.saved.play.closes || self.pc._tray.is_none() {
            return true;
        }
        hide(window);
        if !self.people.saved.play.told {
            self.change_play(|play| play.told = true);
            cx.show_system_notification(SystemNotification {
                tag: "hidden".into(),
                title: "Tincan keeps running".into(),
                body: "Friends still reach you. Open or quit it with the icon by the clock.".into(),
                actions: Vec::new(),
            });
        }
        false
    }

    pub fn play(&self, cx: &mut Context<Self>) -> Div {
        let play = &self.people.saved.play;
        let push = switch("push", "Push to talk", play.push, cx).on_click(cx.listener(|root, _, _, cx| {
            let play = &root.people.saved.play;
            if play.push || play.talk.is_some() {
                root.change_play(|play| play.push = !play.push);
            } else {
                root.pick_for(Does::Talk);
            }
            cx.notify();
        }));
        let small = switch("small", "Show who talks over games", !play.bare, cx)
            .on_click(cx.listener(|root, _, _, _| root.change_play(|play| play.bare = !play.bare)));
        let text = "A small list in the corner while a game fills the screen. Clicks go through it. A game that takes the screen for itself hides it: choose borderless in its settings.";
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(row(about("Push to talk", "Others hear you only while you hold a key.", cx), push))
            .child(self.key_row(Does::Talk, "Key to talk", play.talk, cx))
            .child(self.key_row(Does::Mute, "Key to mute yourself", play.mute, cx))
            .child(self.key_row(Does::Deafen, "Key to hear nobody", play.deafen, cx))
            .child(row(about("Show who talks over games", text, cx), small))
    }

    fn key_row(&self, does: Does, heading: &'static str, key: Option<u16>, cx: &mut Context<Self>) -> Div {
        let picking = self.pc.picking == Some(does);
        let label = match key {
            _ if picking => "Press a key".into(),
            Some(key) => key_name(key),
            None => "Choose".into(),
        };
        let choose = button(heading, label, if picking { Tone::Thread } else { Tone::Quiet }, cx).on_click(
            cx.listener(move |root, _, _, cx| {
                root.pick_for(does);
                cx.notify();
            }),
        );
        let forget = key.map(|_| {
            icon_button(("forget", does as usize), "x", "Use no key", cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    root.change_play(|play| *key_for(play, does) = None);
                    cx.notify();
                },
            ))
        });
        let text = "Works inside a game too. Mouse buttons on the side are fine.";
        row(about(heading, text, cx), div().flex().flex_none().items_center().children(forget).child(choose))
    }

    fn pick_for(&mut self, does: Does) {
        self.pc.picking = Some(does);
        self.watch_keys();
    }

    pub fn staying(&self, cx: &mut Context<Self>) -> Div {
        let stays = !self.people.saved.play.closes;
        let starts = starts_with_computer();
        let stay = switch("stays", "Keep running when closed", stays, cx).on_click(cx.listener(|root, _, _, cx| {
            root.change_play(|play| play.closes = !play.closes);
            cx.notify();
        }));
        let start =
            switch("starts", "Start with the computer", starts, cx).on_click(cx.listener(move |root, _, _, cx| {
                if let Err(error) = start_with_computer(!starts).context("Windows does not allow it") {
                    root.say(format!("{error:#}"), cx);
                }
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(row(
                about("Keep running when closed", "Friends still reach you. The icon by the clock opens it.", cx),
                stay,
            ))
            .child(row(about("Start with the computer", "Without opening its window.", cx), start))
    }
}

fn key_for(play: &mut Play, does: Does) -> &mut Option<u16> {
    match does {
        Does::Talk => &mut play.talk,
        Does::Mute => &mut play.mute,
        Does::Deafen => &mut play.deafen,
    }
}
