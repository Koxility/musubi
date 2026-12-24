//! Everything about the user's Kura server: the login by API key, what its sites offer,
//! and asking for titles.

use std::path::PathBuf;

use musubi_domain::{
    CalendarDay, KuraAccount, KuraCatalog, KuraOrder, KuraOrdered, KuraQueue, KuraRelease,
    KuraRequest, KuraSeries, KuraSite, KuraTitle, RequestAction,
};
use musubi_kura::Client;
use musubi_store::SecretKey;
use secrecy::{ExposeSecret, SecretString};

use crate::inner::Inner;
use crate::{Core, CoreError, Result, Service};

const META_USER_NAME: &str = "kura.user_name";
const META_ADMIN: &str = "kura.admin";

#[derive(Clone)]
pub(crate) struct KuraSession {
    pub client: Client,
    pub account: KuraAccount,
}

/// What the start page of a site shows. A list that could not be read is empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KuraFront {
    pub new: Vec<KuraTitle>,
    pub popular: Vec<KuraTitle>,
    pub releases: Vec<KuraRelease>,
}

impl Inner {
    pub fn kura(&self) -> Option<KuraSession> {
        self.kura.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_kura(&self, session: Option<KuraSession>) {
        *self.kura.write().unwrap_or_else(|e| e.into_inner()) = session;
    }

    async fn remember_kura_account(&self, account: &KuraAccount) -> Result<()> {
        self.db.meta_set(META_USER_NAME, &account.name).await?;
        let admin = if account.admin { "1" } else { "0" };
        self.db.meta_set(META_ADMIN, admin).await?;
        Ok(())
    }

    /// Takes up the saved login without asking the server.
    pub async fn restore_kura(&self) -> Result<()> {
        let url = self.config().kura.url;
        let key = self.secrets.get(SecretKey::KuraApiKey)?;
        let name = self.db.meta_get(META_USER_NAME).await?;
        if let (Some(url), Some(key), Some(name)) = (url, key, name) {
            // An address someone broke by hand must not keep the app from starting.
            match Client::new(&url, key) {
                Ok(client) => {
                    let admin = self.db.meta_get(META_ADMIN).await?.as_deref() == Some("1");
                    let account = KuraAccount { name, admin };
                    self.set_kura(Some(KuraSession { client, account }));
                }
                Err(error) => tracing::warn!(%error, "the saved Kura login is not usable"),
            }
        }
        Ok(())
    }
}

impl Core {
    fn require_kura(&self) -> Result<KuraSession> {
        self.inner
            .kura()
            .ok_or(CoreError::NotLoggedIn(Service::Kura))
    }

    /// Checks the key with the server and keeps both once it is accepted.
    pub async fn connect_kura(&self, url: &str, key: &SecretString) -> Result<KuraAccount> {
        let key = SecretString::from(key.expose_secret().trim().to_owned());
        let client = Client::new(url, key.clone())?;
        let account = client.status().await?.account;
        self.inner.secrets.set(SecretKey::KuraApiKey, &key)?;
        self.inner.remember_kura_account(&account).await?;
        let base = client.base_url().to_owned();
        self.update_config(|c| c.kura.url = Some(base))?;
        self.inner.set_kura(Some(KuraSession {
            client,
            account: account.clone(),
        }));
        Ok(account)
    }

    /// Forgets the key. It stays valid until it is deleted in Kura.
    pub async fn disconnect_kura(&self) -> Result<()> {
        self.inner.set_kura(None);
        self.inner.secrets.delete(SecretKey::KuraApiKey)?;
        self.inner.db.meta_delete(META_USER_NAME).await?;
        self.inner.db.meta_delete(META_ADMIN).await?;
        Ok(())
    }

    /// The sites that are switched on. Notices on the way when the account's role changed.
    pub async fn kura_sites(&self) -> Result<Vec<KuraSite>> {
        let session = self.require_kura()?;
        let status = session.client.status().await?;
        if status.account != session.account {
            self.inner.remember_kura_account(&status.account).await?;
            let mut current = self.inner.kura.write().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = current.as_mut() {
                current.account = status.account;
            }
        }
        Ok(status.sites)
    }

    /// The lists of a site's start page. Fails only when none of them could be read.
    pub async fn kura_front(&self, site: &KuraSite) -> Result<KuraFront> {
        let client = self.require_kura()?.client;
        let (new, popular, releases) = tokio::join!(
            client.new_titles(site),
            client.popular(site),
            client.releases(site)
        );
        if let (Err(_), Err(_), Err(error)) = (&new, &popular, &releases) {
            tracing::warn!(%error, "Kura's start page could not be read");
            return Err(new.map(|_| ()).err().map_or_else(
                || CoreError::Invalid("Kura did not answer".to_owned()),
                Into::into,
            ));
        }
        Ok(KuraFront {
            new: new.unwrap_or_default(),
            popular: popular.unwrap_or_default(),
            releases: releases.unwrap_or_default(),
        })
    }

    /// The full list of a site, ready for suggestions while typing.
    pub async fn kura_catalog(&self, site: &KuraSite) -> Result<KuraCatalog> {
        let titles = self.require_kura()?.client.catalog(site).await?;
        Ok(KuraCatalog::new(titles))
    }

    pub async fn kura_calendar(&self) -> Result<Vec<CalendarDay>> {
        let client = self.require_kura()?.client;
        Ok(client.calendar(&KuraSite::aniworld()).await?)
    }

    pub async fn kura_series(&self, site: &KuraSite, slug: &str) -> Result<KuraSeries> {
        Ok(self.require_kura()?.client.series(site, slug).await?)
    }

    pub async fn kura_requests(&self) -> Result<Vec<KuraRequest>> {
        Ok(self.require_kura()?.client.requests().await?)
    }

    pub async fn kura_queue(&self) -> Result<KuraQueue> {
        Ok(self.require_kura()?.client.queue().await?)
    }

    /// Asks for a title. For an admin the download starts without a request.
    pub async fn kura_order(&self, order: &KuraOrder) -> Result<KuraOrdered> {
        let session = self.require_kura()?;
        Ok(session.client.order(order, session.account.admin).await?)
    }

    pub async fn kura_decide(&self, id: i64, action: RequestAction) -> Result<()> {
        Ok(self.require_kura()?.client.decide(id, action).await?)
    }

    /// Path to a cover from one of Kura's sites. The server fetches it, so Musubi itself
    /// never contacts the site.
    pub async fn kura_cover(&self, url: &str) -> Result<PathBuf> {
        let path = self.image_path("kura", url);
        if !path.exists() {
            let bytes = self.require_kura()?.client.cover(url).await?;
            self.store_image(&path, &bytes).await?;
        }
        Ok(path)
    }
}
