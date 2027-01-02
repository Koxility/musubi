<div align="center">

<img src="packaging/musubi.svg" width="104" alt="Musubi logo: a red and a teal cord tied into a knot">

# Musubi

**Watch anime from your Jellyfin server. Your AniList keeps itself up to date.**

[![Latest release](https://img.shields.io/github/v/release/Koxility/musubi?label=release&color=3b82f6)](https://github.com/Koxility/musubi/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)
![Platform: Linux x86_64](https://img.shields.io/badge/platform-Linux%20x86__64-green)
![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-green)

[Install](#installation) · [Getting started](#getting-started) · [Using Musubi](#using-musubi) · [Configuration](#configuration) · [Documentation](#documentation)

</div>

Musubi (結び, "knot, connection") is a desktop app for Linux that ties two things together: the anime on your [Jellyfin](https://jellyfin.org) server and your lists on [AniList](https://anilist.co). You watch in the built-in player, and every episode you finish is counted on AniList without you doing anything.

## Features

**Watch** — everything around Jellyfin, marked red in the app.

- A home screen with a banner of random titles from your library, what to continue, what was added recently, your favorites and two genres.
- Your library as a grid or a list, with search, filters for genre, year, status and type, and a page per title with seasons and episodes. A heart on that page marks a Jellyfin favorite, and your favorites have their own tab.
- A built-in player inside the window: resume, next and previous episode, autoplay, audio and subtitle lists, styled ASS subtitles, German tags from file names.
- Preview pictures while you seek, if your server has them.
- Media keys and your desktop's media controls work, and the screen stays on while a video plays.
- A button to skip intros, recaps and credits, or skipping them automatically.

**Track** — everything around AniList, marked teal.

- Finished episodes update your AniList automatically. Changes made offline are queued and sent later.
- Airing titles with a countdown to the next episode, and a `+1` button while an episode that has aired is still open.
- After the last episode, Musubi asks for your score and shows the sequel, if there is one.
- A desktop notification when a new episode of a title you watch has aired, and another one when it is on your server.
- Full list editing for anime and manga: status, progress, score, notes, dates, rewatches and custom lists.
- A profile page with your statistics: time watched, scores, genres, formats and release years.

**Offline** — your own Jellyfin titles on this computer.

- Download a movie, a season or single episodes from the title page. An interrupted download continues where it stopped, every finished file is checked against its size and keeps a checksum for later checks, and downloads stay within a size limit and leave 2 GB free on the drive.

**Connect** — the knot between the two.

- Every Jellyfin season is matched to its own AniList entry. Matches Musubi is unsure about wait for your confirmation and never write to AniList on their own.
- A sync page that compares both sides and fixes differences in either direction.
- A title that is matched but not on your lists yet can be added from its page with one click.

## Requirements

- Linux on x86_64
- A Jellyfin server you can log in to
- An AniList account
- GStreamer with its plugin sets, for playback

## Installation

Pick one of the three ways. On Arch and its derivatives, the package is the best choice: pacman pulls in GStreamer, tracks Musubi's files and removes it cleanly.

### Arch Linux, CachyOS and derivatives

The repository has a `PKGBUILD` at its root that builds the checkout. Clone it and run `makepkg` there; it installs the build dependencies and GStreamer, builds Musubi and installs it with pacman into `/usr/bin`, with its launcher entry and icon:

```bash
git clone https://github.com/Koxility/musubi.git
```

```bash
cd musubi && makepkg -si
```

To update, press *Update* in Musubi's settings, or run `git pull` and `makepkg -si` again in the clone. `sudo pacman -R musubi` removes Musubi.

If you installed Musubi with `install.sh` before, remove that copy first, or its launcher entry and `~/.local/bin/musubi` keep starting the old version: `packaging/install.sh --uninstall` in the clone does it.

### Prebuilt binary

For any other distribution on x86_64. First install GStreamer, which Musubi needs for playback.

Debian and Ubuntu:

```bash
sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
```

Then download the latest release, check it and install it:

```bash
curl -fLO https://github.com/Koxility/musubi/releases/latest/download/musubi-x86_64-linux.tar.gz
curl -fLO https://github.com/Koxility/musubi/releases/latest/download/musubi-x86_64-linux.tar.gz.sha256
sha256sum -c musubi-x86_64-linux.tar.gz.sha256
```

```bash
tar xzf musubi-x86_64-linux.tar.gz && musubi-*-x86_64-linux/install.sh
```

The [releases page](https://github.com/Koxility/musubi/releases/latest) has the same archive under its versioned name, `musubi-<version>-x86_64-linux.tar.gz`.

`install.sh` puts `musubi` into `~/.local/bin`, adds the launcher entry and icon, and prints how to add `~/.local/bin` to your `PATH` if it is missing. It needs no root.

| Command | What it does |
|---|---|
| `./install.sh` | Install for your user, into `~/.local` |
| `sudo ./install.sh --prefix /usr/local` | Install for all users |
| `./install.sh --uninstall` | Remove it again; add the same `--prefix` you installed with |

To update, press *Update* in Musubi's settings, or install the new release the same way; it replaces the old files. Uninstalling keeps your settings and data.

### From source

You need Rust 1.95 or newer, a C compiler, `pkgconf` and the GStreamer development files; [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md#building-from-source) lists the packages per distribution.

```bash
git clone https://github.com/Koxility/musubi.git && cd musubi
```

```bash
cargo build --release --locked -p musubi && packaging/install.sh
```

`packaging/install.sh` takes the same options as in the release archive. `cargo install --locked --path crates/musubi` works too, but installs only the binary, into `~/.cargo/bin`, without a launcher entry.

## Getting started

Start Musubi from your application launcher or with `musubi`. A short setup walks you through four steps. You can skip any of them and run the wizard again under *Settings → Overview*.

1. **Jellyfin.** Enter your server address, user name and password. The password is only used for this login and is never stored. Or click *Use Quick Connect* and approve the code in a Jellyfin app you are already logged in to. An API key works too.
2. **AniList.** Click *Log in with AniList*. Your browser opens AniList; approve Musubi there and you are logged in. AniList issues a token that is personal to your account, and there is nothing to copy or paste.
3. **Kura.** Optional: the address and an API key of your own [Kura](#kura) server.
4. **Finish.** See what is connected and choose whether finished episodes update AniList automatically.

Musubi then matches your library to AniList in the background. Matches it is unsure about show up on the *Mapping* page for you to confirm or change.

<details>
<summary>Using your own AniList API client, or logging in without a browser</summary>

Musubi logs in through its own AniList API client. Under *Use my own API client or a token* you can enter the client ID of yours instead:

1. Open <https://anilist.co/settings/developer> and create a new client.
2. Use `http://127.0.0.1:47823/callback` as the redirect URL.
3. Paste the client ID into Musubi and log in with your browser.

On a machine without a browser, run `musubi login anilist --pin`. It prints a link to open on another device and takes the token, or the address of the page you land on, in return.

</details>

AniList tokens are valid for one year. Musubi reminds you 14 days before yours expires.

## Using Musubi

| Page | What it is for |
|---|---|
| **Home** | A banner with random titles, then rows for what to continue, what is new, your favorites and two genres |
| **Library** | Browse, search and filter your Jellyfin library and your favorites; open a title for its seasons, episodes and AniList entry |
| **AniList** | Overview with airing titles, the latest changes and everything in progress; your anime and manga lists with editing and `+1` |
| **Profile** | Your AniList statistics for anime and manga |
| **Discover** | Search the sites of your Kura server, see the latest episodes, and request a title |
| **Calendar** | When new episodes come out this week, from Kura |
| **Requests** | Your requests to Kura and its download queue |
| **Search** | Find titles in your library and on Kura, by name or genre, or let it suggest something |
| **Mapping** | Check and change which AniList entry each season belongs to |
| **Sync** | Compare Jellyfin and AniList and apply differences in either direction |
| **Settings** | Overview of connections, storage and updates; playback, the banner, downloads and accounts. Every change is saved at once |

The bar at the top has *Home*, *Library*, *Search*, *AniList* and, with a server connected, *Kura*. AniList and Settings list their pages in a panel on the left, which shrinks to icons in a narrow window. Kura and the library have tabs at the top of the page; in the library these are your libraries and *Downloaded*, which shows what is on this computer. Coming from another page, an area opens at its first tab. *Filters* narrows the list, for example to your favorites. Your name at the right end of the bar opens a menu with *Settings*, the keyboard shortcuts, which accounts are connected, and the version.

The banner on Home takes turns between ten random titles. *Watch Now* plays the next episode you have not seen, and *Trailer* shows up for titles that have one: a file on your server plays in Musubi, a link opens in the browser. Trailers never count as watched. Under *Settings → Home* you choose the library for the banner, and turn off trailers in it. *Reduce motion* under *General* turns off the animations.

Library (under *Filters*) and AniList have a view switch: grid or list, each in three sizes. `Ctrl` + mouse wheel goes through the sizes. Musubi remembers the choice per page. The rows on Home scroll sideways by dragging the cards with the mouse, with a touchpad swipe, `Shift` + mouse wheel or the arrows in the row header.

### Kura

With your own [Kura](https://github.com/Koxility/kura) server you can ask for new titles from within Musubi. Create an API key in Kura under *Settings → User → API keys*, then enter Kura's address and the key under *Settings → Kura* in Musubi. The bar at the top then has a *Kura* area with *Discover*, *Calendar* and *Requests*.

With a user's key, a title you pick becomes a request that an admin of the server decides on. With an admin's key it goes straight into the download queue, and you can accept or reject the requests of others.

### Updates

Musubi checks GitHub for a newer release every time it starts. When one is out, a small blue **Update** pill appears next to your picture at the top right, and the **Update** button under *Settings → Overview* turns blue; otherwise that button is greyed out. What the button does depends on how Musubi was installed:

| Installed with | The button |
|---|---|
| `install.sh` | Downloads the release, verifies its checksum and replaces the installation. |
| The Arch package (`makepkg -si`) | Opens a terminal, clones the new release and rebuilds the package there with `makepkg -si`; pacman asks for your password there. |
| Anything else, such as `cargo install` | Opens a dialog with a link to the release page. |

Once the new version is in place, Musubi restarts by itself. While a video plays or a form is open, it waits until you are done.

The check is a single request to `api.github.com`. It carries Musubi's version and nothing about your accounts or library.

### Downloads

The download button on a title page fetches the movie or the season on screen; each episode row has its own. Files go to `~/Videos/Musubi` (your videos folder, if it has another name), one folder per title and season. *Settings → Downloads* picks another folder with your desktop's folder dialog, which needs `xdg-desktop-portal`; without it, set `folder` under `[downloads]` in `config.toml`. Downloads you already have stay where they are.

A downloaded episode or movie plays from disk, from its title page or with the play button under *Settings → Downloads*, with or without the server. Where you stopped and what you finished reach Jellyfin once the server answers again, and AniList is counted as always.

Your Jellyfin user needs the permission *Allow media downloading*, which an administrator sets under *Users*. Without it, Musubi says so instead of downloading.

### Skipping intros and credits

While an intro, a recap or the credits play, a button at the bottom right skips them. When the episode ends with the credits, it leads to the next episode instead and counts the current one as watched. Under *Settings → Playback*, each of the three can be off, a button, or skipped automatically. An automatic skip happens once per episode, so you can go back into an intro.

The times come from your Jellyfin server: version 10.10 or newer, with a plugin that detects them, such as [Intro Skipper](https://github.com/intro-skipper/intro-skipper).

When the server has no times for what you play, Musubi asks [TheIntroDB](https://theintrodb.org), a free community database. It sends the ID of the series or movie on TheTVDB, TMDB or IMDb, the season and episode number and the runtime, nothing about you, your accounts or your server; like any website, TheIntroDB sees your IP address. The answers are kept in memory only, until you close Musubi. *Look up missing times online* under *Settings → Playback* switches this off. If neither source has times, no button appears.

### Preview pictures

Point at the seek bar or drag it to see the scene at that place. The pictures come from Jellyfin 10.9 or newer: switch on *Trickplay image extraction* in the settings of the library on your server. Without them the seek bar works as usual.

### Running in the background

Closing the window leaves Musubi in the tray, where it goes on with downloads and tells you about new episodes. Click the icon for the window, or right-click it to quit. Starting Musubi a second time brings back the window as well. Without a tray, closing the window ends Musubi. GNOME needs the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/) for tray icons.

Under *Settings → General* you can switch this off, or let Musubi start with your computer.

### Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+1` … `Ctrl+9` | Switch page: Home, Library, AniList, Mapping, Sync, Settings, Profile, Search, Discover (with Kura) |
| `Ctrl+F` | Search |
| `Ctrl` + mouse wheel | Library, AniList: size of the covers |
| `Ctrl+R` | Refresh |
| `Esc` | Close a dialog, a track list, the detail page or the player |
| `Space` / `Ctrl+P` | Play / pause |
| `←` / `→` | Seek 10 s (in the player) |
| `F` / `M` | Fullscreen / mute (in the player) |
| `S` | Skip the intro, recap or credits (in the player) |
| `Ctrl+.` / `Ctrl+,` | Next / previous episode |
| `Ctrl+J` / `Ctrl+K` | Cycle subtitles / audio track |
| `F1` | Show all shortcuts |

The media keys of your keyboard or headphones work too, and your desktop's media controls show what plays with its cover.

### Command line

| Command | Purpose |
|---|---|
| `musubi` | Start the app, or show the window of the running one |
| `musubi gui --hidden` | Start in the tray, without a window |
| `musubi sync --dry-run` | Show what a sync would change |
| `musubi sync` | Sync without opening the window |
| `musubi login jellyfin` | Log in to Jellyfin; `--api-key` uses an API key instead of the password |
| `musubi login anilist` | Log in to AniList; `--pin` takes a pasted token instead of the browser redirect |
| `musubi logout jellyfin` / `musubi logout anilist` | Log out |

## Configuration

Everything can be changed in the app. The settings are stored in `~/.config/musubi/config.toml`:

```toml
[jellyfin]
url = "https://jellyfin.example.org"
library_ids = []            # empty = all libraries
# max_bitrate = 8000000     # unset = the server decides

[anilist]
# client_id = "12345"       # only for your own AniList API client
login_flow = "loopback"     # or "pin", for `musubi login anilist`
loopback_port = 47823       # only used with your own client

[kura]
# url = "https://kura.example.org"

[sync]
auto_sync = true
watched_threshold = 0.85    # an episode counts as watched at 85 %
ask_for_score = true        # after the last episode of a title without a score

[player]
autoplay_next = true
skip_intro = "button"       # "off", "button" or "auto"
skip_recap = "button"
skip_credits = "button"
skip_times_online = true    # ask TheIntroDB when Jellyfin has no times

[notifications]
new_episodes = true         # tell me when an episode I am waiting for has aired
on_server = true            # and when it is on my Jellyfin server

[secrets]
backend = "file"            # or "secret-service" for KWallet / GNOME Keyring

[ui]
keep_running = true         # closing the window leaves Musubi in the tray

[ui.library]
mode = "grid"               # or "list"
size = "medium"             # "small", "medium" or "large"

[ui.anilist]
mode = "list"
size = "medium"
```

<details>
<summary>Where Musubi keeps its files</summary>

| Path | Contents |
|---|---|
| `~/.config/musubi/config.toml` | Settings |
| `~/.config/musubi/credentials.toml` | Login tokens and the Kura API key, readable only by you (mode 0600) |
| `~/.local/share/musubi/musubi.db` | Matches, pending AniList writes, cache |
| `~/.cache/musubi/images/` | Posters and backdrops |
| `~/.local/state/musubi/` | Logs |

</details>

## Troubleshooting

- **"GStreamer is not available" at startup, or a title does not play.** Install GStreamer and its plugin sets as shown under [Installation](#installation); the Arch packages pull them in. Everything except playback works without them.
- **The launcher starts an old version.** The menu behind your picture at the top right shows the version and git commit of the running build. If it is not the one you installed, the launcher entry points at another binary.
- **AniList changes do not arrive.** They are queued while AniList is unreachable or rate-limited and sent later. The *Sync* page lists what is waiting.
- **Something else.** Start Musubi with `MUSUBI_LOG=debug musubi` and look at the logs in `~/.local/state/musubi/`, then [open an issue](https://github.com/Koxility/musubi/issues).

Sync from AniList to Jellyfin is manual, specials (season 0) are matched by hand, and the interface is English only. The full list of known limitations is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#known-limitations).

## Documentation

- [Changelog](CHANGELOG.md): what changed in each release
- [Architecture](docs/ARCHITECTURE.md): how Musubi works inside, the matching and sync rules, design decisions and known limitations
- [Development](docs/DEVELOPMENT.md): building from source, the checks, the demo backend and the release process

## Contributing

Bug reports and ideas are welcome in the [issue tracker](https://github.com/Koxility/musubi/issues). For code changes, [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) explains how to build Musubi and how to run it against the demo backend, which needs neither a Jellyfin server nor an AniList account. These three have to pass before a pull request:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

## Legal disclaimer

Musubi is a client-side tool. It plays media from a Jellyfin server that you configure and have access to, and it updates the AniList account that you log in to. It does not host, provide, index or distribute any media, and it does not connect to any content source other than the services you set up yourself.

You are responsible for how you use it, for the content on the server you connect to, and for following the laws and terms of service that apply where you live. The project is provided "as is", without warranty of any kind. Its maintainers are not responsible for third-party content, external links, or the availability, accuracy, legality or reliability of outside services.

Musubi is an independent project. It is not affiliated with, endorsed by or sponsored by Jellyfin or AniList; their names and trademarks belong to their respective owners. Questions about content hosted by another service should be directed to that service.

## License

Musubi is free software, licensed under the [MIT License](LICENSE).
