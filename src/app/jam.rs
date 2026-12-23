//! Joins a jam, or a friend listened along to, to the player.

use super::*;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::jam::{
    Command as Send, Config, Play, Room, Rules, Song, Trouble, Uid, core, net::Handle,
};

mod list;
pub mod social;

/// What the jam buttons ask for.
#[derive(Clone, Debug)]
pub enum JamAction {
    TogglePanel,
    Start,
    Join(String),
    Leave,
    End,
    CopyCode,
    CopyLink,
    /// Join the jam a link was opened for, out of the one here if need be.
    AcceptInvite,
    DeclineInvite,
    Remove(String),
    Vote {
        key: String,
        on: bool,
    },
    VoteSkip(bool),
    React(&'static str),
    /// Say this in the chat.
    Say(String),
    /// Show the song playing in the chat.
    SaySong,
    /// Take this message away.
    Unsay(String),
    /// Add a song from the chat to the queue.
    AddSong(Song),
    Friend(crate::jam::friends::Do),
    /// Ask a friend into the jam here, or a new one.
    Invite(Uid),
    /// Go to the jam a friend is in.
    JoinFriend(String),
    /// Copy one's own friend code.
    CopyFriendCode,
    Kick(Uid),
    MakeHost(Uid),
    SetRules(Rules),
    Rename(String),
    /// Play what a friend plays, as they play it.
    ListenAlong {
        user_uri: String,
        name: String,
    },
    StopListening,
    /// Stop playing the playlist or album played in the jam from here.
    StopList,
    /// Put the settled next song first in this computer's queue.
    Preload(Box<PlayableItem>),
}

/// A friend being listened along to.
#[derive(Clone, Debug, PartialEq)]
pub struct Following {
    pub user_uri: String,
    pub name: String,
    /// They share it from Spotimir, so it is in step to a fraction of a
    /// second; otherwise it follows Spotify's listening activity, which is
    /// a few seconds late.
    pub exact: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JamStatus {
    #[default]
    Out,
    Entering,
    In,
    Reconnecting,
}

/// Everything the panel shows.
#[derive(Default)]
pub struct Jam {
    pub panel: bool,
    pub status: JamStatus,
    pub code: String,
    pub me: Uid,
    pub room: Option<Box<Room>>,
    /// Why the last jam ended or couldn't be entered.
    pub trouble: Option<Trouble>,
    pub code_draft: String,
    /// The code of the jam whose link was opened, until it is answered: a
    /// page can open a link by itself, so it never joins unasked.
    pub invited: Option<String>,
    /// The jam to join once this one is left.
    join_next: Option<String>,
    pub following: Option<Following>,
    /// The chat and friends.
    pub social: social::Social,
    /// Who listens along to this account now.
    pub listeners: Vec<String>,
    handle: Option<Handle>,
    sync: core::Sync,
    conductor: core::Conductor,
    /// The play this computer is on its way to: somebody else's, or the
    /// host's own next song. The host is only corrected towards this.
    heading: Option<Heading>,
    /// The last play taken up, by its moment and serial.
    taken: Option<(i64, u64)>,
    /// Paused here only, by a guest without the controls.
    paused_here: bool,
    /// The song put first in this computer's queue to follow without a gap.
    preloaded: Option<String>,
    /// One of the jam's own actions is being applied, not the listener's.
    own_action: bool,
    took_host_at: Option<Instant>,
    /// Whether Discord has been asked to say when somebody presses Join.
    discord_ready: bool,
    #[cfg(test)]
    sent: std::cell::RefCell<Vec<Send>>,
    /// What the friend listened along to plays, when they share it.
    beacon: Option<Play>,
    /// The song last started from Spotify's listening activity.
    followed_song: Option<String>,
    /// What was last shared for others to listen along to.
    shared: Option<(String, Option<Play>)>,
    shared_at: Option<Instant>,
    /// Another computer shares this account's music, so this one waits.
    share_refused: Option<Instant>,
    listener_told: Option<Instant>,
    /// Since when nothing needs the connection.
    unused_since: Option<Instant>,
    /// When Spotify last agreed that the friend plays something else than
    /// what is shared in their name.
    doubted_since: Option<Instant>,
    /// The song asked for here that hasn't been reported as playing yet.
    awaited: Option<(String, Instant)>,
    /// What was set here, shown until the database answers with it.
    pending: Option<(Play, Instant)>,
    /// Queue entries taken off here, by key and when they were added, as a
    /// key is used again. Hidden until the database agrees.
    gone: Vec<(String, i64, Instant)>,
    /// Whether this computer led at the last look.
    led: bool,
    /// The song that played here at the last look at the queue.
    queue_seen_for: Option<String>,
    /// Repeat as it was before the jam turned it off.
    repeat_before: Option<RepeatMode>,
    /// The song last asked for without a player on this computer.
    asked_elsewhere: Option<String>,
    /// Chosen songs whose title and length are still being looked up.
    looking_up: Option<(Vec<Song>, Instant)>,
    /// The playlist or album played in the jam from this computer.
    list: Option<list::JamList>,
}

struct Heading {
    play: Play,
    since: Instant,
}

/// How far off a jam may be before it is corrected.
const IN_STEP_MS: u32 = 250;
/// How long the host's computer is led to a song before it leads again.
const HEADING: Duration = Duration::from_secs(8);
/// How long one song may take to load before the host leads again.
const LONG_LOAD: Duration = Duration::from_secs(30);
/// How long a song asked for may take to be reported as playing.
const AWAITED: Duration = Duration::from_secs(12);
/// How long something done here is shown without the database's answer.
const UNANSWERED: Duration = Duration::from_secs(3);
/// How long a chosen song's title is looked up before it is added anyway.
const LOOK_UP: Duration = Duration::from_secs(6);
/// How near its end a song counts as over, when what follows is unexpected.
const AT_END_MS: i64 = 3_000;
/// How often a paused jam is looked after.
const IDLE_STEP: Duration = Duration::from_secs(1);
/// How often a jam is looked after while it plays.
const STEP: Duration = Duration::from_millis(200);
/// A shared position this far off means the listener sought.
const SOUGHT_MS: u32 = 700;

fn song_of(item: &PlayableItem) -> Song {
    let (artists, images) = match item {
        PlayableItem::Track(track) => (
            track.artist_names(),
            track
                .album
                .as_ref()
                .map(|album| album.images.as_slice())
                .unwrap_or_default(),
        ),
        PlayableItem::Episode(episode) => (
            episode
                .show
                .as_ref()
                .map(|show| show.name.clone())
                .unwrap_or_default(),
            episode.images.as_slice(),
        ),
    };
    Song {
        uri: item.uri().to_owned(),
        title: item.name().to_owned(),
        artists,
        art: crate::api::models::pick_image(images, 300).map(str::to_owned),
        ms: item.duration_ms(),
    }
}

fn song_now(now: &NowPlaying) -> Song {
    Song {
        uri: now.uri.clone(),
        title: now.title.clone(),
        artists: now.subtitle.clone(),
        art: now
            .art_url
            .clone()
            .filter(|url| url.starts_with("https://i.scdn.co/")),
        ms: now.duration_ms,
    }
}

/// Whether Spotify's catalogue has it for everybody, unlike a local file.
fn shareable(uri: &str) -> bool {
    matches!(util::uri_kind(uri), Some("track" | "episode"))
}

/// Whether what plays is no longer what was last shared.
fn moved_on(last: Option<&Play>, now: &Play) -> bool {
    last.is_none_or(|last| {
        last.song.uri != now.song.uri
            || last.playing != now.playing
            || core::expected_ms(last, now.at).abs_diff(now.position_ms) > SOUGHT_MS
    })
}

/// The songs an action would queue, or `None` when it queues nothing.
enum Wanted {
    Queue(Vec<Song>),
    Play(Song),
    /// A whole playlist, album or other list of songs.
    List(Box<list::JamList>),
    /// Something a jam can't take, such as an artist.
    Whole,
}

impl App {
    /// Whether this build knows a database and the listener wants jams.
    pub fn jam_available(&self) -> bool {
        self.settings.jam && (Config::load().is_some() || self.offline)
    }

    /// The database's clock, for how long ago something happened.
    pub fn jam_now(&self) -> i64 {
        self.jam
            .handle
            .as_ref()
            .and_then(Handle::server_now)
            .unwrap_or_else(|| jiff::Timestamp::now().as_millisecond())
    }

    /// The name others see.
    pub fn jam_name(&self) -> String {
        self.settings
            .jam_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                self.user
                    .as_ref()
                    .and_then(|user| user.display_name.clone())
            })
            .unwrap_or_else(|| gettext(self.locale, "Listener").into_owned())
    }

    fn in_jam(&self) -> bool {
        matches!(self.jam.status, JamStatus::In | JamStatus::Reconnecting)
    }

    fn jam_host(&self) -> bool {
        self.jam
            .room
            .as_ref()
            .is_some_and(|room| core::is_host(room, &self.jam.me))
    }

    fn jam_send(&self, command: Send) {
        #[cfg(test)]
        self.jam.sent.borrow_mut().push(command.clone());
        if let Some(handle) = &self.jam.handle {
            handle.send(command);
        }
    }

    /// The connection, made when first needed.
    fn jam_connect(&mut self, ctx: &egui::Context) -> bool {
        if self.jam.handle.is_some() {
            return true;
        }
        if self.offline {
            return false;
        }
        let Some(config) = Config::load() else {
            return false;
        };
        let client = self
            .settings
            .proxy_config()
            .ok()
            .and_then(|proxy| crate::http::build_client(&proxy).ok());
        let Some(client) = client else {
            return false;
        };
        let ctx = ctx.clone();
        self.jam.handle = Some(Handle::start(
            config,
            client,
            self.dirs.state.join("jam.json"),
            Arc::new(move || ctx.request_repaint()),
        ));
        true
    }

    pub(super) fn jam_action(&mut self, action: JamAction, ctx: &egui::Context) {
        match action {
            JamAction::TogglePanel => {
                self.jam.panel = !self.jam.panel;
                if self.jam.panel {
                    self.show_queue_panel = false;
                    self.show_lyrics_panel = false;
                    self.show_friends_panel = false;
                } else {
                    self.jam.invited = None;
                }
            }
            JamAction::Start => {
                self.jam.invited = None;
                if self.jam_enter(ctx) {
                    self.jam_send(Send::Create {
                        name: self.jam_name(),
                        rules: Rules::default(),
                    });
                }
            }
            JamAction::Join(code) => {
                self.jam.invited = None;
                if self.jam_enter(ctx) {
                    self.jam_send(Send::Join {
                        code,
                        name: self.jam_name(),
                    });
                }
            }
            JamAction::Leave => {
                self.jam.join_next = None;
                self.jam_send(Send::Leave);
            }
            JamAction::AcceptInvite => {
                if let Some(code) = self.jam.invited.take() {
                    if self.jam.status == JamStatus::Out {
                        self.jam_action(JamAction::Join(code), ctx);
                    } else {
                        self.jam.join_next = Some(code);
                        self.jam_send(Send::Leave);
                    }
                }
            }
            JamAction::DeclineInvite => self.jam.invited = None,
            JamAction::CopyLink => {
                if !self.jam.code.is_empty() {
                    ctx.copy_text(crate::link::jam_link(&self.jam.code));
                    self.toast(gettext(
                        self.locale,
                        "Copied the link. Send it to your friends.",
                    ));
                }
            }
            JamAction::End => self.jam_send(Send::End),
            JamAction::CopyCode => {
                if !self.jam.code.is_empty() {
                    // As the panel shows it; the box it goes in takes both.
                    let code = &self.jam.code;
                    ctx.copy_text(match code.split_at_checked(4) {
                        Some((start, end)) if !end.is_empty() => format!("{start}-{end}"),
                        _ => code.clone(),
                    });
                    self.toast(gettext(
                        self.locale,
                        "Copied the code. Send it to your friends.",
                    ));
                }
            }
            JamAction::Remove(key) => self.jam_send(Send::RemoveSong(key)),
            JamAction::Vote { key, on } => self.jam_send(Send::Vote { key, on }),
            JamAction::VoteSkip(on) => {
                if let Some(serial) = self.jam_play().map(|play| play.serial) {
                    self.jam_send(Send::VoteSkip { serial, on });
                }
            }
            JamAction::Say(text) => self.say(text, None),
            JamAction::SaySong => self.say_song(),
            JamAction::Unsay(place) => self.jam_send(Send::Unsay(place)),
            JamAction::AddSong(song) => {
                self.toast(gettext(self.locale, "Added to the Jam's queue"));
                self.jam_send(Send::AddSongs(vec![song]));
            }
            JamAction::Friend(wish) => self.friend(wish, ctx),
            JamAction::Invite(uid) => self.invite_friend(uid, ctx),
            JamAction::JoinFriend(code) => {
                // Their invitation is answered with it.
                let friends = self.jam.social.friends.as_ref();
                let from = friends.and_then(|friends| {
                    let mut letters = friends.letters.iter();
                    letters.find(|letter| letter.code.as_ref() == Some(&code))
                });
                if let Some(from) = from.map(|letter| letter.from.clone()) {
                    self.friend(crate::jam::friends::Do::Decline(from), ctx);
                }
                if self.in_jam() && self.jam.code == code {
                    self.toast(gettext(self.locale, "You're already in this Jam."));
                } else {
                    self.jam.invited = Some(code);
                    self.jam_action(JamAction::AcceptInvite, ctx);
                }
            }
            JamAction::CopyFriendCode => {
                let friends = self.jam.social.friends.as_ref();
                if let Some(code) = friends.and_then(|friends| friends.code.clone()) {
                    ctx.copy_text(match code.split_at_checked(4) {
                        Some((start, end)) => format!("{start}-{end}"),
                        None => code,
                    });
                    self.toast(gettext(
                        self.locale,
                        "Copied your friend code. Whoever has it can ask to be your friend.",
                    ));
                }
            }
            JamAction::React(emoji) => self.jam_send(Send::React(emoji.to_owned())),
            JamAction::Kick(uid) => self.jam_send(Send::Kick(uid)),
            JamAction::MakeHost(uid) => self.jam_send(Send::MakeHost(uid)),
            JamAction::SetRules(rules) => self.jam_send(Send::SetRules(rules)),
            JamAction::Rename(name) => {
                let name = name.trim().to_owned();
                self.settings.jam_name = (!name.is_empty()).then_some(name);
                self.mark_settings_dirty();
                if self.in_jam() {
                    self.jam_send(Send::Rename(self.jam_name()));
                }
            }
            JamAction::ListenAlong { user_uri, name } => {
                if self.in_jam() {
                    self.toast(gettext(self.locale, "Leave the Jam first to listen along."));
                    return;
                }
                self.stop_following();
                if self.jam_connect(ctx) {
                    self.jam_send(Send::Follow(Some((user_uri.clone(), self.jam_name()))));
                }
                self.jam.sync.reset();
                self.jam.paused_here = false;
                self.jam.following = Some(Following {
                    user_uri,
                    name,
                    exact: false,
                });
                self.refresh_friends();
            }
            JamAction::StopListening => self.stop_following(),
            JamAction::StopList => self.jam_stop_list(),
            JamAction::Preload(item) => self.jam_put_next(*item, ctx),
        }
        ctx.request_repaint();
    }

    /// A jam's link was opened: the panel asks whether to join it.
    pub(super) fn jam_invited(&mut self, code: String) {
        if !self.jam_available() {
            self.toast(gettext(
                self.locale,
                "Jams are switched off. Switch them on in Settings to join.",
            ));
            return;
        }
        self.jam.panel = true;
        self.show_queue_panel = false;
        self.show_lyrics_panel = false;
        self.show_friends_panel = false;
        if self.jam.status != JamStatus::Out && self.jam.code == code {
            self.jam.invited = None;
            self.toast(gettext(self.locale, "You're already in this Jam."));
            return;
        }
        self.jam.trouble = None;
        self.jam.invited = Some(code);
        // A skin's window has no panel to ask in.
        if self.settings.winamp_window {
            self.actions.push(Action::ToggleWinampWindow);
        }
    }

    fn stop_following(&mut self) {
        if self.jam.following.take().is_some() {
            self.jam_send(Send::Follow(None));
        }
        self.jam.beacon = None;
        self.jam.doubted_since = None;
        self.jam.followed_song = None;
        self.jam.paused_here = false;
    }

    /// Shows a jam being entered. `false` when it can't be.
    fn jam_enter(&mut self, ctx: &egui::Context) -> bool {
        if self.jam.status != JamStatus::Out {
            return false;
        }
        self.stop_following();
        self.jam.trouble = None;
        if !self.jam_connect(ctx) {
            self.jam.trouble = Some(Trouble::Offline);
            return false;
        }
        self.jam.status = JamStatus::Entering;
        true
    }

    fn jam_play(&self) -> Option<&Play> {
        self.jam.room.as_ref()?.play.as_ref()
    }

    fn jam_out(&mut self, trouble: Option<Trouble>) {
        self.jam.status = JamStatus::Out;
        self.jam.room = None;
        self.jam.code.clear();
        self.jam.trouble = trouble;
        self.jam.sync.reset();
        self.jam.conductor.reset();
        self.jam.heading = None;
        self.jam.taken = None;
        self.jam.paused_here = false;
        self.jam.pending = None;
        self.jam.gone.clear();
        self.jam.led = false;
        self.jam.awaited = None;
        self.jam.asked_elsewhere = None;
        self.jam.looking_up = None;
        self.jam.list = None;
        self.jam.social.out();
        self.jam_unload_next();
        if let Some(repeat) = self.jam.repeat_before.take() {
            self.set_repeat(repeat);
        }
    }

    /// The song put first in the queue is the jam's, not the listener's: it
    /// isn't theirs to find there after a restart.
    pub(super) fn jam_quit(&mut self) {
        self.jam_unload_next();
        // Says goodbye to the others.
        self.jam.handle = None;
    }

    /// Whether the queue is being changed for the jam and not the listener.
    pub(super) fn jam_preloading(&self) -> bool {
        self.jam.own_action
    }

    /// Each pass of the window's logic, shown or not.
    pub(super) fn sync_jam(&mut self, ctx: &egui::Context) {
        if !self.jam.discord_ready
            && self.settings.discord_join
            && self.settings.discord_status
            && self.jam_available()
            && !self.offline
        {
            self.jam.discord_ready = true;
            #[cfg(windows)]
            crate::discord::register();
            let ctx = ctx.clone();
            crate::discord::on_join(move || ctx.request_repaint());
        }
        // Taken even when it isn't wanted, or it would be followed later.
        if let Some(code) = crate::discord::joined()
            && self.settings.discord_join
            && self.jam.status == JamStatus::Out
            && self.jam_available()
        {
            self.jam.panel = true;
            self.actions.push(Action::ShowWindow);
            self.jam_action(JamAction::Join(code), ctx);
        }
        if !self.settings.jam && self.jam.status != JamStatus::Out {
            self.jam_send(Send::Leave);
            self.jam_out(None);
        }
        if !self.settings.jam {
            self.jam.panel = false;
            self.jam.invited = None;
            self.jam.join_next = None;
        }
        if !self.settings.listen_along {
            self.stop_following();
        }
        let events = self
            .jam
            .handle
            .as_ref()
            .map(Handle::poll)
            .unwrap_or_default();
        for event in events {
            self.jam_event(event);
        }
        if self.jam.status == JamStatus::Out
            && let Some(code) = self.jam.join_next.take()
        {
            self.jam_action(JamAction::Join(code), ctx);
        }
        self.sync_friends(ctx);
        self.share_listening(ctx);
        self.jam_looked_up(ctx);
        self.jam_hang_up(ctx);
        if self.in_jam() {
            self.jam_step(ctx);
            self.jam_feed(ctx);
        } else if self.jam.following.is_some() {
            self.follow_step(ctx);
        }
    }

    fn jam_event(&mut self, event: crate::jam::Event) {
        use crate::jam::Event;
        match event {
            Event::Entered { code, me } => {
                self.jam.status = JamStatus::In;
                self.jam.code = code;
                self.jam.me = me;
                self.jam.code_draft.clear();
                for uid in std::mem::take(&mut self.jam.social.invite_next) {
                    let code = self.jam.code.clone();
                    self.jam_send(Send::Friend(crate::jam::friends::Do::Invite { uid, code }));
                }
                self.jam.sync.reset();
                self.jam.conductor.reset();
                // Repeating one song would hold everybody on it.
                let repeat = self
                    .now_playing_live()
                    .map_or(self.repeat_wanted, |now| now.repeat);
                if repeat != RepeatMode::Off {
                    self.jam.repeat_before = Some(repeat);
                    self.set_repeat(RepeatMode::Off);
                }
            }
            Event::Room(mut room) => {
                self.jam_answered(&room);
                self.jam_keep_own(&mut room);
                self.chat_came(&room);
                if let Some(old) = &self.jam.room {
                    let now = self.jam_now();
                    let before = core::live(old, now);
                    let came: Vec<String> = core::live(&room, now)
                        .into_iter()
                        .filter(|(uid, _)| {
                            *uid != self.jam.me && !before.iter().any(|(old, _)| old == uid)
                        })
                        .map(|(_, member)| member.name.clone())
                        .collect();
                    for name in came {
                        self.toast(
                            // Translators: {name} is a person.
                            gettext(self.locale, "{name} joined the Jam").replace("{name}", &name),
                        );
                    }
                }
                self.jam.room = Some(room);
            }
            Event::Left(trouble) => self.jam_out(trouble),
            Event::Reconnecting(trying) => {
                if self.in_jam() {
                    self.jam.status = if trying {
                        JamStatus::Reconnecting
                    } else {
                        JamStatus::In
                    };
                }
            }
            Event::NotShared => {
                if self.jam.share_refused.is_none() {
                    self.toast(gettext(
                        self.locale,
                        "Spotimir on another computer already lets friends listen along to this account.",
                    ));
                }
                self.jam.share_refused = Some(Instant::now());
            }
            Event::Failed(trouble) => {
                self.jam.pending = None;
                self.jam.gone.clear();
                if self.jam.status == JamStatus::Entering {
                    self.jam_out(Some(trouble));
                } else if self.in_jam() {
                    self.toast(match trouble {
                        Trouble::Refused => {
                            gettext(self.locale, "The host doesn't allow that in this Jam.")
                        }
                        Trouble::Full => gettext(
                            self.locale,
                            "You have as many songs in this Jam's queue as fit. Add more once some have played.",
                        ),
                        _ => gettext(self.locale, "That didn't reach the Jam. Try again."),
                    });
                }
            }
            Event::Friends(friends) => self.friends_came(friends),
            Event::Told(told) => self.friend_told(told),
            Event::Followed(beacon) => {
                let play = beacon.and_then(|beacon| beacon.play);
                self.jam.beacon = play;
            }
            Event::Listeners(names) => {
                for name in &names {
                    // One a while: a listener who keeps changing their name
                    // mustn't fill the screen.
                    let quiet = self
                        .jam
                        .listener_told
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(20));
                    if !quiet && !self.jam.listeners.contains(name) {
                        self.jam.listener_told = Some(Instant::now());
                        self.toast(
                            // Translators: {name} is a person.
                            gettext(self.locale, "{name} is listening along with you")
                                .replace("{name}", name),
                        );
                    }
                }
                self.jam.listeners = names;
            }
        }
    }

    /// Lets go of the connection once nothing has needed it for a while.
    fn jam_hang_up(&mut self, ctx: &egui::Context) {
        let used = self.jam.status != JamStatus::Out
            || self.jam.following.is_some()
            || self.jam.shared.is_some()
            || self.friends_needed();
        if used || self.jam.handle.is_none() {
            self.jam.unused_since = None;
            return;
        }
        let since = *self.jam.unused_since.get_or_insert_with(Instant::now);
        let left = Duration::from_secs(30).saturating_sub(since.elapsed());
        if left.is_zero() {
            self.jam.handle = None;
            self.jam.social.forget_connection();
            self.jam.unused_since = None;
        } else {
            ctx.request_repaint_after(left);
        }
    }

    /// Whether what is shared in the friend's name can be theirs. Nothing
    /// proves who shares it, so it isn't followed while Spotify itself has
    /// been saying for a minute that the friend plays something else now.
    fn beacon_believed(&mut self, play: &Play) -> bool {
        let other = self.jam.following.as_ref().is_some_and(|following| {
            self.friends.get().is_some_and(|friends| {
                friends.iter().any(|friend| {
                    friend.user_uri == following.user_uri
                        && friend.playing
                        && friend.track_uri != play.song.uri
                })
            })
        });
        if !other {
            self.jam.doubted_since = None;
            return true;
        }
        let since = *self.jam.doubted_since.get_or_insert_with(Instant::now);
        since.elapsed() < Duration::from_secs(60)
    }

    /// What this computer plays, and whether it is still loading it.
    fn jam_local(&mut self) -> (Option<NowPlaying>, bool) {
        let live = self.now_playing_live();
        // The song before is reported until the one asked for has begun.
        if let Some((uri, at)) = &self.jam.awaited
            && (at.elapsed() > AWAITED || live.as_ref().is_some_and(|now| now.uri == *uri))
        {
            self.jam.awaited = None;
        }
        let loading = self.jam.awaited.is_some()
            || live.as_ref().is_some_and(|now| now.loading)
            || self.queued_play.is_some()
            || self.requested_track_preview().is_some();
        (live, loading)
    }

    /// Whether the database now has what was done here. Only to be asked of
    /// a room that came from there: the one shown here already has it.
    fn jam_answered(&mut self, room: &Room) {
        let Some((mine, _)) = &self.jam.pending else {
            return;
        };
        let answered = room.play.as_ref().is_some_and(|play| {
            play.serial > mine.serial
                || (play.serial == mine.serial && play.at == mine.at && play.by == mine.by)
        });
        if answered {
            self.jam.pending = None;
        }
    }

    /// Keeps what was just done here in a room from before the database had
    /// it, so nothing flickers back.
    fn jam_keep_own(&mut self, room: &mut Room) {
        match &self.jam.pending {
            Some((_, at)) if at.elapsed() > UNANSWERED => self.jam.pending = None,
            Some((mine, _)) => room.play = Some(mine.clone()),
            None => {}
        }
        // Kept for a while even once it is gone: what comes next may still
        // be from before. The same key with another moment is a new song.
        self.jam.gone.retain(|(key, added, at)| {
            at.elapsed() < UNANSWERED && room.queue.get(key).is_none_or(|entry| entry.at == *added)
        });
        for (key, _, _) in &self.jam.gone {
            room.queue.remove(key);
        }
    }

    fn jam_step(&mut self, ctx: &egui::Context) {
        let Some(room) = self.jam.room.take() else {
            return;
        };
        let now = self.jam_now();
        let me = self.jam.me.clone();
        let host = core::is_host(&room, &me);
        if !host
            && core::should_take_host(&room, &me, now)
            && self
                .jam
                .took_host_at
                .is_none_or(|at| at.elapsed() > Duration::from_secs(10))
        {
            self.jam.took_host_at = Some(Instant::now());
            self.jam_send(Send::TakeHost);
        }

        // Now it is this computer everybody hears: it goes on with the jam
        // even if it was paused only here, and leads once it is in step.
        if host && !self.jam.led {
            if std::mem::take(&mut self.jam.paused_here) {
                self.toast(gettext(
                    self.locale,
                    "You're the host of this Jam now, so it plays here again.",
                ));
            }
            self.jam.sync.reset();
            self.jam.heading =
                room.play
                    .as_ref()
                    .filter(|play| play.by != me)
                    .map(|play| Heading {
                        play: play.clone(),
                        since: Instant::now(),
                    });
        }
        self.jam.led = host;

        // Somebody else's change is taken up; the host's own computer is
        // otherwise the one that leads.
        if let Some(play) = &room.play
            && self.jam.taken != Some((play.at, play.serial))
        {
            self.jam.taken = Some((play.at, play.serial));
            if play.by != me {
                self.jam.heading = Some(Heading {
                    play: play.clone(),
                    since: Instant::now(),
                });
            }
        }
        let loading = self.jam_local().1;
        if self.jam.heading.as_ref().is_some_and(|heading| {
            let patience = if loading { LONG_LOAD } else { HEADING };
            heading.since.elapsed() > patience
        }) {
            self.jam.heading = None;
        }
        let target = if host {
            self.jam
                .heading
                .as_ref()
                .map(|heading| heading.play.clone())
        } else {
            room.play.clone()
        };
        if let Some(play) = &target
            && !self.jam.paused_here
        {
            let done = self.jam_follow(play, now, IN_STEP_MS);
            if host && done {
                self.jam.heading = None;
            }
        }

        if host {
            let (live, loading) = self.jam_local();
            let song = live
                .as_ref()
                .filter(|now| shareable(&now.uri))
                .map(song_now);
            let playing_uri = song.as_ref().map(|song| song.uri.clone());
            // What the host's own player goes on to, if the queue is known
            // for this very song. The jam's song put first there isn't it.
            let own_next =
                self.queue
                    .get()
                    .filter(|queue| {
                        playing_uri.is_some()
                            && queue
                                .currently_playing
                                .as_ref()
                                .map(|item| item.uri().to_owned())
                                == playing_uri
                    })
                    .and_then(|queue| {
                        let own =
                            usize::from(queue.queue.first().is_some_and(|item| {
                                Some(item.uri()) == self.jam.preloaded.as_deref()
                            }));
                        queue.queue.get(own)
                    })
                    .filter(|item| shareable(item.uri()))
                    .map(song_of);
            if playing_uri.is_some() && self.jam.queue_seen_for != playing_uri {
                self.jam.queue_seen_for = playing_uri.clone();
                self.queue_recheck_at = Some(Instant::now() + QUEUE_RECHECK);
            }
            // The jam's next song is due, but the player went on to its own:
            // it couldn't be put first there, as on another device.
            let missed = !loading
                && self.jam.heading.is_none()
                && room.play.as_ref().is_some_and(|play| {
                    let left = i64::from(play.song.ms.saturating_sub(play.position_ms))
                        .saturating_sub(now.saturating_sub(play.at));
                    play.playing
                        && play.song.ms > 0
                        && play.next_key.is_some()
                        && left.abs() < AT_END_MS
                        && playing_uri.as_ref().is_some_and(|uri| {
                            *uri != play.song.uri
                                && Some(uri) != play.next.as_ref().map(|next| &next.uri)
                        })
                });
            if missed {
                self.jam_advance(&room, now);
            }
            let commands = self.jam.conductor.step(
                &room,
                &me,
                now,
                core::Playing {
                    song: song.as_ref(),
                    position_ms: live.as_ref().map_or(0, |now| now.position_ms),
                    playing: live.as_ref().is_some_and(|now| now.playing),
                    loading: loading || self.jam.heading.is_some(),
                    following_own: own_next.as_ref(),
                },
            );
            for command in commands {
                if let Send::SetPlay(play) = &command
                    && song.as_ref().map(|song| &song.uri) != Some(&play.song.uri)
                {
                    self.jam.heading = Some(Heading {
                        play: play.clone(),
                        since: Instant::now(),
                    });
                }
                self.jam_send(command);
            }
            // Nothing plays yet: the first song added starts the jam.
            if room.play.is_none()
                && live.is_none()
                && !loading
                && self.jam.heading.is_none()
                && !room.queue.is_empty()
            {
                self.jam_advance(&room, now);
            }
            // The song is over and nothing followed it here by itself.
            let over = room.play.as_ref().is_some_and(|play| {
                play.playing
                    && play.song.ms > 0
                    && now.saturating_sub(play.at)
                        > i64::from(play.song.ms.saturating_sub(play.position_ms)) + 1_500
            });
            if over
                && !loading
                && self.jam.heading.is_none()
                && !live.as_ref().is_some_and(|now| now.playing)
                && (!room.queue.is_empty()
                    || room.play.as_ref().is_some_and(|play| play.next.is_some()))
            {
                self.jam_advance(&room, now);
            }
        }
        self.jam_preload(&room, host);
        let busy = self.jam.heading.is_some()
            || self.jam.awaited.is_some()
            || room.play.as_ref().is_some_and(|play| play.playing);
        // What was changed above is already shown.
        let mut room = room;
        self.jam_keep_own(&mut room);
        self.jam.room = Some(room);
        ctx.request_repaint_after(if busy { STEP } else { IDLE_STEP });
    }

    /// Brings this computer to `play`. `true` once it is there.
    fn jam_follow(&mut self, play: &Play, now: i64, tolerance_ms: u32) -> bool {
        let (live, loading) = self.jam_local();
        let uri = live.as_ref().map(|now| now.uri.clone());
        let playing = live.as_ref().is_some_and(|now| now.playing);
        // Past its end with nothing new yet, Spotify's own autoplay would
        // go on to a song nobody else hears.
        let over = play.playing
            && play.song.ms > 0
            && !loading
            && now.saturating_sub(play.at)
                > i64::from(play.song.ms.saturating_sub(play.position_ms)) + 5_000;
        if over
            && playing
            && uri.as_deref() != Some(play.song.uri.as_str())
            && uri.as_deref() != play.next.as_ref().map(|next| next.uri.as_str())
        {
            self.toggle_play();
            return false;
        }
        // Soloist can't load a song paused: the one before is only stopped,
        // and the right one starts when the jam goes on.
        if !play.playing && uri.as_deref() != Some(play.song.uri.as_str()) && self.jam_on_soloist()
        {
            if playing && !loading {
                self.toggle_play();
            }
            return false;
        }
        let fix = self.jam.sync.step(
            play,
            now,
            core::Local {
                uri: uri.as_deref(),
                position_ms: live.as_ref().map_or(0, |now| now.position_ms),
                playing,
                loading,
            },
            tolerance_ms,
        );
        match fix {
            core::Fix::None => {
                // Nothing to do yet isn't the same as being there: a seek is
                // only decided after a few looks at the position.
                !loading
                    && now >= play.at
                    && playing == play.playing
                    && uri.as_deref() == Some(&play.song.uri)
                    && live.as_ref().is_some_and(|live| {
                        core::expected_ms(play, now).abs_diff(live.position_ms) <= 2 * tolerance_ms
                    })
            }
            core::Fix::Load {
                position_ms,
                playing,
            } => {
                self.play_here(&play.song, position_ms, playing);
                false
            }
            core::Fix::Seek(position_ms) => {
                self.seek(position_ms);
                false
            }
            core::Fix::Pause | core::Fix::Resume => {
                self.toggle_play();
                false
            }
        }
    }

    /// Whether this computer plays through Soloist. Spotify may refuse the
    /// built-in player every song on such an account, so the jam must not
    /// load anything there. A device the host chose stays theirs, and so
    /// does the built-in player while it really plays.
    fn jam_on_soloist(&self) -> bool {
        self.settings.soloist_enabled
            && !self.local.is_active()
            && (!self.jam_host()
                || self.targets_own_soloist()
                || matches!(self.target(), Target::Local))
    }

    /// Plays one song through Soloist, which may still be starting.
    fn play_on_soloist(&mut self, song: &Song, position_ms: u32) {
        let mut request = PlayRequest::tracks(vec![song.uri.clone()]);
        // From its very start Soloist would go on with songs like it, which
        // only the host's computer may choose.
        request.position_ms = if self.jam_host() {
            position_ms
        } else {
            position_ms.max(1)
        };
        self.jam.awaited = Some((song.uri.clone(), Instant::now()));
        let device_id = self
            .soloist_device_id
            .clone()
            .filter(|_| !self.soloist_waiting());
        let Some(device_id) = device_id else {
            // Held until Soloist is there, as any other play is.
            self.play_request(request, false);
            return;
        };
        self.supersede_play_search();
        self.played_row = None;
        self.resume_load = None;
        self.queued_play = None;
        self.selected_device = Some(device_id.clone());
        self.pending_remote_position = None;
        self.expect_track(song.uri.clone(), position_ms);
        self.backend.api(ApiRequest::Remote {
            action: RemoteAction::Play,
            device_id: Some(device_id),
            play: Some(request),
            position_ms: 0,
            percent: 0,
            flag: false,
            repeat: String::new(),
        });
        self.optimistic_playing = Some((true, Instant::now()));
    }

    /// Plays one song on this computer, whatever device was playing before.
    fn play_here(&mut self, song: &Song, position_ms: u32, play: bool) {
        // Loading a song leaves queued ones in place, so it would play again.
        self.jam_unload_next();
        if self.jam_on_soloist() {
            if play {
                self.play_on_soloist(song, position_ms);
            }
            return;
        }
        let mut request = PlayRequest::tracks(vec![song.uri.clone()]);
        request.position_ms = position_ms;
        // The host stays on the device they chose; a guest hears it here.
        let elsewhere = self.jam_host() && !matches!(self.target(), Target::Local);
        if elsewhere || !self.local_ready || !self.local.connected {
            // The player is still connecting, or there is none: the
            // ordinary way waits for it or uses the chosen device. Asked
            // once a song, as it may open the list of devices.
            if play && self.jam.asked_elsewhere.as_ref() != Some(&song.uri) {
                self.jam.asked_elsewhere = Some(song.uri.clone());
                self.jam.awaited = Some((song.uri.clone(), Instant::now()));
                self.play_request(request, false);
            }
            return;
        }
        self.jam.asked_elsewhere = None;
        self.jam.awaited = Some((song.uri.clone(), Instant::now()));
        self.supersede_play_search();
        self.played_row = None;
        self.resume_load = None;
        self.selected_device = None;
        self.expect_track(song.uri.clone(), position_ms);
        let mut load = local_load(&request, false);
        load.repeat = Some(RepeatMode::Off);
        load.play = play;
        self.backend.player(PlayerCommand::Load(load));
        self.optimistic_playing = Some((play, Instant::now()));
    }

    /// Queues the settled next song first here, so it starts without a gap.
    fn jam_preload(&mut self, room: &Room, host: bool) {
        let wanted = room
            .play
            .as_ref()
            .filter(|play| {
                self.now_playing_live()
                    .is_some_and(|now| now.uri == play.song.uri)
            })
            // What the host's own player goes on to is there already.
            .filter(|play| !host || play.next_key.is_some())
            .and_then(|play| play.next.clone());
        if self.jam.preloaded.as_ref() == wanted.as_ref().map(|song| &song.uri) {
            return;
        }
        // The others are on it already and this computer is about to be: it
        // is finishing the song before.
        if self.jam.preloaded.is_some()
            && self.jam.preloaded.as_ref() == room.play.as_ref().map(|play| &play.song.uri)
            && !self
                .now_playing_live()
                .is_some_and(|now| Some(&now.uri) == self.jam.preloaded.as_ref())
        {
            return;
        }
        if !self.queue_locally_reorderable() || self.jam.paused_here {
            return;
        }
        let on_it = self
            .now_playing_live()
            .is_some_and(|now| Some(&now.uri) == self.jam.preloaded.as_ref());
        if on_it {
            // It started, so it has left the queue by itself.
            self.jam.preloaded = None;
        } else {
            self.jam_unload_next();
        }
        if let Some(song) = wanted {
            let item = self.optimistic_queue_item(&song.uri, &song.title);
            self.actions
                .push(Action::Jam(JamAction::Preload(Box::new(item))));
            self.jam.preloaded = Some(song.uri);
        }
    }

    pub(super) fn jam_put_next(&mut self, item: PlayableItem, ctx: &egui::Context) {
        self.jam.own_action = true;
        self.apply(
            Action::InsertInQueue {
                items: vec![item],
                position: 0,
            },
            ctx,
        );
        self.jam.own_action = false;
    }

    /// Takes the song queued for the jam back out of this computer's queue.
    fn jam_unload_next(&mut self) {
        let Some(uri) = self.jam.preloaded.take() else {
            return;
        };
        if self.manual_queue.first() != Some(&uri) {
            return;
        }
        let shown = self.queued_rows_len() > 0
            && self
                .queue
                .get()
                .and_then(|queue| queue.queue.first())
                .is_some_and(|item| item.uri() == uri);
        if shown && self.queue_locally_reorderable() {
            self.remove_from_queue(vec![(0, uri)]);
            return;
        }
        if shown && let Loadable::Loaded(queue) = &mut self.queue {
            queue.queue.remove(0);
        }
        self.remove_manual_queue_row(0);
        if self.queue_locally_reorderable() {
            self.resync_local_queue();
        }
    }

    /// Goes to the next song for everybody. `false` when none is known.
    fn jam_advance(&mut self, room: &Room, now: i64) -> bool {
        let top = core::queue(room, &self.jam.me)
            .first()
            .map(|row| (row.key.to_owned(), row.entry.song.clone()));
        let settled = room
            .play
            .as_ref()
            .and_then(|play| Some((play.next_key.clone(), play.next.clone()?)));
        let (key, song) = match (settled, top) {
            (Some(settled), _) => settled,
            (None, Some((key, song))) => (Some(key), song),
            (None, None) => return false,
        };
        let added_by = key
            .as_ref()
            .and_then(|key| room.queue.get(key))
            .map(|entry| entry.by.clone())
            .unwrap_or_default();
        // Only the host and whoever added a song may take it off; for others
        // the host's computer does when it sees the song play.
        let may_remove = core::is_host(room, &self.jam.me) || added_by == self.jam.me;
        self.jam_set_song(room, song, added_by, now);
        if let Some(key) = key {
            // Gone here at once, so a second press takes the song after it.
            if let Some(room) = &mut self.jam.room {
                room.queue.remove(&key);
            }
            if let Some(entry) = room.queue.get(&key) {
                self.jam.gone.push((key.clone(), entry.at, Instant::now()));
            }
            if may_remove {
                self.jam_send(Send::RemoveSong(key));
            }
        }
        true
    }

    fn jam_set_song(&mut self, room: &Room, song: Song, added_by: Uid, now: i64) {
        // A moment ahead, so everybody starts together.
        self.jam_set_play(Play {
            song,
            position_ms: 0,
            at: now.saturating_add(600),
            playing: true,
            by: self.jam.me.clone(),
            added_by,
            serial: room
                .play
                .as_ref()
                .map_or(1, |play| play.serial.saturating_add(1)),
            next: None,
            next_key: None,
        });
    }

    fn jam_set_play(&mut self, play: Play) {
        self.jam.taken = Some((play.at, play.serial));
        self.jam.heading = Some(Heading {
            play: play.clone(),
            since: Instant::now(),
        });
        self.jam.pending = Some((play.clone(), Instant::now()));
        // Shown at once here; the database's answer replaces it.
        if let Some(room) = &mut self.jam.room {
            room.play = Some(play.clone());
        }
        self.jam_send(Send::SetPlay(play));
    }

    /// Adds songs to the jam instead of this computer's queue. `false` when
    /// not in a jam.
    pub(super) fn jam_queue(&mut self, songs: Vec<Song>) -> bool {
        if !self.in_jam() || self.jam.own_action {
            return false;
        }
        let Some(may) = self
            .jam
            .room
            .as_ref()
            .map(|room| core::may(room, &self.jam.me))
        else {
            return true;
        };
        if !may.add {
            self.toast(gettext(
                self.locale,
                "Only the host adds songs to this Jam.",
            ));
            return true;
        }
        let songs: Vec<Song> = songs
            .into_iter()
            .filter(|song| shareable(&song.uri))
            .collect();
        if songs.is_empty() {
            self.toast(gettext(
                self.locale,
                "Files on this computer can't go into a Jam.",
            ));
            return true;
        }
        // A song from a list that only knows its address: the others need its
        // title, and its length says when it ends.
        let unknown: Vec<String> = songs
            .iter()
            .filter(|song| song.title.is_empty() || song.ms == 0)
            .filter_map(|song| util::uri_id(&song.uri))
            .map(str::to_owned)
            .collect();
        if !unknown.is_empty() && self.jam.looking_up.is_none() {
            for id in unknown {
                if self.track_requests.insert(id.clone()) {
                    self.backend.api(ApiRequest::Track { id });
                }
            }
            self.jam.looking_up = Some((songs, Instant::now()));
            return true;
        }
        self.jam_add(songs);
        true
    }

    /// Adds the songs being looked up once they are known, or anyway after
    /// a while.
    fn jam_looked_up(&mut self, ctx: &egui::Context) {
        let Some((mut songs, since)) = self.jam.looking_up.take() else {
            return;
        };
        for song in &mut songs {
            if song.title.is_empty() || song.ms == 0 {
                let label = std::mem::take(&mut song.title);
                *song = song_of(&self.optimistic_queue_item(&song.uri, &label));
            }
        }
        if songs
            .iter()
            .any(|song| song.title.is_empty() || song.ms == 0)
            && since.elapsed() < LOOK_UP
        {
            self.jam.looking_up = Some((songs, since));
            ctx.request_repaint_after(STEP);
        } else if self.in_jam() {
            self.jam_add(songs);
        }
    }

    fn jam_add(&mut self, songs: Vec<Song>) {
        let count = songs.len() as u32;
        self.toast(
            ngettext(
                self.locale,
                // Translators: {count} is a number of songs.
                "{count} song added to the Jam",
                "{count} songs added to the Jam",
                count,
            )
            .replace("{count}", &count.to_string()),
        );
        self.jam_send(Send::AddSongs(songs));
    }

    pub(super) fn jam_queue_tracks(&mut self, tracks: &[Track]) -> bool {
        self.in_jam()
            && self.jam_queue(
                tracks
                    .iter()
                    .filter(|track| !track.is_local && track.is_playable != Some(false))
                    .map(|track| song_of(&PlayableItem::Track(track.clone())))
                    .collect(),
            )
    }

    fn jam_wanted(&self, action: &Action) -> Option<Wanted> {
        let song = |uri: &str| song_of(&self.optimistic_queue_item(uri, ""));
        Some(match action {
            Action::InsertInQueue { items, .. } | Action::PlayNext { items } => {
                Wanted::Queue(items.iter().map(song_of).collect())
            }
            Action::QueueMany { songs } => Wanted::Queue(
                songs
                    .iter()
                    .map(|(uri, label)| song_of(&self.optimistic_queue_item(uri, label)))
                    .collect(),
            ),
            Action::AddToQueue { uri, label } if util::uri_kind(uri) != Some("album") => {
                Wanted::Queue(vec![song_of(&self.optimistic_queue_item(uri, label))])
            }
            Action::PlayUris { uris, index } if uris.len() < 2 => match uris.get(*index as usize) {
                Some(uri) => Wanted::Play(song(uri)),
                None => Wanted::Whole,
            },
            Action::PlayFromRow { uri, .. } | Action::PlayEpisode { uri, .. }
                if !uri.is_empty() =>
            {
                Wanted::Play(song(uri))
            }
            Action::PlaySearchMatch { uri, serial } => {
                if *serial != self.play_search_serial {
                    return None;
                }
                if shareable(uri) {
                    Wanted::Play(song(uri))
                } else {
                    self.jam_list_of(action)
                        .map_or(Wanted::Whole, |list| Wanted::List(Box::new(list)))
                }
            }
            Action::PlayFromRow { .. }
            | Action::PlayUris { .. }
            | Action::PlayContext { .. }
            | Action::ShufflePlay(_) => self
                .jam_list_of(action)
                .map_or(Wanted::Whole, |list| Wanted::List(Box::new(list))),
            _ => return None,
        })
    }

    /// Whether a playback action belongs to the jam, or the friend listened
    /// along to, rather than to this computer alone. `true` when it has been
    /// dealt with.
    pub(super) fn jam_takes(&mut self, action: &Action, ctx: &egui::Context) -> bool {
        if self.jam.own_action {
            return false;
        }
        if !self.in_jam() {
            return self.jam.following.is_some() && self.following_takes(action);
        }
        let Some(room) = self.jam.room.clone() else {
            return false;
        };
        let now = self.jam_now();
        let host = self.jam_host();
        let may = core::may(&room, &self.jam.me);
        match self.jam_wanted(action) {
            Some(Wanted::Queue(songs)) => return self.jam_queue(songs),
            // The host's player leads, whatever it plays. Soloist is given
            // the jam's songs one by one, though, and would forget the
            // host's list at the first song from the queue.
            Some(wanted) if host => {
                let list = if self.jam_on_soloist() {
                    self.jam_list_of(action)
                } else {
                    None
                };
                if let Some(list) = list {
                    self.jam_start_list(list, ctx);
                    return true;
                }
                if !matches!(wanted, Wanted::Play(_)) {
                    self.jam_stop_list();
                }
                self.jam.heading = None;
                return false;
            }
            Some(Wanted::List(list)) => {
                self.jam_start_list(*list, ctx);
                return true;
            }
            Some(Wanted::Play(song)) => {
                if may.control && shareable(&song.uri) {
                    self.jam_set_song(&room, song, Uid::new(), now);
                } else {
                    self.jam_queue(vec![song]);
                }
                return true;
            }
            Some(Wanted::Whole) => {
                self.toast(gettext(
                    self.locale,
                    "That can't play in a Jam. Pick a playlist, an album or a song.",
                ));
                return true;
            }
            None => {}
        }
        if host {
            return match action {
                // The next song is already first in line here, or is what
                // the host's own playlist goes on to.
                Action::Next
                    if self.jam.preloaded.is_none()
                        && !room
                            .play
                            .as_ref()
                            .is_some_and(|play| play.next.is_some() && play.next_key.is_none())
                        && self.jam_advance(&room, now) =>
                {
                    true
                }
                Action::TogglePlay
                | Action::Next
                | Action::Previous
                | Action::Seek(_)
                | Action::SeekBy(_) => {
                    self.jam.heading = None;
                    false
                }
                _ => false,
            };
        }
        let Some(play) = room.play.clone() else {
            return false;
        };
        let change = |app: &mut Self, position_ms: u32, playing: bool| {
            app.jam_set_play(Play {
                position_ms: match play.song.ms {
                    0 => position_ms,
                    ms => position_ms.min(ms),
                },
                at: now,
                playing,
                by: app.jam.me.clone(),
                ..play.clone()
            });
        };
        let at = core::expected_ms(&play, now);
        match action {
            Action::TogglePlay if may.control => {
                self.jam.paused_here = false;
                change(self, at, !play.playing);
            }
            Action::TogglePlay => {
                // Only here: the others play on, and it catches up after.
                let playing = self.now_playing_live().is_some_and(|now| now.playing);
                self.jam.paused_here = playing;
                self.jam.sync.reset();
                if playing {
                    self.toggle_play();
                    self.toast(gettext(
                        self.locale,
                        "Paused only for you. Press play to catch up with the Jam.",
                    ));
                }
            }
            Action::Next if may.control => {
                if !self.jam_advance(&room, now) {
                    self.toast(gettext(self.locale, "Add a song to the Jam first."));
                }
            }
            Action::Next if may.vote_skip => {
                self.jam_send(Send::VoteSkip {
                    serial: play.serial,
                    on: true,
                });
                self.toast(gettext(self.locale, "You voted to skip this song."));
            }
            Action::Previous if may.control => change(self, 0, true),
            Action::Seek(position_ms) if may.control => change(self, *position_ms, play.playing),
            Action::SeekBy(offset) if may.control => {
                let to = i64::from(at).saturating_add(*offset).max(0);
                change(self, u32::try_from(to).unwrap_or(u32::MAX), play.playing);
            }
            Action::Next | Action::Previous | Action::Seek(_) | Action::SeekBy(_) => {
                self.toast(gettext(
                    self.locale,
                    "The host controls the music in this Jam.",
                ));
            }
            Action::ToggleShuffle
            | Action::SetShuffle(_)
            | Action::CycleRepeat
            | Action::SetRepeat(_)
            | Action::Transfer(_)
            | Action::ActivateReceiver(_) => {
                self.toast(gettext(self.locale, "Leave the Jam first to change that."));
            }
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    /// While listening along: pausing is for here, and choosing music ends it.
    fn following_takes(&mut self, action: &Action) -> bool {
        match action {
            Action::TogglePlay => {
                let playing = self.now_playing_live().is_some_and(|now| now.playing);
                self.jam.paused_here = playing;
                self.jam.sync.reset();
                if !playing {
                    self.jam.followed_song = None;
                }
                !playing
            }
            Action::PlayUris { .. }
            | Action::PlayFromRow { .. }
            | Action::PlayEpisode { .. }
            | Action::PlayContext { .. }
            | Action::ShufflePlay(_)
            | Action::PlaySearch { .. }
            | Action::PlaySearchMatch { .. }
            | Action::Next
            | Action::Previous
            | Action::Seek(_)
            | Action::SeekBy(_)
            | Action::Transfer(_)
            | Action::ActivateReceiver(_) => {
                self.stop_following();
                self.toast(gettext(self.locale, "You stopped listening along."));
                false
            }
            _ => false,
        }
    }

    fn follow_step(&mut self, ctx: &egui::Context) {
        let playing = self.jam.beacon.as_ref().is_none_or(|play| play.playing);
        ctx.request_repaint_after(if playing && !self.jam.paused_here {
            STEP
        } else {
            IDLE_STEP
        });
        if self.jam.paused_here {
            return;
        }
        let beacon = self.jam.beacon.clone();
        let believed = beacon
            .as_ref()
            .is_some_and(|play| self.beacon_believed(play));
        if let Some(following) = &mut self.jam.following
            && following.exact != believed
        {
            following.exact = believed;
            self.jam.sync.reset();
            self.jam.followed_song = None;
        }
        if let Some(play) = beacon.filter(|_| believed) {
            let now = self.jam_now();
            self.jam_follow(&play, now, IN_STEP_MS);
            return;
        }
        // Spotify's listening activity: the song and roughly when it began.
        let Some(friend) = self.jam.following.as_ref().and_then(|following| {
            self.friends
                .get()?
                .iter()
                .find(|friend| friend.user_uri == following.user_uri)
        }) else {
            return;
        };
        if self.jam.followed_song.as_ref() == Some(&friend.track_uri) {
            // Their song ended here first: wait instead of playing on.
            let song = friend.track_uri.clone();
            let (live, loading) = self.jam_local();
            if !loading && live.is_some_and(|now| now.playing && now.uri != song) {
                self.toggle_play();
            }
            return;
        }
        let known = util::uri_id(&friend.track_uri)
            .and_then(|id| self.track_cache.get(id))
            .map(|track| track.duration_ms);
        let ago = jiff::Timestamp::now()
            .as_millisecond()
            .saturating_sub(friend.timestamp_ms)
            .clamp(0, 24 * 60 * 60 * 1000) as u32;
        // Longer ago than the song lasts: when it began isn't known.
        let position_ms = if ago < known.unwrap_or(180_000).saturating_sub(5_000) {
            ago
        } else {
            0
        };
        let song = Song {
            uri: friend.track_uri.clone(),
            title: friend.track_name.clone(),
            artists: friend.artist_name.clone(),
            art: None,
            ms: known.unwrap_or(0),
        };
        if !shareable(&song.uri) {
            return;
        }
        self.jam.followed_song = Some(song.uri.clone());
        self.play_here(&song, position_ms, true);
    }

    /// Shares what plays here with friends who listen along, if allowed.
    fn share_listening(&mut self, ctx: &egui::Context) {
        let user = self
            .settings
            .share_listening
            .then(|| self.user_id())
            .flatten()
            .map(|id| format!("spotify:user:{id}"));
        let Some(user) = user else {
            self.jam.share_refused = None;
            if self.jam.shared.take().is_some() {
                self.jam_send(Send::Broadcast(None));
                self.jam.listeners.clear();
            }
            return;
        };
        if self.offline
            || self
                .jam
                .share_refused
                .is_some_and(|at| at.elapsed() < Duration::from_secs(600))
            || self
                .jam
                .shared_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
        {
            return;
        }
        let (live, loading) = self.jam_local();
        if loading {
            return;
        }
        if !self.jam_connect(ctx) {
            return;
        }
        // Positions mean nothing until the shared clock is known.
        let Some(now) = self.jam.handle.as_ref().and_then(Handle::server_now) else {
            return;
        };
        let last = self
            .jam
            .shared
            .as_ref()
            .filter(|(shared, _)| *shared == user);
        let play = live
            .filter(|now| shareable(&now.uri) && !now.resuming)
            // Two friends who follow each other would hold each other still.
            .filter(|_| self.jam.following.is_none())
            .map(|live| Play {
                song: song_now(&live),
                position_ms: live.position_ms,
                at: now,
                playing: live.playing,
                by: Uid::new(),
                added_by: Uid::new(),
                serial: last
                    .and_then(|(_, play)| play.as_ref())
                    .map_or(1, |play| play.serial.saturating_add(1)),
                next: None,
                next_key: None,
            });
        let changed = match (last, &play) {
            (None, _) => true,
            (Some((_, last)), Some(play)) => moved_on(last.as_ref(), play),
            (Some((_, last)), None) => last.is_some(),
        };
        if changed {
            self.jam.shared = Some((user.clone(), play.clone()));
            self.jam.shared_at = Some(Instant::now());
            self.jam_send(Send::Broadcast(Some((user, play))));
        }
    }

    /// The jam as Discord shows it, when others may join from there.
    pub(super) fn jam_party(&self) -> Option<(String, u32)> {
        let room = self.jam.room.as_ref()?;
        // Only the host opens the jam to whoever sees their Discord.
        let open = self.jam_host() && !room.meta.rules.locked;
        (self.settings.discord_join && self.in_jam() && open).then(|| {
            (
                self.jam.code.clone(),
                core::live(room, self.jam_now()).len().max(1) as u32,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jam::{Member, Meta, Queued};
    use crate::session_reads::FriendActivity;

    const A: &str = "spotify:track:4uLU6hMCjMI75M1A2tKUQC";
    const B: &str = "spotify:track:1301WleyT98MSxVHPZCA6M";
    const C: &str = "spotify:track:3n3Ppam7vgaVa1iaRUc9Lp";

    fn app() -> App {
        let root = std::env::temp_dir().join(format!("spotimir-jam-{}", std::process::id()));
        let dirs = AppDirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        };
        let mut app = App::new(
            &Waker::default(),
            dirs,
            Settings::default(),
            AppOptions {
                media_controls: false,
                restore_sign_in: false,
                tray: false,
                autostart: false,
            },
        );
        app.local_ready = true;
        app.local.connected = true;
        app
    }

    fn song(uri: &str) -> Song {
        Song {
            uri: uri.into(),
            title: "Song".into(),
            artists: "Artist".into(),
            art: None,
            ms: 200_000,
        }
    }

    /// A jam hosted by "host", with "me" and what `me` is.
    fn enter(app: &mut App, me: &str, rules: Rules) {
        let now = app.jam_now();
        let member = |name: &str, joined| Member {
            name: name.into(),
            joined,
            seen: now,
        };
        app.jam.status = JamStatus::In;
        app.jam.me = me.into();
        app.jam.code = "ABCD2345".into();
        app.jam.room = Some(Box::new(Room {
            meta: Meta {
                host: "host".into(),
                created: now,
                rules,
            },
            play: Some(Play {
                song: song(A),
                position_ms: 60_000,
                at: now,
                playing: true,
                by: "host".into(),
                serial: 4,
                ..Play::default()
            }),
            members: [
                ("host".to_string(), member("Mia", 1)),
                ("guest".to_string(), member("Sam", 2)),
            ]
            .into(),
            ..Room::default()
        }));
    }

    fn playing(app: &mut App, uri: &str) {
        app.local.track = Some(crate::player::LocalTrack {
            uri: uri.into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        app.local.playback = Playback::Playing;
    }

    fn invite(app: &mut App, code: &str) {
        app.actions
            .push(Action::OpenLink(format!("spotimir:jam:{code}")));
        app.apply_actions(&egui::Context::default());
    }

    #[test]
    fn a_jams_link_asks_before_joining() {
        let mut app = app();
        app.offline = true;
        app.show_queue_panel = true;
        invite(&mut app, "K7QXM2PD");
        assert_eq!(app.jam.invited.as_deref(), Some("K7QXM2PD"));
        assert!(app.jam.panel && !app.show_queue_panel);
        assert_eq!(app.jam.status, JamStatus::Out);
        assert!(
            app.jam.sent.borrow().is_empty(),
            "nothing is joined unasked"
        );
        assert_eq!(app.pending_link, None, "it isn't a page of Spotify's");

        app.jam_action(JamAction::DeclineInvite, &egui::Context::default());
        assert_eq!(app.jam.invited, None);
        assert!(app.jam.sent.borrow().is_empty());

        // Closing the panel is a no as well.
        invite(&mut app, "K7QXM2PD");
        app.jam_action(JamAction::TogglePanel, &egui::Context::default());
        assert_eq!(app.jam.invited, None);
    }

    #[test]
    fn a_link_to_another_jam_leaves_this_one_first() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.offline = true;
        enter(&mut app, "guest", Rules::default());
        invite(&mut app, "ABCD2345");
        assert_eq!(app.jam.invited, None, "already in that one");

        invite(&mut app, "K7QXM2PD");
        app.jam_action(JamAction::AcceptInvite, &ctx);
        assert!(matches!(app.jam.sent.borrow().as_slice(), [Send::Leave]));
        assert_eq!(app.jam.join_next.as_deref(), Some("K7QXM2PD"));
        app.sync_jam(&ctx);
        assert!(app.jam.join_next.is_some(), "still on its way out");

        app.jam_event(crate::jam::Event::Left(None));
        app.sync_jam(&ctx);
        assert_eq!(app.jam.join_next, None);
        // There is no connection in a test, so the try itself fails.
        assert_eq!(app.jam.trouble, Some(Trouble::Offline));
    }

    #[test]
    fn a_link_does_nothing_while_jams_are_off() {
        let mut app = app();
        app.offline = true;
        app.settings.jam = false;
        invite(&mut app, "K7QXM2PD");
        assert_eq!(app.jam.invited, None);
        assert!(!app.jam.panel);
    }

    /// What Spotify says Mia plays.
    fn mia_plays(uri: &str) -> Loadable<Vec<FriendActivity>> {
        Loadable::Loaded(vec![FriendActivity {
            user_uri: "spotify:user:mia".into(),
            user_name: "Mia".into(),
            image_url: None,
            timestamp_ms: jiff::Timestamp::now().as_millisecond(),
            playing: true,
            track_uri: uri.into(),
            track_name: "Song".into(),
            artist_uri: None,
            artist_name: String::new(),
            album_uri: None,
            cover_url: None,
            context_uri: None,
            context_name: None,
        }])
    }

    /// Makes the title and length of `uri` known, as a shown list does.
    fn know(app: &mut App, uri: &str) {
        let id = util::uri_id(uri).expect("a song").to_string();
        app.track_cache.insert(
            id.clone(),
            Track {
                id: Some(id),
                uri: uri.into(),
                name: "Song".into(),
                duration_ms: 200_000,
                ..Default::default()
            },
        );
    }

    /// What was sent, other than who this is to friends.
    fn sent(app: &App) -> Vec<Send> {
        let mut sent = app.jam.sent.take();
        sent.retain(|sent| !matches!(sent, Send::Social(_) | Send::Friend(_)));
        sent
    }

    #[test]
    fn a_guest_starts_the_hosts_song_where_it_is() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        app.sync_jam(&ctx);
        let commands = app.backend.take_player_commands();
        let Some(PlayerCommand::Load(load)) = commands
            .iter()
            .find(|command| matches!(command, PlayerCommand::Load(_)))
        else {
            panic!("nothing was loaded: {commands:?}");
        };
        assert_eq!(load.context_uri.as_deref(), Some(A));
        assert!((60_000..64_000).contains(&load.position_ms), "{load:?}");
        assert!(
            sent(&app).is_empty(),
            "a guest changes nothing by following"
        );
    }

    /// Soloist is this computer's player, signed in and found.
    fn on_soloist(app: &mut App) {
        app.settings.soloist_enabled = true;
        app.soloist_status = crate::soloist::Status::Ready {
            name: "owned".into(),
            version: "test".into(),
            expires: u64::MAX,
        };
        app.soloist_device_id = Some("own".into());
    }

    fn loads(app: &App) -> usize {
        app.backend
            .take_player_commands()
            .iter()
            .filter(|command| matches!(command, PlayerCommand::Load(_)))
            .count()
    }

    /// Spotify may refuse the built-in player every key on such an account:
    /// with Soloist chosen, guests, hosts and listeners along play there.
    #[test]
    fn a_jam_plays_through_soloist_when_that_is_the_player() {
        let ctx = egui::Context::default();
        for me in ["guest", "host"] {
            let mut app = app();
            on_soloist(&mut app);
            enter(&mut app, me, Rules::default());
            if let Some(play) = app.jam.room.as_mut().and_then(|room| room.play.as_mut()) {
                play.by = "somebody".into();
            }
            app.sync_jam(&ctx);
            assert_eq!(loads(&app), 0, "{me}: nothing for the built-in player");
            let plays = app.backend.take_remote_play_requests();
            let [
                ApiRequest::Remote {
                    device_id,
                    play: Some(play),
                    ..
                },
            ] = plays.as_slice()
            else {
                panic!("{me}: {} plays", plays.len());
            };
            assert_eq!(device_id.as_deref(), Some("own"));
            assert_eq!(play.uris, [A]);
            assert!((60_000..64_000).contains(&play.position_ms));
            assert!(app.targets_own_soloist());
            app.sync_jam(&ctx);
            assert!(
                app.backend.take_remote_play_requests().is_empty(),
                "asked once"
            );
        }

        let mut app = app();
        on_soloist(&mut app);
        app.jam.following = Some(Following {
            user_uri: "spotify:user:mia".into(),
            name: "Mia".into(),
            exact: false,
        });
        app.friends = mia_plays(B);
        app.sync_jam(&ctx);
        assert_eq!(loads(&app), 0);
        assert_eq!(app.backend.take_remote_play_requests().len(), 1);
    }

    #[test]
    fn a_jam_waits_for_soloist_instead_of_using_the_built_in_player() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.settings.soloist_enabled = true;
        app.soloist_onboarding = crate::settings::SoloistOnboarding::Complete;
        app.soloist_settled = true;
        app.soloist_status = crate::soloist::Status::Starting;
        enter(&mut app, "guest", Rules::default());
        app.sync_jam(&ctx);
        assert_eq!(loads(&app), 0);
        assert!(app.backend.take_remote_play_requests().is_empty());
        assert!(app.queued_play.is_some(), "held until Soloist is there");
    }

    #[test]
    fn a_paused_jam_starts_nothing_on_soloist() {
        let ctx = egui::Context::default();
        let mut app = app();
        on_soloist(&mut app);
        enter(&mut app, "guest", Rules::default());
        let play = |app: &mut App, playing| {
            let now = app.jam_now();
            let play = app.jam.room.as_mut().unwrap().play.as_mut().unwrap();
            play.playing = playing;
            play.at = now;
        };
        play(&mut app, false);
        app.sync_jam(&ctx);
        assert!(app.backend.take_remote_play_requests().is_empty());
        play(&mut app, true);
        app.sync_jam(&ctx);
        assert_eq!(
            app.backend.take_remote_play_requests().len(),
            1,
            "at once when it goes on"
        );
        assert_eq!(loads(&app), 0);
    }

    /// A phone or speaker the host chose keeps playing the jam's songs.
    #[test]
    fn a_host_stays_on_the_device_they_chose() {
        let mut app = app();
        on_soloist(&mut app);
        app.selected_device = Some("phone".into());
        enter(&mut app, "host", Rules::default());
        app.play_here(&song(B), 0, true);
        let plays = app.backend.take_remote_play_requests();
        assert!(matches!(
            plays.as_slice(),
            [ApiRequest::Remote { device_id: Some(id), .. }] if id == "phone"
        ));
    }

    #[test]
    fn a_guest_without_the_controls_pauses_only_here_and_adds_songs() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        know(&mut app, B);
        playing(&mut app, A);
        app.apply(Action::TogglePlay, &ctx);
        assert!(app.jam.paused_here);
        app.apply(Action::Seek(5), &ctx);
        assert!(sent(&app).is_empty());
        app.apply(
            Action::PlayUris {
                uris: vec![B.into()],
                index: 0,
            },
            &ctx,
        );
        assert!(
            matches!(sent(&app).as_slice(), [Send::AddSongs(songs)] if songs[0].uri == B),
            "a chosen song joins the queue"
        );
        app.apply(Action::Next, &ctx);
        assert_eq!(
            sent(&app),
            [Send::VoteSkip {
                serial: 4,
                on: true
            }]
        );
        assert!(
            !app.backend
                .take_player_commands()
                .iter()
                .any(|command| matches!(command, PlayerCommand::Next | PlayerCommand::Seek(_)))
        );
    }

    #[test]
    fn a_guest_with_the_controls_moves_everybody() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(
            &mut app,
            "guest",
            Rules {
                guests_control: true,
                ..Rules::default()
            },
        );
        playing(&mut app, A);
        app.apply(Action::Seek(90_000), &ctx);
        match sent(&app).as_slice() {
            [Send::SetPlay(play)] => {
                assert_eq!((play.position_ms, play.serial), (90_000, 4));
                assert_eq!(play.by, "guest");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn skipping_twice_takes_two_songs() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "host", Rules::default());
        playing(&mut app, A);
        if let Some(room) = &mut app.jam.room {
            for (key, uri, at) in [("k1", B, 1), ("k2", C, 2)] {
                room.queue.insert(
                    key.into(),
                    Queued {
                        song: song(uri),
                        by: "guest".into(),
                        at,
                    },
                );
            }
        }
        app.apply(Action::Next, &ctx);
        app.apply(Action::Next, &ctx);
        let played: Vec<(String, u64, String)> = sent(&app)
            .into_iter()
            .filter_map(|command| match command {
                Send::SetPlay(play) => Some((play.song.uri, play.serial, play.added_by)),
                _ => None,
            })
            .collect();
        assert_eq!(
            played,
            [
                (B.to_string(), 5, "guest".to_string()),
                (C.to_string(), 6, "guest".to_string())
            ]
        );
    }

    #[test]
    fn the_queue_is_this_computers_own_outside_a_jam() {
        let ctx = egui::Context::default();
        let mut app = app();
        know(&mut app, C);
        playing(&mut app, A);
        app.apply(
            Action::AddToQueue {
                uri: B.into(),
                label: "Song".into(),
            },
            &ctx,
        );
        assert_eq!(app.manual_queue, [B]);
        assert!(sent(&app).is_empty());
        enter(&mut app, "guest", Rules::default());
        app.apply(
            Action::AddToQueue {
                uri: C.into(),
                label: "Song".into(),
            },
            &ctx,
        );
        assert_eq!(app.manual_queue, [B], "the jam's queue took it");
        assert!(matches!(sent(&app).as_slice(), [Send::AddSongs(_)]));
    }

    #[test]
    fn choosing_music_ends_listening_along_and_pausing_does_not() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.jam.following = Some(Following {
            user_uri: "spotify:user:mia".into(),
            name: "Mia".into(),
            exact: false,
        });
        playing(&mut app, A);
        app.apply(Action::TogglePlay, &ctx);
        assert!(app.jam.following.is_some() && app.jam.paused_here);
        app.apply(
            Action::PlayUris {
                uris: vec![B.into()],
                index: 0,
            },
            &ctx,
        );
        assert!(app.jam.following.is_none());
    }

    #[test]
    fn nothing_is_shared_unless_asked() {
        let ctx = egui::Context::default();
        let mut app = app();
        playing(&mut app, A);
        assert!(!app.settings.share_listening);
        app.sync_jam(&ctx);
        assert!(sent(&app).is_empty() && app.jam.handle.is_none());
    }

    /// The host hears a guest's seek too: their computer goes there, and
    /// doesn't lead everybody back to where it was.
    #[test]
    fn the_host_follows_a_guests_seek_before_leading_again() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "host", Rules::default());
        playing(&mut app, A);
        app.jam.led = true;
        let now = app.jam_now();
        if let Some(play) = app.jam.room.as_mut().and_then(|room| room.play.as_mut()) {
            play.position_ms = 150_000;
            play.at = now;
            play.by = "guest".into();
        }
        app.sync_jam(&ctx);
        assert!(app.jam.heading.is_some(), "not there yet");
        assert!(
            !sent(&app)
                .iter()
                .any(|command| matches!(command, Send::SetPlay(_))),
            "nobody is pulled back"
        );
    }

    #[test]
    fn becoming_the_host_ends_a_pause_that_was_only_here() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        playing(&mut app, A);
        app.apply(Action::TogglePlay, &ctx);
        assert!(app.jam.paused_here);
        if let Some(room) = &mut app.jam.room {
            room.meta.host = "guest".into();
        }
        app.sync_jam(&ctx);
        assert!(!app.jam.paused_here && app.jam.heading.is_some());
    }

    #[test]
    fn an_older_answer_does_not_undo_what_was_just_done() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "host", Rules::default());
        playing(&mut app, A);
        if let Some(room) = &mut app.jam.room {
            for (key, uri, at) in [("k1", B, 1), ("k2", C, 2)] {
                room.queue.insert(
                    key.into(),
                    Queued {
                        song: song(uri),
                        by: "guest".into(),
                        at,
                    },
                );
            }
        }
        let old = app.jam.room.clone().expect("in a jam");
        app.apply(Action::Next, &ctx);
        app.jam_event(crate::jam::Event::Room(old.clone()));
        app.sync_jam(&ctx);
        app.jam_event(crate::jam::Event::Room(old));
        let room = app.jam.room.as_ref().expect("in a jam");
        assert_eq!(
            room.play.as_ref().map(|play| play.song.uri.as_str()),
            Some(B)
        );
        assert_eq!(room.queue.keys().collect::<Vec<_>>(), ["k2"]);
    }

    /// The song before is still reported for a moment after a load, which
    /// used to pause the song just asked for.
    #[test]
    fn a_friends_song_is_not_paused_while_it_loads() {
        let ctx = egui::Context::default();
        let mut app = app();
        playing(&mut app, A);
        app.jam.following = Some(Following {
            user_uri: "spotify:user:mia".into(),
            name: "Mia".into(),
            exact: false,
        });
        app.friends = mia_plays(B);
        for _ in 0..3 {
            app.sync_jam(&ctx);
        }
        let commands = app.backend.take_player_commands();
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(command, PlayerCommand::Load(_)))
                .count(),
            1
        );
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, PlayerCommand::Toggle)),
            "{commands:?}"
        );
    }

    #[test]
    fn the_jams_next_song_never_stays_in_the_listeners_queue() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        playing(&mut app, A);
        app.queue = Loadable::Loaded(Default::default());
        if let Some(play) = app.jam.room.as_mut().and_then(|room| room.play.as_mut()) {
            play.next = Some(song(B));
            play.next_key = Some("k1".into());
        }
        app.sync_jam(&ctx);
        for action in std::mem::take(&mut app.actions) {
            app.apply(action, &ctx);
        }
        assert_eq!(app.manual_queue, [B], "ready to follow without a gap");
        app.jam_out(None);
        assert!(app.manual_queue.is_empty());
    }

    #[test]
    fn a_beacon_spotify_contradicts_is_not_followed_for_long() {
        let mut app = app();
        app.jam.following = Some(Following {
            user_uri: "spotify:user:mia".into(),
            name: "Mia".into(),
            exact: true,
        });
        app.friends = mia_plays(B);
        let shared = Play {
            song: song(A),
            ..Play::default()
        };
        assert!(app.beacon_believed(&shared), "Spotify may be a little late");
        app.jam.doubted_since = Instant::now().checked_sub(Duration::from_secs(61));
        assert!(!app.beacon_believed(&shared));
        let shared = Play {
            song: song(B),
            ..Play::default()
        };
        assert!(app.beacon_believed(&shared));
    }

    #[test]
    fn a_song_known_only_by_its_address_is_looked_up_before_it_is_added() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        app.apply(
            Action::PlayUris {
                uris: vec![B.into()],
                index: 0,
            },
            &ctx,
        );
        assert!(sent(&app).is_empty(), "its title isn't known yet");
        know(&mut app, B);
        app.jam_looked_up(&ctx);
        assert!(
            matches!(sent(&app).as_slice(), [Send::AddSongs(songs)] if songs[0].title == "Song"),
            "added once it is"
        );
    }

    fn uris(count: u32) -> Vec<String> {
        (0..count)
            .map(|index| format!("spotify:track:{index:022}"))
            .collect()
    }

    /// A playlist whose first songs have loaded, out of `total`.
    fn playlist(app: &mut App, songs: &[String], total: u32) {
        let page = app.playlist_pages.entry("mix".into()).or_default();
        page.generation = 1;
        page.items.items = songs
            .iter()
            .map(|uri| PlaylistItem {
                track: Some(PlayableItem::Track(Track {
                    id: util::uri_id(uri).map(str::to_owned),
                    uri: uri.clone(),
                    name: "Song".into(),
                    duration_ms: 200_000,
                    ..Default::default()
                })),
                ..Default::default()
            })
            .collect();
        page.items.total = Some(total);
        page.items.loaded_once = true;
        page.items.next_offset = (songs.len() < total as usize).then_some(songs.len() as u32);
    }

    fn play_playlist() -> Action {
        Action::PlayContext {
            uri: "spotify:playlist:mix".into(),
            offset_uri: None,
            offset_index: None,
        }
    }

    /// Lets the jam's list go on for a while, putting what it adds in the
    /// queue as the database does. Returns what was set to play and added.
    fn feed(app: &mut App, ctx: &egui::Context) -> (Vec<String>, Vec<String>) {
        let (mut played, mut added) = (Vec::new(), Vec::new());
        for _ in 0..40 {
            app.jam_feed(ctx);
            for command in sent(app) {
                match command {
                    Send::SetPlay(play) => played.push(play.song.uri),
                    Send::AddSongs(songs) => {
                        for song in songs {
                            added.push(song.uri.clone());
                            let me = app.jam.me.clone();
                            let room = app.jam.room.as_mut().expect("in a jam");
                            let at = 1 + room.queue.values().map(|it| it.at).max().unwrap_or(0);
                            room.queue
                                .insert(format!("{me}_{at}"), Queued { song, by: me, at });
                        }
                    }
                    _ => {}
                }
            }
        }
        (played, added)
    }

    const CONTROLS: Rules = Rules {
        guests_add: true,
        guests_control: true,
        vote_skip: true,
        locked: false,
    };

    #[test]
    fn a_guest_with_the_controls_plays_a_playlist_for_everybody() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", CONTROLS);
        let songs = uris(12);
        playlist(&mut app, &songs, 12);
        app.shuffle_wanted = false;
        assert!(app.jam_takes(&play_playlist(), &ctx));
        let (played, added) = feed(&mut app, &ctx);
        assert_eq!(app.jam_play().map(|play| &play.song.uri), Some(&songs[0]));
        assert!(played.len() <= 1, "started once");
        assert_eq!(added, songs[1..6], "a few wait, in their order");

        // As songs are played the next ones go in, up to the last.
        for round in 6..12 {
            let room = app.jam.room.as_mut().unwrap();
            let first = room
                .queue
                .iter()
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.clone())
                .unwrap();
            room.queue.remove(&first);
            assert_eq!(feed(&mut app, &ctx).1, songs[round..=round]);
        }
        app.jam.room.as_mut().unwrap().queue.clear();
        assert!(feed(&mut app, &ctx).1.is_empty());
        assert!(app.jam_list_name().is_none(), "the list is over");
    }

    #[test]
    fn a_guest_without_the_controls_queues_a_playlist() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        let songs = uris(8);
        playlist(&mut app, &songs, 8);
        app.shuffle_wanted = false;
        assert!(app.jam_takes(&play_playlist(), &ctx));
        let (played, added) = feed(&mut app, &ctx);
        assert!(played.is_empty(), "what plays is left alone");
        assert_eq!(added, songs[..5]);
    }

    #[test]
    fn stopping_a_playlist_takes_only_its_songs_off_the_queue() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", Rules::default());
        app.jam.room.as_mut().unwrap().queue.insert(
            "host_1".into(),
            Queued {
                song: song(B),
                by: "host".into(),
                at: 1,
            },
        );
        playlist(&mut app, &uris(8), 8);
        app.jam_takes(&play_playlist(), &ctx);
        feed(&mut app, &ctx);
        assert_eq!(app.jam.room.as_ref().unwrap().queue.len(), 6);
        app.jam_action(JamAction::StopList, &ctx);
        let removed = sent(&app)
            .iter()
            .filter(|command| matches!(command, Send::RemoveSong(_)))
            .count();
        assert_eq!(removed, 5);
        let room = app.jam.room.as_ref().unwrap();
        assert_eq!(room.queue.keys().collect::<Vec<_>>(), ["host_1"]);
        assert!(feed(&mut app, &ctx).1.is_empty(), "nothing more is added");
    }

    #[test]
    fn a_shuffled_playlist_plays_every_song_once() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", CONTROLS);
        let songs = uris(40);
        playlist(&mut app, &songs, 40);
        let shuffled = Action::ShufflePlay("spotify:playlist:mix".into());
        assert!(app.jam_takes(&shuffled, &ctx));
        let mut order = vec![app.jam_play().unwrap().song.uri.clone()];
        for _ in 0..10 {
            order.extend(feed(&mut app, &ctx).1);
            app.jam.room.as_mut().unwrap().queue.clear();
        }
        assert_ne!(order, songs, "mixed");
        order.sort();
        assert_eq!(order, songs, "each of them once");
    }

    #[test]
    fn a_long_playlist_goes_on_with_songs_that_load_later() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", CONTROLS);
        let songs = uris(6);
        playlist(&mut app, &songs[..2], 6);
        app.shuffle_wanted = false;
        app.jam_takes(&play_playlist(), &ctx);
        assert_eq!(feed(&mut app, &ctx).1, songs[1..2]);
        assert!(app.jam_list_name().is_some(), "more is on its way");
        playlist(&mut app, &songs, 6);
        assert_eq!(feed(&mut app, &ctx).1, songs[2..]);
    }

    #[test]
    fn a_list_the_host_plays_through_soloist_outlasts_a_queued_song() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "host", Rules::default());
        on_soloist(&mut app);
        let songs = uris(8);
        playlist(&mut app, &songs, 8);
        app.shuffle_wanted = false;
        // The third song is chosen in the playlist.
        let row = Action::PlayFromRow {
            context: RowContext::Context {
                uri: "spotify:playlist:mix".into(),
                editable_playlist: None,
            },
            uri: songs[2].clone(),
            index: 2,
        };
        assert!(app.jam_takes(&row, &ctx));
        assert_eq!(app.jam_play().unwrap().song.uri, songs[2]);
        assert_eq!(feed(&mut app, &ctx).1, songs[3..8]);
    }

    #[test]
    fn a_host_on_the_built_in_player_plays_their_own_list() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "host", Rules::default());
        playlist(&mut app, &uris(8), 8);
        assert!(!app.jam_takes(&play_playlist(), &ctx));
        assert!(app.jam_list_name().is_none());
    }

    #[test]
    fn an_artist_cannot_be_played_in_a_jam() {
        let ctx = egui::Context::default();
        let mut app = app();
        enter(&mut app, "guest", CONTROLS);
        let artist = Action::ShufflePlay("spotify:artist:someone".into());
        assert!(app.jam_takes(&artist, &ctx));
        assert!(app.jam_list_name().is_none());
        assert!(sent(&app).is_empty());
    }
}
