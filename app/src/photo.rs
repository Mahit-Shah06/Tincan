use anyhow::{Context, Result};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use std::{io::Cursor, path::Path};
use tincan_core::LARGEST_PHOTO;

const SIDE: u32 = 256;

pub fn choose(path: &Path) -> Result<Vec<u8>> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let image = image.resize_to_fill(SIDE, SIDE, FilterType::CatmullRom).to_rgb8();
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
        let jpeg = choose(&path).unwrap();
        assert!(jpeg.len() <= LARGEST_PHOTO);
        assert_eq!(show(&jpeg).unwrap().dimensions(), (SIDE, SIDE));
        assert!(show(b"not a photo").is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
