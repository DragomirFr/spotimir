//! Themes that come ready made, for the gallery. Wearing one writes it to
//! the themes folder, where it can be changed like any other.

use crate::looks::Corners;
use crate::theme::Palette;
use crate::theme_draft::Colours;

#[derive(Debug)]
pub struct Ready {
    pub name: &'static str,
    /// What it is like, for the gallery.
    pub about: &'static str,
    pub corners: Corners,
    /// Background, panels, cards, text, quiet text and accent.
    shades: [u32; 6],
}

const fn ready(
    name: &'static str,
    about: &'static str,
    corners: Corners,
    shades: [u32; 6],
) -> Ready {
    Ready {
        name,
        about,
        corners,
        shades,
    }
}

use Corners::{Round, Slight, Square, Standard};

#[rustfmt::skip]
pub const READY: &[Ready] = &[
    ready("Cupertino", "Like Apple Music at night", Round, [0x1c1c1e, 0x242426, 0x323235, 0xffffff, 0xa1a1a8, 0xfa3c55]),
    ready("Cupertino Light", "Like Apple Music by day", Round, [0xffffff, 0xf5f5f7, 0xe9e9ed, 0x1d1d1f, 0x66666c, 0xe0243f]),
    ready("Graphite Pro", "Silver and space grey", Round, [0x161617, 0x1e1e20, 0x2c2c2e, 0xf5f5f7, 0x98989f, 0x5aaeff]),
    ready("Fluent", "Like Windows 11", Standard, [0x202020, 0x282828, 0x343434, 0xffffff, 0xb0b0b0, 0x60cdff]),
    ready("Fluent Light", "Like Windows 11 in light mode", Standard, [0xf3f3f3, 0xfbfbfb, 0xe6e6e6, 0x1b1b1b, 0x5c5c5c, 0x005fb8]),
    ready("Material", "Like a new Android phone", Round, [0x141218, 0x1d1b20, 0x2b2930, 0xe6e0e9, 0xcac4d0, 0xd0bcff]),
    ready("Material Mint", "Android in green", Round, [0x0f1512, 0x171d1a, 0x252b28, 0xdee4df, 0xbfc9c2, 0x87d6b0]),
    ready("Late Night", "True black for OLED screens", Standard, [0x000000, 0x000000, 0x161616, 0xf2f2f2, 0x9a9a9a, 0xffffff]),
    ready("Red Room", "Black with a red light on", Slight, [0x0b0b0b, 0x121212, 0x232323, 0xffffff, 0xa8a8a8, 0xff3b3b]),
    ready("Hi-Fi", "Black glass and cyan", Slight, [0x050607, 0x0c0e10, 0x1a1e22, 0xf4f8fa, 0x93a0a8, 0x2fe6e0]),
    ready("Blurple", "Chat app grey and violet", Standard, [0x313338, 0x2b2d31, 0x3f4148, 0xf2f3f5, 0xb5bac1, 0x8b95ff]),
    ready("Vaporwave", "Pink and teal, 1995", Standard, [0x1a1033, 0x221542, 0x34225e, 0xfdf0ff, 0xc3a8dc, 0xff71ce]),
    ready("Synthwave", "A neon grid at night", Slight, [0x14091f, 0x1c0e2c, 0x2f1a46, 0xffeefc, 0xbd9ad0, 0xff8b39]),
    ready("Night City", "Yellow on black, rain outside", Square, [0x0a0b10, 0x11131b, 0x1f2330, 0xf5f7ff, 0x8f9bb3, 0xfcee0a]),
    ready("Terminal", "Green phosphor", Square, [0x050a06, 0x08110a, 0x112016, 0xb8f5c4, 0x6fae7e, 0x39ff6a]),
    ready("Deep Ocean", "Far below the waves", Round, [0x071824, 0x0b2130, 0x153346, 0xe6f6ff, 0x8fb4c8, 0x3fd0ff]),
    ready("Forest Cabin", "Moss, bark and firelight", Standard, [0x141a14, 0x1a221a, 0x29342a, 0xeef2e6, 0xa3b09b, 0xe0a458]),
    ready("Aurora", "Green skies over the snow", Round, [0x0c1220, 0x121a2c, 0x1f2a43, 0xeaf4ff, 0x9aabc8, 0x7bf1c1]),
    ready("Sunset Drive", "Warm to the last light", Round, [0x20121a, 0x2a1822, 0x412635, 0xfff1ea, 0xd1a5a5, 0xff8a5c]),
    ready("Velvet", "Wine red and gold", Standard, [0x1a0d12, 0x231219, 0x371e28, 0xf9ecec, 0xc09aa2, 0xe6b450]),
    ready("Espresso", "Coffee with cream", Standard, [0x1c1613, 0x241c18, 0x372c26, 0xf4e9dd, 0xb8a492, 0xd9a066]),
    ready("Gruvbox", "Retro and earthy", Slight, [0x282828, 0x1d2021, 0x3c3836, 0xebdbb2, 0xbdae93, 0xfabd2f]),
    ready("Solar Dark", "Calm teal, measured contrast", Slight, [0x002b36, 0x073642, 0x0f4552, 0xeee8d5, 0x9fb0b0, 0x2aa198]),
    ready("Monochrome", "No colour at all", Square, [0x111111, 0x181818, 0x292929, 0xeeeeee, 0x9b9b9b, 0xdddddd]),
    ready("Paper", "Ink on warm paper", Slight, [0xf6f1e7, 0xfbf8f1, 0xe9e1d1, 0x2b2620, 0x6b6153, 0xa8442a]),
    ready("Rose Gold", "Soft pink metal", Round, [0xfdf3f1, 0xfffaf9, 0xf5e0dc, 0x3a2526, 0x7d5c5c, 0xb14d5f]),
    ready("Lavender", "Quiet purple morning", Round, [0xf6f3fc, 0xfcfaff, 0xe7e0f6, 0x2a2440, 0x645c82, 0x6d4bc9]),
    ready("Matcha", "Green tea with milk", Round, [0xf3f6ec, 0xfafcf5, 0xe1e8d3, 0x252d1d, 0x5b674c, 0x4a7a26]),
    ready("Bubblegum", "As sweet as it gets", Round, [0xfff0f7, 0xfff9fc, 0xffdcec, 0x43182f, 0x8a4f6d, 0xc72277]),
    ready("Sky", "A clear day", Round, [0xeff6ff, 0xfafdff, 0xd9e9fb, 0x142840, 0x4d6480, 0x1667c4]),
];

impl Ready {
    pub fn file(&self) -> String {
        format!("{}.json", self.name)
    }

    pub fn palette(&self) -> Palette {
        let rgb = |shade: u32| [(shade >> 16) as u8, (shade >> 8) as u8, shade as u8];
        let [window, panel, surface, text, secondary, accent] = self.shades.map(rgb);
        Colours {
            window,
            panel,
            surface,
            text,
            secondary,
            accent,
        }
        .palette()
    }
}

/// The corners the theme in `file` is made for.
pub fn corners(file: Option<&str>) -> Corners {
    file.and_then(|file| file.strip_suffix(".json"))
        .and_then(|name| READY.iter().find(|ready| ready.name == name))
        .map_or(Corners::Standard, |ready| ready.corners)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accent::luminance;
    use egui::Color32;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_can_be_read() {
        for ready in READY {
            let palette = ready.palette();
            for (what, words, on, least) in [
                ("text", palette.text, palette.window, 7.0),
                ("text on cards", palette.text, palette.surface, 7.0),
                ("quiet text", palette.secondary, palette.window, 4.5),
                ("quiet text on panels", palette.secondary, palette.panel, 4.5),
                ("accent", palette.accent, palette.window, 3.0),
                ("on accent", palette.on_accent, palette.accent, 3.0),
            ] {
                let got = contrast(words, on);
                assert!(got >= least, "{}: {what} is {got:.1}", ready.name);
            }
        }
    }

    #[test]
    fn names_are_unlike_each_other_and_the_shared_ones() {
        for (at, ready) in READY.iter().enumerate() {
            assert!(!fastframe_theme::presets::contains(&ready.file()));
            assert!(READY[..at].iter().all(|other| other.name != ready.name));
            assert_eq!(
                crate::theme_draft::file_name(ready.name, &[]),
                ready.file(),
                "a name every system can save"
            );
        }
        assert_eq!(corners(Some("Cupertino.json")), Corners::Round);
        assert_eq!(corners(Some("Mine.json")), Corners::Standard);
        assert_eq!(corners(None), Corners::Standard);
    }
}
