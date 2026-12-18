//! Operator-managed public identities. Only an operator can bind a domain or
//! choose a credential. A team name or request header is never an identity.
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

#[derive(Clone, Default)]
pub struct Brand {
    pub aliases: BTreeMap<String, String>,
    pub team_id: String,
    pub slug: String,
    pub name: String,
    pub base_url: String,
    pub from_email: Option<String>,
    pub smtp_password_env: Option<String>,
    pub accent: Option<String>,
    pub logo_url: Option<String>,
    pub favicon_url: Option<String>,
    pub logo: Option<Image>,
    pub favicon: Option<Image>,
}

#[derive(Clone)]
pub struct Image {
    pub mime: &'static str,
    pub bytes: axum::body::Bytes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(default)]
    aliases: BTreeMap<String, String>,
    team_id: String,
    domain: String,
    name: String,
    from_email: Option<String>,
    smtp_password_env: Option<String>,
    accent: Option<String>,
    logo: Option<String>,
    favicon: Option<String>,
}

fn image(dir: &Path, file: Option<String>) -> Result<Option<Image>> {
    let Some(file) = file else { return Ok(None) };
    ensure!(
        Path::new(&file).file_name().and_then(|v| v.to_str()) == Some(&file),
        "expected an image filename"
    );
    let path = dir.join(file);
    ensure!(
        path.metadata()?.len() <= 2 * 1024 * 1024,
        "brand image exceeds 2 MiB"
    );
    let bytes = std::fs::read(path)?;
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        bail!("expected PNG, JPEG or WebP")
    };
    Ok(Some(Image {
        mime,
        bytes: bytes.into(),
    }))
}

pub(crate) fn slug_segment(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn valid_domain(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
        && host.parse::<std::net::IpAddr>().is_err()
}

#[derive(Default)]
pub struct Registry {
    pub primary: String,
    pub teams: Vec<Brand>,
}

impl Registry {
    pub(crate) async fn parse(
        pool: &SqlitePool,
        json: &str,
        dir: &Path,
        primary: &str,
    ) -> Result<Self> {
        let entries: Vec<Entry> = serde_json::from_str(json)?;
        let primary = primary
            .trim_end_matches('/')
            .strip_prefix("https://")
            .context("set CALRS_BASE_URL to the shared HTTPS origin")?;
        ensure!(valid_domain(primary), "invalid shared hostname");
        let mut reg = Self {
            primary: primary.to_owned(),
            teams: vec![],
        };
        for e in entries {
            ensure!(
                valid_domain(&e.domain) && e.domain != primary,
                "invalid or reserved brand domain {}",
                e.domain
            );
            let base_url = format!("https://{}", e.domain);
            ensure!(
                !reg.teams
                    .iter()
                    .any(|b| b.team_id == e.team_id || b.base_url == base_url),
                "duplicate domain or team ID"
            );
            ensure!(
                !e.name.trim().is_empty() && !e.name.chars().any(char::is_control),
                "invalid brand name"
            );
            if let Some(accent) = &e.accent {
                ensure!(
                    accent.len() == 7
                        && accent.starts_with('#')
                        && accent[1..].bytes().all(|c| c.is_ascii_hexdigit()),
                    "expected #RRGGBB accent"
                );
            }
            if let Some(addr) = &e.from_email {
                ensure!(
                    addr.parse::<lettre::Address>().is_ok(),
                    "invalid brand sender"
                );
            }
            if let Some(key) = &e.smtp_password_env {
                ensure!(
                    e.from_email.is_some()
                        && key.starts_with("CALRS_BRAND_SMTP_")
                        && key
                            .bytes()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'),
                    "invalid brand SMTP variable or missing sender"
                );
                ensure!(
                    std::env::var(key).is_ok_and(|v| !v.trim().is_empty()),
                    "missing brand credential {key}"
                );
            }
            let slug: String = sqlx::query_scalar("SELECT slug FROM teams WHERE id = ?")
                .bind(&e.team_id)
                .fetch_one(pool)
                .await
                .with_context(|| format!("missing team for {}", e.domain))?;
            ensure!(slug_segment(&slug), "unsupported team slug");
            for (alias, target) in &e.aliases {
                ensure!(
                    slug_segment(alias)
                        && slug_segment(target)
                        && !matches!(
                            alias.as_str(),
                            "source"
                                | "logo"
                                | "favicon"
                                | "brand-logo"
                                | "dashboard"
                                | "auth"
                                | "mcp"
                                | "api"
                                | "oauth"
                                | "team"
                                | "u"
                                | "booking"
                        ),
                    "invalid or reserved short link for {}",
                    e.domain
                );
            }
            let logo = image(dir, e.logo)?;
            let favicon = image(dir, e.favicon)?;
            reg.teams.push(Brand {
                aliases: e.aliases,
                team_id: e.team_id,
                slug,
                name: e.name,
                base_url,
                from_email: e.from_email,
                smtp_password_env: e.smtp_password_env,
                accent: e.accent,
                logo_url: logo.as_ref().map(|_| "/brand-assets/logo".into()),
                favicon_url: favicon.as_ref().map(|_| "/brand-assets/favicon".into()),
                logo,
                favicon,
            });
        }
        Ok(reg)
    }
}

static CONFIG: OnceLock<Registry> = OnceLock::new();
tokio::task_local! {pub static ACTIVE: &'static Brand;}
pub fn current() -> Option<&'static Brand> {
    ACTIVE.try_with(|b| *b).ok()
}
#[cfg(test)]
tokio::task_local! {pub static TEST_REGISTRY: &'static Registry;}
pub fn registry() -> Option<&'static Registry> {
    #[cfg(test)]
    if let Ok(reg) = TEST_REGISTRY.try_with(|r| *r) {
        return Some(reg);
    }
    CONFIG.get()
}
pub async fn init(pool: &SqlitePool) -> Result<()> {
    let Some(path) = std::env::var_os("CALRS_BRANDS_FILE") else {
        return Ok(());
    };
    let path = Path::new(&path);
    let primary =
        std::env::var("CALRS_BASE_URL").context("set CALRS_BASE_URL for branded domains")?;
    let reg = Registry::parse(
        pool,
        &std::fs::read_to_string(path)?,
        path.parent().unwrap_or(Path::new(".")),
        &primary,
    )
    .await?;
    CONFIG
        .set(reg)
        .map_err(|_| anyhow::anyhow!("brands already initialized"))
}
pub fn by_slug(slug: &str) -> Option<&'static Brand> {
    registry()?.teams.iter().find(|b| b.slug == slug)
}
pub fn by_team_id(id: &str) -> Option<&'static Brand> {
    registry()?.teams.iter().find(|b| b.team_id == id)
}

/// Lack of a configured brand is normal. An unresolved booking is not:
/// sending under the shared identity in that case could contact a guest
/// with a different business's address and links.
#[derive(Clone, Copy)]
pub enum MailRoute<'a> {
    Instance,
    Team(&'a Brand),
    Unresolved,
}

fn mail_route(id: Result<Option<String>, sqlx::Error>) -> MailRoute<'static> {
    match id {
        Ok(id) => id
            .as_deref()
            .and_then(by_team_id)
            .map_or(MailRoute::Instance, MailRoute::Team),
        Err(error) => {
            tracing::error!(%error, "could not resolve booking team, skipping delivery");
            MailRoute::Unresolved
        }
    }
}

pub async fn for_event(pool: &SqlitePool, event_id: &str) -> MailRoute<'static> {
    if registry().is_none() {
        return MailRoute::Instance;
    }
    mail_route(
        sqlx::query_scalar("SELECT team_id FROM event_types WHERE id=?")
            .bind(event_id)
            .fetch_one(pool)
            .await,
    )
}
pub async fn for_booking(pool: &SqlitePool, booking_id: &str) -> MailRoute<'static> {
    if registry().is_none() {
        return MailRoute::Instance;
    }
    mail_route(sqlx::query_scalar(
        "SELECT et.team_id FROM bookings b JOIN event_types et ON et.id=b.event_type_id WHERE b.id=?"
    ).bind(booking_id).fetch_one(pool).await)
}
