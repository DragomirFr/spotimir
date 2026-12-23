//! What the listener made their own beyond the colours: corners, the picture
//! behind the app, the player bar's buttons, the greeting and the clock.

use serde::{Deserialize, Serialize};

/// How round cards, covers and buttons are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners {
    /// As the theme asks; most ask for the standard ones.
    #[default]
    Theme,
    Square,
    Slight,
    Standard,
    Round,
}

impl Corners {
    pub const ALL: [(Self, &str); 5] = [
        (Self::Theme, "Follow the theme"),
        (Self::Square, "Square"),
        (Self::Slight, "Slightly round"),
        (Self::Standard, "Standard"),
        (Self::Round, "Very round"),
    ];

    /// How much of the standard roundness, in percent.
    pub fn percent(self) -> u32 {
        match self {
            Self::Square => 0,
            Self::Slight => 45,
            Self::Theme | Self::Standard => 100,
            Self::Round => 170,
        }
    }
}

/// What shows behind the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Behind {
    #[default]
    Nothing,
    /// The playing song's cover, blurred.
    Cover,
    /// The listener's own picture.
    Picture,
    /// The visualizer, moving with the music.
    Pulse,
}

impl Behind {
    pub const ALL: [(Self, &str); 4] = [
        (Self::Nothing, "Nothing"),
        (Self::Cover, "The cover"),
        (Self::Picture, "Your own picture"),
        (Self::Pulse, "Pulse, moving to the beat"),
    ];
}

/// What Home says at the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Greeting {
    #[default]
    Standard,
    /// With the listener's name after it.
    Name,
    /// The listener's own words.
    Own,
    Hidden,
}

impl Greeting {
    pub const ALL: [(Self, &str); 4] = [
        (Self::Standard, "Good evening"),
        (Self::Name, "With your name"),
        (Self::Own, "Your own words"),
        (Self::Hidden, "Nothing"),
    ];
}

/// The player bar's buttons that can be put away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Buttons {
    pub full_screen: bool,
    pub devices: bool,
    pub queue: bool,
    pub lyrics: bool,
    pub friends: bool,
    pub jam: bool,
}

impl Default for Buttons {
    fn default() -> Self {
        Self {
            full_screen: true,
            devices: true,
            queue: true,
            lyrics: true,
            friends: true,
            jam: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub corners: Corners,
    pub behind: Behind,
    /// The file in the backgrounds folder.
    pub picture: Option<String>,
    /// How far the background fades into the theme's colour, in percent.
    pub dim: u8,
    /// How soft the listener's picture is, in percent.
    pub blur: u8,
    /// Whether the side panels and the player bar let the background through.
    pub glass: bool,
    pub buttons: Buttons,
    pub greeting: Greeting,
    pub greeting_words: String,
    /// The screensaver's clock.
    pub clock: bool,
    /// It counts to twelve.
    pub clock_twelve: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            corners: Corners::Theme,
            behind: Behind::Nothing,
            picture: None,
            dim: 65,
            blur: 15,
            glass: true,
            buttons: Buttons::default(),
            greeting: Greeting::Standard,
            greeting_words: String::new(),
            clock: true,
            clock_twelve: false,
        }
    }
}

/// The least the background fades, so words stay readable.
pub const DIM: std::ops::RangeInclusive<u8> = 30..=95;
pub const GREETING_CHARS: usize = 60;

impl Looks {
    /// Values a file made by hand may have wrong.
    pub fn clean(&mut self) {
        self.dim = self.dim.clamp(*DIM.start(), *DIM.end());
        self.blur = self.blur.min(100);
        if self.greeting_words.chars().count() > GREETING_CHARS {
            self.greeting_words = self.greeting_words.chars().take(GREETING_CHARS).collect();
        }
        // Only a file's own name: never a path out of the folder.
        if self
            .picture
            .as_deref()
            .is_some_and(|name| name.is_empty() || name.contains(['/', '\\', ':']) || name.contains(".."))
        {
            self.picture = None;
        }
    }

    /// What Home says, for a greeting of `standard`.
    pub fn greeting(&self, standard: &str, name: Option<&str>) -> Option<String> {
        match self.greeting {
            Greeting::Standard => Some(standard.to_owned()),
            Greeting::Name => Some(match name.map(str::trim).filter(|name| !name.is_empty()) {
                Some(name) => format!("{standard}, {name}"),
                None => standard.to_owned(),
            }),
            Greeting::Own => match self.greeting_words.trim() {
                "" => Some(standard.to_owned()),
                words => Some(words.to_owned()),
            },
            Greeting::Hidden => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_never_leads_out_of_its_folder() {
        for bad in ["../secret.png", r"..\x.png", "C:x.png", "/etc/x", ""] {
            let mut looks = Looks {
                picture: Some(bad.to_owned()),
                ..Default::default()
            };
            looks.clean();
            assert_eq!(looks.picture, None, "{bad}");
        }
        let mut looks = Looks {
            picture: Some("picture-1.jpg".to_owned()),
            dim: 0,
            blur: 255,
            ..Default::default()
        };
        looks.clean();
        assert_eq!(looks.picture.as_deref(), Some("picture-1.jpg"));
        assert_eq!((looks.dim, looks.blur), (30, 100));
    }

    #[test]
    fn home_says_what_was_asked() {
        let mut looks = Looks::default();
        let says = |looks: &Looks, name| looks.greeting("Good evening", name);
        assert_eq!(says(&looks, Some("Mir")).as_deref(), Some("Good evening"));
        looks.greeting = Greeting::Name;
        assert_eq!(
            says(&looks, Some("Mir")).as_deref(),
            Some("Good evening, Mir")
        );
        assert_eq!(says(&looks, None).as_deref(), Some("Good evening"));
        looks.greeting = Greeting::Own;
        assert_eq!(says(&looks, None).as_deref(), Some("Good evening"));
        looks.greeting_words = "Turn it up".to_owned();
        assert_eq!(says(&looks, None).as_deref(), Some("Turn it up"));
        looks.greeting = Greeting::Hidden;
        assert_eq!(says(&looks, None), None);
    }

    #[test]
    fn older_settings_look_as_they_did() {
        let looks: Looks = serde_json::from_str("{}").unwrap();
        assert_eq!(looks, Looks::default());
        assert_eq!(looks.corners.percent(), 100);
    }
}
