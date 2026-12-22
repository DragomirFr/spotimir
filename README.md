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
- Four more player bar visualizers: mirrored bars, blocks, hills and dots.
- **Lyrics timing:** the minus and plus in the lyrics views move a song's
  lyrics when they run early or late, and Spotimir remembers it per song.
- **Your own themes and font** in Settings > Appearance: pick six colours in
  the theme editor and use any installed font. A theme is a small file; drop
  a friend's on the window to use it.
- **Screensaver** in Spotimir extras (Windows): the cover, a clock and the
  visualizer, full screen, when nobody touches the computer for a while.
- Updates come from this repository's releases, signed with Spotimir's own
  key. `packaging/windows/release.py` makes them.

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
