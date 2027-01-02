//! Client für die Jellyfin-REST-API (geprüft gegen OpenAPI 12.4.0).

mod dto;

use std::collections::BTreeMap;

use musubi_domain::{
    Episode, Featured, ItemKind, Library, LibraryItem, LibraryQuery, LibrarySort, Previews, Season,
    Segment, ShelfItem,
};
use reqwest::{Method, RequestBuilder, Response, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use thiserror::Error;

use dto::*;

/// 100-Nanosekunden-Ticks pro Sekunde.
pub const TICKS_PER_SECOND: u64 = 10_000_000;

pub fn secs_to_ticks(secs: f64) -> u64 {
    (secs.max(0.0) * TICKS_PER_SECOND as f64) as u64
}

pub(crate) fn ticks_to_secs(ticks: u64) -> u64 {
    ticks / TICKS_PER_SECOND
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("Jellyfin rejected the credentials")]
    Unauthorized,
    #[error("Jellyfin returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("could not reach Jellyfin: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("invalid server URL: {0}")]
    InvalidUrl(String),
    /// The server refuses downloads for this account (HTTP 403 on a download).
    #[error(
        "Downloading is not allowed for your Jellyfin account. An administrator can allow it \
         under Users → your user → Allow media downloading."
    )]
    DownloadNotAllowed,
    #[error("Quick Connect is switched off on this Jellyfin server. Log in with your password.")]
    QuickConnectDisabled,
    #[error("The Quick Connect code has expired. Start again for a new one.")]
    QuickConnectExpired,
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// So meldet sich die App beim Server an.
#[derive(Debug, Clone)]
pub struct Identity {
    pub client: String,
    pub device: String,
    pub device_id: String,
    pub version: String,
}

#[derive(Debug)]
pub struct AuthResult {
    pub token: SecretString,
    pub user_id: String,
    pub user_name: String,
}

/// A login by code that waits for approval.
#[derive(Debug, Clone)]
pub struct QuickConnectCode {
    /// What the user enters in the other app.
    pub code: String,
    /// Proves that this app asked for the code. Never shown.
    pub secret: SecretString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMethod {
    DirectPlay,
    DirectStream,
    Transcode,
}

impl PlayMethod {
    fn as_api(self) -> &'static str {
        match self {
            Self::DirectPlay => "DirectPlay",
            Self::DirectStream => "DirectStream",
            Self::Transcode => "Transcode",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExternalSubtitle {
    pub url: SecretString,
    pub title: Option<String>,
    pub language: Option<String>,
    /// File extension of the subtitle format, e.g. `ass` or `srt`.
    pub format: String,
}

/// A plain text subtitle inside the video file, which the server can hand out as a whole.
#[derive(Debug, Clone)]
pub struct EmbeddedSubtitle {
    /// Its place among the subtitle tracks inside the file, counted from 0.
    pub track: u32,
    pub url: SecretString,
}

/// What a download needs to know about a movie's or episode's file before it starts.
#[derive(Debug, Clone)]
pub struct MediaFile {
    /// Size in bytes, if the server knows it.
    pub size: Option<u64>,
    /// Container format as Jellyfin names it, e.g. `mkv` or `mp4`.
    pub container: Option<String>,
    pub subtitles: Vec<ExternalSubtitle>,
}

/// The body of a download as it arrives. Dropping it closes the connection.
pub struct DownloadBody {
    response: Response,
    /// Byte the body starts at: the requested one when the server resumed, 0 when it sends
    /// the whole file again.
    pub start: u64,
    /// Size of the whole file, if the server said.
    pub total: Option<u64>,
    /// `ETag` or `Last-Modified` of the file. Passed back on the next resume, so the server
    /// only continues the same version.
    pub validator: Option<String>,
}

impl std::fmt::Debug for DownloadBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadBody")
            .field("start", &self.start)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

impl DownloadBody {
    /// The next piece of the file, `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<impl AsRef<[u8]> + Send + use<>>> {
        Ok(self.response.chunk().await?)
    }
}

/// Reads `bytes <start>-<end>/<total>` from a `Content-Range` header.
fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let range = value.trim().strip_prefix("bytes ")?;
    let (span, total) = range.split_once('/')?;
    let start = span.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

/// Alles, was zum Abspielen und Melden einer Episode nötig ist.
#[derive(Debug, Clone)]
pub struct PlaybackTarget {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: Option<String>,
    pub play_method: PlayMethod,
    /// Die URL kann bei Transcoding einen API-Key enthalten und wird nie geloggt.
    pub url: SecretString,
    pub subtitles: Vec<ExternalSubtitle>,
    /// Only for a direct stream; a transcode leaves the tracks of the file behind.
    pub embedded_text: Vec<EmbeddedSubtitle>,
}

#[derive(Debug, Clone, Copy)]
pub struct ProgressReport<'a> {
    pub target: &'a PlaybackTarget,
    pub position_secs: f64,
    pub paused: bool,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// For downloads, which may take hours: no limit on the whole request, only on silence.
    transfer: reqwest::Client,
    base: String,
    identity: Identity,
    token: Option<SecretString>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

fn sanitize(value: &str) -> String {
    value.replace(['"', '\r', '\n'], "")
}

/// Ergänzt ein fehlendes Schema. Im lokalen Netz ist das `http`, weil Jellyfin dort
/// standardmäßig unverschlüsselt läuft. Alles andere bekommt `https`, damit das Passwort
/// nicht versehentlich im Klartext durchs Internet geht.
fn with_scheme(address: &str) -> String {
    let address = address.trim();
    if address.contains("://") {
        return address.to_owned();
    }
    let scheme = match url::Url::parse(&format!("http://{address}")) {
        Ok(url) if is_local_host(&url) => "http",
        _ => "https",
    };
    format!("{scheme}://{address}")
}

fn is_local_host(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Some(url::Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Some(url::Host::Domain(name)) => {
            !name.contains('.')
                || [".local", ".lan", ".home.arpa"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
        }
        None => false,
    }
}

impl Client {
    pub fn new(base_url: &str, identity: Identity) -> Result<Self> {
        let parsed = url::Url::parse(&with_scheme(base_url))
            .map_err(|e| Error::InvalidUrl(format!("{base_url}: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(Error::InvalidUrl(format!(
                "{base_url}: expected http or https"
            )));
        }
        let http = reqwest::Client::builder()
            .user_agent(format!("Musubi/{}", identity.version))
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        let transfer = reqwest::Client::builder()
            .user_agent(format!("Musubi/{}", identity.version))
            .connect_timeout(std::time::Duration::from_secs(10))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()?;
        Ok(Self {
            http,
            transfer,
            base: parsed.as_str().trim_end_matches('/').to_owned(),
            identity,
            token: None,
        })
    }

    pub fn with_token(mut self, token: SecretString) -> Self {
        self.token = Some(token);
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// Anmelde-Header für Streams im Format `Name: Wert`, den der Player jeder Anfrage mitgibt.
    pub fn stream_auth_header(&self) -> Option<SecretString> {
        self.token.as_ref().map(|t| {
            SecretString::from(format!(
                "Authorization: MediaBrowser Token=\"{}\"",
                sanitize(t.expose_secret())
            ))
        })
    }

    fn auth_value(&self) -> String {
        let id = &self.identity;
        let mut value = format!(
            "MediaBrowser Client=\"{}\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
            sanitize(&id.client),
            sanitize(&id.device),
            sanitize(&id.device_id),
            sanitize(&id.version),
        );
        if let Some(token) = &self.token {
            value.push_str(&format!(", Token=\"{}\"", sanitize(token.expose_secret())));
        }
        value
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base, path.trim_start_matches('/'))
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, self.url(path))
            .header(header::AUTHORIZATION, self.auth_value())
    }

    async fn send(request: RequestBuilder) -> Result<Response> {
        let response = request.send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(Error::Unauthorized);
        }
        let message = response.text().await.unwrap_or_default();
        Err(Error::Http {
            status: status.as_u16(),
            message: truncate(&message),
        })
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let response = Self::send(self.request(Method::GET, path).query(query)).await?;
        Ok(response.json().await?)
    }

    async fn post_empty<B: Serialize>(&self, path: &str, body: &B) -> Result<()> {
        Self::send(self.request(Method::POST, path).json(body)).await?;
        Ok(())
    }

    // Anmeldung --------------------------------------------------------------------------

    pub async fn check_server(&self) -> Result<String> {
        let info: PublicInfoDto = self.get_json("System/Info/Public", &[]).await?;
        Ok(info.server_name.unwrap_or_else(|| "Jellyfin".to_owned()))
    }

    pub async fn authenticate(&self, user: &str, password: &SecretString) -> Result<AuthResult> {
        let body = json!({ "Username": user, "Pw": password.expose_secret() });
        let response = Self::send(
            self.request(Method::POST, "Users/AuthenticateByName")
                .json(&body),
        )
        .await?;
        Self::auth_result(response).await
    }

    async fn auth_result(response: Response) -> Result<AuthResult> {
        let auth: AuthDto = response.json().await?;
        Ok(AuthResult {
            token: SecretString::from(auth.access_token),
            user_id: auth.user.id,
            user_name: auth.user.name,
        })
    }

    /// Starts a login by code. The user approves the code in an app they are logged in to.
    pub async fn quick_connect_start(&self) -> Result<QuickConnectCode> {
        let enabled: bool = self.get_json("QuickConnect/Enabled", &[]).await?;
        if !enabled {
            return Err(Error::QuickConnectDisabled);
        }
        let response = Self::send(self.request(Method::POST, "QuickConnect/Initiate")).await?;
        let started: QuickConnectDto = response.json().await?;
        Ok(QuickConnectCode {
            code: started.code,
            secret: SecretString::from(started.secret),
        })
    }

    /// Whether the user has approved the code.
    pub async fn quick_connect_approved(&self, secret: &SecretString) -> Result<bool> {
        let query = [("secret", secret.expose_secret().to_owned())];
        let found: Result<QuickConnectDto> = self.get_json("QuickConnect/Connect", &query).await;
        match found {
            Ok(state) => Ok(state.authenticated),
            // The server forgets codes after a while.
            Err(Error::Http { status: 404, .. }) => Err(Error::QuickConnectExpired),
            Err(error) => Err(error),
        }
    }

    /// Trades an approved code for a login.
    pub async fn quick_connect_finish(&self, secret: &SecretString) -> Result<AuthResult> {
        let body = json!({ "Secret": secret.expose_secret() });
        let request = self.request(Method::POST, "Users/AuthenticateWithQuickConnect");
        Self::auth_result(Self::send(request.json(&body)).await?).await
    }

    /// Sucht zum API-Key (der keinem Nutzer gehört) die Nutzer-ID über den Namen.
    pub async fn find_user(&self, name: &str) -> Result<(String, String)> {
        let users: Vec<UserDto> = self.get_json("Users", &[]).await?;
        users
            .into_iter()
            .find(|u| u.name.eq_ignore_ascii_case(name))
            .map(|u| (u.id, u.name))
            .ok_or_else(|| Error::Other(format!("no Jellyfin user named `{name}`")))
    }

    pub async fn logout(&self) -> Result<()> {
        Self::send(self.request(Method::POST, "Sessions/Logout")).await?;
        Ok(())
    }

    // Bibliothek -------------------------------------------------------------------------

    pub async fn libraries(&self, user_id: &str) -> Result<Vec<Library>> {
        let views: PagedDto<ItemDto> = self
            .get_json("UserViews", &[("userId", user_id.to_owned())])
            .await?;
        Ok(views
            .items
            .into_iter()
            .filter(|v| {
                matches!(
                    v.collection_type.as_deref(),
                    Some("tvshows" | "movies") | None
                )
            })
            .map(|v| Library {
                id: v.id,
                name: v.name,
                collection_type: v.collection_type,
            })
            .collect())
    }

    fn items_params(user_id: &str, query: &LibraryQuery) -> Vec<(&'static str, String)> {
        let types = match query.kind {
            Some(ItemKind::Series) => "Series",
            Some(ItemKind::Movie) => "Movie",
            None => "Series,Movie",
        };
        let (sort_by, ascending) = match query.sort {
            LibrarySort::Name => ("SortName", true),
            LibrarySort::Year => ("ProductionYear,SortName", false),
            LibrarySort::DateAdded => ("DateCreated,SortName", false),
            LibrarySort::Rating => ("CommunityRating,SortName", false),
        };
        let order = if ascending == query.reversed {
            "Descending"
        } else {
            "Ascending"
        };
        let mut params = vec![
            ("userId", user_id.to_owned()),
            ("recursive", "true".to_owned()),
            ("includeItemTypes", types.to_owned()),
            ("fields", "Overview,Genres,ProviderIds,Path".to_owned()),
            ("enableUserData", "true".to_owned()),
            ("sortBy", sort_by.to_owned()),
            ("sortOrder", order.to_owned()),
            ("startIndex", query.start.to_string()),
        ];
        if let Some(limit) = query.limit {
            params.push(("limit", limit.to_string()));
        }
        if let Some(id) = &query.library_id {
            params.push(("parentId", id.clone()));
        }
        if let Some(term) = query.search.as_deref().filter(|t| !t.is_empty()) {
            params.push(("searchTerm", term.to_owned()));
        }
        if !query.genres.is_empty() {
            // Genres may contain commas, so Jellyfin takes pipes here.
            let names = musubi_domain::server_genres(&query.genres);
            params.push(("genres", names.join("|")));
        }
        if !query.years.is_empty() {
            let years: Vec<String> = query.years.iter().map(i32::to_string).collect();
            params.push(("years", years.join(",")));
        }
        if let Some(status) = &query.status {
            params.push(("seriesStatus", status.clone()));
        }
        if query.unplayed_only {
            params.push(("filters", "IsUnplayed".to_owned()));
        }
        if query.favorites_only {
            params.push(("isFavorite", "true".to_owned()));
        }
        params
    }

    /// Eine Seite der Bibliothek samt Gesamtzahl.
    pub async fn items(
        &self,
        user_id: &str,
        query: &LibraryQuery,
    ) -> Result<(Vec<LibraryItem>, u32)> {
        let page: PagedDto<ItemDto> = self
            .get_json("Items", &Self::items_params(user_id, query))
            .await?;
        let total = page.total_record_count.unwrap_or(page.items.len() as u32);
        Ok((
            page.items
                .into_iter()
                .filter_map(ItemDto::into_library_item)
                .collect(),
            total,
        ))
    }

    /// Alle Seiten einer Abfrage.
    pub async fn all_items(&self, user_id: &str, query: &LibraryQuery) -> Result<Vec<LibraryItem>> {
        const PAGE: u32 = 200;
        let mut out = Vec::new();
        let mut current = query.clone();
        current.limit = Some(PAGE);
        loop {
            let (items, total) = self.items(user_id, &current).await?;
            let received = items.len() as u32;
            out.extend(items);
            current.start += received;
            if received == 0 || current.start >= total {
                return Ok(out);
            }
        }
    }

    pub async fn seasons(&self, user_id: &str, series_id: &str) -> Result<Vec<Season>> {
        let page: PagedDto<ItemDto> = self
            .get_json(
                &format!("Shows/{series_id}/Seasons"),
                &[
                    ("userId", user_id.to_owned()),
                    ("enableUserData", "true".to_owned()),
                    ("fields", "ProviderIds,ProductionYear".to_owned()),
                ],
            )
            .await?;
        Ok(page
            .items
            .into_iter()
            .map(|s| Season {
                number: s.index_number.unwrap_or(0),
                id: s.id,
                name: s.name,
                provider_ids: provider_map(s.provider_ids),
                year: s.production_year,
            })
            .collect())
    }

    pub async fn episodes(&self, user_id: &str, series_id: &str) -> Result<Vec<Episode>> {
        let page: PagedDto<ItemDto> = self
            .get_json(
                &format!("Shows/{series_id}/Episodes"),
                &[
                    ("userId", user_id.to_owned()),
                    ("fields", "Overview,Path".to_owned()),
                    ("enableUserData", "true".to_owned()),
                    ("isMissing", "false".to_owned()),
                ],
            )
            .await?;
        let mut episodes: Vec<Episode> = page
            .items
            .into_iter()
            .map(|e| e.into_episode(series_id))
            .collect();
        episodes.sort_by_key(|e| (e.season_number == 0, e.season_number, e.number));
        Ok(episodes)
    }

    pub async fn set_played(&self, user_id: &str, item_id: &str, played: bool) -> Result<()> {
        let method = if played { Method::POST } else { Method::DELETE };
        Self::send(
            self.request(method, &format!("UserPlayedItems/{item_id}"))
                .query(&[("userId", user_id)]),
        )
        .await?;
        Ok(())
    }

    /// Sets where the user stopped in an item and whether it counts as watched, e.g. after
    /// watching a downloaded file offline.
    pub async fn set_user_data(
        &self,
        user_id: &str,
        item_id: &str,
        position_secs: u64,
        played: bool,
    ) -> Result<()> {
        Self::send(
            self.request(Method::POST, &format!("UserItems/{item_id}/UserData"))
                .query(&[("userId", user_id)])
                .json(&json!({
                    "PlaybackPositionTicks": position_secs * TICKS_PER_SECOND,
                    "Played": played,
                })),
        )
        .await?;
        Ok(())
    }

    /// Adds the item to the user's Jellyfin favorites or removes it.
    pub async fn set_favorite(&self, user_id: &str, item_id: &str, favorite: bool) -> Result<()> {
        let method = if favorite {
            Method::POST
        } else {
            Method::DELETE
        };
        Self::send(
            self.request(method, &format!("UserFavoriteItems/{item_id}"))
                .query(&[("userId", user_id)]),
        )
        .await?;
        Ok(())
    }

    fn shelf_params(user_id: &str, limit: u32) -> Vec<(&'static str, String)> {
        vec![
            ("userId", user_id.to_owned()),
            ("limit", limit.to_string()),
            ("fields", "Overview".to_owned()),
            ("enableUserData", "true".to_owned()),
        ]
    }

    fn shelf(items: Vec<ItemDto>) -> Vec<ShelfItem> {
        items
            .into_iter()
            .filter_map(ItemDto::into_shelf_item)
            .collect()
    }

    /// Angefangene Episoden und Filme.
    pub async fn resume(&self, user_id: &str, limit: u32) -> Result<Vec<ShelfItem>> {
        let mut params = Self::shelf_params(user_id, limit);
        params.push(("mediaTypes", "Video".to_owned()));
        let page: PagedDto<ItemDto> = self.get_json("UserItems/Resume", &params).await?;
        Ok(Self::shelf(page.items))
    }

    /// Die jeweils nächste ungesehene Episode laufender Serien.
    pub async fn next_up(&self, user_id: &str, limit: u32) -> Result<Vec<ShelfItem>> {
        let params = Self::shelf_params(user_id, limit);
        let page: PagedDto<ItemDto> = self.get_json("Shows/NextUp", &params).await?;
        Ok(Self::shelf(page.items))
    }

    /// Zuletzt hinzugefügte Titel. Mehrere neue Episoden fasst der Server zur Serie zusammen.
    pub async fn latest(&self, user_id: &str, limit: u32) -> Result<Vec<ShelfItem>> {
        let mut params = Self::shelf_params(user_id, limit);
        params.push(("includeItemTypes", "Episode,Movie".to_owned()));
        params.push(("groupItems", "true".to_owned()));
        let items: Vec<ItemDto> = self.get_json("Items/Latest", &params).await?;
        Ok(Self::shelf(items))
    }

    /// When each series was watched last, from the `limit` episodes played most recently.
    pub async fn series_played(
        &self,
        user_id: &str,
        limit: u32,
    ) -> Result<BTreeMap<String, String>> {
        let page: PagedDto<ItemDto> = self
            .get_json(
                "Items",
                &[
                    ("userId", user_id.to_owned()),
                    ("recursive", "true".to_owned()),
                    ("includeItemTypes", "Episode".to_owned()),
                    ("filters", "IsPlayed".to_owned()),
                    ("enableUserData", "true".to_owned()),
                    ("enableImages", "false".to_owned()),
                    ("sortBy", "DatePlayed".to_owned()),
                    ("sortOrder", "Descending".to_owned()),
                    ("limit", limit.to_string()),
                ],
            )
            .await?;
        let mut series = BTreeMap::new();
        for (id, played) in page.items.into_iter().filter_map(ItemDto::into_played) {
            // Newest first, so the first one of a series counts.
            series.entry(id).or_insert(played);
        }
        Ok(series)
    }

    /// Series and movies in random order, only those with a backdrop.
    pub async fn featured(
        &self,
        user_id: &str,
        library_id: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Featured>> {
        let mut params = vec![
            ("userId", user_id.to_owned()),
            ("recursive", "true".to_owned()),
            ("includeItemTypes", "Series,Movie".to_owned()),
            ("imageTypes", "Backdrop".to_owned()),
            (
                "fields",
                "Overview,Genres,ProviderIds,Path,ChildCount,RecursiveItemCount,RemoteTrailers,\
                 LocalTrailerCount"
                    .to_owned(),
            ),
            ("enableUserData", "true".to_owned()),
            ("sortBy", "Random".to_owned()),
            ("limit", limit.to_string()),
        ];
        if let Some(id) = library_id {
            params.push(("parentId", id.to_owned()));
        }
        let page: PagedDto<ItemDto> = self.get_json("Items", &params).await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(ItemDto::into_featured)
            .collect())
    }

    /// The IDs of the trailer files that belong to a title.
    pub async fn local_trailers(&self, user_id: &str, item_id: &str) -> Result<Vec<String>> {
        let items: Vec<ItemDto> = self
            .get_json(
                &format!("Items/{item_id}/LocalTrailers"),
                &[("userId", user_id.to_owned())],
            )
            .await?;
        Ok(items.into_iter().map(|item| item.id).collect())
    }

    /// The episodes added last, newest first.
    pub async fn recent_episodes(&self, user_id: &str, limit: u32) -> Result<Vec<Episode>> {
        let page: PagedDto<ItemDto> = self
            .get_json(
                "Items",
                &[
                    ("userId", user_id.to_owned()),
                    ("recursive", "true".to_owned()),
                    ("includeItemTypes", "Episode".to_owned()),
                    ("isMissing", "false".to_owned()),
                    ("enableUserData", "true".to_owned()),
                    ("sortBy", "DateCreated".to_owned()),
                    ("sortOrder", "Descending".to_owned()),
                    ("limit", limit.to_string()),
                ],
            )
            .await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(|mut item| {
                let series_id = item.series_id.take()?;
                Some(item.into_episode(&series_id))
            })
            .collect())
    }

    /// Ein einzelnes Item, `None` wenn es keine Serie und kein Film ist.
    pub async fn item(&self, user_id: &str, item_id: &str) -> Result<Option<LibraryItem>> {
        let dto: ItemDto = self
            .get_json(
                &format!("Items/{item_id}"),
                &[("userId", user_id.to_owned())],
            )
            .await?;
        Ok(dto.into_library_item())
    }

    async fn image(&self, item_id: &str, kind: &str, max_width: u32) -> Result<Vec<u8>> {
        let response = Self::send(
            self.request(Method::GET, &format!("Items/{item_id}/Images/{kind}"))
                .query(&[
                    ("maxWidth", max_width.to_string()),
                    ("quality", "90".to_owned()),
                ]),
        )
        .await?;
        Ok(response.bytes().await?.to_vec())
    }

    pub async fn poster(&self, item_id: &str, max_width: u32) -> Result<Vec<u8>> {
        self.image(item_id, "Primary", max_width).await
    }

    pub async fn backdrop(&self, item_id: &str, max_width: u32) -> Result<Vec<u8>> {
        self.image(item_id, "Backdrop", max_width).await
    }

    /// The user's profile picture. Fails for users without one.
    pub async fn avatar(&self, user_id: &str) -> Result<Vec<u8>> {
        let request = self
            .request(Method::GET, "UserImage")
            .query(&[("userId", user_id)]);
        Ok(Self::send(request).await?.bytes().await?.to_vec())
    }

    /// The title as a picture with a transparent background. Not every item has one.
    pub async fn logo(&self, item_id: &str, max_width: u32) -> Result<Vec<u8>> {
        self.image(item_id, "Logo", max_width).await
    }

    // Wiedergabe -------------------------------------------------------------------------

    /// Fragt den Server, wie das Item abgespielt werden soll. GStreamer mit `gst-libav` spielt
    /// praktisch jedes Format, das Geräteprofil erlaubt deshalb alles und Transcoding bleibt
    /// reiner Fallback.
    pub async fn playback_target(
        &self,
        user_id: &str,
        item_id: &str,
        max_bitrate: Option<u64>,
    ) -> Result<PlaybackTarget> {
        let mut profile = json!({
            "Name": "Musubi",
            "DirectPlayProfiles": [{ "Type": "Video" }, { "Type": "Audio" }],
            "TranscodingProfiles": [{
                "Type": "Video",
                "Container": "ts",
                "Protocol": "hls",
                "Context": "Streaming",
                "VideoCodec": "h264,hevc",
                "AudioCodec": "aac,opus,flac,mp3",
                "MaxAudioChannels": "6",
                "BreakOnNonKeyFrames": true
            }],
            "SubtitleProfiles": [
                { "Format": "ass", "Method": "External" },
                { "Format": "ssa", "Method": "External" },
                { "Format": "srt", "Method": "External" },
                { "Format": "vtt", "Method": "External" },
                { "Format": "pgssub", "Method": "Embed" },
                { "Format": "dvdsub", "Method": "Embed" },
                { "Format": "ass", "Method": "Embed" },
                { "Format": "srt", "Method": "Embed" }
            ]
        });
        let mut body = json!({
            "UserId": user_id,
            "EnableDirectPlay": true,
            "EnableDirectStream": true,
            "EnableTranscoding": true,
            "AutoOpenLiveStream": false,
        });
        if let Some(bitrate) = max_bitrate {
            body["MaxStreamingBitrate"] = json!(bitrate);
            profile["MaxStreamingBitrate"] = json!(bitrate);
        }
        body["DeviceProfile"] = profile;

        let response = Self::send(
            self.request(Method::POST, &format!("Items/{item_id}/PlaybackInfo"))
                .query(&[("userId", user_id)])
                .json(&body),
        )
        .await?;
        let info: PlaybackInfoDto = response.json().await?;
        if let Some(code) = info.error_code {
            return Err(Error::Other(format!("Jellyfin refused playback: {code}")));
        }
        let source = info
            .media_sources
            .into_iter()
            .next()
            .ok_or_else(|| Error::Other("item has no playable media source".to_owned()))?;
        self.target_from_source(item_id, info.play_session_id, source)
    }

    fn target_from_source(
        &self,
        item_id: &str,
        play_session_id: Option<String>,
        source: MediaSourceDto,
    ) -> Result<PlaybackTarget> {
        let (url, play_method) = if source.supports_direct_play || source.supports_direct_stream {
            let mut url = url::Url::parse(&self.url(&format!("Videos/{item_id}/stream")))
                .map_err(|e| Error::InvalidUrl(e.to_string()))?;
            {
                let mut query = url.query_pairs_mut();
                query
                    .append_pair("static", "true")
                    .append_pair("mediaSourceId", &source.id);
                if let Some(tag) = &source.e_tag {
                    query.append_pair("Tag", tag);
                }
                if let Some(session) = &play_session_id {
                    query.append_pair("PlaySessionId", session);
                }
            }
            (url.to_string(), PlayMethod::DirectStream)
        } else if let Some(path) = &source.transcoding_url {
            (self.url(path), PlayMethod::Transcode)
        } else {
            return Err(Error::Other(
                "server offers no way to stream this item".to_owned(),
            ));
        };

        let subtitles = self.external_subtitles(item_id, &source);
        let embedded_text = match play_method {
            PlayMethod::Transcode => Vec::new(),
            _ => self.embedded_text(item_id, &source),
        };
        Ok(PlaybackTarget {
            embedded_text,
            item_id: item_id.to_owned(),
            media_source_id: source.id,
            play_session_id,
            play_method,
            url: SecretString::from(url),
            subtitles,
        })
    }

    /// Subtitle files that sit next to the video instead of inside it.
    fn external_subtitles(&self, item_id: &str, source: &MediaSourceDto) -> Vec<ExternalSubtitle> {
        source
            .media_streams
            .iter()
            .filter(|s| s.stream_type.as_deref() == Some("Subtitle"))
            .filter(|s| s.is_external || s.delivery_method.as_deref() == Some("External"))
            .filter_map(|s| {
                let format = match s.codec.as_deref()? {
                    "subrip" => "srt",
                    other => other,
                };
                let url = match &s.delivery_url {
                    Some(path) if path.starts_with("http") => path.clone(),
                    Some(path) => self.url(path),
                    None => self.url(&format!(
                        "Videos/{item_id}/{}/Subtitles/{}/Stream.{format}",
                        source.id, s.index
                    )),
                };
                Some(ExternalSubtitle {
                    url: SecretString::from(url),
                    title: s.display_title.clone().or_else(|| s.title.clone()),
                    language: s.language.clone(),
                    format: format.to_owned(),
                })
            })
            .collect()
    }

    /// The plain text subtitles inside the video file. Styled ones are drawn by the player.
    fn embedded_text(&self, item_id: &str, source: &MediaSourceDto) -> Vec<EmbeddedSubtitle> {
        let mut inside: Vec<_> = source
            .media_streams
            .iter()
            .filter(|s| s.stream_type.as_deref() == Some("Subtitle") && !s.is_external)
            .collect();
        inside.sort_by_key(|s| s.index);
        inside
            .into_iter()
            .zip(0..)
            .filter(|(s, _)| {
                matches!(
                    s.codec.as_deref(),
                    Some("subrip" | "srt" | "webvtt" | "mov_text")
                )
            })
            .map(|(s, track)| EmbeddedSubtitle {
                track,
                url: SecretString::from(self.url(&format!(
                    "Videos/{item_id}/{}/Subtitles/{}/Stream.srt",
                    source.id, s.index
                ))),
            })
            .collect()
    }

    // Downloads --------------------------------------------------------------------------

    /// Size, container and external subtitles of a movie's or episode's file.
    pub async fn media_file(&self, user_id: &str, item_id: &str) -> Result<MediaFile> {
        let info: PlaybackInfoDto = self
            .get_json(
                &format!("Items/{item_id}/PlaybackInfo"),
                &[("userId", user_id.to_owned())],
            )
            .await?;
        let source = info
            .media_sources
            .into_iter()
            .next()
            .ok_or_else(|| Error::Other("item has no media file".to_owned()))?;
        Ok(MediaFile {
            size: source.size,
            container: source.container.clone(),
            subtitles: self.external_subtitles(item_id, &source),
        })
    }

    /// Starts downloading the original file, from byte `from` on. With a `validator` from
    /// an earlier attempt the server only continues if the file is still the same version;
    /// otherwise it sends the whole file and [`DownloadBody::start`] is 0.
    pub async fn download(
        &self,
        item_id: &str,
        from: u64,
        validator: Option<&str>,
    ) -> Result<DownloadBody> {
        let mut request = self
            .transfer
            .get(self.url(&format!("Items/{item_id}/Download")))
            .header(header::AUTHORIZATION, self.auth_value());
        if from > 0 {
            request = request.header(header::RANGE, format!("bytes={from}-"));
            if let Some(validator) = validator {
                request = request.header(header::IF_RANGE, validator);
            }
        }
        let response = request.send().await?;
        let status = response.status();
        if status == StatusCode::FORBIDDEN {
            return Err(Error::DownloadNotAllowed);
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized);
        }
        if !status.is_success() {
            let message = response.text().await.unwrap_or_default();
            return Err(Error::Http {
                status: status.as_u16(),
                message: truncate(&message),
            });
        }
        let headers = response.headers();
        let text = |name: header::HeaderName| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let validator = text(header::ETAG).or_else(|| text(header::LAST_MODIFIED));
        let (start, total) = if status == StatusCode::PARTIAL_CONTENT {
            let (start, total) = text(header::CONTENT_RANGE)
                .as_deref()
                .and_then(content_range)
                .ok_or_else(|| Error::Other("server resumed without a valid range".to_owned()))?;
            if start != from {
                return Err(Error::Other(format!(
                    "server resumed at byte {start} instead of {from}"
                )));
            }
            (start, total)
        } else {
            (0, response.content_length())
        };
        Ok(DownloadBody {
            response,
            start,
            total,
            validator,
        })
    }

    /// The bytes of an external subtitle file. Only files on this server are fetched, so the
    /// token never goes to another host.
    pub async fn subtitle_file(&self, subtitle: &ExternalSubtitle) -> Result<Vec<u8>> {
        let url = subtitle.url.expose_secret();
        if !url.starts_with(&format!("{}/", self.base)) {
            return Err(Error::Other(
                "subtitle file is not on the Jellyfin server".to_owned(),
            ));
        }
        let request = self
            .transfer
            .get(url)
            .header(header::AUTHORIZATION, self.auth_value());
        let response = Self::send(request).await?;
        Ok(response.bytes().await?.to_vec())
    }

    fn report_body(report: ProgressReport<'_>) -> serde_json::Value {
        json!({
            "ItemId": report.target.item_id,
            "MediaSourceId": report.target.media_source_id,
            "PlaySessionId": report.target.play_session_id,
            "PlayMethod": report.target.play_method.as_api(),
            "PositionTicks": secs_to_ticks(report.position_secs),
            "IsPaused": report.paused,
            "IsMuted": false,
            "CanSeek": true,
        })
    }

    /// The parts of an episode or movie that can be skipped. Servers before 10.10 do not know
    /// them, and neither do servers where nothing has detected any; both give an empty list.
    pub async fn segments(&self, item_id: &str) -> Result<Vec<Segment>> {
        let found: Result<PagedDto<MediaSegmentDto>> = self
            .get_json(&format!("MediaSegments/{item_id}"), &[])
            .await;
        match found {
            Ok(page) => Ok(page
                .items
                .into_iter()
                .filter_map(MediaSegmentDto::into_segment)
                .collect()),
            Err(Error::Http { status: 404, .. }) => Ok(vec![]),
            Err(error) => Err(error),
        }
    }

    /// The layout of the preview pictures for the seek bar. `None` before Jellyfin 10.9 and
    /// for libraries without trickplay images.
    pub async fn previews(&self, user_id: &str, item_id: &str) -> Result<Option<Previews>> {
        let dto: TrickplayDto = self
            .get_json(
                &format!("Items/{item_id}"),
                &[("userId", user_id.to_owned())],
            )
            .await?;
        Ok(dto.into_previews(item_id))
    }

    /// One sheet of preview pictures as an image file.
    pub async fn preview_sheet(&self, previews: &Previews, sheet: u32) -> Result<Vec<u8>> {
        let path = format!(
            "Videos/{}/Trickplay/{}/{sheet}.jpg",
            previews.item_id, previews.width
        );
        let response = Self::send(
            self.request(Method::GET, &path)
                .query(&[("mediaSourceId", &previews.source_id)]),
        )
        .await?;
        Ok(response.bytes().await?.to_vec())
    }

    pub async fn report_started(&self, report: ProgressReport<'_>) -> Result<()> {
        self.post_empty("Sessions/Playing", &Self::report_body(report))
            .await
    }

    pub async fn report_progress(&self, report: ProgressReport<'_>) -> Result<()> {
        self.post_empty("Sessions/Playing/Progress", &Self::report_body(report))
            .await
    }

    pub async fn report_stopped(&self, report: ProgressReport<'_>) -> Result<()> {
        self.post_empty("Sessions/Playing/Stopped", &Self::report_body(report))
            .await
    }
}

fn truncate(text: &str) -> String {
    text.chars().take(300).collect()
}

pub(crate) fn provider_map(
    ids: Option<BTreeMap<String, Option<String>>>,
) -> BTreeMap<String, String> {
    ids.unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Client, LibraryQuery, with_scheme};

    #[test]
    fn favorites_only_asks_for_the_favorite_flag() {
        let has_flag = |query: &LibraryQuery| {
            Client::items_params("u1", query)
                .iter()
                .any(|(key, value)| *key == "isFavorite" && value == "true")
        };
        assert!(!has_flag(&LibraryQuery::default()));
        let order = |sort, reversed| {
            let query = LibraryQuery {
                sort,
                reversed,
                ..LibraryQuery::default()
            };
            Client::items_params("u", &query)
                .into_iter()
                .find(|(key, _)| *key == "sortOrder")
                .map(|(_, value)| value)
        };
        use super::LibrarySort::{DateAdded, Name};
        assert_eq!(order(Name, false).as_deref(), Some("Ascending"));
        assert_eq!(order(Name, true).as_deref(), Some("Descending"));
        assert_eq!(order(DateAdded, false).as_deref(), Some("Descending"));
        assert_eq!(order(DateAdded, true).as_deref(), Some("Ascending"));
        assert!(has_flag(&LibraryQuery {
            favorites_only: true,
            ..LibraryQuery::default()
        }));
    }

    #[test]
    fn local_addresses_get_http() {
        let cases = [
            ("192.168.0.130", "http://192.168.0.130"),
            ("192.168.0.130:8096", "http://192.168.0.130:8096"),
            (" 10.0.0.5:8096 ", "http://10.0.0.5:8096"),
            ("localhost:8096", "http://localhost:8096"),
            ("nas:8096", "http://nas:8096"),
            ("jellyfin.local", "http://jellyfin.local"),
            ("[::1]:8096", "http://[::1]:8096"),
        ];
        for (input, expected) in cases {
            assert_eq!(with_scheme(input), expected);
        }
    }

    #[test]
    fn public_addresses_get_https() {
        assert_eq!(
            with_scheme("jellyfin.example.org"),
            "https://jellyfin.example.org"
        );
        assert_eq!(with_scheme("8.8.8.8:8096"), "https://8.8.8.8:8096");
    }

    #[test]
    fn explicit_schemes_are_kept() {
        assert_eq!(with_scheme("http://example.org"), "http://example.org");
        assert_eq!(with_scheme("https://10.0.0.5"), "https://10.0.0.5");
    }
}
