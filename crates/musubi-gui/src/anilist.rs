//! AniList page: overview with airing titles and titles in progress, lists and editing.

use std::fmt;

use iced::widget::{
    Space, button, column, container, pick_list, responsive, row, stack, text, text_input,
};
use iced::{Bottom, Center, Element, Fill, Task};
use musubi_core::domain::{
    EntryPatch, FuzzyDate, LibraryItem, ListEntry, ListStatus, Media, MediaKind, ScoreFormat,
    Viewer, airing_entries, in_progress_entries,
};
use musubi_core::{ViewConfig, ViewMode, ViewSize};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{library, motion, sync, theme, ui};

/// Inset of the cards, so the hover surface shows around the cover.
const CARD_PADDING: f32 = 6.0;

/// Height of a cover on AniList for its width.
const COVER_SHAPE: f32 = 1.42;
/// Covers are smaller here than elsewhere: the panel takes room, and lists are long.
const COVER_SHARE: f32 = 0.82;

/// The width covers are meant to have.
fn cover_width(size: ViewSize) -> f32 {
    ui::cover(size) * COVER_SHARE
}

/// Height of the page per title, up to a factor all sizes share.
pub fn room_per_title(view: ViewConfig) -> f32 {
    match view.mode {
        // The cover and two lines of text, in columns that get fewer as they get wider.
        ViewMode::Grid => {
            let width = cover_width(view.size);
            (width * COVER_SHAPE + 60.0) * (width + ui::GAP)
        }
        ViewMode::List => thumb_size(view.size).1 + 13.0,
    }
}

/// Cover at the start of a list row for each size preset.
fn thumb_size(size: ViewSize) -> (f32, f32) {
    match size {
        ViewSize::Small => (34.0, 48.0),
        ViewSize::Medium => (46.0, 65.0),
        ViewSize::Large => (64.0, 90.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Overview,
    Anime,
    Manga,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusOption(pub ListStatus, pub MediaKind);

impl fmt::Display for StatusOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.label(self.1))
    }
}

pub fn status_options(kind: MediaKind) -> Vec<StatusOption> {
    ListStatus::ALL
        .iter()
        .map(|s| StatusOption(*s, kind))
        .collect()
}

/// Eingaben des Dialogs als Text, geprüft wird erst beim Speichern.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorForm {
    pub status: ListStatus,
    pub score: String,
    pub progress: String,
    pub volumes: String,
    pub repeat: String,
    pub priority: String,
    pub started: String,
    pub completed: String,
    pub private: bool,
    pub hidden: bool,
    pub notes: String,
    pub advanced: Vec<(String, String)>,
    pub lists: Vec<(String, bool)>,
}

impl EditorForm {
    pub fn new(entry: &ListEntry, format: ScoreFormat, viewer: Option<&Viewer>) -> Self {
        let kind = entry.media.kind;
        let advanced = viewer
            .map(|v| v.advanced_scoring(kind).to_vec())
            .unwrap_or_default()
            .into_iter()
            .map(|name| {
                let value = entry
                    .advanced_scores
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map_or(0.0, |(_, v)| *v);
                (name, value.to_string())
            })
            .collect();
        let lists = viewer
            .map(|v| v.custom_lists(kind).to_vec())
            .unwrap_or_default()
            .into_iter()
            .map(|name| {
                let on = entry.custom_lists.contains(&name);
                (name, on)
            })
            .collect();
        Self {
            status: entry.status,
            score: if entry.score_raw == 0 {
                String::new()
            } else {
                format.display(entry.score_raw)
            },
            progress: entry.progress.to_string(),
            volumes: entry.progress_volumes.to_string(),
            repeat: entry.repeat.to_string(),
            priority: entry.priority.to_string(),
            started: entry.started_at.to_string(),
            completed: entry.completed_at.to_string(),
            private: entry.private,
            hidden: entry.hidden_from_status_lists,
            notes: entry.notes.clone(),
            advanced,
            lists,
        }
    }

    /// Enthält nur Felder, die sich gegenüber `entry` geändert haben.
    pub fn patch(&self, entry: &ListEntry, format: ScoreFormat) -> Result<EntryPatch, String> {
        fn number(name: &str, value: &str, old: u32) -> Result<Option<u32>, String> {
            let parsed: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("{name} must be a whole number"))?;
            Ok((parsed != old).then_some(parsed))
        }
        fn date(value: &str, old: FuzzyDate) -> Result<Option<FuzzyDate>, String> {
            let parsed: FuzzyDate = value
                .parse()
                .map_err(|e: musubi_core::domain::ParseDateError| e.to_string())?;
            Ok((parsed != old).then_some(parsed))
        }
        let mut patch = EntryPatch::new(entry.media.id);
        patch.status = (self.status != entry.status).then_some(self.status);
        let shown = if entry.score_raw == 0 {
            String::new()
        } else {
            format.display(entry.score_raw)
        };
        if self.score.trim() != shown {
            let raw = format.parse(&self.score).map_err(|e| e.to_string())?;
            patch.score_raw = (raw != entry.score_raw).then_some(raw);
        }
        patch.progress = number("Progress", &self.progress, entry.progress)?;
        if entry.media.kind == MediaKind::Manga {
            patch.progress_volumes = number("Volumes", &self.volumes, entry.progress_volumes)?;
        }
        patch.repeat = number("Repeats", &self.repeat, entry.repeat)?;
        patch.priority = number("Priority", &self.priority, entry.priority)?;
        patch.started_at = date(&self.started, entry.started_at)?;
        patch.completed_at = date(&self.completed, entry.completed_at)?;
        patch.private = (self.private != entry.private).then_some(self.private);
        patch.hidden_from_status_lists =
            (self.hidden != entry.hidden_from_status_lists).then_some(self.hidden);
        if self.notes != entry.notes {
            patch.notes = Some(self.notes.clone());
        }
        let advanced = self
            .advanced
            .iter()
            .map(|(name, value)| {
                value
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| format!("{name} must be a number"))
            })
            .collect::<Result<Vec<f64>, String>>()?;
        let changed = self.advanced.iter().zip(&advanced).any(|((name, _), new)| {
            let old = entry
                .advanced_scores
                .iter()
                .find(|(n, _)| n == name)
                .map_or(0.0, |(_, v)| *v);
            (new - old).abs() > f64::EPSILON
        });
        if changed {
            patch.advanced_scores = Some(advanced);
        }
        let enabled: Vec<String> = self
            .lists
            .iter()
            .filter(|(_, on)| *on)
            .map(|(name, _)| name.clone())
            .collect();
        let (mut before, mut after) = (entry.custom_lists.clone(), enabled.clone());
        before.sort();
        after.sort();
        if before != after {
            patch.custom_lists = Some(enabled);
        }
        Ok(patch)
    }
}

pub struct Editor {
    entry: ListEntry,
    format: ScoreFormat,
    form: EditorForm,
    error: Option<String>,
    confirm_delete: bool,
}

pub struct AddDialog {
    kind: MediaKind,
    query: String,
    results: Vec<Media>,
    status: ListStatus,
    searching: bool,
}

pub struct ListsDialog {
    kind: MediaKind,
    names: Vec<String>,
    new_name: String,
    renaming: Option<(String, String)>,
}

pub enum Modal {
    Editor(Box<Editor>),
    Add(AddDialog),
    Lists(ListsDialog),
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    anime: Vec<ListEntry>,
    manga: Vec<ListEntry>,
    search: String,
    status: Option<ListStatus>,
    loading: bool,
    modal: Option<Modal>,
    /// Layout and size of the lists, remembered in the config.
    pub view: ViewConfig,
}

impl State {
    /// Back to the overview with nothing filtered, for a visit from another page.
    pub fn start_over(&mut self) {
        self.tab = Tab::default();
        self.status = None;
        self.search.clear();
    }

    pub fn has_modal(&self) -> bool {
        self.modal.is_some()
    }

    pub fn close_modal(&mut self) -> bool {
        self.modal.take().is_some()
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    fn list(&self, kind: MediaKind) -> &[ListEntry] {
        match kind {
            MediaKind::Anime => &self.anime,
            MediaKind::Manga => &self.manga,
        }
    }

    fn kind(&self) -> MediaKind {
        if self.tab == Tab::Manga {
            MediaKind::Manga
        } else {
            MediaKind::Anime
        }
    }
}

#[derive(Debug, Clone)]
pub enum EditorEdit {
    Status(StatusOption),
    Score(String),
    Progress(String),
    Volumes(String),
    Repeat(String),
    Priority(String),
    Started(String),
    Completed(String),
    Private(bool),
    Hidden(bool),
    Notes(String),
    Advanced(usize, String),
    CustomList(usize, bool),
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    /// The overview or a list moved.
    Refreshed(Result<(), String>),
    Tab(Tab),
    Search(String),
    StatusFilter(Option<ListStatus>),
    View(ViewConfig),
    Increment(ListEntry),
    OpenEditor(ListEntry),
    /// Opens the Jellyfin title matched to this entry, or the editor if there is none.
    OpenShow(Box<ListEntry>),
    /// Carries the navigation generation of the click, like `home::Msg::Opened`.
    ShowFound(
        u64,
        Box<ListEntry>,
        Result<Option<(LibraryItem, Option<u32>)>, String>,
    ),
    Edit(EditorEdit),
    SaveEditor,
    AskDelete,
    Delete,
    Close,
    OpenAdd,
    AddQuery(String),
    AddSearch,
    AddResults(Result<Vec<Media>, String>),
    AddStatus(StatusOption),
    AddMedia(Box<Media>),
    OpenLists,
    NewListName(String),
    CreateList,
    DeleteList(String),
    StartRename(String),
    RenameText(String),
    CommitRename,
}

pub fn load(app: &mut App, kind: MediaKind) -> Task<Message> {
    list_changed(app, kind);
    list_changed(app, kind.other());
    if !app.auth.anilist_logged_in {
        return Task::none();
    }
    app.anilist.loading = true;
    let core = app.core.clone();
    ui::perform(
        async move {
            core.refresh_viewer().await?;
            core.refresh_list(kind).await?;
            core.refresh_list(kind.other()).await?;
            Ok(())
        },
        |r| Message::AniList(Msg::Refreshed(r)),
    )
}

pub fn list_changed(app: &mut App, kind: MediaKind) {
    let list = app.core.list(kind);
    match kind {
        MediaKind::Anime => app.anilist.anime = list,
        MediaKind::Manga => app.anilist.manga = list,
    }
}

fn open_editor(app: &mut App, entry: ListEntry) {
    let viewer = app.core.viewer();
    let format = viewer.as_ref().map(|v| v.score_format).unwrap_or_default();
    let form = EditorForm::new(&entry, format, viewer.as_ref());
    app.anilist.modal = Some(Modal::Editor(Box::new(Editor {
        entry,
        format,
        form,
        error: None,
        confirm_delete: false,
    })));
}

/// Öffnet den Eintrag zu einem Bibliothekstitel.
/// Mit `season` gilt der Eintrag dieser Staffel, sonst der des ersten zugeordneten Werks.
pub fn open_editor_for(app: &mut App, item: &LibraryItem, season: Option<u32>) {
    let entry = app
        .library
        .everything
        .iter()
        .find(|r| r.item.id == item.id)
        .and_then(|r| {
            r.mappings
                .iter()
                .filter(|m| season.is_none_or(|s| m.season == s))
                .min_by_key(|m| (m.season, m.ep_start))
        })
        .and_then(|m| app.core.entry_for(m.media_id));
    match entry {
        Some(entry) => open_editor(app, entry),
        None => app.toast("This title is not on your AniList yet.", false),
    }
}

fn apply_edit(form: &mut EditorForm, edit: EditorEdit) {
    match edit {
        EditorEdit::Status(StatusOption(status, _)) => form.status = status,
        EditorEdit::Score(v) => form.score = v,
        EditorEdit::Progress(v) => form.progress = v,
        EditorEdit::Volumes(v) => form.volumes = v,
        EditorEdit::Repeat(v) => form.repeat = v,
        EditorEdit::Priority(v) => form.priority = v,
        EditorEdit::Started(v) => form.started = v,
        EditorEdit::Completed(v) => form.completed = v,
        EditorEdit::Private(v) => form.private = v,
        EditorEdit::Hidden(v) => form.hidden = v,
        EditorEdit::Notes(v) => form.notes = v,
        EditorEdit::Advanced(index, v) => {
            if let Some(slot) = form.advanced.get_mut(index) {
                slot.1 = v;
            }
        }
        EditorEdit::CustomList(index, v) => {
            if let Some(slot) = form.lists.get_mut(index) {
                slot.1 = v;
            }
        }
    }
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let core = app.core.clone();
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Refreshed(result) => {
            app.anilist.loading = false;
            app.report(result);
        }
        Msg::Tab(tab) => {
            app.anilist.tab = tab;
            return app.show_part(Page::AniList);
        }
        Msg::Search(value) => app.anilist.search = value,
        Msg::StatusFilter(status) => app.anilist.status = status,
        Msg::View(view) => {
            app.anilist.view = view;
            app.remember(|config| config.ui.anilist = view);
        }
        Msg::Increment(entry) => {
            let progress = entry.progress + 1;
            if entry.media.total_units().is_some_and(|t| progress > t) {
                return Task::none();
            }
            let patch = EntryPatch {
                progress: Some(progress),
                ..EntryPatch::new(entry.media.id)
            };
            return ui::perform(async move { core.save_entry(patch).await }, Message::Notify);
        }
        Msg::OpenEditor(entry) => open_editor(app, entry),
        Msg::OpenShow(entry) => {
            let generation = app.nav_generation;
            let media_id = entry.media.id;
            return ui::perform(
                async move { core.library_item_for(media_id).await },
                move |found| Message::AniList(Msg::ShowFound(generation, entry.clone(), found)),
            );
        }
        Msg::ShowFound(generation, ..) if generation != app.nav_generation => {}
        Msg::ShowFound(_, _, Ok(Some((item, season)))) => {
            return library::open_detail_at(app, item, season);
        }
        // Not in the library (or the server is away): the entry itself is all there is to show.
        Msg::ShowFound(_, entry, _) => open_editor(app, *entry),
        Msg::Edit(edit) => {
            if let Some(Modal::Editor(editor)) = &mut app.anilist.modal {
                apply_edit(&mut editor.form, edit);
            }
        }
        Msg::SaveEditor => {
            if let Some(Modal::Editor(editor)) = &mut app.anilist.modal {
                match editor.form.patch(&editor.entry, editor.format) {
                    Ok(patch) => {
                        app.anilist.modal = None;
                        return ui::perform(
                            async move { core.save_entry(patch).await },
                            Message::Notify,
                        );
                    }
                    Err(error) => editor.error = Some(error),
                }
            }
        }
        Msg::AskDelete => {
            if let Some(Modal::Editor(editor)) = &mut app.anilist.modal {
                editor.confirm_delete = true;
            }
        }
        Msg::Delete => {
            if let Some(Modal::Editor(editor)) = app.anilist.modal.take() {
                return ui::perform(
                    async move { core.delete_entry(&editor.entry).await },
                    Message::Notify,
                );
            }
        }
        Msg::Close => app.anilist.modal = None,
        Msg::OpenAdd => {
            app.anilist.modal = Some(Modal::Add(AddDialog {
                kind: app.anilist.kind(),
                query: String::new(),
                results: vec![],
                status: ListStatus::Planning,
                searching: false,
            }));
        }
        Msg::AddQuery(value) => {
            if let Some(Modal::Add(dialog)) = &mut app.anilist.modal {
                dialog.query = value;
            }
        }
        Msg::AddSearch => {
            if let Some(Modal::Add(dialog)) = &mut app.anilist.modal {
                dialog.searching = true;
                let (text, kind) = (dialog.query.clone(), dialog.kind);
                return ui::perform(async move { core.search_anilist(&text, kind).await }, |r| {
                    Message::AniList(Msg::AddResults(r))
                });
            }
        }
        Msg::AddResults(result) => {
            if let Some(Modal::Add(dialog)) = &mut app.anilist.modal {
                dialog.searching = false;
                match result {
                    Ok(results) => dialog.results = results,
                    Err(error) => app.toast(error, false),
                }
            }
        }
        Msg::AddStatus(StatusOption(status, _)) => {
            if let Some(Modal::Add(dialog)) = &mut app.anilist.modal {
                dialog.status = status;
            }
        }
        Msg::AddMedia(media) => {
            if let Some(Modal::Add(dialog)) = app.anilist.modal.take() {
                return ui::perform(
                    async move { core.add_to_list(*media, dialog.status).await },
                    Message::Notify,
                );
            }
        }
        Msg::OpenLists => {
            let kind = app.anilist.kind();
            let names = core
                .viewer()
                .map(|v| v.custom_lists(kind).to_vec())
                .unwrap_or_default();
            app.anilist.modal = Some(Modal::Lists(ListsDialog {
                kind,
                names,
                new_name: String::new(),
                renaming: None,
            }));
        }
        Msg::NewListName(value) => {
            if let Some(Modal::Lists(dialog)) = &mut app.anilist.modal {
                dialog.new_name = value;
            }
        }
        Msg::CreateList => {
            if let Some(Modal::Lists(dialog)) = &mut app.anilist.modal {
                let name = dialog.new_name.trim().to_owned();
                if name.is_empty() {
                    return Task::none();
                }
                let kind = dialog.kind;
                dialog.names.push(name.clone());
                dialog.new_name.clear();
                return ui::perform(
                    async move { core.create_custom_list(kind, &name).await },
                    Message::Notify,
                );
            }
        }
        Msg::DeleteList(name) => {
            if let Some(Modal::Lists(dialog)) = &mut app.anilist.modal {
                dialog.names.retain(|n| *n != name);
                let kind = dialog.kind;
                return ui::perform(
                    async move { core.delete_custom_list(kind, &name).await },
                    Message::Notify,
                );
            }
        }
        Msg::StartRename(name) => {
            if let Some(Modal::Lists(dialog)) = &mut app.anilist.modal {
                dialog.renaming = Some((name.clone(), name));
            }
        }
        Msg::RenameText(value) => {
            if let Some(Modal::Lists(ListsDialog {
                renaming: Some((_, text)),
                ..
            })) = &mut app.anilist.modal
            {
                *text = value;
            }
        }
        Msg::CommitRename => {
            if let Some(Modal::Lists(dialog)) = &mut app.anilist.modal
                && let Some((old, new)) = dialog.renaming.take()
            {
                let new = new.trim().to_owned();
                if new.is_empty() || new == old {
                    return Task::none();
                }
                if let Some(slot) = dialog.names.iter_mut().find(|n| **n == old) {
                    slot.clone_from(&new);
                }
                let kind = dialog.kind;
                return ui::perform(
                    async move { core.rename_custom_list(kind, &old, &new).await },
                    Message::Notify,
                );
            }
        }
    }
    Task::none()
}

/// Zeigt die Liste dieser Art, gefiltert auf einen Status, z. B. aus dem Profil heraus.
pub fn show_status(app: &mut App, kind: MediaKind, status: ListStatus) {
    app.anilist.tab = match kind {
        MediaKind::Anime => Tab::Anime,
        MediaKind::Manga => Tab::Manga,
    };
    app.anilist.status = Some(status);
    app.anilist.search.clear();
}

fn want(key: ImageKey) -> Msg {
    Msg::WantImage(key)
}

pub fn cover<'a>(app: &'a App, media: &Media, width: f32, height: f32) -> Element<'a, Msg> {
    let key = media.cover_url.clone().map(ImageKey::Cover);
    ui::picture(&app.images, key, width, height, want)
}

fn total(entry: &ListEntry) -> String {
    entry
        .media
        .total_units()
        .map_or("?".to_owned(), |t| t.to_string())
}

/// Anteil des Fortschritts, falls die Gesamtzahl bekannt ist.
fn fraction(entry: &ListEntry) -> Option<f32> {
    let total = entry.media.total_units().filter(|t| *t > 0)?;
    Some((entry.progress as f32 / total as f32).min(1.0))
}

/// Ob ein weiterer Zähler noch in die Gesamtzahl passt.
fn can_increment(entry: &ListEntry) -> bool {
    entry.media.total_units().is_none_or(|t| entry.progress < t)
}

/// Whether an entry offers "+1" at all. An anime only does while AniList knows an aired
/// episode the user has not counted yet; a manga always does and greys it out at the total.
fn shows_plus_one(entry: &ListEntry) -> bool {
    entry.is_watching() && (entry.media.kind == MediaKind::Manga || entry.is_behind())
}

/// The "+1" action of an entry, disabled once the progress has reached the total.
fn plus_one<'a>(entry: &ListEntry) -> Element<'a, Msg> {
    let tip = if entry.media.kind == MediaKind::Anime {
        "Watched one more episode"
    } else {
        "Read one more chapter"
    };
    ui::plus_one(
        can_increment(entry).then(|| Msg::Increment(entry.clone())),
        tip,
    )
}

/// Card in the style of the AniList home page. A click opens the title in Jellyfin; the
/// dots in the top-left corner of the cover edit the entry and the "+1" sits top-right. An
/// airing title shows the countdown right of its episode count.
fn entry_card<'a>(
    app: &'a App,
    entry: &ListEntry,
    size: ViewSize,
    cover_size: (f32, f32),
) -> Element<'a, Msg> {
    let image = ui::with_progress(
        cover(app, &entry.media, cover_size.0, cover_size.1),
        fraction(entry),
        cover_size,
        theme::TRACK,
    );
    let (title_size, detail_size) = match size {
        ViewSize::Small => (theme::T_SMALL, theme::T_LABEL),
        ViewSize::Medium => (theme::T_BODY, theme::T_SMALL),
        ViewSize::Large => (theme::T_CARD, theme::T_SMALL),
    };
    let mut info = row![
        text(format!("{} / {}", entry.progress, total(entry)))
            .size(detail_size)
            .color(theme::TEXT_2)
    ]
    .align_y(Center);
    if let Some(next) = entry.media.next_airing {
        let left = ui::countdown(next.airing_at - app.now);
        // The small card only has room for the time itself.
        let label = if size == ViewSize::Small {
            left
        } else {
            format!("Ep {} · {left}", next.episode)
        };
        info = info.push(ui::spacer()).push(
            row![
                ui::icon(Icon::Clock, detail_size, theme::TRACK),
                text(label)
                    .size(detail_size)
                    .font(theme::SEMIBOLD)
                    .color(theme::TRACK),
            ]
            .spacing(4)
            .align_y(Center),
        );
    }
    // Roughly what fits on one line of the card at this font size.
    let fits = (cover_size.0 / (title_size * 0.5)) as usize;
    let base = button(
        column![
            image,
            column![
                text(ui::ellipsize(entry.media.title.preferred(), fits))
                    .size(title_size)
                    .font(theme::MEDIUM),
                info,
            ]
            .spacing(3),
        ]
        .width(cover_size.0)
        .spacing(theme::S2),
    )
    .padding(CARD_PADDING)
    .style(theme::bare)
    .on_press(Msg::OpenShow(Box::new(entry.clone())));
    let behind = entry.episodes_behind();
    let mut marks = row![ui::icon_button(
        Icon::More,
        14.0,
        theme::TEXT,
        Some(Msg::OpenEditor(entry.clone())),
        "Edit entry",
        theme::ghost_button,
    )]
    .spacing(theme::S2)
    .align_y(iced::Top);
    marks = marks.push(ui::spacer());
    if shows_plus_one(entry) {
        marks = marks.push(plus_one(entry));
    }
    let side = cover_size.0 + 2.0 * CARD_PADDING;
    let card = stack![
        base,
        container(marks).padding(CARD_PADDING + 6.0).width(side)
    ]
    // At the bottom of the cover, clear of the buttons at its top.
    .push((behind > 0).then(|| {
        container(ui::badge_row(format!("{behind} behind"), theme::WARN))
            .height(cover_size.1 + CARD_PADDING)
            .padding(CARD_PADDING + 8.0)
            .align_y(Bottom)
    }));
    motion::lift(card)
}

/// Grid of cards that share the whole width. They have their own inset, so the grid hangs
/// out by it to line the covers up with the heading.
fn card_grid<'a>(app: &'a App, entries: Vec<&'a ListEntry>, size: ViewSize) -> Element<'a, Msg> {
    let grid = responsive(move |space| {
        let line = space.width - 2.0 * CARD_PADDING;
        let (columns, width) = ui::fit(line, cover_width(size), ui::GAP);
        let cover = (width, (width * COVER_SHAPE).floor());
        let lines = entries.chunks(columns).enumerate().map(|(index, line)| {
            let cards = line.iter().enumerate().map(|(place, entry)| {
                motion::rise(entry_card(app, entry, size, cover), index * 3 + place)
            });
            // The insets of two neighbours are a part of the gap.
            row(cards).spacing(ui::GAP - 2.0 * CARD_PADDING).into()
        });
        column(lines).spacing(theme::S3).into()
    })
    .height(iced::Shrink);
    container(grid)
        .padding(iced::padding::horizontal(-CARD_PADDING))
        .into()
}

fn card_section<'a>(
    app: &'a App,
    title: &'a str,
    entries: Vec<&'a ListEntry>,
) -> Option<Element<'a, Msg>> {
    if entries.is_empty() {
        return None;
    }
    let count = entries.len();
    Some(ui::section(
        ui::heading_count(title, count),
        card_grid(app, entries, app.anilist.view.size),
    ))
}

/// Key figures above the overview.
fn overview_numbers(app: &App) -> Element<'_, Msg> {
    let state = &app.anilist;
    let watching = state
        .anime
        .iter()
        .filter(|e| matches!(e.status, ListStatus::Current | ListStatus::Repeating))
        .count();
    let reading = state
        .manga
        .iter()
        .filter(|e| matches!(e.status, ListStatus::Current | ListStatus::Repeating))
        .count();
    let airing = airing_entries(&state.anime).len();
    let behind: u32 = state.anime.iter().map(ListEntry::episodes_behind).sum();
    row![
        ui::stat(Icon::Tv, "Watching", watching.to_string(), theme::TEXT),
        ui::stat(Icon::Book, "Reading", reading.to_string(), theme::TEXT),
        ui::stat(
            Icon::Calendar,
            "Airing now",
            airing.to_string(),
            theme::TEXT
        ),
        ui::stat(
            Icon::Clock,
            "Episodes behind",
            behind.to_string(),
            if behind > 0 { theme::WARN } else { theme::TEXT }
        ),
    ]
    .spacing(theme::S4)
    .into()
}

/// An airing title: how far the user is, and when the next episode comes.
fn airing_row<'a>(app: &'a App, entry: &ListEntry) -> Element<'a, Msg> {
    let next = entry.media.next_airing.map(|next| {
        let left = ui::countdown(next.airing_at - app.now);
        ui::muted(format!("Ep {} in {left}", next.episode))
    });
    let behind = entry.episodes_behind();
    let title = row![
        text(ui::ellipsize(entry.media.title.preferred(), 44))
            .size(theme::T_BODY)
            .font(theme::MEDIUM)
            .width(Fill)
    ]
    .push((behind > 0).then(|| ui::tag(format!("{behind} behind"), theme::WARN)))
    .spacing(theme::S2)
    .align_y(Center);
    let info = button(
        row![
            cover(app, &entry.media, AIRING_COVER.0, AIRING_COVER.1),
            column![
                title,
                row![
                    text(format!("{} / {}", entry.progress, total(entry)))
                        .size(theme::T_SMALL)
                        .color(theme::TEXT_2)
                        .width(Fill)
                ]
                .push(next),
                ui::bar(fraction(entry).unwrap_or(0.0), theme::TRACK, 5.0),
            ]
            .spacing(theme::S1)
            .width(Fill),
        ]
        .spacing(theme::S3)
        .align_y(Center),
    )
    .width(Fill)
    .padding([6.0, theme::S2])
    .style(theme::row_button)
    .on_press(Msg::OpenShow(Box::new(entry.clone())));
    // The place stays when there is nothing to count, so the bars end in one line.
    let plus = shows_plus_one(entry).then(|| plus_one(entry));
    row![
        info,
        container(column![].push(plus)).width(PLUS_WIDTH),
        ui::icon_button(
            Icon::More,
            16.0,
            theme::TEXT_2,
            Some(Msg::OpenEditor(entry.clone())),
            "Edit entry",
            theme::quiet,
        ),
    ]
    .spacing(theme::S2)
    .align_y(Center)
    .into()
}

const AIRING_COVER: (f32, f32) = (40.0, 56.0);

/// Airing titles, the next episode leading.
fn airing(app: &App) -> Element<'_, Msg> {
    let entries = airing_entries(&app.anilist.anime);
    let content: Element<'_, Msg> = if entries.is_empty() {
        ui::muted(
            "Nothing you watch is airing right now. Titles appear here once a next episode is \
             scheduled.",
        )
    } else {
        // The rows have an inset for their hover surface; the covers line up with the name.
        container(column(entries.into_iter().map(|e| airing_row(app, e))).spacing(theme::S1))
            .padding(iced::padding::left(-theme::S2))
            .into()
    };
    ui::panel("Airing", None, None, content)
}

fn overview(app: &App) -> Element<'_, Message> {
    let state = &app.anilist;
    if state.anime.is_empty() && state.manga.is_empty() {
        return if state.loading {
            container(ui::muted("Loading your lists…"))
                .center_x(Fill)
                .padding([140.0, 0.0])
                .into()
        } else {
            ui::empty_state(
                Icon::List,
                "Your lists are empty",
                "Add a title to start tracking what you watch and read.",
            )
        };
    }
    let covers = [
        card_section(app, "Anime in progress", in_progress_entries(&state.anime)),
        card_section(app, "Manga in progress", in_progress_entries(&state.manga)),
    ]
    .into_iter()
    .flatten()
    .map(|section| {
        container(section.map(Message::AniList))
            .padding(iced::padding::top(theme::S3))
            .into()
    });
    column![
        overview_numbers(app).map(Message::AniList),
        ui::pair(
            app.is_wide(),
            airing(app).map(Message::AniList),
            sync::recent(app)
        ),
    ]
    .extend(covers)
    .spacing(theme::S5)
    .into()
}

/// Column widths of the lists, shared by head and rows.
const SCORE_WIDTH: f32 = 64.0;
const PROGRESS_WIDTH: f32 = 110.0;
const PLUS_WIDTH: f32 = 56.0;
const FORMAT_WIDTH: f32 = 72.0;

fn list_head<'a>(kind: MediaKind, size: ViewSize) -> Element<'a, Msg> {
    let cell = |label: &'a str| text(label).size(theme::T_CAPTION).color(theme::TEXT_3);
    row![
        cell("Title").width(Fill),
        cell("Score").width(SCORE_WIDTH),
        cell(if kind == MediaKind::Anime {
            "Episodes"
        } else {
            "Chapters"
        })
        // The button of a row ends with its own inset.
        .width(PROGRESS_WIDTH + theme::S2 + theme::S3 + PLUS_WIDTH),
        cell("Format").width(FORMAT_WIDTH),
    ]
    .spacing(theme::S3)
    .padding(iced::Padding {
        top: 0.0,
        right: theme::S2,
        bottom: 6.0,
        left: theme::S2 + thumb_size(size).0 + theme::S3,
    })
    .into()
}

fn list_row<'a>(
    app: &'a App,
    entry: &ListEntry,
    format: ScoreFormat,
    size: ViewSize,
) -> Element<'a, Msg> {
    let thumb = thumb_size(size);
    let (title_size, detail_size) = match size {
        ViewSize::Small => (theme::T_SMALL, theme::T_LABEL),
        ViewSize::Medium => (theme::T_BODY, theme::T_SMALL),
        ViewSize::Large => (theme::T_TITLE, theme::T_BODY),
    };
    let score = if entry.score_raw == 0 {
        "–".to_owned()
    } else {
        format.display(entry.score_raw)
    };
    let mut title = row![
        text(ui::ellipsize(entry.media.title.preferred(), 64))
            .size(title_size)
            .font(theme::MEDIUM)
    ]
    .spacing(theme::S2)
    .align_y(Center);
    if entry.episodes_behind() > 0 {
        title = title.push(ui::tag(
            format!("{} behind", entry.episodes_behind()),
            theme::WARN,
        ));
    }
    if entry.private {
        title = title.push(ui::tag("Private", theme::TEXT_2));
    }
    let mut heading = column![title].spacing(3);
    // The large row has room for the countdown and the notes on a second line.
    let next = entry.media.next_airing.filter(|_| entry.is_watching());
    let mut detail = row![].spacing(theme::S2).align_y(Center);
    let mut has_detail = false;
    if let Some(next) = next {
        has_detail = true;
        detail = detail.push(
            text(format!(
                "Ep {} in {}",
                next.episode,
                ui::countdown(next.airing_at - app.now)
            ))
            .size(theme::T_SMALL)
            .font(theme::SEMIBOLD)
            .color(theme::TRACK),
        );
    }
    if !entry.notes.is_empty() {
        has_detail = true;
        detail = detail.push(ui::muted(ui::ellipsize(&entry.notes, 60)));
    }
    if has_detail && size != ViewSize::Small {
        heading = heading.push(detail);
    }
    let amount = column![
        text(format!("{} / {}", entry.progress, total(entry))).size(detail_size),
        ui::bar(
            fraction(entry).unwrap_or(0.0),
            theme::status_color(entry.status),
            3.0
        ),
    ]
    .spacing(5)
    .width(Fill);
    let info = button(
        row![
            cover(app, &entry.media, thumb.0, thumb.1),
            container(heading).width(Fill),
            text(score).size(detail_size).width(SCORE_WIDTH),
            container(amount).width(PROGRESS_WIDTH),
        ]
        .spacing(theme::S3)
        .align_y(Center),
    )
    .width(Fill)
    .padding([6.0, theme::S2])
    .style(theme::row_button)
    .on_press(Msg::OpenEditor(entry.clone()));
    // The column keeps its width when the button is hidden, so the rows stay aligned.
    let plus: Element<'a, Msg> = if shows_plus_one(entry) {
        plus_one(entry)
    } else {
        Space::new().into()
    };
    row![
        info,
        container(plus).width(PLUS_WIDTH),
        text(entry.media.format.clone().unwrap_or_default())
            .size(theme::T_LABEL)
            .color(theme::TEXT_2)
            .width(FORMAT_WIDTH),
    ]
    .spacing(theme::S3)
    .padding(iced::padding::right(theme::S2))
    .align_y(Center)
    .into()
}

/// The statuses with their counts as chips, and the search within the list.
fn status_filter<'a>(state: &'a State, kind: MediaKind) -> Element<'a, Msg> {
    let entries = state.list(kind);
    let item = |label: &'a str, value: Option<ListStatus>, count: usize| -> Element<'a, Msg> {
        let active = state.status == value;
        let color = value.map_or(theme::TEXT, theme::status_color);
        button(
            row![
                container(Space::new())
                    .width(7)
                    .height(7)
                    .style(theme::solid(color, theme::PILL)),
                text(label).size(theme::T_SMALL).font(theme::MEDIUM),
                text(count.to_string())
                    .size(theme::T_LABEL)
                    .color(theme::TEXT_3),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding([6.0, theme::S3])
        .style(theme::chip(active, color))
        .on_press(Msg::StatusFilter(value))
        .into()
    };
    let mut items = vec![item("All", None, entries.len())];
    items.extend(ListStatus::ALL.iter().filter_map(|status| {
        let count = entries.iter().filter(|e| e.status == *status).count();
        // An empty status is no choice, unless it is the one on screen.
        (count > 0 || state.status == Some(*status))
            .then(|| item(status.label(kind), Some(*status), count))
    }));
    row![
        container(
            row(items)
                .spacing(theme::S2)
                .wrap()
                .vertical_spacing(theme::S2)
        )
        .width(Fill),
        text_input("Filter this list", &state.search)
            .on_input(Msg::Search)
            .size(theme::T_SMALL)
            .padding([8, 12])
            .width(240)
            .style(theme::input),
    ]
    .spacing(theme::S4)
    .align_y(Center)
    .into()
}

fn list_view(app: &App) -> Element<'_, Msg> {
    let state = &app.anilist;
    let view = state.view;
    let kind = state.kind();
    let format = app
        .core
        .viewer()
        .map(|v| v.score_format)
        .unwrap_or_default();
    let needle = state.search.trim().to_lowercase();
    let matches = |entry: &&ListEntry| {
        state.status.is_none_or(|s| entry.status == s)
            && (needle.is_empty()
                || entry
                    .media
                    .title
                    .all()
                    .any(|t| t.to_lowercase().contains(&needle)))
    };
    let mut body = column![].spacing(theme::S5);
    let mut any = false;
    for status in ListStatus::ALL {
        let entries: Vec<&ListEntry> = state
            .list(kind)
            .iter()
            .filter(|e| e.status == status)
            .filter(matches)
            .collect();
        if entries.is_empty() {
            continue;
        }
        any = true;
        let count = entries.len();
        let heading = row![
            container(Space::new())
                .width(4)
                .height(18)
                .style(theme::solid(theme::status_color(status), 2.0)),
            ui::heading_count(status.label(kind), count),
        ]
        .spacing(theme::S2)
        .align_y(Center);
        let content: Element<'_, Msg> = match view.mode {
            ViewMode::Grid => card_grid(app, entries, view.size),
            ViewMode::List => {
                let rows: Vec<Element<'_, Msg>> = entries
                    .iter()
                    .map(|e| list_row(app, e, format, view.size))
                    .collect();
                container(column![list_head(kind, view.size), ui::divided(rows)])
                    .padding(iced::Padding {
                        top: theme::S3,
                        ..iced::Padding::new(theme::S2)
                    })
                    .width(Fill)
                    .style(theme::surface)
                    .into()
            }
        };
        body = body.push(ui::section(heading.into(), content));
    }
    let list: Element<'_, Msg> = if any {
        body.into()
    } else if state.list(kind).is_empty() {
        ui::empty_state(
            Icon::List,
            "This list is empty",
            "Add a title to start tracking it here.",
        )
    } else {
        ui::empty_state(
            Icon::Search,
            "No entries match",
            "Clear the filter or pick another status.",
        )
    };
    column![status_filter(state, kind), list]
        .spacing(theme::S5)
        .into()
}

fn header(state: &State) -> Element<'_, Msg> {
    let title = match state.tab {
        Tab::Overview => "Overview",
        Tab::Anime => "Anime list",
        Tab::Manga => "Manga list",
    };
    ui::page_header(
        title,
        None,
        vec![
            // The overview is always cards, so it only offers the sizes.
            ui::view_controls(state.view, state.tab != Tab::Overview, Msg::View),
            ui::tool(
                Icon::List,
                "Custom lists",
                Some(Msg::OpenLists),
                theme::secondary,
                theme::TEXT,
            ),
            ui::tool(
                Icon::Plus,
                "Add title",
                Some(Msg::OpenAdd),
                theme::primary,
                theme::BG,
            ),
        ],
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    if !app.auth.anilist_logged_in {
        return ui::empty_state(
            Icon::List,
            "Not connected to AniList",
            "Log in to AniList in Settings to see and edit your lists.",
        );
    }
    let body = match app.anilist.tab {
        Tab::Overview => overview(app),
        _ => list_view(app).map(Message::AniList),
    };
    ui::beside_panel(column![header(&app.anilist).map(Message::AniList), body].spacing(theme::S5))
}

fn status_pick<'a>(
    kind: MediaKind,
    status: ListStatus,
    on_select: impl Fn(StatusOption) -> Msg + 'a,
) -> Element<'a, Msg> {
    pick_list(
        status_options(kind),
        Some(StatusOption(status, kind)),
        on_select,
    )
    .text_size(theme::T_BODY)
    .padding([10, 12])
    .width(Fill)
    .style(theme::pick)
    .menu_style(theme::pick_menu)
    .into()
}

/// Kurzangaben zu einem Werk, z. B. `TV · 2023 · 28 episodes`.
fn media_facts(media: &Media) -> String {
    let unit = if media.kind == MediaKind::Anime {
        "episodes"
    } else {
        "chapters"
    };
    [
        media.format.clone(),
        media.season_year.map(|y| y.to_string()),
        media.total_units().map(|t| format!("{t} {unit}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ")
}

fn group<'a>(name: &'a str, content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
    column![
        text(name)
            .size(theme::T_PANEL)
            .font(theme::SEMIBOLD)
            .color(theme::TEXT),
        content.into()
    ]
    .spacing(theme::S2)
    .into()
}

fn editor_body<'a>(app: &'a App, editor: &'a Editor) -> iced::widget::Column<'a, Msg> {
    let form = &editor.form;
    let media = &editor.entry.media;
    let kind = media.kind;
    let edit = |wrap: fn(String) -> EditorEdit| move |v: String| Msg::Edit(wrap(v));
    let head = row![
        cover(app, media, 64.0, 90.0),
        column![
            text(ui::ellipsize(media.title.preferred(), 80))
                .size(theme::T_TITLE)
                .font(theme::DISPLAY),
            ui::muted(media_facts(media)),
            ui::tag(form.status.label(kind), theme::status_color(form.status)),
        ]
        .spacing(6),
    ]
    .spacing(theme::S4)
    .align_y(Center);
    let mut progress = row![
        column![
            ui::field_name("Status"),
            status_pick(kind, form.status, |o| Msg::Edit(EditorEdit::Status(o))),
        ]
        .spacing(6)
        .width(Fill),
        container(ui::field(
            if kind == MediaKind::Anime {
                "Episodes"
            } else {
                "Chapters"
            },
            &form.progress,
            edit(EditorEdit::Progress)
        ))
        .width(Fill),
    ]
    .spacing(theme::S3);
    if kind == MediaKind::Manga {
        progress = progress.push(
            container(ui::field(
                "Volumes",
                &form.volumes,
                edit(EditorEdit::Volumes),
            ))
            .width(Fill),
        );
    }
    progress = progress
        .push(container(ui::field("Score", &form.score, edit(EditorEdit::Score))).width(Fill));
    let dates = row![
        ui::field("Started", &form.started, edit(EditorEdit::Started)),
        ui::field("Completed", &form.completed, edit(EditorEdit::Completed)),
        ui::field(
            if kind == MediaKind::Anime {
                "Rewatches"
            } else {
                "Rereads"
            },
            &form.repeat,
            edit(EditorEdit::Repeat)
        ),
        ui::field("Priority", &form.priority, edit(EditorEdit::Priority)),
    ]
    .spacing(theme::S3);
    let mut body = column![
        head,
        ui::divider(),
        group("Progress", progress),
        group(
            "Dates and repeats",
            column![dates, ui::muted("Dates are written as YYYY-MM-DD.")].spacing(6)
        ),
        ui::field("Notes", &form.notes, edit(EditorEdit::Notes)),
    ]
    .spacing(theme::S4);
    if !form.advanced.is_empty() {
        let fields = form
            .advanced
            .iter()
            .enumerate()
            .map(|(index, (name, value))| {
                container(ui::field(name, value, move |v| {
                    Msg::Edit(EditorEdit::Advanced(index, v))
                }))
                .width(150)
                .into()
            });
        body = body.push(group(
            "Advanced scores",
            row(fields)
                .spacing(theme::S3)
                .wrap()
                .vertical_spacing(theme::S2),
        ));
    }
    if !form.lists.is_empty() {
        let chips = form.lists.iter().enumerate().map(|(index, (name, on))| {
            ui::chip(
                name.as_str(),
                *on,
                Msg::Edit(EditorEdit::CustomList(index, !*on)),
                theme::TRACK,
            )
        });
        body = body.push(group(
            "Custom lists",
            row(chips)
                .spacing(theme::S2)
                .wrap()
                .vertical_spacing(theme::S2),
        ));
    }
    body = body.push(group(
        "Visibility",
        row![
            ui::toggle("Private", form.private, |v| Msg::Edit(EditorEdit::Private(
                v
            ))),
            ui::toggle("Hide from status lists", form.hidden, |v| Msg::Edit(
                EditorEdit::Hidden(v)
            )),
        ]
        .spacing(theme::S5),
    ));
    if let Some(error) = &editor.error {
        body = body.push(ui::error_line(error.as_str()));
    }
    let remove = if editor.confirm_delete {
        ui::danger("Remove for good", Msg::Delete)
    } else {
        ui::quiet("Remove from list", Msg::AskDelete)
    };
    body.push(ui::divider()).push(
        row![
            remove,
            ui::spacer(),
            ui::secondary("Cancel", Msg::Close),
            ui::primary("Save entry", Msg::SaveEditor),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
}

fn add_body<'a>(app: &'a App, dialog: &'a AddDialog) -> iced::widget::Column<'a, Msg> {
    let results: Vec<Element<'a, Msg>> = dialog
        .results
        .iter()
        .map(|media| {
            let listed = app.core.entry_for(media.id).is_some();
            let action: Element<'a, Msg> = if listed {
                ui::tag("On your list", theme::TRACK)
            } else {
                ui::primary("Add", Msg::AddMedia(Box::new(media.clone())))
            };
            row![
                cover(app, media, 40.0, 56.0),
                column![
                    text(ui::ellipsize(media.title.preferred(), 48))
                        .size(theme::T_BODY)
                        .font(theme::MEDIUM),
                    ui::muted(media_facts(media)),
                ]
                .spacing(3)
                .width(Fill),
                action,
            ]
            .spacing(theme::S3)
            .padding([theme::S2, 0.0])
            .align_y(Center)
            .into()
        })
        .collect();
    let list: Element<'a, Msg> = if dialog.searching {
        ui::muted("Searching AniList…")
    } else if results.is_empty() {
        ui::muted("Search for a title, then add it with the status chosen above.")
    } else {
        ui::divided(results).into()
    };
    column![
        row![
            text_input("Search AniList", &dialog.query)
                .on_input(Msg::AddQuery)
                .on_submit(Msg::AddSearch)
                .size(theme::T_BODY)
                .padding([8, 10])
                .style(theme::input),
            ui::primary("Search", Msg::AddSearch),
        ]
        .spacing(theme::S2)
        .align_y(Center),
        column![
            ui::field_name("Add with status"),
            status_pick(dialog.kind, dialog.status, Msg::AddStatus),
        ]
        .spacing(6),
        list,
        row![ui::spacer(), ui::secondary("Close", Msg::Close)],
    ]
    .spacing(theme::S4)
}

fn lists_body(dialog: &ListsDialog) -> iced::widget::Column<'_, Msg> {
    let rows: Vec<Element<'_, Msg>> = dialog
        .names
        .iter()
        .map(|name| {
            let editing = dialog.renaming.as_ref().filter(|(old, _)| old == name);
            let line: Element<'_, Msg> = match editing {
                Some((_, value)) => row![
                    text_input("", value)
                        .on_input(Msg::RenameText)
                        .on_submit(Msg::CommitRename)
                        .size(theme::T_BODY)
                        .padding([8, 10])
                        .style(theme::input),
                    ui::primary("Save name", Msg::CommitRename),
                ]
                .spacing(theme::S2)
                .align_y(Center)
                .into(),
                None => row![
                    text(name).size(theme::T_BODY).width(Fill),
                    ui::icon_button(
                        Icon::Edit,
                        15.0,
                        theme::TEXT_2,
                        Some(Msg::StartRename(name.clone())),
                        "Rename",
                        theme::quiet
                    ),
                    ui::icon_button(
                        Icon::Trash,
                        15.0,
                        theme::BAD,
                        Some(Msg::DeleteList(name.clone())),
                        "Delete list",
                        theme::quiet
                    ),
                ]
                .spacing(theme::S1)
                .align_y(Center)
                .into(),
            };
            container(line).padding([6.0, 0.0]).into()
        })
        .collect();
    let list: Element<'_, Msg> = if rows.is_empty() {
        ui::muted("No custom lists yet. Create one below.")
    } else {
        ui::divided(rows).into()
    };
    column![
        list,
        row![
            text_input("New list name", &dialog.new_name)
                .on_input(Msg::NewListName)
                .on_submit(Msg::CreateList)
                .size(theme::T_BODY)
                .padding([8, 10])
                .style(theme::input),
            ui::primary("Create list", Msg::CreateList),
        ]
        .spacing(theme::S2)
        .align_y(Center),
        row![ui::spacer(), ui::secondary("Close", Msg::Close)],
    ]
    .spacing(theme::S4)
}

/// The open AniList dialog, to be laid over the page.
pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let (title, width, body) = match app.anilist.modal.as_ref()? {
        Modal::Editor(editor) => ("Edit entry", 640.0, editor_body(app, editor)),
        Modal::Add(dialog) => (
            if dialog.kind == MediaKind::Anime {
                "Add anime"
            } else {
                "Add manga"
            },
            580.0,
            add_body(app, dialog),
        ),
        Modal::Lists(dialog) => (
            if dialog.kind == MediaKind::Anime {
                "Custom anime lists"
            } else {
                "Custom manga lists"
            },
            480.0,
            lists_body(dialog),
        ),
    };
    Some(ui::modal(
        title,
        width,
        Element::from(body).map(Message::AniList),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> ListEntry {
        ListEntry {
            id: 1,
            media: Media {
                id: 7,
                kind: MediaKind::Anime,
                episodes: Some(12),
                ..Media::default()
            },
            status: ListStatus::Current,
            score_raw: 80,
            progress: 3,
            progress_volumes: 0,
            repeat: 0,
            priority: 0,
            private: false,
            hidden_from_status_lists: false,
            notes: String::new(),
            custom_lists: vec![],
            advanced_scores: vec![],
            started_at: FuzzyDate::default(),
            completed_at: FuzzyDate::default(),
            updated_at: 0,
        }
    }

    #[test]
    fn untouched_form_produces_an_empty_patch() {
        let entry = entry();
        let form = EditorForm::new(&entry, ScoreFormat::Point100, None);
        assert_eq!(
            form.patch(&entry, ScoreFormat::Point100).unwrap(),
            EntryPatch::new(7)
        );
    }

    #[test]
    fn only_changed_fields_are_sent() {
        let entry = entry();
        let mut form = EditorForm::new(&entry, ScoreFormat::Point100, None);
        form.progress = "4".into();
        form.status = ListStatus::Completed;
        let patch = form.patch(&entry, ScoreFormat::Point100).unwrap();
        assert_eq!(patch.progress, Some(4));
        assert_eq!(patch.status, Some(ListStatus::Completed));
        assert_eq!(patch.score_raw, None);
    }

    #[test]
    fn invalid_numbers_are_reported() {
        let entry = entry();
        let mut form = EditorForm::new(&entry, ScoreFormat::Point100, None);
        form.progress = "many".into();
        assert!(form.patch(&entry, ScoreFormat::Point100).is_err());
    }
}
