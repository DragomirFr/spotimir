//! The jam's connection to the database, on a thread of its own.
//!
//! One task (`Net`) owns all state and never waits. Whatever talks to the
//! database runs beside it and reports back with a `Msg`:
//!
//! - a `watch` per stream (the jam, the beacon followed, the listeners of
//!   this account's own beacon), which reconnects by itself;
//! - a `Lane` for the jam, one for broadcasting and one for following. The
//!   writes in a lane go out one after another, in the order they were asked.
//!
//! Everybody in a jam can write some of it, so nothing read from the database
//! is trusted: `read_room` and `read_beacon` check it piece by piece and skip
//! what is wrong. The database's own rules are in
//! `firebase/database.rules.json`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use reqwest::Method;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{
    Beacon, Command, Config, Event, GONE_MS, HEARTBEAT_MS, MOST_MEMBERS, MOST_QUEUED, Member, Meta,
    MESSAGE_UNITS, NAME_CHARS, Play, Queued, REACTIONS, Reaction, Room, Rules, Said, ServerMs, Song, Trouble, Uid,
    along_key, friends,
};

/// How long a read or a write may take.
const REQUEST_TIME: Duration = Duration::from_secs(10);
/// The database says something every 30 s; a stream silent for longer is dead.
const SILENCE: Duration = Duration::from_secs(45);
/// Replaces the client's own limit, which would cut every stream short.
const STREAM_TIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long leaving may take once the handle is dropped.
const QUIT_TIME: Duration = Duration::from_secs(3);
/// Skips are kept for the song that plays and a few not yet tidied away.
const MOST_SKIPS: usize = 8;
const MOST_BANNED: usize = 200;
/// How long dropping the handle waits for that, so that the last thing an app
/// that is quitting says still goes out.
const GOODBYE_TIME: Duration = Duration::from_secs(1);
/// The most one message of a stream, one answer or a whole jam may take. A
/// full jam is a fraction of it, so more is somebody's doing.
const LARGEST: usize = 2 * 1024 * 1024;
/// The deepest path of a change; what we keep is five steps deep.
const DEEPEST: usize = 16;
/// Songs one person can have in the queue: the rules can't count, so each
/// has a place of its own under a key only its owner can write.
const SLOTS: usize = 25;
/// Messages one person has in the chat; the next takes the oldest's place.
const SAID: usize = 20;
/// Messages read at most.
const MOST_SAID: usize = 300;
/// A place just given away counts as taken this long, until it shows.
const SLOT_WAIT: Duration = Duration::from_secs(10);
/// Listeners gone for this long are cleared off this account's beacon.
const LISTENER_KEPT_MS: i64 = 10 * 60_000;
const TICK: Duration = Duration::from_secs(5);
const TICKS_A_BEAT: u32 = (HEARTBEAT_MS / 5_000) as u32;
const CLOCK_EVERY: Duration = Duration::from_secs(4 * 60);
const CLOCK_SAMPLES: usize = 5;
/// After this long without a heartbeat the host may have tidied us away, so
/// our missing entry doesn't mean we were removed.
const AWAY: Duration = Duration::from_secs(30);
/// The longest title or artist, in the UTF-16 units the rules count.
const TEXT_UNITS: usize = 300;
const LONGEST_SONG_MS: u32 = 86_400_000;
/// The largest whole number the database keeps exactly.
const LARGEST_SERIAL: u64 = 9_007_199_254_740_991;
/// Codes leave out 0 O 1 I L U, which look or sound like others.
const CODE_LETTERS: &[u8; 30] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LENGTH: usize = 8;

/// The connection. Dropping it leaves the jam.
pub struct Handle {
    tx: UnboundedSender<Msg>,
    shared: Arc<Shared>,
    /// Closed when the thread has said goodbye.
    done: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Handle {
    /// `wake` is called from the connection's thread after each event.
    /// `identity` is where the anonymous sign-in is kept (a private file).
    pub fn start(
        config: Config,
        client: reqwest::Client,
        identity: PathBuf,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (tx, rx) = unbounded_channel();
        let shared = Arc::new(Shared {
            events: Mutex::default(),
            clock: Mutex::default(),
            wake,
        });
        let api = Arc::new(Api {
            config,
            client,
            identity,
            session: tokio::sync::Mutex::default(),
            syncing: tokio::sync::Mutex::default(),
            shared: shared.clone(),
        });
        let net = Net::new(api, tx.clone());
        let (busy, done) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("jam".into())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => {
                        runtime.block_on(net.run(rx));
                        drop(busy);
                        runtime.shutdown_background();
                    }
                    Err(error) => log::error!("jam: no runtime: {error}"),
                }
            });
        if let Err(error) = thread {
            log::error!("jam: no thread: {error}");
        }
        Self {
            tx,
            shared,
            done: Mutex::new(done),
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(Msg::Command(Box::new(command)));
    }

    /// The events since the last call.
    pub fn poll(&self) -> Vec<Event> {
        std::mem::take(&mut lock(&self.shared.events))
    }

    /// The database's clock now, once it is known.
    pub fn server_now(&self) -> Option<ServerMs> {
        self.shared.now()
    }
}

impl Drop for Handle {
    /// The thread leaves the jam or takes down the beacon and ends. That is
    /// waited for only briefly, and not at all when there is nothing to leave.
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        let _ = lock(&self.done).recv_timeout(GOODBYE_TIME);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// What the interface's thread reads.
pub(super) struct Shared {
    events: Mutex<Vec<Event>>,
    clock: Mutex<Option<Clock>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Shared {
    pub(super) fn now(&self) -> Option<ServerMs> {
        lock(&self.clock).as_ref().map(Clock::now)
    }

    pub(super) fn event(&self, event: Event) {
        {
            let mut events = lock(&self.events);
            // Only the newest state counts while nobody polls.
            let replaces = matches!(
                (events.last(), &event),
                (Some(Event::Room(_)), Event::Room(_))
                    | (Some(Event::Followed(_)), Event::Followed(_))
            );
            if replaces {
                events.pop();
            }
            events.push(event);
        }
        (self.wake)();
    }
}

/// The database's clock, carried on by one that nobody can set.
#[derive(Clone, Copy, Debug)]
struct Clock {
    ms: ServerMs,
    at: Instant,
    /// The round trip it was read in; it is off by at most half of it.
    trip: Duration,
}

impl Clock {
    fn now(&self) -> ServerMs {
        self.ms + self.at.elapsed().as_millis() as ServerMs
    }

    /// Whether `newer` is likely closer: this one drifts as it ages, by up to
    /// a tenth of a millisecond a second.
    fn worse_than(&self, newer: &Self) -> bool {
        let age = newer.at.saturating_duration_since(self.at);
        newer.trip / 2 <= self.trip / 2 + age / 10_000
    }
}

// Requests.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fail {
    /// The rules said no.
    Refused,
    /// It isn't what `if-match` expected.
    Changed,
    /// The answer is larger than anything of ours.
    TooMuch,
    Offline,
}

impl From<Fail> for Trouble {
    fn from(fail: Fail) -> Self {
        match fail {
            Fail::Refused | Fail::Changed => Self::Refused,
            Fail::TooMuch => Self::Full,
            Fail::Offline => Self::Offline,
        }
    }
}

/// A signed-in anonymous user.
#[derive(Clone)]
pub(super) struct Session {
    pub(super) uid: Uid,
    token: String,
    refresh: String,
    /// When to fetch a new token, a while before this one ends.
    until: Instant,
}

struct Reply {
    body: Value,
    etag: Option<String>,
}

pub(super) struct Api {
    config: Config,
    client: reqwest::Client,
    identity: PathBuf,
    session: tokio::sync::Mutex<Option<Session>>,
    /// Held while the clock is read, so it is read once at a time.
    syncing: tokio::sync::Mutex<()>,
    pub(super) shared: Arc<Shared>,
}

/// "Now" by the database's clock, filled in as it writes.
pub(super) fn stamp() -> Value {
    json!({ ".sv": "timestamp" })
}

/// Tokens travel in addresses, so an error is logged without its address.
fn offline(error: reqwest::Error) -> Fail {
    log::debug!("jam: {}", error.without_url());
    Fail::Offline
}

/// Reads an answer to its end, or until it is too much.
async fn read_body(mut response: reqwest::Response) -> Result<Value, Fail> {
    let mut body = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(offline)? {
        if body.len() + bytes.len() > LARGEST {
            return Err(Fail::TooMuch);
        }
        body.extend_from_slice(&bytes);
    }
    serde_json::from_slice(&body).map_err(|_| Fail::Offline)
}

impl Api {
    /// The user, signing in or renewing the token where needed.
    pub(super) async fn session(&self) -> Result<Session, Fail> {
        let mut session = self.session.lock().await;
        if let Some(known) = session.as_ref()
            && Instant::now() < known.until
        {
            return Ok(known.clone());
        }
        let refresh = match session.as_ref() {
            Some(known) => Some(known.refresh.clone()),
            None => self.saved_refresh(),
        };
        let renewed = match refresh {
            Some(refresh) => self.renew(&refresh).await?,
            None => None,
        };
        let new = match renewed {
            Some(new) => new,
            None => self.sign_up().await?,
        };
        let same = session
            .as_ref()
            .is_some_and(|old| old.refresh == new.refresh && old.uid == new.uid);
        if !same {
            let kept = json!({ "uid": new.uid, "refresh": new.refresh }).to_string();
            if let Err(error) = fastframe_file::write_private(&self.identity, kept) {
                log::warn!("jam: the sign-in wasn't kept: {error}");
            }
        }
        *session = Some(new.clone());
        Ok(new)
    }

    fn saved_refresh(&self) -> Option<String> {
        let kept = std::fs::read(&self.identity).ok()?;
        let kept: Value = serde_json::from_slice(&kept).ok()?;
        text(&kept["refresh"]).filter(|refresh| !refresh.is_empty())
    }

    /// A new token for the same user; `None` when the user is no more.
    async fn renew(&self, refresh: &str) -> Result<Option<Session>, Fail> {
        let response = self
            .client
            .post(format!("{}/v1/token", self.config.token))
            .query(&[("key", &self.config.key)])
            .form(&[("grant_type", "refresh_token"), ("refresh_token", refresh)])
            .timeout(REQUEST_TIME)
            .send()
            .await
            .map_err(offline)?;
        let status = response.status();
        let body: Value = response.json().await.map_err(offline)?;
        if status.is_success() {
            return read_session(
                &body,
                ["user_id", "id_token", "refresh_token", "expires_in"],
            )
            .map(Some)
            .ok_or(Fail::Offline);
        }
        // Only these say the user is gone; anything else may pass.
        let reason = body["error"]["message"].as_str().unwrap_or_default();
        let gone = [
            "TOKEN_EXPIRED",
            "USER_DISABLED",
            "USER_NOT_FOUND",
            "INVALID_REFRESH_TOKEN",
        ];
        if gone.iter().any(|gone| reason.starts_with(gone)) {
            log::info!("jam: the kept sign-in is no longer valid");
            return Ok(None);
        }
        log::warn!("jam: signing in again failed with {status}");
        Err(Fail::Offline)
    }

    async fn sign_up(&self) -> Result<Session, Fail> {
        let response = self
            .client
            .post(format!("{}/v1/accounts:signUp", self.config.identity))
            .query(&[("key", &self.config.key)])
            .json(&json!({ "returnSecureToken": true }))
            .timeout(REQUEST_TIME)
            .send()
            .await
            .map_err(offline)?;
        let status = response.status();
        if !status.is_success() {
            log::warn!("jam: signing in failed with {status}");
            return Err(Fail::Offline);
        }
        let body: Value = response.json().await.map_err(offline)?;
        read_session(&body, ["localId", "idToken", "refreshToken", "expiresIn"])
            .ok_or(Fail::Offline)
    }

    /// Have the next request fetch a new token in place of `token`.
    async fn forget(&self, token: &str) {
        if let Some(session) = self.session.lock().await.as_mut()
            && session.token == token
        {
            session.until = Instant::now();
        }
    }

    fn address(&self, method: Method, path: &str, session: &Session) -> reqwest::RequestBuilder {
        // An empty path is the whole database: a change to several places.
        let request = self
            .client
            .request(method, format!("{}/{path}.json", self.config.database))
            .query(&[("auth", &session.token)]);
        match &self.config.namespace {
            Some(namespace) => request.query(&[("ns", namespace)]),
            None => request,
        }
    }

    /// Sends one request; a token refused as too old is renewed once.
    /// `matching` is the state the write expects, as an etag.
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        matching: Option<&str>,
    ) -> Result<Reply, Fail> {
        let mut renewed = false;
        loop {
            let session = self.session().await?;
            let mut request = self
                .address(method.clone(), path, &session)
                .timeout(REQUEST_TIME);
            if method == Method::GET {
                request = request.header("X-Firebase-ETag", "true");
            }
            if let Some(etag) = matching {
                request = request.header(reqwest::header::IF_MATCH, etag);
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(offline)?;
            let status = response.status();
            if status.is_success() {
                let etag = response
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|etag| etag.to_str().ok())
                    .map(str::to_owned);
                let body = read_body(response).await?;
                return Ok(Reply { body, etag });
            }
            let reason = response.text().await.unwrap_or_default();
            match status.as_u16() {
                401 if !renewed && !reason.contains("Permission denied") => {
                    renewed = true;
                    self.forget(&session.token).await;
                }
                412 => return Err(Fail::Changed),
                400 | 401 | 403 | 404 => {
                    log::debug!("jam: {method} refused with {status}");
                    return Err(Fail::Refused);
                }
                _ => {
                    log::debug!("jam: {method} failed with {status}");
                    return Err(Fail::Offline);
                }
            }
        }
    }

    pub(super) async fn get(&self, path: &str) -> Result<Value, Fail> {
        let reply = self.request(Method::GET, path, None, None).await?;
        Ok(reply.body)
    }

    pub(super) async fn put(&self, path: &str, value: &Value) -> Result<(), Fail> {
        self.request(Method::PUT, path, Some(value), None)
            .await
            .map(drop)
    }

    /// Writes several paths below `path` at once: all of them or none.
    pub(super) async fn patch(&self, path: &str, values: &Value) -> Result<(), Fail> {
        self.request(Method::PATCH, path, Some(values), None)
            .await
            .map(drop)
    }

    pub(super) async fn delete(&self, path: &str) -> Result<(), Fail> {
        self.request(Method::DELETE, path, None, None)
            .await
            .map(drop)
    }

    /// Reads the database's clock several times and keeps the quickest
    /// answer: half its round trip is how far off it can be.
    pub(super) async fn sync_clock(&self, wanted: ClockWanted) -> Result<(), Fail> {
        let _one = self.syncing.lock().await;
        if wanted == ClockWanted::Any && lock(&self.shared.clock).is_some() {
            return Ok(());
        }
        let path = format!("clock/{}", self.session().await?.uid);
        let mut best: Option<Clock> = None;
        for _ in 0..CLOCK_SAMPLES {
            let asked = Instant::now();
            let reply = self
                .request(Method::PUT, &path, Some(&stamp()), None)
                .await?;
            let trip = asked.elapsed();
            let ms = whole(&reply.body).ok_or(Fail::Offline)?;
            if best.is_none_or(|best| trip < best.trip) {
                best = Some(Clock {
                    ms,
                    at: asked + trip / 2,
                    trip,
                });
            }
        }
        let mut clock = lock(&self.shared.clock);
        if let Some(best) = best
            && (wanted == ClockWanted::Anew || clock.is_none_or(|clock| clock.worse_than(&best)))
        {
            *clock = Some(best);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClockWanted {
    /// Only if it isn't known yet.
    Any,
    Fresh,
    /// The computer may have slept: forget the one known.
    Anew,
}

/// Keeps the clock right for as long as something needs it.
async fn keep_clock(api: Arc<Api>) {
    let mut tries = Backoff::default();
    loop {
        match api.sync_clock(ClockWanted::Fresh).await {
            Ok(()) => {
                tries = Backoff::default();
                tokio::time::sleep(CLOCK_EVERY).await;
            }
            Err(_) => tokio::time::sleep(tries.next()).await,
        }
    }
}

fn read_session(body: &Value, [uid, token, refresh, seconds]: [&str; 4]) -> Option<Session> {
    let lasts = match &body[seconds] {
        Value::String(seconds) => seconds.parse().ok()?,
        seconds => seconds.as_u64()?,
    };
    Some(Session {
        uid: text(&body[uid]).filter(|uid| is_segment(uid))?,
        token: text(&body[token])?,
        refresh: text(&body[refresh])?,
        until: Instant::now() + Duration::from_secs(lasts.saturating_sub(300).max(30)),
    })
}

/// Waits longer after each failure, never the same time on two computers.
#[derive(Clone, Copy, Debug, Default)]
struct Backoff {
    failures: u32,
}

impl Backoff {
    const FIRST: Duration = Duration::from_millis(250);
    const LONGEST: Duration = Duration::from_secs(30);

    fn next(&mut self) -> Duration {
        self.after(rand::random_range(0.5..1.0))
    }

    /// `part` of the full wait is taken, from a half to all of it.
    fn after(&mut self, part: f64) -> Duration {
        let full = Self::FIRST
            .saturating_mul(1 << self.failures.min(16))
            .min(Self::LONGEST);
        self.failures += 1;
        full.mul_f64(part)
    }
}

// Streams.

/// Cuts a `text/event-stream` into events, however its bytes arrive.
#[derive(Default)]
struct Sse {
    /// The line so far. Bytes, since a cut may fall inside a character.
    line: Vec<u8>,
    name: String,
    data: Option<String>,
}

impl Sse {
    /// How much is kept of an event that isn't complete.
    fn held(&self) -> usize {
        self.line.len() + self.data.as_ref().map_or(0, String::len)
    }

    /// The events, as name and data, that `bytes` completes.
    fn feed(&mut self, bytes: &[u8]) -> Vec<(String, String)> {
        let mut events = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            self.line.extend_from_slice(&rest[..end]);
            rest = &rest[end + 1..];
            let line = std::mem::take(&mut self.line);
            let line = String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(&line));
            if line.is_empty() {
                let name = std::mem::take(&mut self.name);
                if let Some(data) = self.data.take() {
                    events.push((name, data));
                }
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.name = value.into(),
                "data" => match &mut self.data {
                    Some(data) => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    None => self.data = Some(value.into()),
                },
                _ => {}
            }
        }
        self.line.extend_from_slice(rest);
        events
    }
}

/// Puts `data` at `path` in `tree` as the database does: `null` removes, and
/// a branch without leaves is no branch.
fn put_at(tree: &mut Value, path: &[&str], data: Value) {
    let Some((first, rest)) = path.split_first() else {
        *tree = data;
        return;
    };
    if let Value::Array(list) = tree {
        // The database shows keys that count up from 0 as a list.
        *tree = list
            .drain(..)
            .enumerate()
            .filter(|(_, value)| !value.is_null())
            .map(|(index, value)| (index.to_string(), value))
            .collect::<Map<_, _>>()
            .into();
    }
    if !tree.is_object() {
        *tree = Map::new().into();
    }
    let Value::Object(map) = tree else { return };
    let child = map.entry(*first).or_insert(Value::Null);
    put_at(child, rest, data);
    if child.is_null() || child.as_object().is_some_and(Map::is_empty) {
        map.remove(*first);
    }
    if map.is_empty() {
        *tree = Value::Null;
    }
}

/// Whether `value` takes more than `most` bytes, roughly as it was sent.
fn is_larger(value: &Value, most: usize) -> bool {
    /// Takes the size of `value` off `left`; `None` once nothing is left.
    fn take(value: &Value, left: usize) -> Option<usize> {
        let left = left.checked_sub(8)?;
        match value {
            Value::String(text) => left.checked_sub(text.len()),
            Value::Array(list) => list.iter().try_fold(left, |left, value| take(value, left)),
            Value::Object(map) => map.iter().try_fold(left, |left, (key, value)| {
                take(value, left.checked_sub(key.len())?)
            }),
            _ => Some(left),
        }
    }
    take(value, most).is_none()
}

/// The steps of a path.
fn steps(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|step| !step.is_empty())
}

/// One change of a stream. The keys of a merge can be paths themselves.
struct Change {
    path: String,
    data: Value,
    merge: bool,
}

impl Change {
    fn read(data: &str, merge: bool) -> Option<Self> {
        let Value::Object(mut change) = serde_json::from_str(data).ok()? else {
            return None;
        };
        let Some(Value::String(path)) = change.remove("path") else {
            return None;
        };
        let data = change.remove("data").unwrap_or(Value::Null);
        let below = match &data {
            Value::Object(changes) if merge => changes.keys().map(|key| steps(key).count()).max(),
            _ => None,
        };
        let deep = steps(&path).count() + below.unwrap_or_default() > DEEPEST;
        (!deep).then_some(Self { path, data, merge })
    }

    fn apply(self, tree: &mut Value) {
        match self.data {
            Value::Object(changes) if self.merge => {
                for (key, data) in changes {
                    let path: Vec<_> = steps(&self.path).chain(steps(&key)).collect();
                    put_at(tree, &path, data);
                }
            }
            data => put_at(tree, &steps(&self.path).collect::<Vec<_>>(), data),
        }
    }
}

/// Which stream, and which run of it: a late message of an old one is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Jam(u64),
    Beacon(u64),
    Listeners(u64),
}

enum Flow {
    Open,
    /// The connection is gone and one attempt to get it back failed.
    Lost,
    Change(Change),
    /// The rules don't let us read this; for a jam, why.
    Refused(Trouble),
    /// More than anything of ours takes.
    TooMuch,
}

/// How a stream ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Broken,
    Refused,
    TooMuch,
}

/// Streams `path` until it is aborted, reconnecting as often as needed.
async fn watch(api: Arc<Api>, path: String, source: Source, tx: UnboundedSender<Msg>) {
    let mut tries = Backoff::default();
    loop {
        let began = Instant::now();
        let mut opened = false;
        // Whoever is here is told by the clock, so it has to be known.
        if api.sync_clock(ClockWanted::Any).await.is_ok() {
            let end = listen(&api, &path, |flow| {
                opened |= matches!(flow, Flow::Open);
                let _ = tx.send(Msg::Stream(source, flow));
            })
            .await;
            let last = match end {
                End::Broken => None,
                End::TooMuch => Some(Flow::TooMuch),
                End::Refused => match (source, path.strip_prefix("jams/")) {
                    (Source::Jam(_), Some(code)) => {
                        why_barred(&api, code).await.ok().map(Flow::Refused)
                    }
                    _ => Some(Flow::Refused(Trouble::Refused)),
                },
            };
            if let Some(last) = last {
                let _ = tx.send(Msg::Stream(source, last));
                return;
            }
        }
        if !opened {
            let _ = tx.send(Msg::Stream(source, Flow::Lost));
        } else if began.elapsed() > Duration::from_secs(10) {
            tries = Backoff::default();
        }
        tokio::time::sleep(tries.next()).await;
    }
}

/// Reads one stream to its end.
async fn listen(api: &Api, path: &str, mut flow: impl FnMut(Flow)) -> End {
    let Ok(session) = api.session().await else {
        return End::Broken;
    };
    let request = api
        .address(Method::GET, path, &session)
        .header(reqwest::header::ACCEPT, "text/event-stream")
        // A compressed stream could hold a change back.
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(STREAM_TIME)
        .send();
    // The client follows the database's 307 to another server by itself.
    let mut response = match tokio::time::timeout(REQUEST_TIME, request).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            offline(error);
            return End::Broken;
        }
        Err(_) => return End::Broken,
    };
    let status = response.status();
    if !status.is_success() {
        log::debug!("jam: stream answered {status}");
        let reason = tokio::time::timeout(REQUEST_TIME, response.text()).await;
        let denied = matches!(reason, Ok(Ok(reason)) if reason.contains("Permission denied"));
        if status == reqwest::StatusCode::UNAUTHORIZED && !denied {
            api.forget(&session.token).await;
        }
        return if denied { End::Refused } else { End::Broken };
    }
    let mut events = Sse::default();
    let mut open = false;
    loop {
        let bytes = match tokio::time::timeout(SILENCE, response.chunk()).await {
            Ok(Ok(Some(bytes))) => bytes,
            Ok(Ok(None)) => return End::Broken,
            Ok(Err(error)) => {
                offline(error);
                return End::Broken;
            }
            Err(_) => {
                log::debug!("jam: stream fell silent");
                return End::Broken;
            }
        };
        for (name, data) in events.feed(&bytes) {
            match name.as_str() {
                "put" | "patch" => {
                    let Some(change) = Change::read(&data, name == "patch") else {
                        log::warn!("jam: stream sent something unreadable");
                        return End::Broken;
                    };
                    if !open {
                        open = true;
                        flow(Flow::Open);
                    }
                    flow(Flow::Change(change));
                }
                "auth_revoked" => {
                    api.forget(&session.token).await;
                    return End::Broken;
                }
                // Asking again tells whether we may still read.
                "cancel" => return End::Broken,
                _ => {}
            }
        }
        if events.held() > LARGEST {
            log::warn!("jam: stream sent too much at once");
            return End::TooMuch;
        }
    }
}

// Reading what others wrote.

pub(super) fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

pub(super) fn whole(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number as i64))
}

fn count(value: &Value) -> u32 {
    whole(value)
        .and_then(|number| u32::try_from(number).ok())
        .unwrap_or_default()
        .min(LONGEST_SONG_MS)
}

/// Whether a text can be one step of a path: a uid or a key made here.
pub(super) fn is_segment(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Drops what could break or reorder a line: control characters, line
/// separators and direction marks. Emoji joiners stay.
fn clean(text: &str) -> impl Iterator<Item = char> {
    text.trim().chars().filter(|letter| {
        !letter.is_control()
            && !matches!(letter,
                '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}' | '\u{feff}')
    })
}

pub(super) fn clean_name(name: &str) -> String {
    let name: String = clean(name).take(NAME_CHARS).collect();
    match name.trim() {
        "" => "?".into(),
        name => name.into(),
    }
}

fn clean_text(text: &str) -> String {
    clean_to(text, TEXT_UNITS)
}

fn clean_to(text: &str, most: usize) -> String {
    let mut units = 0;
    clean(text)
        .take_while(|letter| {
            units += letter.len_utf16();
            units <= most
        })
        .collect()
}

fn is_playable(uri: &str) -> bool {
    ["spotify:track:", "spotify:episode:"]
        .iter()
        .find_map(|kind| uri.strip_prefix(kind))
        .is_some_and(|id| id.len() == 22 && id.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}

fn is_cover(art: &str) -> bool {
    art.len() <= TEXT_UNITS
        && art.strip_prefix("https://i.scdn.co/").is_some_and(|rest| {
            !rest.is_empty()
                && rest.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-')
                })
        })
}

/// The song as it may be shown and played, or `None`. Used both ways, so
/// nothing is sent that others would drop.
fn clean_song(song: &Song) -> Option<Song> {
    is_playable(&song.uri).then(|| Song {
        uri: song.uri.clone(),
        title: clean_text(&song.title),
        artists: clean_text(&song.artists),
        art: song.art.clone().filter(|art| is_cover(art)),
        ms: song.ms.min(LONGEST_SONG_MS),
    })
}

fn read_song(value: &Value) -> Option<Song> {
    clean_song(&Song {
        uri: text(&value["uri"])?,
        title: text(&value["title"]).unwrap_or_default(),
        artists: text(&value["artists"]).unwrap_or_default(),
        art: text(&value["art"]),
        ms: count(&value["ms"]),
    })
}

/// A uid that only informs: empty when it can't be one.
fn clean_uid(uid: &str) -> Uid {
    if is_segment(uid) {
        uid.into()
    } else {
        Uid::new()
    }
}

/// The play as it is written: by `me`, and within what the rules allow.
fn clean_play(play: &Play, me: &str) -> Option<Play> {
    let next = play.next.as_ref().and_then(clean_song);
    Some(Play {
        song: clean_song(&play.song)?,
        position_ms: play.position_ms.min(LONGEST_SONG_MS),
        by: me.into(),
        added_by: clean_uid(&play.added_by),
        serial: play.serial.min(LARGEST_SERIAL),
        next_key: play
            .next_key
            .clone()
            .filter(|key| next.is_some() && slot_owner(key).is_some()),
        next,
        ..play.clone()
    })
}

fn read_play(value: &Value) -> Option<Play> {
    let next = read_song(&value["next"]);
    Some(Play {
        song: read_song(&value["song"])?,
        position_ms: count(&value["position_ms"]),
        at: whole(&value["at"])?,
        playing: value["playing"].as_bool()?,
        by: text(&value["by"]).filter(|uid| is_segment(uid))?,
        added_by: clean_uid(value["added_by"].as_str().unwrap_or_default()),
        serial: whole(&value["serial"]).and_then(|serial| u64::try_from(serial).ok())?,
        next_key: text(&value["next_key"])
            .filter(|key| next.is_some() && slot_owner(key).is_some()),
        next,
    })
}

fn read_member(value: &Value) -> Option<Member> {
    Some(Member {
        name: clean_name(value["name"].as_str()?),
        joined: whole(&value["joined"])?,
        seen: whole(&value["seen"])?,
    })
}

/// The children of `value` whose key can be one and that `read` accepts.
pub(super) fn children<'a, T>(
    value: &'a Value,
    read: impl Fn(&Value) -> Option<T> + 'a,
) -> impl Iterator<Item = (String, T)> + 'a {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| is_segment(key))
        .filter_map(move |(key, child)| Some((key.clone(), read(child)?)))
}

/// Who said yes, for votes, skips and bans.
fn yes(value: &Value) -> Option<bool> {
    (value.as_bool() == Some(true)).then_some(true)
}

/// The most recently seen members, and `kept` in any case.
fn read_members(value: &Value, kept: [&str; 2]) -> Vec<(Uid, Member)> {
    let mut members: Vec<_> = children(value, read_member).collect();
    members.sort_by_key(|(uid, member)| (!kept.contains(&uid.as_str()), Reverse(member.seen)));
    members.truncate(MOST_MEMBERS);
    members
}

/// The first `most` of `items` by `rank`, by their keys.
fn capped<T, R: Ord>(
    items: impl Iterator<Item = (String, T)>,
    most: usize,
    rank: impl Fn(&str, &T) -> R,
) -> BTreeMap<String, T> {
    let mut items: Vec<_> = items.collect();
    if items.len() > most {
        items.sort_by_cached_key(|(key, item)| rank(key, item));
        items.truncate(most);
    }
    items.into_iter().collect()
}

/// The jam in `tree`, without whatever in it is malformed. Everything in it
/// has a limit, and what counts stays when there is more.
fn read_room(tree: &Value, me: &str) -> Room {
    let meta = &tree["meta"];
    let or = |value: &Value, usual: bool| value.as_bool().unwrap_or(usual);
    let usual = Rules::default();
    let rules = &meta["rules"];
    let host = text(&meta["host"]).unwrap_or_default();
    let members: BTreeMap<_, _> = read_members(&tree["members"], [me, &host])
        .into_iter()
        .collect();
    let play = read_play(&tree["play"]);
    let marks = |value: &Value| {
        let absent = |uid: &str, _: &bool| !members.contains_key(uid);
        let marks = capped(children(value, yes), MOST_MEMBERS, absent);
        (!marks.is_empty()).then_some(marks)
    };
    let queue = children(&tree["queue"], |entry| {
        Some(Queued {
            song: read_song(&entry["song"])?,
            by: text(&entry["by"]).filter(|uid| is_segment(uid))?,
            at: whole(&entry["at"])?,
        })
    })
    .filter(|(key, entry)| slot_owner(key) == Some(&entry.by));
    // Whoever is here comes first, then whoever came first: what is added
    // later never pushes out what waits.
    let queue = capped(queue, MOST_QUEUED, |_, entry| {
        (!members.contains_key(&entry.by), entry.at)
    });
    let now_playing = play.as_ref().map(|play| format!("s{}", play.serial));
    Room {
        votes: capped(children(&tree["votes"], marks), MOST_QUEUED, |key, _| {
            !queue.contains_key(key)
        }),
        skips: capped(children(&tree["skips"], marks), MOST_SKIPS, |key, _| {
            now_playing.as_deref() != Some(key)
        }),
        reactions: capped(
            children(&tree["reactions"], |reaction| {
                Some(Reaction {
                    emoji: text(&reaction["emoji"])
                        .filter(|emoji| REACTIONS.contains(&emoji.as_str()))?,
                    by: text(&reaction["by"]).filter(|uid| is_segment(uid))?,
                    at: whole(&reaction["at"])?,
                })
            })
            .filter(|(uid, reaction)| *uid == reaction.by),
            MOST_MEMBERS,
            |uid, reaction| (!members.contains_key(uid), Reverse(reaction.at)),
        ),
        chat: capped(
            children(&tree["chat"], |said| {
                let song = read_song(&said["song"]);
                let text = clean_to(said["text"].as_str()?, MESSAGE_UNITS);
                (song.is_some() || !text.is_empty()).then_some(Said {
                    text,
                    name: clean_name(said["name"].as_str()?),
                    by: said["by"].as_str()?.to_owned(),
                    at: whole(&said["at"])?,
                    song,
                })
            })
            .filter(|(key, said)| said_by(key).is_some_and(|(owner, _)| owner == said.by)),
            MOST_SAID,
            |_, said| Reverse(said.at),
        ),
        banned: capped(children(&tree["banned"], yes), MOST_BANNED, |uid, _| {
            uid != me
        }),
        play,
        members,
        queue,
        meta: Meta {
            host,
            created: whole(&meta["created"]).unwrap_or_default(),
            rules: Rules {
                guests_add: or(&rules["guests_add"], usual.guests_add),
                guests_control: or(&rules["guests_control"], usual.guests_control),
                vote_skip: or(&rules["vote_skip"], usual.vote_skip),
                locked: or(&rules["locked"], usual.locked),
            },
        },
    }
}

/// The beacon in `tree`. Who listens is only for its owner to know, and kept
/// elsewhere.
fn read_beacon(tree: &Value) -> Option<Beacon> {
    Some(Beacon {
        owner: text(&tree["owner"]).filter(|uid| is_segment(uid))?,
        play: read_play(&tree["play"]),
        seen: whole(&tree["seen"])?,
        listeners: BTreeMap::new(),
    })
}

fn is_here(member: &Member, now: ServerMs) -> bool {
    member.seen > now - GONE_MS
}

// Codes and keys.

/// The code as the database knows it, from however it was typed; `None` when
/// it can't be one.
pub(crate) fn normal_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|letter| {
            !letter.is_whitespace() && !matches!(letter, '-' | '\u{2010}'..='\u{2015}')
        })
        .map(|letter| letter.to_ascii_uppercase())
        .collect();
    let right = code.len() == CODE_LENGTH && code.bytes().all(|byte| CODE_LETTERS.contains(&byte));
    right.then_some(code)
}

pub(super) fn new_code() -> String {
    (0..CODE_LENGTH)
        .map(|_| char::from(CODE_LETTERS[rand::random_range(0..CODE_LETTERS.len())]))
        .collect()
}

/// The key of one of the places `uid` has in the queue. Two digits, so songs
/// added together sort as they were added.
fn slot_key(uid: &str, slot: usize) -> String {
    format!("{uid}_{slot:02}")
}

/// Whose message the place `key` in the chat holds, and which of theirs.
fn said_by(key: &str) -> Option<(&str, usize)> {
    let owner = slot_owner(key)?;
    let slot = key[owner.len() + 1..].parse().ok()?;
    (slot < SAID).then_some((owner, slot))
}

/// The place for my next message: after my newest, where my oldest is.
fn next_said(chat: &BTreeMap<String, Said>, me: &str) -> usize {
    chat.iter()
        .filter_map(|(key, said)| {
            let (owner, slot) = said_by(key)?;
            (owner == me).then_some((said.at, slot))
        })
        .max()
        .map_or(0, |(_, slot)| (slot + 1) % SAID)
}

/// Who the place `key` in the queue belongs to; `None` when it is none.
fn slot_owner(key: &str) -> Option<&str> {
    let (uid, slot) = key.rsplit_once('_')?;
    let right = slot.len() == 2
        && slot.bytes().all(|byte| byte.is_ascii_digit())
        && slot.parse::<usize>().is_ok_and(|slot| slot < SLOTS);
    (right && is_segment(uid)).then_some(uid)
}

/// Our own places in the queue. They go round, so a place isn't used again
/// while a computer that lags behind still holds its last song for new.
#[derive(Default)]
struct Slots {
    next: usize,
    given: [Option<Instant>; SLOTS],
}

impl Slots {
    /// Up to `most` places that are free, in the order they sort.
    fn take(&mut self, most: usize, queue: &Value, me: &str) -> Vec<usize> {
        let mut free: Vec<_> = (0..SLOTS)
            .map(|step| (self.next + step) % SLOTS)
            .filter(|slot| {
                queue[slot_key(me, *slot)].is_null()
                    && self.given[*slot].is_none_or(|at| at.elapsed() > SLOT_WAIT)
            })
            .take(most)
            .collect();
        if let Some(last) = free.last() {
            self.next = (last + 1) % SLOTS;
        }
        for slot in &free {
            self.given[*slot] = Some(Instant::now());
        }
        free.sort_unstable();
        free
    }

    /// The places that show in the queue are taken there from now on.
    fn shown(&mut self, queue: &Value, me: &str) {
        for (slot, given) in self.given.iter_mut().enumerate() {
            if given.is_some() && !queue[slot_key(me, slot)].is_null() {
                *given = None;
            }
        }
    }
}

/// The paths a host may clear away, each once and none inside another: the
/// database refuses a write to a path and to one below it together.
fn tidy_paths(paths: &[String]) -> BTreeSet<&str> {
    let paths: BTreeSet<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|path| {
            let mut parts = path.split('/');
            let kind = parts.next().unwrap_or_default();
            let depth = path.split('/').count();
            let deepest = match kind {
                "votes" | "skips" => 3,
                "reactions" | "members" => 2,
                _ => 0,
            };
            (2..=deepest).contains(&depth) && parts.all(is_segment)
        })
        .collect();
    paths
        .iter()
        .copied()
        .filter(|path| {
            path.rsplit_once('/')
                .is_none_or(|(above, _)| !paths.contains(above))
        })
        .collect()
}

// Entering and leaving.

fn person(name: &str) -> Value {
    json!({ "name": clean_name(name), "joined": stamp(), "seen": stamp() })
}

enum Way {
    Create(Rules),
    Join(String),
}

async fn enter(api: &Api, name: &str, way: Way) -> Result<(String, Uid), Trouble> {
    api.sync_clock(ClockWanted::Any).await?;
    match way {
        Way::Create(rules) => create(api, name, rules).await,
        Way::Join(code) => join(api, name, &code).await,
    }
}

async fn create(api: &Api, name: &str, rules: Rules) -> Result<(String, Uid), Trouble> {
    let me = api.session().await?.uid;
    // One jam at a time: a crash may have left us the host of another.
    let hosted = api.get(&format!("hosts/{me}")).await?;
    if let Some(old) = hosted.as_str().and_then(normal_code)
        && leave(api, &old).await == Err(Fail::Offline)
    {
        return Err(Trouble::Offline);
    }
    let jam = json!({
        "meta": { "host": me, "created": stamp(), "rules": rules },
        "members": { me.as_str(): person(name) },
    });
    for _ in 0..5 {
        let code = new_code();
        let mut changes = Map::new();
        changes.insert(format!("jams/{code}"), jam.clone());
        changes.insert(format!("hosts/{me}"), code.as_str().into());
        match api.patch("", &changes.into()).await {
            Ok(()) => return Ok((code, me)),
            // The rules refuse a code in use.
            Err(Fail::Refused) => {}
            Err(fail) => return Err(fail.into()),
        }
    }
    Err(Trouble::Refused)
}

/// Why someone who isn't in the jam `code` can't read or enter it.
async fn why_barred(api: &Api, code: &str) -> Result<Trouble, Fail> {
    let me = api.session().await?.uid;
    if !api
        .get(&format!("jams/{code}/banned/{me}"))
        .await?
        .is_null()
    {
        return Ok(Trouble::Removed);
    }
    let rules = api.get(&format!("jams/{code}/meta/rules")).await?;
    Ok(if rules.is_null() {
        Trouble::NoSuchJam
    } else if rules["locked"] == true {
        Trouble::Locked
    } else {
        Trouble::Refused
    })
}

/// Only members can read a jam, so we enter first and look around then.
async fn join(api: &Api, name: &str, typed: &str) -> Result<(String, Uid), Trouble> {
    let code = normal_code(typed).ok_or(Trouble::NoSuchJam)?;
    let me = api.session().await?.uid;
    let path = format!("jams/{code}");
    let own = format!("{path}/members/{me}");
    match api.put(&own, &person(name)).await {
        Ok(()) => {}
        Err(Fail::Refused) => return Err(why_barred(api, &code).await?),
        Err(fail) => return Err(fail.into()),
    }
    let trouble = match api.get(&path).await {
        Ok(jam) => match api.shared.now() {
            Some(now) if !is_crowded(&jam, &me, now) => return Ok((code, me)),
            Some(_) => Trouble::Full,
            None => Trouble::Offline,
        },
        // It ended, or the host was quick.
        Err(Fail::Refused) => return Err(why_barred(api, &code).await?),
        Err(fail) => fail.into(),
    };
    let _ = api.delete(&own).await;
    Err(trouble)
}

/// Whether the jam was full before we entered it. Of two who enter at once,
/// only those who came earlier count, so not both turn back.
fn is_crowded(jam: &Value, me: &str, now: ServerMs) -> bool {
    let joined = whole(&jam["members"][me]["joined"]).unwrap_or(ServerMs::MAX);
    children(&jam["members"], read_member)
        .filter(|(uid, member)| {
            is_here(member, now) && (member.joined, uid.as_str()) < (joined, me)
        })
        .count()
        >= MOST_MEMBERS
}

/// Leaves the jam: the last one out removes it, and a host with others
/// present passes the role to whoever has been here longest.
async fn leave(api: &Api, code: &str) -> Result<(), Fail> {
    let me = api.session().await?.uid;
    let path = format!("jams/{code}");
    let own = format!("{path}/members/{me}");
    for _ in 0..4 {
        let found = match api.request(Method::GET, &path, None, None).await {
            Ok(found) => found,
            // Out already, or the jam is gone.
            Err(Fail::Refused) => return Ok(()),
            // Its host ends a jam that was stuffed; others only get out.
            Err(Fail::TooMuch) => {
                return match api.delete(&path).await {
                    Err(Fail::Refused) => api.delete(&own).await,
                    done => done,
                };
            }
            Err(fail) => return Err(fail),
        };
        let room = read_room(&found.body, &me);
        let now = api.shared.now().ok_or(Fail::Offline)?;
        let next = room
            .members
            .iter()
            .filter(|(uid, member)| **uid != me && is_here(member, now))
            .min_by_key(|(uid, member)| (member.joined, *uid));
        let left = match next {
            // Only as read: someone may be joining right now.
            None => api
                .request(Method::DELETE, &path, None, found.etag.as_deref())
                .await
                .map(drop),
            Some((next, _)) if room.meta.host == me => {
                let mut changes = Map::new();
                changes.insert("meta/host".into(), next.as_str().into());
                changes.insert(format!("members/{me}"), Value::Null);
                api.patch(&path, &changes.into()).await
            }
            Some(_) => return api.delete(&own).await,
        };
        match left {
            Err(Fail::Changed) => {}
            // The host counts as here for a moment longer by the rules, or
            // the next one just left.
            Err(Fail::Refused) if room.meta.host != me => return api.delete(&own).await,
            Err(Fail::Refused) => {}
            done => return done,
        }
    }
    Err(Fail::Changed)
}

// The task that owns it all.

enum Msg {
    Command(Box<Command>),
    Quit,
    Stream(Source, Flow),
    Entered {
        id: u64,
        result: Result<(String, Uid), Trouble>,
    },
    /// A write in the jam failed.
    Failed {
        id: u64,
        fail: Fail,
    },
    /// A heartbeat went out for this user.
    Beat {
        id: u64,
        me: Uid,
        result: Result<(), Fail>,
    },
    Rejoined {
        id: u64,
        result: Result<(), Trouble>,
    },
    Ended {
        id: u64,
        result: Result<(), Fail>,
    },
    Played {
        id: u64,
        result: Result<(), Fail>,
    },
    PlayAgain(u64),
    Cast {
        id: u64,
        result: Result<(), Fail>,
    },
    CastAgain(u64),
    /// A heartbeat of this account's beacon was refused.
    CastLost(u64),
    /// Being listed as a listener failed or ended.
    Unlisted(u64),
}

/// Runs what it is given one after another.
#[derive(Default)]
struct Lane {
    last: Option<tokio::task::JoinHandle<()>>,
}

impl Lane {
    fn run(&mut self, work: impl Future<Output = ()> + Send + 'static) {
        let before = self.last.take();
        self.last = Some(tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            work.await;
        }));
    }

    async fn done(&mut self) {
        if let Some(last) = self.last.take() {
            let _ = last.await;
        }
    }
}

/// A task that ends with its owner.
struct Task(tokio::task::JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Jam {
    id: u64,
    name: String,
    /// Empty until entered, as is `me`.
    code: String,
    me: Uid,
    /// The code once the database has us in it, for leaving again even if
    /// that is asked while still entering.
    inside: Arc<Mutex<Option<String>>>,
    /// Cleared when leaving, so writes still waiting don't go out.
    alive: Arc<AtomicBool>,
    /// What was asked before the room was known.
    held: Vec<Command>,
    stream: Option<Task>,
    tree: Value,
    room: Room,
    /// The room has arrived.
    known: bool,
    slots: Slots,
    /// The place in the chat for the next message, once one was said.
    next_said: Option<usize>,
    /// The last heartbeat that arrived, by both clocks: one of them may stand
    /// still while the computer sleeps.
    beat: (Instant, SystemTime),
    ending: bool,
    rejoining: bool,
    /// The newest play not sent yet.
    play: Arc<Mutex<Option<Play>>>,
    play_queued: bool,
    play_waits: bool,
    play_tries: Backoff,
}

impl Jam {
    fn entered(&self) -> bool {
        !self.code.is_empty()
    }

    fn path(&self, below: &str) -> String {
        format!("jams/{}/{below}", self.code)
    }

    fn away(&self) -> bool {
        self.beat
            .0
            .elapsed()
            .max(self.beat.1.elapsed().unwrap_or_default())
            > AWAY
    }

    /// Whether the jam has moved on past a play that couldn't be sent.
    fn overtaken(&self, play: &Play) -> bool {
        self.room.play.as_ref().is_some_and(|now| {
            now.serial > play.serial
                || (now.serial == play.serial && now.at > play.at && now.by != self.me)
        })
    }
}

/// This account's own beacon.
struct Cast {
    id: u64,
    key: String,
    play: Option<Play>,
    /// `play` is newer than what was sent.
    dirty: bool,
    flying: bool,
    waits: bool,
    /// The beacon is up.
    up: bool,
    tries: Backoff,
    stream: Option<Task>,
    tree: Value,
    /// Who listens was too much to read.
    blind: bool,
}

/// The beacon followed.
struct Follow {
    id: u64,
    key: String,
    name: String,
    /// The database has answered, so an empty `tree` means there is none.
    arrived: bool,
    tree: Value,
    /// What was last told, once something was.
    told: Option<Option<Box<Beacon>>>,
    listed: bool,
    /// Ends the stream when following stops.
    _stream: Task,
}

struct Net {
    api: Arc<Api>,
    tx: UnboundedSender<Msg>,
    last_id: u64,
    ticks: u32,
    jam: Option<Jam>,
    cast: Option<Cast>,
    follow: Option<Follow>,
    jam_lane: Lane,
    cast_lane: Lane,
    follow_lane: Lane,
    /// The streams being reconnected.
    down: BTreeSet<Source>,
    listeners: Vec<String>,
    /// The streams whose tree changed since it was last read.
    changed: BTreeSet<Source>,
    /// Looks after friends.
    social: Option<(UnboundedSender<friends::Do>, Task)>,
    /// Runs while there is something to keep time for.
    clock: Option<Task>,
}

impl Net {
    fn new(api: Arc<Api>, tx: UnboundedSender<Msg>) -> Self {
        Self {
            api,
            tx,
            last_id: 0,
            ticks: 0,
            jam: None,
            cast: None,
            follow: None,
            jam_lane: Lane::default(),
            cast_lane: Lane::default(),
            follow_lane: Lane::default(),
            down: BTreeSet::new(),
            listeners: Vec::new(),
            changed: BTreeSet::new(),
            social: None,
            clock: None,
        }
    }

    async fn run(mut self, mut rx: UnboundedReceiver<Msg>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        'run: loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    None | Some(Msg::Quit) => break,
                    Some(msg) => self.msg(msg),
                },
                _ = tick.tick() => self.tick(),
            }
            // Many changes at once are read once.
            for _ in 0..100 {
                match rx.try_recv() {
                    Ok(Msg::Quit) => break 'run,
                    Ok(msg) => self.msg(msg),
                    Err(_) => break,
                }
            }
            for source in std::mem::take(&mut self.changed) {
                if self.is_current(source) {
                    self.read(source);
                }
            }
            self.wind_clock();
        }
        self.leave_jam();
        self.stop_cast();
        self.stop_follow();
        let _ = tokio::time::timeout(QUIT_TIME, async {
            self.jam_lane.done().await;
            self.cast_lane.done().await;
            self.follow_lane.done().await;
        })
        .await;
    }

    /// Keeps the clock going while it is needed; idle, nothing is written.
    fn wind_clock(&mut self) {
        let needed = self.jam.is_some() || self.cast.is_some() || self.follow.is_some();
        if !needed {
            self.clock = None;
        } else if self.clock.is_none() {
            let mut known = lock(&self.api.shared.clock);
            if known.is_some_and(|clock| clock.at.elapsed() > CLOCK_EVERY) {
                *known = None;
            }
            drop(known);
            self.clock = Some(Task(tokio::spawn(keep_clock(self.api.clone()))));
        }
    }

    fn event(&self, event: Event) {
        self.api.shared.event(event);
    }

    fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn watch(&self, path: String, source: Source) -> Task {
        Task(tokio::spawn(watch(
            self.api.clone(),
            path,
            source,
            self.tx.clone(),
        )))
    }

    /// Sends `msg` after a while.
    fn later(&self, wait: Duration, msg: Msg) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let _ = tx.send(msg);
        });
    }

    fn jam_id(&self) -> Option<u64> {
        self.jam.as_ref().map(|jam| jam.id)
    }

    fn cast_id(&self) -> Option<u64> {
        self.cast.as_ref().map(|cast| cast.id)
    }

    fn msg(&mut self, msg: Msg) {
        match msg {
            Msg::Quit => {}
            Msg::Command(command) => self.command(*command),
            Msg::Stream(source, flow) => self.flow(source, flow),
            Msg::Entered { id, result } if self.jam_id() == Some(id) => self.entered(id, result),
            Msg::Failed { id, fail } if self.jam_id() == Some(id) => {
                self.event(Event::Failed(fail.into()));
            }
            Msg::Beat { id, me, result } if self.jam_id() == Some(id) => {
                let other = self.jam.as_mut().is_some_and(|jam| {
                    if result.is_ok() {
                        jam.beat = (Instant::now(), SystemTime::now());
                    }
                    jam.me != me
                });
                if other {
                    // The database forgot the user this jam was entered as.
                    self.out(Some(Trouble::Refused));
                }
            }
            Msg::Rejoined { id, result } if self.jam_id() == Some(id) => match result {
                Ok(()) => {
                    let Some(jam) = &mut self.jam else { return };
                    jam.beat = (Instant::now(), SystemTime::now());
                    jam.rejoining = false;
                    let path = format!("jams/{}", jam.code);
                    let stream = self.watch(path, Source::Jam(id));
                    if let Some(jam) = &mut self.jam {
                        jam.stream = Some(stream);
                    }
                }
                Err(Trouble::NoSuchJam) => self.out(Some(Trouble::Ended)),
                Err(Trouble::Refused) => self.out(Some(Trouble::Removed)),
                Err(trouble) => self.out(Some(trouble)),
            },
            Msg::Ended { id, result } if self.jam_id() == Some(id) => match result {
                Ok(()) => self.out(None),
                Err(fail) => {
                    if let Some(jam) = &mut self.jam {
                        jam.ending = false;
                    }
                    self.event(Event::Failed(fail.into()));
                }
            },
            Msg::Played { id, result } if self.jam_id() == Some(id) => self.played(id, result),
            Msg::PlayAgain(id) if self.jam_id() == Some(id) => {
                if let Some(jam) = &mut self.jam {
                    jam.play_waits = false;
                }
                self.resend_play();
            }
            Msg::Cast { id, result } if self.cast_id() == Some(id) => self.cast_sent(id, result),
            Msg::CastAgain(id) if self.cast_id() == Some(id) => {
                if let Some(cast) = &mut self.cast {
                    cast.waits = false;
                }
                self.send_cast();
            }
            Msg::CastLost(id) if self.cast_id() == Some(id) => {
                if let Some(cast) = &mut self.cast {
                    cast.dirty = true;
                }
                self.send_cast();
            }
            Msg::Unlisted(id) => {
                if let Some(follow) = &mut self.follow
                    && follow.id == id
                {
                    follow.listed = false;
                }
            }
            // From a jam or a beacon that is over.
            _ => {}
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Create { name, rules } => self.enter(name, Way::Create(rules)),
            Command::Join { code, name } => self.enter(name, Way::Join(code)),
            Command::Leave => {
                if self.jam.is_some() {
                    self.leave_jam();
                    self.event(Event::Left(None));
                }
            }
            Command::Broadcast(cast) => self.broadcast(cast),
            Command::Follow(follow) => self.start_follow(follow),
            Command::Social(true) if self.social.is_none() => {
                let (tx, rx) = unbounded_channel();
                let task = tokio::spawn(friends::run(self.api.clone(), rx));
                self.social = Some((tx, Task(task)));
            }
            Command::Social(true) => {}
            Command::Social(false) => self.social = None,
            Command::Friend(wish) => {
                if let Some((social, _)) = &self.social {
                    let _ = social.send(wish);
                }
            }
            command => match &mut self.jam {
                Some(jam) if jam.known => self.jam_command(command),
                Some(jam) => jam.held.push(command),
                None => log::debug!("jam: a command outside a jam"),
            },
        }
    }

    /// The commands that change the jam we are in.
    fn jam_command(&mut self, command: Command) {
        let Some(jam) = &mut self.jam else { return };
        if let Command::SetPlay(play) = command {
            match clean_play(&play, &jam.me) {
                Some(play) => {
                    *lock(&jam.play) = Some(play);
                    self.send_play();
                }
                None => self.event(Event::Failed(Trouble::Refused)),
            }
            return;
        }
        let tidying = matches!(command, Command::Tidy(_));
        if self.down.contains(&Source::Jam(jam.id)) {
            if !tidying {
                self.event(Event::Failed(Trouble::Offline));
            }
            return;
        }
        let now = self.api.shared.now().unwrap_or_default();
        let me = jam.me.clone();
        let is_host = jam.room.meta.host == me;
        // Only a uid or a key may become part of a path.
        let key = |key: String| is_segment(&key).then_some(key);
        let changes: Option<Vec<(String, Value)>> = match command {
            Command::AddSongs(songs) => {
                let songs: Vec<_> = songs.iter().filter_map(clean_song).collect();
                let queue = &jam.tree["queue"];
                let waiting = queue.as_object().map_or(0, Map::len);
                let room = MOST_QUEUED.saturating_sub(waiting).min(songs.len());
                let slots = jam.slots.take(room, queue, &me);
                if songs.len() > slots.len() {
                    self.api.shared.event(Event::Failed(Trouble::Full));
                    if slots.is_empty() {
                        return;
                    }
                }
                let changes: Vec<_> = songs
                    .iter()
                    .zip(slots)
                    .map(|(song, slot)| {
                        (
                            format!("queue/{}", slot_key(&me, slot)),
                            json!({ "song": song, "by": me, "at": stamp() }),
                        )
                    })
                    .collect();
                (!changes.is_empty()).then_some(changes)
            }
            Command::RemoveSong(entry) => key(entry).map(|entry| {
                vec![
                    (format!("queue/{entry}"), Value::Null),
                    (format!("votes/{entry}"), Value::Null),
                ]
            }),
            Command::Vote { key: entry, on } => key(entry).map(|entry| {
                let vote = if on { true.into() } else { Value::Null };
                vec![(format!("votes/{entry}/{me}"), vote)]
            }),
            Command::VoteSkip { serial, on } => {
                let vote = if on { true.into() } else { Value::Null };
                Some(vec![(format!("skips/s{serial}/{me}"), vote)])
            }
            // One each: the next takes the place of the last.
            Command::React(emoji) => REACTIONS.contains(&emoji.as_str()).then(|| {
                vec![(
                    format!("reactions/{me}"),
                    json!({ "emoji": emoji, "by": me, "at": stamp() }),
                )]
            }),
            Command::Say { text, song } => {
                let text = clean_to(&text, MESSAGE_UNITS);
                let song = song.as_ref().and_then(clean_song);
                if text.is_empty() && song.is_none() {
                    return;
                }
                let slot = jam
                    .next_said
                    .unwrap_or_else(|| next_said(&jam.room.chat, &me));
                jam.next_said = Some((slot + 1) % SAID);
                let mut said = json!({
                    "text": text, "name": jam.name, "by": me, "at": stamp(),
                });
                if let Some(song) = song {
                    said["song"] = json!(song);
                }
                Some(vec![(format!("chat/{}", slot_key(&me, slot)), said)])
            }
            Command::Unsay(place) => {
                key(place).map(|place| vec![(format!("chat/{place}"), Value::Null)])
            }
            // What they said goes with them.
            Command::Kick(uid) => key(uid).filter(|uid| *uid != me).map(|uid| {
                let said = jam.room.chat.iter().filter(|(_, said)| said.by == uid);
                said.map(|(place, _)| (format!("chat/{place}"), Value::Null))
                    .chain([
                        (format!("members/{uid}"), Value::Null),
                        (format!("banned/{uid}"), true.into()),
                    ])
                    .collect()
            }),
            Command::SetRules(rules) => Some(vec![("meta/rules".into(), json!(rules))]),
            Command::MakeHost(uid) => key(uid).map(|uid| vec![("meta/host".into(), uid.into())]),
            Command::Rename(name) => {
                jam.name = clean_name(&name);
                Some(vec![(
                    format!("members/{me}/name"),
                    jam.name.as_str().into(),
                )])
            }
            Command::TakeHost => {
                if is_host {
                    return;
                }
                let host = jam.room.members.get(&jam.room.meta.host);
                (!host.is_some_and(|host| is_here(host, now)))
                    .then(|| vec![("meta/host".into(), me.into())])
            }
            Command::Tidy(paths) => {
                let own = format!("members/{me}");
                let changes: Vec<_> = tidy_paths(&paths)
                    .into_iter()
                    .filter(|path| *path != own)
                    .map(|path| (path.to_owned(), Value::Null))
                    .collect();
                if changes.is_empty() {
                    return;
                }
                Some(changes)
            }
            Command::End => {
                jam.ending = true;
                let (id, path, alive) = (jam.id, format!("jams/{}", jam.code), jam.alive.clone());
                let (api, tx) = (self.api.clone(), self.tx.clone());
                self.jam_lane.run(async move {
                    if alive.load(Ordering::Relaxed) {
                        let result = api.delete(&path).await;
                        let _ = tx.send(Msg::Ended { id, result });
                    }
                });
                return;
            }
            // Handled before.
            Command::Create { .. }
            | Command::Join { .. }
            | Command::Leave
            | Command::SetPlay(_)
            | Command::Broadcast(_)
            | Command::Social(_)
            | Command::Friend(_)
            | Command::Follow(_) => return,
        };
        match changes {
            Some(changes) => self.write(changes, tidying),
            None if tidying => {}
            None => self.event(Event::Failed(Trouble::Refused)),
        }
    }

    /// Writes paths below the jam, all at once. `quiet` for housekeeping,
    /// whose failure nobody needs to hear of.
    fn write(&mut self, mut changes: Vec<(String, Value)>, quiet: bool) {
        let Some(jam) = &self.jam else { return };
        let (id, code, alive) = (jam.id, jam.code.clone(), jam.alive.clone());
        let (api, tx) = (self.api.clone(), self.tx.clone());
        self.jam_lane.run(async move {
            if !alive.load(Ordering::Relaxed) {
                return;
            }
            let result = if changes.len() == 1
                && let Some((path, value)) = changes.pop()
            {
                api.put(&format!("jams/{code}/{path}"), &value).await
            } else {
                let changes: Map<_, _> = changes.into_iter().collect();
                api.patch(&format!("jams/{code}"), &changes.into()).await
            };
            if let Err(fail) = result
                && !quiet
            {
                let _ = tx.send(Msg::Failed { id, fail });
            }
        });
    }

    // Playing.

    /// Sends the newest play, unless one is on its way: its answer brings us
    /// back here, so of many changes in between only the last goes out.
    fn send_play(&mut self) {
        let Some(jam) = &mut self.jam else { return };
        if jam.play_queued
            || jam.play_waits
            || self.down.contains(&Source::Jam(jam.id))
            || lock(&jam.play).is_none()
        {
            return;
        }
        jam.play_queued = true;
        let (id, path) = (jam.id, jam.path("play"));
        let (alive, slot) = (jam.alive.clone(), jam.play.clone());
        let (api, tx) = (self.api.clone(), self.tx.clone());
        self.jam_lane.run(async move {
            if !alive.load(Ordering::Relaxed) {
                return;
            }
            let play = lock(&slot).take();
            let result = match &play {
                Some(play) => api.put(&path, &json!(play)).await,
                None => Ok(()),
            };
            if result == Err(Fail::Offline) {
                // Kept for later, unless a newer one came.
                let mut slot = lock(&slot);
                if slot.is_none() {
                    *slot = play;
                }
            }
            let _ = tx.send(Msg::Played { id, result });
        });
    }

    fn played(&mut self, id: u64, result: Result<(), Fail>) {
        let Some(jam) = &mut self.jam else { return };
        jam.play_queued = false;
        match result {
            Ok(()) => jam.play_tries = Backoff::default(),
            Err(Fail::Offline) => {
                jam.play_waits = true;
                let wait = jam.play_tries.next();
                self.later(wait, Msg::PlayAgain(id));
            }
            Err(fail) => self.event(Event::Failed(fail.into())),
        }
        self.send_play();
    }

    /// Sends a play that waited, if it still means anything.
    fn resend_play(&mut self) {
        if let Some(jam) = &self.jam {
            let mut slot = lock(&jam.play);
            if slot.as_ref().is_some_and(|play| jam.overtaken(play)) {
                *slot = None;
            }
        }
        self.send_play();
    }

    // Entering and leaving.

    fn enter(&mut self, name: String, way: Way) {
        if self.jam.is_some() {
            self.leave_jam();
            self.event(Event::Left(None));
        }
        let id = self.new_id();
        let name = clean_name(&name);
        let inside = Arc::<Mutex<Option<String>>>::default();
        self.jam = Some(Jam {
            id,
            name: name.clone(),
            code: String::new(),
            me: Uid::new(),
            inside: inside.clone(),
            alive: Arc::new(AtomicBool::new(true)),
            held: Vec::new(),
            stream: None,
            tree: Value::Null,
            room: Room::default(),
            known: false,
            slots: Slots::default(),
            next_said: None,
            beat: (Instant::now(), SystemTime::now()),
            ending: false,
            rejoining: false,
            play: Arc::default(),
            play_queued: false,
            play_waits: false,
            play_tries: Backoff::default(),
        });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        self.jam_lane.run(async move {
            let result = enter(&api, &name, way).await;
            if let Ok((code, _)) = &result {
                *lock(&inside) = Some(code.clone());
            }
            let _ = tx.send(Msg::Entered { id, result });
        });
    }

    fn entered(&mut self, id: u64, result: Result<(String, Uid), Trouble>) {
        let (code, me) = match result {
            Ok(entered) => entered,
            Err(trouble) => return self.out(Some(trouble)),
        };
        let stream = self.watch(format!("jams/{code}"), Source::Jam(id));
        let Some(jam) = &mut self.jam else { return };
        jam.beat = (Instant::now(), SystemTime::now());
        jam.stream = Some(stream);
        jam.code = code.clone();
        jam.me = me.clone();
        self.event(Event::Entered { code, me });
    }

    /// Leaves in the background; says nothing.
    fn leave_jam(&mut self) {
        let Some(jam) = self.jam.take() else { return };
        jam.alive.store(false, Ordering::Relaxed);
        self.up_again(Source::Jam(jam.id));
        let api = self.api.clone();
        let inside = jam.inside.clone();
        self.jam_lane.run(async move {
            let code = lock(&inside).take();
            if let Some(code) = code
                && let Err(fail) = leave(&api, &code).await
            {
                // The others see us gone once our heartbeats are missing.
                log::debug!("jam: leaving failed: {fail:?}");
            }
        });
    }

    /// We are out already, or never got in.
    fn out(&mut self, trouble: Option<Trouble>) {
        let Some(jam) = self.jam.take() else { return };
        jam.alive.store(false, Ordering::Relaxed);
        self.up_again(Source::Jam(jam.id));
        self.event(Event::Left(trouble));
    }

    // Streams.

    fn up_again(&mut self, source: Source) {
        if self.down.remove(&source) && self.down.is_empty() {
            self.event(Event::Reconnecting(false));
        }
    }

    fn is_current(&self, source: Source) -> bool {
        match source {
            Source::Jam(id) => self.jam_id() == Some(id),
            Source::Listeners(id) => self.cast_id() == Some(id),
            Source::Beacon(id) => self.follow.as_ref().is_some_and(|follow| follow.id == id),
        }
    }

    /// Looks at what a stream brought.
    fn read(&mut self, source: Source) {
        let tree = match source {
            Source::Jam(_) => self.jam.as_ref().map(|jam| &jam.tree),
            Source::Listeners(_) => self.cast.as_ref().map(|cast| &cast.tree),
            Source::Beacon(_) => self.follow.as_ref().map(|follow| &follow.tree),
        };
        if tree.is_some_and(|tree| is_larger(tree, LARGEST)) {
            return self.too_much(source);
        }
        match source {
            Source::Jam(_) => self.jam_changed(),
            Source::Listeners(_) => self.listeners_changed(),
            Source::Beacon(_) => self.beacon_changed(),
        }
    }

    /// Somebody stuffs it: let go of it rather than choke on it.
    fn too_much(&mut self, source: Source) {
        log::warn!("jam: more than can be right, letting go");
        self.up_again(source);
        match source {
            Source::Jam(_) => {
                self.leave_jam();
                self.event(Event::Left(Some(Trouble::Full)));
            }
            Source::Beacon(_) => {
                self.stop_follow();
                self.event(Event::Followed(None));
            }
            Source::Listeners(_) => {
                // Sharing goes on without knowing who listens.
                if let Some(cast) = &mut self.cast {
                    cast.tree = Value::Null;
                    cast.stream = None;
                    cast.blind = true;
                }
                self.tell_listeners(Vec::new());
            }
        }
    }

    fn flow(&mut self, source: Source, flow: Flow) {
        if !self.is_current(source) {
            return;
        }
        match flow {
            Flow::Lost => {
                if self.down.insert(source) && self.down.len() == 1 {
                    self.event(Event::Reconnecting(true));
                }
            }
            Flow::Open => {
                if self.down.contains(&source) {
                    self.up_again(source);
                    let api = self.api.clone();
                    tokio::spawn(async move {
                        let _ = api.sync_clock(ClockWanted::Anew).await;
                    });
                }
                if let Source::Jam(_) = source {
                    if let Some(jam) = &mut self.jam {
                        jam.play_waits = false;
                    }
                    self.beat();
                }
            }
            Flow::TooMuch => self.too_much(source),
            Flow::Refused(trouble) => match source {
                Source::Jam(_) => self.barred(trouble),
                Source::Beacon(_) => {
                    self.up_again(source);
                    self.follow = None;
                    self.event(Event::Followed(None));
                }
                Source::Listeners(_) => self.up_again(source),
            },
            Flow::Change(change) => {
                let tree = match source {
                    Source::Jam(_) => self.jam.as_mut().map(|jam| &mut jam.tree),
                    Source::Listeners(_) => self.cast.as_mut().map(|cast| &mut cast.tree),
                    Source::Beacon(_) => self.follow.as_mut().map(|follow| {
                        follow.arrived = true;
                        &mut follow.tree
                    }),
                };
                if let Some(tree) = tree {
                    change.apply(tree);
                    self.changed.insert(source);
                }
            }
        }
    }

    /// The jam can't be read any more: it ended, or we aren't in it.
    fn barred(&mut self, trouble: Trouble) {
        let Some(jam) = &mut self.jam else { return };
        match trouble {
            Trouble::NoSuchJam => {
                let trouble = (!jam.ending).then_some(Trouble::Ended);
                self.out(trouble);
            }
            Trouble::Removed => self.out(Some(Trouble::Removed)),
            _ if jam.rejoining => {}
            _ if !jam.away() => self.out(Some(Trouble::Removed)),
            // We were gone so long that the host tidied us away: come back.
            _ => {
                jam.rejoining = true;
                let (id, code) = (jam.id, jam.code.clone());
                let (own, person) = (jam.path(&format!("members/{}", jam.me)), person(&jam.name));
                let (api, tx) = (self.api.clone(), self.tx.clone());
                // In place of the stream, which starts again after it.
                jam.stream = Some(Task(tokio::spawn(async move {
                    let mut tries = Backoff::default();
                    let result = loop {
                        match api.put(&own, &person).await {
                            Ok(()) => break Ok(()),
                            Err(Fail::Offline) => {}
                            Err(_) => {
                                if let Ok(trouble) = why_barred(&api, &code).await {
                                    break Err(trouble);
                                }
                            }
                        }
                        tokio::time::sleep(tries.next()).await;
                    };
                    let _ = tx.send(Msg::Rejoined { id, result });
                })));
            }
        }
    }

    fn jam_changed(&mut self) {
        let Some(jam) = &mut self.jam else { return };
        if jam.tree.is_null() {
            let trouble = (!jam.ending).then_some(Trouble::Ended);
            return self.out(trouble);
        }
        if !jam.tree["banned"][&jam.me].is_null() {
            return self.out(Some(Trouble::Removed));
        }
        if jam.tree["members"][&jam.me].is_null() {
            return self.barred(Trouble::Refused);
        }
        jam.slots.shown(&jam.tree["queue"], &jam.me);
        let room = read_room(&jam.tree, &jam.me);
        if room != jam.room {
            jam.room = room.clone();
            self.event(Event::Room(Box::new(room)));
        }
        let held = match &mut self.jam {
            Some(jam) => {
                jam.known = true;
                std::mem::take(&mut jam.held)
            }
            None => Vec::new(),
        };
        for command in held {
            self.jam_command(command);
        }
        self.resend_play();
    }

    // Heartbeats.

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(TICKS_A_BEAT) {
            self.beat();
            self.beat_along();
        }
        // People and beacons go stale without a word from the database.
        self.listeners_changed();
        self.beacon_changed();
    }

    /// Tells the jam we are still here.
    fn beat(&self) {
        let Some(jam) = self.jam.as_ref().filter(|jam| jam.entered()) else {
            return;
        };
        if jam.rejoining {
            return;
        }
        let (id, path) = (jam.id, jam.path(&format!("members/{}/seen", jam.me)));
        let (api, tx, alive) = (self.api.clone(), self.tx.clone(), jam.alive.clone());
        tokio::spawn(async move {
            let Ok(session) = api.session().await else {
                return;
            };
            if alive.load(Ordering::Relaxed) {
                let result = api.put(&path, &stamp()).await;
                let me = session.uid;
                let _ = tx.send(Msg::Beat { id, me, result });
            }
        });
    }

    fn beat_along(&mut self) {
        if let Some(cast) = &self.cast
            && cast.up
            && !cast.flying
        {
            let (id, path) = (cast.id, format!("along/{}/seen", cast.key));
            let (api, tx) = (self.api.clone(), self.tx.clone());
            self.cast_lane.run(async move {
                if api.put(&path, &stamp()).await == Err(Fail::Refused) {
                    let _ = tx.send(Msg::CastLost(id));
                }
            });
            // Who left without a word is cleared off after a while.
            let long_ago = self.api.shared.now().unwrap_or_default() - LISTENER_KEPT_MS;
            let gone: Map<_, _> = children(&cast.tree, read_member)
                .filter(|(_, member)| member.seen < long_ago)
                .take(50)
                .map(|(uid, _)| (uid, Value::Null))
                .collect();
            if !gone.is_empty() {
                let (api, path) = (self.api.clone(), format!("listening/{}", cast.key));
                self.cast_lane.run(async move {
                    let _ = api.patch(&path, &gone.into()).await;
                });
            }
        }
        if let Some(follow) = &self.follow
            && follow.listed
        {
            let (id, key) = (follow.id, follow.key.clone());
            let (api, tx) = (self.api.clone(), self.tx.clone());
            self.follow_lane.run(async move {
                let Ok(session) = api.session().await else {
                    return;
                };
                let path = format!("listening/{key}/{}/seen", session.uid);
                if api.put(&path, &stamp()).await == Err(Fail::Refused) {
                    let _ = tx.send(Msg::Unlisted(id));
                }
            });
        }
    }

    // Letting friends listen along.

    fn broadcast(&mut self, cast: Option<(String, Option<Play>)>) {
        let Some((user_uri, play)) = cast else {
            return self.stop_cast();
        };
        let key = along_key(&user_uri);
        if self.cast.as_ref().is_none_or(|cast| cast.key != key) {
            self.stop_cast();
            self.cast = Some(Cast {
                id: self.new_id(),
                key,
                play: None,
                dirty: true,
                flying: false,
                waits: false,
                up: false,
                tries: Backoff::default(),
                stream: None,
                tree: Value::Null,
                blind: false,
            });
        }
        if let Some(cast) = &mut self.cast {
            cast.play = play;
            cast.dirty = true;
        }
        self.send_cast();
    }

    /// Sends the newest play of the beacon, one at a time.
    fn send_cast(&mut self) {
        let Some(cast) = &mut self.cast else { return };
        if !cast.dirty || cast.flying || cast.waits {
            return;
        }
        cast.dirty = false;
        cast.flying = true;
        let (id, path, play) = (cast.id, format!("along/{}", cast.key), cast.play.clone());
        let (api, tx) = (self.api.clone(), self.tx.clone());
        self.cast_lane.run(async move {
            let result = match api.session().await {
                Ok(session) => {
                    let play = play.and_then(|play| clean_play(&play, &session.uid));
                    let beacon = json!({ "owner": session.uid, "play": play, "seen": stamp() });
                    api.patch(&path, &beacon).await
                }
                Err(fail) => Err(fail),
            };
            let _ = tx.send(Msg::Cast { id, result });
        });
    }

    fn cast_sent(&mut self, id: u64, result: Result<(), Fail>) {
        let Some(cast) = &mut self.cast else { return };
        cast.flying = false;
        match result {
            Ok(()) => {
                cast.up = true;
                cast.tries = Backoff::default();
                if cast.stream.is_none() && !cast.blind {
                    let path = format!("listening/{}", cast.key);
                    let stream = self.watch(path, Source::Listeners(id));
                    if let Some(cast) = &mut self.cast {
                        cast.stream = Some(stream);
                    }
                }
                self.send_cast();
            }
            Err(Fail::Offline | Fail::TooMuch) => {
                cast.dirty = true;
                cast.waits = true;
                let wait = cast.tries.next();
                self.later(wait, Msg::CastAgain(id));
            }
            Err(_) => {
                // Another sign-in owns this account's beacon.
                self.cast = None;
                self.up_again(Source::Listeners(id));
                self.tell_listeners(Vec::new());
                self.event(Event::NotShared);
            }
        }
    }

    /// Takes the song off the beacon and lets it go stale at once. It stays
    /// ours, so nobody else can put up one in our name.
    fn stop_cast(&mut self) {
        let Some(cast) = self.cast.take() else { return };
        self.up_again(Source::Listeners(cast.id));
        self.tell_listeners(Vec::new());
        let api = self.api.clone();
        self.cast_lane.run(async move {
            let mut beacon = Map::new();
            beacon.insert("play".into(), Value::Null);
            if let Some(now) = api.shared.now() {
                beacon.insert("seen".into(), (now - GONE_MS - 10_000).into());
            }
            let _ = api
                .patch(&format!("along/{}", cast.key), &beacon.into())
                .await;
        });
    }

    fn listeners_changed(&mut self) {
        let (Some(cast), Some(now)) = (&self.cast, self.api.shared.now()) else {
            return;
        };
        let mut here: Vec<_> = read_members(&cast.tree, ["", ""])
            .into_iter()
            .filter(|(_, member)| is_here(member, now))
            .collect();
        here.sort_by(|a, b| (a.1.joined, &a.0).cmp(&(b.1.joined, &b.0)));
        self.tell_listeners(here.into_iter().map(|(_, member)| member.name).collect());
    }

    fn tell_listeners(&mut self, names: Vec<String>) {
        if names != self.listeners {
            self.listeners = names.clone();
            self.event(Event::Listeners(names));
        }
    }

    // Listening along.

    fn start_follow(&mut self, follow: Option<(String, String)>) {
        self.stop_follow();
        let Some((user_uri, name)) = follow else {
            return;
        };
        let id = self.new_id();
        let key = along_key(&user_uri);
        self.follow = Some(Follow {
            id,
            name,
            arrived: false,
            tree: Value::Null,
            told: None,
            listed: false,
            _stream: self.watch(format!("along/{key}"), Source::Beacon(id)),
            key,
        });
    }

    fn stop_follow(&mut self) {
        let Some(follow) = self.follow.take() else {
            return;
        };
        self.up_again(Source::Beacon(follow.id));
        if follow.listed {
            self.unlist(follow.key);
        }
    }

    /// Takes us off a beacon's listeners.
    fn unlist(&mut self, key: String) {
        let api = self.api.clone();
        self.follow_lane.run(async move {
            if let Ok(session) = api.session().await {
                let path = format!("listening/{key}/{}", session.uid);
                let _ = api.delete(&path).await;
            }
        });
    }

    fn beacon_changed(&mut self) {
        let (Some(follow), Some(now)) = (&mut self.follow, self.api.shared.now()) else {
            return;
        };
        if !follow.arrived {
            return;
        }
        let beacon = read_beacon(&follow.tree)
            .filter(|beacon| beacon.seen > now - GONE_MS)
            .map(Box::new);
        let live = beacon.is_some();
        let id = follow.id;
        let key = follow.key.clone();
        if live && !follow.listed {
            follow.listed = true;
            let (path, person) = (format!("listening/{key}"), person(&follow.name));
            let (api, tx) = (self.api.clone(), self.tx.clone());
            self.follow_lane.run(async move {
                let listed = match api.session().await {
                    Ok(session) => api.put(&format!("{path}/{}", session.uid), &person).await,
                    Err(fail) => Err(fail),
                };
                if listed.is_err() {
                    let _ = tx.send(Msg::Unlisted(id));
                }
            });
        } else if !live && follow.listed {
            follow.listed = false;
            self.unlist(key);
        }
        if let Some(follow) = &mut self.follow
            && follow.told.as_ref() != Some(&beacon)
        {
            follow.told = Some(beacon.clone());
            self.event(Event::Followed(beacon));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: &str = "spotify:track:4uLU6hMCjMI75M1A2tKUQC";

    fn song() -> Song {
        Song {
            uri: TRACK.into(),
            title: "One".into(),
            artists: "Two".into(),
            art: Some("https://i.scdn.co/image/ab67616d".into()),
            ms: 1000,
        }
    }

    #[test]
    fn a_stream_reads_the_same_however_it_is_cut() {
        let stream = "event: put\ndata: {\"path\":\"/\",\"data\":\"é🎉\"}\n\n\
            event: keep-alive\r\ndata: null\r\n\r\n: note\n\
            event: cancel\ndata: Permission denied\n\n\
            event: patch\ndata: a\ndata:b\n\nevent: put\ndata: unfinished";
        let expected: Vec<(String, String)> = [
            ("put", "{\"path\":\"/\",\"data\":\"é🎉\"}"),
            ("keep-alive", "null"),
            ("cancel", "Permission denied"),
            ("patch", "a\nb"),
        ]
        .map(|(name, data)| (name.into(), data.into()))
        .into();
        let bytes = stream.as_bytes();
        for first in 0..=bytes.len() {
            for second in first..=bytes.len() {
                let mut sse = Sse::default();
                let mut events = sse.feed(&bytes[..first]);
                events.extend(sse.feed(&bytes[first..second]));
                events.extend(sse.feed(&bytes[second..]));
                assert_eq!(events, expected, "cut at {first} and {second}");
            }
        }
        let mut sse = Sse::default();
        let one_by_one: Vec<_> = bytes.iter().flat_map(|byte| sse.feed(&[*byte])).collect();
        assert_eq!(one_by_one, expected);
    }

    fn changed(mut tree: Value, name: &str, change: Value) -> Value {
        Change::read(&change.to_string(), name == "patch")
            .unwrap()
            .apply(&mut tree);
        tree
    }

    #[test]
    fn changes_land_where_the_database_puts_them() {
        let tree = json!({ "a": { "b": 1, "c": { "d": 2 } }, "e": 3 });
        let put = |path: &str, data: Value| {
            changed(tree.clone(), "put", json!({ "path": path, "data": data }))
        };
        assert_eq!(put("/", json!({ "x": 1 })), json!({ "x": 1 }));
        assert_eq!(put("/", Value::Null), Value::Null);
        assert_eq!(put("/a/b", json!(9))["a"]["b"], 9);
        assert_eq!(put("/n/e/w", json!(9))["n"], json!({ "e": { "w": 9 } }));
        assert_eq!(put("/e/deeper", json!(9))["e"], json!({ "deeper": 9 }));
        // A branch goes with its last leaf.
        assert_eq!(put("/a/c/d", Value::Null)["a"], json!({ "b": 1 }));
        assert_eq!(put("/not/there", Value::Null), tree);

        let patched = changed(
            tree.clone(),
            "patch",
            json!({ "path": "/a", "data": { "b": null, "c/f": 5, "g": 6 } }),
        );
        assert_eq!(
            patched,
            json!({ "a": { "c": { "d": 2, "f": 5 }, "g": 6 }, "e": 3 })
        );
        // Everything below a path can go in one patch.
        let emptied = changed(
            tree,
            "patch",
            json!({ "path": "/", "data": { "a/b": null, "a/c/d": null, "e": null } }),
        );
        assert_eq!(emptied, Value::Null);
        // A list the database made of keys that count up.
        assert_eq!(
            changed(json!([null, 1]), "put", json!({ "path": "/2", "data": 2 })),
            json!({ "1": 1, "2": 2 })
        );
        assert!(Change::read("null", false).is_none());
        assert!(Change::read("Permission denied", false).is_none());
    }

    #[test]
    fn something_malformed_never_spoils_the_rest_of_a_jam() {
        let good = json!({ "song": song(), "by": "me", "at": 5 });
        let mut foreign = good.clone();
        foreign["song"]["uri"] = "https://example.com/a.mp3".into();
        let room = read_room(
            &json!({
                "meta": { "host": "me", "created": "soon", "rules": { "guests_add": 5, "vote_skip": false } },
                "play": { "song": { "uri": "spotify:track:short" }, "at": 1, "playing": true },
                "members": {
                    "me": { "name": " A\u{202e}\n\u{1F469}\u{200d}\u{1F4BB} ", "joined": 1, "seen": 2.0 },
                    "long": { "name": "x".repeat(500), "joined": 1, "seen": 2 },
                    "blank": { "name": "\u{202e}", "joined": 1, "seen": 2 },
                    "text": "hello",
                    "nameless": { "joined": 1, "seen": 2 },
                    "a.b": { "name": "x", "joined": 1, "seen": 2 },
                },
                "queue": { "me_01": good, "me_02": foreign, "me_03": 5, "me_04": {}, "x_05": good },
                "votes": { "me_01": { "me": true, "x": "yes" }, "none": { "x": false }, "bad": 1 },
                "skips": "all",
                "reactions": {
                    "me": { "emoji": "🔥", "by": "me", "at": 1 },
                    "b": { "emoji": "buy now", "by": "b", "at": 1 },
                    "c": { "emoji": "🔥", "by": "me", "at": 1 },
                },
                "banned": { "x": true, "y": 5 },
                "surprise": [1, 2, 3],
            }),
            "me",
        );
        assert_eq!(room.meta.host, "me");
        assert!(room.meta.rules.guests_add && !room.meta.rules.vote_skip);
        assert_eq!(room.play, None);
        assert_eq!(
            room.members.keys().collect::<Vec<_>>(),
            ["blank", "long", "me"]
        );
        assert_eq!(room.members["me"].name, "A\u{1F469}\u{200d}\u{1F4BB}");
        assert_eq!(room.members["long"].name.chars().count(), NAME_CHARS);
        assert_eq!(room.members["blank"].name, "?");
        assert_eq!(room.queue.keys().collect::<Vec<_>>(), ["me_01"]);
        assert_eq!(room.votes.len(), 1);
        assert_eq!(room.votes["me_01"].len(), 1);
        assert!(room.skips.is_empty());
        assert_eq!(room.reactions.len(), 1);
        assert_eq!(room.banned.len(), 1);
        assert_eq!(read_room(&json!("nonsense"), "me"), Room::default());
        assert_eq!(read_beacon(&json!({ "seen": 5 })), None);
    }

    #[test]
    fn a_crowd_of_strangers_pushes_out_neither_us_nor_the_host() {
        let mut members: Map<_, _> = (0..200)
            .map(|n| {
                (
                    format!("u{n}"),
                    json!({ "name": "x", "joined": 1, "seen": 1000 }),
                )
            })
            .collect();
        for uid in ["me", "host"] {
            members.insert(uid.into(), json!({ "name": "x", "joined": 1, "seen": 1 }));
        }
        let room = read_room(
            &json!({ "meta": { "host": "host" }, "members": members }),
            "me",
        );
        assert_eq!(room.members.len(), MOST_MEMBERS);
        assert!(room.members.contains_key("me") && room.members.contains_key("host"));
    }

    #[test]
    fn a_room_survives_the_way_there_and_back() {
        let play = Play {
            song: song(),
            position_ms: 5,
            at: 1_700_000_000_000,
            playing: true,
            by: "someone".into(),
            added_by: "adder".into(),
            serial: 7,
            next: Some(song()),
            next_key: Some(slot_key("adder", 3)),
        };
        let sent = clean_play(&play, "me").unwrap();
        assert_eq!(sent.by, "me");
        assert_eq!(sent.added_by, "adder");
        assert_eq!(read_play(&json!(sent)), Some(sent.clone()));
        let without = Play { next: None, ..play };
        let mut odd = json!(sent);
        for uid in [json!("x".repeat(129)), json!("a/b"), json!(5), Value::Null] {
            odd["added_by"] = uid;
            assert_eq!(read_play(&odd).unwrap().added_by, "");
        }
        // A key without its song says nothing.
        assert_eq!(clean_play(&without, "me").unwrap().next_key, None);
    }

    #[test]
    fn only_spotify_songs_and_covers_pass() {
        assert!(is_playable(TRACK));
        assert!(is_playable("spotify:episode:4uLU6hMCjMI75M1A2tKUQC"));
        for uri in [
            "",
            "spotify:track:",
            "spotify:track:4uLU6hMCjMI75M1A2tKUQ",
            "spotify:track:4uLU6hMCjMI75M1A2tKUQC1",
            "spotify:track:4uLU6hMCjMI75M1A2tKU-C",
            "spotify:album:4uLU6hMCjMI75M1A2tKUQC",
            "spotify:local:a:b:c:1",
            "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
        ] {
            assert!(!is_playable(uri), "{uri}");
        }
        assert!(is_cover("https://i.scdn.co/image/ab67616d00001e02"));
        for art in [
            "https://i.scdn.co/",
            "http://i.scdn.co/image/a",
            "https://i.scdn.co.example.com/a",
            "https://i.scdn.co/image/a?x=1",
            "file:///C:/a.png",
        ] {
            assert!(!is_cover(art), "{art}");
        }
        assert_eq!(clean_text(&"🎉".repeat(400)).encode_utf16().count(), 300);
    }

    #[test]
    fn codes_are_understood_however_they_are_typed() {
        assert_eq!(normal_code(" abcd-2345\n").as_deref(), Some("ABCD2345"));
        assert_eq!(
            normal_code("AB CD\u{2013}23 45").as_deref(),
            Some("ABCD2345")
        );
        for wrong in [
            "",
            "ABCD234",
            "ABCD23456",
            "ABCD234O",
            "ABCD/234",
            "ÁBCD2345",
        ] {
            assert_eq!(normal_code(wrong), None, "{wrong}");
        }
        for _ in 0..200 {
            let code = new_code();
            assert_eq!(normal_code(&code), Some(code));
        }
    }

    #[test]
    fn places_in_the_queue_go_round_and_keep_the_order() {
        let mut slots = Slots::default();
        let empty = Value::Null;
        assert_eq!(slots.take(3, &empty, "me"), [0, 1, 2]);
        // Not again until they show or a while has passed.
        assert_eq!(slots.take(20, &empty, "me").len(), 20);
        assert_eq!(slots.take(9, &empty, "me"), [23, 24]);
        assert!(slots.take(9, &empty, "me").is_empty());
        let queue = json!({ "me_00": 1, "me_05": 1, "you_01": 1 });
        slots.shown(&queue, "me");
        assert!(slots.take(9, &queue, "me").is_empty());
        // Both songs were played: their places are free.
        assert_eq!(slots.take(9, &empty, "me"), [0, 5]);
        slots.given = Default::default();
        slots.next = 23;
        // Across the end they still sort as the songs were added.
        assert_eq!(slots.take(4, &empty, "me"), [0, 1, 23, 24]);

        assert_eq!(slot_owner(&slot_key("ab-c", 7)), Some("ab-c"));
        for wrong in [
            "me", "me_", "me_7", "me_25", "me_+1", "me_007", "_07", "a/b_07",
        ] {
            assert_eq!(slot_owner(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_stuffed_jam_keeps_what_counts() {
        let entry = |by: &str, at: i64| json!({ "song": song(), "by": by, "at": at });
        let marks = |count: usize| -> Value {
            let mut marks: Map<_, _> = (0..count)
                .map(|n| (format!("a{n:04}"), true.into()))
                .collect();
            marks.insert("me".into(), true.into());
            marks.into()
        };
        let (mut queue, mut votes, mut skips) = (Map::new(), Map::new(), Map::new());
        let mut reactions = Map::new();
        for person in 0..300 {
            let uid = format!("a{person:04}");
            for slot in 0..3 {
                queue.insert(slot_key(&uid, slot), entry(&uid, 1));
            }
            // In somebody else's name, or under no place at all.
            queue.insert(slot_key("me", person % 20), entry(&uid, 0));
            queue.insert(format!("a{person}"), entry(&uid, 0));
            votes.insert(format!("a{person:04}"), marks(500));
            skips.insert(format!("s{person}"), marks(500));
            reactions.insert(uid.clone(), json!({ "emoji": "🔥", "by": uid, "at": 1 }));
        }
        queue.insert("me_24".into(), entry("me", 900));
        queue.insert("host_00".into(), entry("host", 901));
        votes.insert("me_24".into(), marks(500));
        reactions.insert("me".into(), json!({ "emoji": "🎉", "by": "me", "at": 0 }));
        let member = json!({ "name": "x", "joined": 1, "seen": 1 });
        let play = json!({ "song": song(), "at": 1, "playing": true, "by": "me", "serial": 299 });
        let room = read_room(
            &json!({
                "meta": { "host": "host", "rules": { "locked": true } },
                "members": { "me": member, "host": member },
                "play": play, "queue": queue, "votes": votes, "skips": skips,
                "reactions": reactions, "banned": marks(5000),
            }),
            "me",
        );
        assert!(room.meta.rules.locked);
        assert_eq!(room.queue.len(), MOST_QUEUED);
        assert_eq!(room.queue["me_24"].at, 900);
        assert!(room.queue.contains_key("host_00"));
        assert_eq!(room.votes.len(), MOST_QUEUED);
        assert_eq!(room.votes["me_24"].len(), MOST_MEMBERS);
        assert!(room.votes["me_24"].contains_key("me"));
        assert_eq!(room.skips.len(), MOST_SKIPS);
        assert!(room.skips["s299"].contains_key("me"));
        assert_eq!(room.reactions.len(), MOST_MEMBERS);
        assert!(room.reactions.contains_key("me"));
        assert_eq!(room.banned.len(), MOST_BANNED);
        assert!(room.banned.contains_key("me"));
    }

    #[test]
    fn too_much_or_too_deep_is_noticed() {
        assert!(!is_larger(&json!({ "abc": ["defg", 1] }), 39));
        assert!(is_larger(&json!({ "abc": ["defg", 1] }), 38));
        let mut sse = Sse::default();
        sse.feed(b"data: ab\ndata: cd");
        assert_eq!(sse.held(), 10);
        let deep = "/a".repeat(DEEPEST);
        let read = |path: &str, key: &str| {
            Change::read(
                &json!({ "path": path, "data": { key: 1 } }).to_string(),
                true,
            )
        };
        assert!(read(&deep[2..], "a").is_some());
        assert!(read(&deep, "a").is_none());
        assert!(read("/", &"a/".repeat(100_000)).is_none());
    }

    #[test]
    fn of_two_who_enter_a_nearly_full_jam_one_stays() {
        let mut members: Map<_, _> = (0..MOST_MEMBERS - 1)
            .map(|n| {
                (
                    format!("u{n}"),
                    json!({ "name": "x", "joined": 1, "seen": GONE_MS }),
                )
            })
            .collect();
        for uid in ["x", "y"] {
            members.insert(
                uid.into(),
                json!({ "name": "x", "joined": 5, "seen": GONE_MS }),
            );
        }
        let jam = json!({ "members": members });
        assert!(!is_crowded(&jam, "x", GONE_MS));
        assert!(is_crowded(&jam, "y", GONE_MS));
        // Those who are gone take no place.
        assert!(!is_crowded(&jam, "y", GONE_MS * 2));
    }

    #[test]
    fn waits_grow_to_a_limit_and_vary() {
        let mut most = Backoff::default();
        let waits: Vec<_> = (0..40).map(|_| most.after(1.0)).collect();
        assert_eq!(waits[0], Backoff::FIRST);
        assert_eq!(waits[3], Backoff::FIRST * 8);
        assert!(waits.is_sorted());
        assert_eq!(waits[39], Backoff::LONGEST);
        for _ in 0..100 {
            let wait = Backoff::default().next();
            assert!(wait >= Backoff::FIRST / 2 && wait < Backoff::FIRST);
        }
    }

    #[test]
    fn a_quicker_answer_or_a_much_later_one_sets_the_clock() {
        let start = Instant::now();
        let clock = |after: u64, trip: u64| Clock {
            ms: 0,
            at: start + Duration::from_secs(after),
            trip: Duration::from_millis(trip),
        };
        assert!(clock(0, 50).worse_than(&clock(1, 40)));
        assert!(!clock(0, 50).worse_than(&clock(1, 90)));
        assert!(clock(0, 50).worse_than(&clock(600, 90)));
    }

    #[test]
    fn tidying_reaches_only_what_piles_up() {
        let paths = [
            "votes/a",
            "votes/a/b",
            "votes/c/d",
            "skips/s1",
            "reactions/x",
            "members/gone",
            "members/gone/name",
            "meta/host",
            "play",
            "queue/a",
            "votes",
            "votes/",
            "votes/../meta",
        ]
        .map(String::from);
        assert_eq!(
            tidy_paths(&paths).into_iter().collect::<Vec<_>>(),
            [
                "members/gone",
                "reactions/x",
                "skips/s1",
                "votes/a",
                "votes/c/d"
            ]
        );
    }
}
