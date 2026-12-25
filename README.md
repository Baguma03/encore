# Encore

Encore is a fullscreen now-playing display for Linux. It follows [MPD](https://www.musicpd.org) or any MPRIS player (Spotify, Firefox, VLC, mpv, Rhythmbox...) and shows the current song with its album art, colours drawn from the cover or the artist image behind it, time-synced lyrics and five layouts, plus a lyrics manager and lyric clip export. It displays and controls playback (play/pause, seek, previous/next, volume); it is not a full player or MPD client.

## Screenshots
| Encore Classic                                                                                       | Classic                                                                                               | Vibrant                                                                          |
| ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| ![Encore Classic layout with synced lyrics and the Up next card](docs/images/encore-classic.png)     | ![Classic layout with synced lyrics](docs/images/classic.png)                                         | ![Vibrant layout with synced lyrics](docs/images/vibrant.png)                    |
| ![Encore Classic layout over an artist background](docs/images/encore-classic-artist-background.png) | ![Classic layout over an artist background with the clock](docs/images/classic-artist-background.png) | ![Classic layout with the date and clock overlay](docs/images/classic-clock.png) |

## Features
- [Layouts](docs/layouts.md): Encore Classic, Classic, Vibrant, Blend and Handwritten, with a moving album-art backdrop and an "Up next" card
- [Album colours](docs/layouts.md#album-colours) for text, icons and bars, drawn from the cover, or from the artist image when it is the background
- A switchable [display font](docs/layouts.md#display-font) for titles, lyrics and the clock: the bundled Figtree, any installed font or a font file
- Time-synced [lyrics](docs/lyrics.md) from local files, a cache, LRCLIB or KuGou
- [Genius notes](docs/genius.md) beside the handwritten lyrics: the song's About text and annotations, with your own Genius access token
- The name of [whoever sings](docs/lyrics.md#performers) each part signed under the handwritten lyrics, from lyrics pasted from Genius
- A [lyrics manager](docs/lyrics.md#lyrics-manager) for searching, importing, editing and re-timing lyrics, with a tap-to-sync view
- [Lyric clip export](docs/export.md) as share-ready MP4s in 16:9, 9:16 and 1:1
- [Artist background images](docs/artist-backgrounds.md) from a local folder, TheAudioDB or Deezer
- Works with [MPD or any MPRIS player](docs/players.md), switching between them as they come and go and reconnecting automatically
- Native Wayland and X11 windows that rescale to any size
- [Configuration file and environment variables](docs/configuration.md)

## Installation

### Linux Mint, Ubuntu and Debian
1. Download the `.deb` file (`encore_<version>_amd64.deb`) from the [latest release](https://github.com/Baguma03/encore/releases/latest).
2. Double-click the downloaded file to open it in the package installer, then click **Install**.
3. Start Encore from the applications menu.

MPRIS players such as Spotify, Firefox and VLC work with no further setup. MPD users also install `mpc` (`sudo apt install mpc`), which fetches MPD's album art. To remove Encore, uninstall the `encore` package from the package manager, or run `sudo apt remove encore`.

### Other distributions
Download `encore-<version>-x86_64-linux.tar.gz` from the [latest release](https://github.com/Baguma03/encore/releases/latest), unpack it and run the install script:
```
tar -xzf encore-<version>-x86_64-linux.tar.gz
cd encore-<version>-x86_64-linux
./install.sh
```
The script installs the binary to `~/.local/bin/encore`, a desktop entry to `~/.local/share/applications/encore.desktop` and the app icon to `~/.local/share/icons/hicolor/`, without root access. `./install.sh --uninstall` removes all three. Each release also lists a `SHA256SUMS` file for checking the downloads (`sha256sum -c --ignore-missing SHA256SUMS`).

An AUR package is planned.

### Requirements
- Linux, on Wayland or X11, with a GPU driver that provides Vulkan or OpenGL (rendering uses wgpu). Vulkan is used when the graphics chip offers it, OpenGL otherwise; [`WGPU_BACKEND`](docs/configuration.md#graphics-backend) picks one.
- For the prebuilt `.deb` and tarball: x86_64 and glibc 2.35 or newer (Ubuntu 22.04, Linux Mint 21, Debian 12 or newer).
- A playback source: an MPD server, or any MPRIS-capable player. MPRIS needs a D-Bus session bus, which desktop sessions provide. MPD needs `mpc`, which fetches its album art.
- Rust and `cargo`, only to build from source. [rustup](https://rustup.rs) installs them.
- Optionally `ffmpeg` with libx264 and aac, for [exporting lyric clips](docs/export.md).

| Distribution  | MPD and `mpc` (MPD only)           | `ffmpeg` (optional)                                                            |
| ------------- | ---------------------------------- | ------------------------------------------------------------------------------ |
| Arch          | `sudo pacman -S mpd mpc`           | `sudo pacman -S ffmpeg`                                                        |
| Debian/Ubuntu | `sudo apt install mpd mpc`         | `sudo apt install ffmpeg`                                                      |
| Fedora        | `sudo dnf install mpd mpc`         | `sudo dnf install ffmpeg` (from RPM Fusion, which provides the full codec set) |
| openSUSE      | `sudo zypper install mpd mpclient` | `sudo zypper install ffmpeg` (from Packman, which provides the full codec set) |

MPD itself is configured in [Players](docs/players.md#setting-up-mpd).

### Build from source
```
git clone https://github.com/Baguma03/encore
cd encore
cargo build --release
```
The binary is `target/release/encore`. Artist background images are downloaded automatically; images added by hand go in `~/.local/share/encore/artists/` (see [Artist backgrounds](docs/artist-backgrounds.md)). Local lyric files go in `~/.local/share/encore/lyrics/` (see [Lyrics](docs/lyrics.md)). To install the binary, run:
```
cargo install --path .
```

### Install with cargo
```
cargo install --git https://github.com/Baguma03/encore
```
The binary lands in `~/.cargo/bin`, which must be on `PATH`.

### Desktop entry
The `.deb` package and `install.sh` install a desktop entry and the app icon. For a build from source or `cargo install`, install both from the repository to start Encore from a desktop launcher such as GNOME's, KDE's or Cinnamon's:
```
install -Dm644 encore.desktop ~/.local/share/applications/encore.desktop
mkdir -p ~/.local/share/icons
cp -r assets/icon/hicolor ~/.local/share/icons/
touch ~/.local/share/icons/hicolor
```
`touch` makes running desktops notice the icon. The entry runs `encore`, so `~/.cargo/bin` must be on `PATH` (as it is after `cargo install` with a standard Rust setup).

The window's class (app id) is `encore`, for use in compositor window rules.

## Quick start
1. Start MPD (see [Players](docs/players.md#setting-up-mpd)) or any MPRIS player.
2. Run `encore`.

Encore starts fullscreen. `Esc` or `q` quits, `f` toggles fullscreen and `?` shows the keyboard shortcuts.

## Keyboard shortcuts
| Key                                   | Action                                                                                                 |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `f` / `F11`                           | Toggle fullscreen                                                                                      |
| `c`                                   | Toggle cursor visibility                                                                               |
| `d`                                   | Toggle debug window                                                                                    |
| `Space` (or click)                    | Play/pause                                                                                             |
| `←` / `→`                             | Seek 5 seconds back / forward within the song                                                          |
| `<` / `>` (`Shift`+`,` / `Shift`+`.`) | Previous / next track (`,` and `.` alone do nothing)                                                   |
| `l`                                   | Cycle layouts (Encore Classic → Classic → Vibrant → Blend → Handwritten)                               |
| `h`                                   | Cycle layouts backwards (Encore Classic → Handwritten → Blend → Vibrant → Classic)                     |
| `y`                                   | Toggle lyrics                                                                                          |
| `Shift`+`y`                           | Open/close the [lyrics manager](docs/lyrics.md#lyrics-manager)                                         |
| `t`                                   | Toggle date/clock overlay                                                                              |
| `b`                                   | Toggle the moving backdrop                                                                             |
| `a`                                   | Toggle the artist background for the current layout                                                    |
| `k`                                   | Toggle album colours                                                                                   |
| `u` / `Shift`+`u`                     | Cycle the [display font](docs/layouts.md#display-font) forwards / backwards through `display_fonts`    |
| `s`                                   | Toggle the previous/next buttons beside the Encore Classic layout's progress bar                       |
| `j`                                   | Cycle the lyric alignment in Encore Classic and Blend (left → centre → right → right column, left-aligned) |
| `o`                                   | Cycle the lyric flow in Encore Classic and Blend (classic → stacked → scrolling), or when Handwritten writes each line (ahead → highlight → live) |
| `e`                                   | Open/close the [lyric clip export panel](docs/export.md#the-panel)                                     |
| `[` / `]`                             | Mark the clip in-point / out-point at the current playback position                                    |
| `?`                                   | Show/hide the keyboard shortcuts overlay                                                               |
| `Esc` / `q`                           | Quit (`Esc` closes the shortcuts overlay first when it is open; `q` always quits)                      |

### The Shortcuts page
`?` opens the Shortcuts page: a drawn keyboard on which every key that Encore uses is a raised cap with an icon and a word for what it does. Point at a key and it lights up, and the line below says in full what it does, with `Shift` too. The groups below the keyboard (Playback, Display, Lyrics, Export and App) light up their keys while you point at them; a click keeps a group lit until the next click on it. Where the window is too narrow for words the keys have icons alone and the full list stands below them, and in a small window there is only the list. Press `?` again, press `Esc` or click outside the panels to close the window; that click does not toggle play/pause. Other keys keep working while the page is open. While the export panel or the lyrics manager is open, `?` does nothing.

## Documentation
- [Layouts and appearance](docs/layouts.md): the layouts, album colours, up next, moving backdrop and backgrounds
- [Configuration](docs/configuration.md): the configuration file and environment variables
- [Players](docs/players.md): MPD setup, MPRIS players, choosing a source and player, album art
- [Lyrics](docs/lyrics.md): lyric sources, online lookup, the lyrics manager and the sync view
- [Genius notes](docs/genius.md): the access token, what is shown, sent and kept
- [Exporting lyric clips](docs/export.md): formats, the export panel, quality and output
- [Artist backgrounds](docs/artist-backgrounds.md): artist images and artist name parsing
- [Releasing](docs/releasing.md): building and publishing the `.deb` and tarball release packages

## Contributing
Issues and pull requests are welcome.

## Licence
MIT — see [LICENSE](LICENSE). The bundled [Figtree](https://github.com/erikdkennedy/figtree), [Lexend Deca](https://github.com/googlefonts/lexend), [Caveat](https://github.com/googlefonts/caveat) and [Crimson Pro](https://github.com/Fonthausen/CrimsonPro) fonts are licensed under the SIL Open Font License 1.1 — see [assets/font/OFL-Figtree.txt](assets/font/OFL-Figtree.txt), [assets/font/OFL-LexendDeca.txt](assets/font/OFL-LexendDeca.txt), [assets/font/OFL-Caveat.txt](assets/font/OFL-Caveat.txt) and [assets/font/OFL-CrimsonPro.txt](assets/font/OFL-CrimsonPro.txt). The icons of the interface are licensed under CC BY 4.0 — see [Credits](#credits).

## Credits
Encore began as a fork of mpd-display-rs by Allison Linhart, original repository has since been taken down.

Built with [eframe/egui](https://crates.io/crates/eframe), the [mpd](https://crates.io/crates/mpd) crate and [zbus](https://crates.io/crates/zbus). Online lyrics come from [LRCLIB](https://lrclib.net) and KuGou, artist images from [TheAudioDB](https://www.theaudiodb.com) and [Deezer](https://www.deezer.com), and the song notes from [Genius](https://genius.com). The now playing display is set in [Figtree](https://github.com/erikdkennedy/figtree) by Erik Kennedy ([licence](assets/font/OFL-Figtree.txt)) unless another display font is chosen, and the interface in [Lexend Deca](https://github.com/googlefonts/lexend) by the Lexend Project ([licence](assets/font/OFL-LexendDeca.txt)). The Handwritten layout is written in [Caveat](https://github.com/googlefonts/caveat) by the Caveat Project ([licence](assets/font/OFL-Caveat.txt)), with its notes in [Crimson Pro](https://github.com/Fonthausen/CrimsonPro) by the Crimson Pro Project ([licence](assets/font/OFL-CrimsonPro.txt)). All four are under the SIL Open Font License 1.1.

The icons of the interface are from the [Solar icon set](https://github.com/480-Design/Solar-Icon-Set) by 480 Design, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Changes: circles are written as curves, the sharp corners of lines are slightly rounded, and icons are drawn in the colours of the interface, moved by up to half a pixel to where their lines are sharp.
