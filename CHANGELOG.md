# Changelog

All notable changes to Musubi are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.11.3] - 2027-01-02

### Fixed

- **Two-line subtitles sit close together again.** Files with Windows line breaks left an empty line between the two.

## [0.11.2] - 2027-01-02

### Added

- **Subtitle settings.** Settings > Playback sets the size of plain text subtitles and whether they sit on a dark box.

### Fixed

- **Italics show** in plain text subtitles.
- **No missing line after a jump.** A line that began before the point you resume or skip to now shows, for streams whose subtitles the server can hand out as a file.

### Changed

- **A new look for subtitles.** Plain text subtitles may use the whole width of the picture, keep the line breaks of the file, and carry a small shadow instead of a dark box.

## [0.11.1] - 2027-01-02

### Fixed

- **Subtitles show every line.** With plain text subtitles (SubRip, WebVTT), a long line such as the translation of a sign hid the dialogue spoken while it was up. All lines now show at once.
- **Position commands are followed.** A line marked `{\an8}` shows at the top instead of printing the command.

## [0.11.0] - 2027-01-02

### Added

- **German tags.** A title page shows *German* or *German Sub* when the file names of its movie or episodes say so (`German`, `German Dub`, `German Sub`, in any case and with spaces, dots, hyphens or underscores). Episodes carry their own tag when they differ.

### Changed

- **Pick audio and subtitles from a list.** The two buttons in the player open a list of tracks, subtitles with *None*. `Ctrl+J` and `Ctrl+K` still switch to the next one, and `Esc` closes an open list before it leaves the player.

## [0.10.5] - 2026-12-27

### Changed

- The rows on Home keep their size while you scroll.

### Removed

- The small Musubi mark on the covers.

## [0.10.4] - 2026-12-27

### Added

- `Ctrl` and the mouse wheel change the size of the covers in the library and on AniList.

### Changed

- The banner on Home is taller, and the rows below grow as you scroll down.
- Covers on AniList are smaller, so more fit in a row.
- The library is set back to medium covers once.

## [0.10.3] - 2026-12-27

### Changed

- Text, covers, buttons and spacing grow with the window.
- Covers have the same size on every page.
- Each genre shows once and in English, whatever language your server uses.
- Genre tiles are larger, and each has its own picture.
- *Latest episodes* on Kura shows every title once, with its cover and all languages.
- Kura's *Calendar* shows the whole week on one page.
- Kura's requests and download queue are on one page.

### Fixed

- The window shows the Musubi icon on Wayland once Musubi is installed.
- `Ctrl+1` and `Ctrl+9` switch the page while you type in a search field.

## [0.10.2] - 2026-12-27

### Added

- *Search* suggests random titles you have not started and shows genres as picture tiles.
- Musubi restarts by itself after an update, starting with the next one.

### Changed

- A genre opens within *Search* and can be combined with text.
- *Downloaded* is now a tab next to your libraries.
- Pages open at their first tab, and *Search* empty, when you come from another page.
- Marking an episode as watched shows at once, with a small animation.

### Fixed

- Unwatched episodes show an empty circle instead of a check.
- The bar looks the same over bright and dark banners.

## [0.10.1] - 2026-12-27

### Added

- *Search* in the bar finds titles in your library and on Kura.
- *Downloaded* in the library shows only what is on this computer.
- *Settings* opens with an overview of your connections, storage, downloads and latest changes.

### Changed

- The bar is slimmer and plain white, with new icons and a new font everywhere.
- *Continue Watching* is sorted by what you watched last.
- Your favorites are right below *Continue Watching*, and a filter in the library.
- The library opens the last one you used; the *All* tab is gone.
- *Settings* and *AniList* have a new look, with their pages in a panel on the left.
- The AniList overview shows airing titles next to the latest changes.
- Every change in *Settings* is saved at once.
- The download queue and folder are now in *Settings* under *Downloads*.
- `Ctrl+8` opens the search instead of the downloads.

### Security

- All components are up to date, which closes five known vulnerabilities.

## [0.10.0] - 2026-12-27

### Added

- Home opens with a large banner of random titles from your library.
- Watch, see the trailer or mark a favorite right from the banner.
- Trailers on your server play silently in the banner; links open in the browser.
- Home has rows for your favorites and two random genres.
- Choose the banner's library and turn off its trailers under *Appearance* in *Settings*.
- *Reduce motion* in *Settings* turns the new animations off.
- The library can be sorted in both directions.

### Changed

- The bar is a single glass pill, and every page scrolls underneath it.
- The pages of an area are now tabs at the top of the page.
- *Next up* is now part of *Continue Watching*.
- The library has larger posters, starts with the newest titles and tucks its filters away.
- *Downloads* is a tab next to your libraries.
- Posters, tabs, menus and dialogs move, and the setup has a new animated look.

## [0.9.0] - 2026-12-24

### Added

- Connect your Kura server with an API key in *Settings*.
- Search Kura's titles, see the latest episodes and request them under *Discover*.
- See this week's new episodes in the *Calendar*.
- Follow your requests and Kura's download queue under *Requests*.
- The setup can connect Kura as well.
- Browse several titles in the large picture on Home.
- Titles show their own lettering when your Jellyfin server has it.

### Changed

- A bar at the top replaces the sidebar and groups all pages into a few areas.
- Your Jellyfin picture opens a menu with settings, connected accounts and the version.
- The title page has a larger poster and shows episodes as picture cards.
- Covers fill the whole width in Library, AniList and Kura.
- *Mapping*, *Sync* and *Requests* show covers and use the space better.
- The setup fills the window and explains each step.
- *What's new* shows one version at a time and is easier to read.
- *Settings* is laid out in two columns, and the save button is always in reach.
- Connected accounts in *Settings* only show their login form when you want to change it.
- Faint text is lighter and easier to read.

### Fixed

- The `+1` button on AniList covers is no longer cut off.

### Removed

- The shortcut `Ctrl+B`, along with the sidebar.

## [0.8.1] - 2026-12-24

### Changed

- **What's new comes from GitHub.** The window after an update shows the notes of the release on GitHub in full, instead of a shortened text built into the program.
- **No scrollbar under the rows on Home.** The arrows, dragging and the mouse wheel still move them.

### Fixed

- **Jumping 10 seconds no longer starts from the beginning.** Pressing `+10` or `-10` again while the last jump was still loading counted from the start of the video. It now counts from where that jump leads, and the seek bar stays there too.
- **The genre and year filters are filled again.** On some servers Jellyfin returned no choices, so both lists in the Library stayed empty. They now come from the titles in your library.

## [0.8.0] - 2026-12-24

### Added

- **Media keys and media controls.** The media keys of your keyboard or headphones pause, continue and switch episodes. Your desktop's media controls show the episode with its cover and can seek.
- **Preview pictures on the seek bar.** Pointing at the seek bar or dragging it shows the scene at that place. The pictures are the trickplay images of Jellyfin 10.9 or newer, which the server makes when they are switched on for the library.
- **A score after the last episode.** When you finish a title that has no score yet, Musubi asks for one once the player is closed, in the scoring system of your AniList account. If there is a sequel, you can open it from there or add it to your *Planning* list. *Settings* has a switch for it.
- **Musubi stays in the tray.** Closing the window no longer ends Musubi: downloads go on, and new episodes are announced. Click the tray icon to get the window back, or choose *Quit* in its menu. On a desktop without a tray, closing the window ends Musubi as before. *Settings* has a switch for it, and another one to start Musubi with the computer.
- **A notification when an episode is on your server.** Musubi looks every 15 minutes for new episodes on Jellyfin and tells you about those of titles you are watching. It has its own switch in *Settings*, next to the one for episodes that have aired.
- **What's new after an update.** The first start of a new version shows what has changed, including the versions you skipped. *What's new* at the bottom of *Settings* opens it again.
- **The screen stays on while you watch.** Musubi asks your desktop not to lock or blank the screen while a video plays. Paused, it may do so again.

### Changed

- **Only one Musubi at a time.** Starting it again shows the window that is already there, instead of opening a second app next to it.

## [0.7.0] - 2026-12-23

### Added

- **Skip intros, recaps and credits.** While such a part plays, the player shows a button that jumps past it; `S` does the same. At the end of an episode it says *Next episode* and counts the one you leave as watched, unless a scene follows the credits. *Settings* has the choice between off, a button and skipping automatically for each of the three. The times come from Jellyfin 10.10 or newer, where a plugin such as Intro Skipper detects them.
- **Skip times from TheIntroDB.** When your server has no times for what you play, Musubi looks them up in this free community database. It sends the ID of the title, season, episode and runtime, nothing about you or your server. *Look up missing times online* in *Settings* switches it off.
- **A notification when a new episode airs.** While Musubi runs, your desktop tells you as soon as an episode of a title on your AniList *Watching* list has aired. Episodes from the last 24 hours are announced at the next start. It can be switched off in *Settings*.
- **Jellyfin Quick Connect.** Log in by approving a code in a Jellyfin app you are already logged in to, without typing your password. The button is in the setup wizard and in *Settings*.

### Fixed

- **Going back keeps your place.** Closing a title page returns to where you had scrolled in the Library, on Home, on the AniList page and in Downloads, instead of to the top. The same goes for leaving the player.
- **A click on the open page in the sidebar goes back to its top**, as it was meant to.
- **Dialogs and messages leave the page where it is.** Opening the entry editor, the shortcut list or another dialog no longer scrolls the page behind it to the top, and neither does a message such as *Settings saved*.

## [0.6.0] - 2026-12-05

### Added

- **Favorites on title pages.** A heart next to *Mark as watched* adds a series or movie to your Jellyfin favorites or removes it. It is filled red while the title is a favorite, the same favorites Jellyfin's own apps show.
- **Offline downloads.** A new *Downloads* page under *Offline* in the sidebar, between Track and Connect. The download button on a title page fetches the movie or the season on screen, and each episode can be downloaded on its own. Files go to `~/Videos/Musubi`, one folder per title and season, together with external subtitles. *Downloaded* lists what is on this computer, *Queue* shows progress with pause, continue, cancel and retry, and *Storage* picks the folder, sets a size limit and removes watched files. Interrupted downloads continue where they stopped, every finished file keeps a checksum that *Check the file* compares against, and downloads always leave 2 GB free on the drive. `Ctrl+8` opens the page.
- **Watching offline.** A downloaded file plays from disk, also while the server is reachable. Without the server, the title page shows the downloaded episodes and the Downloads page plays them; where you stopped and what you finished reach Jellyfin once it answers again, and AniList is counted as always.
- **Favorites in the Library.** A *Favorites* tab after your libraries lists the series and movies you marked with the heart, from every library. Search, filters, sorting and the grid or list view work there as well.

### Changed

- **`+1` only when you are behind.** On the AniList page an anime shows the `+1` pill only while AniList knows an aired episode you have not counted yet: up to the latest aired episode of an airing show, up to the last episode of a finished one. Once you are caught up it is hidden instead of greyed out. Manga are unchanged.
- **One PKGBUILD at the repository root.** On Arch, `git clone`, `cd musubi` and `makepkg -si` build and install the checkout you cloned. It replaces the two PKGBUILDs in `packaging/aur/` (`musubi` and `musubi-bin`), which are gone; `makepkg -si` replaces an installed `musubi-bin`.
- **The in-app update for Arch packages builds the release tag.** It clones the new version's tag and runs `makepkg -si` there, and is offered as soon as the release is out.

## [0.5.0] - 2026-11-14

### Added

- **Update check.** At every start Musubi asks GitHub whether a newer release is out. When there is one, a small blue *Update* pill appears under the version in the sidebar and the *Update* button at the bottom of Settings becomes active; without one the button stays greyed out.
- **Update from inside the app.** The button updates Musubi the way it was installed. A copy installed with `install.sh` downloads the release, checks its checksum and replaces itself; a restart finishes it. A copy installed as an Arch package opens a terminal and rebuilds the package with `makepkg -si` from the project's PKGBUILD, and is only offered a version once that PKGBUILD has it. Any other copy gets the release page.

### Changed

- **A new look, shared with Kura.** Near-black neutral surfaces with hairline borders, the Geist typeface (Geist Mono for versions), one 8px radius, lighter icons and a slimmer sidebar. Primary buttons are light on dark instead of red or teal. Every page shows the same content and actions as before.
- **Red and teal mark, they no longer fill.** Red still means watching on Jellyfin and teal tracking on AniList, now as progress bars, connection dots, tags, the active page and the `+1` pill.
- The logo and launcher icon use the new colours.

### Fixed

- **`install.sh` rejects an empty `--prefix`** instead of installing into `/bin` and `/share`.
- **An install folder with spaces works.** The launcher entry that `install.sh` writes now quotes the path to Musubi, so a prefix with spaces or other special characters starts the app.
- **The Arch packages verify their downloads.** Both PKGBUILDs carry the real checksums of the release they describe, and a release can no longer be packed while one of them has its check switched off.
- Packing a release at the same time in two places no longer risks a half-written archive.
- **The Arch packages start under X11.** They now depend on `libxkbcommon-x11`, without which Musubi crashed at start in an X11 session.

## [0.4.2] - 2026-11-13

### Added

- **Arch Linux packages.** `packaging/aur/` holds two PKGBUILDs: `musubi` builds from source, `musubi-bin` installs the release binary. Both put Musubi into `/usr/bin` with its launcher entry, icon and licences, so pacman tracks and removes it.
- **`install.sh --uninstall`** removes an installation again, and `--prefix DIR` picks where to install. `PREFIX` still works.

### Changed

- `install.sh` also installs from a source checkout after `cargo build --release`, installs the licence files, and warns when GStreamer is missing.
- The README's installation section starts with Arch, then the release archive, then building from source.
- The package metadata names the MIT licence, matching `LICENSE`.

### Fixed

- **The version line shows the right commit for packaged builds.** A build from a source tarball showed `unknown`, or the commit of whatever repository the tarball was unpacked in, such as an AUR package clone. It now reads the commit that GitHub records in the tarball.

## [0.4.1] - 2026-11-11

### Added

- **Match automatically.** The change dialog of a title has a *Match automatically* button that hands the title back to the automatic rules and replaces its current matches, manual ones included.

### Fixed

- **The newest season no longer starts a few episodes late.** A season split over several AniList entries that is still missing its latest episodes was mistaken for one whose episode 0 lives under Specials, and its first episodes were skipped. That rule now only applies to a season that has a later season after it.
- **A missing episode no longer shifts later seasons.** When one AniList entry spans several Jellyfin seasons, each season is counted by its episode numbers instead of by the files present.
- **The launcher shows the new icon after an upgrade.** `install.sh` now tells the desktop that the icon changed; before, the taskbar and launcher kept the previous icon until the next login or longer.
- **A season of a long entry shows its real episodes.** A title's page and the change dialog showed season 2 of a show that AniList keeps as one entry as `E1–21 → Bleach`, as if it started at episode 1. Matches now read `E1–21 → Bleach, episodes 21–41` everywhere, the AniList strip names the episodes the selected season covers, and each episode row shows its AniList number where it differs.
- **Titles without a match get another try after an update.** A title that an older version could not match stayed unmatched for good. Whenever the matching rules change, such titles are searched again once.

## [0.4.0] - 2026-11-11

### Added

- **Several AniList entries per season, by hand.** The change dialog for a season lists each of its entries with its own *Edit…* and has *Add entry…* for another one. A title's page shows every entry of the selected season, not only the first.
- **Collapsible sidebar.** The menu button next to the logo, or `Ctrl+B`, hides the navigation and gives the page the full width; the button stays in the corner to bring it back. Musubi remembers the choice.
- **Jump from AniList to the show.** Clicking a cover on the AniList overview (Airing and in progress) opens the matched title from your Jellyfin library, on the season the entry belongs to. Editing the entry moved to the ⋯ button in the top-left corner of the cover; titles that are not in your library still open the editor.

### Changed

- **Home feels more fluid.** The rows scroll by dragging the cards with the mouse, and a flick carries them on; the arrows glide instead of jumping. Covers fade in as they load and pages fade in when you switch.
- **Smarter matching of long and split series.** One AniList entry now continues across as many Jellyfin seasons as it has episodes for, even when the metadata plugin wrote other IDs on those seasons, so a classic run split into many seasons maps to its single entry and the sequels follow after it. A season split over several AniList entries skips an episode 0 that Jellyfin keeps under Specials instead of counting every episode one too low. Automatic matches of multi-season series are re-planned once on the next start; manual ones stay.

## [0.3.0] - 2026-11-11

### Added

- **View options** in Library and AniList: grid or list, each in three sizes, switched at the top right and remembered per page. The Library gains a list view with year, genres, AniList status and episodes left.
- **One-click AniList login.** Musubi ships with its own AniList client, so *Log in with AniList* is all it takes: approve Musubi in the browser and AniList issues your personal token. A waiting login can be cancelled. Your own API client and a pasted token remain available under the advanced options.
- **Add to AniList from a title's page.** A matched title that is not on your lists yet shows a list picker and *Add to AniList* right in its AniList strip.

### Changed

- **English titles.** AniList titles show in English where AniList has one, otherwise in Romaji, then in the native script. Titles stored with existing matches are updated once on the next start.
- One logo everywhere: the sidebar, the About line and the window icon use the same mark as the launcher entry.
- **Home is larger.** The hero for what to continue follows the window and shows the whole backdrop instead of a cropped strip; posters, cards and text in the rows are bigger. Rows also scroll by dragging the thin bar below the cards.
- **Airing on the AniList overview** uses the same cover cards as "Anime in progress", with the countdown next to the episode count.
- The `+1` button is a solid, labelled pill that is always visible in the top-right corner of a cover and in list rows.

### Fixed

- The Profile score distribution showed every score in the column for 10 and nothing else for users who score out of 10, 5 or 3. AniList reports these scores on the user's own scale; they are now converted.
- Backdrops no longer spill over the content below them with the software renderer.

## [0.2.0] - 2026-11-11

### Added

- **Profile page** (`Ctrl+7`) with your AniList statistics for anime and manga: totals, time watched, mean score, the split by status, score and release-year charts, and genre and format rankings. Picking a status opens that list for editing. The last copy stays available offline.
- The Settings page shows the app version and git commit at the bottom.
- Scroll arrows on the Home shelves.

### Changed

- **New look.** A design system with bundled fonts (Sora and Hanken Grotesk) replaces the default styling. Red marks watching on Jellyfin, teal marks tracking on AniList.
- The sidebar groups pages into Watch, Track and Connect and shows who is logged in.
- Home has a larger hero for what to continue; the library has library tabs, poster marks for watched and matched titles, and a detail page with an AniList strip.
- The AniList overview shows key numbers and an airing schedule; lists are tables grouped by status with counts.
- New app icon: two cords tied into a knot.
- The window now reports the application ID `io.github.musubi.Musubi`, so desktops group it with its launcher entry.

## [0.1.1] - 2026-11-10

### Fixed

- The application launcher entry from `install.sh` now points at the installed binary, so it also works when `~/.local/bin` is not on the desktop session's `PATH`.
- `install.sh` prints the exact command to add `~/.local/bin` to the `PATH` for fish, bash and zsh.

## [0.1.0] - 2026-11-10

First release.

### Highlights

- **Streaming from Jellyfin.**
  - Log in with a password or an API key.
  - Browse and filter the library by genre, status, year and type.
  - Episode lists with metadata.
  - Direct streaming with transcoding as a fallback; progress is reported back to the server.
- **Built-in player.**
  - Plays inside the app window via GStreamer, with hardware decoding and ASS subtitles.
  - Controls in the style of common streaming apps: icon buttons, skip ±10 s, previous and next episode, volume and mute, subtitle and audio track switching, fullscreen.
- **AniList management.**
  - Add, edit and delete entries for anime and manga: status, progress, score in your format, advanced scoring, notes, custom lists, dates and privacy.
  - Works without Jellyfin as well.
- **Per-season matching.**
  - Every Jellyfin season gets its own AniList entry, found via provider IDs, sequels (also across movies and OVAs) and title search.
  - Recaps and bonus episodes do not shift later seasons.
  - Unsure matches are marked and only sync after you confirm them.
  - Any season can be changed on its own.
- **Sync.**
  - Progress is written to AniList automatically while you watch, or manually with a preview.
  - Writes are queued in a local outbox and survive being offline.
- **Home screen** with a hero banner and shelves for *Continue Watching*, *Next Up* and *Recently Added*.
- **Setup wizard** for Jellyfin, AniList and sync. There is also a command line for `login`, `logout` and `sync`.

### Notes

- Linux only. Release archives are built for x86_64.
- Playback needs GStreamer with `gst-plugins-base`, `-good`, `-bad` and `gst-libav`.
- You need your own AniList client ID; see the README.

[0.11.3]: https://github.com/Koxility/musubi/releases/tag/v0.11.3
[0.11.2]: https://github.com/Koxility/musubi/releases/tag/v0.11.2
[0.11.1]: https://github.com/Koxility/musubi/releases/tag/v0.11.1
[0.11.0]: https://github.com/Koxility/musubi/releases/tag/v0.11.0
[0.10.1]: https://github.com/Koxility/musubi/releases/tag/v0.10.1
[0.10.0]: https://github.com/Koxility/musubi/releases/tag/v0.10.0
[0.9.0]: https://github.com/Koxility/musubi/releases/tag/v0.9.0
[0.8.1]: https://github.com/Koxility/musubi/releases/tag/v0.8.1
[0.8.0]: https://github.com/Koxility/musubi/releases/tag/v0.8.0
[0.7.0]: https://github.com/Koxility/musubi/releases/tag/v0.7.0
[0.6.0]: https://github.com/Koxility/musubi/releases/tag/v0.6.0
[0.5.0]: https://github.com/Koxility/musubi/releases/tag/v0.5.0
[0.4.2]: https://github.com/Koxility/musubi/releases/tag/v0.4.2
[0.4.1]: https://github.com/Koxility/musubi/releases/tag/v0.4.1
[0.4.0]: https://github.com/Koxility/musubi/releases/tag/v0.4.0
[0.3.0]: https://github.com/Koxility/musubi/releases/tag/v0.3.0
[0.2.0]: https://github.com/Koxility/musubi/releases/tag/v0.2.0
[0.1.1]: https://github.com/Koxility/musubi/releases/tag/v0.1.1
[0.1.0]: https://github.com/Koxility/musubi/releases/tag/v0.1.0
