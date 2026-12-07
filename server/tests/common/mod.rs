#![allow(dead_code)]

use std::{net::SocketAddr, sync::Arc};

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{header, Method, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sorvil_server::{
    config::{Argon2Cost, Config},
    lookup::IsbnProvider,
    AppState,
};
use tempfile::TempDir;
use tower::ServiceExt;

pub struct TestApp {
    pub state: AppState,
    pub router: Router,
    _dir: TempDir,
}

pub struct TestUser {
    pub user_id: String,
    pub email: String,
    pub access: String,
    pub refresh: String,
}

pub const PASSWORD: &str = "senha-secreta-123";

pub fn test_config(dir: &TempDir) -> Config {
    Config {
        database_url: format!("sqlite://{}", dir.path().join("test.db").display()),
        jwt_secret: Some("test-secret-test-secret-test-secret".into()),
        // Cheap hashing keeps debug-mode tests fast; production uses defaults.
        argon2: Argon2Cost {
            m_cost: 256,
            t_cost: 1,
            p_cost: 1,
        },
        ..Config::default()
    }
}

impl TestApp {
    pub async fn new() -> Self {
        Self::build(|_| {}, vec![]).await
    }

    pub async fn with_registration_code(code: &str) -> Self {
        let code = code.to_string();
        Self::build(move |c| c.registration_code = Some(code), vec![]).await
    }

    pub async fn with_providers(providers: Vec<Arc<dyn IsbnProvider>>) -> Self {
        Self::build(|_| {}, providers).await
    }

    pub async fn build(
        tweak: impl FnOnce(&mut Config),
        providers: Vec<Arc<dyn IsbnProvider>>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = test_config(&dir);
        tweak(&mut cfg);
        let state = sorvil_server::build_state(&cfg, providers).await.unwrap();
        let router = sorvil_server::app(state.clone());
        Self {
            state,
            router,
            _dir: dir,
        }
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        peer: SocketAddr,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        let mut req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&b).unwrap()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        req.extensions_mut().insert(ConnectInfo(peer));
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                panic!(
                    "non-JSON body ({status}): {}",
                    String::from_utf8_lossy(&bytes)
                )
            })
        };
        (status, value)
    }

    pub async fn get(&self, path: &str, token: Option<&str>) -> (StatusCode, Value) {
        self.request(Method::GET, path, None, token, default_peer())
            .await
    }

    pub async fn post(&self, path: &str, body: Value, token: Option<&str>) -> (StatusCode, Value) {
        self.request(Method::POST, path, Some(body), token, default_peer())
            .await
    }

    pub async fn register(&self, email: &str) -> TestUser {
        let (status, body) = self
            .post(
                "/v1/auth/register",
                json!({"email": email, "password": PASSWORD, "display_name": "Teste"}),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        TestUser {
            user_id: body["user"]["id"].as_str().unwrap().to_string(),
            email: email.to_string(),
            access: body["access_token"].as_str().unwrap().to_string(),
            refresh: body["refresh_token"].as_str().unwrap().to_string(),
        }
    }

    /// POST /v1/sync, asserting 200.
    pub async fn sync(&self, token: &str, cursor: i64, changes: Value) -> Value {
        let (status, body) = self
            .post(
                "/v1/sync",
                json!({"cursor": cursor, "changes": changes}),
                Some(token),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// Pulls everything visible to `token` from `cursor` until `has_more` is false.
    pub async fn pull_all(&self, token: &str, mut cursor: i64) -> (Vec<Value>, i64) {
        let mut pages = Vec::new();
        loop {
            let resp = self.sync(token, cursor, empty_changes()).await;
            let new_cursor = resp["cursor"].as_i64().unwrap();
            assert!(new_cursor >= cursor, "cursor went backwards");
            cursor = new_cursor;
            let more = resp["has_more"].as_bool().unwrap();
            pages.push(resp);
            if !more {
                return (pages, cursor);
            }
        }
    }
}

pub fn default_peer() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 40000))
}

pub fn new_uuid7() -> String {
    uuid::Uuid::now_v7().to_string()
}

pub fn empty_changes() -> Value {
    json!({"books": [], "user_books": [], "reading_sessions": [], "user_settings": []})
}

pub fn changes(
    books: Vec<Value>,
    user_books: Vec<Value>,
    sessions: Vec<Value>,
    settings: Vec<Value>,
) -> Value {
    json!({
        "books": books,
        "user_books": user_books,
        "reading_sessions": sessions,
        "user_settings": settings,
    })
}

pub fn book_json(id: &str, created_by: &str, modified_at: i64, title: &str) -> Value {
    json!({
        "id": id,
        "modified_at": modified_at,
        "deleted": false,
        "isbn13": null,
        "isbn10": null,
        "title": title,
        "subtitle": null,
        "authors": ["Autor Um"],
        "publisher": null,
        "published_year": null,
        "page_count": 200,
        "language": "pt",
        "cover_url": null,
        "description": null,
        "created_by": created_by,
    })
}

pub fn user_book_json(id: &str, book_id: &str, modified_at: i64, status: &str) -> Value {
    json!({
        "id": id,
        "modified_at": modified_at,
        "deleted": false,
        "book_id": book_id,
        "status": status,
        "current_page": 0,
        "started_on": null,
        "finished_on": null,
        "rating": null,
        "notes": null,
        "ebook_hash": null,
        "reader_locator": null,
        "reader_progress": null,
    })
}

pub fn session_json(id: &str, book_id: &str, modified_at: i64, pages: i64) -> Value {
    json!({
        "id": id,
        "modified_at": modified_at,
        "deleted": false,
        "book_id": book_id,
        "date": "2026-12-06",
        "pages": pages,
        "start_page": null,
        "end_page": null,
        "duration_sec": null,
        "source": "manual",
        "created_at": modified_at,
    })
}

pub fn settings_json(user_id: &str, modified_at: i64, goal: i64) -> Value {
    json!({
        "id": user_id,
        "modified_at": modified_at,
        "deleted": false,
        "daily_goal_pages": goal,
    })
}

/// All rows of a sync response, flattened as (table, row).
pub fn rows_of(resp: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for table in ["books", "user_books", "reading_sessions", "user_settings"] {
        for row in resp["changes"][table].as_array().unwrap() {
            out.push((table.to_string(), row.clone()));
        }
    }
    out
}
