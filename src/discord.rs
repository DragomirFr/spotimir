//! Your Discord status: "Listening to Spotimir" with the playing song.
//!
//! Spotimir talks to the Discord app on this computer through its local
//! socket (Discord's Rich Presence), so nothing leaves the computer except
//! through Discord itself. Nothing happens while Discord is closed; it is
//! looked for again every so often.
//!
//! In a Jam the status also carries a party, which gives friends a "Join"
//! button. Discord hands the code of the Jam to the Spotimir of whoever
//! presses it, and [`joined`] returns it there.

use std::io;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};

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
    /// The Jam friends can join from the status.
    pub party: Option<Party>,
}

/// A Jam, as the status shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    /// Shown to everyone who sees the status, so it never gives the code away.
    pub id: String,
    /// The code of the Jam. Discord passes it only to those who join.
    pub code: String,
    /// How many are in the Jam.
    pub size: u32,
    /// How many fit. The button is gone once the Jam is full.
    pub most: u32,
}

impl Party {
    /// The Jam `code` with `size` of at most `most` listeners. Everyone in one
    /// Jam gets the same id, which is how Discord groups them.
    pub fn new(code: &str, size: u32, most: u32) -> Self {
        Self {
            id: party_id(code),
            code: code.into(),
            size,
            most,
        }
    }
}

/// The id of the party for `code`. A code is short enough to find again by
/// trying them all against a plain hash, so this one is deliberately slow. The
/// last id is kept, as the same Jam is shown over and over.
fn party_id(code: &str) -> String {
    const ROUNDS: NonZeroU32 = NonZeroU32::MIN.saturating_add(99_999);
    static LAST: Mutex<Option<(String, String)>> = Mutex::new(None);
    if let Ok(last) = LAST.lock()
        && let Some((known, id)) = last.as_ref()
        && known == code
    {
        return id.clone();
    }
    let mut hash = [0u8; 16];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        ROUNDS,
        b"spotimir discord party",
        code.as_bytes(),
        &mut hash,
    );
    let id = format!("{:032x}", u128::from_be_bytes(hash));
    if let Ok(mut last) = LAST.lock() {
        *last = Some((code.into(), id.clone()));
    }
    id
}

/// What comes before the code in the secret Discord carries.
const SECRET: &str = "spotimir-jam:";

fn is_code(text: &str) -> bool {
    text.len() == 8
        && text
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

/// The code in a secret from Discord. Anyone can put anything in a secret, so
/// only the exact shape is taken.
fn code_in(secret: &str) -> Option<&str> {
    secret.strip_prefix(SECRET).filter(|code| is_code(code))
}

static JOINED: Mutex<Option<String>> = Mutex::new(None);

type Wake = Arc<dyn Fn() + Send + Sync>;
static WAKE: Mutex<Option<Wake>> = Mutex::new(None);

/// The code of the Jam whose "Join" was pressed in Discord, once.
pub fn joined() -> Option<String> {
    JOINED.lock().ok()?.take()
}

/// Listens for "Join" being pressed in Discord, and calls `wake` from another
/// thread when [`joined`] has a code. This connects to Discord right away,
/// without showing a status: Discord gives up on a press after three minutes,
/// and whoever presses it may not be playing anything.
pub fn on_join(wake: impl Fn() + Send + Sync + 'static) {
    if let Ok(mut slot) = WAKE.lock() {
        *slot = Some(Arc::new(wake));
    }
    tell(Update::Listen);
}

/// Keeps the code in `secret` for [`joined`] and wakes the app.
fn deliver(secret: &str) {
    let Some(code) = code_in(secret) else {
        log::warn!("Discord sent a join that isn't for a Jam");
        return;
    };
    if let Ok(mut slot) = JOINED.lock() {
        *slot = Some(code.into());
    }
    let wake = WAKE.lock().ok().and_then(|wake| wake.clone());
    if let Some(wake) = wake {
        wake();
    }
}

/// Shows `presence`, or clears the status with `None`. Only a change is sent.
pub fn show(presence: Option<Presence>) {
    static LAST: Mutex<Option<Option<Presence>>> = Mutex::new(None);
    if let Ok(mut last) = LAST.lock() {
        if last.as_ref() == Some(&presence) {
            return;
        }
        *last = Some(presence.clone());
    }
    tell(Update::Show(presence.map(Box::new)));
}

/// What the app asks of the Discord thread.
enum Update {
    Show(Option<Box<Presence>>),
    Listen,
}

/// Hands `update` to the Discord thread, starting it for the first one.
fn tell(update: Update) {
    static SENDER: OnceLock<mpsc::UnboundedSender<Update>> = OnceLock::new();
    let Some(application) = APPLICATION_ID else {
        return;
    };
    let sender = SENDER.get_or_init(|| {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _ = std::thread::Builder::new()
            .name("discord".into())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(run(application, &mut rx, connect, deliver)),
                    Err(error) => log::warn!("no Discord status: {error}"),
                }
            });
        tx
    });
    let _ = sender.send(update);
}

/// A connection to Discord, which reads and writes at the same time. Tests put
/// their own Discord behind it.
trait Pipe: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Pipe for T {}

#[cfg(windows)]
type Socket = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Socket = tokio::net::UnixStream;

#[cfg(windows)]
fn open(path: &str) -> io::Result<Socket> {
    tokio::net::windows::named_pipe::ClientOptions::new().open(path)
}

#[cfg(unix)]
fn open(path: &str) -> io::Result<Socket> {
    let socket = std::os::unix::net::UnixStream::connect(path)?;
    socket.set_nonblocking(true)?;
    Socket::from_std(socket)
}

fn connect() -> Option<Socket> {
    for index in 0..10 {
        #[cfg(windows)]
        if let Ok(pipe) = open(&format!(r"\\.\pipe\discord-ipc-{index}")) {
            return Some(pipe);
        }
        #[cfg(unix)]
        {
            let base = std::env::var("XDG_RUNTIME_DIR")
                .or_else(|_| std::env::var("TMPDIR"))
                .unwrap_or_else(|_| "/tmp".into());
            for folder in ["", "app/com.discordapp.Discord/", "snap.discord/"] {
                if let Ok(socket) = open(&format!("{base}/{folder}discord-ipc-{index}")) {
                    return Some(socket);
                }
            }
        }
    }
    None
}

// The kinds of frame.
const HANDSHAKE: u32 = 0;
const MESSAGE: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// A frame: its opcode and length, little-endian, then the JSON.
fn frame(opcode: u32, body: &serde_json::Value) -> Vec<u8> {
    packet(opcode, body.to_string().as_bytes())
}

fn packet(opcode: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + body.len());
    bytes.extend_from_slice(&opcode.to_le_bytes());
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// Takes the first frame out of `inbox` once all of it has arrived.
fn take_frame(inbox: &mut Vec<u8>) -> io::Result<Option<(u32, Vec<u8>)>> {
    let Some((header, rest)) = inbox.split_first_chunk::<8>() else {
        return Ok(None);
    };
    let [a, b, c, d, e, f, g, h] = *header;
    let length = u32::from_le_bytes([e, f, g, h]) as usize;
    if length > 1 << 20 {
        return Err(io::Error::other("a frame from Discord is too long"));
    }
    let Some(body) = rest.get(..length) else {
        return Ok(None);
    };
    let body = body.to_vec();
    inbox.drain(..8 + length);
    Ok(Some((u32::from_le_bytes([a, b, c, d]), body)))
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
    if let Some(party) = &presence.party {
        let size = party.size.max(1);
        activity["party"] = serde_json::json!({
            "id": party.id,
            "size": [size, party.most.max(size)],
            // 1 is public: "Join" instead of "Ask to Join".
            "privacy": 1,
        });
        // Discord wants no secret while nobody else fits.
        if size < party.most && is_code(&party.code) {
            activity["secrets"] = serde_json::json!({ "join": format!("{SECRET}{}", party.code) });
        }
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

/// How long until Discord is looked for again.
const RETRY: Duration = Duration::from_secs(20);
/// How long Discord may take to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// What the app asked for so far, kept while Discord is closed.
#[derive(Default)]
struct Wanted {
    /// The status, once the app has set or cleared one.
    status: Option<Option<Box<Presence>>>,
    /// Whether to hear about "Join".
    joins: bool,
}

impl Wanted {
    /// Takes `update` and all that came after it, so only the newest of
    /// several quick changes is sent. Returns whether the status changed.
    fn take(&mut self, update: Update, updates: &mut mpsc::UnboundedReceiver<Update>) -> bool {
        let mut changed = false;
        let mut next = Some(update);
        while let Some(update) = next {
            match update {
                Update::Show(presence) => {
                    self.status = Some(presence);
                    changed = true;
                }
                Update::Listen => self.joins = true,
            }
            next = updates.try_recv().ok();
        }
        changed
    }
}

/// An open connection, with what has arrived but isn't a whole frame yet.
struct Link<P> {
    pipe: P,
    inbox: Vec<u8>,
    nonce: u64,
}

impl<P: Pipe> Link<P> {
    async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        timeout(PATIENCE, self.pipe.write_all(bytes)).await?
    }

    /// Sends a command and returns the nonce its reply will carry.
    async fn command(&mut self, mut body: serde_json::Value) -> io::Result<String> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        body["nonce"] = nonce.clone().into();
        self.write(&frame(MESSAGE, &body)).await?;
        Ok(nonce)
    }

    /// The next frame. Dropping this halfway loses nothing.
    async fn read(&mut self) -> io::Result<(u32, Vec<u8>)> {
        loop {
            if let Some(frame) = take_frame(&mut self.inbox)? {
                return Ok(frame);
            }
            if self.pipe.read_buf(&mut self.inbox).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    /// Answers a ping, and returns the message in any other frame.
    async fn handle(&mut self, opcode: u32, body: &[u8]) -> io::Result<Option<serde_json::Value>> {
        match opcode {
            MESSAGE => Ok(Some(serde_json::from_slice(body)?)),
            PING => {
                self.write(&packet(PONG, body)).await?;
                Ok(None)
            }
            CLOSE => Err(io::ErrorKind::ConnectionAborted.into()),
            _ => Ok(None),
        }
    }

    /// Introduces the application and waits until Discord is ready.
    async fn greet(&mut self, application: &str) -> io::Result<()> {
        let hello = serde_json::json!({ "v": 1, "client_id": application });
        self.write(&frame(HANDSHAKE, &hello)).await?;
        loop {
            let (opcode, body) = self.read().await?;
            if let Some(message) = self.handle(opcode, &body).await?
                && message["evt"] == "READY"
            {
                return Ok(());
            }
        }
    }
}

/// Keeps the status up to date for as long as the app runs, connecting again
/// whenever Discord comes back.
async fn run<P: Pipe>(
    application: &str,
    updates: &mut mpsc::UnboundedReceiver<Update>,
    mut connect: impl FnMut() -> Option<P>,
    joined: impl Fn(&str),
) {
    let mut wanted = Wanted::default();
    loop {
        match timeout(RETRY, updates.recv()).await {
            Ok(Some(update)) => {
                wanted.take(update, updates);
            }
            Ok(None) => return,
            Err(_) => {}
        }
        if let Some(pipe) = connect()
            && let Err(error) = talk(pipe, application, &mut wanted, updates, &joined).await
        {
            // Discord closed; it is looked for again later.
            log::debug!("the connection to Discord ended: {error}");
        }
    }
}

/// A status Discord hasn't answered yet.
struct Pending {
    nonce: String,
    party: bool,
    until: Instant,
}

/// One connection, from the greeting until Discord closes it or the app ends.
async fn talk<P: Pipe>(
    pipe: P,
    application: &str,
    wanted: &mut Wanted,
    updates: &mut mpsc::UnboundedReceiver<Update>,
    joined: &impl Fn(&str),
) -> io::Result<()> {
    let mut link = Link {
        pipe,
        inbox: Vec::new(),
        nonce: 0,
    };
    timeout(PATIENCE, link.greet(application)).await??;
    let mut subscribed = false;
    let mut changed = true;
    let mut refused = false;
    let mut pending: Option<Pending> = None;
    loop {
        if wanted.joins && !subscribed {
            subscribed = true;
            // Not waited for: some stand-ins for Discord never answer it.
            link.command(serde_json::json!({ "cmd": "SUBSCRIBE", "evt": "ACTIVITY_JOIN" }))
                .await?;
        }
        if changed
            && pending.is_none()
            && let Some(status) = &wanted.status
        {
            changed = false;
            let mut presence = status.as_deref().cloned();
            if refused && let Some(presence) = &mut presence {
                presence.party = None;
            }
            let body = serde_json::json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": presence.as_ref().map(activity),
                },
            });
            pending = Some(Pending {
                nonce: link.command(body).await?,
                party: presence.is_some_and(|presence| presence.party.is_some()),
                until: Instant::now() + PATIENCE,
            });
        }
        let until = pending.as_ref().map(|pending| pending.until);
        tokio::select! {
            // Newer changes first, so an outdated one isn't sent.
            biased;
            update = updates.recv() => {
                let Some(update) = update else {
                    return Ok(());
                };
                if wanted.take(update, updates) {
                    changed = true;
                    refused = false;
                }
            }
            frame = link.read() => {
                let (opcode, body) = frame?;
                let Some(message) = link.handle(opcode, &body).await? else {
                    continue;
                };
                if message["cmd"] == "DISPATCH" {
                    if message["evt"] == "ACTIVITY_JOIN"
                        && let Some(secret) = message["data"]["secret"].as_str()
                    {
                        joined(secret);
                    }
                    continue;
                }
                let failed = message["evt"] == "ERROR";
                if failed {
                    // Only the number: the text may repeat the code of a Jam.
                    log::warn!("Discord refused a command: error {}", message["data"]["code"]);
                }
                if let Some(answered) =
                    pending.take_if(|pending| message["nonce"] == pending.nonce.as_str())
                    && failed
                    && answered.party
                {
                    // The song still shows, without the button.
                    refused = true;
                    changed = true;
                }
            }
            () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                pending = None;
            }
        }
    }
}

/// The registry values that let Discord start `exe` for `application`: the
/// key under the current user, the name of the value and its text.
#[cfg(any(windows, test))]
fn registration(application: &str, exe: &str) -> [(String, &'static str, String); 4] {
    let key = format!(r"Software\Classes\discord-{application}");
    [
        (
            key.clone(),
            "",
            format!("URL:Run game {application} protocol"),
        ),
        (key.clone(), "URL Protocol", String::new()),
        (format!(r"{key}\DefaultIcon"), "", exe.into()),
        // Without the address it is opened with: the code comes over the
        // socket, so nothing from outside reaches the command line.
        (
            format!(r"{key}\shell\open\command"),
            "",
            format!("\"{exe}\""),
        ),
    ]
}

/// Lets Discord start Spotimir when "Join" is pressed while it is closed, by
/// registering this executable for the current user. Values that are already
/// right are left alone, so it can run at every start. Only does something on
/// Windows.
pub fn register() {
    #[cfg(windows)]
    if let Some(application) = APPLICATION_ID
        && let Ok(exe) = std::env::current_exe()
        && let Some(exe) = exe.to_str()
    {
        for (key, name, text) in registration(application, exe) {
            if let Err(error) = write_registry(&key, name, &text) {
                log::warn!("Discord can't start Spotimir: {error}");
                return;
            }
        }
    }
}

/// Sets a text value under the current user, unless it is already that.
#[cfg(windows)]
fn write_registry(key: &str, name: &str, text: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
    };
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, name, text) = (wide(key), wide(name), wide(text));
    let bytes = (text.len() * 2) as u32;
    let mut found = vec![0u16; text.len()];
    let mut size = bytes;
    // SAFETY: the names end in a zero, and `size` is the length of `found`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            found.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status == 0 && size == bytes && found == text {
        return Ok(());
    }
    // SAFETY: the names end in a zero, and `bytes` is the length of `text`
    // with its own zero. The key is created if it is missing.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            text.as_ptr().cast(),
            bytes,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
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

    fn song(party: Option<Party>) -> Presence {
        Presence {
            title: "Rosewood".into(),
            artists: "Bonobo".into(),
            album: "Fragments".into(),
            art: Some("https://i.scdn.co/image/x".into()),
            span: Some((100, 280)),
            party,
        }
    }

    #[test]
    fn the_activity_says_listening_with_the_song() {
        let value = activity(&song(None));
        assert_eq!(value["type"], 2);
        assert_eq!(value["details"], "Rosewood");
        assert_eq!(value["state"], "by Bonobo");
        assert_eq!(value["timestamps"]["end"], 280_000);
        assert_eq!(value["assets"]["large_image"], "https://i.scdn.co/image/x");
        assert_eq!(clip("x"), "x ");
        // Outside a Jam nothing about one is sent.
        assert_eq!(value.get("party"), None);
        assert_eq!(value.get("secrets"), None);
    }

    #[test]
    fn a_jam_adds_a_party_and_its_secret() {
        let party = Party::new("AB12CD34", 2, 8);
        let value = activity(&song(Some(party.clone())));
        assert_eq!(value["type"], 2);
        assert_eq!(value["party"]["id"], party.id);
        assert_eq!(value["party"]["size"], serde_json::json!([2, 8]));
        assert_eq!(value["party"]["privacy"], 1);
        assert_eq!(value["secrets"]["join"], "spotimir-jam:AB12CD34");
        // Discord takes secrets and buttons only apart.
        assert_eq!(value.get("buttons"), None);
    }

    #[test]
    fn a_full_jam_or_a_bad_code_has_no_secret() {
        let full = activity(&song(Some(Party::new("AB12CD34", 8, 8))));
        assert_eq!(full["party"]["size"], serde_json::json!([8, 8]));
        assert_eq!(full.get("secrets"), None);
        let odd = activity(&song(Some(Party::new("AB12CD34", 0, 0))));
        assert_eq!(odd["party"]["size"], serde_json::json!([1, 1]));
        let bad = activity(&song(Some(Party::new("nope", 1, 8))));
        assert_eq!(bad.get("secrets"), None);
    }

    #[test]
    fn a_party_id_is_the_same_for_everyone_and_hides_the_code() {
        let id = Party::new("AB12CD34", 1, 8).id;
        assert_ne!(id, Party::new("AB12CD35", 1, 8).id);
        assert_eq!(id, Party::new("AB12CD34", 5, 9).id);
        assert_eq!(id.len(), 32);
        assert!(!id.contains("AB12CD34"));
    }

    #[test]
    fn only_an_exact_secret_is_a_code() {
        assert_eq!(code_in("spotimir-jam:AB12CD34"), Some("AB12CD34"));
        for bad in [
            "",
            "AB12CD34",
            "spotimir-jam:",
            "spotimir-jam:AB12CD3",
            "spotimir-jam:AB12CD345",
            "spotimir-jam:ab12cd34",
            "spotimir-jam:AB12CD3/",
            "spotimir-jam:AB12CD34 ",
            "spotimir-jam:AB12CD34\n",
            "spotimir-jam:ÀÀÀÀ",
            "Spotimir-Jam:AB12CD34",
            " spotimir-jam:AB12CD34",
        ] {
            assert_eq!(code_in(bad), None, "{bad:?}");
        }
    }

    /// The only test that uses the shared slot.
    #[test]
    fn a_join_is_kept_once_and_wakes_the_app() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let woken = Arc::new(AtomicU32::new(0));
        let count = woken.clone();
        // Set directly, as `on_join` would connect to the real Discord.
        *WAKE.lock().unwrap() = Some(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        deliver("https://example.com");
        assert_eq!(joined(), None);
        assert_eq!(woken.load(Ordering::SeqCst), 0);
        deliver("spotimir-jam:AB12CD34");
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(joined().as_deref(), Some("AB12CD34"));
        assert_eq!(joined(), None);
    }

    #[test]
    fn frames_are_taken_whole() {
        let mut inbox = packet(PING, b"hi");
        inbox.extend(packet(MESSAGE, b"{}"));
        let last = inbox.pop().unwrap();
        assert_eq!(take_frame(&mut inbox).unwrap(), Some((3, b"hi".to_vec())));
        assert_eq!(take_frame(&mut inbox).unwrap(), None);
        inbox.push(last);
        assert_eq!(take_frame(&mut inbox).unwrap(), Some((1, b"{}".to_vec())));
        assert!(inbox.is_empty());
        let mut long = vec![1, 0, 0, 0, 255, 255, 255, 255];
        assert!(take_frame(&mut long).is_err());
    }

    #[test]
    fn the_registration_starts_this_app_without_arguments() {
        let values = registration("42", r"C:\My Apps\spotimir.exe");
        assert_eq!(values[0].0, r"Software\Classes\discord-42");
        assert_eq!((values[1].1, values[1].2.as_str()), ("URL Protocol", ""));
        assert_eq!(
            values[3].0,
            r"Software\Classes\discord-42\shell\open\command"
        );
        assert_eq!(values[3].2, r#""C:\My Apps\spotimir.exe""#);
    }

    /// A made-up Discord at the other end of a connection.
    struct Fake<P>(P);

    impl<P: Pipe> Fake<P> {
        async fn frame(&mut self) -> (u32, serde_json::Value) {
            let mut header = [0u8; 8];
            self.0.read_exact(&mut header).await.unwrap();
            let opcode = u32::from_le_bytes(header[..4].try_into().unwrap());
            let length = u32::from_le_bytes(header[4..].try_into().unwrap());
            let mut body = vec![0u8; length as usize];
            self.0.read_exact(&mut body).await.unwrap();
            (opcode, serde_json::from_slice(&body).unwrap())
        }

        async fn send(&mut self, opcode: u32, body: serde_json::Value) {
            self.0.write_all(&frame(opcode, &body)).await.unwrap();
        }

        async fn greet(&mut self) {
            let (opcode, hello) = self.frame().await;
            assert_eq!(opcode, HANDSHAKE);
            assert_eq!(hello, serde_json::json!({ "v": 1, "client_id": "42" }));
            let ready = serde_json::json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} });
            self.send(MESSAGE, ready).await;
        }

        async fn command(&mut self, name: &str) -> serde_json::Value {
            let (opcode, body) = self.frame().await;
            assert_eq!((opcode, &body["cmd"]), (MESSAGE, &name.into()));
            body
        }

        async fn reply(&mut self, to: &serde_json::Value) {
            let reply = serde_json::json!({ "cmd": to["cmd"], "nonce": to["nonce"], "evt": null });
            self.send(MESSAGE, reply).await;
        }

        async fn join(&mut self, secret: &str) {
            let join = serde_json::json!({
                "cmd": "DISPATCH", "evt": "ACTIVITY_JOIN", "data": { "secret": secret },
            });
            self.send(MESSAGE, join).await;
        }

        /// Nothing more arrives for `seconds`.
        async fn quiet(&mut self, seconds: u64) {
            let mut byte = [0u8];
            let read = self.0.read(&mut byte);
            assert!(timeout(Duration::from_secs(seconds), read).await.is_err());
        }
    }

    type Pipes = mpsc::UnboundedSender<tokio::io::DuplexStream>;
    type Joins = mpsc::UnboundedReceiver<String>;

    /// Runs the client against connections the test hands it, one for each
    /// time it looks for Discord.
    fn client() -> (mpsc::UnboundedSender<Update>, Pipes, Joins) {
        let (tell, mut updates) = mpsc::unbounded_channel();
        let (pipes, mut waiting) = mpsc::unbounded_channel();
        let (heard, joins) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            run(
                "42",
                &mut updates,
                || waiting.try_recv().ok(),
                move |secret| heard.send(secret.into()).unwrap(),
            )
            .await;
        });
        (tell, pipes, joins)
    }

    fn discord(pipes: &Pipes) -> Fake<tokio::io::DuplexStream> {
        // Small, so that long frames arrive in pieces.
        let (ours, theirs) = tokio::io::duplex(64);
        pipes.send(theirs).unwrap();
        Fake(ours)
    }

    fn status(party: Option<Party>) -> Update {
        Update::Show(Some(Box::new(song(party))))
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_jam_only_the_status_is_sent() {
        let (tell, pipes, _joins) = client();
        let mut fake = discord(&pipes);
        tell.send(status(None)).unwrap();
        fake.greet().await;
        let set = fake.command("SET_ACTIVITY").await;
        assert_eq!(set["args"]["activity"], activity(&song(None)));
        assert_eq!(set["args"]["pid"], std::process::id());
        fake.reply(&set).await;
        fake.quiet(300).await;
        tell.send(Update::Show(None)).unwrap();
        let clear = fake.command("SET_ACTIVITY").await;
        assert_eq!(clear["args"]["activity"], serde_json::Value::Null);
        assert_ne!(clear["nonce"], set["nonce"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_join_is_heard_without_a_status() {
        let (tell, pipes, mut joins) = client();
        let mut fake = discord(&pipes);
        tell.send(Update::Listen).unwrap();
        fake.greet().await;
        let subscribe = fake.command("SUBSCRIBE").await;
        assert_eq!(subscribe["evt"], "ACTIVITY_JOIN");
        // Never answered, which must not hold anything up.
        fake.quiet(300).await;
        let before = Instant::now();
        fake.join("spotimir-jam:AB12CD34").await;
        assert_eq!(joins.recv().await.as_deref(), Some("spotimir-jam:AB12CD34"));
        assert_eq!(before.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a_join_and_a_ping_come_between_a_command_and_its_reply() {
        let (tell, pipes, mut joins) = client();
        let mut fake = discord(&pipes);
        tell.send(Update::Listen).unwrap();
        tell.send(status(Some(Party::new("AB12CD34", 1, 8))))
            .unwrap();
        fake.greet().await;
        let subscribe = fake.command("SUBSCRIBE").await;
        let first = fake.command("SET_ACTIVITY").await;
        assert!(first["args"]["activity"]["secrets"]["join"].is_string());
        fake.join("spotimir-jam:ZZ99ZZ99").await;
        assert!(joins.recv().await.is_some());
        fake.send(PING, serde_json::json!({ "at": 7 })).await;
        assert_eq!(fake.frame().await, (PONG, serde_json::json!({ "at": 7 })));
        // Changes wait for the reply to the status, not to anything else.
        tell.send(Update::Show(None)).unwrap();
        fake.reply(&subscribe).await;
        fake.quiet(1).await;
        tell.send(status(None)).unwrap();
        fake.reply(&first).await;
        let second = fake.command("SET_ACTIVITY").await;
        assert_eq!(second["args"]["activity"], activity(&song(None)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_party_leaves_the_song() {
        let (tell, pipes, _joins) = client();
        let mut fake = discord(&pipes);
        tell.send(status(Some(Party::new("AB12CD34", 1, 8))))
            .unwrap();
        fake.greet().await;
        for expected in [true, false] {
            let set = fake.command("SET_ACTIVITY").await;
            assert_eq!(set["args"]["activity"]["party"].is_object(), expected);
            let error = serde_json::json!({
                "cmd": "SET_ACTIVITY", "evt": "ERROR", "nonce": set["nonce"],
                "data": { "code": 4000, "message": "no" },
            });
            fake.send(MESSAGE, error).await;
        }
        fake.quiet(300).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_reply_does_not_hold_up_the_next_song() {
        let (tell, pipes, _joins) = client();
        let mut fake = discord(&pipes);
        tell.send(status(None)).unwrap();
        fake.greet().await;
        fake.command("SET_ACTIVITY").await;
        tell.send(Update::Show(None)).unwrap();
        fake.quiet(9).await;
        fake.command("SET_ACTIVITY").await;
    }

    #[tokio::test(start_paused = true)]
    async fn discord_coming_back_gets_everything_again() {
        let (tell, pipes, mut joins) = client();
        let mut fake = discord(&pipes);
        tell.send(Update::Listen).unwrap();
        tell.send(status(None)).unwrap();
        for closes in [true, false, false] {
            fake.greet().await;
            fake.command("SUBSCRIBE").await;
            let set = fake.command("SET_ACTIVITY").await;
            assert_eq!(set["args"]["activity"]["details"], "Rosewood");
            fake.join("spotimir-jam:AB12CD34").await;
            assert!(joins.recv().await.is_some());
            // Either said, or just gone.
            if closes {
                fake.send(CLOSE, serde_json::json!({ "code": 1000 })).await;
            }
            fake = discord(&pipes);
        }
    }

    /// Reads and writes at once on the real kind of connection, under a name
    /// that isn't Discord's.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_real_pipe_reads_while_it_writes() {
        use tokio::net::windows::named_pipe::ServerOptions;
        let path = format!(r"\\.\pipe\spotimir-test-{}", std::process::id());
        assert!(open(&path).is_err());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&path)
            .unwrap();
        talk_over(&path, async {
            server.connect().await.unwrap();
            server
        })
        .await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_real_socket_reads_while_it_writes() {
        let path = std::env::temp_dir().join(format!("spotimir-test-{}", std::process::id()));
        let path = path.to_str().unwrap();
        let _ = std::fs::remove_file(path);
        let server = tokio::net::UnixListener::bind(path).unwrap();
        talk_over(path, async { server.accept().await.unwrap().0 }).await;
        let _ = std::fs::remove_file(path);
    }

    async fn talk_over<P: Pipe>(path: &str, accept: impl Future<Output = P>) {
        let (tell, mut updates) = mpsc::unbounded_channel();
        let (heard, mut joins) = mpsc::unbounded_channel::<String>();
        let path = path.to_string();
        let client = tokio::spawn(async move {
            run(
                "42",
                &mut updates,
                || open(&path).ok(),
                move |secret| heard.send(secret.into()).unwrap(),
            )
            .await;
        });
        tell.send(Update::Listen).unwrap();
        let test = async {
            let mut fake = Fake(accept.await);
            fake.greet().await;
            fake.command("SUBSCRIBE").await;
            for round in 0..20 {
                // The client is waiting to read while this makes it write.
                tell.send(status(None)).unwrap();
                let set = fake.command("SET_ACTIVITY").await;
                fake.join(&format!("spotimir-jam:AB12CD{round:02}")).await;
                assert!(joins.recv().await.is_some());
                fake.reply(&set).await;
            }
        };
        timeout(Duration::from_secs(10), test).await.unwrap();
        client.abort();
    }
}
