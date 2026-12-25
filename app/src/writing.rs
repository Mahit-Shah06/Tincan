use crate::app::{Draft, Root};
use crate::clock;
use crate::linen::sewing;
use crate::theme::{paint, palette};
use crate::ui::*;
use anyhow::{Result, bail};
use gpui::{prelude::*, *};
use jiff::Zoned;
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    time::Duration,
};
use tincan_core::{Command, Cue, Place};

const PASTED: &str = "pasted";

impl Root {
    pub fn writing(&self, place: Place, can_write: bool, cx: &mut Context<Self>) -> Div {
        if let Some((level, lasted)) = self.recording {
            return self.taping(place, level, lasted, cx);
        }
        let pick = |id: &'static str, name: &'static str, label: &'static str, folders: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |root, _, _, cx| root.choose(Some(place), folders, cx)))
        };
        let is_empty = self.composer.read(cx).text().trim().is_empty() && self.attached.is_empty();
        let speaks = is_empty && can_write && self.draft == Draft::New && self.people.on_call.is_none();
        let send = match speaks {
            true => self
                .go_button("speak", "mic", "Record a voice message", cx)
                .on_click(cx.listener(|root, _, _, cx| root.tape(cx))),
            false => self
                .go_button("send", "arrow-up", "Send", cx)
                .on_click(cx.listener(|root, _, window, cx| root.say_it(window, cx))),
        };
        div()
            .flex()
            .items_end()
            .gap(px(6.))
            .child(pick("files", "paperclip", "Send files", false))
            .when(!cfg!(target_os = "android"), |el| el.child(pick("folders", "folder", "Send a folder", true)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.))
                    .py(px(7.))
                    .children(self.mention_list(place, cx))
                    .child(self.composer.clone()),
            )
            .child(self.emojis(cx))
            .child(send)
    }

    fn go_button(&self, id: &'static str, name: &'static str, label: &'static str, cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        let (ground, ink) = self.me.map(paint).map_or((colors.thread, colors.on_thread), |look| (look.fill, look.ink));
        pressable(div().id(id), label, cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(RADIUS)
            .bg(ground)
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.7))
            .tooltip(move |_, cx| cx.new(|_| Tip(label)).into())
            .child(icon(name, 20., ink))
    }

    fn taping(&self, place: Place, level: f32, lasted: Duration, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let drop = icon_button("drop-tape", "trash-2", "Throw it away", cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Record(false))));
        let send = self.go_button("send-tape", "arrow-up", "Send the voice message", cx).on_click(cx.listener(
            move |root, _, _, _| {
                root.handle.tell(Command::Speak(place));
                root.handle.tell(Command::Chime(Cue::Sent));
            },
        ));
        let level = sewing((level * 2.5).min(1.), colors.thread, colors.ink.opacity(0.25));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(drop)
            .child(div().flex_1().min_w_0().child(level))
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(clock::lasted(lasted)))
            .child(send)
    }

    fn tape(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        if !crate::android::may_record() {
            return self.say("Let Tincan use the microphone, then press it again.", cx);
        }
        self.handle.tell(Command::Record(true));
        cx.notify();
    }

    pub fn drop_tape(&mut self) {
        if self.recording.take().is_some() {
            self.handle.tell(Command::Record(false));
        }
    }

    pub fn attachments(&self, cx: &mut Context<Self>) -> Option<Div> {
        let colors = palette(cx);
        let chips = self.attached.iter().enumerate().map(|(ix, path)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let drop = pressable(div().id(("detach", ix)), format!("Do not send {name}"), cx)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(34.))
                .rounded(RADIUS)
                .hover(move |s| s.bg(colors.ink.opacity(0.12)))
                .child(icon("x", 15., colors.soft))
                .on_click(cx.listener(move |root, _, _, cx| {
                    if ix < root.attached.len() {
                        let path = root.attached.remove(ix);
                        root.forget_pasted(&[path]);
                    }
                    cx.notify();
                }));
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .max_w_full()
                .h(px(34.))
                .pl(px(12.))
                .rounded(RADIUS)
                .bg(colors.ink.opacity(0.08))
                .child(icon("file", 16., colors.soft))
                .child(div().min_w_0().max_w(px(260.)).truncate().text_size(px(14.)).child(name))
                .child(drop)
        });
        let chips: Vec<_> = chips.collect();
        (!chips.is_empty()).then(|| div().flex().flex_wrap().gap(px(6.)).children(chips))
    }

    pub fn dropped(&mut self, place: Place, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Some(place) {
            self.go(Some(place), window, cx);
        }
        let paths = paths.paths().to_vec();
        if self.people.saved.rushes || !self.can_write(place) {
            return self.send(place, paths, cx);
        }
        self.attached.extend(paths);
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn drop_hint(&self, place: Place, cx: &App) -> Div {
        let colors = palette(cx);
        let name = self.people.title(place);
        let (heading, text) = match self.people.saved.rushes {
            true => (format!("Drop to send to {name}"), "It goes at once."),
            false => (format!("Drop it here for {name}"), "It waits above the field until you press Enter."),
        };
        let sign = div().p(px(16.)).rounded(px(20.)).bg(colors.thread).child(icon("paperclip", 30., colors.on_thread));
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .bg(colors.ground.opacity(0.9))
            .child(
                div().absolute().inset(px(16.)).rounded(px(16.)).border_2().border_dashed().border_color(colors.thread),
            )
            .child(sign)
            .child(title(heading, 24.).max_w_full().truncate())
            .child(div().text_color(colors.soft).child(text))
    }

    pub fn drop_attached(&mut self) {
        let attached = std::mem::take(&mut self.attached);
        self.forget_pasted(&attached);
    }

    fn forget_pasted(&self, paths: &[PathBuf]) {
        let pasted = self.home.join(PASTED);
        for path in paths.iter().filter(|path| path.starts_with(&pasted)) {
            fs::remove_file(path).ok();
        }
    }

    pub fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let files = item.entries().iter().filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
            _ => None,
        });
        let files: Vec<_> = files.flatten().collect();
        let picture = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        });
        match picture.filter(|_| files.is_empty()) {
            Some(picture) => self.paste_picture(picture, cx),
            None => self.attached.extend(files),
        }
        cx.notify();
    }

    fn paste_picture(&self, picture: Image, cx: &mut Context<Self>) {
        let (page, folder) = (self.page, self.home.join(PASTED));
        let kept = cx.background_spawn(async move { keep(&picture, &folder) });
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |root, cx| match kept {
                Ok(path) if root.page == page => {
                    root.attached.push(path);
                    cx.notify();
                }
                Ok(path) => root.forget_pasted(&[path]),
                Err(error) => root.say(format!("The picture could not be pasted. {error:#}"), cx),
            })
            .ok();
        })
        .detach();
    }
}

fn keep(picture: &Image, folder: &Path) -> Result<PathBuf> {
    let (bytes, ending) = match picture.format {
        ImageFormat::Png => (picture.bytes.clone(), "png"),
        ImageFormat::Jpeg => (picture.bytes.clone(), "jpg"),
        ImageFormat::Gif => (picture.bytes.clone(), "gif"),
        ImageFormat::Webp => (picture.bytes.clone(), "webp"),
        ImageFormat::Bmp => {
            let pixels = ::image::load_from_memory_with_format(&picture.bytes, ::image::ImageFormat::Bmp)?.to_rgb8();
            let mut png = Cursor::new(Vec::new());
            pixels.write_to(&mut png, ::image::ImageFormat::Png)?;
            (png.into_inner(), "png")
        }
        _ => bail!("Save it first, and send the file."),
    };
    fs::create_dir_all(folder)?;
    let path = folder.join(format!("Picture {}.{ending}", Zoned::now().strftime("%Y-%m-%d %H.%M.%S%.3f")));
    fs::write(&path, bytes)?;
    Ok(path)
}
