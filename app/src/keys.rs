use crate::app::Root;
use crate::theme::palette;
use crate::ui::*;
use anyhow::{Context as _, Result, bail, ensure};
use futures::{StreamExt, channel::mpsc};
use gpui::{prelude::*, *};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process, thread,
    time::Duration,
};
use tincan_core::{Command, Cue};

const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const FOLDER: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";
const PATIENCE: Duration = Duration::from_millis(500);
const LONGEST_WORD: u64 = 16;
const OPEN: &str = "open";
const SHIFTED: [&str; 11] = ["<", ">", "?", ":", "\"", "{", "}", "|", "~", "_", "+"];

#[derive(Clone, Copy, PartialEq)]
pub enum Does {
    Mute,
    Deafen,
}

impl Does {
    const ALL: [Self; 2] = [Self::Mute, Self::Deafen];

    fn word(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Deafen => "deafen",
        }
    }

    fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|does| does.word() == word)
    }

    fn path(self) -> String {
        format!("{FOLDER}/tincan-{}/", self.word())
    }
}

#[derive(Default)]
pub struct Keys {
    gnome: bool,
    chosen: [Option<String>; 2],
    picking: Option<(Does, Subscription)>,
    trouble: Option<String>,
}

pub fn is_told_elsewhere(home: &Path) -> bool {
    let word = std::env::args().nth(1).filter(|word| Does::named(word).is_some());
    let tell = |word: &str| door(home).and_then(|door| Ok(UnixStream::connect(door)?.write_all(word.as_bytes())?));
    let Some(word) = word else { return tell(OPEN).is_ok() };
    if let Err(error) = tell(&word) {
        log::warn!("Tincan does not run: {error:#}");
    }
    true
}

fn door(home: &Path) -> Result<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").context("there is no folder for running programs")?;
    let mut name = DefaultHasher::new();
    home.hash(&mut name);
    Ok(PathBuf::from(folder).join(format!("tincan-{:x}", name.finish())))
}

fn listen(home: &Path) -> Result<mpsc::UnboundedReceiver<Option<Does>>> {
    let door = door(home)?;
    ensure!(UnixStream::connect(&door).is_err(), "another Tincan listens already");
    fs::remove_file(&door).ok();
    let listener = UnixListener::bind(&door)?;
    let (told, hears) = mpsc::unbounded();
    thread::Builder::new().name("shortcuts".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut word = String::new();
            stream.set_read_timeout(Some(PATIENCE)).ok();
            stream.take(LONGEST_WORD).read_to_string(&mut word).ok();
            let does = Does::named(&word);
            if (does.is_some() || word == OPEN) && told.unbounded_send(does).is_err() {
                return;
            }
        }
    })?;
    Ok(hears)
}

fn gsettings(words: &[&str]) -> Result<String> {
    let done = process::Command::new("gsettings").args(words).output()?;
    ensure!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr).trim());
    Ok(String::from_utf8(done.stdout)?.trim().to_owned())
}

fn quoted(text: &str) -> Vec<&str> {
    text.split('\'').skip(1).step_by(2).collect()
}

fn paths() -> Result<Vec<String>> {
    let text = gsettings(&["get", SCHEMA, "custom-keybindings"])?;
    let paths: Vec<_> = quoted(&text).into_iter().map(str::to_owned).collect();
    ensure!(!paths.is_empty() || text.ends_with("[]"), "the shortcuts of GNOME were not understood");
    Ok(paths)
}

fn keep_paths(paths: &[String]) -> Result<()> {
    let paths: Vec<_> = paths.iter().map(|path| format!("'{path}'")).collect();
    gsettings(&["set", SCHEMA, "custom-keybindings", &format!("[{}]", paths.join(", "))]).map(drop)
}

fn place(does: Does) -> String {
    format!("{SCHEMA}.custom-keybinding:{}", does.path())
}

fn chosen(does: Does, paths: &[String]) -> Option<String> {
    let keys = gsettings(&["get", &place(does), "binding"]).ok().filter(|_| paths.contains(&does.path()))?;
    quoted(&keys).first().filter(|keys| !keys.is_empty()).map(|keys| (*keys).to_owned())
}

fn all_chosen() -> Result<[Option<String>; 2]> {
    let paths = paths()?;
    Ok(Does::ALL.map(|does| chosen(does, &paths)))
}

fn in_shell(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn in_settings(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

fn program(does: Does) -> Result<String> {
    let program = match std::env::var_os("APPIMAGE") {
        Some(image) => PathBuf::from(image),
        None => std::env::current_exe()?,
    };
    let program = program.to_str().context("the folder of Tincan has an unusual name")?;
    let run = format!("{} {}", in_shell(program), does.word());
    Ok(match std::env::var("TINCAN_HOME") {
        Ok(home) => format!("env {} {run}", in_shell(&format!("TINCAN_HOME={home}"))),
        Err(_) => run,
    })
}

fn choose(does: Does, keys: Option<&str>) -> Result<()> {
    let mut paths = paths()?;
    let (place, path) = (place(does), does.path());
    let Some(keys) = keys else {
        paths.retain(|other| *other != path);
        keep_paths(&paths)?;
        return gsettings(&["reset-recursively", &place]).map(drop);
    };
    let name = match does {
        Does::Mute => "Tincan: mute yourself",
        Does::Deafen => "Tincan: hear nobody",
    };
    gsettings(&["set", &place, "name", &in_settings(name)])?;
    gsettings(&["set", &place, "command", &in_settings(&program(does)?)])?;
    gsettings(&["set", &place, "binding", &in_settings(keys)])?;
    if !paths.contains(&path) {
        paths.push(path);
        keep_paths(&paths)?;
    }
    Ok(())
}

fn key_name(key: &str) -> Option<String> {
    let name = match key {
        "enter" => "Return",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "space" => "space",
        "tab" => "Tab",
        "delete" => "Delete",
        "backspace" => "BackSpace",
        "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "," | "<" => "comma",
        "." | ">" => "period",
        "/" | "?" => "slash",
        ";" | ":" => "semicolon",
        "'" | "\"" => "apostrophe",
        "[" | "{" => "bracketleft",
        "]" | "}" => "bracketright",
        "\\" | "|" => "backslash",
        "`" | "~" => "grave",
        "-" | "_" => "minus",
        "=" | "+" => "equal",
        key if is_function(key) => return Some(key.to_uppercase()),
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => return Some(key.to_lowercase()),
        _ => return None,
    };
    Some(name.into())
}

fn is_function(key: &str) -> bool {
    key.strip_prefix('f').is_some_and(|number| number.parse::<u8>().is_ok())
}

fn written(stroke: &Keystroke) -> Result<String> {
    let held = stroke.modifiers;
    let Some(name) = key_name(&stroke.key) else { bail!("This key cannot be used. Try another one.") };
    let alone = !held.control && !held.alt && !held.platform;
    ensure!(!alone || is_function(&stroke.key), "Hold Ctrl, Alt or Super with it, so that you can still write.");
    let shift = held.shift || SHIFTED.contains(&stroke.key.as_str());
    let held = [(held.control, "<Control>"), (shift, "<Shift>"), (held.alt, "<Alt>"), (held.platform, "<Super>")];
    let held: String = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    Ok(held + &name)
}

fn shown(keys: &str) -> String {
    let keys = keys.replace("<Primary>", "Ctrl+").replace("<Control>", "Ctrl+");
    let (held, key) = keys.rsplit_once(['>', '+']).unwrap_or(("", &keys));
    let held = held.replace('<', "").replace('>', "+");
    let key = if key.len() == 1 { key.to_uppercase() } else { key.replace('_', " ") };
    if held.is_empty() { key } else { format!("{held}+{key}") }
}

impl Root {
    pub fn hear_keys(home: &Path, window: &Window, cx: &mut Context<Self>) {
        let mut hears = match listen(home) {
            Ok(hears) => hears,
            Err(error) => return log::warn!("shortcuts do not work: {error:#}"),
        };
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            while let Some(does) = hears.next().await {
                let heard = match does {
                    Some(does) => this.update(cx, |root, cx| root.press(does, cx)),
                    None => window.update(cx, |_, window, _| window.activate_window()),
                };
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn press(&mut self, does: Does, cx: &mut Context<Self>) {
        if self.people.on_call.is_none() {
            return;
        }
        let is_off = match does {
            Does::Mute => {
                self.toggle_mute(cx);
                self.muted
            }
            Does::Deafen => {
                self.toggle_deaf(cx);
                self.deaf
            }
        };
        self.handle.tell(Command::Chime(if is_off { Cue::Off } else { Cue::On }));
    }

    pub fn look_up_keys(&mut self, cx: &mut Context<Self>) {
        let found = cx.background_spawn(async { all_chosen() });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |root, cx| {
                root.keys.gnome = found.is_ok();
                root.keys.chosen = found.unwrap_or_default();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn stop_picking(&mut self) {
        self.keys.picking = None;
        self.keys.trouble = None;
    }

    fn pick(&mut self, does: Does, cx: &mut Context<Self>) {
        let root = cx.weak_entity();
        let heard = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            root.update(cx, |root, cx| root.picked_key(does, &event.keystroke, cx)).ok();
        });
        self.keys.picking = Some((does, heard));
        self.keys.trouble = None;
        cx.notify();
    }

    fn picked_key(&mut self, does: Does, stroke: &Keystroke, cx: &mut Context<Self>) {
        if stroke.key == "escape" {
            self.stop_picking();
            return cx.notify();
        }
        self.keys.trouble = match written(stroke) {
            Ok(keys) if self.keys.chosen.iter().flatten().any(|other| *other == keys) => {
                Some("These keys are used already.".into())
            }
            Ok(keys) => return self.set_keys(does, Some(keys), cx),
            Err(error) => Some(error.to_string()),
        };
        cx.notify();
    }

    fn set_keys(&mut self, does: Does, keys: Option<String>, cx: &mut Context<Self>) {
        self.stop_picking();
        let done = cx.background_spawn(async move { choose(does, keys.as_deref()) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |root, cx| {
                if let Err(error) = done {
                    root.say(format!("GNOME did not take the shortcut. {error:#}"), cx);
                }
                root.look_up_keys(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn shortcuts(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let about_keys = match self.keys.gnome {
            true => "They work in a call, whichever window you are in. GNOME keeps them with your own shortcuts.",
            false => {
                "Give these two commands a shortcut in the settings of your desktop. They work in a call, whichever window you are in."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(div().text_color(colors.soft).child(about_keys))
            .child(self.key_row(Does::Mute, "Mute yourself", cx))
            .child(self.key_row(Does::Deafen, "Hear nobody", cx))
    }

    fn key_row(&self, does: Does, heading: &'static str, cx: &mut Context<Self>) -> Div {
        if !self.keys.gnome {
            return about(heading, program(does).unwrap_or_else(|_| format!("tincan {}", does.word())), cx);
        }
        let picking = self.keys.picking.as_ref().is_some_and(|(picked, _)| *picked == does);
        let keys = self.keys.chosen[does as usize].as_deref().map(shown);
        let forget = keys.is_some().then(|| {
            icon_button(("forget", does as usize), "x", "Use no key", cx)
                .on_click(cx.listener(move |root, _, _, cx| root.set_keys(does, None, cx)))
        });
        let label = if picking { "Press the keys".into() } else { keys.unwrap_or("Choose".into()) };
        let choose = button(heading, label, if picking { Tone::Thread } else { Tone::Quiet }, cx)
            .on_click(cx.listener(move |root, _, _, cx| root.pick(does, cx)));
        let trouble = self.keys.trouble.clone().filter(|_| picking);
        let text = trouble.unwrap_or("Several keys at once, like Ctrl + Alt + M. You hear a short tone.".into());
        row(about(heading, text, cx), div().flex().flex_none().items_center().children(forget).child(choose))
    }
}
