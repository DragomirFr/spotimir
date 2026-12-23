//! The listener's own picture behind the app.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// Its longest side, in pixels: enough for a large window behind a veil.
const SIDE: u32 = 2048;
/// The largest file taken.
const MAX_BYTES: u64 = 40 * 1024 * 1024;

type Made = ((String, u8), Option<egui::ColorImage>);

#[derive(Default)]
pub struct Wallpaper {
    /// The file and blur the texture was made of.
    shown: Option<(String, u8)>,
    texture: Option<egui::TextureHandle>,
    coming: Option<Receiver<Made>>,
}

impl Wallpaper {
    /// The picture `file` in `folder`, made on a thread of its own. The last
    /// one stays until the next is ready.
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        folder: &Path,
        file: &str,
        blur: u8,
    ) -> Option<&egui::TextureHandle> {
        if let Some(coming) = &self.coming
            && let Ok((made, image)) = coming.try_recv()
        {
            self.coming = None;
            self.texture = image
                .map(|image| ctx.load_texture("wallpaper", image, egui::TextureOptions::LINEAR));
            self.shown = Some(made);
        }
        let current = self
            .shown
            .as_ref()
            .is_some_and(|(shown, at)| shown == file && *at == blur);
        if !current && self.coming.is_none() {
            let (sender, receiver) = channel();
            self.coming = Some(receiver);
            let (path, file, ctx) = (folder.join(file), file.to_owned(), ctx.clone());
            let _ = std::thread::Builder::new()
                .name("wallpaper".into())
                .spawn(move || {
                    let image = read(&path)
                        .map(|image| soften(image, blur))
                        .inspect_err(|error| log::warn!("the background picture: {error}"))
                        .ok();
                    let _ = sender.send(((file, blur), image));
                    ctx.request_repaint();
                });
        }
        self.texture.as_ref()
    }

    /// Lets the picture go once nothing shows it.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

fn read(path: &Path) -> Result<image::DynamicImage, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err("the file is too large".to_owned());
    }
    let mut reader = image::ImageReader::open(path)
        .and_then(image::ImageReader::with_guessed_format)
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(400 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

/// Softer pictures are made smaller first: the blur hides it, and it takes
/// no longer however soft.
fn soften(image: image::DynamicImage, blur: u8) -> egui::ColorImage {
    let softness = f32::from(blur.min(100)) / 100.0;
    let longest = image.width().max(image.height()).max(1);
    let side = ((SIDE as f32 / (1.0 + softness * 14.0)) as u32).min(longest);
    let image = image.thumbnail(side, side);
    let image = if blur > 0 {
        image.fast_blur(1.0 + softness * 5.0)
    } else {
        image
    };
    let image = image.to_rgb8();
    egui::ColorImage::from_rgb(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

/// Keeps a copy of the picture at `from` in `folder`, so it stays when the
/// original moves, and gives its name there. A copy from before is replaced.
pub fn keep(from: &Path, folder: &Path) -> Result<String, String> {
    let image = read(from)?;
    let image = if image.width().max(image.height()) > SIDE {
        image.resize(SIDE, SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let stamp = jiff::Timestamp::now().as_millisecond();
    let name = format!("{PREFIX}{stamp}.jpg");
    let file = std::fs::File::create(folder.join(&name)).map_err(|e| e.to_string())?;
    let encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92);
    image
        .to_rgb8()
        .write_with_encoder(encoder)
        .map_err(|e| e.to_string())?;
    for old in copies(folder) {
        if old.file_name().is_some_and(|file| file != name.as_str()) {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(name)
}

const PREFIX: &str = "picture-";

/// The copies kept here before, and nothing else the folder may hold.
fn copies(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(PREFIX)?.strip_suffix(".jpg"))
                .is_some_and(|stamp| stamp.chars().all(|c| c.is_ascii_digit()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_picture_replaces_only_the_one_before() {
        let folder =
            std::env::temp_dir().join(format!("spotimir-wallpaper-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let from = folder.join("mine.png");
        image::RgbaImage::from_pixel(3000, 40, image::Rgba([200, 30, 30, 255]))
            .save(&from)
            .unwrap();
        std::fs::write(folder.join("picture-1.jpg"), "old").unwrap();
        let name = keep(&from, &folder).unwrap();
        let kept = read(&folder.join(&name)).unwrap();
        assert_eq!(kept.width(), SIDE);
        assert!(from.exists() && !folder.join("picture-1.jpg").exists());
        assert!(keep(&folder.join("none.png"), &folder).is_err());
        assert!(folder.join(&name).exists(), "a failure keeps the last one");
        for blur in [0, 100] {
            let soft = soften(read(&from).unwrap(), blur);
            assert!(soft.resolution()[0] > 100 && soft.pixels()[0].r() > 150);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
