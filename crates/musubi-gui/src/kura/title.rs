//! The dialog of a title: what it is, and which part of it to ask for.

use std::collections::BTreeSet;

use iced::widget::{Row, column, container, row};
use iced::{Center, Element, Fill};
use musubi_core::domain::{KuraLanguage, KuraOrder, KuraPick, KuraTitle, kura_episode_code};

use super::{Msg, SeriesKey, in_library, want};
use crate::app::{App, Message};
use crate::{theme, ui};

const COVER: (f32, f32) = (172.0, 258.0);
/// What fits next to the cover.
const STORY: usize = 420;

pub struct State {
    title: KuraTitle,
    /// The episode the title was found by, e.g. in the calendar.
    episode: Option<(u32, u32)>,
    /// Only that episode is wanted.
    single: bool,
    /// Without a season, and without the single episode, the whole title is meant.
    seasons: BTreeSet<u32>,
    language: Option<KuraLanguage>,
    pub sending: bool,
    pub error: Option<String>,
}

impl State {
    pub fn new(title: KuraTitle, episode: Option<(u32, u32)>) -> Self {
        Self {
            title,
            episode,
            single: episode.is_some(),
            seasons: BTreeSet::new(),
            language: None,
            sending: false,
            error: None,
        }
    }

    pub fn key(&self) -> SeriesKey {
        (self.title.site.clone(), self.title.slug.clone())
    }

    pub fn is(&self, key: &SeriesKey) -> bool {
        self.title.site == key.0 && self.title.slug == key.1
    }

    pub fn can_send(&self) -> bool {
        !self.sending
    }

    pub fn choose(&mut self, choice: &Msg) {
        match choice {
            Msg::WholeTitle => {
                self.single = false;
                self.seasons.clear();
            }
            Msg::Episode => {
                self.single = true;
                self.seasons.clear();
            }
            Msg::Season(season) => {
                self.single = false;
                if !self.seasons.remove(season) {
                    self.seasons.insert(*season);
                }
            }
            Msg::Language(language) => self.language = *language,
            _ => {}
        }
    }

    pub fn order(&self) -> KuraOrder {
        let episodes: Vec<(u32, u32)> = self.episode.filter(|_| self.single).into_iter().collect();
        KuraOrder {
            site: self.title.site.clone(),
            slug: self.title.slug.clone(),
            pick: KuraPick {
                all: episodes.is_empty() && self.seasons.is_empty(),
                seasons: self.seasons.iter().copied().collect(),
                episodes,
            },
            language: self.language,
        }
    }
}

fn choices<'a>(name: &'a str, chips: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
    column![
        ui::label(name),
        Row::with_children(chips)
            .spacing(theme::S2)
            .wrap()
            .vertical_spacing(theme::S2),
    ]
    .spacing(theme::S2)
    .into()
}

pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let state = app.kura.title.as_ref()?;
    let series = app.kura.series.get(&state.key());
    let admin = app.auth.kura.as_ref().is_some_and(|account| account.admin);

    let story = match series {
        Some(series) if series.description.is_empty() => ui::muted("No description."),
        Some(series) => ui::muted(ui::ellipsize(&series.description, STORY)),
        None if state.error.is_some() => ui::muted(""),
        None => ui::muted("Loading the title…"),
    };
    let mut facts = column![
        row![ui::tag(state.title.site.name(), theme::KURA)]
            .push(state.title.downloaded.then(in_library))
            .spacing(theme::S2)
            .align_y(Center),
        story,
    ]
    .spacing(theme::S3)
    .width(Fill);
    if let Some(error) = &state.error {
        facts = facts.push(ui::error_line(error.as_str()));
    }
    let head = row![
        ui::picture(
            &app.images,
            app.kura.cover_of(&state.title),
            COVER.0,
            COVER.1,
            want
        ),
        facts
    ]
    .spacing(theme::S4);

    let chip = |label: String, active, msg| ui::chip(label, active, msg, theme::KURA);
    let mut parts = Vec::new();
    if let Some((season, number)) = state.episode {
        let label = format!("Only {}", kura_episode_code(season, number));
        parts.push(chip(label, state.single, Msg::Episode));
    }
    let whole = !state.single && state.seasons.is_empty();
    parts.push(chip("Whole title".to_owned(), whole, Msg::WholeTitle));
    for &season in series.map_or(&[][..], |s| &s.seasons) {
        let label = if season == 0 {
            "Films".to_owned()
        } else {
            format!("Season {season}")
        };
        let active = state.seasons.contains(&season);
        parts.push(chip(label, active, Msg::Season(season)));
    }
    let mut spoken = vec![chip(
        "Kura decides".to_owned(),
        state.language.is_none(),
        Msg::Language(None),
    )];
    spoken.extend(KuraLanguage::ALL.map(|language| {
        chip(
            language.label().to_owned(),
            state.language == Some(language),
            Msg::Language(Some(language)),
        )
    }));

    let action: Element<'_, Msg> = if state.sending {
        ui::muted("Sending…")
    } else {
        ui::primary(if admin { "Download" } else { "Request" }, Msg::Order)
    };
    let hint = if admin {
        "Goes straight into Kura's queue."
    } else {
        "An admin of your Kura server decides on it."
    };
    let actions = row![
        container(ui::muted(hint)).width(Fill),
        ui::quiet("Close", Msg::Close),
        action,
    ]
    .spacing(theme::S2)
    .align_y(Center);
    let body: Element<'_, Msg> = column![
        head,
        choices("What", parts),
        choices("Language", spoken),
        ui::divider(),
        actions,
    ]
    .spacing(theme::S4)
    .into();
    Some(ui::modal(
        ui::ellipsize(&state.title.title, 100),
        680.0,
        body.map(Message::Kura),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use musubi_core::domain::KuraSite;

    #[test]
    fn a_choice_replaces_what_it_excludes() {
        let title = KuraTitle {
            site: KuraSite::aniworld(),
            slug: "a".into(),
            title: "A".into(),
            cover_url: None,
            downloaded: false,
            aliases: vec![],
        };
        let mut state = State::new(title, Some((1, 8)));
        assert_eq!(state.order().pick.episodes, [(1, 8)]);

        state.choose(&Msg::Season(2));
        state.choose(&Msg::Season(1));
        let pick = state.order().pick;
        assert_eq!(pick.seasons, [1, 2]);
        assert!(pick.episodes.is_empty() && !pick.all);

        state.choose(&Msg::Season(1));
        state.choose(&Msg::Season(2));
        assert!(state.order().pick.all, "no season left means the whole");

        state.choose(&Msg::Episode);
        assert!(!state.order().pick.all);
        state.choose(&Msg::WholeTitle);
        assert!(state.order().pick.all && state.order().pick.episodes.is_empty());
    }
}
