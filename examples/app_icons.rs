//! Writes the packaged icon files from the mark the app draws.
//!
//! `cargo run --example app_icons` regenerates `packaging/windows/spotimir.ico`
//! and `packaging/macos/icon-1024.png`.

use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, RgbaImage};

fn mark(size: u32) -> RgbaImage {
    let rgba = spotimir::util::app_icon_rgba(size as usize);
    RgbaImage::from_raw(size, size, rgba).expect("four bytes a pixel")
}

fn png(picture: &RgbaImage) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

/// An icon file: a header, one 16-byte entry a picture, then the PNGs.
fn ico(sizes: &[u32]) -> anyhow::Result<Vec<u8>> {
    let pictures = sizes
        .iter()
        .map(|&size| png(&mark(size)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut file = Vec::new();
    for word in [0, 1, u16::try_from(sizes.len())?] {
        file.extend(word.to_le_bytes());
    }
    let mut offset = 6 + 16 * u32::try_from(sizes.len())?;
    for (&size, picture) in sizes.iter().zip(&pictures) {
        // A side of 256 is written as 0.
        let side = (size % 256) as u8;
        let length = u32::try_from(picture.len())?;
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend(length.to_le_bytes());
        file.extend(offset.to_le_bytes());
        offset += length;
    }
    file.extend(pictures.into_iter().flatten());
    Ok(file)
}

fn main() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging");
    std::fs::write(
        root.join("windows/spotimir.ico"),
        ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])?,
    )?;
    // macOS icons keep a clear margin around an 824-pixel shape.
    let mut canvas = RgbaImage::new(1024, 1024);
    image::imageops::overlay(&mut canvas, &mark(824), 100, 100);
    std::fs::write(root.join("macos/icon-1024.png"), png(&canvas)?)?;
    Ok(())
}
