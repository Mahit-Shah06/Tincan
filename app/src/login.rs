use crate::app::Root;
use crate::ui::*;
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const HIDDEN: &str = "--hidden";

#[derive(Clone, Copy, PartialEq)]
enum Start {
    Never,
    Open,
    Hidden,
}

pub fn starts_hidden() -> bool {
    env::args().any(|given| given == HIDDEN)
}

fn start() -> Start {
    match entry().and_then(|entry| Ok(fs::read_to_string(entry)?)) {
        Ok(text) if text.contains(HIDDEN) => Start::Hidden,
        Ok(_) => Start::Open,
        Err(_) => Start::Never,
    }
}

fn entry() -> Result<PathBuf> {
    let folders = directories::BaseDirs::new().context("there is no home folder")?;
    Ok(folders.config_dir().join("autostart/tincan.desktop"))
}

fn change_start(start: Start) -> Result<()> {
    let entry = entry()?;
    if start == Start::Never {
        return match fs::remove_file(entry) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    let mut program = match env::var_os("APPIMAGE") {
        Some(image) => PathBuf::from(image),
        None => env::current_exe()?,
    };
    if program.extension().is_some_and(|ending| ending == "old") {
        program.set_extension("");
    }
    fs::create_dir_all(entry.parent().context("there is no folder for it")?)?;
    let run = written(&program)?;
    let hidden = if start == Start::Hidden { format!(" {HIDDEN}") } else { String::new() };
    let text = format!("[Desktop Entry]\nType=Application\nName=Tincan\nIcon=tincan\nExec={run}{hidden}\n");
    Ok(fs::write(entry, text)?)
}

fn written(program: &Path) -> Result<String> {
    let program = program.to_str().context("the folder of Tincan has an unusual name")?;
    ensure!(!program.contains(char::is_control), "the folder of Tincan has an unusual name");
    let mut text = String::new();
    for letter in program.chars() {
        match letter {
            '\\' => text.push_str(r"\\\\"),
            '"' | '`' | '$' => text.extend([r"\\", &letter.to_string()]),
            '%' => text.push_str("%%"),
            letter => text.push(letter),
        }
    }
    Ok(format!("\"{text}\""))
}

impl Root {
    pub fn staying(&self, cx: &mut Context<Self>) -> Div {
        let start = start();
        let turn = |id: &'static str, label: &'static str, on: bool, to: Start, cx: &mut Context<Self>| {
            switch(id, label, on, cx).on_click(cx.listener(move |root, _, _, cx| {
                if let Err(error) = change_start(to) {
                    root.say(format!("That could not be kept. {error:#}"), cx);
                }
                cx.notify();
            }))
        };
        let (starts, hides) = (start != Start::Never, start == Start::Hidden);
        let on =
            turn("starts", "Start with the computer", starts, if starts { Start::Never } else { Start::Hidden }, cx);
        let hide = turn("hides", "Keep its window away", hides, if hides { Start::Open } else { Start::Hidden }, cx);
        let hidden = match self.perched {
            true => "Waits by the clock, and tells you when someone writes.",
            false => "Starts minimised, and tells you when someone writes.",
        };
        let hide = row(about("Keep its window away", hidden, cx), hide);
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .children(self.stays(cx))
            .child(row(about("Start with the computer", "Opens when you log in, so that friends reach you.", cx), on))
            .when(starts, |el| el.child(hide))
    }
}
