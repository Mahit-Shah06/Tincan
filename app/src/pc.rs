use crate::app::Root;
use crate::over::Over;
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
    cell::Cell,
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    thread::{self, Thread},
    time::{Duration, Instant},
};
use tincan_core::{Command, Cue, Place, Play, Shortcut, What};
use tray_icon::{
    Icon, MouseButton as Button, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use windows::{
    Win32::{
        Foundation::{
            COLORREF, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0,
            WPARAM,
        },
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_LOOP, SND_NODEFAULT},
        System::Threading::{CreateEventW, GetCurrentThreadId, INFINITE, SetEvent, WaitForSingleObject},
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetKeyNameTextW, HOT_KEY_MODIFIERS, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL,
                MOD_NOREPEAT, MOD_SHIFT, MapVirtualKeyW, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetMessageW,
                GetShellWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, LWA_ALPHA, MSG,
                PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SW_HIDE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE,
                SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
                SetWindowPos, ShowWindowAsync, WM_APP, WM_HOTKEY, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE,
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
pub const AGAIN: &str = "--again";
const LETS_END: Duration = Duration::from_secs(20);
const LOOKS_AGAIN: Duration = Duration::from_millis(10);
const LETS_GO: Duration = Duration::from_millis(200);
const LOOKS_FOR_END: Duration = Duration::from_millis(100);
const ESCAPE: u16 = 0x1B;
const EITHER_SIDE: std::ops::RangeInclusive<u16> = SHIFT..=ALT;
const ONE_SIDE: std::ops::RangeInclusive<u16> = 0xA0..=0xA5;
const WINDOWS_KEYS: [u16; 2] = [0x5B, 0x5C];
const SHIFT: u16 = 0x10;
const CONTROL: u16 = 0x11;
const ALT: u16 = 0x12;
const LAST_MOUSE_BUTTON: u16 = 6;
const LISTEN_FOR: u32 = WM_APP;
const CORNER: i32 = 16;
const BOTTOM: i32 = 1 << 20;
const STAYS_IN_SIGHT: i32 = 60;

pub enum News {
    Open,
    Quit,
    Key(u16, bool),
    Chat,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Does {
    Talk,
    Mute,
    Deafen,
    Chat,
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
    ears: u32,
    listening: Option<Shortcut>,
    pub game: Option<HWND>,
    small: Option<Float<Small>>,
    over: Option<Float<Over>>,
    staying: Task<()>,
    pub chatting: Option<Place>,
    _minding: Task<()>,
    is_ringing: bool,
    _tray: Option<TrayIcon>,
}

pub fn is_first(home: &Path, news: UnboundedSender<News>) -> bool {
    let mut name = DefaultHasher::new();
    home.hash(&mut name);
    let name = HSTRING::from(format!("tincan-{:x}", name.finish()));
    let patience = Instant::now() + LETS_END;
    let called = loop {
        let Ok(called) = (unsafe { CreateEventW(None, false, false, &name) }) else { return true };
        let runs_already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if !runs_already {
            break called;
        }
        if was_given(AGAIN) && Instant::now() < patience {
            unsafe { CloseHandle(called).ok() };
            thread::sleep(LOOKS_FOR_END);
            continue;
        }
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY).ok();
            SetEvent(called).ok();
        }
        return false;
    };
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
    was_given(HIDDEN)
}

fn was_given(word: &str) -> bool {
    std::env::args().any(|given| given == word)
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
            let is_down = is_down(key);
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

fn listen(news: &UnboundedSender<News>, ears: &mpsc::Sender<u32>) {
    let mut message = MSG::default();
    unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) }.ok().ok();
    ears.send(unsafe { GetCurrentThreadId() }).ok();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_HOTKEY if news.unbounded_send(News::Chat).is_err() => return,
            LISTEN_FOR => {
                unsafe { UnregisterHotKey(None, 1) }.ok();
                let (key, with) = (message.wParam.0 as u32, HOT_KEY_MODIFIERS(message.lParam.0 as u32));
                if key != 0
                    && let Err(error) = unsafe { RegisterHotKey(None, 1, with | MOD_NOREPEAT, key) }
                {
                    log::warn!("another program has the shortcut: {error}");
                }
            }
            _ => {}
        }
    }
}

fn is_down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key.into()) < 0 }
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

fn shortcut_name(shortcut: Shortcut) -> String {
    let keys: Vec<_> = held_with(shortcut).chain([shortcut.key]).map(key_name).collect();
    keys.join(" + ")
}

fn held_with(Shortcut { shift, control, alt, .. }: Shortcut) -> impl Iterator<Item = u16> {
    let with = [(control, CONTROL), (alt, ALT), (shift, SHIFT)];
    with.into_iter().filter(|(held, _)| *held).map(|(_, key)| key)
}

fn is_held(shortcut: Shortcut) -> bool {
    held_with(shortcut).all(is_down)
}

fn screen_of(window: HWND) -> Option<RECT> {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let is_known = unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut about).as_bool()
    };
    is_known.then_some(about.rcMonitor)
}

fn sides(window: HWND) -> Option<RECT> {
    let mut sides = RECT::default();
    unsafe { GetWindowRect(window, &mut sides) }.ok()?;
    Some(sides)
}

fn is_game(front: HWND) -> bool {
    let (mut owner, mut desktop) = (0, 0);
    let has_frame = unsafe {
        GetWindowThreadProcessId(front, Some(&mut owner));
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut desktop));
        GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    };
    if has_frame || [0, desktop, std::process::id()].contains(&owner) {
        return false;
    }
    let (Some(window), Some(screen)) = (sides(front), screen_of(front)) else { return false };
    let covers_corner = window.left <= screen.left && window.top <= screen.top;
    covers_corner && window.right >= screen.right && window.bottom >= screen.bottom
}

fn ring(on: bool) {
    let (sound, how) = match on {
        true => (w!("Notification.Looping.Call"), SND_ALIAS | SND_ASYNC | SND_LOOP | SND_NODEFAULT),
        false => (PCWSTR::null(), SND_FLAGS(0)),
    };
    unsafe { PlaySoundW(sound, None, how) }.ok().ok();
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

struct Float<V> {
    hwnd: Rc<Cell<HWND>>,
    window: Task<Result<WindowHandle<V>>>,
}

impl<V: Render> Float<V> {
    fn open(
        options: WindowOptions,
        over: HWND,
        (at, first): (Option<(i32, i32)>, (i32, i32)),
        cx: &mut Context<Root>,
        build: impl FnOnce(HWND, &mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        let known = Rc::<Cell<HWND>>::default();
        let tell = known.clone();
        let window = cx.open_window(options, move |window, cx| {
            let hwnd = hwnd(window).unwrap_or_default();
            tell.set(hwnd);
            put(hwnd, over, at, first);
            build(hwnd, window, cx)
        });
        Self { hwnd: known, window }
    }

    fn place(&self) -> Option<(i32, i32)> {
        let (window, screen) = (sides(self.hwnd.get())?, screen_of(self.hwnd.get())?);
        Some((window.left - screen.left, window.top - screen.top))
    }

    async fn close(self, cx: &mut AsyncApp) {
        let closed = self.window.await.and_then(|window| window.update(cx, |_, window, _| window.remove_window()));
        if let Err(error) = closed {
            log::error!("a window over the game: {error:#}");
        }
    }
}

fn put(hwnd: HWND, over: HWND, at: Option<(i32, i32)>, first: (i32, i32)) {
    let (Some(screen), Some(window)) = (screen_of(over), sides(hwnd)) else { return };
    let whole = (window.right - window.left + CORNER, window.bottom - window.top + CORNER);
    let ((left, top), (wide, tall)) = at.map_or((first, whole), |at| (at, (STAYS_IN_SIGHT, STAYS_IN_SIGHT)));
    let left = (screen.left + left).min(screen.right - wide).max(screen.left);
    let top = (screen.top + top).min(screen.bottom - tall).max(screen.top);
    let how = SWP_FRAMECHANGED | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !(WS_CAPTION.0 as isize) | WS_POPUP.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        SetWindowPos(hwnd, None, left, top, 0, 0, how).ok();
    }
}

fn let_clicks_through(hwnd: HWND, on: bool) {
    let (stays, through) = ((WS_EX_LAYERED | WS_EX_NOACTIVATE).0 as isize, WS_EX_TRANSPARENT.0 as isize);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !through | stays;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if on { style | through } else { style });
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
        let (looks, tells, calls) = (look.clone(), news.clone(), news.clone());
        let (ears, found) = mpsc::channel();
        thread::spawn(move || listen(&calls, &ears));
        let minding = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |root, cx| root.mind_the_game(cx)).is_err() {
                    return;
                }
            }
        });
        let tray = tray(news).inspect_err(|error| log::error!("no icon by the clock: {error:#}")).ok();
        Self {
            look,
            watcher: thread::spawn(move || watch(&looks, &tells)).thread().clone(),
            picking: None,
            letting_go: Task::ready(()),
            ears: found.recv().unwrap_or_default(),
            listening: None,
            game: None,
            small: None,
            over: None,
            staying: Task::ready(()),
            chatting: None,
            _minding: minding,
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
            News::Chat if self.pc.over.is_some() => self.shut_chat(true, cx),
            News::Chat => self.open_chat(cx),
            News::Key(key, down) => match self.pc.picking {
                Some(does) if down => self.pick(does, key, cx),
                _ => self.pressed(key, down, cx),
            },
        }
    }

    fn pick(&mut self, does: Does, key: u16, cx: &mut Context<Self>) {
        let no_shortcut = ONE_SIDE.contains(&key) || WINDOWS_KEYS.contains(&key);
        if does != Does::Talk && no_shortcut || does == Does::Chat && key <= LAST_MOUSE_BUTTON {
            return;
        }
        self.pc.picking = None;
        let shortcut = Shortcut { key, shift: is_down(SHIFT), control: is_down(CONTROL), alt: is_down(ALT) };
        self.change_play(|play| {
            for other in [&mut play.mute, &mut play.deafen, &mut play.chat] {
                other.take_if(|other| *other == shortcut || does == Does::Talk && other.key == key);
            }
            match shortcut_for(play, does) {
                Some(slot) => {
                    *slot = Some(shortcut);
                    play.talk.take_if(|talk| *talk == key);
                }
                None => (play.push, play.talk) = (true, Some(key)),
            }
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
            return;
        }
        let shortcuts = [(Does::Mute, play.mute), (Does::Deafen, play.deafen)];
        let shortcuts = shortcuts.into_iter().filter_map(|(does, shortcut)| Some((does, shortcut?)));
        let pressed = shortcuts.filter(|(_, shortcut)| down && shortcut.key == key && is_held(*shortcut));
        let closest = pressed.max_by_key(|(_, shortcut)| held_with(*shortcut).count());
        let is_off = match closest {
            Some((Does::Mute, _)) => {
                self.toggle_mute(cx);
                self.muted
            }
            Some(_) => {
                self.toggle_deaf(cx);
                self.deaf
            }
            None => return,
        };
        self.handle.tell(Command::Chime(if is_off { Cue::Off } else { Cue::On }));
    }

    pub fn watch_keys(&mut self) {
        let play = &self.people.saved.play;
        let look = match (self.pc.picking, self.people.on_call) {
            (Some(_), _) => Look::Any,
            (_, Some(_)) => {
                let [mute, deafen] = [play.mute, play.deafen].map(|shortcut| shortcut.map(|shortcut| shortcut.key));
                Look::For([play.talk.filter(|_| play.push), mute, deafen])
            }
            _ => Look::Nothing,
        };
        let look = if look == Look::For([None; 3]) { Look::Nothing } else { look };
        let before = std::mem::replace(&mut *self.pc.look.lock().unwrap(), look);
        if before != look {
            self.pc.watcher.unpark();
        }
    }

    pub fn keep_up(&mut self) {
        self.watch_keys();
        let rings = self.people.ringing().is_some() && !self.is_busy();
        if std::mem::replace(&mut self.pc.is_ringing, rings) != rings {
            ring(rings);
        }
    }

    fn is_ours(&self, front: HWND) -> bool {
        let small = self.pc.small.as_ref().map(|small| small.hwnd.get());
        let over = self.pc.over.as_ref().map(|over| over.hwnd.get());
        [small, over].contains(&Some(front))
    }

    fn mind_the_game(&mut self, cx: &mut Context<Self>) {
        let front = unsafe { GetForegroundWindow() };
        if !self.is_ours(front) {
            self.pc.game = Some(front).filter(|front| is_game(*front));
        }
        if self.pc.game.is_none() {
            self.shut_chat(false, cx);
        }
        let shortcut = self.people.saved.play.chat.filter(|_| self.pc.game.is_some());
        if std::mem::replace(&mut self.pc.listening, shortcut) != shortcut {
            let (key, with) = shortcut.map_or((0, HOT_KEY_MODIFIERS(0)), |Shortcut { key, shift, control, alt }| {
                let with = [(shift, MOD_SHIFT), (control, MOD_CONTROL), (alt, MOD_ALT)];
                let with = with.into_iter().filter(|(held, _)| *held);
                (key, with.fold(HOT_KEY_MODIFIERS(0), |all, (_, one)| all | one))
            });
            let (key, with) = (WPARAM(key.into()), LPARAM(with.0 as isize));
            unsafe { PostThreadMessageW(self.pc.ears, LISTEN_FOR, key, with) }.ok();
        }
        let game = self.pc.game.filter(|_| !self.people.saved.play.bare);
        match (self.people.on_call.zip(game), self.pc.small.is_some()) {
            (Some((place, game)), false) => {
                let (root, voices, loose) = (cx.entity(), self.voices(place), self.pc.chatting.is_some());
                let at = (self.people.saved.play.voices_at, (CORNER, CORNER));
                self.pc.small = Some(Float::open(Small::options(), game, at, cx, move |hwnd, _, cx| {
                    let_clicks_through(hwnd, !loose);
                    cx.new(|cx| Small::new(root, voices, loose, cx))
                }));
            }
            (None, true) => {
                if let Some(small) = self.pc.small.take() {
                    cx.spawn(async move |_, cx| small.close(cx).await).detach();
                }
            }
            _ => {}
        }
    }

    fn open_chat(&mut self, cx: &mut Context<Self>) {
        self.mind_the_game(cx);
        let latest = self.people.latest();
        let new = latest.first().filter(|place| self.people.unread(**place) > 0).copied();
        let ringing = self.people.ringing().map(|(place, _)| place);
        let place = self.people.on_call.or(ringing).or(new).or(self.page).or(latest.first().copied());
        let (Some(game), Some(place)) = (self.pc.game, place) else { return };
        self.chat_with(place, cx);
        let root = cx.entity();
        let at = (self.people.saved.play.chat_at, (CORNER, BOTTOM));
        self.pc.over = Some(Float::open(Over::options(), game, at, cx, move |hwnd, window, cx| {
            if !unsafe { SetForegroundWindow(hwnd) }.as_bool() {
                window.activate_window();
            }
            cx.new(|cx| Over::new(root, window, cx))
        }));
        if let Some(small) = &self.pc.small {
            let_clicks_through(small.hwnd.get(), false);
        }
        self.pc.staying = cx.spawn(async move |this, cx| {
            let mut came = false;
            loop {
                cx.background_executor().timer(LETS_GO).await;
                let left = this.update(cx, |root, cx| {
                    let is_here = root.is_ours(unsafe { GetForegroundWindow() });
                    let left = came && !is_here;
                    came |= is_here;
                    if left {
                        root.shut_chat(false, cx);
                    }
                    left
                });
                if left.unwrap_or(true) {
                    return;
                }
            }
        });
    }

    pub fn share_game(&self) {
        if let Some(game) = self.pc.game {
            self.handle.tell(Command::Share(Some(What::Game(game.0 as usize as u32))));
        }
    }

    pub fn chat_with(&mut self, place: Place, cx: &mut Context<Self>) {
        self.pc.chatting = Some(place);
        self.people.talk(place).unread = 0;
        cx.notify();
    }

    pub fn shut_chat(&mut self, to_game: bool, cx: &mut Context<Self>) {
        let Some(over) = self.pc.over.take() else { return };
        self.pc.chatting = None;
        let small = self.pc.small.as_ref();
        if let Some(small) = small {
            let_clicks_through(small.hwnd.get(), true);
        }
        let play = &self.people.saved.play;
        let (chat_at, voices_at) = (over.place().or(play.chat_at), small.and_then(Float::place).or(play.voices_at));
        if (chat_at, voices_at) != (play.chat_at, play.voices_at) {
            self.change_play(|play| (play.chat_at, play.voices_at) = (chat_at, voices_at));
        }
        let game = self.pc.game.filter(|_| to_game);
        cx.spawn(async move |_, cx| {
            if let Some(game) = game {
                let since = Instant::now();
                while is_down(ESCAPE) && since.elapsed() < LETS_GO * 2 {
                    cx.background_executor().timer(LOOKS_AGAIN).await;
                }
                unsafe { SetForegroundWindow(game) }.ok().ok();
            }
            over.close(cx).await;
        })
        .detach();
        cx.notify();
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

    pub fn shortcuts(&self, cx: &mut Context<Self>) -> Div {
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
        let text = "A small list while a game fills the screen. Clicks go through it. A game that takes the screen for itself hides it: choose borderless in its settings.";
        let chat = "Opens the chat and the buttons of a call over the game, and closes them again. While it is open, drag it and the voices to where you like them.";
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(row(
                about(
                    "Push to talk",
                    "Others hear you only while you hold a key. The keys work in a call, whichever window you are in.",
                    cx,
                ),
                push,
            ))
            .child(self.key_row(
                Does::Talk,
                "Talk",
                "One key, or a mouse button on the side.",
                play.talk.map(key_name),
                cx,
            ))
            .child(self.key_row(
                Does::Mute,
                "Mute yourself",
                "One key, or several like Ctrl + Shift + M. You hear a short tone.",
                play.mute.map(shortcut_name),
                cx,
            ))
            .child(self.key_row(
                Does::Deafen,
                "Hear nobody",
                "One key, or several. You hear a short tone.",
                play.deafen.map(shortcut_name),
                cx,
            ))
            .child(self.key_row(Does::Chat, "Chat inside games", chat, play.chat.map(shortcut_name), cx))
            .child(row(about("Show who talks over games", text, cx), small))
    }

    fn key_row(
        &self,
        does: Does,
        heading: &'static str,
        text: &'static str,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let picking = self.pc.picking == Some(does);
        let has_key = key.is_some();
        let label = if picking { "Press a key".into() } else { key.unwrap_or("Choose".into()) };
        let choose = button(heading, label, if picking { Tone::Thread } else { Tone::Quiet }, cx).on_click(
            cx.listener(move |root, _, _, cx| {
                root.pick_for(does);
                cx.notify();
            }),
        );
        let forget = has_key.then(|| {
            icon_button(("forget", does as usize), "x", "Use no key", cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    root.change_play(|play| match shortcut_for(play, does) {
                        Some(shortcut) => *shortcut = None,
                        None => play.talk = None,
                    });
                    cx.notify();
                },
            ))
        });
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

fn shortcut_for(play: &mut Play, does: Does) -> Option<&mut Option<Shortcut>> {
    match does {
        Does::Talk => None,
        Does::Mute => Some(&mut play.mute),
        Does::Deafen => Some(&mut play.deafen),
        Does::Chat => Some(&mut play.chat),
    }
}
