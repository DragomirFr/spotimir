//! A theme being made in the editor, and the file it is saved as.

use egui::Color32;

use crate::accent::{luminance, mix};
use crate::theme::Palette;

/// The colours the editor asks for. Every other shade follows from them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub window: [u8; 3],
    pub panel: [u8; 3],
    pub surface: [u8; 3],
    pub text: [u8; 3],
    pub secondary: [u8; 3],
    pub accent: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub name: String,
    /// The file being changed, when it is one of the listener's own.
    pub file: Option<String>,
    pub colours: Colours,
}

impl Colours {
    pub fn of(palette: &Palette) -> Self {
        let rgb = |colour: Color32| [colour.r(), colour.g(), colour.b()];
        Self {
            window: rgb(palette.window),
            panel: rgb(palette.panel),
            surface: rgb(palette.surface),
            text: rgb(palette.text),
            secondary: rgb(palette.secondary),
            accent: rgb(palette.accent),
        }
    }

    pub fn palette(&self) -> Palette {
        let colour = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let (window, panel) = (colour(self.window), colour(self.panel));
        let (surface, text) = (colour(self.surface), colour(self.text));
        let (secondary, accent) = (colour(self.secondary), colour(self.accent));
        let dark = luminance(window) < 0.3;
        let base = if dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        Palette {
            window,
            panel,
            surface,
            surface_hover: mix(surface, text, 0.06),
            surface_active: mix(surface, text, 0.12),
            outline: mix(surface, text, 0.07),
            text,
            secondary,
            dim: mix(secondary, window, 0.35),
            accent,
            accent_hover: if dark {
                mix(accent, Color32::WHITE, 0.18)
            } else {
                mix(accent, Color32::BLACK, 0.15)
            },
            // Beyond this, white on it falls under a contrast of 3.
            on_accent: if luminance(accent) > 0.3 {
                Color32::from_rgb(0x08, 0x0a, 0x0c)
            } else {
                Color32::WHITE
            },
            overlay: if dark { mix(window, text, 0.08) } else { panel },
            ..base
        }
    }

    /// Whether words can be read on the background.
    pub fn readable(&self) -> bool {
        let palette = self.palette();
        let (a, b) = (luminance(palette.text), luminance(palette.window));
        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5
    }
}

/// The theme file's text, in the format every theme file has.
pub fn encode(palette: &Palette) -> String {
    let hex = |colour: Color32| {
        let [r, g, b, a] = colour.to_srgba_unmultiplied();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    };
    let colours: serde_json::Map<String, serde_json::Value> = [
        ("window", palette.window),
        ("panel", palette.panel),
        ("surface", palette.surface),
        ("surface_hover", palette.surface_hover),
        ("surface_active", palette.surface_active),
        ("outline", palette.outline),
        ("text", palette.text),
        ("secondary", palette.secondary),
        ("dim", palette.dim),
        ("accent", palette.accent),
        ("accent_hover", palette.accent_hover),
        ("on_accent", palette.on_accent),
        ("danger", palette.danger),
        ("warning", palette.warning),
        ("overlay", palette.overlay),
        ("shadow", palette.shadow),
    ]
    .into_iter()
    .map(|(name, colour)| (name.to_owned(), hex(colour).into()))
    .collect();
    let base = if palette.dark { "dark" } else { "light" };
    let file = serde_json::json!({ "base": base, "colors": colours });
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// A file name for a theme called `name` that is none of `taken`.
pub fn file_name(name: &str, taken: &[&str]) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
        .take(60)
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    let clean = if clean.is_empty() { "My theme" } else { clean };
    let free = |file: &String| !taken.iter().any(|taken| taken.eq_ignore_ascii_case(file));
    std::iter::once(format!("{clean}.json"))
        .chain((2..1000).map(|number| format!("{clean} {number}.json")))
        .find(free)
        .unwrap_or_else(|| "My theme.json".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_theme_reads_back_as_it_was_shown() {
        for start in [Palette::dark(), Palette::light()] {
            let mut colours = Colours::of(&start);
            colours.accent = [0xff, 0x5f, 0xa2];
            let palette = colours.palette();
            assert_eq!(palette.dark, start.dark);
            let read: Palette = fastframe_theme::parse_palette(&encode(&palette)).unwrap();
            assert_eq!(Colours::of(&read), colours);
            assert_eq!(read.overlay, palette.overlay);
            assert!(colours.readable());
        }
    }

    #[test]
    fn file_names_are_safe_and_never_taken() {
        assert_eq!(file_name("Sunset", &[]), "Sunset.json");
        assert_eq!(file_name("Sunset", &["sunset.JSON"]), "Sunset 2.json");
        assert_eq!(file_name(r"..\..\a/b:c", &[]), "abc.json");
        assert_eq!(file_name("  ", &[]), "My theme.json");
    }

    #[test]
    fn unreadable_words_are_noticed() {
        let mut colours = Colours::of(&Palette::dark());
        colours.text = colours.window;
        assert!(!colours.readable());
    }
}
