//! Navigation: a floating pill with the areas of the app, the pages of the current area on
//! the left, and the account menu on the right. Pages with a large picture run underneath.

use iced::widget::{
    Space, button, column, container, mouse_area, opaque, rich_text, row, span, stack, text,
};
use iced::{Center, Color, Element, Fill, Right};

use crate::app::{App, COMMIT, Message, Page, VERSION};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{logo, theme, ui, updates, whats_new};

/// Height the bar takes on pages that start below it.
const HEIGHT: f32 = 64.0;
/// Second line of the bar in a narrow window.
const SECOND_LINE: f32 = 44.0;
/// From this window width on, the pages of an area fit beside the pill.
const ONE_LINE: f32 = 1200.0;
const MENU_WIDTH: f32 = 264.0;
const AVATAR: f32 = 34.0;

/// An area of the app with the pages it holds. The first is the one the pill opens.
struct Area {
    name: &'static str,
    icon: Icon,
    cord: Color,
    pages: &'static [(Page, &'static str)],
}

const AREAS: [Area; 4] = [
    Area {
        name: "Home",
        icon: Icon::Home,
        cord: theme::WATCH,
        pages: &[(Page::Home, "Home")],
    },
    Area {
        name: "Library",
        icon: Icon::Library,
        cord: theme::WATCH,
        pages: &[
            (Page::Library, "All titles"),
            (Page::Downloads, "Downloads"),
        ],
    },
    Area {
        name: "AniList",
        icon: Icon::List,
        cord: theme::TRACK,
        pages: &[
            (Page::AniList, "Lists"),
            (Page::Profile, "Profile"),
            (Page::Mapping, "Mapping"),
            (Page::Sync, "Sync"),
        ],
    },
    Area {
        name: "Kura",
        icon: Icon::Storehouse,
        cord: theme::KURA,
        pages: &[
            (Page::KuraDiscover, "Discover"),
            (Page::KuraCalendar, "Calendar"),
            (Page::KuraRequests, "Requests"),
        ],
    },
];

impl Area {
    fn holds(&self, page: Page) -> bool {
        self.pages.iter().any(|(p, _)| *p == page)
    }

    fn of(page: Page) -> Option<&'static Self> {
        AREAS.iter().find(|area| area.holds(page))
    }
}

fn one_line(app: &App) -> bool {
    app.size.width >= ONE_LINE
}

/// Room a page leaves at the top when its content must not run under the bar.
pub fn height(app: &App) -> f32 {
    let pages = Area::of(app.page).map_or(1, |area| area.pages.len());
    if one_line(app) || pages < 2 {
        HEIGHT
    } else {
        HEIGHT + SECOND_LINE
    }
}

/// The areas, floating in the middle.
fn pill(app: &App) -> Element<'_, Message> {
    let areas = AREAS
        .iter()
        .filter(|area| app.auth.kura.is_some() || !area.pages[0].0.needs_kura())
        .map(|area| {
            let active = area.holds(app.page);
            let tint = if active { area.cord } else { theme::TEXT_2 };
            button(
                row![
                    ui::icon(area.icon, 16.0, tint),
                    text(area.name).size(theme::T_BODY).font(theme::MEDIUM),
                ]
                .spacing(theme::S2)
                .align_y(Center),
            )
            .padding([7.0, 14.0])
            .style(theme::pill_item(active))
            .on_press(Message::Navigate(area.pages[0].0))
            .into()
        });
    container(row(areas).spacing(2))
        .padding(theme::S1)
        .style(theme::bar)
        .into()
}

/// The pages of the current area. An area with a single page needs none.
fn pages(app: &App) -> Option<Element<'_, Message>> {
    let area = Area::of(app.page).filter(|area| area.pages.len() > 1)?;
    let items = area.pages.iter().map(|(page, name)| {
        button(text(*name).size(theme::T_SMALL).font(theme::MEDIUM))
            .padding([6.0, 12.0])
            .style(theme::pill_item(*page == app.page))
            .on_press(Message::Navigate(*page))
            .into()
    });
    Some(
        container(row(items).spacing(2))
            .padding(3)
            .style(theme::bar)
            .into(),
    )
}

/// The user's picture from Jellyfin. It opens the menu.
fn account(app: &App) -> Element<'_, Message> {
    let user = app.auth.jellyfin_user.as_deref();
    let key = user.map(|user| {
        let server = app.auth.jellyfin_url.as_deref().unwrap_or_default();
        ImageKey::Avatar(format!("{user}@{server}"))
    });
    let name = user.or(app.auth.anilist_user.as_deref()).unwrap_or("?");
    button(ui::avatar(
        &app.images,
        key,
        name,
        AVATAR,
        Message::WantImage,
    ))
    .padding(3)
    .style(theme::ringed(app.menu || app.page == Page::Settings))
    .on_press(Message::ToggleMenu)
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let wide = one_line(app);
    let home = button(logo::mark(34.0))
        .padding(0)
        .style(theme::bare)
        .on_press(Message::Navigate(Page::Home));
    let mut left = row![home].spacing(theme::S3).align_y(Center);
    if wide {
        left = left.push(pages(app));
    }
    let matching = app.mapping.progress().map(|(done, total)| {
        container(
            text(format!("Matching {done} of {total}"))
                .size(theme::T_LABEL)
                .color(theme::TEXT_2),
        )
        .padding([7.0, 12.0])
        .style(theme::bar)
    });
    let right = row![]
        .push(matching.filter(|_| wide))
        .push(updates::badge(&app.updates))
        .push(account(app))
        .spacing(theme::S2)
        .align_y(Center);
    let line = row![
        container(left).width(Fill),
        pill(app),
        container(right).width(Fill).align_x(Right),
    ]
    .align_y(Center)
    .height(HEIGHT);
    let second = pages(app)
        .filter(|_| !wide)
        .map(|pages| container(pages).center_x(Fill).height(SECOND_LINE));
    container(column![line].push(second))
        .padding([0.0, ui::PAGE_PADDING])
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

/// The open account menu. A click anywhere else closes it.
pub fn menu(app: &App) -> Option<Element<'_, Message>> {
    if !app.menu {
        return None;
    }
    let entry = |icon, name, message| {
        button(
            row![
                ui::icon(icon, 16.0, theme::TEXT_2),
                text(name).size(theme::T_BODY),
            ]
            .spacing(theme::S3)
            .align_y(Center),
        )
        .width(Fill)
        .padding([theme::S2, theme::S3])
        .style(theme::row_button)
        .on_press(message)
    };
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
    let card = container(
        column![
            entry(
                Icon::Settings,
                "Settings",
                Message::Navigate(Page::Settings)
            ),
            entry(Icon::Sync, "Refresh", Message::Refresh),
            entry(
                Icon::Star,
                "What's new",
                Message::WhatsNew(whats_new::Msg::Open)
            ),
            entry(Icon::Question, "Keyboard shortcuts", Message::ToggleHelp),
            ui::divider(),
            container(logins).padding([theme::S2, theme::S3]),
            ui::divider(),
            container(build).padding([theme::S1, theme::S3]),
        ]
        .spacing(theme::S1),
    )
    .width(MENU_WIDTH)
    .padding(theme::S2)
    .style(theme::dialog);
    let outside =
        opaque(mouse_area(Space::new().width(Fill).height(Fill)).on_press(Message::ToggleMenu));
    let placed = container(opaque(card))
        .width(Fill)
        .align_x(Right)
        .padding(iced::Padding {
            top: HEIGHT - 4.0,
            right: ui::PAGE_PADDING,
            bottom: 0.0,
            left: 0.0,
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
