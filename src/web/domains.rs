//! Guest-only hostnames. Keep the shared origin for sign-in, OAuth, the
//! dashboard and existing links. Never use forwarded host headers to choose
//! an email identity or construct absolute URLs.
use super::AppState;
use crate::brands::{self, Brand, Registry};
use axum::{
    extract::{Request, State},
    http::{header, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use sqlx::SqlitePool;
use std::sync::Arc;

pub(super) async fn source() -> Response {
    match tokio::fs::read("calrs-source.tar.gz").await {
        Ok(data) => (
            [
                (header::CONTENT_TYPE, "application/gzip"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=calrs-source.tar.gz",
                ),
            ],
            data,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

pub(super) async fn asset(axum::extract::Path(kind): axum::extract::Path<String>) -> Response {
    let asset = brands::current().and_then(|b| match kind.as_str() {
        "logo" => b.logo.as_ref(),
        "favicon" => b.favicon.as_ref(),
        _ => None,
    });
    match asset {
        Some(img) => (
            [
                (header::CONTENT_TYPE, img.mime),
                (header::CACHE_CONTROL, "public, max-age=300"),
            ],
            img.bytes.clone(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn owns_booking(pool: &SqlitePool, brand: &Brand, action: &str, token: &str) -> bool {
    let column = match action {
        "cancel" | "ics" => "cancel_token",
        "reschedule" => "reschedule_token",
        "approve" | "decline" => "confirm_token",
        "claim" => "id",
        _ => return false,
    };
    // The underlying handler still enforces token validity and permissions.
    let sql = format!(
        "SELECT 1 FROM bookings b JOIN event_types et ON et.id=b.event_type_id
         WHERE b.{column}=? AND et.team_id=?"
    );
    sqlx::query_scalar::<_, i64>(&sql)
        .bind(token)
        .bind(&brand.team_id)
        .fetch_optional(pool)
        .await
        .is_ok_and(|v| v.is_some())
}

pub(super) async fn route(
    State((state, registry)): State<(Arc<AppState>, Option<&'static Registry>)>,
    request: Request,
    next: Next,
) -> Response {
    let Some(registry) = registry else {
        return next.run(request).await;
    };
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| request.uri().authority().map(|a| a.as_str()));
    let Some(host) = host else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let host = host.strip_suffix(":443").unwrap_or(host);
    if registry.primary.eq_ignore_ascii_case(host) {
        return next.run(request).await;
    }
    let Some(brand) = registry.teams.iter().find(|b| {
        b.base_url
            .strip_prefix("https://")
            .is_some_and(|domain| domain.eq_ignore_ascii_case(host))
    }) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let path = request.uri().path();
    let parts: Vec<_> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let get = matches!(*request.method(), Method::GET | Method::HEAD);
    let allow = match parts.as_slice() {
        [""] if get => {
            let suffix = request
                .uri()
                .query()
                .map(|s| format!("?{s}"))
                .unwrap_or_default();
            return Redirect::temporary(&format!("/team/{}{suffix}", brand.slug)).into_response();
        }
        ["team", team] | ["team", team, _] | ["team", team, _, "book"] => *team == brand.slug,
        ["booking", action, token] => owns_booking(&state.pool, brand, action, token).await,
        ["brand-assets", _]
        | ["fonts", _]
        | ["static", "intl-tel-input", _]
        | ["source" | "embed.js"] => get,
        ["logo" | "accent.css" | "favicon" | "favicon.ico" | "brand-logo"] => false,
        ["team-avatar", id] => get && *id == brand.team_id,
        ["avatar", id] => {
            get && sqlx::query_scalar::<_, i64>(
                "SELECT 1 FROM team_members WHERE team_id=? AND user_id=?",
            )
            .bind(&brand.team_id)
            .bind(id)
            .fetch_optional(&state.pool)
            .await
            .is_ok_and(|v| v.is_some())
        }
        // Short links are only resolved for an actual public team event.
        [segment] if get && brands::slug_segment(segment) => {
            let slug = brand
                .aliases
                .get(*segment)
                .map(String::as_str)
                .unwrap_or(segment);
            let exists = sqlx::query_scalar::<_, i64>(
                "SELECT 1 FROM event_types et JOIN teams t ON t.id=et.team_id
                 WHERE t.id=? AND et.slug=? AND et.enabled=1 AND et.visibility='public' AND t.visibility='public'",
            )
            .bind(&brand.team_id)
            .bind(slug)
            .fetch_optional(&state.pool)
            .await
            .is_ok_and(|v|v.is_some());
            if exists {
                let suffix = request
                    .uri()
                    .query()
                    .map(|s| format!("?{s}"))
                    .unwrap_or_default();
                return Redirect::temporary(&format!("/team/{}/{slug}{suffix}", brand.slug))
                    .into_response();
            }
            false
        }
        _ => false,
    };
    if !allow {
        return StatusCode::NOT_FOUND.into_response();
    }
    brands::ACTIVE.scope(brand, next.run(request)).await
}
