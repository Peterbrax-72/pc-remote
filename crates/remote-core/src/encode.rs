//! Frame hashing (skip unchanged frames) and JPEG encoding.

use crate::backend::RawFrame;
use image::{codecs::jpeg::JpegEncoder, imageops, ExtendedColorType, ImageEncoder, RgbImage};

/// Fast non-cryptographic hash of a pixel buffer, used only to detect "nothing changed".
pub fn fast_hash(buf: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut chunks = buf.chunks_exact(8);
    for c in &mut chunks {
        let v = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        h = (h ^ v).wrapping_mul(0x100000001b3);
        h ^= h >> 29;
    }
    for &b in chunks.remainder() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Downscale to at most `max_w` wide and encode as JPEG.
pub fn encode_jpeg(frame: &RawFrame, max_w: u32, quality: u8) -> Option<Vec<u8>> {
    let expected = frame.w as usize * frame.h as usize * 4;
    if frame.w == 0 || frame.h == 0 || frame.rgba.len() != expected {
        return None;
    }
    let mut rgb = Vec::with_capacity(frame.w as usize * frame.h as usize * 3);
    for px in frame.rgba.chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    let mut img = RgbImage::from_raw(frame.w, frame.h, rgb)?;
    if frame.w > max_w {
        let nh = ((frame.h as u64 * max_w as u64) / frame.w as u64).max(1) as u32;
        img = imageops::resize(&img, max_w, nh, imageops::FilterType::Triangle);
    }
    let mut out = Vec::with_capacity(64 * 1024);
    JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, v: u8) -> RawFrame {
        RawFrame {
            w,
            h,
            rgba: vec![v; (w * h * 4) as usize],
            x: 0,
            y: 0,
        }
    }

    #[test]
    fn hash_changes_with_content() {
        let a = frame(33, 17, 10);
        let mut b = frame(33, 17, 10);
        assert_eq!(fast_hash(&a.rgba), fast_hash(&b.rgba));
        let last = b.rgba.len() - 1;
        b.rgba[last] ^= 1;
        assert_ne!(fast_hash(&a.rgba), fast_hash(&b.rgba));
    }

    #[test]
    fn jpeg_is_valid_and_downscaled() {
        let f = frame(1920, 1080, 128);
        let jpg = encode_jpeg(&f, 960, 50).unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        let dec = image::load_from_memory_with_format(&jpg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((dec.width(), dec.height()), (960, 540));
    }

    #[test]
    fn small_frames_are_not_upscaled_and_bad_input_is_rejected() {
        let jpg = encode_jpeg(&frame(100, 50, 0), 960, 50).unwrap();
        let dec = image::load_from_memory_with_format(&jpg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((dec.width(), dec.height()), (100, 50));
        let bad = RawFrame {
            w: 10,
            h: 10,
            rgba: vec![0; 5],
            x: 0,
            y: 0,
        };
        assert!(encode_jpeg(&bad, 960, 50).is_none());
    }
}
