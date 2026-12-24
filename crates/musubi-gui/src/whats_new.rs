//! What is new after an update, in a dialog that shows once per version. The text is the
//! changelog itself, built into the program.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Fill, Length, Task};
use musubi_core::Version;

use crate::app::{App, Message};
use crate::{theme, ui};

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");
const RELEASES: &str = "https://github.com/Koxility/musubi/releases";
/// The changelog explains at length; two sentences do for the dialog.
const SENTENCES: usize = 2;
/// Height of the list, so that the buttons below it are always in view.
const LIST_HEIGHT: f32 = 460.0;

#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: Version,
    sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq)]
struct Section {
    title: String,
    items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
struct Item {
    title: String,
    text: String,
}

#[derive(Default)]
pub struct State {
    /// On screen while not empty, newest first.
    releases: Vec<Release>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open,
    Close,
    ReleaseNotes,
}

/// Drops the marks of Markdown and keeps the words. A link keeps its label.
fn plain(markdown: &str) -> String {
    let mut plain = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '*' | '`' => {}
            '[' => {
                let link = rest
                    .split_once("](")
                    .and_then(|(label, tail)| Some((label, tail.split_once(')')?.1)));
                match link {
                    Some((label, tail)) if !label.contains(']') => {
                        plain.push_str(&label.replace(['*', '`'], ""));
                        rest = tail;
                    }
                    _ => plain.push(c),
                }
            }
            c => plain.push(c),
        }
    }
    plain
}

/// The first sentences of a text. A period only ends one before a space and a capital, so
/// versions and abbreviations stay whole.
fn beginning(text: &str, sentences: usize) -> &str {
    text.match_indices(". ")
        .filter(|(at, _)| text[at + 2..].starts_with(char::is_uppercase))
        .nth(sentences - 1)
        .map_or(text, |(at, _)| &text[..=at])
}

fn item(line: &str) -> Item {
    let (title, rest) = line
        .strip_prefix("**")
        .and_then(|line| line.split_once("**"))
        .unwrap_or(("", line));
    let title = plain(title);
    let rest = plain(rest);
    Item {
        title: title.trim_end_matches('.').to_owned(),
        text: beginning(rest.trim_start_matches([',', ' ']), SENTENCES).to_owned(),
    }
}

/// The releases of a changelog in its order, which is newest first.
fn releases(changelog: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = vec![];
    let mut inside = false;
    for line in changelog.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let version = heading
                .strip_prefix('[')
                .and_then(|h| h.split_once(']'))
                .and_then(|(version, _)| Version::parse(version));
            // "Unreleased" has no version, and what stands there is not in this build's name.
            inside = version.is_some();
            releases.extend(version.map(|version| Release {
                version,
                sections: vec![],
            }));
        } else if !inside {
            continue;
        } else if let (Some(title), Some(release)) =
            (line.strip_prefix("### "), releases.last_mut())
        {
            release.sections.push(Section {
                title: title.to_owned(),
                items: vec![],
            });
        } else if let (Some(line), Some(section)) = (
            line.strip_prefix("- "),
            releases.last_mut().and_then(|r| r.sections.last_mut()),
        ) {
            section.items.push(item(line));
        }
    }
    releases
}

/// What to show to someone who last used `seen`. Without it they come from a version that
/// did not keep note yet, and get the current one only.
fn missed(all: Vec<Release>, seen: Option<Version>, current: Version) -> Vec<Release> {
    all.into_iter()
        .filter(|release| match seen {
            Some(seen) => release.version > seen && release.version <= current,
            None => release.version == current,
        })
        .collect()
}

impl State {
    /// `new_here` is someone who has not set Musubi up yet: nothing is new to them.
    pub fn after_start(seen: Option<&str>, new_here: bool) -> Self {
        if new_here {
            return Self::default();
        }
        let seen = seen.and_then(Version::parse);
        Self {
            releases: missed(releases(CHANGELOG), seen, Version::current()),
        }
    }
}

/// Notes the running version as seen, if that is not so yet.
pub fn note_version(app: &mut App) {
    let version = Version::current().to_string();
    if app.config.ui.last_seen_version.as_deref() != Some(&version) {
        app.remember(|config| config.ui.last_seen_version = Some(version));
    }
}

/// Closes the dialog; `false` if it was not open.
pub fn close(app: &mut App) -> bool {
    if app.whats_new.releases.is_empty() {
        return false;
    }
    app.whats_new.releases.clear();
    note_version(app);
    true
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Open => {
            app.whats_new.releases = missed(releases(CHANGELOG), None, Version::current());
        }
        Msg::Close => {
            close(app);
        }
        Msg::ReleaseNotes => {
            if open::that_detached(RELEASES).is_err() {
                app.toast(format!("Could not open {RELEASES}"), false);
            }
        }
    }
    Task::none()
}

fn entry(item: &Item) -> Element<'_, Msg> {
    let title = (!item.title.is_empty()).then(|| {
        text(&item.title)
            .size(theme::T_BODY)
            .font(theme::SEMIBOLD)
            .color(theme::TEXT)
    });
    let body = (!item.text.is_empty()).then(|| ui::muted(item.text.as_str()));
    column![title, body].spacing(theme::S1).into()
}

/// The heading of a section in words that need no knowledge of changelogs.
fn heading(title: &str) -> &str {
    match title {
        "Added" => "New",
        other => other,
    }
}

/// The dialog, to be laid over the page.
pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let releases = &app.whats_new.releases;
    let newest = releases.first()?;
    let several = releases.len() > 1;
    let list = releases.iter().map(|release| {
        let name = several.then(|| ui::heading(format!("Musubi {}", release.version)));
        let sections = release.sections.iter().map(|section| {
            column![
                ui::label(heading(&section.title)),
                column(section.items.iter().map(entry)).spacing(theme::S3),
            ]
            .spacing(theme::S2)
            .into()
        });
        column![name, column(sections).spacing(theme::S4)]
            .spacing(theme::S3)
            .into()
    });
    let list = scrollable(
        column(list)
            .spacing(theme::S5)
            .width(Fill)
            .padding(iced::padding::right(theme::S4)),
    )
    .height(Length::Shrink)
    .style(theme::scroll);
    let body = column![
        container(list).max_height(LIST_HEIGHT),
        row![
            ui::quiet("Full release notes", Msg::ReleaseNotes),
            ui::spacer(),
            ui::primary("Got it", Msg::Close),
        ],
    ]
    .spacing(theme::S4);
    Some(ui::modal(
        format!("What's new in Musubi {}", newest.version),
        600.0,
        Element::from(body).map(Message::WhatsNew),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog\n\nWords.\n\n## [Unreleased]\n\n### Added\n\n- Later.\n\n\
        ## [0.8.0] - 2027-01-02\n\n### Added\n\n\
        - **Media keys.** They *work*. See [the docs](https://example.org). Third one.\n\
        - A plain line with `code`.\n\n### Fixed\n\n- **A click goes up**, as it was meant to.\n\n\
        ## [0.7.0] - 2026-12-23\n\n### Added\n\n- **Skipping.** Needs Jellyfin 10.10 or newer.\n\n\
        [0.8.0]: https://example.org\n";

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn versions(seen: Option<&str>, current: &str) -> Vec<String> {
        missed(releases(SAMPLE), seen.map(version), version(current))
            .iter()
            .map(|r| r.version.to_string())
            .collect()
    }

    #[test]
    fn the_changelog_becomes_short_entries() {
        let all = releases(SAMPLE);
        assert_eq!(all.len(), 2, "unreleased changes are left out");
        let titles: Vec<&str> = all[0].sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Added", "Fixed"]);
        let entry = |title: &str, text: &str| Item {
            title: title.into(),
            text: text.into(),
        };
        assert_eq!(
            all[0].sections[0].items,
            [
                entry("Media keys", "They work. See the docs."),
                entry("", "A plain line with code."),
            ]
        );
        assert_eq!(
            all[0].sections[1].items,
            [entry("A click goes up", "as it was meant to.")]
        );
        assert_eq!(
            all[1].sections[0].items[0].text,
            "Needs Jellyfin 10.10 or newer."
        );
    }

    #[test]
    fn everything_since_the_last_version_shows_once() {
        assert_eq!(versions(Some("0.7.0"), "0.8.0"), ["0.8.0"]);
        assert_eq!(versions(Some("0.6.0"), "0.8.0"), ["0.8.0", "0.7.0"]);
        assert!(versions(Some("0.8.0"), "0.8.0").is_empty());
        assert_eq!(versions(None, "0.7.0"), ["0.7.0"], "from an old version");
        assert!(State::after_start(None, true).releases.is_empty());
    }

    #[test]
    fn this_version_has_something_to_say() {
        let state = State::after_start(None, false);
        assert_eq!(state.releases.len(), 1, "CHANGELOG.md lacks this version");
        let sections = &state.releases[0].sections;
        assert!(!sections.is_empty());
        for item in sections.iter().flat_map(|s| &s.items) {
            assert!(!item.title.is_empty() || !item.text.is_empty());
            assert!(!item.text.contains("**"), "{}", item.text);
        }
    }
}
