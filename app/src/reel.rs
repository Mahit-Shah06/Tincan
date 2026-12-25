use anyhow::{Result, ensure};
use image::{
    AnimationDecoder, Delay, DynamicImage, Frame, ImageDecoder, ImageFormat, Limits, RgbaImage,
    codecs::gif::GifDecoder, imageops::FilterType,
};
use std::{fs::File, io::BufReader, path::Path, time::Duration};

const SIDE: u32 = 400;
const LARGEST: u32 = 4096;
const MOST_MEMORY: u64 = 128 * 1024 * 1024;
const MOST_KEPT: usize = 64 * 1024 * 1024;
const LONGEST: usize = 3000;
const TOO_FAST: Duration = Duration::from_millis(20);
const USUAL: Duration = Duration::from_millis(100);

pub fn moves(path: &Path) -> bool {
    matches!(ImageFormat::from_path(path), Ok(ImageFormat::Gif))
}

pub fn frames(path: &Path) -> Result<Vec<Frame>> {
    let mut decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST);
    limits.max_image_height = Some(LARGEST);
    limits.max_alloc = Some(MOST_MEMORY);
    decoder.set_limits(limits)?;
    let mut kept: Vec<(RgbaImage, Duration)> = Vec::new();
    let mut every = 1;
    for (ix, frame) in decoder.into_frames().take(LONGEST).enumerate() {
        let Ok(frame) = frame else { break };
        let lasts = Some(Duration::from(frame.delay())).filter(|lasts| *lasts >= TOO_FAST).unwrap_or(USUAL);
        if ix % every != 0 {
            if let Some((_, before)) = kept.last_mut() {
                *before += lasts;
            }
            continue;
        }
        let picture = small(frame.into_buffer());
        let size = picture.as_raw().len();
        kept.push((picture, lasts));
        if kept.len() * size > MOST_KEPT {
            kept = thinned(kept);
            every *= 2;
        }
    }
    ensure!(!kept.is_empty(), "there is no picture in it");
    let frame = |(picture, lasts)| Frame::from_parts(picture, 0, 0, Delay::from_saturating_duration(lasts));
    Ok(kept.into_iter().map(frame).collect())
}

fn small(picture: RgbaImage) -> RgbaImage {
    let mut picture = match picture.width().max(picture.height()) > SIDE {
        true => DynamicImage::from(picture).resize(SIDE, SIDE, FilterType::Triangle).into_rgba8(),
        false => picture,
    };
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    picture
}

fn thinned(frames: Vec<(RgbaImage, Duration)>) -> Vec<(RgbaImage, Duration)> {
    let mut thinned: Vec<(RgbaImage, Duration)> = Vec::with_capacity(frames.len());
    for (ix, (picture, lasts)) in frames.into_iter().enumerate() {
        match thinned.last_mut().filter(|_| ix % 2 == 1) {
            Some((_, before)) => *before += lasts,
            None => thinned.push((picture, lasts)),
        }
    }
    thinned
}
