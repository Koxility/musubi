//! Titles, releases, requests and downloads of a Kura server.
//!
//! Kura may add fields and values at any time, so unknown ones are accepted here.

use serde::{Deserialize, Serialize};

/// A site Kura reads, by the name its API uses, e.g. `aniworld`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KuraSite(pub String);

impl KuraSite {
    /// The only site with a calendar.
    pub fn aniworld() -> Self {
        Self("aniworld".to_owned())
    }

    /// The name people know the site by.
    pub fn name(&self) -> &str {
        match self.0.as_str() {
            "aniworld" => "AniWorld",
            "serienstream" => "SerienStream",
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KuraLanguage {
    GermanDub,
    GermanSub,
    EnglishSub,
    English,
    #[serde(other)]
    Unknown,
}

impl KuraLanguage {
    /// The languages a request can name.
    pub const ALL: [Self; 4] = [
        Self::GermanDub,
        Self::GermanSub,
        Self::EnglishSub,
        Self::English,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GermanDub => "German dub",
            Self::GermanSub => "German sub",
            Self::EnglishSub => "English sub",
            Self::English => "English",
            Self::Unknown => "Other",
        }
    }
}

/// The Kura account an API key belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KuraAccount {
    pub name: String,
    /// Admins download directly; everyone else asks them with a request.
    pub admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KuraTitle {
    pub site: KuraSite,
    pub slug: String,
    pub title: String,
    pub cover_url: Option<String>,
    /// At least one episode is in a library of the server.
    #[serde(default)]
    pub downloaded: bool,
    /// Other names; only the full list of a site has them.
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KuraSeries {
    pub summary: KuraTitle,
    #[serde(default)]
    pub description: String,
    /// Season 0 holds films and specials.
    #[serde(default)]
    pub seasons: Vec<u32>,
}

/// An episode a site published recently.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KuraRelease {
    pub site: KuraSite,
    pub slug: String,
    pub title: String,
    pub season: u32,
    pub number: u32,
    pub language: Option<KuraLanguage>,
    /// As the site shows it, e.g. `21.11.2026 19:05`.
    #[serde(default)]
    pub released: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CalendarDay {
    /// 1 is Monday, 7 Sunday.
    pub weekday: u8,
    /// `21.11.2026`.
    pub date: String,
    #[serde(default)]
    pub today: bool,
    #[serde(default)]
    pub entries: Vec<CalendarEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CalendarEntry {
    pub slug: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub season: u32,
    pub number: u32,
    /// `13:40`, approximate and in German time.
    #[serde(default)]
    pub time: String,
    pub language: Option<KuraLanguage>,
    /// Out already.
    #[serde(default)]
    pub online: bool,
}

/// What of a title comes out at one time, in every language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarCard {
    pub entry: CalendarEntry,
    /// Nearly always one episode. Without a time, all of a season stand together.
    pub numbers: Vec<u32>,
    pub languages: Vec<KuraLanguage>,
}

/// What the site writes when it does not know the time.
const NO_TIME: &str = "23:59";

impl CalendarEntry {
    /// When it comes out, unless the site has no idea.
    pub fn known_time(&self) -> Option<&str> {
        Some(self.time.as_str()).filter(|time| !time.is_empty() && *time != NO_TIME)
    }
}

/// Everything a site published lately of one season, as one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseCard {
    /// The latest of them.
    pub release: KuraRelease,
    pub numbers: Vec<u32>,
    pub languages: Vec<KuraLanguage>,
}

/// One card per season of a title, in the order the site lists them. The site has a line of
/// its own for each episode in each language.
pub fn release_cards(releases: &[KuraRelease]) -> Vec<ReleaseCard> {
    let mut cards: Vec<ReleaseCard> = Vec::new();
    for release in releases {
        let same = |card: &&mut ReleaseCard| {
            let first = &card.release;
            (&first.site, &first.slug, first.season)
                == (&release.site, &release.slug, release.season)
        };
        match cards.iter_mut().find(same) {
            Some(card) => {
                insert(&mut card.numbers, release.number);
                add_language(&mut card.languages, release.language);
            }
            None => cards.push(ReleaseCard {
                release: release.clone(),
                numbers: vec![release.number],
                languages: release.language.into_iter().collect(),
            }),
        }
    }
    for card in &mut cards {
        in_order(&mut card.languages);
    }
    cards
}

fn insert(numbers: &mut Vec<u32>, number: u32) {
    if let Err(place) = numbers.binary_search(&number) {
        numbers.insert(place, number);
    }
}

fn add_language(languages: &mut Vec<KuraLanguage>, language: Option<KuraLanguage>) {
    if let Some(language) = language.filter(|language| !languages.contains(language)) {
        languages.push(language);
    }
}

/// Languages in the same order on every card.
fn in_order(languages: &mut [KuraLanguage]) {
    let place = |language: &KuraLanguage| KuraLanguage::ALL.iter().position(|l| l == language);
    languages.sort_by_key(|language| place(language).unwrap_or(KuraLanguage::ALL.len()));
}

impl CalendarDay {
    pub fn weekday_name(&self) -> &'static str {
        const NAMES: [&str; 7] = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        NAMES
            .get(usize::from(self.weekday).wrapping_sub(1))
            .copied()
            .unwrap_or("Day")
    }

    /// One card per episode and time, the earliest first and those without a time last; the
    /// site lists each language on its own.
    pub fn cards(&self) -> Vec<CalendarCard> {
        let mut cards: Vec<CalendarCard> = Vec::new();
        for entry in &self.entries {
            let same = cards.iter_mut().find(|card| {
                let e = &card.entry;
                (&e.slug, e.season, e.known_time())
                    == (&entry.slug, entry.season, entry.known_time())
                    && (e.number == entry.number || entry.known_time().is_none())
            });
            match same {
                Some(card) => {
                    card.entry.online |= entry.online;
                    insert(&mut card.numbers, entry.number);
                    add_language(&mut card.languages, entry.language);
                }
                None => cards.push(CalendarCard {
                    entry: entry.clone(),
                    numbers: vec![entry.number],
                    languages: entry.language.into_iter().collect(),
                }),
            }
        }
        for card in &mut cards {
            in_order(&mut card.languages);
        }
        cards.sort_by(|a, b| {
            let time = |card: &CalendarCard| {
                let time = card.entry.known_time().map(str::to_owned);
                (time.is_none(), time)
            };
            time(a).cmp(&time(b))
        });
        cards
    }
}

/// Several episodes of a season in short, e.g. `S1:E1–E3, E7`.
pub fn kura_episode_codes(season: u32, numbers: &[u32]) -> String {
    let mark = if season == 0 { "" } else { "E" };
    let mut parts: Vec<String> = Vec::new();
    for run in numbers.chunk_by(|a, b| a + 1 == *b) {
        parts.push(match run {
            [first, .., last] => format!("{mark}{first}–{mark}{last}"),
            [only] => format!("{mark}{only}"),
            [] => continue,
        });
    }
    let parts = parts.join(", ");
    if season == 0 {
        format!("Film {parts}")
    } else {
        format!("S{season}:{parts}")
    }
}

/// `S2:E7`, or `Film 3` for season 0.
pub fn kura_episode_code(season: u32, number: u32) -> String {
    if season == 0 {
        format!("Film {number}")
    } else {
        format!("S{season}:E{number}")
    }
}

/// Which episodes of a title are meant.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KuraPick {
    /// The whole title; the other fields are then empty.
    pub all: bool,
    pub seasons: Vec<u32>,
    /// `(season, episode)` pairs.
    pub episodes: Vec<(u32, u32)>,
}

impl KuraPick {
    /// In words, e.g. `Seasons 1, 2`.
    pub fn label(&self) -> String {
        if self.all {
            return "Whole title".to_owned();
        }
        let mut parts = Vec::new();
        let numbers: Vec<String> = self
            .seasons
            .iter()
            .filter(|season| **season > 0)
            .map(u32::to_string)
            .collect();
        match numbers.len() {
            0 => {}
            1 => parts.push(format!("Season {}", numbers[0])),
            _ => parts.push(format!("Seasons {}", numbers.join(", "))),
        }
        if self.seasons.contains(&0) {
            parts.push("Films".to_owned());
        }
        match self.episodes.as_slice() {
            [] => {}
            [(season, number)] => parts.push(kura_episode_code(*season, *number)),
            many => parts.push(format!("{} episodes", many.len())),
        }
        parts.join(" + ")
    }
}

/// What a request or a download asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KuraOrder {
    pub site: KuraSite,
    pub slug: String,
    pub pick: KuraPick,
    /// Without one, Kura's own order of languages decides.
    pub language: Option<KuraLanguage>,
}

/// What became of an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KuraOrdered {
    /// An admin has to accept it.
    Requested,
    /// So many episodes were new and are in the queue now.
    Queued(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestState {
    Open,
    Accepted,
    Rejected,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KuraRequest {
    pub id: i64,
    #[serde(default)]
    pub user_name: String,
    pub site: KuraSite,
    pub slug: String,
    pub series_title: String,
    #[serde(default)]
    pub picked: KuraPick,
    pub language: Option<KuraLanguage>,
    pub state: RequestState,
    /// Unix seconds.
    #[serde(default)]
    pub created_at: i64,
    /// False while nobody has said which title of a site is meant.
    #[serde(default = "yes")]
    pub matched: bool,
}

fn yes() -> bool {
    true
}

/// What an admin or the user who asked does with an open request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestAction {
    Accept,
    Reject,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KuraJob {
    pub episode: KuraEpisodeId,
    pub series_title: String,
    pub state: JobState,
    /// 0 to 1.
    #[serde(default)]
    pub progress: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KuraEpisodeId {
    pub site: KuraSite,
    pub slug: String,
    pub season: u32,
    pub number: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct KuraQueue {
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub jobs: Vec<KuraJob>,
}

/// All downloads of one title.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueTitle {
    pub site: KuraSite,
    pub slug: String,
    pub title: String,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    /// Codes of the episodes that download right now.
    pub running: Vec<String>,
    /// 0 to 1 over all episodes that were not cancelled.
    pub progress: f32,
    pub error: Option<String>,
}

impl QueueTitle {
    pub fn is_waiting(&self) -> bool {
        self.running.is_empty() && self.done + self.failed < self.total
    }
}

impl KuraQueue {
    /// One entry per title: what downloads first, then what waits, then what is over.
    pub fn titles(&self) -> Vec<QueueTitle> {
        let mut titles: Vec<QueueTitle> = Vec::new();
        for job in &self.jobs {
            if job.state == JobState::Cancelled {
                continue;
            }
            let id = &job.episode;
            let at = titles
                .iter()
                .position(|t| t.site == id.site && t.slug == id.slug)
                .unwrap_or_else(|| {
                    titles.push(QueueTitle {
                        site: id.site.clone(),
                        slug: id.slug.clone(),
                        title: job.series_title.clone(),
                        total: 0,
                        done: 0,
                        failed: 0,
                        running: Vec::new(),
                        progress: 0.0,
                        error: None,
                    });
                    titles.len() - 1
                });
            let title = &mut titles[at];
            title.total += 1;
            match job.state {
                JobState::Done => {
                    title.done += 1;
                    title.progress += 1.0;
                }
                JobState::Running => {
                    title.running.push(kura_episode_code(id.season, id.number));
                    title.progress += job.progress.clamp(0.0, 1.0) as f32;
                }
                JobState::Failed => {
                    title.failed += 1;
                    title.error = title.error.take().or_else(|| job.error.clone());
                }
                _ => {}
            }
        }
        for title in &mut titles {
            title.progress /= title.total.max(1) as f32;
        }
        titles.sort_by_key(|title| {
            if !title.running.is_empty() {
                0
            } else if title.is_waiting() {
                1
            } else {
                2
            }
        });
        titles
    }
}

/// Lowercase letters and digits with single spaces, without accents, so that
/// "Frieren – Nach dem Ende" is found by "frieren nach".
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        // What `İ` leaves behind in lowercase, and accents written as their own character.
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        if !c.is_alphanumeric() {
            gap = true;
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        match c {
            'à'..='å' | 'ā' => out.push('a'),
            'ç' => out.push('c'),
            'è'..='ë' | 'ē' => out.push('e'),
            'ì'..='ï' | 'ī' => out.push('i'),
            'ñ' => out.push('n'),
            'ò'..='ö' | 'ø' | 'ō' => out.push('o'),
            'ù'..='ü' | 'ū' => out.push('u'),
            'ß' => out.push_str("ss"),
            other => out.push(other),
        }
    }
    out
}

/// How well a name matches, lower is better.
fn rank(name: &str, query: &str) -> Option<u32> {
    let words = || query.split(' ');
    let starts_word = |word: &str| name.split(' ').any(|part| part.starts_with(word));
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(2)
    } else if name.contains(&format!(" {query}")) {
        Some(4)
    } else if words().all(starts_word) {
        Some(6)
    } else if words().all(|word| name.contains(word)) {
        Some(8)
    } else {
        None
    }
}

/// The full list of a site, its names prepared once for suggestions while typing.
#[derive(Debug, Clone, Default)]
pub struct KuraCatalog {
    /// Each title with its folded names, its own first.
    titles: Vec<(KuraTitle, Vec<String>)>,
}

impl KuraCatalog {
    pub fn new(titles: Vec<KuraTitle>) -> Self {
        let titles = titles
            .into_iter()
            .map(|title| {
                let names = std::iter::once(&title.title)
                    .chain(&title.aliases)
                    .map(|name| fold(name))
                    .collect();
                (title, names)
            })
            .collect();
        Self { titles }
    }

    /// The best titles for what was typed, best first: a title before its other names, then
    /// the better match, then the shorter title.
    pub fn suggest(&self, typed: &str, limit: usize) -> Vec<&KuraTitle> {
        let query = fold(typed);
        if query.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u32, usize, &KuraTitle)> = self
            .titles
            .iter()
            .filter_map(|(title, names)| {
                let score = names
                    .iter()
                    .enumerate()
                    .filter_map(|(i, name)| Some(rank(name, &query)? + u32::from(i > 0)))
                    .min()?;
                Some((score, title.title.len(), title))
            })
            .collect();
        found.sort_by_key(|(score, length, _)| (*score, *length));
        found
            .into_iter()
            .take(limit)
            .map(|(_, _, title)| title)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(name: &str, aliases: &[&str]) -> KuraTitle {
        KuraTitle {
            site: KuraSite::aniworld(),
            slug: name.to_lowercase(),
            title: name.to_owned(),
            cover_url: None,
            downloaded: false,
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    #[test]
    fn suggestions_ignore_accents_and_prefer_the_title() {
        let catalog = KuraCatalog::new(vec![
            title("Something Else", &["Frieren"]),
            title("Frieren – Nach dem Ende der Reise", &["Sousou no Frieren"]),
            title("Pokémon", &[]),
            title("Mädchen und Panzer", &[]),
        ]);
        let names = |typed| -> Vec<&str> {
            catalog
                .suggest(typed, 5)
                .iter()
                .map(|t| t.title.as_str())
                .collect()
        };
        // Typed in full, another name beats the start of a title.
        assert_eq!(names("frieren")[0], "Something Else");
        assert_eq!(names("frieren nach"), ["Frieren – Nach dem Ende der Reise"]);
        assert_eq!(names("reise frie"), ["Frieren – Nach dem Ende der Reise"]);
        assert_eq!(names("pokemon"), ["Pokémon"]);
        assert_eq!(names("madchen"), ["Mädchen und Panzer"]);
        assert!(names("–").is_empty());
        assert_eq!(catalog.suggest("e", 2).len(), 2);
    }

    #[test]
    fn unknown_values_and_fields_are_accepted() {
        let request: KuraRequest = serde_json::from_value(serde_json::json!({
            "id": 1, "site": "new-site", "slug": "x", "series_title": "X", "state": "parked",
            "language": "klingon", "surprise": true,
        }))
        .unwrap();
        assert_eq!(request.state, RequestState::Unknown);
        assert_eq!(request.language, Some(KuraLanguage::Unknown));
        assert_eq!(request.site.name(), "new-site");
        assert!(request.matched);
    }

    #[test]
    fn the_calendar_merges_the_languages_of_an_episode() {
        let entry = |language, online| CalendarEntry {
            slug: "a".into(),
            title: "A".into(),
            cover_url: None,
            season: 1,
            number: 2,
            time: "13:40".into(),
            language: Some(language),
            online,
        };
        let day = CalendarDay {
            weekday: 4,
            date: "24.12.2026".into(),
            today: true,
            entries: vec![
                entry(KuraLanguage::GermanDub, false),
                entry(KuraLanguage::GermanSub, true),
            ],
        };
        let cards = day.cards();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].entry.online);
        assert_eq!(cards[0].languages.len(), 2);
        assert_eq!(day.weekday_name(), "Thursday");

        // Without a time, the episodes of a title are one card at the end of the day.
        let unknown = |number| CalendarEntry {
            number,
            time: "23:59".into(),
            ..entry(KuraLanguage::EnglishSub, false)
        };
        let day = CalendarDay {
            entries: vec![unknown(7), unknown(1), entry(KuraLanguage::GermanSub, true)],
            ..day
        };
        let cards = day.cards();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].entry.known_time(), Some("13:40"));
        assert_eq!(cards[1].entry.known_time(), None);
        assert_eq!(cards[1].numbers, [1, 7]);
    }

    #[test]
    fn releases_of_a_season_are_one_card() {
        let release = |slug: &str, number, language| KuraRelease {
            site: KuraSite::aniworld(),
            slug: slug.into(),
            title: slug.to_uppercase(),
            season: 1,
            number,
            language: Some(language),
            released: "27.12.2026 03:20".into(),
        };
        let cards = release_cards(&[
            release("a", 3, KuraLanguage::EnglishSub),
            release("a", 3, KuraLanguage::GermanDub),
            release("b", 5, KuraLanguage::GermanSub),
            release("a", 2, KuraLanguage::EnglishSub),
            release("a", 1, KuraLanguage::EnglishSub),
        ]);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].numbers, [1, 2, 3]);
        assert_eq!(
            cards[0].languages,
            [KuraLanguage::GermanDub, KuraLanguage::EnglishSub]
        );
        assert_eq!(kura_episode_codes(1, &cards[0].numbers), "S1:E1–E3");
        assert_eq!(kura_episode_codes(1, &[1, 7]), "S1:E1, E7");
        assert_eq!(kura_episode_codes(2, &[4]), "S2:E4");
        assert_eq!(kura_episode_codes(0, &[1, 2]), "Film 1–2");
    }

    #[test]
    fn the_queue_groups_episodes_by_title() {
        let job = |slug: &str, number, state, progress| KuraJob {
            episode: KuraEpisodeId {
                site: KuraSite::aniworld(),
                slug: slug.into(),
                season: 1,
                number,
            },
            series_title: slug.to_uppercase(),
            state,
            progress,
            error: (state == JobState::Failed).then(|| "no link".to_owned()),
        };
        let queue = KuraQueue {
            paused: false,
            jobs: vec![
                job("old", 1, JobState::Done, 1.0),
                job("next", 1, JobState::Queued, 0.0),
                job("now", 1, JobState::Done, 1.0),
                job("now", 2, JobState::Running, 0.5),
                job("now", 3, JobState::Cancelled, 0.0),
                job("bad", 1, JobState::Failed, 0.0),
            ],
        };
        let titles = queue.titles();
        let order: Vec<&str> = titles.iter().map(|t| t.slug.as_str()).collect();
        assert_eq!(order, ["now", "next", "old", "bad"]);
        assert_eq!((titles[0].done, titles[0].total), (1, 2));
        assert_eq!(titles[0].running, ["S1:E2"]);
        assert!((titles[0].progress - 0.75).abs() < 0.001);
        assert_eq!(titles[3].error.as_deref(), Some("no link"));
    }

    #[test]
    fn a_pick_reads_like_a_sentence() {
        let pick = |all, seasons: &[u32], episodes: &[(u32, u32)]| {
            KuraPick {
                all,
                seasons: seasons.to_vec(),
                episodes: episodes.to_vec(),
            }
            .label()
        };
        assert_eq!(pick(true, &[], &[]), "Whole title");
        assert_eq!(pick(false, &[1, 2, 0], &[]), "Seasons 1, 2 + Films");
        assert_eq!(pick(false, &[], &[(2, 7)]), "S2:E7");
        assert_eq!(
            pick(false, &[3], &[(1, 1), (1, 2)]),
            "Season 3 + 2 episodes"
        );
    }
}
