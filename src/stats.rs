//! Your own Wrapped: every song counted as played here, kept in a file of
//! its own, and summed up for a week, a month, a year or all time.
//!
//! Each play is one line of JSON appended to `listening.jsonl` beside the
//! play history. Writes and reads happen on threads of their own.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// One song played long enough to count.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    /// When it was counted, in seconds since 1970.
    pub at: i64,
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    /// The song's length.
    pub ms: u32,
    /// Its cover, for the summary.
    #[serde(default)]
    pub art: Option<String>,
}

/// Appends `listen` to the file at `path`, off the calling thread.
pub fn append(path: PathBuf, listen: Listen) {
    static WRITER: OnceLock<Mutex<mpsc::Sender<(PathBuf, Listen)>>> = OnceLock::new();
    let sender = WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(PathBuf, Listen)>();
        let _ = std::thread::Builder::new()
            .name("listening-stats".into())
            .spawn(move || {
                for (path, listen) in rx {
                    if let Err(error) = write_line(&path, &listen) {
                        log::warn!("couldn't save a play to the stats: {error}");
                    }
                }
            });
        Mutex::new(tx)
    });
    if let Ok(sender) = sender.lock() {
        let _ = sender.send((path, listen));
    }
}

fn write_line(path: &Path, listen: &Listen) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let mut line = serde_json::to_string(listen).map_err(std::io::Error::other)?;
    line.push('\n');
    file.write_all(line.as_bytes())
}

/// Reads every play; a damaged line is skipped.
pub fn read(path: &Path) -> Vec<Listen> {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The stats file read on a thread of its own, for the stats dialog.
#[derive(Clone, Default)]
pub struct Loader {
    listens: Arc<Mutex<Option<Arc<Vec<Listen>>>>>,
    busy: Arc<std::sync::atomic::AtomicBool>,
}

impl Loader {
    /// A loader that already holds `listens`, for demos and tests.
    pub fn preloaded(listens: Vec<Listen>) -> Self {
        let loader = Self::default();
        if let Ok(mut slot) = loader.listens.lock() {
            *slot = Some(Arc::new(listens));
        }
        loader
    }

    /// The plays, once read; asks for a fresh read when `reload`.
    pub fn get(&self, ctx: &egui::Context, path: &Path, reload: bool) -> Option<Arc<Vec<Listen>>> {
        use std::sync::atomic::Ordering;
        let current = self.listens.lock().ok()?.clone();
        if (current.is_none() || reload) && !self.busy.swap(true, Ordering::SeqCst) {
            let listens = Arc::clone(&self.listens);
            let busy = Arc::clone(&self.busy);
            let path = path.to_owned();
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new()
                .name("stats-read".into())
                .spawn(move || {
                    let read = Arc::new(read(&path));
                    if let Ok(mut slot) = listens.lock() {
                        *slot = Some(read);
                    }
                    busy.store(false, Ordering::SeqCst);
                    ctx.request_repaint();
                });
        }
        current
    }
}

/// The time a summary covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    Week,
    #[default]
    Month,
    Year,
    AllTime,
}

impl Period {
    pub const ALL: [Period; 4] = [Self::Week, Self::Month, Self::Year, Self::AllTime];

    pub fn label(self) -> &'static str {
        match self {
            Self::Week => "Last 7 days",
            Self::Month => "Last 30 days",
            Self::Year => "Last 12 months",
            Self::AllTime => "All time",
        }
    }

    fn seconds(self) -> Option<i64> {
        const DAY: i64 = 24 * 60 * 60;
        match self {
            Self::Week => Some(7 * DAY),
            Self::Month => Some(30 * DAY),
            Self::Year => Some(365 * DAY),
            Self::AllTime => None,
        }
    }
}

/// A song, artist or album and how often it played.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub name: String,
    pub detail: String,
    pub uri: String,
    pub art: Option<String>,
    pub plays: u32,
}

/// What a period's listening adds up to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub plays: u32,
    pub minutes: u64,
    pub songs: Vec<Ranked>,
    pub artists: Vec<Ranked>,
    pub albums: Vec<Ranked>,
    /// The hour of the day with the most plays, 0 to 23.
    pub busiest_hour: Option<u8>,
}

/// Sums up the plays in `period` before `now` (seconds since 1970), the
/// top `top` of each kind.
pub fn summarize(listens: &[Listen], period: Period, now: i64, top: usize) -> Summary {
    let since = period.seconds().map(|span| now - span);
    let chosen: Vec<&Listen> = listens
        .iter()
        .filter(|listen| since.is_none_or(|since| listen.at >= since))
        .collect();
    let mut songs: HashMap<&str, Ranked> = HashMap::new();
    let mut artists: HashMap<&str, Ranked> = HashMap::new();
    let mut albums: HashMap<(&str, &str), Ranked> = HashMap::new();
    let mut hours = [0u32; 24];
    let mut ms = 0u64;
    for listen in &chosen {
        ms += u64::from(listen.ms);
        let first_artist = listen.artists.first().map(String::as_str).unwrap_or("");
        let entry = songs.entry(&listen.uri).or_insert_with(|| Ranked {
            name: listen.title.clone(),
            detail: listen.artists.join(", "),
            uri: listen.uri.clone(),
            art: listen.art.clone(),
            plays: 0,
        });
        entry.plays += 1;
        for artist in &listen.artists {
            artists
                .entry(artist)
                .or_insert_with(|| Ranked {
                    name: artist.clone(),
                    detail: String::new(),
                    uri: String::new(),
                    art: None,
                    plays: 0,
                })
                .plays += 1;
        }
        if !listen.album.is_empty() {
            albums
                .entry((&listen.album, first_artist))
                .or_insert_with(|| Ranked {
                    name: listen.album.clone(),
                    detail: first_artist.to_owned(),
                    uri: String::new(),
                    art: listen.art.clone(),
                    plays: 0,
                })
                .plays += 1;
        }
        if let Ok(at) = jiff::Timestamp::from_second(listen.at) {
            let hour = at.to_zoned(jiff::tz::TimeZone::system()).hour();
            hours[hour as usize] += 1;
        }
    }
    let ranked = |map: Vec<Ranked>| {
        let mut list = map;
        list.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.name.cmp(&b.name)));
        list.truncate(top);
        list
    };
    Summary {
        plays: chosen.len() as u32,
        minutes: ms / 60_000,
        songs: ranked(songs.into_values().collect()),
        artists: ranked(artists.into_values().collect()),
        albums: ranked(albums.into_values().collect()),
        busiest_hour: (!chosen.is_empty()).then(|| {
            (0..24u8)
                .max_by_key(|hour| (hours[*hour as usize], std::cmp::Reverse(*hour)))
                .unwrap_or(0)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(at: i64, title: &str, artist: &str) -> Listen {
        Listen {
            at,
            uri: format!("spotify:track:{title}"),
            title: title.into(),
            artists: vec![artist.into()],
            album: format!("{artist} album"),
            ms: 180_000,
            art: None,
        }
    }

    #[test]
    fn a_summary_ranks_what_played_most_in_its_period() {
        let day = 24 * 60 * 60;
        let now = 400 * day;
        let listens = vec![
            listen(now - 2 * day, "Rosewood", "Bonobo"),
            listen(now - 3 * day, "Rosewood", "Bonobo"),
            listen(now - 4 * day, "Otomo", "Khruangbin"),
            listen(now - 100 * day, "Tides", "Little Simz"),
        ];
        let week = summarize(&listens, Period::Week, now, 5);
        assert_eq!(week.plays, 3);
        assert_eq!(week.minutes, 9);
        assert_eq!(week.songs[0].name, "Rosewood");
        assert_eq!(week.songs[0].plays, 2);
        assert_eq!(week.artists[0].name, "Bonobo");
        assert_eq!(summarize(&listens, Period::AllTime, now, 5).plays, 4);
        assert!(summarize(&[], Period::Week, now, 5).busiest_hour.is_none());
    }

    #[test]
    fn plays_survive_a_round_trip_and_a_damaged_line() {
        let dir = std::env::temp_dir().join(format!("spotimir-stats-{}", std::process::id()));
        let path = dir.join("listening.jsonl");
        let _ = std::fs::remove_dir_all(&dir);
        write_line(&path, &listen(1, "Rosewood", "Bonobo")).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{broken\n")
            .unwrap();
        write_line(&path, &listen(2, "Otomo", "Khruangbin")).unwrap();
        let read = read(&path);
        assert_eq!(read.len(), 2);
        assert_eq!(read[1].title, "Otomo");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
