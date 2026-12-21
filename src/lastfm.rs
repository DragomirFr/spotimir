//! Last.fm scrobbling: every song counted as played here is added to your
//! Last.fm profile, and the playing one shows as "Scrobbling now".
//!
//! Connecting opens Last.fm in the browser to approve Spotimir; the session
//! key it gives back is kept in settings. Requests run on threads of their
//! own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

/// Spotimir's Last.fm API account, from last.fm/api/account/create.
pub const API: Option<(&str, &str)> = None;

const ROOT: &str = "https://ws.audioscrobbler.com/2.0/";

/// A connected Last.fm account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub user: String,
    pub key: String,
}

/// A song for Last.fm.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_ms: u32,
    /// When it started, in seconds since 1970.
    pub started: i64,
}

/// Whether Spotimir has an API account to talk to Last.fm with.
pub fn available() -> bool {
    API.is_some()
}

/// Last.fm's request signature: every parameter but `format`, sorted, run
/// together with the secret, as MD5.
fn sign(params: &BTreeMap<&str, String>, secret: &str) -> String {
    let mut text = String::new();
    for (name, value) in params {
        if *name != "format" {
            text.push_str(name);
            text.push_str(value);
        }
    }
    text.push_str(secret);
    format!("{:x}", Md5::digest(text.as_bytes()))
}

fn call(
    client: &reqwest::blocking::Client,
    mut params: BTreeMap<&str, String>,
    post: bool,
) -> Result<serde_json::Value, String> {
    let (key, secret) = API.ok_or("Spotimir has no Last.fm API key")?;
    params.insert("api_key", key.to_owned());
    let signature = sign(&params, secret);
    params.insert("api_sig", signature);
    params.insert("format", "json".to_owned());
    let request = if post {
        client.post(ROOT).form(&params)
    } else {
        client.get(ROOT).query(&params)
    };
    let value: serde_json::Value = request
        .send()
        .and_then(reqwest::blocking::Response::json)
        .map_err(|error| error.without_url().to_string())?;
    if let Some(message) = value.get("message").and_then(|m| m.as_str())
        && value.get("error").is_some()
    {
        return Err(message.to_owned());
    }
    Ok(value)
}

/// Where connecting stands, for the settings page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Connecting {
    #[default]
    Idle,
    /// Waiting for approval in the browser.
    Waiting,
    Connected(Session),
    Failed(String),
}

/// Starts connecting: asks Last.fm for a token, opens its approval page,
/// then asks for the session until it is approved or two minutes pass.
pub fn connect(
    client: reqwest::blocking::Client,
    state: Arc<Mutex<Connecting>>,
    ctx: egui::Context,
) {
    let set = move |value: Connecting| {
        if let Ok(mut state) = state.lock() {
            *state = value;
        }
        ctx.request_repaint();
    };
    set(Connecting::Waiting);
    let _ = std::thread::Builder::new()
        .name("lastfm-connect".into())
        .spawn(move || {
            let token = match call(
                &client,
                BTreeMap::from([("method", "auth.getToken".to_owned())]),
                false,
            )
            .and_then(|value| {
                value["token"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "no token".to_owned())
            }) {
                Ok(token) => token,
                Err(error) => return set(Connecting::Failed(error)),
            };
            let Some((key, _)) = API else { return };
            let _ = crate::opener::open(format!(
                "https://www.last.fm/api/auth/?api_key={key}&token={token}"
            ));
            for _ in 0..40 {
                std::thread::sleep(Duration::from_secs(3));
                let params = BTreeMap::from([
                    ("method", "auth.getSession".to_owned()),
                    ("token", token.clone()),
                ]);
                if let Ok(value) = call(&client, params, false)
                    && let (Some(user), Some(key)) = (
                        value["session"]["name"].as_str(),
                        value["session"]["key"].as_str(),
                    )
                {
                    return set(Connecting::Connected(Session {
                        user: user.to_owned(),
                        key: key.to_owned(),
                    }));
                }
            }
            set(Connecting::Failed(
                "Last.fm wasn't approved in time. Try again.".to_owned(),
            ));
        });
}

fn song_params(song: &Song, session: &Session) -> BTreeMap<&'static str, String> {
    let mut params = BTreeMap::from([
        ("artist", song.artist.clone()),
        ("track", song.title.clone()),
        ("sk", session.key.clone()),
    ]);
    if !song.album.is_empty() {
        params.insert("album", song.album.clone());
    }
    if song.duration_ms > 0 {
        params.insert("duration", (song.duration_ms / 1000).to_string());
    }
    params
}

/// Tells Last.fm what is playing now.
pub fn now_playing(client: reqwest::blocking::Client, session: Session, song: Song) {
    let _ = std::thread::Builder::new()
        .name("lastfm".into())
        .spawn(move || {
            let mut params = song_params(&song, &session);
            params.insert("method", "track.updateNowPlaying".to_owned());
            if let Err(error) = call(&client, params, true) {
                log::info!("Last.fm now playing: {error}");
            }
        });
}

/// Adds a play to the Last.fm profile.
pub fn scrobble(client: reqwest::blocking::Client, session: Session, song: Song) {
    let _ = std::thread::Builder::new()
        .name("lastfm".into())
        .spawn(move || {
            let mut params = song_params(&song, &session);
            params.insert("method", "track.scrobble".to_owned());
            params.insert("timestamp", song.started.to_string());
            if let Err(error) = call(&client, params, true) {
                log::warn!("Last.fm scrobble failed: {error}");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_sorts_and_skips_format() {
        let params = BTreeMap::from([
            ("method", "auth.getToken".to_owned()),
            ("api_key", "key".to_owned()),
            ("format", "json".to_owned()),
        ]);
        // md5("api_keykeymethodauth.getTokensecret")
        let expected = format!("{:x}", Md5::digest(b"api_keykeymethodauth.getTokensecret"));
        assert_eq!(sign(&params, "secret"), expected);
    }
}
