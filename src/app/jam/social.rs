//! The jam's chat, and friends: who they are, their letters, and the way
//! into each other's jams.

use super::*;
use crate::jam::friends::{Do, Friends, Kind, Me, Told};

/// Messages that came in within this long are told of only once.
const QUIET: Duration = Duration::from_secs(4);

/// What the panel shows in a jam.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Queue,
    Chat,
    People,
    Friends,
}

#[derive(Default)]
pub struct Social {
    pub tab: Tab,
    /// What is being typed into the chat.
    pub draft: String,
    /// The code being typed to add a friend.
    pub friend_draft: String,
    pub friends: Option<Box<Friends>>,
    /// The newest message seen; `None` until the jam is known.
    seen: Option<i64>,
    /// The newest message told of.
    told: i64,
    told_at: Option<Instant>,
    /// The connection looks after friends.
    running: bool,
    /// What was last sent of this user, and whether the list is watched.
    me: Option<Me>,
    watching: bool,
    /// Letters already told of.
    known: Vec<(Uid, i64)>,
    /// Friends to invite once the jam being started is there.
    pub(super) invite_next: Vec<Uid>,
}

impl Social {
    /// The connection is new or gone.
    pub(super) fn forget_connection(&mut self) {
        self.running = false;
        self.me = None;
        self.watching = false;
    }

    pub(super) fn out(&mut self) {
        self.draft.clear();
        self.seen = None;
        self.told = 0;
        self.tab = Tab::Queue;
        self.invite_next.clear();
    }
}

impl App {
    /// Whether the panel is on screen.
    fn jam_panel_shown(&self) -> bool {
        self.jam.panel
            && !self.window_hidden
            && !self.pulse.open
            && self.lyrics_fullscreen.is_none()
            && !self.settings.winamp_window
    }

    fn chat_shown(&self) -> bool {
        self.jam_panel_shown() && self.in_jam() && self.jam.social.tab == Tab::Chat
    }

    /// Whether the friends list is on screen; out of a jam it always is.
    fn friends_shown(&self) -> bool {
        self.jam_panel_shown() && (!self.in_jam() || self.jam.social.tab == Tab::Friends)
    }

    /// Messages by others that weren't on screen yet.
    pub fn jam_unread(&self) -> usize {
        let Some(seen) = self.jam.social.seen else {
            return 0;
        };
        self.jam.room.as_ref().map_or(0, |room| {
            let new = |said: &&crate::jam::Said| said.at > seen && said.by != self.jam.me;
            room.chat.values().filter(new).count()
        })
    }

    /// Requests and invitations from friends that wait for an answer.
    pub fn jam_letters(&self) -> usize {
        let friends = self.jam.social.friends.as_ref();
        friends.map_or(0, |friends| friends.letters.len())
    }

    pub(super) fn say(&mut self, text: String, song: Option<Song>) {
        let text = text.trim().to_owned();
        if text.is_empty() && song.is_none() {
            return;
        }
        self.jam_send(Send::Say { text, song });
    }

    /// Shows the song playing here in the chat.
    pub(super) fn say_song(&mut self) {
        let song = self
            .jam_play()
            .map(|play| play.song.clone())
            .or_else(|| self.now_playing().map(|now| song_now(&now)))
            .filter(|song| shareable(&song.uri));
        if song.is_some() {
            let words = std::mem::take(&mut self.jam.social.draft);
            self.say(words, song);
        }
    }

    pub(super) fn friend(&mut self, wish: Do, ctx: &egui::Context) {
        if matches!(wish, Do::AskByCode(_) | Do::Ask { .. } | Do::Accept(_) | Do::NewCode)
            && !self.settings.jam_friends
        {
            self.settings.jam_friends = true;
            self.mark_settings_dirty();
        }
        self.sync_friends(ctx);
        self.jam_send(Send::Friend(wish));
    }

    /// Asks a friend into the jam here, starting one if there is none.
    pub(super) fn invite_friend(&mut self, uid: Uid, ctx: &egui::Context) {
        if self.in_jam() {
            let code = self.jam.code.clone();
            self.friend(Do::Invite { uid, code }, ctx);
        } else {
            if !self.jam.social.invite_next.contains(&uid) {
                self.jam.social.invite_next.push(uid);
            }
            if self.jam.status == JamStatus::Out {
                self.jam_action(JamAction::Start, ctx);
            }
        }
    }

    /// Whether anything here has to do with friends.
    pub(super) fn friends_needed(&self) -> bool {
        self.settings.jam && (self.settings.jam_friends || self.in_jam())
    }

    /// Keeps the connection knowing who this user is to their friends.
    pub(super) fn sync_friends(&mut self, ctx: &egui::Context) {
        let shown = self.friends_shown();
        if !self.friends_needed() || !self.jam_available() || !self.jam_connect(ctx) {
            if std::mem::take(&mut self.jam.social.running) {
                self.jam_send(Send::Social(false));
                self.jam.social.forget_connection();
                self.jam.social.friends = None;
            }
            return;
        }
        if !self.jam.social.running {
            self.jam.social.running = true;
            self.jam_send(Send::Social(true));
        }
        let locked = self
            .jam
            .room
            .as_ref()
            .is_none_or(|room| room.meta.rules.locked);
        let me = Me {
            name: self.jam_name(),
            // Whoever has no friends has nobody to show themselves to.
            shown: self.settings.jam_friends && self.settings.friends_see_me,
            code: (self.in_jam() && !locked).then(|| self.jam.code.clone()),
        };
        if self.jam.social.me.as_ref() != Some(&me) {
            self.jam.social.me = Some(me.clone());
            self.jam_send(Send::Friend(Do::Me(me)));
        }
        if self.jam.social.watching != shown {
            self.jam.social.watching = shown;
            self.jam_send(Send::Friend(Do::Watch(shown)));
        }
    }

    /// A room came in: which messages are new, and whether to say so.
    pub(super) fn chat_came(&mut self, room: &Room) {
        let newest = room.chat.values().map(|said| said.at).max().unwrap_or(0);
        let shown = self.chat_shown();
        let social = &mut self.jam.social;
        let Some(seen) = social.seen else {
            // What was said before coming in is no news.
            social.seen = Some(newest);
            social.told = newest;
            return;
        };
        if shown {
            social.seen = Some(newest.max(seen));
            social.told = newest.max(social.told);
            return;
        }
        let last = room
            .chat
            .values()
            .filter(|said| said.at > social.told && said.by != self.jam.me)
            .max_by_key(|said| said.at);
        let Some(last) = last else { return };
        social.told = last.at;
        // A flood of messages mustn't fill the screen.
        if social.told_at.is_some_and(|at| at.elapsed() < QUIET) {
            return;
        }
        social.told_at = Some(Instant::now());
        let words = match &last.song {
            Some(song) if last.text.is_empty() => format!("♪ {}", song.title),
            _ => last.text.chars().take(90).collect(),
        };
        let note = format!("{}: {words}", last.name);
        self.toast(note);
    }

    /// Everything said so far has been on screen.
    pub fn chat_read(&mut self, newest: i64) {
        let social = &mut self.jam.social;
        social.seen = social.seen.map(|seen| seen.max(newest));
    }

    pub(super) fn friends_came(&mut self, friends: Box<Friends>) {
        for letter in &friends.letters {
            let mark = (letter.from.clone(), letter.at);
            if self.jam.social.known.contains(&mark) {
                continue;
            }
            self.jam.social.known.push(mark);
            let words = match letter.kind {
                // Translators: {name} is a person.
                Kind::Request => gettext(self.locale, "{name} wants to be friends"),
                // Translators: {name} is a person.
                Kind::Invite => gettext(self.locale, "{name} invites you to a Jam"),
                Kind::Accept => continue,
            };
            self.toast(words.replace("{name}", &letter.name));
        }
        let still = |(from, at): &(Uid, i64)| {
            let mut letters = friends.letters.iter();
            letters.any(|letter| letter.from == *from && letter.at == *at)
        };
        self.jam.social.known.retain(still);
        self.jam.social.friends = Some(friends);
    }

    pub(super) fn friend_told(&mut self, told: Told) {
        let locale = self.locale;
        let words = match told {
            // Somebody asked by code: their name isn't known yet.
            Told::Asked(name) if name == "?" => {
                gettext(locale, "Asked. They show up here once they say yes.").into_owned()
            }
            Told::Asked(name) => gettext(locale, "Asked {name}").replace("{name}", &name),
            Told::Accepted(name) => {
                gettext(locale, "You and {name} are friends now").replace("{name}", &name)
            }
            Told::Invited(name) => gettext(locale, "Invited {name}").replace("{name}", &name),
            Told::NoSuchCode => gettext(locale, "Nobody has that friend code.").into_owned(),
            Told::Yourself => gettext(locale, "That's your own code.").into_owned(),
            Told::ListFull => gettext(locale, "Your friends list is full.").into_owned(),
            Told::Failed => {
                gettext(locale, "That didn't reach them. Try again later.").into_owned()
            }
        };
        self.toast(words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jam::friends::Letter;
    use crate::jam::{Event, Said};

    fn app(name: &str) -> (App, egui::Context) {
        let app = super::super::super::tests::test_app(name);
        (app, egui::Context::default())
    }

    fn room(said: &[(&str, i64)]) -> Box<Room> {
        let mut room = Room::default();
        for (slot, (by, at)) in said.iter().enumerate() {
            room.chat.insert(
                format!("{by}_{slot:02}"),
                Said {
                    text: "Hello".into(),
                    name: "Ann".into(),
                    by: (*by).into(),
                    at: *at,
                    song: None,
                },
            );
        }
        Box::new(room)
    }

    #[test]
    fn only_what_others_said_since_is_unread() {
        let (mut app, _) = app("chat-unread");
        app.jam_event(Event::Entered {
            code: "ABCD2345".into(),
            me: "me".into(),
        });
        app.jam_event(Event::Room(room(&[("ann", 10)])));
        assert_eq!(app.jam_unread(), 0, "said before coming in");
        app.jam_event(Event::Room(room(&[("ann", 10), ("ann", 20), ("me", 30)])));
        assert_eq!(app.jam_unread(), 1);
        app.chat_read(30);
        assert_eq!(app.jam_unread(), 0);
        app.jam_event(Event::Left(None));
        assert_eq!(app.jam_unread(), 0);
    }

    #[test]
    fn nothing_empty_is_said() {
        let (mut app, _) = app("chat-empty");
        app.say("  ".into(), None);
        assert!(app.jam.sent.borrow().is_empty());
        app.say(" Hi ".into(), None);
        assert_eq!(
            app.jam.sent.borrow().as_slice(),
            [Send::Say {
                text: "Hi".into(),
                song: None
            }]
        );
    }

    #[test]
    fn a_friend_invited_without_a_jam_is_asked_once_there_is_one() {
        let (mut app, ctx) = app("invite-next");
        app.jam.social.invite_next.push("ann".into());
        app.jam_event(Event::Entered {
            code: "ABCD2345".into(),
            me: "me".into(),
        });
        let invite = Send::Friend(Do::Invite {
            uid: "ann".into(),
            code: "ABCD2345".into(),
        });
        assert!(app.jam.sent.borrow().contains(&invite));
        app.jam.sent.borrow_mut().clear();
        app.invite_friend("ben".into(), &ctx);
        assert!(app.jam.sent.borrow().iter().any(
            |sent| matches!(sent, Send::Friend(Do::Invite { uid, .. }) if uid == "ben")
        ));
    }

    #[test]
    fn each_letter_is_told_of_once() {
        let (mut app, _) = app("letters");
        let friends = Friends {
            letters: vec![Letter {
                from: "ann".into(),
                kind: Kind::Invite,
                name: "Ann".into(),
                code: Some("ABCD2345".into()),
                at: 5,
            }],
            ..Default::default()
        };
        app.friends_came(Box::new(friends.clone()));
        assert_eq!(app.jam_letters(), 1);
        assert_eq!(app.jam.social.known.len(), 1);
        app.friends_came(Box::new(friends));
        assert_eq!(app.jam.social.known.len(), 1);
        assert!(!app.settings.jam_friends, "a letter alone changes nothing");
        app.friends_came(Box::default());
        assert!(app.jam.social.known.is_empty());
    }
}
