<p align="center">
  <img src="packaging/icons/spotimir.svg" alt="Spotimir logo" width="88" height="88">
</p>

<h1 align="center">Spotimir</h1>

Spotimir is a native Spotify client for Windows, macOS and Linux, written in
Rust. It has no browser engine.

It is a fork of [Spotifast](https://github.com/crmne/spotifast) 0.18.0 by
Carmine Paolino, and is not affiliated with Spotifast or Spotify. The
Spotify name and logo are trademarks of Spotify AB.

**Playback needs Spotify Premium.** Free accounts can browse and search.

## What differs from Spotifast

- Its own name and logo, with an interface restyled to match it.
- Colour emoji Windows lacks, such as country flags, from a bundled font.
- **Settings > Appearance:** an accent colour of your choice (or Windows'
  own) and a pure black background for OLED screens.
- **Settings > Spotimir extras:** the playing song's blurred cover behind
  every page, shortcuts that work in other apps (Ctrl+Alt+Space play or
  pause, Ctrl+Alt+arrows for next, previous and volume, Ctrl+Alt+L like),
  an alarm that starts a playlist, and Discord status and Last.fm
  scrobbling once their keys are set in `src/discord.rs` and
  `src/lastfm.rs`.
- **Your stats** in the sidebar: top songs, artists and albums and minutes
  listened for the last week, month, year or all time, counted on this
  computer.
- **Playlist tools** in a playlist's menu: make a copy, a sorted copy, copy
  every song into another playlist, or remove duplicates.
- **Save share picture** in a song's menu: its cover, title and the logo,
  saved to Pictures\Spotimir.
- A **Translate** button in the lyrics panel, which opens Google Translate.
- Its own settings, cache, saved sign-in and installer identity, so both apps
  can be installed side by side.
- **Desktop lyrics** in Spotimir extras: the sung line in a see-through window
  over your other apps.
- Twelve more player bar visualizers, from mirrored bars and neon lines to a
  piano, rain and a city skyline, in the cover's colours or ones you pick.
- **Pulse** (press G): a visualizer that finds the song's beat, tempo and drops
  and moves with them. Fourteen scenes drawn on the graphics card change on the
  first beat of a bar. It can also play behind the app, behind full screen
  lyrics or as the screensaver. It follows music that plays on this computer.
- **MilkDrop on the beat:** its presets hear each kick harder, the picture jumps
  with it, and presets change on a bar or a drop. How strongly is a setting.
- **Thirty ready-made themes** and more to make your own: round or square
  corners, your own picture behind see-through panels, which player bar buttons
  show, what Home says and more, in Settings > Make it yours.
- **Lyrics timing:** the minus and plus in the lyrics views move a song's
  lyrics when they run early or late, and Spotimir remembers it per song.
- **Your own themes and font** in Settings > Appearance: pick six colours in
  the theme editor and use any installed font. A theme is a small file; drop
  a friend's on the window to use it.
- **Screensaver** in Spotimir extras (Windows): the cover, a clock and the
  visualizer, full screen, when nobody touches the computer for a while.
- **Jam:** start one, send friends the link or the code, and everybody hears the same song
  at the same moment, each from their own Spotimir and Premium account. Play
  a playlist or an album together, or add songs to a shared queue, vote them
  up, vote to skip, react, chat, and pass the host's controls on. With Discord status on, friends can join from there.
- **Friends:** keep the people you listen with, by friend code or from a Jam.
  See who is here, and ask them into a Jam or join theirs with one click.
- **Listen along** beside a friend in Listening activity plays what they play.
  It is closest when they let others listen along in Spotimir extras (off
  until switched on); otherwise it follows Spotify's own listening activity,
  some seconds behind.
- Updates come from this repository's releases, signed with Spotimir's own
  key. `packaging/windows/release.py` makes them.

## What Jam and Listen along share

Both go through a Firebase Realtime Database that belongs to this project.
Nothing is sent until you start or join a Jam, add a friend, listen along to
somebody, or let others listen along to you. No Spotify sign-in, password or email is ever
sent, and no audio.

- **In a Jam:** the name you chose, the songs played and queued, votes,
  reactions and the last messages of the chat. Anybody who joins with the link or code can see them. A Jam is deleted
  when it ends, or can be a day after its host was last seen if it was cut off.
  A Jam's link opens a page on dragomir.xyz that hands the code to Spotimir;
  the code stays in the browser and isn't sent to the site.
- **With friends:** the name you chose, your list of friends (which only you
  can read), and requests and invitations until they are answered. While
  Spotimir is open your friends see that, and the Jam you are in unless it is
  locked; a switch under the list of friends turns that off.
- **When others may listen along to you:** the song you play and its position,
  under a scrambled form of your Spotify user name. Anybody who knows that
  user name can follow it, so switch it on only if you don't mind that.
- **When you listen along to somebody:** your name, which only they can read.
- **Any of these:** Firebase itself sees your IP address and a random number
  that stands for this copy of Spotimir. The project's owner can read all of
  the database.

Nothing proves to the database whose Spotify account is whose, so somebody
could share music in another person's name. Spotimir stops following it when
Spotify shows that friend playing something else.

Forks need their own project: make one, deploy `firebase/` to it, and put its
address and web key in `src/jam/mod.rs`.

## Build

To try a change, `cargo build --profile fast` rebuilds much sooner than
`--release`, for a slightly slower app.

You need Rust (the version in `rust-toolchain.toml` installs itself through
rustup) and a C++ compiler. On Windows, from a folder with a short path:

```powershell
cargo build --release --locked --no-default-features --features soloist-native-audio
```

To include the MilkDrop visualiser, also install CMake, LLVM and GLEW
(`vcpkg install glew:x64-windows-static`, with `VCPKG_INSTALLATION_ROOT` set to
the vcpkg folder), then run:

```powershell
cargo build --release --locked
```

The program is written to `target/release/spotimir.exe`.

To look around with sample data and no account:

```powershell
cargo run --features demo -- --demo
```

After changing the logo in `packaging/icons/spotimir.svg`, run `cargo run --example app_icons`
to write the Windows and macOS icon files again.

## Documentation

The GitHub Actions workflows are not included. `docs/`, `.github/`, `CONTRIBUTING.md`, `AGENTS.md`, `PACKAGING.md` and the
past release notes are Spotifast's, unchanged apart from the website's domain
file. They describe the same features under the old name. The package
definitions in `packaging/` are renamed but have not been published or tested.

## License

[MIT](LICENSE). Copyright (c) 2026 Carmine Paolino.
