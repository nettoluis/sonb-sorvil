mod common;

use std::{net::SocketAddr, time::Duration};

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::{json, Value};

#[tokio::test]
async fn health_ok() {
    let h = TestApp::new().await;
    let (status, body) = h.get("/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"ok": true, "version": "0.1.0"}));
}

#[tokio::test]
async fn register_login_refresh_logout() {
    let h = TestApp::new().await;

    // Register → 201 AuthResponse.
    let (status, reg) = h
        .post(
            "/v1/auth/register",
            json!({"email": "  Alice@Example.com ", "password": PASSWORD, "display_name": "Alice"}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reg}");
    assert_eq!(reg["expires_in"], 900);
    assert_eq!(reg["user"]["email"], "alice@example.com");
    assert_eq!(reg["user"]["display_name"], "Alice");
    let user_id = reg["user"]["id"].as_str().unwrap().to_string();
    assert!(uuid::Uuid::parse_str(&user_id).is_ok());
    let access = reg["access_token"].as_str().unwrap().to_string();
    assert_eq!(access.split('.').count(), 3, "access token is a JWT");
    assert!(!reg["refresh_token"].as_str().unwrap().is_empty());

    // The refresh token is stored only as a hash.
    let stored: Vec<String> = sqlx::query_scalar("SELECT token_hash FROM refresh_tokens")
        .fetch_all(&h.state.db)
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0], reg["refresh_token"].as_str().unwrap());
    assert_eq!(stored[0].len(), 64, "sha256 hex");

    // GET /v1/me.
    let (status, me) = h.get("/v1/me", Some(&access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        me,
        json!({"id": user_id, "email": "alice@example.com", "display_name": "Alice"})
    );
    let (status, err) = h.get("/v1/me", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "unauthorized");
    let (status, _) = h.get("/v1/me", Some("not-a-jwt")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Duplicate email → 409 (case-insensitive).
    let (status, err) = h
        .post(
            "/v1/auth/register",
            json!({"email": "ALICE@example.com", "password": PASSWORD, "display_name": "A2"}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "email_taken");
    assert!(err["error"]["message"].as_str().unwrap().len() > 3);

    // Short password → 400.
    let (status, err) = h
        .post(
            "/v1/auth/register",
            json!({"email": "bob@example.com", "password": "1234567", "display_name": "Bob"}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "weak_password");

    // Malformed body → 400 invalid_request in the API error format.
    let (status, err) = h.post("/v1/auth/register", json!({"email": 1}), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "invalid_request");

    // Login: wrong password / unknown email → 401 invalid_credentials.
    let (status, err) = h
        .post(
            "/v1/auth/login",
            json!({"email": "alice@example.com", "password": "errada123"}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_credentials");
    let (status, err) = h
        .post(
            "/v1/auth/login",
            json!({"email": "nobody@example.com", "password": PASSWORD}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_credentials");

    // Login OK.
    let (status, login) = h
        .post(
            "/v1/auth/login",
            json!({"email": "Alice@example.com", "password": PASSWORD}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    assert_eq!(login["user"]["id"], user_id.as_str());
    assert_eq!(login["expires_in"], 900);
    let r1 = login["refresh_token"].as_str().unwrap().to_string();

    // Refresh rotates the refresh token.
    let (status, refreshed) = h
        .post("/v1/auth/refresh", json!({"refresh_token": r1}), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["user"]["id"], user_id.as_str());
    assert_eq!(refreshed["expires_in"], 900);
    let r2 = refreshed["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(r1, r2);
    let a2 = refreshed["access_token"].as_str().unwrap().to_string();
    let (status, _) = h.get("/v1/me", Some(&a2)).await;
    assert_eq!(status, StatusCode::OK);

    // Logout → 204, then the token no longer refreshes.
    let (status, body) = h
        .post("/v1/auth/logout", json!({"refresh_token": r2}), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_null());
    let (status, err) = h
        .post("/v1/auth/refresh", json!({"refresh_token": r2}), None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");

    // Logout is idempotent; unknown token refresh → 401.
    let (status, _) = h
        .post("/v1/auth/logout", json!({"refresh_token": r2}), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = h
        .post(
            "/v1/auth/refresh",
            json!({"refresh_token": "garbage"}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_reuse_revokes_family() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;

    // A second, independent session (family) for the same user.
    let (_, other) = h
        .post(
            "/v1/auth/login",
            json!({"email": u.email, "password": PASSWORD}),
            None,
        )
        .await;
    let other_refresh = other["refresh_token"].as_str().unwrap().to_string();

    let (status, b) = h
        .post(
            "/v1/auth/refresh",
            json!({"refresh_token": u.refresh}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let r2 = b["refresh_token"].as_str().unwrap().to_string();
    let (status, b) = h
        .post("/v1/auth/refresh", json!({"refresh_token": r2}), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let r3 = b["refresh_token"].as_str().unwrap().to_string();

    // Reusing the already-rotated r1 → 401 and the whole family is revoked.
    // This replay is within the grace window, but r1's successor (r2) was
    // already used, so it is reuse, not a retried rotation.
    let (status, err) = h
        .post(
            "/v1/auth/refresh",
            json!({"refresh_token": u.refresh}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
    let (status, _) = h
        .post("/v1/auth/refresh", json!({"refresh_token": r3}), None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "latest token of the family is revoked too"
    );

    // The other family is unaffected.
    let (status, _) = h
        .post(
            "/v1/auth/refresh",
            json!({"refresh_token": other_refresh}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

async fn refresh(h: &TestApp, token: &str) -> (StatusCode, Value) {
    h.post("/v1/auth/refresh", json!({"refresh_token": token}), None)
        .await
}

fn refresh_token_of(body: &Value) -> String {
    body["refresh_token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn refresh_replay_within_grace_rotates_again() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;

    // r1 → r2 succeeds on the server, but the response is lost on the network.
    let (status, b) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let lost = refresh_token_of(&b);

    // The client retries with r1 right away: a new pair, same user.
    let (status, b) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["user"]["id"], u.user_id.as_str());
    let r2 = refresh_token_of(&b);
    assert_ne!(r2, lost);
    assert_ne!(r2, u.refresh);
    let access = b["access_token"].as_str().unwrap().to_string();
    let (status, _) = h.get("/v1/me", Some(&access)).await;
    assert_eq!(status, StatusCode::OK);

    // The family is still alive: the new token keeps rotating.
    let (status, b) = refresh(&h, &r2).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let r3 = refresh_token_of(&b);

    // The unused successor that was replaced is now invalid; presenting it is
    // reuse (someone else saw it), which revokes the family.
    let (status, err) = refresh(&h, &lost).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
    let (status, _) = refresh(&h, &r3).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_replay_after_successor_used_revokes_family() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;

    // r1 → (lost) → retried within the grace window → r2.
    let (status, _) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK);
    let (status, b) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let r2 = refresh_token_of(&b);
    // r1's current successor (r2) is used.
    let (status, b) = refresh(&h, &r2).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let r3 = refresh_token_of(&b);

    // Replaying r1 again, still within the window → reuse: 401, family revoked.
    let (status, err) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
    let (status, _) = refresh(&h, &r3).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "latest token revoked too");
}

#[tokio::test]
async fn refresh_replay_after_grace_window_revokes_family() {
    let h = TestApp::build(|c| c.refresh_grace = Duration::from_millis(200), vec![]).await;
    let u = h.register("alice@example.com").await;

    let (status, b) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let r2 = refresh_token_of(&b);
    tokio::time::sleep(Duration::from_millis(350)).await;

    // Past the window, replaying r1 is reuse even though r2 was never used.
    let (status, err) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
    let (status, _) = refresh(&h, &r2).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "family revoked");
}

#[tokio::test]
async fn refresh_replay_after_logout_stays_revoked() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;
    let (status, b) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let r2 = refresh_token_of(&b);
    let (status, _) = h
        .post("/v1/auth/logout", json!({"refresh_token": r2}), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Within the grace window, but the successor was revoked by logout: the
    // session must not come back.
    let (status, err) = refresh(&h, &u.refresh).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
}

#[tokio::test]
async fn expired_refresh_token_rejected() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;
    sqlx::query("UPDATE refresh_tokens SET expires_at = 1")
        .execute(&h.state.db)
        .await
        .unwrap();
    let (status, err) = h
        .post(
            "/v1/auth/refresh",
            json!({"refresh_token": u.refresh}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "invalid_refresh_token");
}

#[tokio::test]
async fn invite_code_required_when_set() {
    let h = TestApp::with_registration_code("amigos-2026").await;
    let body = |code: Option<&str>| {
        let mut b =
            json!({"email": "alice@example.com", "password": PASSWORD, "display_name": "Alice"});
        if let Some(c) = code {
            b["invite_code"] = json!(c);
        }
        b
    };
    let (status, err) = h.post("/v1/auth/register", body(None), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(err["error"]["code"], "invalid_invite");
    let (status, err) = h
        .post("/v1/auth/register", body(Some("errado")), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(err["error"]["code"], "invalid_invite");
    let (status, ok) = h
        .post("/v1/auth/register", body(Some("amigos-2026")), None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ok}");

    // Without REGISTRATION_CODE, any (or no) invite code is accepted.
    let open = TestApp::new().await;
    let mut b = body(Some("qualquer"));
    b["email"] = json!("bob@example.com");
    let (status, _) = open.post("/v1/auth/register", b, None).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn login_rate_limited() {
    let h = TestApp::new().await;
    let u = h.register("alice@example.com").await;
    let ip_a: SocketAddr = "10.0.0.1:5000".parse().unwrap();
    let ip_b: SocketAddr = "10.0.0.2:5000".parse().unwrap();
    let login = |email: &str, pw: &str| json!({"email": email, "password": pw});

    for i in 0..10 {
        let (status, _) = h
            .request(
                Method::POST,
                "/v1/auth/login",
                Some(login(&u.email, "errada123")),
                None,
                ip_a,
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "attempt {i}");
    }
    // 11th attempt within the minute → 429, even with the right password
    // and a different source port.
    let ip_a_other_port: SocketAddr = "10.0.0.1:6000".parse().unwrap();
    let (status, err) = h
        .request(
            Method::POST,
            "/v1/auth/login",
            Some(login(&u.email, PASSWORD)),
            None,
            ip_a_other_port,
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(err["error"]["code"], "rate_limited");
    // Email matching is case-insensitive.
    let (status, _) = h
        .request(
            Method::POST,
            "/v1/auth/login",
            Some(login("ALICE@example.com", PASSWORD)),
            None,
            ip_a,
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Other IP, same email → allowed.
    let (status, _) = h
        .request(
            Method::POST,
            "/v1/auth/login",
            Some(login(&u.email, PASSWORD)),
            None,
            ip_b,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // Same IP, other email → not limited (401 because the user does not exist).
    let (status, _) = h
        .request(
            Method::POST,
            "/v1/auth/login",
            Some(login("bob@example.com", PASSWORD)),
            None,
            ip_a,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unknown_route_uses_error_format() {
    let h = TestApp::new().await;
    let (status, err) = h.get("/v1/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "not_found");
}

#[tokio::test]
async fn gzip_responses_and_body_limit() {
    use axum::{
        body::Body,
        http::{header, Request},
    };
    use tower::ServiceExt;

    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;

    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/sync")
        .header(header::AUTHORIZATION, format!("Bearer {}", alice.access))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT_ENCODING, "gzip")
        .body(Body::from(
            json!({"cursor": 0, "changes": empty_changes()}).to_string(),
        ))
        .unwrap();
    let resp = h.router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_ENCODING], "gzip");

    // Over 5 MB → 413 in the API error format.
    let big = json!({"cursor": 0, "pad": "a".repeat(6 * 1024 * 1024)});
    let (status, err) = h.post("/v1/sync", big, Some(&alice.access)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(err["error"]["code"], "payload_too_large");
}
