//! Navigation: one floating pill with everything in it, from the logo over the areas of the app
//! to the account and its menu. Every page scrolls underneath. The pages of an area are tabs
//! at the top of the page itself.

use iced::widget::{
    Space, button, column, container, mouse_area, opaque, rich_text, row, span, stack, text,
};
use iced::{Center, Color, Element, Fill, Padding, Rectangle, Size, Vector};

use crate::app::{App, COMMIT, Message, Page, VERSION};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::motion::{self, Glass, Marker};
use crate::{home, library, logo, theme, ui, whats_new};

/// Room a page leaves at the top, so its content starts below the bar.
pub const HEIGHT: f32 = 84.0;
/// Gap between the window and the pill, and the height of the pill.
const TOP: f32 = 12.0;
const PILL: f32 = 52.0;
/// Below this window width the areas show as icons only.
const NAMED: f32 = 760.0;
const MENU_WIDTH: f32 = 264.0;
const AVATAR: f32 = 28.0;
const NAME_MAX: usize = 14;

/// How dark the glass is over a large picture, over one without a blurred copy, and over
/// anything else.
const CLEAR: f32 = 0.38;
const TINTED: f32 = 0.55;
const DARK: f32 = 0.88;

/// An area of the app with the pages it holds. The first is the one the pill opens.
struct Area {
    name: &'static str,
    icon: Icon,
    cord: Color,
    /// Width in the pill with and without the name.
    width: f32,
    pages: &'static [(Page, &'static str, Icon)],
}

const ICON_WIDTH: f32 = 46.0;

const AREAS: [Area; 4] = [
    Area {
        name: "Home",
        icon: Icon::Home,
        cord: theme::WATCH,
        width: 98.0,
        pages: &[(Page::Home, "Home", Icon::Home)],
    },
    Area {
        name: "Library",
        icon: Icon::Library,
        cord: theme::WATCH,
        width: 106.0,
        // Their tabs are the libraries themselves, see `library::tabs`.
        pages: &[
            (Page::Library, "All titles", Icon::Library),
            (Page::Downloads, "Downloads", Icon::Download),
        ],
    },
    Area {
        name: "AniList",
        icon: Icon::List,
        cord: theme::TRACK,
        width: 104.0,
        pages: &[
            (Page::AniList, "Lists", Icon::List),
            (Page::Profile, "Profile", Icon::Profile),
            (Page::Mapping, "Mapping", Icon::Knot),
            (Page::Sync, "Sync", Icon::Sync),
        ],
    },
    Area {
        name: "Kura",
        icon: Icon::Storehouse,
        cord: theme::KURA,
        width: 92.0,
        pages: &[
            (Page::KuraDiscover, "Discover", Icon::Search),
            (Page::KuraCalendar, "Calendar", Icon::Calendar),
            (Page::KuraRequests, "Requests", Icon::Inbox),
        ],
    },
];

impl Area {
    fn index(&self, page: Page) -> Option<usize> {
        self.pages.iter().position(|(p, ..)| *p == page)
    }

    fn holds(&self, page: Page) -> bool {
        self.index(page).is_some()
    }

    fn of(page: Page) -> Option<&'static Self> {
        AREAS.iter().find(|area| area.holds(page))
    }

    fn width(&self, app: &App) -> f32 {
        if app.size.width >= NAMED {
            self.width
        } else {
            ICON_WIDTH
        }
    }
}

fn areas(app: &App) -> impl Iterator<Item = &'static Area> {
    let kura = app.auth.kura.is_some();
    AREAS
        .iter()
        .filter(move |area| kura || !area.pages[0].0.needs_kura())
}

/// The tabs for the pages of the current area. Home and Settings have none, and the library
/// brings its own.
pub fn tabs(app: &App) -> Option<Element<'_, Message>> {
    let area = Area::of(app.page).filter(|area| area.pages.len() > 1)?;
    if area.holds(Page::Library) {
        return None;
    }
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

fn account_name(app: &App) -> &str {
    app.auth
        .jellyfin_user
        .as_deref()
        .or(app.auth.anilist_user.as_deref())
        .unwrap_or("Account")
}

/// Width of the account button. It is fixed, so the menu can line up with the pill.
fn account_width(app: &App) -> f32 {
    let letters = account_name(app).chars().count().min(NAME_MAX);
    AVATAR + 56.0 + letters as f32 * 9.0
}

/// The user with the picture from Jellyfin. It opens the menu.
fn account(app: &App) -> Element<'_, Message> {
    let name = account_name(app);
    let key = app.auth.jellyfin_user.as_deref().map(|user| {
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
                .width(9)
                .height(9)
                .style(theme::solid(color, theme::PILL)),
        )
        .align_right(AVATAR)
    });
    let active = app.menu || app.page == Page::Settings;
    button(
        row![
            stack![picture].push(dot),
            text(ui::ellipsize(name, NAME_MAX))
                .size(theme::T_BODY)
                .font(theme::MEDIUM)
                .wrapping(text::Wrapping::None)
                .width(Fill),
            ui::icon(Icon::ChevronDown, 14.0, theme::TEXT_3),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
    .width(account_width(app))
    .padding([5.0, 10.0])
    .style(theme::account(active))
    .on_press(Message::ToggleMenu)
    .into()
}

const LOGO: f32 = 32.0;
const GAP: f32 = theme::S1;
const EDGE: f32 = theme::S2;

/// Width of the whole pill, from the fixed widths of its parts.
fn width(app: &App) -> f32 {
    let parts: Vec<f32> = areas(app).map(|area| area.width(app)).collect();
    // One gap after each area, one after the logo.
    let gaps = GAP * (parts.len() as f32 + 1.0);
    2.0 * EDGE + LOGO + theme::S1 + gaps + parts.iter().sum::<f32>() + account_width(app)
}

/// The glass of the pill for what lies behind it.
fn surface(app: &App) -> Glass {
    let window = |height: f32, scrolled: f32| Rectangle {
        x: 0.0,
        y: -scrolled,
        width: app.size.width,
        height,
    };
    let behind = if let Some(detail) = app.shown_detail() {
        detail.item.has_backdrop.then(|| {
            (
                detail.item.id.as_str(),
                window(library::BACKDROP_HEIGHT, app.scroll_of(ui::DETAIL_SCROLL)),
            )
        })
    } else if app.page == Page::Home {
        home::banner_picture(app)
            .map(|(id, height)| (id, window(height, app.scroll_of(ui::PAGE_SCROLL))))
    } else {
        None
    };
    // Once the picture has scrolled away or faded out below the bar, the glass is dark.
    let behind = behind.filter(|(_, area)| area.y + area.height * 0.7 > TOP + PILL);
    let Some((id, area)) = behind else {
        return Glass {
            tint: if app.runs_under_bar() && app.scroll_of(ui::PAGE_SCROLL) < PILL {
                TINTED
            } else {
                DARK
            },
            frost: None,
            area: Rectangle::with_size(Size::ZERO),
        };
    };
    let frost = app
        .images
        .get(&ImageKey::Frost(id.to_owned()))
        .filter(|_| !home::shows_clip(app))
        .cloned();
    Glass {
        tint: if frost.is_some() { CLEAR } else { TINTED },
        frost,
        area,
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let named = app.size.width >= NAMED;
    let home = button(logo::mark(LOGO))
        .padding(0)
        .style(theme::bare)
        .on_press(Message::Navigate(Page::Home));
    let active = areas(app).position(|area| area.holds(app.page));
    let previous = areas(app).position(|area| area.holds(app.previous));
    let items = areas(app).map(|area| {
        let active = area.holds(app.page);
        let tint = if active { area.cord } else { theme::TEXT_2 };
        let label = named.then(|| text(area.name).size(theme::T_BODY).font(theme::MEDIUM));
        button(
            row![ui::icon(area.icon, 17.0, tint)]
                .push(label)
                .spacing(theme::S2)
                .align_y(Center),
        )
        .width(area.width(app))
        .padding([8.0, 14.0])
        .style(theme::pill_item(active))
        .on_press(Message::Navigate(area.pages[0].0))
        .into()
    });
    let items = motion::marked(
        row(items).spacing(GAP),
        Marker {
            on: active,
            from: previous,
            fill: theme::alpha(theme::TEXT, 0.13),
            radius: theme::PILL,
        },
    );
    let pill = container(
        row![home, Space::new().width(theme::S1), items, account(app)]
            .spacing(GAP)
            .align_y(Center),
    )
    .width(width(app))
    .height(PILL)
    .padding([0.0, EDGE])
    .align_y(Center);
    container(motion::glass(pill, surface(app)))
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
            Message::Navigate(Page::Settings),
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
    let right = (app.size.width + width(app)) / 2.0;
    let placed = container(motion::pop(opaque(card), Vector::new(0.0, -14.0))).padding(Padding {
        top: TOP + PILL + theme::S2,
        right: 0.0,
        bottom: 0.0,
        left: (right - MENU_WIDTH).max(theme::S2),
    });
    Some(stack![outside, placed].into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_but_settings_belongs_to_one_area() {
        for (page, _) in crate::app::NAVIGATION {
            let areas = AREAS.iter().filter(|area| area.holds(page)).count();
            assert_eq!(areas, usize::from(page != Page::Settings), "{page:?}");
        }
    }
}
