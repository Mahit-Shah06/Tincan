use crate::app::{Draft, Root};
use crate::reel;
use crate::theme::palette;
use crate::ui::*;
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage, imageops::FilterType};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Cursor,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tincan_core::{
    Flow, Transfer, TransferKey,
    sticker::{LARGEST_STICKER, sticker_name},
};

const STICKERS: &str = "stickers";
const SIDE: u32 = 320;
const LARGEST: u32 = 16_384;
const MOST_MEMORY: u64 = 256 * 1024 * 1024;
const TILE: f32 = 88.;
pub const SHOWN: f32 = 160.;

#[derive(Clone)]
pub struct Sticker {
    path: PathBuf,
    picture: Arc<RenderImage>,
}

impl Root {
    pub fn stickers(&self, stickers: &[Sticker], cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let ground = colors.ink.opacity(0.14);
        let square = |id: ElementId, label: &'static str, cx: &App| {
            pressable(div().id(id), label, cx)
                .size(px(TILE))
                .flex()
                .items_center()
                .justify_center()
                .rounded(RADIUS)
                .hover(move |s| s.bg(ground))
                .active(|s| s.opacity(0.6))
        };
        let add = square("add-sticker".into(), "Add pictures or GIFs", cx)
            .tooltip(|_, cx| cx.new(|_| Tip("Add pictures or GIFs")).into())
            .child(icon("plus", 26., colors.soft))
            .on_click(cx.listener(|root, _, _, cx| root.choose_stickers(cx)));
        let tiles = stickers.iter().enumerate().map(|(ix, sticker)| {
            let (send, drop) = (sticker.path.clone(), sticker.path.clone());
            let group = SharedString::from(format!("sticker-{ix}"));
            let picture = img(ImageSource::Render(sticker.picture.clone())).id("picture").size(px(TILE - 14.));
            let send = square(("sticker", ix).into(), "Send this sticker", cx)
                .child(picture.object_fit(ObjectFit::Contain))
                .on_click(cx.listener(move |root, _, window, cx| {
                    if let Some(place) = root.page {
                        root.send(place, vec![send.clone()], cx);
                    }
                    root.close_tray(window, cx);
                }));
            let drop = pressable(div().id(("drop-sticker", ix)), "Remove this sticker", cx)
                .absolute()
                .top_0()
                .right_0()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.))
                .bg(colors.paper)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(icon("x", 14., colors.ink))
                .on_click(cx.listener(move |root, _, _, cx| {
                    fs::remove_file(&drop).ok();
                    root.load_stickers(cx);
                }));
            div().relative().group(group).child(send).child(drop)
        });
        let hint = stickers.is_empty().then(|| {
            let says = "Pictures and GIFs you add stay here, to send with one click.";
            div().flex_1().px(px(10.)).text_size(px(14.)).text_color(colors.soft).child(says)
        });
        let grid = div().flex().flex_wrap().items_center().gap(px(2.)).child(add).children(hint).children(tiles);
        div().id("stickers").size_full().overflow_y_scroll().child(grid)
    }

    pub fn load_stickers(&mut self, cx: &mut Context<Self>) {
        let folder = self.home.join(STICKERS);
        let loaded = cx.background_spawn(async move { load(&folder) });
        cx.spawn(async move |this, cx| {
            let loaded = loaded.await;
            this.update(cx, |root, cx| {
                let Some(tray) = &mut root.tray else { return };
                let old = std::mem::replace(&mut tray.stickers, loaded);
                forget(old, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_stickers(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Add".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            this.update(cx, |root, cx| root.keep_stickers(paths, cx)).ok();
        })
        .detach();
    }

    pub fn keep_stickers(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let folder = self.home.join(STICKERS);
        let kept = cx.background_spawn(async move {
            paths.iter().try_for_each(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                keep(path, &folder).with_context(|| format!("{name} cannot be a sticker"))
            })
        });
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |root, cx| {
                match kept {
                    Ok(()) if root.tray.is_none() => root.say("It is with your stickers now.", cx),
                    Ok(()) => {}
                    Err(error) => root.say(format!("{error:#}"), cx),
                }
                root.load_stickers(cx);
            })
            .ok();
        })
        .detach();
    }

    fn hold_sticker(&mut self, held: Option<TransferKey>, cx: &mut Context<Self>) {
        self.held = held;
        if let Some(place) = self.page {
            self.people.talk(place).list.remeasure();
        }
        cx.notify();
    }

    pub fn stuck(&self, transfer: &Transfer, picture: Arc<RenderImage>, cx: &mut Context<Self>) -> AnyElement {
        let key = transfer.key;
        let size = picture.size(0);
        let (wide, tall) = (size.width.0.max(1) as f32, size.height.0.max(1) as f32);
        let scale = SHOWN / wide.max(tall);
        let shown = pressable(div().id("sticker"), "Sticker", cx)
            .child(img(ImageSource::Render(picture)).id("picture").w(px(wide * scale)).h(px(tall * scale)))
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                root.hold_sticker((root.held != Some(key)).then_some(key), cx);
            }));
        let keep = match &transfer.flow {
            Flow::Kept(paths) if self.held == Some(key) && !transfer.mine => paths.first().cloned(),
            _ => None,
        };
        let keep = keep.map(|path| {
            button("keep-sticker", "Keep this sticker", Tone::Quiet, cx).on_click(cx.listener(move |root, _, _, cx| {
                root.hold_sticker(None, cx);
                root.keep_stickers(vec![path.clone()], cx);
            }))
        });
        let reply = (self.held == Some(key) && self.can_write(transfer.place)).then(|| {
            icon_button("reply-sticker", "reply", "Reply", cx).on_click(cx.listener(move |root, _, window, cx| {
                root.hold_sticker(None, cx);
                root.start_draft(Draft::Reply(key.id), window, cx);
            }))
        });
        let acts = div().flex().gap(px(6.)).children(reply).children(keep);
        div().flex().flex_col().items_start().gap(px(6.)).child(shown).child(acts).into_any_element()
    }
}

pub fn forget(stickers: Vec<Sticker>, cx: &mut App) {
    stickers.into_iter().for_each(|sticker| cx.drop_image(sticker.picture, None));
}

fn load(folder: &Path) -> Vec<Sticker> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|entry| (entry.metadata().and_then(|about| about.modified()).unwrap_or(SystemTime::UNIX_EPOCH), entry))
        .map(|(at, entry)| (at, entry.path()))
        .collect();
    paths.sort_by(|a, b| b.cmp(a));
    let show = |(_, path): (_, PathBuf)| match pictures(&path) {
        Ok(frames) => Some(Sticker { path, picture: Arc::new(RenderImage::new(frames)) }),
        Err(error) => {
            log::info!("a sticker is not shown: {error:#}");
            None
        }
    };
    paths.into_iter().filter_map(show).collect()
}

fn pictures(path: &Path) -> Result<Vec<Frame>> {
    if reel::moves(path) {
        return reel::frames(path);
    }
    let mut picture = open(path)?.into_rgba8();
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Ok(vec![Frame::new(picture)])
}

fn open(path: &Path) -> Result<DynamicImage> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn keep(path: &Path, folder: &Path) -> Result<()> {
    let (bytes, ending) = match reel::moves(path) {
        true => {
            ensure!(fs::metadata(path)?.len() <= LARGEST_STICKER, "it is larger than 1 MB");
            (fs::read(path)?, "gif")
        }
        false => (still(open(path)?)?, "png"),
    };
    ensure!(bytes.len() as u64 <= LARGEST_STICKER, "it is larger than 1 MB");
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    fs::create_dir_all(folder)?;
    Ok(fs::write(folder.join(sticker_name(hash.finish(), ending)), bytes)?)
}

fn still(image: DynamicImage) -> Result<Vec<u8>> {
    let image: RgbaImage = match image.width().max(image.height()) > SIDE {
        true => image.resize(SIDE, SIDE, FilterType::CatmullRom).into_rgba8(),
        false => image.into_rgba8(),
    };
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}
