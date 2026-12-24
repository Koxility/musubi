//! Client for the API of a Kura server, with an API key.

use musubi_domain::{
    CalendarDay, KuraAccount, KuraOrder, KuraOrdered, KuraQueue, KuraRelease, KuraRequest,
    KuraSeries, KuraSite, KuraTitle, RequestAction,
};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use thiserror::Error;
use url::Url;

/// Kura reads a site for many answers, and a slow site takes its time.
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum Error {
    #[error(
        "Kura does not accept this API key. Create a new one in Kura and enter it in Settings."
    )]
    Unauthorized,
    /// Kura answers with a text for people.
    #[error("Kura: {0}")]
    Refused(String),
    #[error("Kura returned HTTP {0}")]
    Http(u16),
    #[error("this address does not answer like a Kura server")]
    NotKura,
    #[error("could not reach Kura: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("invalid Kura address: {0}")]
    InvalidUrl(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Who the key belongs to, and what the server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub account: KuraAccount,
    /// The sites that are switched on.
    pub sites: Vec<KuraSite>,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    key: SecretString,
}

fn parse_base(input: &str) -> Result<Url> {
    let input = input.trim().trim_end_matches('/');
    let input = input.strip_suffix("/api/v1").unwrap_or(input);
    let url = Url::parse(input)
        .map_err(|_| Error::InvalidUrl("it has to start with http:// or https://".to_owned()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Error::InvalidUrl(
            "it has to start with http:// or https://".to_owned(),
        ));
    }
    Ok(url)
}

/// Lists and pages are JSON; a web page in its place means the address is something else.
async fn read<T: DeserializeOwned>(response: Response) -> Result<T> {
    response.json().await.map_err(|error| {
        if error.is_decode() {
            Error::NotKura
        } else {
            Error::Transport(error)
        }
    })
}

impl Client {
    pub fn new(url: &str, key: SecretString) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Musubi/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            base: parse_base(url)?,
            key,
        })
    }

    pub fn base_url(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    fn request(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let mut url = self.base.clone();
        // Slugs come from the server; as segments they cannot lead to another path.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().extend(["api", "v1"]).extend(path);
        }
        self.http
            .request(method, url)
            .bearer_auth(self.key.expose_secret())
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }
        let response = request.send().await?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized);
        }
        if !status.is_success() {
            return Err(match response.json::<Failure>().await {
                Ok(failure) => Error::Refused(failure.error),
                Err(_) => Error::Http(status.as_u16()),
            });
        }
        Ok(response)
    }

    async fn get<T: DeserializeOwned>(&self, path: &[&str]) -> Result<T> {
        read(self.send(self.request(Method::GET, path)).await?).await
    }

    pub async fn status(&self) -> Result<Status> {
        #[derive(Deserialize)]
        struct User {
            name: String,
            role: String,
        }
        #[derive(Deserialize)]
        struct Body {
            user: Option<User>,
            sites: Vec<KuraSite>,
        }
        let body: Body = self.get(&["status"]).await?;
        let user = body.user.ok_or(Error::Unauthorized)?;
        Ok(Status {
            account: KuraAccount {
                name: user.name,
                admin: user.role == "admin",
            },
            sites: body.sites,
        })
    }

    /// Every title of a site with its other names.
    pub async fn catalog(&self, site: &KuraSite) -> Result<Vec<KuraTitle>> {
        self.get(&["catalog", &site.0]).await
    }

    pub async fn new_titles(&self, site: &KuraSite) -> Result<Vec<KuraTitle>> {
        self.get(&["new", &site.0]).await
    }

    pub async fn popular(&self, site: &KuraSite) -> Result<Vec<KuraTitle>> {
        self.get(&["popular", &site.0]).await
    }

    /// The newest episodes; empty for sites that do not list them.
    pub async fn releases(&self, site: &KuraSite) -> Result<Vec<KuraRelease>> {
        self.get(&["new-episodes", &site.0]).await
    }

    /// Today and the next six days.
    pub async fn calendar(&self, site: &KuraSite) -> Result<Vec<CalendarDay>> {
        self.get(&["calendar", &site.0]).await
    }

    pub async fn series(&self, site: &KuraSite, slug: &str) -> Result<KuraSeries> {
        self.get(&["series", &site.0, slug]).await
    }

    /// A cover from one of the sites, through the server.
    pub async fn cover(&self, url: &str) -> Result<Vec<u8>> {
        let request = self.request(Method::GET, &["cover"]).query(&[("url", url)]);
        Ok(self.send(request).await?.bytes().await?.to_vec())
    }

    /// The account's own requests, or everyone's for an admin.
    pub async fn requests(&self) -> Result<Vec<KuraRequest>> {
        self.get(&["requests"]).await
    }

    pub async fn queue(&self) -> Result<KuraQueue> {
        self.get(&["queue", "view"]).await
    }

    /// Queues the order right away as an `admin`, and asks the admins for it otherwise.
    pub async fn order(&self, order: &KuraOrder, admin: bool) -> Result<KuraOrdered> {
        #[derive(Deserialize)]
        struct Queued {
            queued: u64,
        }
        let mut body = json!({
            "site": order.site,
            "slug": order.slug,
            "all": order.pick.all,
            "seasons": order.pick.seasons,
            "episodes": order.pick.episodes,
        });
        if let Some(language) = order.language {
            body["language"] = json!(language);
        }
        let path = if admin { "queue" } else { "requests" };
        let response = self
            .send(self.request(Method::POST, &[path]).json(&body))
            .await?;
        if admin {
            let answer: Queued = read(response).await?;
            Ok(KuraOrdered::Queued(answer.queued))
        } else {
            Ok(KuraOrdered::Requested)
        }
    }

    pub async fn decide(&self, id: i64, action: RequestAction) -> Result<()> {
        let action = match action {
            RequestAction::Accept => "accept",
            RequestAction::Reject => "reject",
            RequestAction::Cancel => "cancel",
        };
        let path = ["requests", &id.to_string(), action];
        self.send(self.request(Method::POST, &path)).await?;
        Ok(())
    }
}
