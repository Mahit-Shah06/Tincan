use crate::app::Root;
use crate::reel;
use anyhow::{Context as _, Result};
use gpui::{App, AppContext as _, Context, Point, RenderImage, Size};
use image::{
    DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use std::{
    collections::HashMap,
    io::{BufRead, Cursor, Seek},
    path::Path,
    sync::Arc,
};
use tincan_core::{LARGEST_PHOTO, TransferKey};

const SIDE: u32 = 256;
const PREVIEW: u32 = 720;
const WHOLE: u32 = 4096;
const WIDEST: u32 = 16_384;
const MOST_MEMORY: u64 = 256 * 1024 * 1024;

#[derive(Default)]
pub struct Previews(HashMap<TransferKey, Option<Arc<RenderImage>>>);

impl Previews {
    pub fn clear(&mut self, cx: &mut App) {
        self.0.drain().filter_map(|(_, image)| image).for_each(|image| cx.drop_image(image, None));
    }
}

impl Root {
    pub fn preview(&mut self, key: TransferKey, path: &Path, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if ImageFormat::from_path(path).is_err() {
            return None;
        }
        if let Some(image) = self.previews.0.get(&key) {
            return image.clone();
        }
        self.previews.0.insert(key, None);
        let (path, place) = (path.to_owned(), self.page);
        let made = cx.background_spawn(async move {
            match reel::moves(&path) {
                true => reel::frames(&path),
                false => Ok(vec![Frame::new(preview(&path)?)]),
            }
        });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |root, cx| match made {
                Ok(frames) if root.page == place => {
                    let image = Arc::new(RenderImage::new(frames));
                    if let Some(Some(old)) = root.previews.0.insert(key, Some(image)) {
                        cx.drop_image(old, None);
                    }
                    if let Some(place) = place {
                        root.people.talk(place).list.remeasure();
                    }
                    cx.notify();
                }
                Ok(_) => {}
                Err(error) => log::info!("a picture is not shown: {error:#}"),
            })
            .ok();
        })
        .detach();
        None
    }
}

pub fn whole(path: &Path) -> Result<Vec<Frame>> {
    match reel::moves(path) {
        true => reel::frames(path),
        false => Ok(vec![Frame::new(within(&open(path)?, WHOLE))]),
    }
}

pub fn read(bytes: &[u8]) -> Result<RgbaImage> {
    decoded(ImageReader::new(Cursor::new(bytes))).map(|image| small(&image))
}

pub fn open(path: &Path) -> Result<DynamicImage> {
    decoded(ImageReader::open(path)?)
}

fn decoded(reader: ImageReader<impl BufRead + Seek>) -> Result<DynamicImage> {
    let mut reader = reader.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(WIDEST);
    limits.max_image_height = Some(WIDEST);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn small(image: &DynamicImage) -> RgbaImage {
    within(image, PREVIEW)
}

fn within(image: &DynamicImage, widest: u32) -> RgbaImage {
    let mut picture = match image.width().max(image.height()) > widest {
        true => image.resize(widest, widest, FilterType::Triangle).into_rgba8(),
        false => image.to_rgba8(),
    };
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    picture
}

fn preview(path: &Path) -> Result<RgbaImage> {
    open(path).map(|image| small(&image))
}

pub fn cut(whole: &DynamicImage, middle: Point<f32>, sides: Size<f32>) -> Result<Vec<u8>> {
    let (wide, tall) = (whole.width() as f32, whole.height() as f32);
    let side = (sides.width * wide).round().max(1.) as u32;
    let left = ((middle.x - sides.width / 2.) * wide).round().max(0.) as u32;
    let top = ((middle.y - sides.height / 2.) * tall).round().max(0.) as u32;
    let image = whole.crop_imm(left, top, side, side).resize_exact(SIDE, SIDE, FilterType::CatmullRom).to_rgb8();
    let smaller = [90, 80, 65, 45, 25].into_iter().map(|quality| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, quality).encode_image(&image)?;
        Ok(bytes)
    });
    let fits = |bytes: &Result<Vec<u8>>| bytes.as_ref().is_ok_and(|bytes| bytes.len() <= LARGEST_PHOTO);
    smaller.into_iter().find(fits).context("It is too detailed.")?
}

pub fn show(jpeg: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    reader.decode().ok().map(|image| image.to_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_photo_becomes_a_small_square() {
        let folder = std::env::temp_dir().join(format!("tincan-photo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("noise.png");
        let noise = |x: u32, y: u32| (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(1_597_334_677)).to_be_bytes();
        RgbaImage::from_fn(1200, 800, |x, y| image::Rgba([noise(x, y)[0], noise(x, y)[1], 90, 255]))
            .save(&path)
            .unwrap();
        let jpeg = cut(&open(&path).unwrap(), gpui::point(0.5, 0.5), gpui::size(2. / 3., 1.)).unwrap();
        assert!(jpeg.len() <= LARGEST_PHOTO);
        assert_eq!(show(&jpeg).unwrap().dimensions(), (SIDE, SIDE));
        assert!(show(b"not a photo").is_none());
        assert_eq!(preview(&path).unwrap().dimensions(), (PREVIEW, 480));
        std::fs::write(&path, b"not a photo").unwrap();
        assert!(preview(&path).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
