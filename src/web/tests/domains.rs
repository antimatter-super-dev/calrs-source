use super::*;
use crate::brands::{Registry, TEST_REGISTRY};
use axum::http::{header, StatusCode};
use tower::ServiceExt;

async fn branded_get(app: &Router, host: &str, path: &str) -> axum::response::Response {
    let mut req = get(path);
    req.headers_mut()
        .insert(header::HOST, host.parse().unwrap());
    app.clone().oneshot(req).await.unwrap()
}

#[tokio::test]
async fn brand_hosts_isolate_pages_and_booking_actions() {
    let pool = setup_test_db().await;
    let (user, _, _) = seed_test_data(&pool).await;
    let (a, event) = insert_team_with_et(&pool, "first", "intro", &[(&user, "admin")]).await;
    let (b, _) = insert_team_with_et(&pool, "second", "different", &[(&user, "admin")]).await;
    insert_booking(
        &pool,
        &event,
        Some(&user),
        dt(2035, 1, 1, 12, 0),
        "confirmed",
    )
    .await;
    let token: String = sqlx::query_scalar("SELECT cancel_token FROM bookings")
        .fetch_one(&pool)
        .await
        .unwrap();
    let entries = serde_json::json!([
        {"team_id":a,"domain":"a.example","aliases":{"demo":"intro"},"name":"First Business","accent":"#123456","from_email":"meet@a.example"},
        {"team_id":b,"domain":"b.example","aliases":{"demo":"different"},"name":"Other Business"}
    ]);
    let dir = TestDataDir::new();
    let reg = Registry::parse(&pool, &entries.to_string(), &dir, "https://shared.example")
        .await
        .unwrap();
    TEST_REGISTRY
        .scope(Box::leak(Box::new(reg)), async {
            let app = create_router(pool.clone(), dir.to_path_buf(), [0; 32])
                .await
                .layer(local_proxy_peer());
            assert_eq!(crate::brands::by_slug("second").unwrap().team_id, b);
            for (path, dest) in [
                ("/", "/team/first"),
                ("/demo", "/team/first/intro"),
                ("/intro?embed=1", "/team/first/intro?embed=1"),
            ] {
                let res = branded_get(&app, "A.example:443", path).await;
                assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
                assert_eq!(res.headers()[header::LOCATION], dest);
            }
            for path in [
                "/dashboard",
                "/api/docs",
                "/auth/login",
                "/u/testuser",
                "/team/second",
                "/team/second/intro",
                "/unknown",
            ] {
                assert_eq!(
                    branded_get(&app, "a.example", path).await.status(),
                    404,
                    "{path}"
                );
            }
            assert_eq!(
                branded_get(&app, "unknown.example", "/").await.status(),
                404
            );
            assert_eq!(
                branded_get(&app, "shared.example", "/auth/login")
                    .await
                    .status(),
                200
            );
            let other = branded_get(&app, "b.example", "/demo").await;
            assert_eq!(other.headers()[header::LOCATION], "/team/second/different");
            assert_eq!(branded_get(&app, "b.example", "/intro").await.status(), 404);
            let (one, two) = tokio::join!(
                branded_get(&app, "a.example", "/team/first"),
                branded_get(&app, "b.example", "/team/second")
            );
            let html = body_string(one).await;
            assert!(html.contains("First Business") && !html.contains("Other Business"));
            assert!(html
                .contains("https://github.com/antimatter-super-dev/calrs-source/tree/v2.0.0-am.2"));
            assert!(body_string(two).await.contains("Other Business"));
            for action in ["ics", "cancel"] {
                let link = format!("/booking/{action}/{token}");
                assert_eq!(branded_get(&app, "b.example", &link).await.status(), 404);
                assert_eq!(branded_get(&app, "a.example", &link).await.status(), 200);
            }
        })
        .await;
}

#[tokio::test]
async fn invalid_brand_configuration_is_rejected() {
    let pool = setup_test_db().await;
    let (id, _) = insert_team_with_et(&pool, "sample", "intro", &[]).await;
    let good = serde_json::json!({"team_id":id,"domain":"a.example","name":"Example"});
    let dir = TestDataDir::new();
    let primary = "https://shared.example";
    for (key, value) in [
        ("domain", "shared.example"),
        ("domain", "a.example/path"),
        ("domain", "*.example"),
        ("accent", "red"),
        ("team_id", "missing"),
        ("logo", "../file"),
        ("from_email", "bad address"),
        ("smtp_password_env", "PATH"),
        ("password", "no-secrets"),
    ] {
        let mut entry = good.clone();
        entry[key] = value.into();
        assert!(
            Registry::parse(&pool, &format!("[{entry}]"), &dir, primary)
                .await
                .is_err(),
            "{key}"
        );
    }
    assert!(
        Registry::parse(&pool, &format!("[{good},{good}]"), &dir, primary)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn personal_paths_do_not_publish_a_team_event() {
    let (app, pool, _, et) = setup_test_app().await;
    sqlx::query("INSERT INTO teams (id,name,slug,visibility) VALUES ('t','Team','team','public')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE event_types SET team_id='t' WHERE id=?")
        .bind(et)
        .execute(&pool)
        .await
        .unwrap();
    for path in ["/test-meeting", "/u/testuser/test-meeting"] {
        let body = body_string(app.clone().oneshot(get(path)).await.unwrap()).await;
        assert_eq!(
            body,
            crate::i18n::translate("en", "error-event-type-not-found", None)
        );
    }
}
