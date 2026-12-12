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
- Its own settings, cache, saved sign-in and installer identity, so both apps
  can be installed side by side.
- No updater. Spotifast's releases would replace this app, so checking for
  updates is off until `REPOSITORY` is set in `src/updates.rs`.

## Build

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
