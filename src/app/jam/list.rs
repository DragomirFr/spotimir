//! A playlist, an album or Liked Songs played in a jam.
//!
//! The jam's queue holds single songs and only so many from each person, so
//! the list stays on this computer, which adds its songs a few at a time as
//! they are played. Other people's songs still get their turn in between.

use super::*;

/// How many of the list's songs wait in the jam's queue at once.
const AHEAD: usize = 5;
/// Songs of one's own in the queue above which the list waits, below what
/// the database takes from one person.
const MOST_OWN: usize = 20;
/// How many songs are read ahead of the ones being added.
const READ_AHEAD: usize = 50;
/// How many songs a shuffled list is mixed from.
const MIXED_FROM: usize = 500;
/// How long a shuffled list is read before it begins with what is there.
const MIX_WAIT: Duration = Duration::from_secs(3);
/// How long an added song may take to show up in the queue.
const LANDING: Duration = Duration::from_secs(8);
/// How long a list may go without another song before it is taken as over.
const STUCK: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Playlist(String),
    Album(String),
    Liked,
    /// Songs handed over with the action, all known from the start.
    Songs,
}

/// A song of the list that was added to the jam's queue.
struct Added {
    uri: String,
    at: Instant,
    seen: bool,
}

/// The list being played, and how far it has come.
pub(super) struct JamList {
    source: Source,
    shuffle: bool,
    /// Those read and not yet added, in the order they go.
    songs: VecDeque<Song>,
    /// How many of the source's rows have been read.
    read: usize,
    /// The song that was picked in the list. Rows up to it are skipped, or
    /// only it is when the list is shuffled, as it goes first itself.
    after: Option<String>,
    picked: bool,
    /// No more rows are to come.
    done: bool,
    mixed: bool,
    /// The first song is to play at once instead of being queued.
    start: bool,
    any: bool,
    added: Vec<Added>,
    since: Instant,
    progress: Instant,
    /// The song whose title is being looked up.
    asked: Option<(String, Instant)>,
}

impl JamList {
    fn new(source: Source, shuffle: bool) -> Self {
        Self {
            source,
            shuffle,
            songs: VecDeque::new(),
            read: 0,
            after: None,
            picked: false,
            done: false,
            mixed: !shuffle,
            start: false,
            any: false,
            added: Vec::new(),
            since: Instant::now(),
            progress: Instant::now(),
            asked: None,
        }
    }

    fn page(&self) -> Option<Page> {
        match &self.source {
            Source::Playlist(id) => Some(Page::Playlist(id.clone())),
            Source::Album(id) => Some(Page::Album(id.clone())),
            Source::Liked => Some(Page::LikedSongs),
            Source::Songs => None,
        }
    }

    /// Takes in a row, which is `None` where no song can be played.
    fn take(&mut self, song: Option<Song>) {
        self.read += 1;
        let Some(song) = song else { return };
        if self.after.as_ref() == Some(&song.uri) {
            self.after = None;
        } else if self.after.is_none() || self.shuffle {
            // Rows that arrive after the mixing go anywhere among the rest.
            if self.shuffle && self.mixed {
                let at = rand::random_range(0..=self.songs.len());
                self.songs.insert(at, song);
            } else {
                self.songs.push_back(song);
            }
        }
    }

    fn mix(&mut self) {
        use rand::seq::SliceRandom;
        let first = usize::from(self.picked).min(self.songs.len());
        self.songs.make_contiguous()[first..].shuffle(&mut rand::rng());
        self.mixed = true;
    }
}

fn playable_song(item: &PlayableItem) -> Option<Song> {
    let gone = matches!(item, PlayableItem::Track(track)
        if track.is_local || track.is_playable == Some(false));
    (!gone && shareable(item.uri())).then(|| song_of(item))
}

impl App {
    /// The list an action would play, or `None` when it plays one song or
    /// something a jam can't take, such as an artist.
    pub(super) fn jam_list_of(&self, action: &Action) -> Option<JamList> {
        let shuffle = self
            .now_playing()
            .map_or(self.shuffle_wanted, |now| now.shuffle);
        let context = |uri: &str, shuffle| {
            let source = if uri.ends_with(":collection") {
                Source::Liked
            } else {
                let id = util::uri_id(uri)?.to_owned();
                match util::uri_kind(uri)? {
                    "playlist" => Source::Playlist(id),
                    "album" => Source::Album(id),
                    _ => return None,
                }
            };
            Some(JamList::new(source, shuffle))
        };
        let songs = |uris: &[String], index: usize, shuffle: bool| {
            let mut list = JamList::new(Source::Songs, shuffle);
            let from = if shuffle { 0 } else { index };
            list.songs = uris
                .iter()
                .skip(from)
                .filter(|uri| shareable(uri))
                .map(|uri| song_of(&self.optimistic_queue_item(uri, "")))
                .collect();
            list.done = true;
            Some(list)
        };
        let begin_with = |list: &mut JamList, uri: &str| {
            if !shareable(uri) {
                return;
            }
            if list.source == Source::Songs {
                // Only a shuffled list still has other songs before it.
                if let Some(at) = list.songs.iter().position(|song| song.uri == uri)
                    && let Some(song) = list.songs.remove(at)
                {
                    list.songs.push_front(song);
                }
            } else {
                list.songs
                    .push_front(song_of(&self.optimistic_queue_item(uri, "")));
                list.after = Some(uri.to_owned());
            }
            list.picked = true;
        };
        match action {
            Action::ShufflePlay(uri) => context(uri, true),
            Action::PlaySearchMatch { uri, .. } => context(uri, shuffle),
            Action::PlayContext {
                uri,
                offset_uri,
                offset_index,
            } => {
                let mut list = context(uri, shuffle)?;
                match (offset_uri, offset_index) {
                    (Some(uri), _) => begin_with(&mut list, uri),
                    (None, Some(index)) if !shuffle => list.read = *index as usize,
                    _ => {}
                }
                Some(list)
            }
            Action::PlayUris { uris, index } if uris.len() > 1 => {
                songs(uris, *index as usize, shuffle)
            }
            Action::PlayFromRow {
                context: row,
                uri,
                index,
            } => {
                let mut list = match row {
                    RowContext::Context { uri, .. } => context(uri, shuffle)?,
                    RowContext::Uris(uris) | RowContext::View { uris, .. } => {
                        let index = *index as usize;
                        let index = if uri.is_empty() || uris.get(index) == Some(uri) {
                            index
                        } else {
                            uris.iter().position(|held| held == uri).unwrap_or(index)
                        };
                        songs(uris, index, shuffle)?
                    }
                    RowContext::Queue => return None,
                };
                begin_with(&mut list, uri);
                Some(list)
            }
            _ => None,
        }
    }

    /// Plays `list` in the jam: at once with the controls, otherwise after
    /// what waits already.
    pub(super) fn jam_start_list(&mut self, mut list: JamList, ctx: &egui::Context) {
        let Some(may) = self
            .jam
            .room
            .as_ref()
            .map(|room| core::may(room, &self.jam.me))
        else {
            return;
        };
        if !may.add {
            self.toast(gettext(
                self.locale,
                "Only the host adds songs to this Jam.",
            ));
            return;
        }
        self.jam_stop_list();
        list.start = may.control || self.jam_host();
        if !list.start {
            self.toast(gettext(
                self.locale,
                "Adding it to the Jam, a few songs at a time.",
            ));
        }
        self.jam.list = Some(list);
        self.jam_feed(ctx);
        ctx.request_repaint();
    }

    /// Ends the list and takes its songs that still wait off the queue.
    pub(super) fn jam_stop_list(&mut self) {
        let Some(list) = self.jam.list.take() else {
            return;
        };
        let Some(room) = &mut self.jam.room else {
            return;
        };
        // The settled next song is already on its way everywhere.
        let next = room.play.as_ref().and_then(|play| play.next_key.clone());
        let mut keys = Vec::new();
        for added in &list.added {
            let key = room
                .queue
                .iter()
                .find(|(key, entry)| {
                    entry.by == self.jam.me
                        && entry.song.uri == added.uri
                        && Some(*key) != next.as_ref()
                })
                .map(|(key, _)| key.clone());
            if let Some(key) = key
                && let Some(entry) = room.queue.remove(&key)
            {
                self.jam.gone.push((key.clone(), entry.at, Instant::now()));
                keys.push(key);
            }
        }
        for key in keys {
            self.jam_send(Send::RemoveSong(key));
        }
    }

    /// The name of the list being played in the jam from here.
    pub fn jam_list_name(&self) -> Option<String> {
        let list = self.jam.list.as_ref()?;
        let name = match &list.source {
            Source::Playlist(id) => self
                .playlist_pages
                .get(id)
                .and_then(|page| page.playlist.get())
                .map(|playlist| playlist.name.clone()),
            Source::Album(id) => self
                .album_pages
                .get(id)
                .and_then(|page| page.album.get())
                .map(|album| album.name.clone()),
            Source::Liked => Some(gettext(self.locale, "Liked Songs").into_owned()),
            Source::Songs => None,
        };
        Some(
            name.filter(|name| !name.is_empty())
                .unwrap_or_else(|| gettext(self.locale, "Your list").into_owned()),
        )
    }

    /// Adds the list's next songs to the jam as there is room for them.
    pub(super) fn jam_feed(&mut self, ctx: &egui::Context) {
        if self.jam.status != JamStatus::In {
            return;
        }
        let Some(mut list) = self.jam.list.take() else {
            return;
        };
        if self.jam_feed_from(&mut list, ctx) {
            self.jam.list = Some(list);
        }
    }

    /// `false` once the list is over.
    fn jam_feed_from(&mut self, list: &mut JamList, ctx: &egui::Context) -> bool {
        let Some(room) = &self.jam.room else {
            return true;
        };
        let me = &self.jam.me;
        let may = core::may(room, me);
        if !may.add {
            self.toast(gettext(
                self.locale,
                "Only the host adds songs to this Jam.",
            ));
            return false;
        }
        let own = room.queue.values().filter(|entry| entry.by == *me);
        let waiting = own.clone().count();
        list.added.retain_mut(|added| {
            let here = own.clone().any(|entry| entry.song.uri == added.uri);
            added.seen |= here;
            here || (!added.seen && added.at.elapsed() < LANDING)
        });
        let full = room.queue.len() >= crate::jam::MOST_QUEUED;

        self.jam_read_list(list);
        if !list.mixed {
            if !list.done && list.songs.len() < MIXED_FROM && list.since.elapsed() < MIX_WAIT {
                ctx.request_repaint_after(STEP);
                return true;
            }
            if !list.songs.is_empty() {
                list.mix();
            }
        }
        let Some(front) = list.songs.front() else {
            if !list.done {
                ctx.request_repaint_after(STEP);
                return true;
            }
            if !list.any {
                self.toast_error(gettext(
                    self.locale,
                    "Couldn't find any songs to play in that list.",
                ));
            }
            // Kept while its songs wait, so it can still be stopped.
            return !list.added.is_empty();
        };
        if !list.start {
            // One after the other, so they land in their order.
            if list.added.iter().any(|added| !added.seen) {
                ctx.request_repaint_after(STEP);
                return true;
            }
            if list.added.len() >= AHEAD || waiting >= MOST_OWN || full {
                return true;
            }
        }
        // The others need a song's title, and its length says when it ends.
        if front.title.is_empty() || front.ms == 0 {
            let uri = front.uri.clone();
            let known = song_of(&self.optimistic_queue_item(&uri, ""));
            if known.title.is_empty() || known.ms == 0 {
                let asked = list.asked.as_ref().filter(|(asked, _)| *asked == uri);
                let waited = asked.map(|(_, at)| at.elapsed());
                if waited.is_none() {
                    if util::uri_kind(&uri) == Some("track")
                        && let Some(id) = util::uri_id(&uri).map(str::to_owned)
                        && self.track_requests.insert(id.clone())
                    {
                        self.backend.api(ApiRequest::Track { id });
                    }
                    list.asked = Some((uri, Instant::now()));
                }
                if waited.is_some_and(|waited| waited > LOOK_UP) {
                    // Never found: the list goes on without it.
                    list.songs.pop_front();
                }
                ctx.request_repaint_after(STEP);
                return true;
            }
            list.songs[0] = known;
        }
        let Some(song) = list.songs.pop_front() else {
            return true;
        };
        list.any = true;
        if std::mem::take(&mut list.start) {
            let now = self.jam_now();
            if let Some(room) = self.jam.room.clone() {
                self.jam.paused_here = false;
                self.jam_set_song(&room, song, self.jam.me.clone(), now);
            }
        } else {
            list.added.push(Added {
                uri: song.uri.clone(),
                at: Instant::now(),
                seen: false,
            });
            self.jam_send(Send::AddSongs(vec![song]));
        }
        ctx.request_repaint_after(STEP);
        true
    }

    /// Takes in the rows that have arrived, and asks for more when few are
    /// left.
    fn jam_read_list(&mut self, list: &mut JamList) {
        let enough = if list.shuffle { MIXED_FROM } else { READ_AHEAD };
        let Some(page) = list.page().filter(|_| !list.done) else {
            return;
        };
        if list.songs.len() >= enough {
            list.progress = Instant::now();
            return;
        }
        self.ensure_loaded(page.clone());
        let before = list.read;
        let (complete, failed, begun, from_middle) = match &list.source {
            Source::Playlist(id) => {
                let Some(page) = self.playlist_pages.get(id) else {
                    return;
                };
                let rows = &page.items;
                if rows.base_offset == 0 {
                    for row in rows.items.iter().skip(list.read) {
                        list.take(
                            row.playable()
                                .filter(|_| !row.is_local)
                                .and_then(playable_song),
                        );
                    }
                }
                (
                    rows.is_complete(),
                    rows.error.is_some(),
                    rows.loaded_once,
                    rows.base_offset > 0,
                )
            }
            Source::Album(id) => {
                let Some(page) = self.album_pages.get(id) else {
                    return;
                };
                let rows = &page.tracks;
                let art = page
                    .album
                    .get()
                    .and_then(|album| crate::api::models::pick_image(&album.images, 300));
                if rows.base_offset == 0 {
                    for track in rows.items.iter().skip(list.read) {
                        let song = playable_song(&PlayableItem::Track(track.clone()));
                        list.take(song.map(|song| Song {
                            art: song.art.or_else(|| art.map(str::to_owned)),
                            ..song
                        }));
                    }
                }
                (
                    rows.is_complete(),
                    rows.error.is_some() || matches!(page.album, Loadable::Failed(_)),
                    rows.loaded_once,
                    rows.base_offset > 0,
                )
            }
            Source::Liked => {
                let rows = &self.library.liked;
                for saved in rows.items.iter().skip(list.read) {
                    list.take(playable_song(&PlayableItem::Track(saved.track.clone())));
                }
                (
                    rows.is_complete(),
                    rows.error.is_some(),
                    rows.loaded_once,
                    false,
                )
            }
            Source::Songs => return,
        };
        if list.read > before {
            list.progress = Instant::now();
        }
        if complete || failed || list.progress.elapsed() > STUCK {
            list.done = true;
        } else if from_middle {
            // Shown from a row in its middle; the list is read from the top.
            match &list.source {
                Source::Playlist(id) => self.load_playlist_items_at(&id.clone(), 0),
                Source::Album(id) => {
                    if let Some(page) = self.album_pages.get_mut(id) {
                        self.load_generation = self.load_generation.wrapping_add(1);
                        page.generation = self.load_generation;
                        page.tracks.reset();
                    }
                    self.load_more(page);
                }
                _ => {}
            }
        } else if begun && list.songs.len() < enough {
            self.load_more(page);
        }
    }
}

#[cfg(feature = "demo")]
impl App {
    /// Shows `id` as the playlist played in the jam, for the demo.
    pub fn demo_jam_list(&mut self, id: &str) {
        let mut list = JamList::new(Source::Playlist(id.to_owned()), false);
        list.done = true;
        list.any = true;
        list.added.push(Added {
            uri: String::new(),
            at: Instant::now(),
            seen: false,
        });
        self.jam.list = Some(list);
    }
}
