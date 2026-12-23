//! Jam: friends hear the same song at the same moment, share a queue and
//! vote on it. Listen along: follow what one person plays.
//!
//! Every copy of Spotimir plays from its own Spotify account. Only song
//! names, positions, the queue and the names people choose are shared,
//! through a Firebase Realtime Database.
//!
//! - `net` talks to the database on a thread of its own.
//! - `friends` keeps the list of friends and the letters between them.
//! - `core` decides, with no input or output: where the song should be, when
//!   to correct it, the queue's order, who may do what.
//! - `crate::app::jam` joins both to the player, `crate::ui::jam` draws.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod core;
pub mod friends;
pub mod net;

/// One database user: an anonymous sign-in, kept between launches.
pub type Uid = String;
/// Milliseconds since 1970 by the database's clock, never this computer's.
pub type ServerMs = i64;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    /// `spotify:track:…` or `spotify:episode:…`; nothing else is played.
    pub uri: String,
    pub title: String,
    pub artists: String,
    /// The cover, an `https://i.scdn.co/` address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    pub ms: u32,
}

/// What plays: the song was at `position_ms` at the moment `at`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Play {
    pub song: Song,
    pub position_ms: u32,
    pub at: ServerMs,
    pub playing: bool,
    /// Who changed it last.
    pub by: Uid,
    /// Who added the song to the queue, so turns are taken fairly and it can
    /// be shown; empty when it came from somebody's own player.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub added_by: Uid,
    /// One higher with every new song, so a late write is told apart.
    pub serial: u64,
    /// The song that follows, settled shortly before the end so every
    /// computer loads it early and starts it without a gap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<Song>,
    /// The queue entry `next` came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_key: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub name: String,
    pub joined: ServerMs,
    /// Refreshed every [`HEARTBEAT_MS`]; older than [`GONE_MS`] is gone.
    pub seen: ServerMs,
}

pub const HEARTBEAT_MS: i64 = 15_000;
pub const GONE_MS: i64 = 50_000;
pub const MOST_MEMBERS: usize = 32;
pub const MOST_QUEUED: usize = 200;
pub const NAME_CHARS: usize = 32;

/// What guests may do. The host may do everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub guests_add: bool,
    /// Play, pause, seek and skip.
    pub guests_control: bool,
    /// More than half of those here skip a song.
    pub vote_skip: bool,
    /// Nobody new comes in; whoever is in the jam stays.
    pub locked: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            guests_add: true,
            guests_control: false,
            vote_skip: true,
            locked: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub host: Uid,
    pub created: ServerMs,
    pub rules: Rules,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Queued {
    pub song: Song,
    pub by: Uid,
    pub at: ServerMs,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub emoji: String,
    pub by: Uid,
    pub at: ServerMs,
}

/// The emoji a reaction can be; anything else is dropped.
pub const REACTIONS: [&str; 6] = ["❤️", "🔥", "😂", "🎉", "👏", "😭"];

/// Something said in the jam's chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub text: String,
    /// The name it was said under, as whoever said it may have left.
    pub name: String,
    pub by: Uid,
    pub at: ServerMs,
    /// A song shown with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song: Option<Song>,
}

/// The longest message, in the UTF-16 units the rules count.
pub const MESSAGE_UNITS: usize = 500;

/// A jam as the database holds it, at `/jams/{code}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    pub meta: Meta,
    pub play: Option<Play>,
    pub members: BTreeMap<Uid, Member>,
    pub queue: BTreeMap<String, Queued>,
    /// Queue entry, then who voted for it.
    pub votes: BTreeMap<String, BTreeMap<Uid, bool>>,
    /// `s{serial}` of the play, then who wants to skip it.
    pub skips: BTreeMap<String, BTreeMap<Uid, bool>>,
    pub reactions: BTreeMap<String, Reaction>,
    pub banned: BTreeMap<Uid, bool>,
    /// By place; each person has a few, used in turn.
    pub chat: BTreeMap<String, Said>,
}

/// What someone who lets friends listen along plays, at
/// `/along/{along_key(user uri)}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beacon {
    pub owner: Uid,
    pub play: Option<Play>,
    pub seen: ServerMs,
    pub listeners: BTreeMap<Uid, Member>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open a jam under a new code and enter it as its host.
    Create {
        name: String,
        rules: Rules,
    },
    Join {
        code: String,
        name: String,
    },
    /// Leave; the last one out removes the jam.
    Leave,
    /// The host ends the jam for everybody.
    End,
    SetPlay(Play),
    AddSongs(Vec<Song>),
    RemoveSong(String),
    Vote {
        key: String,
        on: bool,
    },
    VoteSkip {
        serial: u64,
        on: bool,
    },
    React(String),
    Say {
        text: String,
        song: Option<Song>,
    },
    /// Take a message back, or as the host away.
    Unsay(String),
    Kick(Uid),
    SetRules(Rules),
    MakeHost(Uid),
    Rename(String),
    /// Take over from a host who is gone.
    TakeHost,
    /// Let friends listen along to `user_uri`: publish `play`. `None` stops.
    Broadcast(Option<(String, Option<Play>)>),
    /// Follow the beacon of `user_uri` under `name`. `None` stops.
    Follow(Option<(String, String)>),
    /// Remove these paths below the jam: old votes, skips, reactions and
    /// members who are gone. Host only.
    Tidy(Vec<String>),
    /// Look after friends, or stop.
    Social(bool),
    Friend(friends::Do),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoSuchJam,
    Full,
    Removed,
    Ended,
    /// The host lets nobody new in.
    Locked,
    /// The database refused, as for a guest without the right.
    Refused,
    Offline,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// In the jam `code` as `me`.
    Entered { code: String, me: Uid },
    /// The jam changed.
    Room(Box<Room>),
    /// Out of the jam: `None` when asked to leave.
    Left(Option<Trouble>),
    /// The connection dropped and is being tried again, or is back.
    Reconnecting(bool),
    /// A command didn't go through; the jam goes on.
    Failed(Trouble),
    /// The beacon followed changed; `None` when there is none.
    Followed(Option<Box<Beacon>>),
    /// This account already lets others listen along from somewhere else, so
    /// nothing is shared from here.
    NotShared,
    /// The names of those listening along to this account.
    Listeners(Vec<String>),
    /// The friends list or its letters changed.
    Friends(Box<friends::Friends>),
    Told(friends::Told),
}

/// Where the database is.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `https://….firebasedatabase.app`, without a slash at the end.
    pub database: String,
    /// The web API key: it names the project and is no secret.
    pub key: String,
    /// `https://identitytoolkit.googleapis.com`, or the emulator's.
    pub identity: String,
    /// `https://securetoken.googleapis.com`, or the emulator's.
    pub token: String,
    /// `ns` for the emulator, which serves several databases.
    pub namespace: Option<String>,
}

/// The Firebase project behind jams: its address and web key. The key only
/// names the project, as in any web page that uses Firebase; what anybody may
/// read or write is decided by `firebase/database.rules.json`. Without a
/// project Jam stays hidden.
const PROJECT: Option<(&str, &str)> = Some((
    "https://spotimir-aac5f-default-rtdb.europe-west1.firebasedatabase.app",
    "AIzaSyDCOdg8R6kZUjauS-KsffFt9RFycCFDLpE",
));

impl Config {
    pub fn load() -> Option<Self> {
        #[cfg(feature = "demo")]
        if let Ok(namespace) = std::env::var("SPOTIMIR_JAM_EMULATOR") {
            return Some(Self {
                database: "http://127.0.0.1:9000".into(),
                key: "demo".into(),
                identity: "http://127.0.0.1:9099/identitytoolkit.googleapis.com".into(),
                token: "http://127.0.0.1:9099/securetoken.googleapis.com".into(),
                namespace: Some(namespace),
            });
        }
        PROJECT.map(|(database, key)| Self {
            database: database.into(),
            key: key.into(),
            identity: "https://identitytoolkit.googleapis.com".into(),
            token: "https://securetoken.googleapis.com".into(),
            namespace: None,
        })
    }
}

/// The database key of a Spotify account's beacon: a hash, so the database
/// never lists account names.
pub fn along_key(user_uri: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("spotimir-along:{user_uri}").as_bytes());
    hash.iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
