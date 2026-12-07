mod common;

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::http::StatusCode;
use common::*;
use serde_json::{json, Value};
use sorvil_server::{
    ids::{book_id_for_isbn13, user_book_id},
    isbn::{is_valid_isbn13, isbn13_to_isbn10, normalize_isbn},
    lookup::{BookMeta, BoxFuture, IsbnProvider, ProviderError},
};

#[test]
fn isbn_normalize_vectors() {
    assert_eq!(
        normalize_isbn("0-306-40615-2").as_deref(),
        Some("9780306406157")
    );
    assert_eq!(
        normalize_isbn("080442957x").as_deref(),
        Some("9780804429573")
    );
    assert_eq!(
        normalize_isbn("080442957X").as_deref(),
        Some("9780804429573")
    );
    assert_eq!(
        normalize_isbn("978-0-306-40615-7").as_deref(),
        Some("9780306406157")
    );
    assert_eq!(
        normalize_isbn(" 978 0306 40615 7 ").as_deref(),
        Some("9780306406157")
    );
    assert_eq!(normalize_isbn("9780306406158"), None, "bad check digit");
    assert_eq!(normalize_isbn("abc"), None);
    assert_eq!(normalize_isbn(""), None);
    assert_eq!(
        normalize_isbn("0306406153"),
        None,
        "bad ISBN-10 check digit"
    );
    assert_eq!(
        normalize_isbn("03064061X2"),
        None,
        "X only allowed as check digit"
    );
    assert_eq!(normalize_isbn("97803064061577"), None, "14 digits");

    assert!(is_valid_isbn13("9780306406157"));
    assert!(!is_valid_isbn13("9780306406158"));
    assert!(
        !is_valid_isbn13("978-0306406157"),
        "must already be normalized"
    );

    assert_eq!(
        isbn13_to_isbn10("9780306406157").as_deref(),
        Some("0306406152")
    );
    assert_eq!(
        isbn13_to_isbn10("9780804429573").as_deref(),
        Some("080442957X")
    );
    assert_eq!(
        isbn13_to_isbn10("9791032305690"),
        None,
        "979 has no ISBN-10"
    );
}

#[test]
fn book_id_vectors() {
    assert_eq!(
        book_id_for_isbn13("9780306406157").to_string(),
        "6bdf5dc7-eacf-58b6-b0cb-e1c298001417"
    );
    assert_eq!(
        user_book_id(
            "01890a5d-ac96-774b-bcce-b302099a8057",
            "6bdf5dc7-eacf-58b6-b0cb-e1c298001417"
        )
        .to_string(),
        "e6acdec8-95ce-5a60-b497-27691cea29ff"
    );
}

/// Mock provider: returns `result` and counts calls.
struct MockProvider {
    name: &'static str,
    result: Option<BookMeta>,
    fail: bool,
    calls: AtomicUsize,
}

impl MockProvider {
    fn new(name: &'static str, result: Option<BookMeta>) -> Arc<Self> {
        Arc::new(Self {
            name,
            result,
            fail: false,
            calls: AtomicUsize::new(0),
        })
    }

    fn failing(name: &'static str) -> Arc<Self> {
        Arc::new(Self {
            name,
            result: None,
            fail: true,
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl IsbnProvider for MockProvider {
    fn name(&self) -> &'static str {
        self.name
    }

    fn lookup<'a>(
        &'a self,
        _isbn13: &'a str,
    ) -> BoxFuture<'a, Result<Option<BookMeta>, ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let out = if self.fail {
            Err(ProviderError::Other("boom".into()))
        } else {
            Ok(self.result.clone())
        };
        Box::pin(async move { out })
    }
}

fn meta(title: &str) -> BookMeta {
    BookMeta {
        title: title.to_string(),
        subtitle: Some("Um subtítulo".into()),
        authors: vec!["Fulano de Tal".into(), "Beltrana".into()],
        publisher: Some("Editora X".into()),
        published_year: Some(1995),
        page_count: Some(321),
        language: Some("pt".into()),
        cover_url: Some("https://covers.example/1.jpg".into()),
        description: Some("Sinopse".into()),
    }
}

#[tokio::test]
async fn isbn_lookup_falls_through_providers_and_caches() {
    let p1 = MockProvider::new("brasilapi", None);
    let p2 = MockProvider::failing("openlibrary");
    let p3 = MockProvider::new("googlebooks", Some(meta("Livro Encontrado")));
    let p4 = MockProvider::new("never", Some(meta("Nunca Usado")));
    let h = TestApp::with_providers(vec![p1.clone(), p2.clone(), p3.clone(), p4.clone()]).await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;

    // ISBN-10 with hyphens is accepted and normalized.
    let (status, body) = h.get("/v1/isbn/0-306-40615-2", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], "6bdf5dc7-eacf-58b6-b0cb-e1c298001417");
    assert_eq!(body["isbn13"], "9780306406157");
    assert_eq!(body["isbn10"], "0306406152");
    assert_eq!(body["title"], "Livro Encontrado");
    assert_eq!(body["subtitle"], "Um subtítulo");
    assert_eq!(body["authors"], json!(["Fulano de Tal", "Beltrana"]));
    assert_eq!(body["publisher"], "Editora X");
    assert_eq!(body["published_year"], 1995);
    assert_eq!(body["page_count"], 321);
    assert_eq!(body["language"], "pt");
    assert_eq!(body["cover_url"], "https://covers.example/1.jpg");
    assert_eq!(body["description"], "Sinopse");
    assert_eq!(body["created_by"], Value::String(alice.user_id.clone()));
    assert_eq!(body["deleted"], false);
    assert!(body["modified_at"].as_i64().unwrap() > 0);
    assert_eq!(
        (p1.calls(), p2.calls(), p3.calls(), p4.calls()),
        (1, 1, 1, 0)
    );

    // Second lookup (by anyone) is served from the local DB.
    let (status, again) = h.get("/v1/isbn/9780306406157", Some(&bob.access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, body);
    assert_eq!(
        (p1.calls(), p2.calls(), p3.calls(), p4.calls()),
        (1, 1, 1, 0)
    );

    // The new book reaches other users through sync.
    let pulled = h.sync(&bob.access, 0, empty_changes()).await;
    let books = pulled["changes"]["books"].as_array().unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0], body);

    // Invalid ISBN → 400 invalid_isbn, providers untouched.
    let (status, err) = h.get("/v1/isbn/9780306406158", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "invalid_isbn");
    assert_eq!(p1.calls(), 1);

    // Requires authentication.
    let (status, err) = h.get("/v1/isbn/9780306406157", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "unauthorized");
}

#[tokio::test]
async fn isbn_lookup_returns_existing_catalog_book_with_that_isbn() {
    // A manual (random id) book that later got an ISBN is the canonical one.
    let p1 = MockProvider::new("brasilapi", Some(meta("Do Provedor")));
    let h = TestApp::with_providers(vec![p1.clone()]).await;
    let alice = h.register("alice@example.com").await;
    let random_id = new_uuid7();
    let b = book_json(&random_id, &alice.user_id, 1000, "Manual");
    let resp = h
        .sync(
            &alice.access,
            0,
            changes(vec![b.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(resp["conflicts"], json!([]));
    let mut b = b;
    b["modified_at"] = json!(2000);
    b["isbn13"] = json!("9780306406157");
    let resp = h
        .sync(&alice.access, 0, changes(vec![b], vec![], vec![], vec![]))
        .await;
    assert_eq!(resp["conflicts"], json!([]));

    let (status, body) = h.get("/v1/isbn/0306406152", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], Value::String(random_id));
    assert_eq!(body["title"], "Manual");
    assert_eq!(p1.calls(), 0);
}

#[tokio::test]
async fn isbn_negative_cache() {
    let p1 = MockProvider::new("brasilapi", None);
    let p2 = MockProvider::new("openlibrary", None);
    let p3 = MockProvider::new("googlebooks", None);
    let h = TestApp::with_providers(vec![p1.clone(), p2.clone(), p3.clone()]).await;
    let alice = h.register("alice@example.com").await;

    let (status, err) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "not_found");
    assert_eq!((p1.calls(), p2.calls(), p3.calls()), (1, 1, 1));

    // Cached: providers are not asked again within 24 h.
    let (status, err) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "not_found");
    assert_eq!((p1.calls(), p2.calls(), p3.calls()), (1, 1, 1));

    // After 24 h the entry expires and providers are queried again.
    let day_ago = sorvil_server::db::now_ms() - 24 * 3600 * 1000 - 1;
    sqlx::query("UPDATE isbn_negative_cache SET checked_at = ?")
        .bind(day_ago)
        .execute(&h.state.db)
        .await
        .unwrap();
    let (status, _) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!((p1.calls(), p2.calls(), p3.calls()), (2, 2, 2));

    // A book created through sync wins over the negative cache.
    let id = book_id_for_isbn13("9780306406157").to_string();
    let mut b = book_json(&id, &alice.user_id, 1000, "Criado à mão");
    b["isbn13"] = json!("9780306406157");
    h.sync(&alice.access, 0, changes(vec![b], vec![], vec![], vec![]))
        .await;
    let (status, body) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["title"], "Criado à mão");
}

#[tokio::test]
async fn isbn_lookup_provider_errors_are_not_negatively_cached() {
    let p1 = MockProvider::failing("brasilapi");
    let p2 = MockProvider::new("openlibrary", None);
    let h = TestApp::with_providers(vec![p1.clone(), p2.clone()]).await;
    let alice = h.register("alice@example.com").await;

    let (status, err) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "not_found");
    let (status, _) = h.get("/v1/isbn/9780306406157", Some(&alice.access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!((p1.calls(), p2.calls()), (2, 2));
}
