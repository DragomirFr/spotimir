//! Friends: whom this computer's user knows, who of them is here, and the
//! letters between them (requests, answers and invitations to a jam).
//!
//! Nothing here holds a stream open, as the database takes only so many at
//! once: the inbox is looked at every so often instead. As in `net`, nothing
//! read is trusted.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::net::{
    Api, ClockWanted, Fail, children, clean_name, is_segment, new_code, normal_code, stamp, text,
    whole,
};
use super::{Event, ServerMs, Uid};

/// How often the inbox is looked at.
const LOOK: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });
/// How often friends are told this user is here.
const HERE: Duration = Duration::from_secs(60);
/// How often the list itself is read again, for a change made elsewhere.
const LIST: Duration = Duration::from_secs(5 * 60);
/// Someone not heard of for this long isn't here.
pub const AWAY_MS: i64 = 150_000;
/// An invitation this old is over.
pub const INVITE_MS: i64 = 15 * 60_000;
pub const MOST_FRIENDS: usize = 100;
const MOST_LETTERS: usize = 30;
/// Friends asked about at once.
const AT_ONCE: usize = 8;

/// What a friend shows of themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    pub seen: ServerMs,
    /// The jam they are in, if they let friends know.
    pub code: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Friend {
    pub name: String,
    pub since: ServerMs,
    /// They haven't answered yet, or took this user off their list.
    pub waiting: bool,
    pub presence: Option<Presence>,
}

impl Friend {
    pub fn here(&self, now: ServerMs) -> bool {
        self.presence
            .as_ref()
            .is_some_and(|presence| presence.seen > now - AWAY_MS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Request,
    Accept,
    Invite,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter {
    pub from: Uid,
    pub kind: Kind,
    pub name: String,
    /// The jam invited to.
    pub code: Option<String>,
    pub at: ServerMs,
}

/// Everything known, for the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Friends {
    /// The list has been read.
    pub known: bool,
    /// The code others can ask with.
    pub code: Option<String>,
    pub list: BTreeMap<Uid, Friend>,
    /// Requests and invitations, the newest first.
    pub letters: Vec<Letter>,
}

/// How this user shows up; sent whenever it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    pub name: String,
    /// Whether friends see that this user is here.
    pub shown: bool,
    /// The jam to show friends the way to.
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Me(Me),
    /// Whether the list is on screen, so who is here is worth asking.
    Watch(bool),
    /// Ask whoever a code belongs to.
    AskByCode(String),
    /// Ask somebody in the same jam, `jam`.
    Ask {
        uid: Uid,
        name: String,
        jam: String,
    },
    Accept(Uid),
    Decline(Uid),
    Remove(Uid),
    Block(Uid),
    Invite {
        uid: Uid,
        code: String,
    },
    /// A code to give to others, in place of the last one.
    NewCode,
}

/// What came of something that was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// A request went out to this person.
    Asked(String),
    /// This person is a friend now.
    Accepted(String),
    Invited(String),
    NoSuchCode,
    /// It was one's own code.
    Yourself,
    ListFull,
    Failed,
}

struct Social {
    api: Arc<Api>,
    me: Me,
    known: Friends,
    watched: bool,
    told_of_me: Option<(Me, Instant)>,
    listed: Option<Instant>,
}

/// Looks after friends until it is aborted.
pub(super) async fn run(api: Arc<Api>, mut asked: UnboundedReceiver<Do>) {
    let mut social = Social {
        api,
        me: Me::default(),
        known: Friends::default(),
        watched: false,
        told_of_me: None,
        listed: None,
    };
    let mut look = tokio::time::interval(LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            wish = asked.recv() => {
                let Some(wish) = wish else { return };
                if let Err(fail) = social.wish(wish).await {
                    log::debug!("friends: {fail:?}");
                    social.tell(Told::Failed);
                }
            }
            _ = look.tick() => {
                if let Err(fail) = social.look().await {
                    log::debug!("friends: looking failed: {fail:?}");
                }
            }
        }
    }
}

impl Social {
    fn tell(&self, told: Told) {
        self.api.shared.event(Event::Told(told));
    }

    fn show(&self) {
        self.api
            .shared
            .event(Event::Friends(Box::new(self.known.clone())));
    }

    async fn uid(&self) -> Result<Uid, Fail> {
        Ok(self.api.session().await?.uid)
    }

    /// One round: who is on the list, what came in, and that we are here.
    async fn look(&mut self) -> Result<(), Fail> {
        let before = self.known.clone();
        self.api
            .sync_clock(ClockWanted::Any)
            .await
            .map_err(|_| Fail::Offline)?;
        if self.listed.is_none_or(|at| at.elapsed() > LIST) {
            self.read_list().await?;
        }
        self.read_inbox().await?;
        self.say_here().await?;
        if self.watched {
            self.see_who_is_here().await?;
        }
        if self.known != before {
            self.show();
        }
        Ok(())
    }

    async fn read_list(&mut self) -> Result<(), Fail> {
        let me = self.uid().await?;
        let list = self.api.get(&format!("friends/{me}")).await?;
        let mut old = std::mem::take(&mut self.known.list);
        self.known.list = children(&list, read_friend)
            .take(MOST_FRIENDS)
            .map(|(uid, mut friend)| {
                if let Some(old) = old.remove(&uid) {
                    friend.waiting = old.waiting;
                    friend.presence = old.presence;
                }
                (uid, friend)
            })
            .collect();
        let code = self.api.get(&format!("friend_code_of/{me}")).await?;
        self.known.code = code.as_str().and_then(normal_code);
        self.known.known = true;
        self.listed = Some(Instant::now());
        // Whether they have us too shows once they are asked about.
        if old.is_empty() {
            self.see_who_is_here().await?;
        }
        Ok(())
    }

    async fn read_inbox(&mut self) -> Result<(), Fail> {
        let me = self.uid().await?;
        let inbox = self.api.get(&format!("inbox/{me}")).await?;
        let now = self.api.shared.now().unwrap_or_default();
        let (letters, done) = sort_letters(read_letters(&inbox), &self.known.list, now);
        let mut clear = Map::new();
        for letter in &done {
            clear.insert(format!("inbox/{me}/{}", letter.from), Value::Null);
        }
        for letter in done.iter().filter(|letter| letter.kind == Kind::Accept) {
            if let Some(friend) = self.known.list.get_mut(&letter.from) {
                friend.waiting = false;
                self.tell(Told::Accepted(letter.name.clone()));
            }
        }
        if !clear.is_empty() {
            self.api.patch("", &clear.into()).await?;
        }
        self.known.letters = letters;
        Ok(())
    }

    /// Tells friends this user is here, or takes that back.
    async fn say_here(&mut self) -> Result<(), Fail> {
        let recent = self
            .told_of_me
            .as_ref()
            .is_some_and(|(told, at)| *told == self.me && (at.elapsed() < HERE || !told.shown));
        if recent || self.me.name.is_empty() {
            return Ok(());
        }
        let path = format!("presence/{}", self.uid().await?);
        if self.me.shown {
            let mut here = json!({ "name": clean_name(&self.me.name), "seen": stamp() });
            if let Some(code) = &self.me.code {
                here["code"] = code.as_str().into();
            }
            match self.api.put(&path, &here).await {
                // Out of that jam by now: here, but nowhere in particular.
                Err(Fail::Refused) if self.me.code.is_some() => {
                    here["code"] = Value::Null;
                    self.api.put(&path, &here).await?;
                }
                done => done?,
            }
        } else {
            self.api.delete(&path).await?;
        }
        self.told_of_me = Some((self.me.clone(), Instant::now()));
        Ok(())
    }

    async fn see_who_is_here(&mut self) -> Result<(), Fail> {
        let everyone: Vec<Uid> = self.known.list.keys().cloned().collect();
        for some in everyone.chunks(AT_ONCE) {
            let asked: Vec<_> = some
                .iter()
                .map(|uid| {
                    let (api, path) = (self.api.clone(), format!("presence/{uid}"));
                    (
                        uid.clone(),
                        tokio::spawn(async move { api.get(&path).await }),
                    )
                })
                .collect();
            for (uid, answer) in asked {
                let answer = answer.await.map_err(|_| Fail::Offline)?;
                let Some(friend) = self.known.list.get_mut(&uid) else {
                    continue;
                };
                match answer {
                    Ok(presence) => {
                        friend.waiting = false;
                        if let Some(name) = presence["name"].as_str() {
                            friend.name = clean_name(name);
                        }
                        friend.presence = read_presence(&presence);
                    }
                    // Only whoever is on their list may look.
                    Err(Fail::Refused) => {
                        friend.waiting = true;
                        friend.presence = None;
                    }
                    Err(fail) => return Err(fail),
                }
            }
        }
        Ok(())
    }

    async fn wish(&mut self, wish: Do) -> Result<(), Fail> {
        match wish {
            Do::Me(me) => {
                self.me = me;
                return self.say_here().await;
            }
            Do::Watch(watched) => {
                let began = watched && !self.watched;
                self.watched = watched;
                if began && self.known.known {
                    self.see_who_is_here().await?;
                    self.show();
                }
                return Ok(());
            }
            wish => {
                // What is asked for leans on who is on the list already.
                if !self.known.known {
                    self.read_list().await?;
                }
                self.change(wish).await?;
            }
        }
        self.show();
        Ok(())
    }

    async fn change(&mut self, wish: Do) -> Result<(), Fail> {
        let me = self.uid().await?;
        match wish {
            Do::Me(_) | Do::Watch(_) => {}
            Do::AskByCode(typed) => {
                let Some(code) = normal_code(&typed) else {
                    self.tell(Told::NoSuchCode);
                    return Ok(());
                };
                let owner = self.api.get(&format!("friend_codes/{code}")).await?;
                let Some(uid) = text(&owner).filter(|uid| is_segment(uid)) else {
                    self.tell(Told::NoSuchCode);
                    return Ok(());
                };
                // Their name comes with their answer.
                self.ask(&me, uid, "?".into(), code).await?;
            }
            Do::Ask { uid, name, jam } => {
                if is_segment(&uid) {
                    self.ask(&me, uid, clean_name(&name), jam).await?;
                }
            }
            Do::Accept(uid) => {
                let Some(letter) = self.letter(&uid, Kind::Request) else {
                    return Ok(());
                };
                if self.full(&uid) {
                    return Ok(());
                }
                let mut changes = Map::new();
                changes.insert(format!("friends/{me}/{uid}"), known_as(&letter.name));
                changes.insert(format!("inbox/{me}/{uid}"), Value::Null);
                self.api.patch("", &changes.into()).await?;
                self.known.letters.retain(|letter| letter.from != uid);
                self.add(uid.clone(), letter.name.clone(), false);
                // They may have changed their mind; that is no failure here.
                let answer = json!({
                    "kind": "accept", "name": clean_name(&self.me.name), "at": stamp(),
                });
                match self.api.put(&format!("inbox/{uid}/{me}"), &answer).await {
                    Ok(()) | Err(Fail::Refused) => {}
                    Err(fail) => return Err(fail),
                }
                self.see_who_is_here().await?;
                self.tell(Told::Accepted(letter.name));
            }
            Do::Decline(uid) => {
                if is_segment(&uid) {
                    self.api.delete(&format!("inbox/{me}/{uid}")).await?;
                    self.known.letters.retain(|letter| letter.from != uid);
                }
            }
            Do::Remove(uid) => {
                if is_segment(&uid) {
                    self.api.delete(&format!("friends/{me}/{uid}")).await?;
                    self.known.list.remove(&uid);
                    self.known.letters.retain(|letter| letter.from != uid);
                }
            }
            Do::Block(uid) => {
                if is_segment(&uid) {
                    let mut changes = Map::new();
                    changes.insert(format!("blocked/{me}/{uid}"), true.into());
                    changes.insert(format!("friends/{me}/{uid}"), Value::Null);
                    changes.insert(format!("inbox/{me}/{uid}"), Value::Null);
                    self.api.patch("", &changes.into()).await?;
                    self.known.list.remove(&uid);
                    self.known.letters.retain(|letter| letter.from != uid);
                }
            }
            Do::Invite { uid, code } => {
                let Some(name) = self.known.list.get(&uid).map(|friend| friend.name.clone()) else {
                    return Ok(());
                };
                let invitation = json!({
                    "kind": "invite", "name": clean_name(&self.me.name), "code": code,
                    "at": stamp(),
                });
                match self
                    .api
                    .put(&format!("inbox/{uid}/{me}"), &invitation)
                    .await
                {
                    Ok(()) => self.tell(Told::Invited(name)),
                    Err(Fail::Refused) => {
                        if let Some(friend) = self.known.list.get_mut(&uid) {
                            friend.waiting = true;
                        }
                        self.tell(Told::Failed);
                    }
                    Err(fail) => return Err(fail),
                }
            }
            Do::NewCode => {
                for _ in 0..5 {
                    let code = new_code();
                    let mut changes = Map::new();
                    changes.insert(format!("friend_codes/{code}"), me.as_str().into());
                    changes.insert(format!("friend_code_of/{me}"), code.as_str().into());
                    if let Some(old) = &self.known.code {
                        changes.insert(format!("friend_codes/{old}"), Value::Null);
                    }
                    match self.api.patch("", &changes.into()).await {
                        Ok(()) => {
                            self.known.code = Some(code);
                            return Ok(());
                        }
                        // Somebody else's, or ours was changed elsewhere.
                        Err(Fail::Refused) => self.read_list().await?,
                        Err(fail) => return Err(fail),
                    }
                }
                return Err(Fail::Refused);
            }
        }
        Ok(())
    }

    /// Puts `uid` on the list, which lets them answer, and asks them.
    async fn ask(&mut self, me: &str, uid: Uid, name: String, via: String) -> Result<(), Fail> {
        if uid == me {
            self.tell(Told::Yourself);
            return Ok(());
        }
        // They asked first: this is the answer.
        if self.letter(&uid, Kind::Request).is_some() {
            return Box::pin(self.change(Do::Accept(uid))).await;
        }
        if self.full(&uid) {
            return Ok(());
        }
        let mut changes = Map::new();
        if !self.known.list.contains_key(&uid) {
            changes.insert(format!("friends/{me}/{uid}"), known_as(&name));
            // Asking somebody who was blocked lets them answer.
            changes.insert(format!("blocked/{me}/{uid}"), Value::Null);
        }
        changes.insert(
            format!("inbox/{uid}/{me}"),
            json!({
                "kind": "request", "name": clean_name(&self.me.name), "via": via, "at": stamp(),
            }),
        );
        self.api.patch("", &changes.into()).await?;
        if !self.known.list.contains_key(&uid) {
            self.add(uid, name.clone(), true);
        }
        self.tell(Told::Asked(name));
        Ok(())
    }

    fn add(&mut self, uid: Uid, name: String, waiting: bool) {
        self.known.list.insert(
            uid,
            Friend {
                name,
                since: self.api.shared.now().unwrap_or_default(),
                waiting,
                presence: None,
            },
        );
    }

    fn letter(&self, from: &str, kind: Kind) -> Option<Letter> {
        let mut letters = self.known.letters.iter();
        letters
            .find(|letter| letter.from == from && letter.kind == kind)
            .cloned()
    }

    fn full(&self, uid: &str) -> bool {
        let full = self.known.list.len() >= MOST_FRIENDS && !self.known.list.contains_key(uid);
        if full {
            self.tell(Told::ListFull);
        }
        full
    }
}

fn known_as(name: &str) -> Value {
    json!({ "name": clean_name(name), "since": stamp() })
}

fn read_friend(value: &Value) -> Option<Friend> {
    Some(Friend {
        name: clean_name(value["name"].as_str()?),
        since: whole(&value["since"])?,
        waiting: true,
        presence: None,
    })
}

fn read_presence(value: &Value) -> Option<Presence> {
    Some(Presence {
        seen: whole(&value["seen"])?,
        code: value["code"].as_str().and_then(normal_code),
    })
}

fn read_letters(inbox: &Value) -> Vec<Letter> {
    children(inbox, |letter| {
        let kind = match letter["kind"].as_str()? {
            "request" => Kind::Request,
            "accept" => Kind::Accept,
            "invite" => Kind::Invite,
            _ => return None,
        };
        let code = letter["code"].as_str().and_then(normal_code);
        (kind != Kind::Invite || code.is_some()).then_some(Letter {
            from: Uid::new(),
            kind,
            name: clean_name(letter["name"].as_str()?),
            code,
            at: whole(&letter["at"])?,
        })
    })
    .map(|(from, letter)| Letter { from, ..letter })
    .collect()
}

/// The letters to show, the newest first, and those to clear away: read,
/// too old, or from somebody who isn't a friend any more.
fn sort_letters(
    letters: Vec<Letter>,
    list: &BTreeMap<Uid, Friend>,
    now: ServerMs,
) -> (Vec<Letter>, Vec<Letter>) {
    let friends: BTreeSet<&str> = list.keys().map(String::as_str).collect();
    let (mut shown, done): (Vec<_>, Vec<_>) =
        letters.into_iter().partition(|letter| match letter.kind {
            Kind::Request => true,
            Kind::Accept => false,
            Kind::Invite => letter.at > now - INVITE_MS && friends.contains(letter.from.as_str()),
        });
    shown.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.from.cmp(&b.from)));
    shown.truncate(MOST_LETTERS);
    (shown, done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_read_piece_by_piece() {
        let inbox = json!({
            "ann": { "kind": "invite", "name": "Ann", "code": "ABCD2345", "at": 1_000_000 },
            "ben": { "kind": "invite", "name": "Ben", "at": 1_000_000 },
            "cat": { "kind": "request", "name": "Cat\u{202e}", "via": "ABCD2345", "at": 999_000 },
            "dan": { "kind": "shout", "name": "Dan", "at": 1 },
            "eve": { "kind": "invite", "name": "Eve", "code": "ABCD2345", "at": 1_000_000 },
            "fay": { "kind": "accept", "name": "Fay", "at": 1_000_000 },
            "bad/key": { "kind": "request", "name": "G", "at": 1 },
            "gus": 5,
        });
        let list = ["ann", "fay"]
            .into_iter()
            .map(|uid| (uid.to_owned(), Friend::default()))
            .collect();
        let (shown, done) = sort_letters(read_letters(&inbox), &list, 1_000_100);
        let from = |letters: &[Letter]| -> Vec<String> {
            letters.iter().map(|letter| letter.from.clone()).collect()
        };
        assert_eq!(from(&shown), ["ann", "cat"]);
        assert_eq!(shown[1].name, "Cat");
        assert_eq!(
            from(&done),
            ["eve", "fay"],
            "a stranger's invitation is cleared"
        );
        let (shown, done) = sort_letters(read_letters(&inbox), &list, 1_000_001 + INVITE_MS);
        assert_eq!(from(&shown), ["cat"], "an old invitation is over");
        assert_eq!(done.len(), 3);
    }

    #[test]
    fn a_friend_is_here_for_as_long_as_they_say_so() {
        let mut friend = Friend::default();
        assert!(!friend.here(0));
        friend.presence = read_presence(&json!({ "name": "A", "seen": 1000, "code": "../x" }));
        assert_eq!(friend.presence.as_ref().unwrap().code, None);
        assert!(friend.here(1000 + AWAY_MS - 1));
        assert!(!friend.here(1000 + AWAY_MS));
    }

    /// Two people against the emulators, with the rules as they are:
    ///
    /// npx firebase-tools emulators:exec --project demo-spotimir \
    ///   --only auth,database "cargo test two_friends -- --ignored"
    #[test]
    #[ignore = "needs the Firebase emulators"]
    fn two_friends_meet_and_talk() {
        use crate::jam::net::Handle;
        use crate::jam::{Command, Config, Room, Rules};

        struct Person {
            handle: Handle,
            friends: Friends,
            told: Vec<Told>,
            room: Room,
            entered: Option<(String, Uid)>,
        }
        impl Person {
            fn new(folder: &std::path::Path, name: &str) -> Self {
                let config = Config {
                    database: "http://127.0.0.1:9000".into(),
                    key: "demo".into(),
                    identity: "http://127.0.0.1:9099/identitytoolkit.googleapis.com".into(),
                    token: "http://127.0.0.1:9099/securetoken.googleapis.com".into(),
                    namespace: Some("demo-spotimir-default-rtdb".into()),
                };
                let client = crate::http::build_client(&crate::settings::ProxyConfig::Off).unwrap();
                let kept = folder.join(format!("{name}.json"));
                let handle = Handle::start(config, client, kept, Arc::new(|| {}));
                handle.send(Command::Social(true));
                let person = Self {
                    handle,
                    friends: Friends::default(),
                    told: Vec::new(),
                    room: Room::default(),
                    entered: None,
                };
                person.ask(Do::Me(Me {
                    name: name.into(),
                    shown: true,
                    code: None,
                }));
                person
            }
            fn ask(&self, wish: Do) {
                self.handle.send(Command::Friend(wish));
            }
            #[track_caller]
            fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
                let began = Instant::now();
                while !done(self) {
                    for event in self.handle.poll() {
                        match event {
                            Event::Friends(friends) => self.friends = *friends,
                            Event::Told(told) => self.told.push(told),
                            Event::Room(room) => self.room = *room,
                            Event::Entered { code, me } => self.entered = Some((code, me)),
                            Event::Failed(trouble) => panic!("{what}: {trouble:?}"),
                            _ => {}
                        }
                    }
                    assert!(
                        began.elapsed() < Duration::from_secs(12),
                        "{what}: {:?} {:?}",
                        self.told,
                        self.friends
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }

        let folder = std::env::temp_dir().join(format!("spotimir-friends-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut ann = Person::new(&folder, "Ann");
        let mut ben = Person::new(&folder, "Ben");
        ben.ask(Do::NewCode);
        ben.wait("a code", |ben| ben.friends.code.is_some());
        let first = ben.friends.code.clone().unwrap();
        ben.ask(Do::NewCode);
        ben.wait("another code", |ben| ben.friends.code.as_ref() != Some(&first));
        ann.ask(Do::AskByCode(first));
        ann.wait("the old code", |ann| ann.told.contains(&Told::NoSuchCode));
        ann.ask(Do::AskByCode(ben.friends.code.clone().unwrap()));
        ann.wait("asking", |ann| {
            ann.told.contains(&Told::Asked("?".into()))
                && ann.friends.list.values().any(|friend| friend.waiting)
        });
        ben.wait("the request", |ben| {
            ben.friends.letters.iter().any(|letter| letter.kind == Kind::Request)
        });
        let ann_id = ben.friends.letters[0].from.clone();
        assert_eq!(ben.friends.letters[0].name, "Ann");
        ben.ask(Do::Accept(ann_id.clone()));
        ben.wait("accepting", |ben| ben.told.contains(&Told::Accepted("Ann".into())));
        ann.wait("the answer", |ann| ann.told.contains(&Told::Accepted("Ben".into())));
        ann.ask(Do::Watch(true));
        ann.wait("Ben being here", |ann| {
            let mut list = ann.friends.list.values();
            list.any(|friend| friend.name == "Ben" && friend.here(friend.since) && !friend.waiting)
        });
        let ben_id = ann.friends.list.keys().next().unwrap().clone();

        ann.handle.send(Command::Create {
            name: "Ann".into(),
            rules: Rules::default(),
        });
        ann.wait("a jam", |ann| ann.entered.is_some());
        let (code, _) = ann.entered.clone().unwrap();
        for number in 0..25 {
            ann.handle.send(Command::Say {
                text: format!("Message {number}"),
                song: None,
            });
        }
        ann.ask(Do::Invite {
            uid: ben_id.clone(),
            code: code.clone(),
        });
        ann.wait("inviting", |ann| ann.told.contains(&Told::Invited("Ben".into())));
        ben.wait("the invitation", |ben| {
            let mut letters = ben.friends.letters.iter();
            letters.any(|letter| letter.code.as_ref() == Some(&code))
        });
        ben.handle.send(Command::Join {
            code,
            name: "Ben".into(),
        });
        ben.wait("the chat", |ben| {
            ben.room.chat.values().any(|said| said.text == "Message 24")
        });
        assert_eq!(ben.room.chat.len(), 20, "the oldest made room");
        assert!(!ben.room.chat.values().any(|said| said.text == "Message 4"));
        ben.handle.send(Command::Say {
            text: "Hi 👋🏽".into(),
            song: None,
        });
        ann.wait("an answer", |ann| ann.room.chat.values().any(|said| said.by == ben_id));
        let place = ann.room.chat.iter().find(|(_, said)| said.by == ben_id).unwrap();
        assert_eq!((place.1.text.as_str(), place.1.name.as_str()), ("Hi 👋🏽", "Ben"));
        ann.handle.send(Command::Unsay(place.0.clone()));
        ben.wait("the host removing it", |ben| {
            !ben.room.chat.values().any(|said| said.by == ben_id)
        });

        ben.ask(Do::Block(ann_id));
        ben.wait("blocking", |ben| ben.friends.list.is_empty());
        ann.wait("being let go", |ann| ann.friends.list[&ben_id].waiting);
        drop((ann, ben));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
