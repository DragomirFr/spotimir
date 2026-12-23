//! The decisions of a jam, with no input or output.
//!
//! Everything read here was written by other computers, so no number is
//! trusted: all arithmetic is `i64` and saturates.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

use super::{Command, GONE_MS, Member, Play, Queued, Room, ServerMs, Song, Uid};

// ---------------------------------------------------------------------------
// The room
// ---------------------------------------------------------------------------

/// Where the song is, not limited to its length; below `position_ms` before
/// a scheduled start.
fn raw_ms(play: &Play, server_now: ServerMs) -> i64 {
    let position = i64::from(play.position_ms);
    if play.playing {
        position.saturating_add(server_now.saturating_sub(play.at))
    } else {
        position
    }
}

/// Where the song should be now. Before a scheduled start it waits at
/// `position_ms`.
pub fn expected_ms(play: &Play, server_now: ServerMs) -> u32 {
    let raw = raw_ms(play, server_now).max(i64::from(play.position_ms));
    to_ms(raw.min(i64::from(play.song.ms)))
}

fn to_ms(ms: i64) -> u32 {
    u32::try_from(ms.max(0)).unwrap_or(u32::MAX)
}

/// How long until the song ends; `None` when its length isn't known.
fn remaining_ms(play: &Play, server_now: ServerMs) -> Option<i64> {
    (play.song.ms > 0).then(|| i64::from(play.song.ms).saturating_sub(raw_ms(play, server_now)))
}

/// Whether `ms` passed since `then`. A clock that jumped far back counts as
/// passed, so nothing waits forever.
fn passed(server_now: ServerMs, then: ServerMs, ms: i64) -> bool {
    let gone = server_now.saturating_sub(then);
    gone >= ms || gone < -2_000
}

/// Only Spotify's own songs and episodes are played.
fn playable(song: &Song) -> bool {
    song.uri.starts_with("spotify:track:") || song.uri.starts_with("spotify:episode:")
}

fn is_banned(room: &Room, uid: &str) -> bool {
    room.banned.get(uid).copied().unwrap_or(false)
}

fn is_live(member: &Member, server_now: ServerMs) -> bool {
    // A time far in the future is as wrong as one far in the past.
    server_now.saturating_sub(member.seen).unsigned_abs() <= GONE_MS.unsigned_abs()
}

/// Who is here: the host first, then by when they came.
pub fn live(room: &Room, server_now: ServerMs) -> Vec<(&str, &Member)> {
    let mut here: Vec<(&str, &Member)> = room
        .members
        .iter()
        .filter(|(uid, member)| is_live(member, server_now) && !is_banned(room, uid))
        .map(|(uid, member)| (uid.as_str(), member))
        .collect();
    here.sort_by_key(|(uid, member)| (!is_host(room, uid), member.joined, *uid));
    here
}

pub fn is_host(room: &Room, uid: &str) -> bool {
    !uid.is_empty() && room.meta.host == uid
}

/// What someone may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    pub add: bool,
    pub control: bool,
    /// Votes to skip count; off for the host too when the rule is off.
    pub vote_skip: bool,
    /// Rules, kicking, naming another host, removing any song.
    pub manage: bool,
}

/// What `uid` may do; nothing when they aren't in the jam.
pub fn may(room: &Room, uid: &str) -> May {
    let rules = room.meta.rules;
    if is_host(room, uid) {
        May {
            add: true,
            control: true,
            vote_skip: rules.vote_skip,
            manage: true,
        }
    } else if room.members.contains_key(uid) && !is_banned(room, uid) {
        May {
            add: rules.guests_add,
            control: rules.guests_control,
            vote_skip: rules.vote_skip,
            manage: false,
        }
    } else {
        May::default()
    }
}

/// A song waiting in the queue.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub key: &'a str,
    pub entry: &'a Queued,
    pub votes: usize,
    /// Added by me.
    pub mine: bool,
    /// The name of who added it, while they are a member.
    pub added_by: Option<&'a str>,
}

/// The queue in playing order: most votes first; among equal votes those who
/// added take turns, beginning after whoever added what plays now.
pub fn queue<'a>(room: &'a Room, me: &str) -> Vec<Row<'a>> {
    let last = room.play.as_ref().map_or("", |play| play.added_by.as_str());
    in_turn(room, rows(room, me), last)
}

fn rows<'a>(room: &'a Room, me: &str) -> Vec<Row<'a>> {
    room.queue
        .iter()
        .map(|(key, entry)| Row {
            key,
            entry,
            votes: room
                .votes
                .get(key)
                .map_or(0, |votes| votes.values().filter(|on| **on).count()),
            mine: entry.by == me,
            added_by: room
                .members
                .get(&entry.by)
                .map(|member| member.name.as_str())
                .filter(|name| !name.is_empty()),
        })
        .collect()
}

/// Puts `rows` in playing order when `last` added the song before them.
///
/// Turns go round by when people joined, which stays the same as songs leave
/// the queue: so the order shown is the order played. With no `last`, the
/// earliest song goes first.
fn in_turn<'a>(room: &'a Room, mut rows: Vec<Row<'a>>, last: &'a str) -> Vec<Row<'a>> {
    let seat = |uid: &'a str| {
        let joined = room.members.get(uid).map_or(i64::MAX, |it| it.joined);
        (joined, uid)
    };
    rows.sort_by_key(|row| (Reverse(row.votes), row.entry.at, row.key));
    let mut out: Vec<Row<'a>> = Vec::with_capacity(rows.len());
    let mut last = (!last.is_empty()).then(|| seat(last));
    for group in rows.chunk_by(|a, b| a.votes == b.votes) {
        let mut waiting: BTreeMap<(ServerMs, &'a str), VecDeque<Row<'a>>> = BTreeMap::new();
        for row in group {
            waiting
                .entry(seat(&row.entry.by))
                .or_default()
                .push_back(*row);
        }
        let mut turn = match last {
            Some(last) => after(&waiting, last),
            None => group.first().map(|row| seat(&row.entry.by)),
        };
        while let Some(now) = turn {
            if let Some(songs) = waiting.get_mut(&now) {
                out.extend(songs.pop_front());
                if songs.is_empty() {
                    waiting.remove(&now);
                }
            }
            last = Some(now);
            turn = after(&waiting, now);
        }
    }
    out
}

/// Whose turn it is after `last`, going round.
fn after<K: Ord + Copy, V>(waiting: &BTreeMap<K, V>, last: K) -> Option<K> {
    waiting
        .range((Bound::Excluded(last), Bound::Unbounded))
        .next()
        .or_else(|| waiting.iter().next())
        .map(|(seat, _)| *seat)
}

/// Where the votes to skip the play `serial` are kept.
pub fn skip_key(serial: u64) -> String {
    format!("s{serial}")
}

/// Votes to skip what plays from those here, and how many it takes.
pub fn skip_votes(room: &Room, server_now: ServerMs) -> (usize, usize) {
    let here = live(room, server_now);
    let votes = room
        .play
        .as_ref()
        .and_then(|play| room.skips.get(&skip_key(play.serial)));
    let count = votes.map_or(0, |votes| {
        here.iter()
            .filter(|(uid, _)| votes.get(*uid).copied().unwrap_or(false))
            .count()
    });
    (count, here.len() / 2 + 1)
}

/// Whether the host is gone and I have been here the longest.
pub fn should_take_host(room: &Room, me: &str, server_now: ServerMs) -> bool {
    // The host comes first while here.
    live(room, server_now)
        .first()
        .is_some_and(|(uid, _)| *uid == me && !is_host(room, uid))
}

// ---------------------------------------------------------------------------
// Keeping this computer in step
// ---------------------------------------------------------------------------

/// Samples the drift is judged from, and how far apart they are taken.
const SAMPLES: usize = 5;
const SAMPLE_EVERY_MS: i64 = 80;
/// Samples further apart than this mean the sound isn't running yet.
const STEADY_MS: i64 = 400;
/// Until a seek is heard and the reported position is true again.
const SEEK_SETTLES_MS: i64 = 1_500;
/// The same after a song finished loading.
const LOAD_SETTLES_MS: i64 = 400;
const SEEK_GAP_MS: i64 = 4_000;
/// The shortest time between seeks, when the jam itself jumped.
const JUMP_GAP_MS: i64 = 1_000;
/// How long a jump in the jam allows that shorter gap.
const JUMP_LASTS_MS: i64 = 5_000;
/// A change in the jam's position larger than this is a jump.
const JUMP_MS: i64 = 700;
const LOAD_PATIENCE_MS: i64 = 12_000;
/// So close to the end the next song is about to fix everything.
const END_MS: i64 = 3_000;
/// How long this computer may be in the next song before the jam is.
const AHEAD_MS: i64 = 5_000;
/// How long this computer may finish a song the jam has left.
const BEHIND_MS: i64 = 1_500;
/// A start further ahead than this isn't one that was scheduled.
const SCHEDULE_MS: i64 = 10_000;
const TOGGLE_AGAIN_MS: i64 = 1_000;
const MOST_LEAD_MS: i64 = 3_000;

/// This computer's player.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local<'a> {
    pub uri: Option<&'a str>,
    pub position_ms: u32,
    pub playing: bool,
    pub loading: bool,
}

/// What the player should do to be in step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    None,
    /// Load the play's song.
    Load {
        position_ms: u32,
        playing: bool,
    },
    Seek(u32),
    Pause,
    Resume,
}

/// How long the player takes to be heard after a correction, learned.
#[derive(Clone, Copy, Default)]
struct Lead(Option<i64>);

impl Lead {
    fn learn(&mut self, delay: i64) {
        let delay = delay.clamp(0, MOST_LEAD_MS);
        self.0 = Some(match self.0 {
            None => delay,
            Some(lead) => lead + (delay - lead) * 2 / 5,
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Load,
    Seek,
}

/// A load asked of the player.
struct Asked {
    uri: String,
    serial: u64,
    at: ServerMs,
    tries: u32,
    /// The player got to the song.
    arrived: bool,
}

/// The song the jam left last.
struct Left {
    uri: String,
    ms: u32,
    next: Option<String>,
    at: ServerMs,
}

/// Keeps this computer in step.
#[derive(Default)]
pub struct Sync {
    play: Option<Play>,
    left: Option<Left>,
    /// The song the samples are of.
    uri: Option<String>,
    /// When, and the reported position less that time: it stays the same
    /// while the song runs, whatever the jam does.
    samples: VecDeque<(ServerMs, i64)>,
    drift: Option<i32>,
    seek_lead: Lead,
    load_lead: Lead,
    /// A correction whose lateness isn't measured yet, with the lead it had.
    fixed: Option<(Kind, i64)>,
    /// No position is believed until then.
    quiet_until: Option<ServerMs>,
    asked: Option<Asked>,
    loading_since: Option<ServerMs>,
    ahead_since: Option<ServerMs>,
    last_seek: Option<ServerMs>,
    /// Seeks in a row that didn't keep the song in step.
    misses: u32,
    jumped: Option<ServerMs>,
    toggled: Option<ServerMs>,
    /// The position was already corrected during this pause.
    placed: bool,
}

impl Sync {
    /// What to do now so the player is where `play` is. Called several times
    /// a second; acts on a drift larger than `tolerance_ms`.
    pub fn step(
        &mut self,
        play: &Play,
        server_now: ServerMs,
        local: Local,
        tolerance_ms: u32,
    ) -> Fix {
        let tolerance = i64::from(tolerance_ms);
        self.notice(play, server_now, tolerance);
        if !playable(&play.song) {
            return Fix::None;
        }
        if self.uri.as_deref() != local.uri {
            self.uri = local.uri.map(str::to_owned);
            self.samples.clear();
            self.drift = None;
        }
        if local.loading {
            return self.loading(play, server_now, local);
        }
        self.loading_since = None;
        if self.finishing(play, server_now, local) {
            return Fix::None;
        }
        if local.uri != Some(play.song.uri.as_str()) {
            return self.wrong_song(play, server_now, local, tolerance);
        }
        self.ahead_since = None;
        if let Some(asked) = &mut self.asked
            && asked.uri == play.song.uri
        {
            asked.arrived = true;
        }
        match (play.playing, local.playing) {
            (false, true) => self.toggle(server_now, Fix::Pause),
            (false, false) => self.paused(play, local, tolerance),
            (true, false) => self.resume(play, server_now, local, tolerance),
            (true, true) => self.running(play, server_now, local, tolerance),
        }
    }

    /// How far ahead of the jam this computer is, when last measured.
    pub fn drift_ms(&self) -> Option<i32> {
        self.drift
    }

    /// Forgets the jam, but not how long this computer's player takes.
    pub fn reset(&mut self) {
        *self = Self {
            seek_lead: self.seek_lead,
            load_lead: self.load_lead,
            ..Self::default()
        };
    }

    fn lead(&self, kind: Kind) -> i64 {
        match kind {
            Kind::Load => self.load_lead.0.unwrap_or(600),
            Kind::Seek => self.seek_lead.0.unwrap_or(400),
        }
    }

    /// Compares `play` with the one before.
    fn notice(&mut self, play: &Play, server_now: ServerMs, tolerance: i64) {
        let Some(old) = &self.play else {
            self.play = Some(play.clone());
            return;
        };
        if old == play {
            return;
        }
        if old.serial != play.serial || old.song.uri != play.song.uri {
            self.left = Some(Left {
                uri: old.song.uri.clone(),
                ms: old.song.ms,
                next: old.next.as_ref().map(|next| next.uri.clone()),
                at: server_now,
            });
            self.fixed = None;
            self.ahead_since = None;
            self.placed = false;
        } else {
            let moved = raw_ms(play, server_now)
                .saturating_sub(raw_ms(old, server_now))
                .saturating_abs();
            if moved > tolerance.max(JUMP_MS) || old.playing != play.playing {
                self.jumped = Some(server_now);
                self.misses = 0;
                self.fixed = None;
                self.placed = false;
            }
        }
        self.play = Some(play.clone());
    }

    /// The jam has just gone on to the next song and this computer is about
    /// to, by itself and without a gap.
    fn finishing(&self, play: &Play, server_now: ServerMs, local: Local) -> bool {
        self.left.as_ref().is_some_and(|left| {
            play.playing
                && local.playing
                && local.uri == Some(left.uri.as_str())
                && left.next.as_deref() == Some(play.song.uri.as_str())
                && i64::from(local.position_ms) >= i64::from(left.ms) - BEHIND_MS
                && !passed(server_now, left.at, BEHIND_MS + 500)
        })
    }

    fn loading(&mut self, play: &Play, server_now: ServerMs, local: Local) -> Fix {
        self.samples.clear();
        self.hush(server_now, LOAD_SETTLES_MS);
        let since = *self.loading_since.get_or_insert(server_now);
        if ended(play, server_now) {
            return Fix::None;
        }
        let give_up = match &self.asked {
            Some(asked) if asked.uri == play.song.uri && asked.serial == play.serial => {
                passed(server_now, asked.at, patience(asked.tries))
            }
            // Still loading what the jam has left.
            Some(asked) if !asked.arrived => true,
            _ if local.uri == Some(play.song.uri.as_str()) => {
                passed(server_now, since, LOAD_PATIENCE_MS)
            }
            // Most likely on its way to the right song by itself.
            _ => passed(server_now, since, BEHIND_MS),
        };
        if give_up {
            self.load(play, server_now)
        } else {
            Fix::None
        }
    }

    fn wrong_song(
        &mut self,
        play: &Play,
        server_now: ServerMs,
        local: Local,
        tolerance: i64,
    ) -> Fix {
        if ended(play, server_now) {
            return Fix::None;
        }
        if play.playing
            && let Some(next) = &play.next
            && let Some(remaining) = remaining_ms(play, server_now)
        {
            if remaining <= END_MS {
                return Fix::None;
            }
            if local.uri == Some(next.uri.as_str())
                && remaining <= AHEAD_MS.saturating_add(tolerance)
            {
                let since = *self.ahead_since.get_or_insert(server_now);
                if !passed(server_now, since, AHEAD_MS) {
                    return Fix::None;
                }
            }
        }
        if let Some(asked) = &self.asked
            && asked.uri == play.song.uri
            && asked.serial == play.serial
        {
            let wait = if asked.arrived {
                SEEK_GAP_MS << asked.tries.min(4)
            } else {
                patience(asked.tries)
            };
            if !passed(server_now, asked.at, wait) {
                return Fix::None;
            }
        }
        self.load(play, server_now)
    }

    fn load(&mut self, play: &Play, server_now: ServerMs) -> Fix {
        let lead = self.lead(Kind::Load);
        let Some(target) = target(play, server_now, lead) else {
            return Fix::None;
        };
        let tries = match &self.asked {
            Some(asked) if asked.uri == play.song.uri && asked.serial == play.serial => {
                asked.tries.saturating_add(1)
            }
            _ => 0,
        };
        self.asked = Some(Asked {
            uri: play.song.uri.clone(),
            serial: play.serial,
            at: server_now,
            tries,
            arrived: false,
        });
        self.fixed = play.playing.then_some((Kind::Load, lead));
        self.samples.clear();
        self.quiet_until = None;
        self.hush(server_now, 1_000);
        Fix::Load {
            position_ms: target,
            playing: play.playing,
        }
    }

    /// Believes no position for the next `ms`.
    fn hush(&mut self, server_now: ServerMs, ms: i64) {
        let until = server_now.saturating_add(ms);
        self.quiet_until = Some(self.quiet_until.map_or(until, |old| old.max(until)));
    }

    fn quiet(&mut self, server_now: ServerMs) -> bool {
        // Far ahead only when the clock jumped back.
        let quiet = self
            .quiet_until
            .is_some_and(|until| (1..=5_000).contains(&until.saturating_sub(server_now)));
        if !quiet {
            self.quiet_until = None;
        }
        quiet
    }

    fn toggle(&mut self, server_now: ServerMs, fix: Fix) -> Fix {
        self.samples.clear();
        if self
            .toggled
            .is_some_and(|at| !passed(server_now, at, TOGGLE_AGAIN_MS))
        {
            return Fix::None;
        }
        self.toggled = Some(server_now);
        fix
    }

    /// Both are paused: go to the same place, which nobody hears.
    fn paused(&mut self, play: &Play, local: Local, tolerance: i64) -> Fix {
        self.toggled = None;
        self.samples.clear();
        let position = play.position_ms.min(play.song.ms);
        let off = i64::from(local.position_ms) - i64::from(position);
        self.drift = Some(to_drift(off));
        if play.song.ms == 0 || off.abs() <= tolerance || self.placed {
            return Fix::None;
        }
        self.placed = true;
        Fix::Seek(position)
    }

    /// The jam plays, this computer is paused.
    fn resume(&mut self, play: &Play, server_now: ServerMs, local: Local, tolerance: i64) -> Fix {
        if ended(play, server_now) || waits(play, server_now).is_some_and(|ms| ms > 100) {
            return Fix::None;
        }
        let off = i64::from(local.position_ms).saturating_sub(raw_ms(play, server_now));
        if !self.placed
            && off.saturating_abs() > tolerance
            && remaining_ms(play, server_now).is_some_and(|ms| ms > END_MS)
            && let Some(target) = target(play, server_now, self.lead(Kind::Seek))
        {
            self.placed = true;
            return Fix::Seek(target);
        }
        // From here on it is about to run: a seek now would only delay it.
        self.placed = true;
        self.hush(server_now, SEEK_SETTLES_MS);
        self.toggle(server_now, Fix::Resume)
    }

    fn running(&mut self, play: &Play, server_now: ServerMs, local: Local, tolerance: i64) -> Fix {
        self.toggled = None;
        self.placed = false;
        if ended(play, server_now) || self.quiet(server_now) {
            self.samples.clear();
            return Fix::None;
        }
        let Some(at) = self.running_at(server_now, local.position_ms) else {
            return Fix::None;
        };
        let Some(remaining) = remaining_ms(play, server_now) else {
            return Fix::None;
        };
        let off = at.saturating_sub(raw_ms(play, server_now));
        self.drift = Some(to_drift(off));
        if let Some((kind, lead)) = self.fixed.take()
            && off.saturating_abs() <= 2 * MOST_LEAD_MS
        {
            let delay = lead - off;
            match kind {
                Kind::Load => self.load_lead.learn(delay),
                Kind::Seek => self.seek_lead.learn(delay),
            }
        }
        // After seeks that didn't help it takes more to try again.
        let limit = if self.misses > 0 {
            tolerance + tolerance / 4
        } else {
            tolerance
        };
        let left_here = i64::from(play.song.ms).saturating_sub(at);
        if off.saturating_abs() <= limit
            || (play.next.is_some() && remaining.min(left_here) <= END_MS)
        {
            return Fix::None;
        }
        let jumped = self
            .jumped
            .is_some_and(|at| !passed(server_now, at, JUMP_LASTS_MS));
        let gap = if jumped {
            JUMP_GAP_MS
        } else {
            SEEK_GAP_MS << self.misses.min(4)
        };
        if self
            .last_seek
            .is_some_and(|at| !passed(server_now, at, gap))
        {
            return Fix::None;
        }
        let lead = self.lead(Kind::Seek);
        let Some(target) = target(play, server_now, lead) else {
            return Fix::None;
        };
        if target >= play.song.ms {
            return Fix::None;
        }
        // Needed again so soon: the last one didn't help.
        let again = self
            .last_seek
            .is_some_and(|at| !passed(server_now, at, gap * 2 + 10_000));
        self.misses = if again && !jumped {
            self.misses.saturating_add(1)
        } else {
            0
        };
        self.last_seek = Some(server_now);
        self.jumped = None;
        self.fixed = Some((Kind::Seek, lead));
        self.samples.clear();
        self.hush(server_now, SEEK_SETTLES_MS);
        Fix::Seek(target)
    }

    /// Where the player is, from the middle one of the last samples; `None`
    /// while there are too few or they disagree.
    fn running_at(&mut self, server_now: ServerMs, position_ms: u32) -> Option<i64> {
        if let Some((last, _)) = self.samples.back() {
            let gone = server_now.saturating_sub(*last);
            if !(0..=2_000).contains(&gone) {
                self.samples.clear();
            }
        }
        if self
            .samples
            .back()
            .is_none_or(|(last, _)| passed(server_now, *last, SAMPLE_EVERY_MS))
        {
            let offset = i64::from(position_ms).saturating_sub(server_now);
            self.samples.push_back((server_now, offset));
            if self.samples.len() > SAMPLES {
                self.samples.pop_front();
            }
        }
        if self.samples.len() < SAMPLES {
            return None;
        }
        let mut offsets: Vec<i64> = self.samples.iter().map(|(_, offset)| *offset).collect();
        offsets.sort_unstable();
        let spread = offsets[SAMPLES - 1].saturating_sub(offsets[0]);
        (spread <= STEADY_MS).then(|| offsets[SAMPLES / 2].saturating_add(server_now))
    }
}

/// How long to wait for a load before asking for it again.
fn patience(tries: u32) -> i64 {
    LOAD_PATIENCE_MS << tries.min(3)
}

fn to_drift(ms: i64) -> i32 {
    i32::try_from(ms).unwrap_or(if ms < 0 { i32::MIN } else { i32::MAX })
}

/// Whether the song is over and only a new play can follow.
fn ended(play: &Play, server_now: ServerMs) -> bool {
    play.playing && remaining_ms(play, server_now).is_some_and(|ms| ms <= 0)
}

/// How long until a scheduled start.
fn waits(play: &Play, server_now: ServerMs) -> Option<i64> {
    let ms = play.at.saturating_sub(server_now);
    (play.playing && ms > 0).then_some(ms)
}

/// Where to put the player so it is in step once it is heard, `lead` from
/// now; `None` while a scheduled start is further away than that.
fn target(play: &Play, server_now: ServerMs, lead: i64) -> Option<u32> {
    let at = match waits(play, server_now) {
        Some(ms) if ms > SCHEDULE_MS => i64::from(play.position_ms),
        Some(ms) if ms > lead => return None,
        _ if play.playing => raw_ms(play, server_now).saturating_add(lead),
        _ => i64::from(play.position_ms),
    };
    let longest = match play.song.ms {
        0 => i64::MAX,
        ms => i64::from(ms),
    };
    Some(to_ms(at.min(longest)))
}

// ---------------------------------------------------------------------------
// What the host's computer does for everybody
// ---------------------------------------------------------------------------

/// The next song is settled this long before the end.
const LOCK_MS: i64 = 20_000;
/// How long the database may take to show what was sent.
const ANSWER_MS: i64 = 2_000;
/// How long the host's own player may take to follow another's change.
const FOLLOW_MS: i64 = 3_000;
/// A position off by more than this is a seek.
const SEEKED_MS: i64 = 700;
/// How long it must stay so, as one wrong report would move everybody.
const SEEKED_FOR_MS: i64 = 200;
/// Less than a seek, but heard: how late the host's player was after one.
/// Said once it stayed so for a while, or everybody would be off all song.
const LATE_MS: i64 = 250;
const LATE_FOR_MS: i64 = 2_000;
/// A voted skip starts this much later, at once for all.
const START_IN_MS: i64 = 600;
/// The host's player loads for so long that it may never end.
const STUCK_MS: i64 = 5_000;
const TIDY_EVERY_MS: i64 = 15_000;
const REACTION_MS: i64 = 20_000;
const MEMBER_MS: i64 = 600_000;
const MOST_TIDIED: usize = 200;

/// The host's own player.
#[derive(Clone, Copy, Debug, Default)]
pub struct Playing<'a> {
    pub song: Option<&'a Song>,
    pub position_ms: u32,
    pub playing: bool,
    pub loading: bool,
    /// What it would play next with an empty queue.
    pub following_own: Option<&'a Song>,
}

/// The host's own player is on its way to a play it didn't start.
struct Follow {
    since: ServerMs,
    until: ServerMs,
    /// What it played before.
    from: Option<String>,
    matched: Option<ServerMs>,
}

/// The host's player is a little off what was published.
#[derive(Clone, Copy)]
struct Late {
    since: ServerMs,
    sum: i64,
    count: i64,
}

/// Keeps a jam going, on the host's computer.
#[derive(Default)]
pub struct Conductor {
    /// `room.play` as last seen, once there was a look.
    seen: Option<Option<Play>>,
    /// Sent and not in the room yet; believed until then.
    sent: Option<(Play, ServerMs)>,
    /// The highest serial seen.
    highest: u64,
    follow: Option<Follow>,
    /// Queue entries that were played: when they were added, and when their
    /// removal was sent.
    removing: BTreeMap<String, (ServerMs, ServerMs)>,
    /// The play the last entry was removed for: its serial, song and adder.
    removed_for: Option<(u64, String, Uid)>,
    /// The entry settled as next and who added it, as it may be gone by then.
    settled: Option<(String, Uid)>,
    /// The serial voted away, and what follows it.
    skipped: Option<(u64, Song, Option<String>)>,
    /// Since when the position differs.
    apart: Option<ServerMs>,
    late: Option<Late>,
    loading_since: Option<ServerMs>,
    tidied: Option<ServerMs>,
}

/// What one step of the [`Conductor`] looks at.
#[derive(Clone, Copy)]
struct Host<'a> {
    room: &'a Room,
    me: &'a str,
    now: ServerMs,
    local: Playing<'a>,
}

impl Conductor {
    /// What to send now. Does nothing unless `me` is the host.
    ///
    /// A `SetPlay` whose song isn't the one in `local` is a skip the others
    /// voted for: the host's own player has to follow it, like a play set by
    /// another member.
    pub fn step(
        &mut self,
        room: &Room,
        me: &str,
        server_now: ServerMs,
        local: Playing,
    ) -> Vec<Command> {
        let mut out = Vec::new();
        if !is_host(room, me) {
            self.reset();
            return out;
        }
        let host = Host {
            room,
            me,
            now: server_now,
            local,
        };
        self.observe(host, &mut out);
        if local.loading {
            self.apart = None;
            self.late = None;
            if let Some(follow) = &mut self.follow
                && !passed(server_now, follow.since, 20_000)
            {
                follow.until = follow.until.max(server_now.saturating_add(ANSWER_MS));
            }
            // Its position says nothing, but the others may still move on.
            let since = *self.loading_since.get_or_insert(server_now);
            if server_now.saturating_sub(since) > STUCK_MS
                && let Some(play) = self.current().cloned()
            {
                self.skip(host, &play, &mut out);
            }
        } else {
            self.loading_since = None;
            if !self.following(server_now, local) {
                self.conduct(host, &mut out);
            }
        }
        self.remove_again(room, server_now, &mut out);
        self.tidy(room, me, server_now, &mut out);
        out
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The play as it is, or will be once the database has what was sent.
    fn current(&self) -> Option<&Play> {
        match &self.sent {
            Some((play, _)) => Some(play),
            None => self.seen.as_ref()?.as_ref(),
        }
    }

    /// Takes in what the room says plays.
    fn observe(&mut self, host: Host, out: &mut Vec<Command>) {
        let Host {
            room,
            me,
            now: server_now,
            local,
        } = host;
        if self
            .sent
            .as_ref()
            .is_some_and(|(_, at)| passed(server_now, *at, ANSWER_MS))
        {
            self.sent = None;
        }
        if self.seen.as_ref() == Some(&room.play) {
            return;
        }
        let first = self.seen.is_none();
        let before = self.current().cloned();
        self.seen = Some(room.play.clone());
        let Some(play) = &room.play else {
            return;
        };
        let highest = self.highest;
        self.highest = highest.max(play.serial);
        if self.sent.as_ref().is_some_and(|(sent, _)| sent == play) {
            self.sent = None;
            return;
        }
        // One of mine from before the last one sent.
        if play.by == me {
            return;
        }
        self.sent = None;
        // A late write: the host's player still has it right and says so.
        if play.serial < highest {
            return;
        }
        if before.as_ref().is_some_and(|before| {
            before.serial == play.serial
                && before.song.uri == play.song.uri
                && before.playing == play.playing
                && raw_ms(before, server_now) == raw_ms(play, server_now)
        }) {
            return;
        }
        let start = play.at.saturating_sub(server_now).clamp(0, SCHEDULE_MS);
        self.follow(server_now, start, local);
        if !first && before.as_ref().is_none_or(|old| old.serial < play.serial) {
            self.remove_played(host, before.as_ref(), play, out);
        }
    }

    fn follow(&mut self, server_now: ServerMs, start_in: i64, local: Playing) {
        self.apart = None;
        self.late = None;
        self.follow = Some(Follow {
            since: server_now,
            until: server_now.saturating_add(start_in + FOLLOW_MS),
            from: local.song.map(|song| song.uri.clone()),
            matched: None,
        });
    }

    /// Whether differences are still the host's player catching up, and not
    /// the host's own doing.
    fn following(&mut self, server_now: ServerMs, local: Playing) -> bool {
        let Some(mut follow) = self.follow.take() else {
            return false;
        };
        let Some(play) = self.current() else {
            return false;
        };
        let uri = local.song.map(|song| song.uri.as_str());
        let there = uri == Some(play.song.uri.as_str());
        if there && local.playing == play.playing && !is_apart(play, server_now, local) {
            let since = *follow.matched.get_or_insert(server_now);
            if passed(server_now, since, 1_000) {
                return false;
            }
        } else {
            follow.matched = None;
            // Neither the song before nor the one asked for: the host chose.
            let chose = uri.is_some() && !there && uri != follow.from.as_deref();
            if chose || !(1..=60_000).contains(&follow.until.saturating_sub(server_now)) {
                return false;
            }
        }
        self.follow = Some(follow);
        true
    }

    fn conduct(&mut self, host: Host, out: &mut Vec<Command>) {
        let Host {
            me,
            now: server_now,
            local,
            ..
        } = host;
        let current = self.current().cloned();
        let own = local.song.filter(|song| playable(song));
        if let Some(song) = own
            && let Some(mut play) = self.own_change(song, current.as_ref(), server_now, local)
        {
            play.by = me.to_owned();
            self.start(host, current.as_ref(), play, out);
            return;
        }
        let Some(mut play) = current else {
            return;
        };
        if self.skip(host, &play, out) {
            return;
        }
        if playable(&play.song) && self.lock(host, &mut play) {
            play.by = me.to_owned();
            self.send(play, server_now, out);
        }
    }

    /// Goes on to the next song if the votes say so.
    fn skip(&mut self, host: Host, play: &Play, out: &mut Vec<Command>) -> bool {
        let Some(skip) = self.voted_skip(host, play) else {
            return false;
        };
        // The song skipped to has its own time to load.
        self.loading_since = None;
        self.follow(host.now, START_IN_MS, host.local);
        self.start(host, Some(play), skip, out);
        true
    }

    /// The play the host made with their own player, if it differs.
    fn own_change(
        &mut self,
        song: &Song,
        current: Option<&Play>,
        server_now: ServerMs,
        local: Playing,
    ) -> Option<Play> {
        let new_song = |serial| Play {
            song: song.clone(),
            position_ms: local.position_ms,
            at: server_now,
            playing: local.playing,
            serial,
            ..Play::default()
        };
        let Some(play) = current else {
            return Some(new_song(self.highest.saturating_add(1)));
        };
        if song.uri != play.song.uri || starts_again(play, server_now, local) {
            self.apart = None;
            return Some(new_song(self.highest.max(play.serial).saturating_add(1)));
        }
        let differs = if local.playing != play.playing {
            // Between two songs the player may report a pause.
            let between = play.playing
                && play.next.is_some()
                && remaining_ms(play, server_now)
                    .is_some_and(|ms| (-FOLLOW_MS..=1_000).contains(&ms));
            !between
        } else if is_apart(play, server_now, local) {
            passed(
                server_now,
                *self.apart.get_or_insert(server_now),
                SEEKED_FOR_MS,
            )
        } else {
            self.apart = None;
            if let Some(off) = self.steadily_late(play, server_now, local) {
                self.late = None;
                return Some(Play {
                    position_ms: to_ms(i64::from(expected_ms(play, server_now)) + off),
                    at: server_now,
                    ..play.clone()
                });
            }
            false
        };
        differs.then(|| {
            self.late = None;
            Play {
                position_ms: local.position_ms,
                at: server_now,
                playing: local.playing,
                ..play.clone()
            }
        })
    }

    /// How far the host's player is from `play`, on average, once that was
    /// more than [`LATE_MS`] for a while.
    fn steadily_late(&mut self, play: &Play, server_now: ServerMs, local: Playing) -> Option<i64> {
        let off = i64::from(local.position_ms) - i64::from(expected_ms(play, server_now));
        let matters = play.playing
            && off.abs() > LATE_MS
            && remaining_ms(play, server_now).is_some_and(|ms| ms > AHEAD_MS);
        let old = self.late.take();
        if !matters {
            return None;
        }
        let late = match old {
            Some(late) if (late.sum > 0) == (off > 0) => Late {
                sum: late.sum.saturating_add(off),
                count: late.count.saturating_add(1),
                ..late
            },
            _ => Late {
                since: server_now,
                sum: off,
                count: 1,
            },
        };
        self.late = Some(late);
        passed(server_now, late.since, LATE_FOR_MS).then_some(late.sum / late.count)
    }

    /// The play that follows a vote to skip, once per serial.
    fn voted_skip(&mut self, host: Host, play: &Play) -> Option<Play> {
        let Host {
            room,
            me,
            now: server_now,
            ..
        } = host;
        if !room.meta.rules.vote_skip
            || room.play.as_ref().map(|play| play.serial) != Some(play.serial)
        {
            return None;
        }
        let (votes, needed) = skip_votes(room, server_now);
        if votes < needed {
            return None;
        }
        let (song, next_key) = match &self.skipped {
            Some((serial, song, key)) if *serial == play.serial => {
                // Already followed by it; only here when the serial can't grow.
                if song.uri == play.song.uri {
                    return None;
                }
                (song.clone(), key.clone())
            }
            _ => match &play.next {
                Some(next) if self.still_queued(room, play) => {
                    (next.clone(), play.next_key.clone())
                }
                _ => self.pick(host, &play.added_by)?,
            },
        };
        self.settle(room, next_key.as_ref());
        self.skipped = Some((play.serial, song.clone(), next_key));
        Some(Play {
            song,
            position_ms: 0,
            at: server_now.saturating_add(START_IN_MS),
            playing: true,
            by: me.to_owned(),
            serial: self.highest.max(play.serial).saturating_add(1),
            ..Play::default()
        })
    }

    /// Whether the entry under `key` is on its way out. Keys are used again,
    /// so it has to be the same entry and not only the same key.
    fn is_removing(&self, key: &str, entry: &Queued) -> bool {
        self.removing
            .get(key)
            .is_some_and(|(at, _)| *at == entry.at)
    }

    /// Whether the settled next song still stands.
    fn still_queued(&self, room: &Room, play: &Play) -> bool {
        play.next.as_ref().is_some_and(|next| {
            play.next_key.as_ref().is_none_or(|key| {
                room.queue.get(key).is_some_and(|entry| {
                    entry.song.uri == next.uri && !self.is_removing(key, entry)
                })
            })
        })
    }

    /// The song to play next and its queue entry, after one `last` added.
    fn pick(&self, host: Host, last: &str) -> Option<(Song, Option<String>)> {
        let mut rows = rows(host.room, host.me);
        rows.retain(|row| playable(&row.entry.song) && !self.is_removing(row.key, row.entry));
        in_turn(host.room, rows, last)
            .first()
            .map(|row| (row.entry.song.clone(), Some(row.key.to_owned())))
            .or_else(|| {
                host.local
                    .following_own
                    .filter(|song| playable(song))
                    .map(|song| (song.clone(), None))
            })
    }

    /// Remembers who added the entry `key`.
    fn settle(&mut self, room: &Room, key: Option<&String>) {
        if let Some(key) = key
            && self.settled.as_ref().is_none_or(|(old, _)| old != key)
            && let Some(entry) = room.queue.get(key)
        {
            self.settled = Some((key.clone(), entry.by.clone()));
        }
    }

    /// Settles what follows `play` when it is time. Whether that changed it.
    fn lock(&mut self, host: Host, play: &mut Play) -> bool {
        if self.still_queued(host.room, play) {
            self.settle(host.room, play.next_key.as_ref());
            return false;
        }
        let picked = if remaining_ms(play, host.now).is_none_or(|ms| ms <= LOCK_MS) {
            self.pick(host, &play.added_by)
        } else {
            None
        };
        let (next, next_key) = match picked {
            Some((song, key)) => (Some(song), key),
            None => (None, None),
        };
        self.settle(host.room, next_key.as_ref());
        let changed = play.next != next || play.next_key != next_key;
        play.next = next;
        play.next_key = next_key;
        changed
    }

    /// Sends `play`, which follows `before`, and takes its song off the queue.
    fn start(&mut self, host: Host, before: Option<&Play>, mut play: Play, out: &mut Vec<Command>) {
        let mut removal = Vec::new();
        if before.is_none_or(|before| before.serial != play.serial) {
            play.added_by = self.remove_played(host, before, &play, &mut removal);
        }
        self.lock(host, &mut play);
        self.send(play, host.now, out);
        out.append(&mut removal);
    }

    fn send(&mut self, play: Play, server_now: ServerMs, out: &mut Vec<Command>) {
        self.apart = None;
        out.push(Command::SetPlay(play.clone()));
        self.sent = Some((play, server_now));
    }

    /// Removes the queue entry that `play` came from, once, and says who
    /// added it; nobody when it wasn't queued.
    fn remove_played(
        &mut self,
        host: Host,
        before: Option<&Play>,
        play: &Play,
        out: &mut Vec<Command>,
    ) -> Uid {
        let uri = play.song.uri.as_str();
        // Sent before, but the database never had it.
        if let Some((serial, song, by)) = &self.removed_for
            && *serial == play.serial
            && song == uri
        {
            return by.clone();
        }
        // The one skipped to, the one settled as next, or else the first of
        // that song: whoever queued it hears it now.
        let known = match (&self.skipped, before) {
            (Some((serial, song, Some(key))), Some(before))
                if *serial == before.serial && song.uri == uri =>
            {
                Some(key.clone())
            }
            (_, Some(before)) if before.next.as_ref().is_some_and(|next| next.uri == uri) => {
                before.next_key.clone()
            }
            _ => None,
        };
        let key = known.or_else(|| {
            queue(host.room, host.me)
                .into_iter()
                .find(|row| row.entry.song.uri == uri && !self.is_removing(row.key, row.entry))
                .map(|row| row.key.to_owned())
        });
        let Some(key) = key else {
            return Uid::new();
        };
        let entry = host
            .room
            .queue
            .get(&key)
            .filter(|entry| entry.song.uri == uri);
        let by = match (entry, &self.settled) {
            (Some(entry), _) => entry.by.clone(),
            (None, Some((settled, by))) if *settled == key => by.clone(),
            _ => Uid::new(),
        };
        if let Some(entry) = entry
            && !self.is_removing(&key, entry)
        {
            self.removed_for = Some((play.serial, uri.to_owned(), by.clone()));
            self.removing.insert(key.clone(), (entry.at, host.now));
            out.push(Command::RemoveSong(key));
        }
        by
    }

    /// Asks again for removals the database didn't do.
    fn remove_again(&mut self, room: &Room, server_now: ServerMs, out: &mut Vec<Command>) {
        self.removing.retain(|key, (added, at)| {
            if room.queue.get(key).is_none_or(|entry| entry.at != *added) {
                return false;
            }
            if passed(server_now, *at, ANSWER_MS) {
                *at = server_now;
                out.push(Command::RemoveSong(key.clone()));
            }
            true
        });
    }

    /// Clears what nobody needs any more.
    fn tidy(&mut self, room: &Room, me: &str, server_now: ServerMs, out: &mut Vec<Command>) {
        if self
            .tidied
            .is_some_and(|at| !passed(server_now, at, TIDY_EVERY_MS))
        {
            return;
        }
        let far = |at: ServerMs, ms: i64| {
            server_now.saturating_sub(at).unsigned_abs() > ms.unsigned_abs()
        };
        let reactions = room
            .reactions
            .iter()
            .filter(|(_, reaction)| far(reaction.at, REACTION_MS))
            .map(|(key, _)| ("reactions", key));
        let votes = room
            .votes
            .keys()
            .filter(|key| !room.queue.contains_key(*key))
            .map(|key| ("votes", key));
        let serial = room.play.as_ref().map_or(0, |play| play.serial);
        let skips = room
            .skips
            .keys()
            .filter(|key| {
                key.strip_prefix('s')
                    .and_then(|number| number.parse::<u64>().ok())
                    .is_none_or(|number| number < serial)
            })
            .map(|key| ("skips", key));
        let members = room
            .members
            .iter()
            .filter(|(uid, member)| *uid != me && far(member.seen, MEMBER_MS))
            .map(|(uid, _)| ("members", uid));
        let paths: Vec<String> = reactions
            .chain(votes)
            .chain(skips)
            .chain(members)
            // A key is one step of a path and never more.
            .filter(|(_, key)| !key.is_empty() && !key.contains('/'))
            .take(MOST_TIDIED)
            .map(|(place, key)| format!("{place}/{key}"))
            .collect();
        if !paths.is_empty() {
            self.tidied = Some(server_now);
            out.push(Command::Tidy(paths));
        }
    }
}

/// Whether the host's player is somewhere else in the song than `play`.
fn is_apart(play: &Play, server_now: ServerMs, local: Playing) -> bool {
    play.song.ms > 0
        && (i64::from(local.position_ms.min(play.song.ms))
            - i64::from(expected_ms(play, server_now)))
        .abs()
            > SEEKED_MS
}

/// Whether the host's player went from the end of `play` on to the same song
/// once more.
fn starts_again(play: &Play, server_now: ServerMs, local: Playing) -> bool {
    let ms = i64::from(play.song.ms);
    play.playing
        && local.playing
        && ms >= 5_000
        && play
            .next
            .as_ref()
            .is_some_and(|next| next.uri == play.song.uri)
        && remaining_ms(play, server_now).is_some_and(|left| left <= 2_000)
        && i64::from(local.position_ms) < (ms / 2).min(5_000)
}

#[cfg(test)]
mod tests {
    use super::super::{Meta, Reaction, Rules};
    use super::*;

    const T: ServerMs = 1_800_000_000_000;

    /// SplitMix64.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        /// From `low` to `high`, both included.
        fn range(&mut self, low: i64, high: i64) -> i64 {
            low + (self.next() % (high - low + 1) as u64) as i64
        }

        fn pick<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.range(0, of.len() as i64 - 1) as usize]
        }
    }

    fn song(name: &str, ms: u32) -> Song {
        Song {
            uri: format!("spotify:track:{name}"),
            title: name.into(),
            ms,
            ..Song::default()
        }
    }

    fn play(name: &str, position_ms: u32, at: ServerMs) -> Play {
        Play {
            song: song(name, 200_000),
            position_ms,
            at,
            playing: true,
            by: "host".into(),
            serial: 1,
            ..Play::default()
        }
    }

    fn member(name: &str, joined: i64) -> Member {
        Member {
            name: name.into(),
            joined: T + joined,
            seen: T,
        }
    }

    /// `host`, `a`, `b` and `c`, who came in this order.
    fn room() -> Room {
        Room {
            meta: Meta {
                host: "host".into(),
                created: T,
                rules: Rules::default(),
            },
            members: [
                ("host".to_owned(), member("Hana", 0)),
                ("a".to_owned(), member("Ada", 1)),
                ("b".to_owned(), member("Bo", 2)),
                ("c".to_owned(), member("Cy", 3)),
            ]
            .into(),
            ..Room::default()
        }
    }

    fn add(room: &mut Room, name: &str, by: &str, at: i64) {
        room.queue.insert(
            format!("k-{name}"),
            Queued {
                song: song(name, 200_000),
                by: by.into(),
                at: T + at,
            },
        );
    }

    fn vote(room: &mut Room, name: &str, by: &[&str]) {
        let votes = room.votes.entry(format!("k-{name}")).or_default();
        votes.extend(by.iter().map(|uid| (uid.to_string(), true)));
    }

    fn vote_skip(room: &mut Room, serial: u64, by: &[&str]) {
        let votes = room.skips.entry(skip_key(serial)).or_default();
        votes.extend(by.iter().map(|uid| (uid.to_string(), true)));
    }

    fn order(room: &Room) -> Vec<&str> {
        queue(room, "a")
            .iter()
            .map(|row| row.entry.song.title.as_str())
            .collect()
    }

    // -- the room ----------------------------------------------------------

    #[test]
    fn a_song_is_where_the_clock_says() {
        let mut it = play("x", 10_000, T);
        assert_eq!(expected_ms(&it, T + 5_000), 15_000);
        assert_eq!(expected_ms(&it, T + 900_000), 200_000);
        assert_eq!(expected_ms(&it, T - 600), 10_000);
        it.playing = false;
        assert_eq!(expected_ms(&it, T + 5_000), 10_000);
        it.position_ms = u32::MAX;
        assert_eq!(expected_ms(&it, T), 200_000);
        it.song.ms = 0;
        assert_eq!(expected_ms(&it, T), 0);
    }

    #[test]
    fn those_here_come_host_first_then_by_when_they_came() {
        let mut room = room();
        room.meta.host = "b".into();
        room.members.get_mut("a").unwrap().seen = T - GONE_MS - 1;
        let uids = |room: &Room| {
            live(room, T)
                .iter()
                .map(|(uid, _)| uid.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(uids(&room), ["b", "host", "c"]);
        room.members.get_mut("a").unwrap().seen = T - GONE_MS;
        assert_eq!(uids(&room), ["b", "host", "a", "c"]);
        room.members.get_mut("a").unwrap().seen = i64::MAX;
        room.banned.insert("c".into(), true);
        assert_eq!(uids(&room), ["b", "host"]);
    }

    #[test]
    fn rules_say_what_guests_may_do() {
        let mut room = room();
        assert_eq!(
            may(&room, "a"),
            May {
                add: true,
                control: false,
                vote_skip: true,
                manage: false
            }
        );
        room.meta.rules = Rules {
            guests_add: false,
            guests_control: true,
            vote_skip: false,
            ..Rules::default()
        };
        assert_eq!(
            may(&room, "a"),
            May {
                add: false,
                control: true,
                vote_skip: false,
                manage: false
            }
        );
        let host = may(&room, "host");
        assert!(host.add && host.control && host.manage);
        assert_eq!(may(&room, "stranger"), May::default());
        room.banned.insert("a".into(), true);
        assert_eq!(may(&room, "a"), May::default());
        room.meta.host.clear();
        assert!(!is_host(&room, ""));
    }

    #[test]
    fn votes_come_before_turns_and_turns_before_time() {
        let mut room = room();
        add(&mut room, "a1", "a", 1);
        add(&mut room, "a2", "a", 2);
        add(&mut room, "a3", "a", 3);
        add(&mut room, "b1", "b", 4);
        add(&mut room, "c1", "c", 5);
        add(&mut room, "b2", "b", 6);
        assert_eq!(order(&room), ["a1", "b1", "c1", "a2", "b2", "a3"]);
        vote(&mut room, "a3", &["b"]);
        vote(&mut room, "b2", &["a", "c"]);
        assert_eq!(order(&room), ["b2", "a3", "b1", "c1", "a1", "a2"]);
        // A vote taken back doesn't count.
        room.votes
            .get_mut("k-b2")
            .unwrap()
            .values_mut()
            .for_each(|on| *on = false);
        assert_eq!(order(&room)[0], "a3");
        let rows = queue(&room, "a");
        assert_eq!((rows[0].votes, rows[0].mine), (1, true));
        assert_eq!(rows[0].added_by, Some("Ada"));
        room.members.remove("a");
        assert_eq!(queue(&room, "a")[0].added_by, None);
    }

    #[test]
    fn songs_added_at_the_same_time_have_one_order() {
        let mut room = room();
        for (name, by) in [("z", "a"), ("y", "b"), ("x", "a"), ("w", "c")] {
            add(&mut room, name, by, 0);
        }
        // By key, and `a` has a turn before the second of theirs.
        assert_eq!(order(&room), ["w", "x", "y", "z"]);
    }

    /// Plays the queue from its top, one song after the other.
    fn played(mut room: Room) -> Vec<String> {
        let mut out = Vec::new();
        while let Some((key, by, title)) = queue(&room, "a").first().map(|row| {
            let entry = row.entry;
            (
                row.key.to_owned(),
                entry.by.clone(),
                entry.song.title.clone(),
            )
        }) {
            room.queue.remove(&key);
            room.play = Some(Play {
                added_by: by,
                ..play(&title, 0, T)
            });
            out.push(title);
        }
        out
    }

    #[test]
    fn turns_go_on_after_whoever_added_what_plays() {
        let mut room = room();
        for (at, name) in ["a1", "a2", "a3", "b1"].into_iter().enumerate() {
            add(&mut room, name, &name[..1], at as i64);
        }
        assert_eq!(order(&room), ["a1", "b1", "a2", "a3"]);
        assert_eq!(played(room.clone()), ["a1", "b1", "a2", "a3"]);
        room.play = Some(Play {
            added_by: "a".into(),
            ..play("a0", 0, T)
        });
        assert_eq!(order(&room), ["b1", "a1", "a2", "a3"]);
        // Someone who left, or never was here, still had their turn.
        room.members.remove("a");
        assert_eq!(order(&room)[0], "b1");
        room.play.as_mut().unwrap().added_by = "stranger".into();
        assert_eq!(queue(&room, "a").len(), 4);
    }

    #[test]
    fn what_is_shown_is_what_is_played() {
        let mut rng = Rng(3);
        for _ in 0..200 {
            let mut room = room();
            for number in 0..rng.range(1, 10) {
                let name = format!("s{number}");
                add(
                    &mut room,
                    &name,
                    rng.pick(&["a", "b", "c", "gone"]),
                    rng.range(0, 6),
                );
                let voters = rng.pick(&[&[] as &[&str], &["a"], &["b"], &["a", "b"]]);
                vote(&mut room, &name, voters);
            }
            room.play = Some(Play {
                added_by: rng.pick(&["", "a", "c", "gone"]).into(),
                ..play("x", 0, T)
            });
            assert_eq!(order(&room), played(room.clone()));
        }
    }

    #[test]
    fn more_than_half_of_those_here_skip() {
        let mut room = room();
        assert_eq!(skip_votes(&room, T), (0, 3));
        room.play = Some(play("x", 0, T));
        vote_skip(&mut room, 1, &["a", "b", "stranger"]);
        vote_skip(&mut room, 2, &["c"]);
        assert_eq!(skip_votes(&room, T), (2, 3));
        room.members.get_mut("c").unwrap().seen = T - 60_000;
        assert_eq!(skip_votes(&room, T), (2, 2));
        room.members.get_mut("a").unwrap().seen = T - 60_000;
        assert_eq!(skip_votes(&room, T), (1, 2));
    }

    #[test]
    fn the_longest_here_takes_over_from_a_host_who_is_gone() {
        let mut room = room();
        assert!(!should_take_host(&room, "a", T));
        room.members.get_mut("host").unwrap().seen = T - GONE_MS - 1;
        assert!(should_take_host(&room, "a", T));
        assert!(!should_take_host(&room, "b", T));
        assert!(!should_take_host(&room, "host", T));
        room.members.remove("host");
        room.members.get_mut("a").unwrap().seen = T - GONE_MS - 1;
        assert!(should_take_host(&room, "b", T));
    }

    // -- keeping in step ---------------------------------------------------

    /// Steps every 100 ms for `ms`, the player running at `off` from the
    /// jam, and returns the first fix and when.
    fn run(
        sync: &mut Sync,
        play: &Play,
        from: ServerMs,
        ms: i64,
        off: i64,
        tolerance: u32,
    ) -> Option<(i64, Fix)> {
        (0..ms / 100).find_map(|step| {
            let now = from + step * 100;
            let local = Local {
                uri: Some(&play.song.uri),
                position_ms: to_ms(raw_ms(play, now) + off),
                playing: true,
                loading: false,
            };
            let fix = sync.step(play, now, local, tolerance);
            (fix != Fix::None).then_some((step * 100, fix))
        })
    }

    fn at(uri: &str, position_ms: u32) -> Local<'_> {
        Local {
            uri: Some(uri),
            position_ms,
            playing: true,
            loading: false,
        }
    }

    #[test]
    fn a_small_drift_is_left_alone() {
        let it = play("x", 0, T);
        let mut sync = Sync::default();
        assert_eq!(run(&mut sync, &it, T + 9_000, 20_000, -240, 250), None);
        assert_eq!(sync.drift_ms(), Some(-240));
        assert_eq!(run(&mut sync, &it, T + 29_000, 20_000, 3_900, 4_000), None);
        let (after, fix) = run(&mut sync, &it, T + 49_000, 20_000, -300, 250).unwrap();
        assert!(after <= 600 && matches!(fix, Fix::Seek(_)));
    }

    #[test]
    fn one_wrong_report_moves_nothing() {
        let it = play("x", 0, T);
        let mut sync = Sync::default();
        for step in 0..100 {
            let now = T + 9_000 + step * 100;
            let off = if step % 7 == 3 { 5_000 } else { 40 };
            let local = at(&it.song.uri, to_ms(raw_ms(&it, now) + off));
            assert_eq!(sync.step(&it, now, local, 250), Fix::None);
        }
    }

    #[test]
    fn seeks_that_never_help_become_rare() {
        let it = Play {
            song: song("x", 3_000_000),
            ..play("x", 0, T)
        };
        let mut sync = Sync::default();
        let mut now = T + 9_000;
        let mut seeks = Vec::new();
        while let Some((after, _)) = run(&mut sync, &it, now, 300_000, -900, 250) {
            now += after;
            seeks.push(now);
            now += 100;
            if seeks.len() == 8 {
                break;
            }
        }
        let gaps: Vec<i64> = seeks.windows(2).map(|two| two[1] - two[0]).collect();
        assert!(gaps[0] >= SEEK_GAP_MS, "{gaps:?}");
        assert!(gaps.windows(2).all(|two| two[1] >= two[0]), "{gaps:?}");
        assert!(gaps[5] >= 60_000, "{gaps:?}");
    }

    #[test]
    fn the_lead_is_learned_for_seeks_and_loads_apart() {
        let it = play("x", 0, T);
        let mut sync = Sync::default();
        let local = Local::default();
        let Fix::Load { position_ms, .. } = sync.step(&it, T + 10_000, local, 250) else {
            panic!("no load");
        };
        assert_eq!(position_ms, 10_600);
        // The load took 200 ms longer than thought.
        assert!(run(&mut sync, &it, T + 11_000, 3_000, -200, 250).is_none());
        assert_eq!(sync.load_lead.0, Some(800));
        assert!(sync.seek_lead.0.is_none());
        // A seek that takes 900 ms: found out after the first.
        run(&mut sync, &it, T + 20_000, 3_000, -1_000, 250).unwrap();
        run(&mut sync, &it, T + 23_000, 4_000, -500, 250).unwrap();
        assert_eq!(sync.seek_lead.0, Some(900));
        sync.reset();
        assert_eq!(sync.seek_lead.0, Some(900));
        assert_eq!(sync.drift_ms(), None);
    }

    #[test]
    fn a_load_is_waited_for_and_then_asked_again() {
        let it = play("x", 0, T);
        let mut sync = Sync::default();
        let mut loads = Vec::new();
        for step in 0..1_500 {
            let now = T + step * 100;
            let local = Local {
                loading: step > 0,
                ..Local::default()
            };
            match sync.step(&it, now, local, 250) {
                Fix::None => {}
                Fix::Load { .. } => loads.push(now - T),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(loads, [0, 12_000, 36_000, 84_000]);
    }

    #[test]
    fn pauses_are_followed_and_placed() {
        let mut it = play("x", 0, T);
        let mut sync = Sync::default();
        sync.step(&it, T + 9_000, at(&it.song.uri, 9_000), 250);
        it = Play {
            position_ms: 10_000,
            at: T + 10_000,
            playing: false,
            ..it
        };
        let uri = it.song.uri.clone();
        let now = T + 10_300;
        assert_eq!(sync.step(&it, now, at(&uri, 10_300), 250), Fix::Pause);
        assert_eq!(sync.step(&it, now + 100, at(&uri, 10_400), 250), Fix::None);
        let mut local = Local {
            playing: false,
            ..at(&uri, 10_500)
        };
        assert_eq!(sync.step(&it, now + 200, local, 250), Fix::Seek(10_000));
        assert_eq!(sync.step(&it, now + 300, local, 250), Fix::None);
        local.position_ms = 10_000;
        it.playing = true;
        it.at = T + 20_000;
        assert_eq!(sync.step(&it, T + 20_200, local, 250), Fix::Resume);
        assert_eq!(sync.step(&it, T + 20_300, local, 250), Fix::None);
        // Late to the resume: first to the right place, unheard.
        it.at = T + 30_000;
        assert!(matches!(
            sync.step(&it, T + 31_300, local, 250),
            Fix::Seek(11_300..=12_500)
        ));
        assert_eq!(sync.step(&it, T + 31_400, local, 250), Fix::Resume);
    }

    #[test]
    fn a_paused_jam_loads_its_song_paused() {
        let mut it = play("x", 30_000, T);
        it.playing = false;
        assert_eq!(
            Sync::default().step(&it, T + 9_000, Local::default(), 250),
            Fix::Load {
                position_ms: 30_000,
                playing: false
            }
        );
    }

    #[test]
    fn being_in_the_next_song_a_moment_early_is_fine() {
        let mut it = play("x", 0, T);
        it.next = Some(song("y", 200_000));
        let y = song("y", 0).uri;
        let mut sync = Sync::default();
        // 200 ms early, then the new play is 3 s late.
        for step in 0..40 {
            let now = T + 199_800 + step * 100;
            let local = at(&y, step as u32 * 100);
            assert_eq!(sync.step(&it, now, local, 250), Fix::None);
        }
        let next = Play {
            serial: 2,
            ..play("y", 0, T + 200_000)
        };
        assert_eq!(sync.step(&next, T + 203_900, at(&y, 4_000), 250), Fix::None);
        // In the middle of a song it is the wrong one.
        let fix = Sync::default().step(&it, T + 100_000, at(&y, 0), 250);
        assert!(matches!(fix, Fix::Load { .. }));
    }

    #[test]
    fn finishing_the_song_before_is_fine_for_a_moment() {
        let mut old = play("x", 0, T);
        old.next = Some(song("y", 200_000));
        let new = Play {
            serial: 2,
            ..play("y", 0, T + 199_500)
        };
        let mut sync = Sync::default();
        let local = at(&old.song.uri, 199_300);
        sync.step(&old, T + 199_400, local, 250);
        assert_eq!(sync.step(&new, T + 199_600, local, 250), Fix::None);
        assert_eq!(sync.step(&new, T + 200_500, local, 250), Fix::None);
        assert!(matches!(
            sync.step(&new, T + 202_000, local, 250),
            Fix::Load { .. }
        ));
        // Not at its end: a skip, loaded at once.
        let mut sync = Sync::default();
        let local = at(&old.song.uri, 100_000);
        sync.step(&old, T + 100_000, local, 250);
        assert!(matches!(
            sync.step(&new, T + 199_600, local, 250),
            Fix::Load { .. }
        ));
    }

    #[test]
    fn nothing_moves_at_or_after_the_end() {
        let mut it = play("x", 0, T);
        it.next = Some(song("y", 200_000));
        let mut sync = Sync::default();
        assert_eq!(run(&mut sync, &it, T + 197_000, 3_000, -900, 250), None);
        it.next = None;
        for local in [
            at(&it.song.uri, 200_000),
            at("spotify:track:q", 5),
            Local::default(),
        ] {
            assert_eq!(sync.step(&it, T + 200_001, local, 250), Fix::None);
            assert_eq!(sync.step(&it, T + 900_000, local, 250), Fix::None);
        }
    }

    #[test]
    fn a_scheduled_start_is_loaded_just_in_time() {
        let it = play("x", 0, T + 1_500);
        let mut sync = Sync::default();
        sync.load_lead.learn(400);
        let first = (0..20).find_map(|step| {
            let now = T + step * 100;
            let fix = sync.step(&it, now, Local::default(), 250);
            (fix != Fix::None).then_some((now - T, fix))
        });
        let load = Fix::Load {
            position_ms: 0,
            playing: true,
        };
        assert_eq!(first, Some((1_100, load)));
    }

    #[test]
    fn a_jump_of_the_jam_is_followed_soon() {
        let mut it = play("x", 0, T);
        let mut sync = Sync::default();
        run(&mut sync, &it, T + 10_000, 2_000, -900, 250).unwrap();
        run(&mut sync, &it, T + 11_000, 2_000, 0, 250);
        it.position_ms = 60_000;
        let (after, fix) = run(&mut sync, &it, T + 13_000, 2_000, -60_000, 250).unwrap();
        assert!(after <= 500, "{after}");
        assert!(matches!(fix, Fix::Seek(73_000..=75_000)));
    }

    #[test]
    fn only_spotifys_songs_are_loaded() {
        let mut it = play("x", 0, T);
        for uri in ["", "spotify:local:x", "file:///etc/passwd"] {
            it.song.uri = uri.into();
            let fix = Sync::default().step(&it, T + 5_000, Local::default(), 250);
            assert_eq!(fix, Fix::None);
        }
    }

    // -- the host ----------------------------------------------------------

    fn playing(song: &Song, position_ms: i64) -> Playing<'_> {
        Playing {
            song: Some(song),
            position_ms: to_ms(position_ms),
            playing: true,
            loading: false,
            following_own: None,
        }
    }

    fn set_play(commands: &[Command]) -> Option<&Play> {
        let mut plays = commands.iter().filter_map(|command| match command {
            Command::SetPlay(play) => Some(play),
            _ => None,
        });
        let play = plays.next();
        assert!(plays.next().is_none(), "two plays at once");
        play
    }

    #[test]
    fn the_hosts_song_is_published_once_and_again_if_unanswered() {
        let mut room = room();
        let x = song("x", 200_000);
        let mut host = Conductor::default();
        assert!(host.step(&room, "a", T, playing(&x, 5_000)).is_empty());
        let sent = host.step(&room, "host", T, playing(&x, 5_000));
        let first = set_play(&sent).unwrap().clone();
        assert_eq!((first.serial, first.position_ms, first.at), (1, 5_000, T));
        assert_eq!(first.by, "host");
        for step in 1..20 {
            let local = playing(&x, 5_000 + step * 100);
            assert!(host.step(&room, "host", T + step * 100, local).is_empty());
        }
        let again = host.step(&room, "host", T + 2_000, playing(&x, 7_000));
        let again = set_play(&again).unwrap().clone();
        assert_eq!(again.serial, 1);
        room.play = Some(again);
        for step in 21..90 {
            let local = playing(&x, 5_000 + step * 100);
            assert!(host.step(&room, "host", T + step * 100, local).is_empty());
        }
    }

    #[test]
    fn the_hosts_pause_seek_and_song_are_published() {
        let mut room = room();
        let (x, y) = (song("x", 200_000), song("y", 200_000));
        room.play = Some(play("x", 0, T));
        let mut host = Conductor::default();
        assert!(host.step(&room, "host", T, playing(&x, 0)).is_empty());
        let mut local = playing(&x, 1_000);
        local.playing = false;
        let sent = host.step(&room, "host", T + 1_000, local);
        let paused = set_play(&sent).unwrap().clone();
        assert!(!paused.playing && paused.serial == 1 && paused.position_ms == 1_000);
        room.play = Some(paused);
        // Resumed, without waiting for the answer.
        let sent = host.step(&room, "host", T + 1_500, playing(&x, 1_000));
        room.play = set_play(&sent).cloned();
        assert!(room.play.as_ref().unwrap().playing);
        // Loading: nothing, however wrong.
        let mut local = playing(&y, 90_000);
        local.loading = true;
        assert!(host.step(&room, "host", T + 2_000, local).is_empty());
        // A seek, once it is seen twice.
        let sent = host.step(&room, "host", T + 2_100, playing(&x, 60_000));
        assert!(sent.is_empty());
        let sent = host.step(&room, "host", T + 2_300, playing(&x, 60_200));
        let seeked = set_play(&sent).unwrap().clone();
        assert_eq!((seeked.serial, seeked.position_ms), (1, 60_200));
        room.play = Some(seeked);
        let sent = host.step(&room, "host", T + 2_400, playing(&y, 0));
        assert_eq!(set_play(&sent).unwrap().serial, 2);
    }

    #[test]
    fn a_host_heard_a_little_late_after_a_seek_says_so_once() {
        let mut room = room();
        let x = song("x", 200_000);
        room.play = Some(play("x", 10_000, T));
        let mut host = Conductor::default();
        let mut sent = Vec::new();
        for step in 0..100 {
            let now = T + step * 100;
            // Late by 400 ms, give or take.
            let local = playing(&x, step * 100 + 9_600 + (step % 3 - 1) * 60);
            if let Some(play) = sent.last() {
                room.play = Some(Play::clone(play));
            }
            sent.extend(set_play(&host.step(&room, "host", now, local)).cloned());
        }
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].serial, sent[0].at), (1, T + 2_000));
        assert!((11_580..=11_620).contains(&sent[0].position_ms), "{sent:?}");
    }

    #[test]
    fn anothers_play_is_followed_and_not_echoed() {
        let mut room = room();
        let (x, y, z) = (song("x", 200_000), song("y", 200_000), song("z", 200_000));
        room.play = Some(play("x", 0, T));
        let mut host = Conductor::default();
        host.step(&room, "host", T, playing(&x, 0));
        let theirs = Play {
            by: "a".into(),
            serial: 2,
            ..play("y", 0, T + 1_000)
        };
        room.play = Some(theirs);
        let mut now = T + 1_200;
        while now < T + 4_100 {
            let local = playing(&x, now - T);
            assert!(host.step(&room, "host", now, local).is_empty());
            now += 100;
        }
        // It never followed: what the host hears counts.
        let sent = host.step(&room, "host", T + 4_300, playing(&x, 4_300));
        let back = set_play(&sent).unwrap();
        assert_eq!((back.serial, back.song.title.as_str()), (3, "x"));

        // It followed; then a pause is the host's own.
        let mut host = Conductor::default();
        host.step(&room, "host", T + 1_200, playing(&x, 1_200));
        for step in 0..12 {
            let now = T + 1_500 + step * 100;
            let local = playing(&y, now - T - 1_000);
            assert!(host.step(&room, "host", now, local).is_empty());
        }
        let mut local = playing(&y, 1_700);
        local.playing = false;
        let sent = host.step(&room, "host", T + 2_700, local);
        assert!(!set_play(&sent).unwrap().playing);

        // A third song is the host's choice, at once.
        let mut host = Conductor::default();
        host.step(&room, "host", T + 1_200, playing(&x, 1_200));
        let sent = host.step(&room, "host", T + 1_300, playing(&z, 0));
        assert_eq!(set_play(&sent).unwrap().song, z);
    }

    #[test]
    fn a_late_write_is_put_right() {
        let mut room = room();
        let y = song("y", 200_000);
        room.play = Some(Play {
            serial: 5,
            ..play("y", 0, T)
        });
        let mut host = Conductor::default();
        host.step(&room, "host", T, playing(&y, 0));
        room.play = Some(Play {
            serial: 4,
            by: "a".into(),
            ..play("x", 0, T)
        });
        let sent = host.step(&room, "host", T + 100, playing(&y, 100));
        let right = set_play(&sent).unwrap();
        assert_eq!((right.serial, right.song.title.as_str()), (6, "y"));
    }

    #[test]
    fn the_next_song_is_settled_near_the_end_and_kept() {
        let mut room = room();
        let (x, own) = (song("x", 200_000), song("own", 200_000));
        room.play = Some(play("x", 0, T));
        add(&mut room, "a1", "a", 1);
        add(&mut room, "b1", "b", 2);
        let mut host = Conductor::default();
        let mut step = |room: &Room, ms: i64| {
            let local = Playing {
                following_own: Some(&own),
                ..playing(&x, ms)
            };
            host.step(room, "host", T + ms, local)
        };
        assert!(step(&room, 179_900).is_empty());
        let sent = step(&room, 180_000);
        let locked = set_play(&sent).unwrap().clone();
        assert_eq!(locked.next_key.as_deref(), Some("k-a1"));
        // Nothing but `next` changed, so nobody corrects anything.
        assert_eq!((locked.position_ms, locked.at, locked.serial), (0, T, 1));
        room.play = Some(locked);
        // Votes come too late.
        vote(&mut room, "b1", &["b", "c"]);
        assert!(step(&room, 181_000).is_empty());
        // Removed: another one.
        room.queue.remove("k-a1");
        let sent = step(&room, 182_000);
        let sent = set_play(&sent).unwrap().clone();
        assert_eq!(sent.next_key.as_deref(), Some("k-b1"));
        room.play = Some(sent);
        room.queue.clear();
        room.votes.clear();
        let sent = step(&room, 183_000);
        let sent = set_play(&sent).unwrap().clone();
        assert_eq!(
            (sent.next.as_ref(), sent.next_key.as_ref()),
            (Some(&own), None)
        );
        room.play = Some(sent);
        assert!(step(&room, 184_000).is_empty());
    }

    #[test]
    fn going_on_to_the_next_song_takes_it_off_the_queue_once() {
        let mut room = room();
        add(&mut room, "y", "a", 1);
        add(&mut room, "z", "b", 2);
        let y = song("y", 15_000);
        let mut now_playing = play("x", 0, T);
        now_playing.next = Some(y.clone());
        now_playing.next_key = Some("k-y".into());
        room.play = Some(now_playing);
        let mut host = Conductor::default();
        host.step(
            &room,
            "host",
            T + 199_900,
            playing(&song("x", 200_000), 199_900),
        );
        let sent = host.step(&room, "host", T + 200_100, playing(&y, 100));
        let next = set_play(&sent).unwrap().clone();
        assert_eq!((next.serial, &next.song), (2, &y));
        // Short, so what follows it is settled at once, and isn't itself.
        assert_eq!(next.next_key.as_deref(), Some("k-z"));
        assert_eq!(sent[1..], [Command::RemoveSong("k-y".into())]);
        for step in 1..20 {
            let local = playing(&y, 100 + step * 100);
            let sent = host.step(&room, "host", T + 200_100 + step * 100, local);
            assert!(sent.is_empty(), "{sent:?}");
        }
        room.play = Some(next);
        let sent = host.step(&room, "host", T + 202_100, playing(&y, 2_100));
        assert_eq!(sent, [Command::RemoveSong("k-y".into())]);
        room.queue.remove("k-y");
        let sent = host.step(&room, "host", T + 209_000, playing(&y, 9_000));
        assert!(sent.is_empty());
    }

    #[test]
    fn the_same_song_twice_is_two_songs() {
        let mut room = room();
        let x = song("x", 200_000);
        add(&mut room, "x", "a", 1);
        let mut it = play("x", 0, T);
        it.next = Some(x.clone());
        it.next_key = Some("k-x".into());
        room.play = Some(it);
        let mut host = Conductor::default();
        assert!(
            host.step(&room, "host", T + 199_000, playing(&x, 199_000))
                .is_empty()
        );
        let sent = host.step(&room, "host", T + 200_050, playing(&x, 50));
        assert_eq!(set_play(&sent).unwrap().serial, 2);
        assert_eq!(sent[1..], [Command::RemoveSong("k-x".into())]);
    }

    #[test]
    fn a_song_the_host_or_a_guest_starts_early_leaves_the_queue() {
        let mut room = room();
        add(&mut room, "y", "a", 1);
        add(&mut room, "z", "b", 2);
        let (x, z) = (song("x", 200_000), song("z", 200_000));
        room.play = Some(play("x", 0, T));
        let mut host = Conductor::default();
        host.step(&room, "host", T, playing(&x, 0));
        let sent = host.step(&room, "host", T + 100, playing(&z, 0));
        assert_eq!(sent[1..], [Command::RemoveSong("k-z".into())]);
        room.queue.remove("k-z");
        room.play = Some(Play {
            by: "a".into(),
            serial: 3,
            ..play("y", 0, T + 500)
        });
        let sent = host.step(&room, "host", T + 600, playing(&z, 500));
        assert_eq!(sent, [Command::RemoveSong("k-y".into())]);
    }

    #[test]
    fn a_vote_to_skip_starts_the_next_song_for_all() {
        let mut room = room();
        let x = song("x", 200_000);
        room.play = Some(play("x", 0, T));
        add(&mut room, "y", "a", 1);
        vote_skip(&mut room, 1, &["a", "b"]);
        let mut host = Conductor::default();
        assert!(host.step(&room, "host", T, playing(&x, 0)).is_empty());
        vote_skip(&mut room, 1, &["c"]);
        room.meta.rules.vote_skip = false;
        assert!(
            host.step(&room, "host", T + 100, playing(&x, 100))
                .is_empty()
        );
        room.meta.rules.vote_skip = true;
        let sent = host.step(&room, "host", T + 200, playing(&x, 200));
        let skip = set_play(&sent).unwrap().clone();
        assert_eq!((skip.serial, skip.position_ms, skip.at), (2, 0, T + 800));
        assert!(skip.playing && skip.song.title == "y");
        assert_eq!(sent[1..], [Command::RemoveSong("k-y".into())]);
        // The host's player takes a while; nothing is sent meanwhile.
        for step in 3..15 {
            let local = playing(&x, step * 100);
            assert!(host.step(&room, "host", T + step * 100, local).is_empty());
        }
        room.play = Some(skip.clone());
        room.queue.clear();
        for step in 15..60 {
            let local = playing(&skip.song, step * 100 - 800);
            let sent = host.step(&room, "host", T + step * 100, local);
            assert!(set_play(&sent).is_none());
        }
        // Nothing left to skip to.
        vote_skip(&mut room, 2, &["a", "b", "c"]);
        let sent = host.step(&room, "host", T + 6_000, playing(&skip.song, 5_200));
        assert!(set_play(&sent).is_none());
    }

    #[test]
    fn the_play_says_who_added_its_song() {
        let mut room = room();
        for (at, name) in ["a1", "a2", "a3", "b1"].into_iter().enumerate() {
            add(&mut room, name, &name[..1], at as i64);
            room.queue.get_mut(&format!("k-{name}")).unwrap().song.ms = 30_000;
        }
        let own = song("own", 30_000);
        let mut host = Conductor::default();
        let mut hears = own.clone();
        let mut heard = Vec::new();
        // The host's player goes on to whatever is settled, every 30 s.
        for step in 0..1_500 {
            let now = T + step * 100;
            if step > 0 && step % 300 == 0 {
                let settled = room.play.as_ref().and_then(|play| play.next.clone());
                hears = settled.unwrap();
                // Gone at the last moment, and still known who added it.
                if hears.title == "a2" {
                    room.queue.remove("k-a2");
                }
            }
            let local = Playing {
                following_own: Some(&own),
                ..playing(&hears, step % 300 * 100)
            };
            for command in host.step(&room, "host", now, local) {
                match command {
                    Command::SetPlay(play) => {
                        let what = (play.song.title.clone(), play.added_by.clone());
                        if heard.last() != Some(&what) {
                            heard.push(what);
                        }
                        room.play = Some(play);
                    }
                    Command::RemoveSong(key) => drop(room.queue.remove(&key)),
                    other => panic!("{other:?}"),
                }
            }
        }
        let expected = [
            ("own", ""),
            ("a1", "a"),
            ("b1", "b"),
            ("a2", "a"),
            ("a3", "a"),
        ];
        assert_eq!(heard, expected.map(|(song, by)| (song.into(), by.into())));
    }

    #[test]
    fn a_host_stuck_loading_is_skipped_after_a_while() {
        let mut room = room();
        let x = song("x", 200_000);
        room.play = Some(play("x", 0, T));
        add(&mut room, "y", "b", 1);
        vote_skip(&mut room, 1, &["a", "b", "c"]);
        let mut host = Conductor::default();
        let mut sent = Vec::new();
        for step in 0..=70 {
            let mut local = playing(&x, 0);
            local.loading = true;
            for command in host.step(&room, "host", T + step * 100, local) {
                sent.push((step * 100, command));
            }
            // Answered a moment later.
            if let Some((_, Command::SetPlay(play))) = sent.first() {
                room.play = Some(play.clone());
                room.queue.clear();
            }
        }
        let plays: Vec<_> = sent
            .iter()
            .filter_map(|(at, command)| match command {
                Command::SetPlay(play) => Some((*at, play)),
                _ => None,
            })
            .collect();
        assert_eq!(plays.len(), 1);
        let (at, skip) = plays[0];
        assert_eq!((at, skip.serial, skip.song.title.as_str()), (5_100, 2, "y"));
        assert_eq!(skip.added_by, "b");
    }

    #[test]
    fn old_things_are_tidied_now_and_then() {
        let mut room = room();
        let x = song("x", 200_000);
        room.play = Some(Play {
            serial: 4,
            ..play("x", 0, T)
        });
        for (key, at) in [("old", T - 21_000), ("new", T), ("odd", i64::MAX)] {
            room.reactions.insert(
                key.into(),
                Reaction {
                    at,
                    ..Reaction::default()
                },
            );
        }
        add(&mut room, "y", "a", 0);
        vote(&mut room, "y", &["a"]);
        vote(&mut room, "gone", &["a"]);
        for serial in [3, 4, 5] {
            vote_skip(&mut room, serial, &[]);
        }
        room.skips.insert("junk".into(), BTreeMap::new());
        room.skips.insert("../../x".into(), BTreeMap::new());
        room.members.get_mut("b").unwrap().seen = T - 600_001;
        room.members.get_mut("c").unwrap().seen = T - 599_000;
        room.members.get_mut("host").unwrap().seen = 0;
        let mut host = Conductor::default();
        let expected = Command::Tidy(
            [
                "reactions/odd",
                "reactions/old",
                "votes/k-gone",
                "skips/junk",
                "skips/s3",
                "members/b",
            ]
            .map(str::to_owned)
            .into(),
        );
        let sent = host.step(&room, "host", T, playing(&x, 0));
        assert_eq!(sent, [expected]);
        let sent = host.step(&room, "host", T + 14_900, playing(&x, 14_900));
        assert!(sent.is_empty());
        let sent = host.step(&room, "host", T + 15_000, playing(&x, 15_000));
        assert_eq!(sent.len(), 1);
    }

    // -- anything goes -----------------------------------------------------

    #[test]
    fn hostile_values_never_panic() {
        const TIMES: [i64; 10] = [
            i64::MIN,
            i64::MIN + 1,
            -1,
            0,
            1,
            T - 1_000,
            T,
            T + 1_000,
            i64::MAX - 1,
            i64::MAX,
        ];
        const SPANS: [u32; 7] = [0, 1, 500, 5_000, 200_000, u32::MAX - 1, u32::MAX];
        const SERIALS: [u64; 5] = [0, 1, 2, u64::MAX - 1, u64::MAX];
        const NAMES: [&str; 4] = ["x", "y", "z", ""];
        const UIDS: [&str; 5] = ["host", "a", "b", "", "🦀/.."];
        let mut rng = Rng(7);
        let mut sync = Sync::default();
        let mut host = Conductor::default();
        let any_song = |rng: &mut Rng| {
            let mut it = song(rng.pick(&NAMES), rng.pick(&SPANS));
            if rng.range(0, 9) == 0 {
                it.uri.clear();
            }
            it
        };
        for round in 0..1_500 {
            let mut room = room();
            room.meta.host = rng.pick(&["host", "host", "host", "a", ""]).into();
            room.meta.rules.guests_control = rng.range(0, 1) == 0;
            for uid in UIDS {
                room.members.insert(
                    uid.into(),
                    Member {
                        name: uid.into(),
                        joined: rng.pick(&TIMES),
                        seen: rng.pick(&TIMES),
                    },
                );
                let entry = Queued {
                    song: any_song(&mut rng),
                    by: rng.pick(&UIDS).into(),
                    at: rng.pick(&TIMES),
                };
                room.queue.insert(uid.into(), entry);
                vote_skip(&mut room, rng.pick(&SERIALS), &[uid]);
                room.votes
                    .entry(rng.pick(&UIDS).into())
                    .or_default()
                    .insert(uid.into(), rng.range(0, 1) == 0);
                let reaction = Reaction {
                    at: rng.pick(&TIMES),
                    ..Reaction::default()
                };
                room.reactions.insert(uid.into(), reaction);
            }
            let play = Play {
                song: any_song(&mut rng),
                position_ms: rng.pick(&SPANS),
                at: rng.pick(&TIMES),
                playing: rng.range(0, 2) > 0,
                by: rng.pick(&UIDS).into(),
                added_by: rng.pick(&UIDS).into(),
                serial: rng.pick(&SERIALS),
                next: (rng.range(0, 1) == 0).then(|| any_song(&mut rng)),
                next_key: (rng.range(0, 1) == 0).then(|| rng.pick(&UIDS).into()),
            };
            room.play = (rng.range(0, 9) > 0).then(|| play.clone());
            let mine = any_song(&mut rng);
            // Several steps each, the clock jumping or running.
            let mut now = rng.pick(&TIMES);
            for _ in 0..rng.range(1, 12) {
                let local = Playing {
                    song: (rng.range(0, 3) > 0).then_some(&mine),
                    position_ms: rng.pick(&SPANS),
                    playing: rng.range(0, 3) > 0,
                    loading: rng.range(0, 4) == 0,
                    following_own: Some(&mine),
                };
                let sent = host.step(&room, "host", now, local);
                assert!(is_host(&room, "host") || sent.is_empty());
                set_play(&sent);
                let own = Local {
                    uri: local.song.map(|song| song.uri.as_str()),
                    position_ms: local.position_ms,
                    playing: local.playing,
                    loading: local.loading,
                };
                let tolerance = rng.pick(&[0, 250, 4_000, u32::MAX]);
                if let Fix::Seek(to)
                | Fix::Load {
                    position_ms: to, ..
                } = sync.step(&play, now, own, tolerance)
                {
                    assert!(play.song.ms == 0 || to <= play.song.ms);
                }
                assert!(expected_ms(&play, now) <= play.song.ms);
                assert!(live(&room, now).len() <= room.members.len());
                assert_eq!(queue(&room, "a").len(), room.queue.len());
                let _ = (skip_votes(&room, now), should_take_host(&room, "a", now));
                now = if rng.range(0, 5) == 0 {
                    rng.pick(&TIMES)
                } else {
                    now.saturating_add(rng.range(0, 3_000))
                };
            }
            if round % 50 == 0 {
                sync.reset();
                host.reset();
            }
        }
    }

    // -- everything together -------------------------------------------------

    /// A player like librespot: a load and a seek take a while to be heard,
    /// and until a seek is, the position is reported as if it already were.
    struct Player {
        song: Option<Song>,
        /// What is heard.
        position: i64,
        playing: bool,
        loading: bool,
        silent_until: i64,
        /// Reported during a seek: the position, and since when.
        claimed: (i64, i64),
        next: Option<Song>,
        ran_out: bool,
        load_ms: i64,
        seek_ms: i64,
        /// How much a load or seek differs from the last.
        spread: i64,
    }

    impl Player {
        fn new(rng: &mut Rng, spread: i64) -> Self {
            Self {
                song: None,
                position: 0,
                playing: false,
                loading: false,
                silent_until: 0,
                claimed: (0, 0),
                next: None,
                ran_out: false,
                load_ms: rng.range(300, 1_300),
                seek_ms: rng.range(100, 900),
                spread,
            }
        }

        fn load(&mut self, song: Song, position: u32, playing: bool, now: i64, rng: &mut Rng) {
            let takes = self.load_ms + rng.range(-self.spread, self.spread);
            self.song = Some(song);
            self.position = position.into();
            self.playing = playing;
            self.loading = true;
            self.ran_out = false;
            self.next = None;
            self.silent_until = now + takes.clamp(100, 1_500);
        }

        fn seek(&mut self, position: u32, now: i64, rng: &mut Rng) {
            let takes = self.seek_ms + rng.range(-self.spread, self.spread);
            self.position = position.into();
            self.claimed = (self.position, now);
            self.silent_until = now + takes.clamp(100, 1_500);
        }

        fn heard(&self, now: i64) -> bool {
            self.playing && self.song.is_some() && now >= self.silent_until
        }

        fn tick(&mut self, now: i64, ms: i64, rng: &mut Rng) {
            if now >= self.silent_until {
                self.loading = false;
            }
            if self.ran_out
                && let Some(next) = self.next.take()
            {
                self.load(next, 0, true, now, rng);
            }
            if !self.heard(now) {
                return;
            }
            self.position += ms;
            let length = self.song.as_ref().map_or(0, |song| i64::from(song.ms));
            if self.position >= length {
                self.position -= length;
                self.song = self.next.take();
                if self.song.is_none() {
                    self.position = 0;
                    self.playing = false;
                    self.ran_out = true;
                }
            }
        }

        fn reported(&self, now: i64, rng: &mut Rng) -> u32 {
            let position = if self.playing && !self.loading && now < self.silent_until {
                self.claimed.0 + now - self.claimed.1
            } else {
                self.position
            };
            let jitter = if self.playing { rng.range(-75, 75) } else { 0 };
            to_ms(position + jitter)
        }
    }

    struct Node {
        uid: &'static str,
        clock_off: i64,
        alive: bool,
        player: Player,
        sync: Sync,
        host: Conductor,
        room: Room,
        /// What the host's own player follows, and since when.
        follow: Option<(Play, i64)>,
        /// The play the host sent last.
        sent: Option<Play>,
        next_step: i64,
        /// Snapshots on their way here, and commands on their way out.
        inbox: VecDeque<(i64, Room)>,
        outbox: VecDeque<(i64, Command)>,
        seeks: BTreeMap<u64, usize>,
        took_host: Option<i64>,
    }

    #[derive(Clone, Copy)]
    enum Act {
        Pause,
        Resume,
        Seek(u32),
        /// The host presses next.
        Next,
        VoteSkip,
        /// A guest with control plays this.
        GuestPlays(&'static str),
        /// The host's computer is switched off.
        Vanish,
    }

    #[derive(Default)]
    struct Outcome {
        /// Samples within 300 ms, and all, once settled.
        good: usize,
        all: usize,
        played: Vec<(u64, String)>,
        most_seeks: usize,
        seeks: usize,
        guest_songs: usize,
        plays_sent: usize,
        host: String,
        queue_left: usize,
        errors: Vec<i64>,
        paused_wrong: usize,
    }

    const OWN: [&str; 4] = ["own1", "own2", "own3", "own4"];

    fn own_after(uri: Option<&str>, ms: u32) -> Option<Song> {
        let at = OWN
            .iter()
            .position(|name| Some(song(name, 0).uri.as_str()) == uri)
            .map_or(0, |at| at + 1);
        // From a queued song the host's own list goes on at its second.
        let at = if at == 0 { 1 } else { at };
        OWN.get(at).map(|name| song(name, ms))
    }

    impl Node {
        fn send(&mut self, command: Command, now: i64, rng: &mut Rng) {
            let mut due = now + rng.range(50, 500);
            if let Some((last, _)) = self.outbox.back() {
                due = due.max(*last);
            }
            self.outbox.push_back((due, command));
        }

        fn apply(&mut self, fix: Fix, play: &Play, now: i64, rng: &mut Rng) {
            match fix {
                Fix::None => {}
                Fix::Load {
                    position_ms,
                    playing,
                } => self
                    .player
                    .load(play.song.clone(), position_ms, playing, now, rng),
                Fix::Seek(to) => {
                    if self.player.playing {
                        *self.seeks.entry(play.serial).or_default() += 1;
                    }
                    self.player.seek(to, now, rng);
                }
                Fix::Pause => self.player.playing = false,
                Fix::Resume => self.player.playing = true,
            }
        }

        /// What the app does several times a second.
        fn step(&mut self, now: i64, own_ms: u32, rng: &mut Rng) {
            let clock = T + now + self.clock_off;
            let position_ms = self.player.reported(now, rng);
            let mine = self.player.song.clone();
            let uri = mine.as_ref().map(|song| song.uri.as_str());
            let local = Local {
                uri,
                position_ms,
                playing: self.player.playing,
                loading: self.player.loading,
            };
            if !is_host(&self.room, self.uid) {
                if should_take_host(&self.room, self.uid, clock)
                    && self.took_host.is_none_or(|at| now - at > 5_000)
                {
                    self.took_host = Some(now);
                    self.send(Command::TakeHost, now, rng);
                }
                if let Some(play) = self.room.play.clone() {
                    let fix = self.sync.step(&play, clock, local, 250);
                    self.apply(fix, &play, now, rng);
                    self.preload(&play);
                }
                return;
            }
            let own = own_after(uri, own_ms);
            let playing = Playing {
                song: mine.as_ref(),
                position_ms,
                playing: self.player.playing,
                loading: self.player.loading,
                following_own: own.as_ref(),
            };
            for command in self.host.step(&self.room, self.uid, clock, playing) {
                if let Command::SetPlay(play) = &command {
                    self.sent = Some(play.clone());
                    self.follow =
                        (Some(play.song.uri.as_str()) != uri).then(|| (play.clone(), now));
                }
                self.send(command, now, rng);
            }
            if let Some((play, since)) = self.follow.clone() {
                let fix = self.sync.step(&play, clock, local, 250);
                self.apply(fix, &play, now, rng);
                if now - since > 3_000 && !self.player.loading {
                    self.follow = None;
                }
            }
            if let Some(play) = self.sent.clone().or_else(|| self.room.play.clone()) {
                self.preload(&play);
            }
        }

        fn preload(&mut self, play: &Play) {
            let uri = self.player.song.as_ref().map(|song| song.uri.as_str());
            if uri == Some(play.song.uri.as_str()) || self.player.ran_out {
                self.player.next = play.next.clone();
            }
        }

        fn receive(&mut self, room: Room, now: i64) {
            if room.play != self.room.play
                && let Some(play) = &room.play
                && play.by != self.uid
            {
                self.sent = None;
                self.follow = is_host(&room, self.uid).then(|| (play.clone(), now));
            }
            self.room = room;
        }
    }

    struct Setup {
        seed: u64,
        length: i64,
        own_ms: u32,
        spread: i64,
        room: Room,
        acts: Vec<(i64, Act)>,
    }

    fn simulate(setup: Setup) -> Outcome {
        const TICK: i64 = 20;
        let mut rng = Rng(setup.seed);
        let mut out = Outcome::default();
        let mut server = setup.room;
        let mut acts = VecDeque::from(setup.acts);
        let mut nodes: Vec<Node> = ["host", "a", "b", "c"]
            .into_iter()
            .map(|uid| Node {
                uid,
                clock_off: rng.range(-40, 40),
                alive: true,
                player: Player::new(&mut rng, setup.spread),
                sync: Sync::default(),
                host: Conductor::default(),
                room: server.clone(),
                follow: None,
                sent: None,
                next_step: rng.range(0, 200),
                inbox: VecDeque::new(),
                outbox: VecDeque::new(),
                seeks: BTreeMap::new(),
                took_host: None,
            })
            .collect();
        nodes[0]
            .player
            .load(song(OWN[0], setup.own_ms), 0, true, 0, &mut rng);
        let mut disturbed = 0;
        for now in (0..setup.length).step_by(TICK as usize) {
            while acts.front().is_some_and(|(at, _)| *at <= now) {
                let Some((_, act)) = acts.pop_front() else {
                    break;
                };
                disturbed = now;
                let host = &mut nodes[0];
                match act {
                    Act::Pause => host.player.playing = false,
                    Act::Resume => host.player.playing = true,
                    Act::Seek(to) => host.player.seek(to, now, &mut rng),
                    Act::Next => {
                        let top = queue(&host.room, "host")
                            .first()
                            .map(|row| row.entry.song.clone());
                        let uri = host.player.song.as_ref().map(|song| song.uri.as_str());
                        if let Some(next) = top.or_else(|| own_after(uri, setup.own_ms)) {
                            host.player.load(next, 0, true, now, &mut rng);
                        }
                    }
                    Act::VoteSkip => {
                        let serial = server.play.as_ref().unwrap().serial;
                        vote_skip(&mut server, serial, &["a", "b", "c"]);
                    }
                    Act::GuestPlays(name) => {
                        let guest = &mut nodes[1];
                        let serial = guest.room.play.as_ref().unwrap().serial + 1;
                        let play = Play {
                            song: song(name, setup.own_ms),
                            by: "a".into(),
                            serial,
                            at: T + now + guest.clock_off,
                            ..play(name, 0, 0)
                        };
                        guest.send(Command::SetPlay(play), now, &mut rng);
                    }
                    Act::Vanish => host.alive = false,
                }
            }
            // The database.
            let mut changed = now % 1_000 == 0;
            for node in &mut nodes {
                if node.alive && now % 14_000 == 0 {
                    server.members.get_mut(node.uid).unwrap().seen = T + now;
                }
                while node.outbox.front().is_some_and(|(due, _)| *due <= now) {
                    let Some((_, command)) = node.outbox.pop_front() else {
                        break;
                    };
                    changed = true;
                    match command {
                        Command::SetPlay(play) => {
                            assert!(may(&server, node.uid).control);
                            out.plays_sent += 1;
                            if out.played.last().map(|(serial, _)| *serial) != Some(play.serial) {
                                out.played.push((play.serial, play.song.title.clone()));
                            }
                            server.play = Some(play);
                        }
                        Command::RemoveSong(key) => {
                            server.queue.remove(&key);
                        }
                        Command::TakeHost => {
                            server.meta.host = node.uid.into();
                            disturbed = now;
                        }
                        Command::Tidy(paths) => {
                            for path in paths {
                                let (place, key) = path.split_once('/').unwrap();
                                match place {
                                    "votes" => drop(server.votes.remove(key)),
                                    "skips" => drop(server.skips.remove(key)),
                                    "members" => drop(server.members.remove(key)),
                                    other => panic!("{other}"),
                                }
                            }
                        }
                        other => panic!("{other:?}"),
                    }
                }
            }
            for node in nodes.iter_mut().filter(|node| node.alive) {
                if changed {
                    let mut due = now + rng.range(50, 500);
                    if let Some((last, _)) = node.inbox.back() {
                        due = due.max(*last);
                    }
                    node.inbox.push_back((due, server.clone()));
                }
                while node.inbox.front().is_some_and(|(due, _)| *due <= now) {
                    if let Some((_, room)) = node.inbox.pop_front() {
                        node.receive(room, now);
                    }
                }
                node.player.tick(now, TICK, &mut rng);
                if now >= node.next_step {
                    node.next_step = now + rng.range(100, 250);
                    node.step(now, setup.own_ms, &mut rng);
                }
            }
            // How far apart what is heard is.
            if now % 100 != 0 || now - disturbed < 10_000 {
                continue;
            }
            let Some(host) = nodes
                .iter()
                .find(|node| node.alive && is_host(&server, node.uid))
            else {
                continue;
            };
            for guest in nodes
                .iter()
                .filter(|node| node.alive && node.uid != host.uid)
            {
                if !host.player.heard(now) {
                    out.paused_wrong +=
                        usize::from(!host.player.playing && guest.player.heard(now));
                    continue;
                }
                out.all += 1;
                if guest.player.heard(now) && guest.player.song == host.player.song {
                    let off = guest.player.position - host.player.position;
                    out.good += usize::from(off.abs() <= 300);
                    out.errors.push(off.abs());
                }
            }
        }
        for node in &nodes {
            out.most_seeks = out
                .most_seeks
                .max(node.seeks.values().copied().max().unwrap_or(0));
            out.seeks += node.seeks.values().sum::<usize>();
        }
        out.guest_songs = out.played.len() * 3;
        out.host = server.meta.host.clone();
        out.queue_left = server.queue.len();
        out.errors.sort_unstable();
        out
    }

    fn titles(out: &Outcome) -> Vec<&str> {
        out.played.iter().map(|(_, title)| title.as_str()).collect()
    }

    fn report(name: &str, runs: &[Outcome]) -> f64 {
        let sum = |of: fn(&Outcome) -> usize| runs.iter().map(of).sum::<usize>();
        let mut errors: Vec<i64> = runs.iter().flat_map(|out| out.errors.clone()).collect();
        errors.sort_unstable();
        let share = sum(|out| out.good) as f64 / sum(|out| out.all) as f64;
        println!(
            "{name}: {:.1}% within 300 ms (worst run {:.1}%), median {} ms, p95 {} ms; \
             {:.2} seeks per guest and song, at most {}; {:.1} plays sent per song",
            share * 100.0,
            runs.iter()
                .map(|out| out.good as f64 / out.all as f64 * 100.0)
                .fold(100.0, f64::min),
            errors[errors.len() / 2],
            errors[errors.len() * 95 / 100],
            sum(|out| out.seeks) as f64 / sum(|out| out.guest_songs) as f64,
            runs.iter().map(|out| out.most_seeks).max().unwrap(),
            sum(|out| out.plays_sent) as f64 / sum(|out| out.played.len()) as f64,
        );
        share
    }

    fn queued_room(ms: u32) -> Room {
        let mut room = room();
        for (name, by, at) in [
            ("a1", "a", 1),
            ("a2", "a", 2),
            ("b1", "b", 3),
            ("c1", "c", 4),
        ] {
            add(&mut room, name, by, at);
        }
        room.queue.values_mut().for_each(|entry| entry.song.ms = ms);
        vote(&mut room, "c1", &["a", "b"]);
        room
    }

    #[test]
    fn friends_stay_in_step_through_a_queue() {
        let runs: Vec<Outcome> = (0..4)
            .map(|seed| {
                simulate(Setup {
                    seed,
                    length: 255_000,
                    own_ms: 45_000,
                    spread: 150,
                    room: queued_room(45_000),
                    acts: vec![
                        (70_000, Act::Pause),
                        (85_000, Act::Resume),
                        (110_000, Act::Seek(30_000)),
                    ],
                })
            })
            .collect();
        for out in &runs {
            assert_eq!(titles(out), ["own1", "c1", "a1", "b1", "a2", "own2"]);
            assert_eq!(out.queue_left, 0);
            assert_eq!(out.paused_wrong, 0);
            assert!(out.most_seeks <= 5, "{}", out.most_seeks);
        }
        assert!(report("queue", &runs) > 0.95);
    }

    #[test]
    fn skips_start_the_next_song_for_all() {
        let runs: Vec<Outcome> = (100..105)
            .map(|seed| {
                let mut room = queued_room(60_000);
                room.meta.rules.guests_control = true;
                simulate(Setup {
                    seed,
                    length: 200_000,
                    own_ms: 60_000,
                    spread: 150,
                    room,
                    acts: vec![
                        (25_000, Act::VoteSkip),
                        (50_000, Act::Next),
                        (75_000, Act::VoteSkip),
                        (100_000, Act::GuestPlays("own3")),
                    ],
                })
            })
            .collect();
        for out in &runs {
            assert_eq!(titles(out), ["own1", "c1", "a1", "b1", "own3", "a2"]);
            assert_eq!(out.queue_left, 0);
            assert!(out.most_seeks <= 5, "{}", out.most_seeks);
        }
        assert!(report("skips", &runs) > 0.9);
    }

    #[test]
    fn a_jam_goes_on_when_its_host_vanishes() {
        let runs: Vec<Outcome> = (200..203)
            .map(|seed| {
                simulate(Setup {
                    seed,
                    length: 270_000,
                    own_ms: 100_000,
                    spread: 150,
                    room: queued_room(50_000),
                    acts: vec![(20_000, Act::Vanish)],
                })
            })
            .collect();
        for out in &runs {
            assert_eq!(out.host, "a");
            assert_eq!(titles(out), ["own1", "c1", "a1", "b1", "a2"]);
            assert!(out.most_seeks <= 5, "{}", out.most_seeks);
        }
        assert!(report("host vanishes", &runs) > 0.95);
    }

    #[test]
    fn an_erratic_player_is_not_made_to_stutter() {
        // Each load and seek takes anything from 100 to 1500 ms.
        let runs: Vec<Outcome> = (300..303)
            .map(|seed| {
                simulate(Setup {
                    seed,
                    length: 250_000,
                    own_ms: 60_000,
                    spread: 1_400,
                    room: queued_room(60_000),
                    acts: Vec::new(),
                })
            })
            .collect();
        for out in &runs {
            assert_eq!(titles(out), ["own1", "c1", "a1", "b1", "a2"]);
            assert!(out.most_seeks <= 5, "{}", out.most_seeks);
        }
        assert!(report("erratic player", &runs) > 0.6);
    }
}
