//! A picture to share the playing song: its cover over a blur of itself,
//! the title and artists, and Spotimir's logo, saved as a PNG.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};

const WIDTH: u32 = 1080;
const HEIGHT: u32 = 1350;
const COVER: u32 = 760;

/// The song on the card.
#[derive(Clone, Debug)]
pub struct Card {
    pub title: String,
    pub artists: String,
    pub album: String,
}

/// Draws the card; `cover` is the song's artwork, if it could be fetched.
pub fn render(card: &Card, cover: Option<&image::DynamicImage>) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([14, 15, 18, 255]));
    if let Some(cover) = cover {
        // The background: the cover enlarged, blurred and darkened.
        let small = cover.resize_to_fill(108, 135, imageops::FilterType::Triangle);
        let blurred = imageops::blur(&small.to_rgba8(), 6.0);
        let mut back = imageops::resize(&blurred, WIDTH, HEIGHT, imageops::FilterType::Triangle);
        for pixel in back.pixels_mut() {
            for channel in 0..3 {
                pixel[channel] = (f32::from(pixel[channel]) * 0.45) as u8;
            }
            pixel[3] = 255;
        }
        canvas = back;
        let art = cover
            .resize_to_fill(COVER, COVER, imageops::FilterType::Lanczos3)
            .to_rgba8();
        let art = rounded(art, 28);
        imageops::overlay(&mut canvas, &art, i64::from((WIDTH - COVER) / 2), 150);
    }
    let Ok(font) = FontRef::try_from_slice(fastframe_fonts::INTER) else {
        return canvas;
    };
    let left = (WIDTH - COVER) as f32 / 2.0;
    let width = COVER as f32;
    text(
        &mut canvas,
        &font,
        &card.title,
        64.0,
        left,
        990.0,
        [255, 255, 255],
        width,
        true,
    );
    text(
        &mut canvas,
        &font,
        &card.artists,
        40.0,
        left,
        1070.0,
        [200, 204, 210],
        width,
        false,
    );
    if !card.album.is_empty() {
        text(
            &mut canvas,
            &font,
            &card.album,
            32.0,
            left,
            1124.0,
            [150, 156, 166],
            width,
            false,
        );
    }
    // The logo and the name at the foot.
    const LOGO: u32 = 64;
    let logo = RgbaImage::from_raw(LOGO, LOGO, crate::util::app_icon_rgba(LOGO as usize));
    if let Some(logo) = logo {
        imageops::overlay(&mut canvas, &logo, left as i64, 1230);
    }
    text(
        &mut canvas,
        &font,
        "Spotimir",
        36.0,
        left + 80.0,
        1243.0,
        [255, 255, 255],
        400.0,
        true,
    );
    canvas
}

/// The picture with its corners rounded to `radius`.
fn rounded(mut picture: RgbaImage, radius: u32) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let r = radius as f32;
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let dx = (r - x as f32 - 0.5)
            .max(x as f32 + 0.5 - (width as f32 - r))
            .max(0.0);
        let dy = (r - y as f32 - 0.5)
            .max(y as f32 + 0.5 - (height as f32 - r))
            .max(0.0);
        if dx > 0.0 && dy > 0.0 {
            let coverage = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            pixel[3] = (f32::from(pixel[3]) * coverage) as u8;
        }
    }
    picture
}

/// Writes one line of `words` with its top at `top`, cut with an ellipsis
/// to `max_width`. Bold is the regular face drawn twice, a pixel apart.
#[allow(clippy::too_many_arguments)]
fn text(
    canvas: &mut RgbaImage,
    font: &FontRef<'_>,
    words: &str,
    size: f32,
    left: f32,
    top: f32,
    colour: [u8; 3],
    max_width: f32,
    bold: bool,
) {
    let scaled = font.as_scaled(PxScale::from(size));
    let ellipsis = scaled.h_advance(font.glyph_id('…'));
    let mut glyphs = Vec::new();
    let mut x = 0.0;
    let all: Vec<char> = words
        .chars()
        .filter(|c| font.glyph_id(*c).0 != 0 || *c == ' ')
        .collect();
    for (index, c) in all.iter().enumerate() {
        let id = font.glyph_id(*c);
        let advance = scaled.h_advance(id);
        let last = index + 1 == all.len();
        if x + advance + if last { 0.0 } else { ellipsis } > max_width && !last {
            glyphs.push((font.glyph_id('…'), x));
            break;
        }
        glyphs.push((id, x));
        x += advance;
    }
    let baseline = top + scaled.ascent();
    for (id, offset) in glyphs {
        for shift in if bold { &[0.0, 0.9][..] } else { &[0.0][..] } {
            let glyph =
                id.with_scale_and_position(size, ab_glyph::point(left + offset + shift, baseline));
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px < 0
                        || py < 0
                        || px >= canvas.width() as i32
                        || py >= canvas.height() as i32
                    {
                        return;
                    }
                    let pixel = canvas.get_pixel_mut(px as u32, py as u32);
                    for channel in 0..3 {
                        let under = f32::from(pixel[channel]);
                        let over = f32::from(colour[channel]);
                        pixel[channel] = (under + (over - under) * coverage.min(1.0)) as u8;
                    }
                });
            }
        }
    }
}

/// Fetches the cover, draws the card, saves it in Pictures\Spotimir and
/// opens it, on a thread of its own. `done` gets the saved path or why not.
pub fn save(
    client: reqwest::blocking::Client,
    card: Card,
    art: Option<String>,
    done: impl FnOnce(Result<std::path::PathBuf, String>) + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("share-card".into())
        .spawn(move || {
            let cover = art.and_then(|url| {
                let bytes = client.get(url).send().and_then(|r| r.bytes()).ok()?;
                image::load_from_memory(&bytes).ok()
            });
            let picture = render(&card, cover.as_ref());
            let folder = directories::UserDirs::new()
                .and_then(|dirs| dirs.picture_dir().map(std::path::Path::to_path_buf))
                .unwrap_or_else(std::env::temp_dir)
                .join("Spotimir");
            let name: String = format!("{} - {}", card.artists, card.title)
                .chars()
                .map(|c| {
                    if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .take(100)
                .collect();
            let path = folder.join(format!("{}.png", name.trim()));
            let result = std::fs::create_dir_all(&folder)
                .map_err(|error| error.to_string())
                .and_then(|()| picture.save(&path).map_err(|error| error.to_string()))
                .map(|()| path);
            if let Ok(path) = &result {
                let _ = crate::opener::open(path);
            }
            done(result);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_without_art_still_has_its_words_and_logo() {
        let card = Card {
            title: "A very long song title that goes on and on past the edge".into(),
            artists: "Bonobo".into(),
            album: "Fragments".into(),
        };
        let picture = render(&card, None);
        assert_eq!(picture.dimensions(), (WIDTH, HEIGHT));
        // Something white was written where the title goes.
        let lit = (990..1060)
            .flat_map(|y| (160..920).map(move |x| (x, y)))
            .filter(|(x, y)| picture.get_pixel(*x, *y)[0] > 200)
            .count();
        assert!(lit > 500, "{lit}");
        let cover = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            300,
            300,
            Rgba([200, 30, 30, 255]),
        ));
        let with_art = render(&card, Some(&cover));
        assert!(with_art.get_pixel(540, 500)[0] > 150);
        assert_eq!(with_art.get_pixel(160, 150)[3], 255);
    }
}
