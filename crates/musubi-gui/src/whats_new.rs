//! What is new after an update, in a dialog that shows once per version. The text comes from
//! the release notes on GitHub.

use iced::widget::{
    Space, button, center, column, container, opaque, row, scrollable, stack, text,
};
use iced::{Center, Color, Element, Fill, Shrink, Task};
use musubi_core::{ReleaseNotes, Version};

use crate::app::{App, Message};
use crate::icons::Icon;
use crate::{logo, theme, ui};

const RELEASES: &str = "https://github.com/Koxility/musubi/releases";
/// Most height the list takes in a large window.
const LIST_HEIGHT: f32 = 560.0;
/// What the head, the buttons and the edges need of the window.
const AROUND_LIST: f32 = 270.0;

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
    /// The release on screen.
    shown: usize,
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
    /// Shows another release.
    Show(usize),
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
                app.whats_new.shown = 0;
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
        Msg::Show(index) => app.whats_new.shown = index,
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

/// A change with its bullet. Without a title the sentence itself is the news.
fn entry(item: &Item, color: Color) -> Element<'_, Msg> {
    let words: Element<'_, Msg> = if item.title.is_empty() {
        text(&item.text)
            .size(theme::T_BODY)
            .line_height(1.45)
            .into()
    } else {
        let body = (!item.text.is_empty()).then(|| {
            text(&item.text)
                .size(theme::T_SMALL)
                .line_height(1.5)
                .color(theme::TEXT_2)
        });
        column![text(&item.title).size(theme::T_BODY).font(theme::SEMIBOLD)]
            .push(body)
            .spacing(theme::S1)
            .into()
    };
    row![
        container(
            container(Space::new())
                .width(6)
                .height(6)
                .style(theme::solid(color, theme::PILL))
        )
        .padding(iced::padding::top(8)),
        container(words).width(Fill),
    ]
    .spacing(theme::S3)
    .into()
}

/// The heading of a section in words that need no knowledge of release notes, with its mark.
fn heading(title: &str) -> (&str, Icon, Color) {
    match title {
        "Added" => ("New", Icon::Plus, theme::OK),
        "Changed" => ("Changed", Icon::Sync, theme::TRACK),
        "Fixed" => ("Fixed", Icon::Check, theme::KURA),
        "Removed" => ("Removed", Icon::Trash, theme::WARN),
        "Security" => ("Security", Icon::CheckCircle, theme::BAD),
        "" => ("In short", Icon::Star, theme::TEXT),
        other => (other, Icon::Star, theme::TEXT),
    }
}

fn section(section: &Section) -> Element<'_, Msg> {
    let (name, glyph, color) = heading(&section.title);
    let mark = container(center(ui::icon(glyph, 14.0, color)).width(26).height(26))
        .style(theme::solid(theme::alpha(color, 0.14), theme::PILL));
    column![
        row![mark, ui::heading(name)]
            .spacing(theme::S3)
            .align_y(Center),
        container(column(section.items.iter().map(|i| entry(i, color))).spacing(theme::S3))
            .padding(iced::padding::left(10)),
    ]
    .spacing(theme::S3)
    .into()
}

/// The dialog, to be laid over the page.
pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let state = &app.whats_new;
    let release = state.releases.get(state.shown).or(state.releases.first())?;
    let title = column![
        text("What's new")
            .size(theme::T_BODY)
            .color(theme::alpha(theme::TEXT, 0.7)),
        text(format!("Musubi {}", release.version))
            .size(theme::T_PAGE)
            .font(theme::DISPLAY),
    ]
    .spacing(2);
    // Whoever skipped versions finds each of them here.
    let versions = (state.releases.len() > 1).then(|| {
        let items = state.releases.iter().enumerate().map(|(index, release)| {
            button(
                text(release.version.to_string())
                    .size(theme::T_SMALL)
                    .font(theme::MEDIUM),
            )
            .padding([6.0, 12.0])
            .style(theme::pill_item(index == state.shown))
            .on_press(Msg::Show(index))
            .into()
        });
        row(items).spacing(2).wrap().vertical_spacing(theme::S1)
    });
    let head = container(
        column![
            row![logo::mark(52.0), title]
                .spacing(theme::S4)
                .align_y(Center)
        ]
        .push(versions)
        .spacing(theme::S4),
    )
    .padding(theme::S5)
    .width(Fill);
    // The two cords of the logo, faint, behind the head.
    let layer = || container(Space::new()).width(Fill).height(Fill);
    let head = stack![head]
        .push_under(layer().style(theme::sink))
        .push_under(layer().style(theme::tinted(theme::WATCH, theme::TRACK, theme::R_PANEL)));
    let list = scrollable(
        column(release.sections.iter().map(section))
            .spacing(theme::S5)
            .width(Fill)
            .padding(iced::Padding {
                top: theme::S2,
                right: theme::S5,
                bottom: theme::S4,
                left: theme::S5,
            }),
    )
    .height(Shrink)
    .style(theme::scroll);
    let height = (app.size.height - AROUND_LIST).clamp(160.0, LIST_HEIGHT);
    let actions = container(
        row![
            ui::quiet("All releases on GitHub", Msg::ReleaseNotes),
            ui::spacer(),
            ui::primary("Got it", Msg::Close),
        ]
        .align_y(Center),
    )
    .padding([theme::S3, theme::S5]);
    let dialog = container(column![
        head,
        container(list).max_height(height),
        ui::divider(),
        actions
    ])
    // Leaves the outline free, which the coloured head would cover.
    .padding(1)
    .width(720)
    .style(theme::page_dialog);
    let layer: Element<'_, Msg> = opaque(center(dialog).padding(theme::S5).style(theme::dim));
    Some(layer.map(Message::WhatsNew))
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
