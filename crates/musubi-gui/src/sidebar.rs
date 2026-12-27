//! The panel on the left of Settings and of the AniList area, after Pelagica's admin
//! dashboard: a head, then the pages in named groups, with a mark that glides to the open one.

use iced::widget::{Column, Space, button, column, container, row, text};
use iced::{Center, Element, Fill, Padding};

use crate::app::{App, Message, Page, VERSION};
use crate::icons::Icon;
use crate::motion::{self, Marker};
use crate::{anilist, mapping, settings, theme, topbar, ui};

const WIDTH: f32 = 224.0;
/// Width with icons only.
const RAIL: f32 = 60.0;
/// Below this window width only the icons show, so the page keeps its room.
const NAMED: f32 = 1100.0;
/// From this window width on, the panel fits next to the bar at the top instead of below it.
const BESIDE_BAR: f32 = 1400.0;
const GAP: f32 = theme::S3;

struct Entry {
    icon: Icon,
    name: &'static str,
    active: bool,
    /// How many things wait there for the user.
    waiting: usize,
    message: Message,
}

/// Entries under a common name; the first group of a panel has none.
struct Group {
    name: Option<&'static str>,
    entries: Vec<Entry>,
}

fn for_settings(app: &App) -> Vec<Group> {
    let tab = |tab: settings::Tab| Entry {
        icon: tab.icon(),
        name: tab.name(),
        active: app.settings.tab() == tab,
        waiting: 0,
        message: Message::Settings(settings::Msg::Tab(tab)),
    };
    settings::GROUPS
        .iter()
        .map(|(name, tabs)| Group {
            name: *name,
            entries: tabs.iter().copied().map(tab).collect(),
        })
        .collect()
}

fn for_anilist(app: &App) -> Vec<Group> {
    let list = |icon, name, tab| Entry {
        icon,
        name,
        active: app.page == Page::AniList && app.anilist.tab() == tab,
        waiting: 0,
        message: Message::AniList(anilist::Msg::Tab(tab)),
    };
    let page = |icon, name, page, waiting| Entry {
        icon,
        name,
        active: app.page == page,
        waiting,
        message: Message::Navigate(page),
    };
    vec![
        Group {
            name: None,
            entries: vec![list(Icon::Dashboard, "Overview", anilist::Tab::Overview)],
        },
        Group {
            name: Some("Lists"),
            entries: vec![
                list(Icon::Tv, "Anime", anilist::Tab::Anime),
                list(Icon::Book, "Manga", anilist::Tab::Manga),
            ],
        },
        Group {
            name: Some("Account"),
            entries: vec![page(Icon::Profile, "Profile", Page::Profile, 0)],
        },
        Group {
            name: Some("Jellyfin"),
            entries: vec![
                page(
                    Icon::Link,
                    "Mapping",
                    Page::Mapping,
                    mapping::unsure_titles(app),
                ),
                page(Icon::Sync, "Sync", Page::Sync, app.sync.open()),
            ],
        },
    ]
}

fn entry<'a>(entry: Entry, named: bool) -> Element<'a, Message> {
    let color = if entry.active {
        theme::TEXT
    } else {
        theme::TEXT_2
    };
    let icon = ui::icon(entry.icon, 16.0, color);
    if !named {
        let content = button(container(icon).center(Fill))
            .width(Fill)
            .height(HEIGHT)
            .padding(0)
            .style(theme::side_item(entry.active))
            .on_press(entry.message);
        return ui::with_tip_right(content, entry.name);
    }
    let count = (entry.waiting > 0).then(|| {
        text(entry.waiting.to_string())
            .size(theme::T_LABEL)
            .font(theme::SEMIBOLD)
            .color(theme::WARN)
    });
    button(
        row![
            icon,
            text(entry.name)
                .size(theme::T_BODY)
                .font(theme::MEDIUM)
                .width(Fill),
        ]
        .push(count)
        .spacing(10)
        .height(Fill)
        .align_y(Center),
    )
    .width(Fill)
    .height(HEIGHT)
    .padding([0.0, theme::S3])
    .style(theme::side_item(entry.active))
    .on_press(entry.message)
    .into()
}

const HEIGHT: f32 = 36.0;

fn head(app: &App, named: bool) -> Element<'_, Message> {
    let mark = ui::icon(Icon::Knot, 28.0, theme::TEXT);
    if !named {
        return container(mark)
            .center_x(Fill)
            .padding([theme::S3, 0.0])
            .into();
    }
    let (name, below) = if app.page == Page::Settings {
        ("Musubi", VERSION)
    } else {
        match app.auth.anilist_user.as_deref() {
            Some(user) => (user, "AniList"),
            None => ("AniList", "Not connected"),
        }
    };
    row![
        mark,
        column![
            text(ui::ellipsize(name, 18))
                .size(theme::T_PANEL)
                .font(theme::MEDIUM),
            text(below).size(theme::T_LABEL).color(theme::TEXT_2),
        ],
    ]
    .spacing(theme::S3)
    .align_y(Center)
    .padding([theme::S3, theme::S2])
    .into()
}

/// The panel of the current page, if it has one.
pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let groups = match app.page {
        Page::Settings => for_settings(app),
        Page::AniList | Page::Profile | Page::Mapping | Page::Sync => for_anilist(app),
        _ => return None,
    };
    let named = app.size.width >= NAMED;
    let mut lines: Vec<Element<'_, Message>> = vec![head(app, named)];
    let mut on = None;
    for group in groups {
        if let Some(name) = group.name {
            lines.push(if named {
                container(text(name).size(theme::T_LABEL).color(theme::TEXT_2))
                    .padding(Padding {
                        top: theme::S3,
                        right: theme::S3,
                        bottom: theme::S1,
                        left: theme::S3,
                    })
                    .into()
            } else {
                container(ui::divider()).padding([theme::S2, 10.0]).into()
            });
        }
        for item in group.entries {
            if item.active {
                on = Some(lines.len());
            }
            lines.push(entry(item, named));
        }
    }
    let list = motion::marked(
        Column::with_children(lines).spacing(2),
        Marker {
            on,
            from: None,
            fill: theme::HOVER,
            line: iced::Color::TRANSPARENT,
            radius: theme::R_CARD,
        },
    );
    let panel = container(column![list, Space::new().height(Fill)])
        .width(if named { WIDTH } else { RAIL })
        .height(Fill)
        .padding(theme::S2)
        .style(theme::side_panel);
    let top = if app.size.width >= BESIDE_BAR {
        GAP
    } else {
        topbar::HEIGHT
    };
    Some(
        container(panel)
            .height(Fill)
            .padding(Padding {
                top,
                right: 0.0,
                bottom: GAP,
                left: GAP,
            })
            .into(),
    )
}
