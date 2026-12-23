//! Spotimir's additions to the app: stats, Discord and Last.fm.

use std::sync::{Arc, Mutex};

use super::*;

/// What became of a theme file.
pub(super) enum ThemeFile {
    Saved(Result<(), String>),
    Imported(Result<theme::CustomTheme, String>),
}

type NamedFaces = (String, Option<crate::user_font::Faces>);

/// The listener's font: the family showing, the one held in memory, and the
/// one on its way.
#[derive(Default)]
pub(super) struct InterfaceFont {
    shown: Option<String>,
    held: Option<NamedFaces>,
    loading: Option<String>,
    arrived: Arc<Mutex<Option<NamedFaces>>>,
}

impl InterfaceFont {
    /// A new window starts with Inter.
    pub(super) fn forget_window(&mut self) {
        self.shown = None;
    }
}

fn shifted(position_ms: u32, by: i32) -> u32 {
    position_ms.saturating_add_signed(by)
}

fn write_theme(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    fastframe_file::write(path, text).map_err(|error| error.to_string())
}

/// Copies a theme file into the themes folder, if it is one.
fn read_theme(
    path: &std::path::Path,
    folder: &std::path::Path,
    taken: &[String],
) -> Result<theme::CustomTheme, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > fastframe_theme::MAX_FILE_BYTES {
        return Err("the file is too large".to_owned());
    }
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let palette = fastframe_theme::parse_palette(&text)?;
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
    let filename = crate::theme_draft::file_name(&name, &taken);
    write_theme(&folder.join(&filename), &text)?;
    Ok(theme::CustomTheme { filename, palette })
}

impl App {
    /// A song was listened to long enough to count: into your stats, and
    /// to Last.fm when it is connected.
    pub(super) fn play_counted(&mut self, now: &NowPlaying) {
        if now.is_episode {
            return;
        }
        let at = jiff::Timestamp::now().as_second();
        let artists: Vec<String> = now
            .artists
            .iter()
            .map(|artist| artist.name.clone())
            .collect();
        crate::stats::append(
            self.dirs.stats_file(),
            crate::stats::Listen {
                at,
                uri: now.uri.clone(),
                title: now.title.clone(),
                artists: artists.clone(),
                album: now.album_name.clone(),
                ms: now.duration_ms,
                art: now.art_small.clone().or_else(|| now.art_url.clone()),
            },
        );
        if let (Some(session), Some(client)) = (self.settings.lastfm.clone(), self.lastfm_client())
            && let Some(artist) = artists.first()
        {
            let started = at - i64::from(now.position_ms / 1000);
            crate::lastfm::scrobble(
                client,
                session,
                crate::lastfm::Song {
                    artist: artist.clone(),
                    title: now.title.clone(),
                    album: now.album_name.clone(),
                    duration_ms: now.duration_ms,
                    started,
                },
            );
        }
    }

    pub(super) fn save_share_card(
        &mut self,
        ctx: &egui::Context,
        title: String,
        artists: String,
        album: String,
        art: Option<String>,
    ) {
        let Some(client) = self.lastfm_client() else {
            return;
        };
        self.toast(gettext(self.locale, "Making the picture…"));
        let ctx = ctx.clone();
        crate::share_card::save(
            client,
            crate::share_card::Card {
                title,
                artists,
                album,
            },
            art,
            move |result| {
                if let Err(error) = result {
                    log::warn!("couldn't save the share picture: {error}");
                }
                ctx.request_repaint();
            },
        );
    }

    /// Runs a playlist tool on the songs of a playlist that is open and
    /// fully loaded.
    pub(super) fn playlist_tool(&mut self, id: &str, tool: crate::model::PlaylistTool) {
        use crate::model::{PlaylistTool, SortBy};
        let locale = self.locale;
        let Some(page) = self.playlist_pages.get(id) else {
            self.actions
                .push(Action::Open(Page::Playlist(id.to_owned())));
            self.toast(gettext(locale, "Open the playlist first, then try again."));
            return;
        };
        let rows = &page.items.items;
        let complete = page
            .items
            .total
            .is_some_and(|total| rows.len() as u32 >= total)
            && page.items.base_offset == 0;
        if !complete {
            self.actions
                .push(Action::Open(Page::Playlist(id.to_owned())));
            self.toast(gettext(
                locale,
                "Scroll to the end of the playlist so all its songs are loaded, then try again.",
            ));
            return;
        }
        let name = page
            .playlist
            .get()
            .map(|playlist| playlist.name.clone())
            .unwrap_or_default();
        let mut items: Vec<(u32, &crate::api::models::PlaylistItem, &PlayableItem)> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| row.playable().map(|item| (index as u32, row, item)))
            .filter(|(_, row, _)| !row.is_local)
            .collect();
        match tool {
            PlaylistTool::Copy => {
                let uris = items
                    .iter()
                    .map(|(_, _, item)| item.uri().to_owned())
                    .collect();
                self.actions.push(Action::CreatePlaylist {
                    name: gettext(locale, "{name} (copy)").replace("{name}", &name),
                    public: false,
                    add_uris: uris,
                });
            }
            PlaylistTool::SortedCopy(by) => {
                let key = |item: &PlayableItem| -> String {
                    match item {
                        PlayableItem::Track(track) => match by {
                            SortBy::Title => track.name.to_lowercase(),
                            SortBy::Artist => {
                                format!("{} {}", track.artist_names(), track.name).to_lowercase()
                            }
                            SortBy::Album => track
                                .album
                                .as_ref()
                                .map(|album| {
                                    format!("{} {:04}", album.name, track.track_number.unwrap_or(0))
                                })
                                .unwrap_or_default()
                                .to_lowercase(),
                            SortBy::NewestAdded => String::new(),
                        },
                        PlayableItem::Episode(episode) => episode.name.to_lowercase(),
                    }
                };
                if by == SortBy::NewestAdded {
                    items.sort_by(|a, b| b.1.added_at.cmp(&a.1.added_at));
                } else {
                    items.sort_by_cached_key(|(_, _, item)| key(item));
                }
                let uris = items
                    .iter()
                    .map(|(_, _, item)| item.uri().to_owned())
                    .collect();
                self.actions.push(Action::CreatePlaylist {
                    name: gettext(locale, "{name} (sorted)").replace("{name}", &name),
                    public: false,
                    add_uris: uris,
                });
            }
            PlaylistTool::CopyInto {
                id: other,
                name: other_name,
            } => {
                let songs = items.iter().map(|(_, _, item)| (*item).clone()).collect();
                self.actions.push(Action::AddToPlaylist {
                    playlist_id: other,
                    playlist_name: other_name,
                    items: songs,
                });
            }
            PlaylistTool::RemoveDuplicates => {
                let mut seen = HashSet::new();
                let mut uris = Vec::new();
                let mut positions = Vec::new();
                for (position, _, item) in &items {
                    if !seen.insert(item.uri().to_owned()) {
                        uris.push(item.uri().to_owned());
                        positions.push(*position);
                    }
                }
                if uris.is_empty() {
                    self.toast(gettext(locale, "No song is in this playlist twice."));
                } else {
                    let count = uris.len() as u32;
                    self.actions.push(Action::RemoveFromPlaylist {
                        playlist_id: id.to_owned(),
                        uris,
                        positions,
                    });
                    self.toast(
                        ngettext(
                            locale,
                            "Removed {count} duplicate",
                            "Removed {count} duplicates",
                            count,
                        )
                        .replace("{count}", &count.to_string()),
                    );
                }
            }
        }
    }

    fn lastfm_client(&self) -> Option<reqwest::blocking::Client> {
        let proxy = self.settings.proxy_config().ok()?;
        crate::http::build_blocking(&proxy, Duration::from_secs(20)).ok()
    }

    /// Starts connecting Last.fm from settings.
    pub fn connect_lastfm(&mut self, ctx: &egui::Context) {
        if let Some(client) = self.lastfm_client() {
            crate::lastfm::connect(
                client,
                std::sync::Arc::clone(&self.lastfm_connecting),
                ctx.clone(),
            );
        }
    }

    /// Each frame: the Discord status and Last.fm's now playing follow the
    /// song, and a finished Last.fm connection is kept.
    /// Where the song is on the lyrics' clock, with the listener's
    /// correction for this song.
    pub fn lyrics_position(&self, now: &NowPlaying) -> u32 {
        shifted(now.position_ms, self.lyrics_shift(&now.uri))
    }

    /// Where in the song a line timed `at_ms` is sung.
    pub fn sung_at(&self, uri: &str, at_ms: u32) -> u32 {
        shifted(at_ms, -self.lyrics_shift(uri))
    }

    pub fn lyrics_shift(&self, uri: &str) -> i32 {
        self.settings.lyrics_timing.get(uri).copied().unwrap_or(0)
    }

    /// Shows this song's lyrics `by` milliseconds sooner than now (later
    /// when negative); 0 forgets the correction.
    pub fn shift_lyrics(&mut self, uri: &str, by: i32) {
        const MOST: i32 = 30_000;
        let shift = if by == 0 {
            0
        } else {
            (self.lyrics_shift(uri) + by).clamp(-MOST, MOST)
        };
        if shift == 0 {
            self.settings.lyrics_timing.remove(uri);
        } else {
            self.settings.lyrics_timing.insert(uri.to_owned(), shift);
        }
        self.lyrics_line_shown = None;
        self.mark_settings_dirty();
    }

    pub(super) fn edit_theme(&mut self) {
        let current = self.settings.custom_theme.clone();
        // The palettes that come with the app stay as they are: changing
        // one makes a new theme.
        let own = current.clone().filter(|file| {
            !fastframe_theme::presets::contains(file) && file != fastframe_theme::omarchy::FILENAME
        });
        let name = own.as_deref().map_or_else(
            || gettext(self.locale, "My theme").into_owned(),
            |file| fastframe_theme::display_name(file).to_owned(),
        );
        self.theme_draft = Some(crate::theme_draft::Draft {
            name,
            file: own,
            colours: crate::theme_draft::Colours::of(&self.palette),
        });
        self.dialog = Some(Dialog::ThemeEditor);
    }

    pub(super) fn save_theme(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.theme_draft.take() else {
            return;
        };
        self.dialog = None;
        let palette = draft.colours.palette();
        let same_name = draft
            .file
            .as_deref()
            .is_some_and(|file| fastframe_theme::display_name(file) == draft.name.trim());
        let file = match draft.file {
            Some(file) if same_name => file,
            // A new name keeps the old theme too.
            _ => {
                let taken: Vec<&str> = self
                    .custom_themes
                    .themes()
                    .iter()
                    .map(|theme| theme.filename.as_str())
                    .collect();
                crate::theme_draft::file_name(&draft.name, &taken)
            }
        };
        self.wear_new_theme(file, palette, ctx);
    }

    /// Wears a theme and writes it to the themes folder as `file`.
    pub(super) fn wear_new_theme(&mut self, file: String, palette: Palette, ctx: &egui::Context) {
        let path = self.dirs.config.join("themes").join(&file);
        self.wear_theme(
            theme::CustomTheme {
                filename: file,
                palette,
            },
            ctx,
        );
        self.on_theme_file(ctx, move || {
            ThemeFile::Saved(write_theme(&path, &crate::theme_draft::encode(&palette)))
        });
    }

    pub(super) fn import_theme(&mut self, path: std::path::PathBuf, ctx: &egui::Context) {
        let folder = self.dirs.config.join("themes");
        let taken: Vec<String> = self
            .custom_themes
            .themes()
            .iter()
            .map(|theme| theme.filename.clone())
            .collect();
        self.on_theme_file(ctx, move || {
            ThemeFile::Imported(read_theme(&path, &folder, &taken))
        });
    }

    /// Shows a theme exactly as it was made, with nothing laid over it.
    pub(super) fn wear_theme(&mut self, theme: theme::CustomTheme, ctx: &egui::Context) {
        self.settings.custom_theme = Some(theme.filename.clone());
        self.settings.custom_theme_cache = Some(theme);
        self.settings.accent = crate::settings::AccentChoice::Logo;
        self.settings.pure_black = false;
        self.mark_settings_dirty();
        ctx.set_theme(self.theme_preference());
    }

    fn on_theme_file(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce() -> ThemeFile + Send + 'static,
    ) {
        let (done, ctx) = (Arc::clone(&self.theme_files), ctx.clone());
        let _ = std::thread::Builder::new()
            .name("theme-file".into())
            .spawn(move || {
                let result = work();
                if let Ok(mut done) = done.lock() {
                    done.push(result);
                }
                ctx.request_repaint();
            });
    }

    fn take_theme_files(&mut self, ctx: &egui::Context) {
        let done = match self.theme_files.lock() {
            Ok(mut done) => std::mem::take(&mut *done),
            Err(_) => return,
        };
        for file in done {
            match file {
                ThemeFile::Saved(Ok(())) => self.actions.push(Action::ReloadThemes),
                ThemeFile::Imported(Ok(theme)) => {
                    let name = fastframe_theme::display_name(&theme.filename).to_owned();
                    self.wear_theme(theme, ctx);
                    self.actions.push(Action::ReloadThemes);
                    self.toast(
                        gettext(self.locale, "Added the theme {name}").replace("{name}", &name),
                    );
                }
                ThemeFile::Saved(Err(error)) => {
                    log::warn!("the theme could not be saved: {error}");
                    self.toast_error(
                        gettext(self.locale, "The theme could not be saved.").into_owned(),
                    );
                }
                ThemeFile::Imported(Err(error)) => {
                    log::warn!("the dropped theme could not be read: {error}");
                    self.toast_error(
                        gettext(self.locale, "That file is not a Spotimir theme.").into_owned(),
                    );
                }
            }
        }
    }

    /// Keeps the window's font the one chosen in settings.
    pub(super) fn sync_interface_font(&mut self, ctx: &egui::Context) {
        self.take_theme_files(ctx);
        let wanted = self.settings.interface_font.clone();
        let font = &mut self.interface_font;
        if let Ok(mut arrived) = font.arrived.lock()
            && let Some((name, faces)) = arrived.take()
        {
            font.held = Some((name, faces));
        }
        if font.shown == wanted {
            return;
        }
        let Some(name) = wanted else {
            theme::set_interface_font(ctx, None);
            font.shown = None;
            return;
        };
        if let Some((held, faces)) = &font.held
            && *held == name
        {
            // A family that is gone leaves Inter.
            theme::set_interface_font(ctx, faces.as_ref());
            font.shown = Some(name);
            ctx.request_repaint();
        } else if font.loading.as_ref() != Some(&name) {
            font.loading = Some(name.clone());
            let (arrived, ctx) = (Arc::clone(&font.arrived), ctx.clone());
            crate::user_font::load(name.clone(), move |faces| {
                if let Ok(mut arrived) = arrived.lock() {
                    *arrived = Some((name, faces));
                }
                ctx.request_repaint();
            });
        }
    }

    /// Whether the lyrics held (or on their way) are this song's.
    pub fn lyrics_are_for(&self, uri: &str) -> bool {
        self.lyrics_uri.as_deref() == Some(uri)
    }

    pub(super) fn update_extras(&mut self) {
        // The floating window needs each song's words with no panel open.
        // Once per song: a failure has its own retries.
        if self.settings.desktop_lyrics
            && let Some(now) = self.now_playing()
            && (!self.lyrics_are_for(&now.uri) || matches!(self.lyrics, Loadable::NotLoaded))
        {
            self.request_lyrics();
        }
        let connected =
            self.lastfm_connecting.lock().ok().and_then(|mut state| {
                match std::mem::take(&mut *state) {
                    crate::lastfm::Connecting::Connected(session) => Some(session),
                    other => {
                        *state = other;
                        None
                    }
                }
            });
        if let Some(session) = connected {
            self.settings.lastfm = Some(session);
            self.settings_dirty = true;
        }
        let now = self
            .now_playing()
            .filter(|now| !now.resuming && !now.is_episode);
        let artists = |now: &NowPlaying| {
            now.artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        // Sent when the song, play or pause, or the setting changes, not as
        // the position moves.
        let key = now
            .as_ref()
            .filter(|now| now.playing && self.settings.discord_status)
            .map(|now| now.uri.clone());
        // Who is in the jam changes the status as a new song does.
        let party = self.jam_party();
        let key = key.map(|uri| (uri, party.clone()));
        if key == self.discord_shown {
        } else if self.settings.discord_status {
            self.discord_shown = key;
            crate::discord::show(now.as_ref().filter(|now| now.playing).map(|now| {
                let started =
                    jiff::Timestamp::now().as_second() - i64::from(now.position_ms / 1000);
                crate::discord::Presence {
                    title: now.title.clone(),
                    artists: artists(now),
                    album: now.album_name.clone(),
                    art: now
                        .art_url
                        .clone()
                        .filter(|url| url.starts_with("https://")),
                    span: Some((started, started + i64::from(now.duration_ms / 1000))),
                    party: party.as_ref().map(|(code, size)| {
                        crate::discord::Party::new(code, *size, crate::jam::MOST_MEMBERS as u32)
                    }),
                }
            }));
        } else {
            self.discord_shown = None;
            crate::discord::show(None);
        }
        let playing_uri = now
            .as_ref()
            .filter(|now| now.playing)
            .map(|now| now.uri.clone());
        if playing_uri != self.lastfm_now_playing {
            self.lastfm_now_playing = playing_uri;
            if let (Some(now), Some(session)) =
                (now.filter(|now| now.playing), self.settings.lastfm.clone())
                && let Some(artist) = now.artists.first()
                && let Some(client) = self.lastfm_client()
            {
                crate::lastfm::now_playing(
                    client,
                    session,
                    crate::lastfm::Song {
                        artist: artist.name.clone(),
                        title: now.title.clone(),
                        album: now.album_name.clone(),
                        duration_ms: now.duration_ms,
                        started: jiff::Timestamp::now().as_second(),
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_move_both_ways_without_leaving_the_song() {
        assert_eq!(shifted(1_000, 250), 1_250);
        assert_eq!(shifted(1_000, -250), 750);
        assert_eq!(shifted(100, -250), 0);
    }

    #[test]
    fn a_dropped_theme_is_copied_and_anything_else_refused() {
        let root = std::env::temp_dir().join(format!("spotimir-theme-{}", std::process::id()));
        let folder = root.join("themes");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("Sunset.json");
        let palette = Palette::light();
        std::fs::write(&file, crate::theme_draft::encode(&palette)).unwrap();
        let theme = read_theme(&file, &folder, &["Sunset.json".to_owned()]).unwrap();
        assert_eq!(theme.filename, "Sunset 2.json");
        assert_eq!(theme.palette.window, palette.window);
        assert!(folder.join("Sunset 2.json").is_file());
        std::fs::write(&file, "{\"name\":\"something else\"}").unwrap();
        assert!(read_theme(&file, &folder, &[]).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
