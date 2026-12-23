//! The five colours a scene paints with.

use serde::{Deserialize, Serialize};

pub type Palette = [[f32; 3]; 5];

/// Where the visualiser's colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colours {
    /// The playing song's cover.
    #[default]
    Cover,
    /// The app's accent colour and its neighbours.
    Accent,
    Neon,
    Sunset,
    Ocean,
    Forest,
    Candy,
    Fire,
    Ice,
    Rainbow,
    Mono,
}

impl Colours {
    pub const ALL: [Self; 11] = [
        Self::Cover,
        Self::Accent,
        Self::Neon,
        Self::Sunset,
        Self::Ocean,
        Self::Forest,
        Self::Candy,
        Self::Fire,
        Self::Ice,
        Self::Rainbow,
        Self::Mono,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cover => "From the cover",
            Self::Accent => "Accent colour",
            Self::Neon => "Neon",
            Self::Sunset => "Sunset",
            Self::Ocean => "Ocean",
            Self::Forest => "Forest",
            Self::Candy => "Candy",
            Self::Fire => "Fire",
            Self::Ice => "Ice",
            Self::Rainbow => "Rainbow",
            Self::Mono => "Black and white",
        }
    }

    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|one| *one == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    /// The colours, given the cover's and the accent.
    pub fn palette(self, cover: &[[u8; 3]], accent: [u8; 3]) -> Palette {
        let fixed = |colours: [u32; 5]| {
            colours.map(|colour| {
                [16, 8, 0].map(|shift| ((colour >> shift) & 0xff) as f32 / 255.0)
            })
        };
        match self {
            Self::Cover if !cover.is_empty() => vivid(cover),
            Self::Cover | Self::Accent => vivid(&[accent]),
            Self::Neon => fixed([0xff2bd6, 0x7a2bff, 0x18a0ff, 0x19ffe0, 0xb6ff3b]),
            Self::Sunset => fixed([0xff5e3a, 0xffa63d, 0xffd56b, 0xc83e8d, 0x5a2a83]),
            Self::Ocean => fixed([0x0a4bd6, 0x0b8fe0, 0x22d3ee, 0x7af5d2, 0x3b4fd8]),
            Self::Forest => fixed([0x1f8a4c, 0x6cc551, 0xd6e05a, 0x2fb7a3, 0x0f5e52]),
            Self::Candy => fixed([0xff6fb5, 0xffa7d1, 0x9fd8ff, 0xc3a6ff, 0xfff0a8]),
            Self::Fire => fixed([0xff2a12, 0xff6a00, 0xffb300, 0xffe37a, 0xa3140a]),
            Self::Ice => fixed([0xdff6ff, 0x9bdcff, 0x5aa9ff, 0x6f7dff, 0xb7fff4]),
            Self::Rainbow => fixed([0xff3355, 0xffc233, 0x3dff7a, 0x33b1ff, 0xb14dff]),
            Self::Mono => fixed([0xffffff, 0xc4c8d0, 0x8a909c, 0xe8eaee, 0xa9aeb8]),
        }
    }
}

fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let most = r.max(g).max(b);
    let span = most - r.min(g).min(b);
    let hue = if span < 1e-4 {
        0.0
    } else if most == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if most == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    [hue / 6.0, if most > 0.0 { span / most } else { 0.0 }, most]
}

fn from_hsv([hue, saturation, value]: [f32; 3]) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|shift: f32| {
        let k = (shift + hue * 6.0).rem_euclid(6.0);
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// Five colours bright enough to be light, from however many there are.
fn vivid(from: &[[u8; 3]]) -> Palette {
    let mut colours: Vec<[f32; 3]> = from
        .iter()
        .map(|colour| to_hsv(colour.map(|part| f32::from(part) / 255.0)))
        // Near black says little about hue.
        .filter(|[_, _, value]| *value > 0.10)
        .collect();
    colours.sort_by(|a, b| (b[1] * b[2]).total_cmp(&(a[1] * a[2])));
    colours.truncate(4);
    let first = colours.first().copied().unwrap_or([0.6, 0.0, 1.0]);
    // A cover in greys keeps its greys, a little blue in them.
    let grey = first[1] < 0.12;
    for colour in &mut colours {
        if grey {
            *colour = [0.6, 0.10, colour[2].max(0.6)];
        } else {
            colour[1] = colour[1].clamp(0.62, 0.95);
            colour[2] = colour[2].max(0.85);
        }
    }
    let base = colours.first().copied().unwrap_or([0.6, 0.10, 0.9]);
    // Neighbours of the strongest colour fill the rest.
    for (turn, value) in [(0.09, 1.0), (-0.08, 0.9), (0.17, 1.0), (-0.16, 0.8), (0.0, 0.7)] {
        if colours.len() >= 5 {
            break;
        }
        let hue = if grey { base[0] } else { (base[0] + turn).rem_euclid(1.0) };
        colours.push([hue, base[1], base[2] * value]);
    }
    // Round the wheel, so the loop has no jump in it.
    colours.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out = [[0.0; 3]; 5];
    for (slot, colour) in out.iter_mut().zip(colours) {
        *slot = from_hsv(colour);
    }
    out
}

/// `from` a step of the way to `to`.
pub fn blend(from: &Palette, to: &Palette, part: f32) -> Palette {
    let mut out = *from;
    for (colour, to) in out.iter_mut().zip(to) {
        for (part_, to) in colour.iter_mut().zip(to) {
            *part_ += (to - *part_) * part.clamp(0.0, 1.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hues_survive_the_way_there_and_back() {
        for colour in [[0.9, 0.2, 0.3], [0.1, 0.8, 0.4], [0.2, 0.3, 0.7], [0.5; 3]] {
            let back = from_hsv(to_hsv(colour));
            for (a, b) in colour.iter().zip(back) {
                assert!((a - b).abs() < 1e-3, "{colour:?} came back {back:?}");
            }
        }
    }

    #[test]
    fn every_choice_gives_light_to_paint_with() {
        let covers: [&[[u8; 3]]; 5] = [
            &[],
            &[[2, 2, 3]],
            &[[128, 128, 130], [30, 30, 30]],
            &[[90, 20, 30]],
            &[[200, 40, 40], [30, 90, 200], [230, 220, 60], [20, 160, 90], [9, 9, 9]],
        ];
        for choice in Colours::ALL {
            for cover in covers {
                let palette = choice.palette(cover, [220, 30, 40]);
                for colour in palette {
                    assert!(colour.iter().all(|part| (0.0..=1.0).contains(part)));
                }
                let brightest = palette.iter().flatten().copied().fold(0.0, f32::max);
                assert!(brightest > 0.55, "{choice:?} of {cover:?} is dark");
            }
        }
    }

    #[test]
    fn a_grey_cover_stays_grey() {
        for [r, g, b] in Colours::Cover.palette(&[[120, 120, 120]], [255, 0, 0]) {
            assert!((r - b).abs() < 0.15 && (r - g).abs() < 0.15);
        }
    }
}
