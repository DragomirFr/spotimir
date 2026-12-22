//! The accent colour the listener picks, and Windows' own accent colour.

use egui::Color32;

use crate::settings::AccentChoice;
use crate::theme::Palette;

/// The colours offered beside the logo's green, with their names.
pub const PRESETS: &[(&str, [u8; 3])] = &[
    ("Blue", [0x3d, 0x91, 0xf4]),
    ("Purple", [0x9d, 0x7b, 0xff]),
    ("Pink", [0xff, 0x5f, 0xa2]),
    ("Red", [0xf4, 0x50, 0x4a]),
    ("Orange", [0xff, 0x8a, 0x3d]),
    ("Yellow", [0xf5, 0xc5, 0x18]),
    ("Teal", [0x2d, 0xd4, 0xbf]),
];

/// The palette with the chosen accent and, when asked, a pure black window.
pub fn styled(mut palette: Palette, accent: AccentChoice, pure_black: bool) -> Palette {
    let colour = match accent {
        AccentChoice::Logo => None,
        AccentChoice::Windows => windows_accent(),
        AccentChoice::Custom(rgb) => Some(rgb),
    };
    if let Some([r, g, b]) = colour {
        let picked = Color32::from_rgb(r, g, b);
        let accent = if palette.dark {
            picked
        } else {
            // A pale colour on a white page needs darkening to be read.
            darken_until_readable(picked)
        };
        palette.accent = accent;
        palette.accent_hover = if palette.dark {
            mix(accent, Color32::WHITE, 0.18)
        } else {
            mix(accent, Color32::BLACK, 0.15)
        };
        palette.on_accent = if luminance(accent) > 0.45 {
            Color32::from_rgb(0x08, 0x0a, 0x0c)
        } else {
            Color32::WHITE
        };
    }
    if pure_black && palette.dark {
        palette.window = Color32::BLACK;
        palette.panel = Color32::BLACK;
        palette.overlay = Color32::from_rgb(0x12, 0x12, 0x14);
        palette.surface = Color32::from_rgb(0x12, 0x12, 0x14);
        palette.surface_hover = Color32::from_rgb(0x1c, 0x1c, 0x1f);
        palette.surface_active = Color32::from_rgb(0x26, 0x26, 0x2a);
        palette.outline = Color32::from_rgb(0x1f, 0x1f, 0x23);
    }
    palette
}

pub(crate) fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let blend =
        |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Color32::from_rgb(
        blend(from.r(), to.r()),
        blend(from.g(), to.g()),
        blend(from.b(), to.b()),
    )
}

/// Relative luminance, 0 for black and 1 for white.
pub(crate) fn luminance(colour: Color32) -> f32 {
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(colour.r()) + 0.7152 * channel(colour.g()) + 0.0722 * channel(colour.b())
}

/// Darker steps of `colour` until white text on it, and it on white, reach
/// a contrast of 3 to 1.
fn darken_until_readable(colour: Color32) -> Color32 {
    let mut colour = colour;
    for _ in 0..12 {
        if (1.05) / (luminance(colour) + 0.05) >= 3.0 {
            break;
        }
        colour = mix(colour, Color32::BLACK, 0.12);
    }
    colour
}

/// The accent colour Windows uses for its own controls, read again every
/// few seconds so a change in Windows' settings shows without a restart.
#[cfg(windows)]
pub fn windows_accent() -> Option<[u8; 3]> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Option<[u8; 3]>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().ok()?;
    if let Some((read, value)) = *cache
        && read.elapsed() < Duration::from_secs(5)
    {
        return value;
    }
    let value = read_windows_accent();
    *cache = Some((Instant::now(), value));
    value
}

#[cfg(not(windows))]
pub fn windows_accent() -> Option<[u8; 3]> {
    None
}

#[cfg(windows)]
fn read_windows_accent() -> Option<[u8; 3]> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(r"Software\Microsoft\Windows\DWM");
    let name = wide("AccentColor");
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: the names are NUL-terminated and the buffer is a DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &raw mut size,
        )
    };
    // The value is 0xAABBGGRR.
    (status == 0).then(|| [value as u8, (value >> 8) as u8, (value >> 16) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_choice_keeps_the_palette() {
        let dark = Palette::dark();
        assert_eq!(styled(dark, AccentChoice::Logo, false), dark);
    }

    #[test]
    fn a_picked_colour_becomes_the_accent() {
        let palette = styled(
            Palette::dark(),
            AccentChoice::Custom([0x3d, 0x91, 0xf4]),
            false,
        );
        assert_eq!(palette.accent, Color32::from_rgb(0x3d, 0x91, 0xf4));
        assert_ne!(palette.accent_hover, palette.accent);
    }

    #[test]
    fn a_pale_colour_is_darkened_on_a_light_page() {
        let palette = styled(
            Palette::light(),
            AccentChoice::Custom([0xf5, 0xc5, 0x18]),
            false,
        );
        assert!(1.05 / (luminance(palette.accent) + 0.05) >= 3.0);
        assert_eq!(palette.on_accent, Color32::WHITE);
    }

    #[test]
    fn pure_black_changes_only_dark_palettes() {
        assert_eq!(
            styled(Palette::dark(), AccentChoice::Logo, true).window,
            Color32::BLACK
        );
        assert_eq!(
            styled(Palette::light(), AccentChoice::Logo, true),
            Palette::light()
        );
    }
}
