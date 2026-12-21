//! Your Discord status: "Listening to Spotimir" with the playing song.
//!
//! Spotimir talks to the Discord app on this computer through its local
//! socket (Discord's Rich Presence), so nothing leaves the computer except
//! through Discord itself. Nothing happens while Discord is closed; it is
//! looked for again every so often.

use std::io::{Read, Write};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// The Discord application whose name the status shows, "Spotimir". Set
/// to the Application ID from discord.com/developers/applications.
pub const APPLICATION_ID: Option<&str> = Some("1584629763031572572");

/// What the status shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Presence {
    pub title: String,
    pub artists: String,
    pub album: String,
    /// The cover, as an https URL Discord fetches itself.
    pub art: Option<String>,
    /// When the song started and ends, in seconds since 1970, while it plays.
    pub span: Option<(i64, i64)>,
}

/// Shows `presence`, or clears the status with `None`. Only a change is sent.
pub fn show(presence: Option<Presence>) {
    let Some(application) = APPLICATION_ID else {
        return;
    };
    static SENDER: OnceLock<Mutex<mpsc::Sender<Option<Presence>>>> = OnceLock::new();
    static LAST: Mutex<Option<Option<Presence>>> = Mutex::new(None);
    if let Ok(mut last) = LAST.lock() {
        if last.as_ref() == Some(&presence) {
            return;
        }
        *last = Some(presence.clone());
    }
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("discord".into())
            .spawn(move || run(application, &rx));
        Mutex::new(tx)
    });
    if let Ok(sender) = sender.lock() {
        let _ = sender.send(presence);
    }
}

trait Socket: Read + Write + Send {}
impl<T: Read + Write + Send> Socket for T {}

fn connect() -> Option<Box<dyn Socket>> {
    for index in 0..10 {
        #[cfg(windows)]
        {
            let path = format!(r"\\.\pipe\discord-ipc-{index}");
            if let Ok(pipe) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
            {
                return Some(Box::new(pipe));
            }
        }
        #[cfg(unix)]
        {
            let base = std::env::var("XDG_RUNTIME_DIR")
                .or_else(|_| std::env::var("TMPDIR"))
                .unwrap_or_else(|_| "/tmp".into());
            for folder in ["", "app/com.discordapp.Discord/", "snap.discord/"] {
                let path = format!("{base}/{folder}discord-ipc-{index}");
                if let Ok(socket) = std::os::unix::net::UnixStream::connect(path) {
                    return Some(Box::new(socket));
                }
            }
        }
    }
    None
}

/// A frame: its opcode and length, little-endian, then the JSON.
fn frame(opcode: u32, body: &serde_json::Value) -> Vec<u8> {
    let json = body.to_string();
    let mut bytes = Vec::with_capacity(8 + json.len());
    bytes.extend_from_slice(&opcode.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(json.as_bytes());
    bytes
}

fn read_frame(socket: &mut dyn Socket) -> std::io::Result<serde_json::Value> {
    let mut header = [0u8; 8];
    socket.read_exact(&mut header)?;
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let mut body = vec![0u8; length.min(1 << 20)];
    socket.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(std::io::Error::other)
}

fn activity(presence: &Presence) -> serde_json::Value {
    let mut activity = serde_json::json!({
        // 2 is "Listening to".
        "type": 2,
        "details": clip(&presence.title),
        "state": clip(&format!("by {}", presence.artists)),
        "assets": {
            "large_text": clip(&presence.album),
        },
    });
    if let Some(art) = &presence.art {
        activity["assets"]["large_image"] = art.clone().into();
    }
    if let Some((start, end)) = presence.span {
        activity["timestamps"] = serde_json::json!({ "start": start * 1000, "end": end * 1000 });
    }
    activity
}

/// Discord takes 2 to 128 characters in each line.
fn clip(text: &str) -> String {
    let mut text: String = text.chars().take(128).collect();
    while text.chars().count() < 2 {
        text.push(' ');
    }
    text
}

fn send(socket: &mut dyn Socket, presence: Option<&Presence>, nonce: u64) -> std::io::Result<()> {
    let body = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": presence.map(activity),
        },
        "nonce": nonce.to_string(),
    });
    socket.write_all(&frame(1, &body))?;
    read_frame(socket).map(drop)
}

fn run(application: &'static str, updates: &mpsc::Receiver<Option<Presence>>) {
    let mut socket: Option<Box<dyn Socket>> = None;
    let mut wanted: Option<Presence> = None;
    let mut nonce = 0u64;
    loop {
        match updates.recv_timeout(Duration::from_secs(20)) {
            Ok(presence) => wanted = presence,
            Err(mpsc::RecvTimeoutError::Timeout) if socket.is_some() => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        // Take only the newest of several quick changes.
        while let Ok(presence) = updates.try_recv() {
            wanted = presence;
        }
        if socket.is_none() {
            socket = connect().and_then(|mut socket| {
                let hello = serde_json::json!({ "v": 1, "client_id": application });
                socket.write_all(&frame(0, &hello)).ok()?;
                read_frame(socket.as_mut()).ok()?;
                Some(socket)
            });
        }
        if let Some(open) = socket.as_mut() {
            nonce += 1;
            if send(open.as_mut(), wanted.as_ref(), nonce).is_err() {
                // Discord closed; it is looked for again later.
                socket = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_its_opcode_length_and_json() {
        let bytes = frame(1, &serde_json::json!({"a": 1}));
        assert_eq!(&bytes[..4], &1u32.to_le_bytes());
        assert_eq!(&bytes[4..8], &7u32.to_le_bytes());
        assert_eq!(&bytes[8..], br#"{"a":1}"#);
    }

    #[test]
    fn the_activity_says_listening_with_the_song() {
        let value = activity(&Presence {
            title: "Rosewood".into(),
            artists: "Bonobo".into(),
            album: "Fragments".into(),
            art: Some("https://i.scdn.co/image/x".into()),
            span: Some((100, 280)),
        });
        assert_eq!(value["type"], 2);
        assert_eq!(value["details"], "Rosewood");
        assert_eq!(value["state"], "by Bonobo");
        assert_eq!(value["timestamps"]["end"], 280_000);
        assert_eq!(value["assets"]["large_image"], "https://i.scdn.co/image/x");
        assert_eq!(clip("x"), "x ");
    }
}
