//! Navigation: one floating pill in the measures of Pelagica's, from the logo over the areas of
//! the app to the account and its menu. Every page scrolls underneath. The pages of an area
//! are tabs at the top of the page itself.

use iced::widget::{
    Space, button, column, container, mouse_area, opaque, rich_text, row, span, stack, text,
};
use iced::{Center, Color, Element, Fill, Padding, Rectangle, Right, Size, Vector};

use crate::app::{App, COMMIT, Message, Page, VERSION};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::motion::{self, Glass};
use crate::{home, library, settings, theme, ui, whats_new};

/// Room a page leaves at the top, so its content starts below the bar.
pub const HEIGHT: f32 = 80.0;
/// Gap between the window and the pill, and the height of the pill.
const TOP: f32 = 12.0;
const PILL: f32 = 44.0;
/// Below this window width the areas show as icons only.
const NAMED: f32 = 760.0;
const MENU_WIDTH: f32 = 248.0;
/// The page counts as scrolled from here on, and the glass gets darker.
const SCROLLED: f32 = 20.0;

/// How dark the glass is over a picture, and once the page has moved. The first one counts
/// in the shade at the top of the picture, which the blurred copy does not have.
const CLEAR: f32 = 0.52;
const MOVED: f32 = 0.6;
/// The same where nothing can be blurred behind it: dark enough for the names to stay
/// readable on whatever passes below.
const CLEAR_SHARP: f32 = 0.66;
const MOVED_SHARP: f32 = 0.86;

/// An area of the app with the pages it holds. The first is the one the pill opens.
struct Area {
    name: &'static str,
    icon: Icon,
    /// Its pages are listed in a panel on the left instead of as tabs.
    panel: bool,
    pages: &'static [(Page, &'static str, Icon)],
}

const AREAS: [Area; 5] = [
    Area {
        name: "Home",
        icon: Icon::Home,
        panel: false,
        pages: &[(Page::Home, "Home", Icon::Home)],
    },
    Area {
        name: "Library",
        icon: Icon::Library,
        panel: false,
        // Its tabs are the libraries themselves, see `library::view`.
        pages: &[(Page::Library, "Library", Icon::Library)],
    },
    Area {
        name: "Search",
        icon: Icon::Search,
        panel: false,
        pages: &[(Page::Search, "Search", Icon::Search)],
    },
    Area {
        name: "AniList",
        icon: Icon::List,
        panel: true,
        pages: &[
            (Page::AniList, "Lists", Icon::List),
            (Page::Profile, "Profile", Icon::Profile),
            (Page::Mapping, "Mapping", Icon::Knot),
            (Page::Sync, "Sync", Icon::Sync),
        ],
    },
    Area {
        name: "Kura",
        icon: Icon::Kura,
        panel: false,
        pages: &[
            (Page::KuraDiscover, "Discover", Icon::Sparkles),
            (Page::KuraCalendar, "Calendar", Icon::Calendar),
            (Page::KuraRequests, "Requests", Icon::Inbox),
        ],
    },
];

impl Area {
    fn index(&self, page: Page) -> Option<usize> {
        self.pages.iter().position(|(p, ..)| *p == page)
    }

    fn of(page: Page) -> Option<&'static Self> {
        AREAS.iter().find(|area| area.index(page).is_some())
    }
}

/// The tabs for the pages of the current area, if it has more than one and no panel on the
/// left that lists them (`sidebar`).
pub fn tabs(app: &App) -> Option<Element<'_, Message>> {
    let area = Area::of(app.page).filter(|area| area.pages.len() > 1 && !area.panel)?;
    let items = area.pages.iter().map(|(page, name, icon)| {
        (
            *icon,
            (*name).to_owned(),
            *page == app.page,
            Message::Navigate(*page),
        )
    });
    Some(ui::page_tabs(items, area.index(app.previous)))
}

/// The user with the picture from Jellyfin. It opens the menu.
fn account(app: &App) -> Element<'_, Message> {
    const AVATAR: f32 = 24.0;
    let user = app.auth.jellyfin_user.as_deref();
    let name = user
        .or(app.auth.anilist_user.as_deref())
        .unwrap_or("Account");
    let key = user.map(|user| {
        let server = app.auth.jellyfin_url.as_deref().unwrap_or_default();
        ImageKey::Avatar(format!("{user}@{server}"))
    });
    let picture = ui::avatar(&app.images, key, name, AVATAR, Message::WantImage);
    // Something waits in the menu: an update, or matching that is under way.
    let news = if app.updates.waiting().is_some() {
        Some(theme::INFO)
    } else {
        app.mapping.progress().map(|_| theme::TRACK)
    };
    let dot = news.map(|color| {
        container(
            container(Space::new())
                .width(8)
                .height(8)
                .style(theme::solid(color, theme::PILL)),
        )
        .align_right(AVATAR)
    });
    button(
        row![
            stack![picture].push(dot),
            text(ui::ellipsize(name, 16))
                .size(theme::T_BODY)
                .font(theme::MEDIUM),
            ui::icon(Icon::ChevronDown, 14.0, theme::alpha(theme::TEXT, 0.5)),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
    .height(ITEM)
    .padding([4.0, theme::S2])
    .style(theme::bar_item)
    .on_press(Message::ToggleMenu)
    .into()
}

/// Height of an entry.
const ITEM: f32 = 32.0;

/// The glass of the pill for what lies behind it.
fn surface(app: &App) -> Glass {
    let window = |height: f32, scrolled: f32| Rectangle {
        x: 0.0,
        y: -scrolled,
        width: app.size.width,
        height,
    };
    let scrolled = app.scroll_of(if app.shown_detail().is_some() {
        ui::DETAIL_SCROLL
    } else {
        ui::PAGE_SCROLL
    });
    let picture = if let Some(detail) = app.shown_detail() {
        detail
            .item
            .has_backdrop
            .then_some((detail.item.id.as_str(), library::BACKDROP_HEIGHT))
    } else if app.page == Page::Home && !home::shows_clip(app) {
        home::banner_picture(app)
    } else {
        None
    };
    // Once the picture has scrolled away or faded out below the bar, nothing is left to blur.
    let frost = picture
        .map(|(id, height)| (id, window(height, scrolled)))
        .filter(|(_, area)| area.y + area.height * 0.7 > TOP + PILL)
        .and_then(|(id, area)| {
            let frost = app.images.get(&ImageKey::Frost(id.to_owned()))?;
            Some((frost.clone(), area))
        });
    let clear = app.runs_under_bar() && scrolled <= SCROLLED;
    let (tint, frost, area) = match frost {
        Some((frost, area)) => (if clear { CLEAR } else { MOVED }, Some(frost), area),
        None => (
            if clear { CLEAR_SHARP } else { MOVED_SHARP },
            None,
            Rectangle::with_size(Size::ZERO),
        ),
    };
    Glass { tint, frost, area }
}

/// What lies on the glass.
fn entries(app: &App) -> Element<'_, Message> {
    let named = app.size.width >= NAMED;
    let home = button(container(ui::icon(Icon::Knot, 22.0, theme::TEXT)).center(24))
        .padding(0)
        .style(theme::bare)
        .on_press(Message::Navigate(Page::Home));
    let kura = app.auth.kura.is_some();
    let areas = AREAS
        .iter()
        .filter(|area| kura || !area.pages[0].0.needs_kura())
        .map(|area| {
            let label = named.then(|| text(area.name).size(theme::T_BODY).font(theme::MEDIUM));
            button(
                container(
                    row![ui::icon(area.icon, 16.0, theme::TEXT)]
                        .push(label)
                        .spacing(6)
                        .align_y(Center),
                )
                .center_y(Fill),
            )
            .height(ITEM)
            .padding([0.0, 10.0])
            .style(theme::bar_item)
            .on_press(Message::Navigate(area.pages[0].0))
            .into()
        });
    container(
        row![home, row(areas).spacing(2), account(app)]
            .spacing(theme::S2)
            .align_y(Center),
    )
    .height(PILL)
    .padding([0.0, theme::S4])
    .align_y(Center)
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    container(motion::glass(entries(app), surface(app)))
        .center_x(Fill)
        .padding(iced::padding::top(TOP))
        .into()
}

/// Whether a service is connected: its dot in colour, or its name struck out.
fn login<'a>(service: &'a str, user: Option<&'a str>, cord: Color) -> Element<'a, Message> {
    let connected = user.is_some();
    let (dot, words) = if connected {
        (cord, theme::TEXT_2)
    } else {
        (theme::alpha(theme::TEXT_3, 0.5), theme::TEXT_3)
    };
    let name = rich_text([span::<(), _>(service).strikethrough(!connected)])
        .size(theme::T_LABEL)
        .color(words);
    let line = row![
        container(Space::new())
            .width(7)
            .height(7)
            .style(theme::solid(dot, theme::PILL)),
        name,
    ]
    .spacing(6)
    .align_y(Center);
    ui::with_tip(line, user.unwrap_or("Not connected"))
}

/// The open account menu below the right end of the pill. A click anywhere else closes it.
pub fn menu(app: &App) -> Option<Element<'_, Message>> {
    if !app.menu {
        return None;
    }
    let entry = |icon, color, name: String, message| {
        button(
            row![ui::icon(icon, 16.0, color), text(name).size(theme::T_BODY),]
                .spacing(theme::S3)
                .align_y(Center),
        )
        .width(Fill)
        .padding([theme::S2, theme::S3])
        .style(theme::row_button)
        .on_press(message)
    };
    let plain = |icon, name: &str, message| entry(icon, theme::TEXT_2, name.to_owned(), message);
    let logins = row![
        login("Jellyfin", app.auth.jellyfin_user.as_deref(), theme::WATCH),
        ui::spacer(),
        login(
            "AniList",
            app.auth.anilist_logged_in.then(|| app
                .auth
                .anilist_user
                .as_deref()
                .unwrap_or("Connected")),
            theme::TRACK
        ),
        ui::spacer(),
        login(
            "Kura",
            app.auth.kura.as_ref().map(|account| account.name.as_str()),
            theme::KURA
        ),
    ];
    let build = |value: String| {
        text(value)
            .size(theme::T_CAPTION)
            .font(theme::MONO)
            .color(theme::TEXT_3)
    };
    let build = row![
        build(format!("v{VERSION}")),
        ui::spacer(),
        build(COMMIT.to_owned())
    ];
    let update = app.updates.waiting().map(|version| {
        entry(
            Icon::Download,
            theme::INFO,
            format!("Update to {version}"),
            Message::Settings(settings::Msg::Tab(settings::Tab::Overview)),
        )
    });
    let matching = app.mapping.progress().map(|(done, total)| {
        container(
            column![
                ui::muted(format!("Matching {done} of {total}")),
                ui::bar(done as f32 / total.max(1) as f32, theme::TRACK, 3.0),
            ]
            .spacing(6),
        )
        .padding([theme::S2, theme::S3])
    });
    let card = container(
        column![]
            .push(update)
            .push(matching)
            .push(plain(
                Icon::Settings,
                "Settings",
                Message::Navigate(Page::Settings),
            ))
            .push(plain(Icon::Sync, "Refresh", Message::Refresh))
            .push(plain(
                Icon::Star,
                "What's new",
                Message::WhatsNew(whats_new::Msg::Open),
            ))
            .push(plain(
                Icon::Question,
                "Keyboard shortcuts",
                Message::ToggleHelp,
            ))
            .push(ui::divider())
            .push(container(logins).padding([theme::S2, theme::S3]))
            .push(ui::divider())
            .push(container(build).padding([theme::S1, theme::S3]))
            .spacing(theme::S1),
    )
    .width(MENU_WIDTH)
    .padding(theme::S2)
    .style(theme::dialog);
    let outside =
        opaque(mouse_area(Space::new().width(Fill).height(Fill)).on_press(Message::ToggleMenu));
    // The entries once more on top, so the card lines up with the pill whatever its width.
    let card = motion::pop(opaque(card), Vector::new(0.0, -14.0));
    let placed = container(
        column![entries(app), card]
            .spacing(theme::S1)
            .align_x(Right),
    )
    .center_x(Fill)
    .padding(Padding {
        top: TOP,
        ..Padding::ZERO
    });
    Some(stack![outside, placed].into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_but_settings_belongs_to_one_area() {
        for (page, _) in crate::app::NAVIGATION {
            let areas = AREAS
                .iter()
                .filter(|area| area.index(page).is_some())
                .count();
            assert_eq!(areas, usize::from(page != Page::Settings), "{page:?}");
        }
    }
}
