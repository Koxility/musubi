//! What is new after an update, in a dialog that shows once per version. The text comes from
//! the release notes on GitHub.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Fill, Length, Task};
use musubi_core::{ReleaseNotes, Version};

use crate::app::{App, Message};
use crate::{theme, ui};

const RELEASES: &str = "https://github.com/Koxility/musubi/releases";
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
    /// Asks for the notes of this version, from the button in Settings.
    Open,
    Loaded {
        /// The user asked and waits for an answer, also for a bad one.
        asked: bool,
        notes: Result<Vec<ReleaseNotes>, String>,
    },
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

fn item(line: &str) -> Item {
    let (title, rest) = line
        .strip_prefix("**")
        .and_then(|line| line.split_once("**"))
        .unwrap_or(("", line));
    let title = plain(title);
    let rest = plain(rest);
    Item {
        title: title.trim_end_matches('.').to_owned(),
        text: rest.trim_start_matches([',', ' ']).to_owned(),
    }
}

/// Reads the notes of a release: headings, list items, and plain paragraphs as items
/// without a title. `None` if they say nothing.
fn release(notes: &ReleaseNotes) -> Option<Release> {
    let mut sections: Vec<Section> = vec![];
    for line in notes.text.lines().map(str::trim_end) {
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() {
            sections.push(Section {
                title: plain(heading.trim()),
                items: vec![],
            });
        } else if !line.trim().is_empty() {
            if sections.is_empty() {
                sections.push(Section {
                    title: String::new(),
                    items: vec![],
                });
            }
            let text = line.trim_start();
            let text = ["- ", "* "]
                .iter()
                .find_map(|bullet| text.strip_prefix(bullet))
                .unwrap_or(text);
            if let Some(section) = sections.last_mut() {
                section.items.push(item(text));
            }
        }
    }
    sections.retain(|section| !section.items.is_empty());
    (!sections.is_empty()).then_some(Release {
        version: notes.version,
        sections,
    })
}

/// Asks for the news after a start with a version the user has not seen yet. `new_here` is
/// someone who has not set Musubi up yet: nothing is new to them.
pub fn check(app: &App, new_here: bool) -> Task<Message> {
    let seen = app.config.ui.last_seen_version.as_deref();
    let seen = seen.and_then(Version::parse);
    if new_here || seen == Some(Version::current()) {
        return Task::none();
    }
    fetch(app, seen, false)
}

fn fetch(app: &App, since: Option<Version>, asked: bool) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(
        async move { core.release_notes(since).await },
        move |notes| Message::WhatsNew(Msg::Loaded { asked, notes }),
    )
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
        Msg::Open => return fetch(app, None, true),
        Msg::Loaded { asked, notes } => match notes {
            Ok(notes) => {
                app.whats_new.releases = notes.iter().filter_map(release).collect();
                if asked && app.whats_new.releases.is_empty() {
                    app.toast("GitHub has no release notes for this version yet.", false);
                }
            }
            Err(error) if asked => {
                app.toast(format!("Could not load the release notes: {error}"), false);
            }
            // Being offline is no reason for a message; the next start asks again.
            Err(error) => tracing::debug!(%error, "no release notes loaded"),
        },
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

/// The heading of a section in words that need no knowledge of release notes.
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
                (!section.title.is_empty()).then(|| ui::label(heading(&section.title))),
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

    fn notes(text: &str) -> ReleaseNotes {
        ReleaseNotes {
            version: Version::current(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn release_notes_become_sections_with_entries() {
        let parsed = release(&notes(
            "A word first.\r\n\r\n### Added\r\n\r\n\
             - **Media keys.** They *work*. See [the docs](https://example.org). Third one.\r\n\
             - A plain line with `code`.\n\n### Fixed\n\n* **A click goes up**, as it was meant to.\n\
             \n### Empty\n",
        ))
        .unwrap();
        let entry = |title: &str, text: &str| Item {
            title: title.into(),
            text: text.into(),
        };
        let section = |title: &str, items| Section {
            title: title.into(),
            items,
        };
        assert_eq!(
            parsed.sections,
            [
                section("", vec![entry("", "A word first.")]),
                section(
                    "Added",
                    vec![
                        entry("Media keys", "They work. See the docs. Third one."),
                        entry("", "A plain line with code."),
                    ]
                ),
                section(
                    "Fixed",
                    vec![entry("A click goes up", "as it was meant to.")]
                ),
            ]
        );
        assert_eq!(release(&notes("\n### Added\n")), None);
    }
}
