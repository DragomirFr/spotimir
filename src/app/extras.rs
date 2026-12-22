//! Spotimir's additions to the app: stats, Discord and Last.fm.

use super::*;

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
