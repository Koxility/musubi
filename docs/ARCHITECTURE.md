# Architecture

## Crates

```
                 musubi (binary: CLI, logging, startup)
                              │
                         musubi-gui
                     (Iced, Elm architecture)
                              │
                         musubi-core
  facade · matching · sync rules · outbox · playback · downloads
          │             │              │             │
   musubi-jellyfin  musubi-anilist  musubi-player  musubi-store
   musubi-kura
    REST client     GraphQL, OAuth,  PlayerBackend  config, secrets,
                    rate limiter     commands,      SQLite
                                     events
          └─────────────┴──────┬───────┴─────────────┘
                         musubi-domain
                     plain types, no I/O
```

Dependencies only point downwards, and the crate boundaries let the compiler enforce that. The GUI depends only on the core and knows nothing about HTTP. The workspace sets `unsafe_code = "forbid"`.

### Core–GUI contract

`Core` is cheap to clone and offers typed async methods. `subscribe()` streams events such as playback progress, changed lists or rate limits. The GUI talks to nothing else, so every feature is implemented once, in the core.

## Technology choices

### GUI: Iced

The GUI is pure Rust without system toolkits like GTK and looks the same on every desktop.

- Each page owns its state, messages and view, and `app.rs` wires them to the core.
- The design system lives in `theme/`: `tokens.rs` names every colour, spacing step, radius and font size, `fonts.rs` embeds Noto Sans (interface) and Geist Mono (versions and other fixed text), and `styles.rs` builds all widget styles from those tokens. Pages use the tokens and the components in `ui.rs` instead of literals.
- The look follows [Pelagica](https://github.com/PelagicaApp/pelagica), a web client for Jellyfin: the neutral scale, the radii, the type sizes and the measures of the bar are those of its dark theme. Pelagica is GPL and Musubi is MIT, so only the look is rebuilt; no code of it may be copied. There is no brand colour: a primary action is light on dark turned around, everything else is outlined or bare, and surfaces are flat with hairline borders. `INFO` blue is used for updates only.
- Two accent colours carry meaning on top of that. Red (`WATCH`) marks watching in Jellyfin: playback progress, the Jellyfin connection, unwatched counts. Teal (`TRACK`) marks tracking on AniList: status, list progress, sync, the `+1` pill. They mark things and never fill a large area; buttons do not use them. The setup is the one exception: its background takes the colour of the service it is about. The knot mark shows where a title is connected to both; covers only carry the question mark of an unsure match. Violet (`KURA`, the accent of Kura's `tokens.css`) marks what comes from the Kura server in the same way.
- The logo has one source, `packaging/musubi.svg`. `logo.rs` draws it in the setup and renders it with resvg for the window icon; the launcher entry installs the same file.
- Icons are [Lucide](https://lucide.dev) files in `crates/musubi-gui/icons/`, listed in `icons.rs` and rendered by resvg; only the knot and the two jumps of the player are our own. A test parses every icon with usvg so a broken one cannot silently disappear.
- `topbar.rs` holds the navigation: `AREAS` groups the pages, and every page but Settings belongs to exactly one (a test checks it). The bar lies over the page in a stack. It marks no current area, like its model; the menu draws the entries a second time so it lines up with them. `App::framed_page` is the frame all pages share: one scroll area with room for the bar and the tabs of the area at its top, so pages do not scroll themselves. Pages that start with a large picture run under the bar (`App::runs_under_bar`). The library brings its own tabs. Settings and the AniList area list their pages in the panel of `sidebar.rs` instead (`Area::panel`); it stands outside the part of the view that is rebuilt on a page change, so its mark can glide.
- The library loads the open library into `rows` and, once per start and refresh, every title into `everything`: Mapping, the search and the offline copy need them all. *Downloaded* asks `Core::downloaded_titles`, which works without the server.
- `search.rs` asks Jellyfin after a short pause in typing and only shows the answer to the last keystroke. A genre narrows the same question. Without either it draws titles from `everything`. Kura's part comes from the title lists that `kura/` keeps in memory.
- Settings write themselves: `Edit::saves` says which changes count at once. Logins wait for their button.
- iced cannot blur what lies behind a widget. Over the banner and the title page the bar draws the matching part of a small blurred copy of the backdrop (`ImageKey::Frost`, made once by `Core::frosted_backdrop`) instead; everywhere else it is only tinted. The copy is brought to one brightness, so the bar looks alike over every picture.
- `hero.rs` is the banner. `Core::showcase` draws its titles and the genres for the last rows at the start and on a refresh, not on every visit. *Continue Watching* is sorted by the last time a title was played; a next episode has no such time, so `Client::series_played` reads it from the episodes played most recently. Its trailer is a second, small player next to `video.rs`: it never opens a session in the core, so nothing is reported. It ends when the page is left, a title is opened, a video starts or the window closes, and pauses while the window is in the background.
- The measures in the code are not pixels of the screen. `window::scale_for` turns the size of the window into a factor, and iced draws everything with it, so a page never has to ask how large the screen is. `App::size` is the window in these measures. `ui::COVER` is the one size of covers, `ui::WIDE` that of landscape pictures; `ui::fit` adjusts them to an even line.
- `motion::zoom` keeps `Ctrl` + mouse wheel from the scroll area and reports it as steps.
- Genres have one name each (`musubi-domain/src/genre.rs`). `musubi-jellyfin` translates in both directions, so nothing above it sees what the server calls them.
- `ui::page_tabs` and `ui::tabs` are the only tabs, `ui::page_header` the head of a page, `ui::panel` the card for a part of one and `ui::stat` the card for a key figure. Cover grids share the whole line (`ui::fit`).
- A title's lettering (`ImageKey::Logo`) and the user's picture (`ImageKey::Avatar`) come from Jellyfin. Not every title or user has one, so text and an initial stand in until they load.
- Library and AniList offer a grid and a list in three sizes. The choice is stored per page in `config.toml` (`[ui.library]`, `[ui.anilist]`) through `Core::update_config`.
- Posters load only when they scroll into view. The cache files are named `*.img`, so the GUI reads them as bytes; when given a path, Iced picks the decoder by file extension.
- Iced has no virtualized grids. The library grid gives its cards a fixed height and only builds the lines near the window (`lines_shown`); the list view and the other pages build everything.
- Iced keeps widget state such as scroll position as long as the same widget type sits at the same place in the tree. On every view change (page switch, detail page opened or closed), the nesting depth of the page alternates so that the new view starts fresh. The extra level is a `column`; a `container` would add none, because it passes its content's state through. Where the user comes back to a view, after closing a detail page or the player, the app scrolls it back: scroll areas with an ID report their position, and `App::restore_scroll` applies it to the new widgets. `keyed_column` is not an option here: in Iced 0.14 it diffs equally long child lists without a type check and panics when the page type changes.
- Dialogs and the toast are layers in a stack in `App::view` that is always there. Wrapping the page only while a dialog is open would move it one level down and reset its state in the same way.
- `whats_new.rs` shows the notes of the releases since `ui.last_seen_version`. `Core::release_notes` fetches them from GitHub, so nothing about a version is built into the program and a corrected release text shows at once. A version counts as seen when its dialog was closed; offline, the next start asks again.
- Motion comes from two places. `motion.rs` has widgets that animate themselves: entrances, posters that grow under the pointer, gliding marks, the drifting backdrop, the glass of the bar and the lights of the setup. They keep their clock in the widget state and ask for a frame only while they move; endless motion runs at 30 frames per second and rests while the window is in the background. "Reduce motion" is one switch there (`motion::reduced`).
- What depends on the app's state, such as text that fades in, runs on one frame clock instead: `Message::Frame` from `window::frames()`, subscribed only while something moves (`App::animating`: a gliding shelf, a cover or a page fading in). Every animated value is read at `App::frame`. Whoever starts a motion sets `frame` to now. The page fade is a veil over the page that is always in the tree; inserting it only while fading would reset the page's widget state.
- Shelves on Home are dragged through raw pointer events (`home::subscription`), because the cards are buttons and capture the press before a wrapping widget sees it. A press that became a drag suppresses the click that ends it.

### Player: GStreamer inside the window

Videos play through `iced_video_player` on GStreamer.

- The picture renders natively inside the Iced window, the controls sit on top, and the project needs no `unsafe` code of its own. `assrender` draws styled (ASS) subtitles into the picture. Plain text subtitles are collected from the pipeline, or read from the external file, and drawn by the GUI (`subtitles.rs`): GStreamer's text overlay shows one line at a time.
- `musubi-player` defines the `PlayerBackend` trait with commands and events. The GUI's `EmbeddedPlayer` implements it, so progress tracking and sync stay in the core and are tested there with a scripted player.
- Streams open off the UI thread; afterwards the GStreamer objects live on the UI thread.
- If GStreamer or a required plugin is missing, the app starts anyway. It shows a notice, and playing a title fails with a hint to install the plugins. Everything else, including AniList management, keeps working.

### Persistence: SQLite on its own thread

Matches and the write queue must survive crashes. rusqlite is synchronous, so the connection lives on a dedicated thread and async code sends it jobs.

### GraphQL: hand-written queries

About a dozen operations do not justify a code generation step with a checked-in schema.

### Build info

`crates/musubi-gui/build.rs` embeds the short git commit. The account menu and the overview of the settings show it next to the version, which makes it obvious whether a launcher starts an outdated binary.

## Flows

### Playback

1. `PlaybackInfo` returns a direct stream or a transcoding URL. The device profile allows everything, because GStreamer with `gst-libav` plays almost any format.
2. The Jellyfin token travels as an HTTP header set on the GStreamer source, never in the stream URL.
3. Progress goes to Jellyfin every 10 s and on pause and seek. The next episode is queued while the current one plays, so next and previous work.
4. Once the watched threshold (85 % by default) is reached, or at the end of the file, the sync rules apply.
5. Once an item starts, the core asks Jellyfin for its media segments (`GET /MediaSegments/{id}`) in the background and hands intro, recap and credits to the player with `PlayerSession::set_segments`. If Jellyfin has none and `skip_times_online` is on, `skip_times.rs` asks TheIntroDB by the title's TheTVDB, TMDB or IMDb ID. Its terms allow clients to keep answers for a session only, so they stay in memory and must not go into the database. `musubi-domain::segment` decides where a skip leads. Leaving the credits for the next episode reports the current one as played to the end, whatever the watched threshold says.
6. The same way the core asks whether the item has trickplay images and hands their layout to the player with `PlayerSession::set_previews`. `Previews::tile_at` in the domain crate finds the sheet and the place on it. The player fetches a sheet through `Core::preview_sheet` when the pointer first needs it and forgets the sheets with the item.

### Desktop

`musubi-core/src/desktop/` holds what talks to the desktop over D-Bus. `Core::join_desktop` starts it for a running window; commands such as `musubi sync` stay off the bus. Each part listens to `CoreEvent`s, and gives up quietly when the desktop lacks the service.

- `mpris.rs` offers media controls while something plays. The cover is a file from the image cache, because the server's address would carry the login token. Between the position reports it counts on by itself, and announces a jump only when a report is off by more than two seconds.
- `inhibit.rs` asks the screen saver service to keep the screen on while a video plays and not while it is paused.
- `instance.rs` keeps Musubi to one copy per session through a name on the bus. It is claimed before the database opens. A second start asks the first to show its window and ends. If the first copy's program file was replaced by an update, it quits instead and the new version takes over. Debug builds use another name, so they run next to an installed copy.
- `tray.rs` shows the icon and knows whether a panel displays it. `Core::stays_in_background` decides what closing the window means: it only stays if there is a tray, the setting is on and no update waits for a restart.
- `autostart.rs` writes an entry to the user's autostart folder. The file is the setting; the config has no copy of it.

The GUI is an Iced daemon, which goes on without a window. `window.rs` really closes the window and opens a new one later, because Wayland has no hidden windows. The app state stays, and `restore_scroll` puts the new widgets where the old ones were.

### Matching

AniList usually has one entry per season, often per cour, while Jellyfin counts per season. So every Jellyfin season is matched on its own, in this order:

1. **Manual match.** A manual match for the season always wins and serves as the starting point for the next season.
2. **A long entry goes on.** If the previous season's entry still has room for this whole season (one 366-episode AniList entry behind sixteen Jellyfin seasons), the season continues it, whatever ID the season carries.
3. **Season provider IDs.** The season's own `ProviderIds`: AniList directly, or MyAnimeList via `Media(idMal:)`. An ID already used by an earlier season, or written on more than one season, is ignored: plugins copy IDs around, and an ID names one entry only.
4. **First season.** The series' `ProviderIds`, otherwise a title search.
   - Titles are normalized and compared with Jaro–Winkler across all titles and synonyms.
   - Year, format and episode count add a bonus or a penalty.
   - A match is accepted automatically from 0.92 with a margin of at least 0.05 over the runner-up.
5. **Later seasons.** The rest of the previous season's work if it spans both seasons, otherwise the next `SEQUEL`. Movies, OVAs and specials in between are skipped, but their sequels are followed.
6. **Fallback.** A search for the season itself, e.g. "Title Season 2" or "Title <season name>". Candidates without a season number, or with the wrong one, get a penalty.
7. **Guesses.** Otherwise the best candidate above a minimum score becomes an unsure match (`Guess`). If nothing qualifies, only that season stays unmatched.

"Unsure" applies per AniList entry. A guessed season does not write to AniList on its own and is proposed as `Skip` in the sync. The other seasons sync normally.

`plan_season` anchors every season afresh:

- A season spanning several cours gets several entries.
- A work spanning several seasons is continued.
- Absolute episode numbering is handled through the offset.
- If the count differs by at most two episodes (a recap or bonus episode), the next season still starts at episode 1 of its own entry instead of drifting.
- If a season split over several entries has one or two episodes fewer than they hold, the library has that many specials and a later season follows, the surplus is skipped at the start of the first entry (`leading_surplus`): AniList counts an episode 0 that Jellyfin keeps under Specials. The newest season is left alone, because it is usually just missing its latest episodes. This is a heuristic; the exact editor overrides it.
- A season's length is its highest episode number minus its first plus one, not the number of files. An entry that spans several seasons is counted on by these lengths (season 14 episode 1 of a show whose first thirteen seasons hold 265 episodes is episode 266), so an episode missing inside a season does not shift the seasons after it. Episodes missing at the end of a season cannot be seen and do.

Every match covers an episode range and carries an offset.

Matching runs at startup, after login and on *Refresh* for every title not tried before. When the matching rules change (`matching_version`, currently 4), automatic matches of multi-season series are re-planned once, and titles left without a match are searched again once. The first season keeps its entry, and manual seasons are never overwritten. The change dialog matches a single season or all seasons at once, and *Match automatically* hands a title back to the automatic rules, replacing its manual matches.

### Sync rules

`sync::decide_watched` is a pure function with table-driven tests.

| AniList status | Watched episode | Result |
|---|---|---|
| no entry, `PLANNING` | any | `CURRENT` with `startedAt` |
| no entry, `PLANNING`, `CURRENT` | last | `COMPLETED` with `completedAt` |
| `CURRENT` | above progress | progress increases |
| `CURRENT`, `REPEATING` | not above | nothing |
| `REPEATING` | last | `COMPLETED`, `repeat` + 1 |
| `PAUSED`, `DROPPED` | any | nothing, reported as a conflict |
| `COMPLETED` | any | nothing |

Automatic sync only goes from Jellyfin to AniList, so no loops can occur. The manual sync shows a direction per difference that you can change.

### Outbox

Every AniList write first lands in the SQLite table `outbox`, and the UI updates immediately.

- There is one job per entry, and newer changes are merged into it.
- A revision number keeps a job that is being sent from deleting a change that arrived meanwhile.
- Temporary errors are retried with backoff, up to one hour apart.
- Permanent errors stay visible as failed and can be retried.

The rate limiter starts at the measured limit of 30 requests per minute, adopts `X-RateLimit-Limit` from every response and honors `Retry-After`.

### New episodes

`airing.rs` checks the local anime list every minute; `next_airing` already holds the times, so waiting costs no requests. An episode counts as due when its time has come within the last 24 hours, it is not watched yet and it was not announced before (`anilist.announced` in the cache table). The list from before the first reload and the one from the last round are checked too, because AniList moves on to the following episode the moment one airs. The notification goes straight to `org.freedesktop.Notifications` with zbus; without such a service it becomes a message inside the window. Only the GUI starts the check, never the command line.

`arrivals.rs` does the same for the user's own server: every 15 minutes it fetches the newest 100 episodes and compares them with those it has seen (`library.arrivals`). Episodes are told apart by series, season and number, because a replaced file gets a new ID. Only unwatched episodes of a title on the watching list are announced, one notification per series; the first run only takes stock.

### Downloads

`musubi-core/src/downloads.rs` runs offline downloads of the user's own Jellyfin titles; the GUI only queues, pauses, removes and lists them.

- **One at a time.** A worker takes the oldest download that is due, like the outbox worker it holds the core only weakly. A download that was running when Musubi quit is queued again at start.
- **Original files.** `Items/{id}/Download` sends the file as it is on the server, with its embedded tracks; external subtitles are saved next to it. A 403 means the account may not download, and is reported as that.
- **Partial files.** Bytes go to `<file>.part`. Only a file of the size Jellyfin announced is renamed to its final name, so a finished name always means a complete file. A resume sends `Range` with `If-Range`, so the server only continues the same version and sends the whole file again when it changed.
- **Checksums.** The SHA-256 is computed while downloading, over the bytes already there first when resuming, and stored. *Check the file* reads the file again and compares.
- **Space.** Before each file the rest of it must fit with 2 GB left free on the drive, and within the user's limit.
- **Errors.** Network and server errors retry with a wait that doubles up to an hour. Disabled downloads, a missing file, a full or read-only drive and the limit wait for the user, with a message that says what to do.
- **Pause and remove** reach the running attempt as a signal around the whole attempt, so they act at once in every phase; the worker cleans up after itself. A lock keeps a pause and the worker starting the same download from overwriting each other.
- **Playing.** A downloaded file plays from disk, also while online, and its external subtitles with it; episodes without a download stream as before, in the same queue. A local file is not reported to Jellyfin live. Where the user stopped is stored in `watch_state` and sent with `UserItems/{id}/UserData` by a worker as soon as the server answers; a revision keeps a late send from deleting a newer state. The sync rules and the outbox work as for streams, so AniList is counted offline too.
- **Without the server.** When it cannot be reached (no connection or a 5xx, not a refusal), the episodes of a series come from its downloads, and a title opens from the cached library.
- **Folders.** A download keeps the full path it was given, so changing the folder only affects new downloads. The folder dialog comes from the desktop portal through `rfd`.

### Kura

`musubi-kura` is the client for the `/api/v1` of a [Kura](https://github.com/Koxility/kura) server, `musubi-core/src/kura.rs` holds the session, and the GUI's `kura/` has the pages. The area in the bar and its pages only exist while a key is connected.

- **Login.** `connect_kura` asks `GET /status` who the key belongs to and saves key and address only after that. Name and role are kept, so a start needs no request; Discover asks again and takes over a changed role.
- **Role.** An admin's order goes to `POST /queue` and downloads right away, everyone else's to `POST /requests`, as in Kura's own web app.
- **Suggestions.** The full list of a site is loaded once and matched in memory (`KuraCatalog`), because a request per keystroke would be too slow. That list has no covers, so the pages of the suggestions are read once typing pauses.
- **Covers** come through Kura's `/cover`. Musubi itself never contacts the sites.
- **Requests and queue** are read every three seconds while their page is open, and not otherwise.
- **Unknown values** in answers are accepted, because Kura may add some at any time.

### Updates

`musubi-core/src/updates.rs` holds the whole update flow; the GUI only calls `check_for_update` once at startup and `install_update` when the button is pressed.

- **Check.** One request to GitHub's "latest release" endpoint; the tag is compared with the running version. A failed check is logged and shown as "up to date".
- **How the copy was installed** decides the rest, read from the running binary: pacman owns it (`pacman -Qqo`), or it sits at `<prefix>/bin/musubi` next to the launcher entry that `install.sh` writes in a prefix the user can write to, or neither.
- **`install.sh` copy.** The release archive and its `.sha256` are downloaded to the cache directory, the checksum is verified with `sha256sum`, and the archive's own `install.sh --prefix <prefix>` replaces the installation. A mismatch installs nothing.
- **Pacman copy.** The release tag is cloned into the cache directory and `makepkg -si` runs on its root `PKGBUILD` in a terminal. The tag's PKGBUILD always has the tag's version (a test checks it), so the update is offered as soon as the release is out. The terminal is the first of `xdg-terminal-exec`, `$TERMINAL` and a list of common ones, since installing needs the user's password. Without a terminal the GUI shows the command.
- **Anything else** gets a dialog with the release page.

After an update that was started in the app, `updates::tick` in the GUI waits until the program file is replaced and nothing is playing or being edited. `Core::prepare_restart` checks that the new version starts at all, the app quits, and `main` replaces the process with it.

## Security

- **Credentials.** By default they live in `credentials.toml` with mode 0600 in a 0700 directory, written atomically. More permissive modes abort startup. Secret Service can be chosen in the config.
- **Kura.** The API key has the rights of its account. It is kept with the other credentials and only sent to the address it was entered for. *Disconnect* forgets it here; deleting it in Kura ends its access.
- **Passwords and tokens.** Passwords are never stored. Tokens are held as `SecretString` and never appear in logs.
- **Updates.** A release archive is installed only after it matches its published checksum, and nothing is ever run as root by Musubi itself: package installs go through `makepkg` and pacman in a terminal the user sees. The check sends Musubi's version in the user agent and nothing about accounts or the library.
- **AniList login.** It uses the implicit grant, so no client secret is needed. The client ID comes from the user's config or, failing that, is the one of Musubi's own AniList client (`oauth::BUILTIN_CLIENT_ID`); either way the token AniList issues is personal to the user who approved. The loopback server listens on 127.0.0.1 only, checks the Host header, and uses a random path per login. It accepts the token only after verifying it with `Viewer`.

## Known limitations

### Playback
- Of several external subtitle files, only the first is loaded. Embedded tracks are not affected.
- A text line from a track in the video that began before a resume or jump point is only there once the whole track has been fetched from the server (`PlaybackInfo` tracks, direct streams only). Downloads, and videos that also have an external subtitle file, miss that one line.
- The server decides whether to transcode. There are no custom profiles, only `max_bitrate`.

### Sync and AniList
- Without a server, only downloaded titles play, and only titles the library showed before open.
- Jellyfin's dashboard does not show playback of a downloaded file as it happens; the position and watched state arrive afterwards.
- Downloads are original files; there is no smaller transcoded version.
- AniList to Jellyfin sync is manual only.
- AniList tokens must be renewed yearly.
- AniDB and TVDB provider IDs are not used, because AniList offers no lookup for them.
- Specials (season 0) are matched manually only.
- With the current limit of 30 requests per minute, the first matching run of a large library takes a while: each title needs one or more requests.
- Renaming a custom list is not atomic on AniList. If it is interrupted, both lists exist.

### Platform
- Custom CA certificates are taken from the system store only.
- The interface is English only.
- Release builds are x86_64 Linux only.

## Possible extensions

- More trackers such as MyAnimeList or Kitsu behind a `Tracker` trait.
