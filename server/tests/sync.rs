mod common;

use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use axum::http::StatusCode;
use common::*;
use serde_json::{json, Value};
use sorvil_server::ids::{book_id_for_isbn13, user_book_id};

const ISBN_A: &str = "9780306406157";
const ISBN_B: &str = "9780804429573";

fn isbn_book(isbn13: &str, created_by: &str, modified_at: i64, title: &str) -> Value {
    let mut b = book_json(
        &book_id_for_isbn13(isbn13).to_string(),
        created_by,
        modified_at,
        title,
    );
    b["isbn13"] = json!(isbn13);
    b
}

fn conflicts(resp: &Value) -> Vec<Value> {
    resp["conflicts"].as_array().unwrap().clone()
}

fn find<'a>(resp: &'a Value, table: &str, id: &str) -> Option<&'a Value> {
    resp["changes"][table]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
}

#[tokio::test]
async fn sync_push_then_pull_roundtrip() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;

    let book_id = new_uuid7();
    let mut book = book_json(&book_id, &alice.user_id, 1_000, "O Livro");
    book["authors"] = json!(["Ana", "Bia"]);
    book["subtitle"] = json!("Sub");
    book["published_year"] = json!(2001);
    let ub_id = user_book_id(&alice.user_id, &book_id).to_string();
    let mut ub = user_book_json(&ub_id, &book_id, 1_001, "reading");
    ub["current_page"] = json!(42);
    ub["started_on"] = json!("2026-12-01");
    ub["rating"] = json!(4);
    ub["notes"] = json!("bom");
    ub["ebook_hash"] = json!("ab".repeat(32));
    ub["reader_locator"] = json!(r#"{"c":3,"b":10,"o":120}"#);
    ub["reader_progress"] = json!(0.25);
    let session_id = new_uuid7();
    let mut session = session_json(&session_id, &book_id, 1_002, 12);
    session["start_page"] = json!(30);
    session["end_page"] = json!(42);
    session["duration_sec"] = json!(900);
    session["source"] = json!("reader");
    let settings = settings_json(&alice.user_id, 1_003, 30);

    let before = sorvil_server::db::now_ms();
    let resp = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![book.clone()],
                vec![ub.clone()],
                vec![session.clone()],
                vec![settings.clone()],
            ),
        )
        .await;
    assert_eq!(conflicts(&resp), Vec::<Value>::new());
    assert_eq!(resp["has_more"], false);
    let cursor = resp["cursor"].as_i64().unwrap();
    assert!(cursor >= 4, "cursor {cursor}");
    let server_time = resp["server_time"].as_i64().unwrap();
    assert!(server_time >= before && server_time <= sorvil_server::db::now_ms());

    // Echo: the rows written by this request come back, unaltered.
    assert_eq!(resp["changes"]["books"], json!([book]));
    assert_eq!(resp["changes"]["user_books"], json!([ub]));
    assert_eq!(resp["changes"]["reading_sessions"], json!([session]));
    assert_eq!(resp["changes"]["user_settings"], json!([settings]));

    // Another device of the same user gets the same rows from cursor 0.
    let fresh = h.sync(&alice.access, 0, empty_changes()).await;
    assert_eq!(fresh["changes"], resp["changes"]);
    assert_eq!(fresh["cursor"], cursor);

    // Nothing new after the cursor; cursor stays put.
    let idle = h.sync(&alice.access, cursor, empty_changes()).await;
    assert_eq!(rows_of(&idle).len(), 0);
    assert_eq!(idle["cursor"], cursor);
    assert_eq!(idle["has_more"], false);
    assert_eq!(idle["conflicts"], json!([]));

    // Optional fields may be omitted; defaults are applied.
    let ub2_book = new_uuid7();
    let minimal = changes(
        vec![
            json!({"id": ub2_book, "modified_at": 5, "title": "Mínimo", "authors": [], "created_by": alice.user_id}),
        ],
        vec![
            json!({"id": "11111111-1111-7111-8111-111111111111", "modified_at": 5, "book_id": ub2_book, "status": "want_to_read"}),
        ],
        vec![],
        vec![],
    );
    let resp = h.sync(&alice.access, cursor, minimal).await;
    assert_eq!(conflicts(&resp), Vec::<Value>::new());
    let b = find(&resp, "books", &ub2_book).unwrap();
    assert_eq!(b["deleted"], false);
    assert_eq!(b["isbn13"], Value::Null);
    let u = find(&resp, "user_books", "11111111-1111-7111-8111-111111111111").unwrap();
    assert_eq!(u["current_page"], 0);
    assert_eq!(u["rating"], Value::Null);
}

#[tokio::test]
async fn sync_requires_auth_and_limits_rows() {
    let h = TestApp::new().await;
    let (status, err) = h
        .post(
            "/v1/sync",
            json!({"cursor": 0, "changes": empty_changes()}),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "unauthorized");

    let alice = h.register("alice@example.com").await;
    let books: Vec<Value> = (0..501)
        .map(|i| book_json(&new_uuid7(), &alice.user_id, 1_000 + i, "x"))
        .collect();
    let (status, err) = h
        .post(
            "/v1/sync",
            json!({"cursor": 0, "changes": changes(books, vec![], vec![], vec![])}),
            Some(&alice.access),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "too_many_rows");
    let pulled = h.sync(&alice.access, 0, empty_changes()).await;
    assert_eq!(rows_of(&pulled).len(), 0, "rejected request wrote nothing");
}

#[tokio::test]
async fn lww_newer_wins_older_ignored_tie_keeps_stored() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let id = new_uuid7();
    let ub_id = user_book_id(&alice.user_id, &id).to_string();

    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![book_json(&id, &alice.user_id, 1_000, "v1")],
                vec![user_book_json(&ub_id, &id, 1_000, "want_to_read")],
                vec![],
                vec![settings_json(&alice.user_id, 1_000, 20)],
            ),
        )
        .await;
    let c1 = r["cursor"].as_i64().unwrap();

    // Newer wins.
    let r = h
        .sync(
            &alice.access,
            c1,
            changes(
                vec![book_json(&id, &alice.user_id, 2_000, "v2")],
                vec![user_book_json(&ub_id, &id, 2_000, "reading")],
                vec![],
                vec![settings_json(&alice.user_id, 2_000, 25)],
            ),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(find(&r, "books", &id).unwrap()["title"], "v2");
    assert_eq!(find(&r, "user_books", &ub_id).unwrap()["status"], "reading");
    assert_eq!(
        find(&r, "user_settings", &alice.user_id).unwrap()["daily_goal_pages"],
        25
    );
    let c2 = r["cursor"].as_i64().unwrap();
    assert!(c2 > c1);

    // Older is ignored (no conflict, nothing new to pull), tie keeps stored.
    for (modified_at, title, status, goal) in [
        (1_500, "old", "finished", 1),
        (2_000, "tie", "abandoned", 2),
    ] {
        let r = h
            .sync(
                &alice.access,
                c2,
                changes(
                    vec![book_json(&id, &alice.user_id, modified_at, title)],
                    vec![user_book_json(&ub_id, &id, modified_at, status)],
                    vec![],
                    vec![settings_json(&alice.user_id, modified_at, goal)],
                ),
            )
            .await;
        assert_eq!(conflicts(&r), Vec::<Value>::new());
        assert_eq!(rows_of(&r).len(), 0, "ignored rows get no new server_seq");
        assert_eq!(r["cursor"], c2);
    }

    let (pages, _) = h.pull_all(&alice.access, 0).await;
    let all = &pages[0];
    assert_eq!(find(all, "books", &id).unwrap()["title"], "v2");
    assert_eq!(find(all, "books", &id).unwrap()["modified_at"], 2_000);
    assert_eq!(
        find(all, "user_books", &ub_id).unwrap()["status"],
        "reading"
    );
    assert_eq!(
        find(all, "user_settings", &alice.user_id).unwrap()["daily_goal_pages"],
        25
    );
}

#[tokio::test]
async fn sync_pagination_has_more_no_rows_lost() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;

    let book_ids: Vec<String> = (0..400).map(|_| new_uuid7()).collect();
    let books: Vec<Value> = book_ids
        .iter()
        .map(|id| book_json(id, &alice.user_id, 1_000, "b"))
        .collect();
    let ubs: Vec<Value> = book_ids
        .iter()
        .map(|b| {
            user_book_json(
                &user_book_id(&alice.user_id, b).to_string(),
                b,
                1_000,
                "reading",
            )
        })
        .collect();
    let sessions: Vec<Value> = book_ids
        .iter()
        .map(|b| session_json(&new_uuid7(), b, 1_000, 3))
        .collect();

    // Push 1,200 rows in batches of ≤ 500, books first.
    let batches = [
        changes(books, ubs[..100].to_vec(), vec![], vec![]),
        changes(
            vec![],
            ubs[100..].to_vec(),
            sessions[..200].to_vec(),
            vec![],
        ),
        changes(vec![], vec![], sessions[200..].to_vec(), vec![]),
    ];
    let mut cursor = 0;
    for batch in batches {
        let r = h.sync(&alice.access, cursor, batch).await;
        assert_eq!(conflicts(&r), Vec::<Value>::new());
        cursor = r["cursor"].as_i64().unwrap();
    }

    // A fresh device pages through everything.
    let (pages, last_cursor) = h.pull_all(&alice.access, 0).await;
    assert_eq!(pages.len(), 3);
    let sizes: Vec<usize> = pages.iter().map(|p| rows_of(p).len()).collect();
    assert_eq!(sizes, vec![500, 500, 200]);
    let more: Vec<bool> = pages
        .iter()
        .map(|p| p["has_more"].as_bool().unwrap())
        .collect();
    assert_eq!(more, vec![true, true, false]);
    let cursors: Vec<i64> = pages
        .iter()
        .map(|p| p["cursor"].as_i64().unwrap())
        .collect();
    assert!(cursors.windows(2).all(|w| w[0] < w[1]), "{cursors:?}");
    assert_eq!(last_cursor, cursor);

    let mut seen = HashSet::new();
    for p in &pages {
        for (table, row) in rows_of(p) {
            assert!(
                seen.insert((table, row["id"].as_str().unwrap().to_string())),
                "duplicate row"
            );
        }
    }
    assert_eq!(seen.len(), 1_200);
    let count = |t: &str| seen.iter().filter(|(table, _)| table == t).count();
    assert_eq!(
        (
            count("books"),
            count("user_books"),
            count("reading_sessions")
        ),
        (400, 400, 400)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_syncs_no_gap_below_cursor() {
    let h = Arc::new(TestApp::new().await);
    let w1 = h.register("w1@example.com").await;
    let w2 = h.register("w2@example.com").await;
    let reader = h.register("reader@example.com").await;
    const ROUNDS: usize = 12;
    const PER_ROUND: usize = 25;

    let writers_done = Arc::new(AtomicBool::new(false));

    // Third client paging from 0 while the writers run.
    let reader_task = {
        let h = h.clone();
        let done = writers_done.clone();
        let token = reader.access.clone();
        tokio::spawn(async move {
            let mut cursor = 0i64;
            let mut seen: HashSet<String> = HashSet::new();
            loop {
                let finished = done.load(Ordering::SeqCst);
                let r = h.sync(&token, cursor, empty_changes()).await;
                let new_cursor = r["cursor"].as_i64().unwrap();
                assert!(new_cursor >= cursor, "cursor went backwards");
                for (_, row) in rows_of(&r) {
                    let id = row["id"].as_str().unwrap().to_string();
                    assert!(seen.insert(id), "row delivered twice");
                }
                cursor = new_cursor;
                if finished && !r["has_more"].as_bool().unwrap() {
                    return seen;
                }
                tokio::task::yield_now().await;
            }
        })
    };

    let writer = |user: &TestUser| {
        let h = h.clone();
        let token = user.access.clone();
        let user_id = user.user_id.clone();
        tokio::spawn(async move {
            let mut cursor = 0i64;
            let mut pushed = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            for round in 0..ROUNDS {
                let books: Vec<Value> = (0..PER_ROUND)
                    .map(|i| {
                        let id = new_uuid7();
                        pushed.push(id.clone());
                        book_json(&id, &user_id, 1_000 + (round * PER_ROUND + i) as i64, "w")
                    })
                    .collect();
                let r = h
                    .sync(&token, cursor, changes(books, vec![], vec![], vec![]))
                    .await;
                assert_eq!(r["conflicts"], json!([]));
                let new_cursor = r["cursor"].as_i64().unwrap();
                assert!(new_cursor >= cursor);
                for (_, row) in rows_of(&r) {
                    assert!(
                        seen.insert(row["id"].as_str().unwrap().to_string()),
                        "writer got a row twice"
                    );
                }
                cursor = new_cursor;
                // Drain pages so the cursor stays complete.
                let mut more = r["has_more"].as_bool().unwrap();
                while more {
                    let r = h.sync(&token, cursor, empty_changes()).await;
                    for (_, row) in rows_of(&r) {
                        assert!(seen.insert(row["id"].as_str().unwrap().to_string()));
                    }
                    cursor = r["cursor"].as_i64().unwrap();
                    more = r["has_more"].as_bool().unwrap();
                }
            }
            (pushed, seen, cursor)
        })
    };
    let t1 = writer(&w1);
    let t2 = writer(&w2);
    let (pushed1, seen1, cursor1) = t1.await.unwrap();
    let (pushed2, seen2, cursor2) = t2.await.unwrap();
    writers_done.store(true, Ordering::SeqCst);
    let reader_seen = reader_task.await.unwrap();

    let all: HashSet<String> = pushed1.iter().chain(pushed2.iter()).cloned().collect();
    assert_eq!(all.len(), 2 * ROUNDS * PER_ROUND);
    assert_eq!(reader_seen, all, "reader saw every row exactly once");

    // Each writer, continuing from its cursor, also ends up with every row once.
    for (token, mut seen, cursor) in [(w1.access, seen1, cursor1), (w2.access, seen2, cursor2)] {
        let (pages, _) = h.pull_all(&token, cursor).await;
        for p in &pages {
            for (_, row) in rows_of(p) {
                assert!(
                    seen.insert(row["id"].as_str().unwrap().to_string()),
                    "gap/dup below cursor"
                );
            }
        }
        assert_eq!(seen, all);
    }
}

#[tokio::test]
async fn sessions_are_user_scoped() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;

    let book_id = new_uuid7();
    let session_id = new_uuid7();
    let ub_id = user_book_id(&alice.user_id, &book_id).to_string();
    h.sync(
        &alice.access,
        0,
        changes(
            vec![book_json(&book_id, &alice.user_id, 1_000, "Compartilhado")],
            vec![user_book_json(&ub_id, &book_id, 1_000, "reading")],
            vec![session_json(&session_id, &book_id, 1_000, 10)],
            vec![settings_json(&alice.user_id, 1_000, 15)],
        ),
    )
    .await;

    // Bob sees the shared book but none of Alice's private rows.
    let r = h.sync(&bob.access, 0, empty_changes()).await;
    assert_eq!(r["changes"]["books"].as_array().unwrap().len(), 1);
    assert_eq!(r["changes"]["user_books"], json!([]));
    assert_eq!(r["changes"]["reading_sessions"], json!([]));
    assert_eq!(r["changes"]["user_settings"], json!([]));
    let bob_cursor = r["cursor"].as_i64().unwrap();

    // Bob cannot overwrite Alice's rows, and gets no server_row (no leak).
    let r = h
        .sync(
            &bob.access,
            bob_cursor,
            changes(
                vec![],
                vec![user_book_json(&ub_id, &book_id, 9_000, "abandoned")],
                vec![session_json(&session_id, &book_id, 9_000, 99)],
                vec![settings_json(&alice.user_id, 9_000, 1)],
            ),
        )
        .await;
    let mut got: Vec<(String, String, String)> = conflicts(&r)
        .iter()
        .map(|c| {
            assert!(c.get("server_row").is_none_or(Value::is_null), "{c}");
            (
                c["table"].as_str().unwrap().to_string(),
                c["id"].as_str().unwrap().to_string(),
                c["reason"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    got.sort();
    let mut want = vec![
        (
            "reading_sessions".to_string(),
            session_id.clone(),
            "forbidden".to_string(),
        ),
        (
            "user_books".to_string(),
            ub_id.clone(),
            "forbidden".to_string(),
        ),
        (
            "user_settings".to_string(),
            alice.user_id.clone(),
            "forbidden".to_string(),
        ),
    ];
    want.sort();
    assert_eq!(got, want);
    assert_eq!(rows_of(&r).len(), 0);

    // A client-supplied user_id is ignored: the row belongs to the token's user.
    let bob_session = new_uuid7();
    let mut s = session_json(&bob_session, &book_id, 1_000, 5);
    s["user_id"] = json!(alice.user_id);
    let r = h
        .sync(
            &bob.access,
            bob_cursor,
            changes(
                vec![],
                vec![],
                vec![s],
                vec![settings_json(&bob.user_id, 1_000, 40)],
            ),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert!(find(&r, "reading_sessions", &bob_session)
        .unwrap()
        .get("user_id")
        .is_none());

    // Alice's data is untouched and she never sees Bob's private rows.
    let (pages, _) = h.pull_all(&alice.access, 0).await;
    let a = &pages[0];
    assert_eq!(
        find(a, "reading_sessions", &session_id).unwrap()["pages"],
        10
    );
    assert_eq!(find(a, "user_books", &ub_id).unwrap()["status"], "reading");
    assert_eq!(
        find(a, "user_settings", &alice.user_id).unwrap()["daily_goal_pages"],
        15
    );
    assert!(find(a, "reading_sessions", &bob_session).is_none());
    assert!(find(a, "user_settings", &bob.user_id).is_none());
}

#[tokio::test]
async fn missing_book_conflict() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let ghost = new_uuid7();
    let ub_id = user_book_id(&alice.user_id, &ghost).to_string();
    let s_id = new_uuid7();

    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![],
                vec![user_book_json(&ub_id, &ghost, 1_000, "reading")],
                vec![session_json(&s_id, &ghost, 1_000, 5)],
                vec![],
            ),
        )
        .await;
    assert_eq!(
        conflicts(&r),
        vec![
            json!({"table": "user_books", "id": ub_id, "reason": "missing_book"}),
            json!({"table": "reading_sessions", "id": s_id, "reason": "missing_book"}),
        ]
    );
    assert_eq!(rows_of(&r).len(), 0);

    // Book in the same request (books are applied first) → accepted.
    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![book_json(&ghost, &alice.user_id, 1_000, "Agora existe")],
                vec![user_book_json(&ub_id, &ghost, 1_000, "reading")],
                vec![session_json(&s_id, &ghost, 1_000, 5)],
                vec![],
            ),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(rows_of(&r).len(), 3);

    // Updating an existing session to point at a missing book → conflict
    // carrying the current server version.
    let stored = find(&r, "reading_sessions", &s_id).unwrap().clone();
    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![],
                vec![],
                vec![session_json(&s_id, &new_uuid7(), 2_000, 7)],
                vec![],
            ),
        )
        .await;
    let c = conflicts(&r);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["reason"], "missing_book");
    assert_eq!(c[0]["server_row"], stored);
}

#[tokio::test]
async fn bad_id_conflict_on_insert_only() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;

    // Insert with a valid ISBN but a non-derived id → bad_id, nothing stored.
    let wrong = new_uuid7();
    let mut b = book_json(&wrong, &alice.user_id, 1_000, "Errado");
    b["isbn13"] = json!(ISBN_A);
    let r = h
        .sync(&alice.access, 0, changes(vec![b], vec![], vec![], vec![]))
        .await;
    assert_eq!(
        conflicts(&r),
        vec![json!({"table": "books", "id": wrong, "reason": "bad_id"})]
    );
    assert_eq!(rows_of(&r).len(), 0);

    // Invalid ISBN-13 → invalid_isbn (checked before bad_id).
    let bad = new_uuid7();
    let mut b = book_json(&bad, &alice.user_id, 1_000, "ISBN ruim");
    b["isbn13"] = json!("9780306406158");
    let r = h
        .sync(&alice.access, 0, changes(vec![b], vec![], vec![], vec![]))
        .await;
    assert_eq!(
        conflicts(&r),
        vec![json!({"table": "books", "id": bad, "reason": "invalid_isbn"})]
    );

    // Derived id → accepted; later updates are fine.
    let good = isbn_book(ISBN_A, &alice.user_id, 1_000, "Certo");
    let r = h
        .sync(
            &alice.access,
            0,
            changes(vec![good.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    let mut upd = good.clone();
    upd["modified_at"] = json!(2_000);
    upd["title"] = json!("Certo v2");
    let r = h
        .sync(&alice.access, 0, changes(vec![upd], vec![], vec![], vec![]))
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(
        find(&r, "books", good["id"].as_str().unwrap()).unwrap()["title"],
        "Certo v2"
    );

    // Update of an existing random-id book that gains an ISBN → no bad_id.
    let manual = new_uuid7();
    h.sync(
        &alice.access,
        0,
        changes(
            vec![book_json(&manual, &alice.user_id, 1_000, "Manual")],
            vec![],
            vec![],
            vec![],
        ),
    )
    .await;
    let mut m = book_json(&manual, &alice.user_id, 2_000, "Manual");
    m["isbn13"] = json!(ISBN_B);
    let r = h
        .sync(&alice.access, 0, changes(vec![m], vec![], vec![], vec![]))
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
}

#[tokio::test]
async fn adding_isbn_to_random_id_book_allowed() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;
    let manual = new_uuid7();
    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![book_json(&manual, &alice.user_id, 1_000, "Manual")],
                vec![],
                vec![],
                vec![],
            ),
        )
        .await;
    let c = r["cursor"].as_i64().unwrap();

    let mut m = book_json(&manual, &alice.user_id, 2_000, "Manual");
    m["isbn13"] = json!(ISBN_A);
    m["isbn10"] = json!("0306406152");
    let r = h
        .sync(
            &alice.access,
            c,
            changes(vec![m.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(r["changes"]["books"], json!([m]));

    // The random-id book is now canonical for that ISBN: a derived-id insert
    // by someone else is told to use it.
    let derived = isbn_book(ISBN_A, &bob.user_id, 3_000, "Duplicado");
    let r = h
        .sync(
            &bob.access,
            0,
            changes(vec![derived.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(
        conflicts(&r),
        vec![
            json!({"table": "books", "id": derived["id"], "reason": "isbn_exists", "canonical_id": manual})
        ]
    );
}

#[tokio::test]
async fn isbn_exists_conflict_returns_canonical_and_server_row() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;
    let canonical = book_id_for_isbn13(ISBN_A).to_string();

    let manual = new_uuid7();
    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![
                    isbn_book(ISBN_A, &alice.user_id, 1_000, "Canônico"),
                    book_json(&manual, &alice.user_id, 1_000, "Manual"),
                ],
                vec![],
                vec![],
                vec![],
            ),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    let stored_manual = find(&r, "books", &manual).unwrap().clone();

    // Manual book gains an ISBN that another book already has.
    let mut m = book_json(&manual, &alice.user_id, 2_000, "Manual com ISBN");
    m["isbn13"] = json!(ISBN_A);
    let r = h
        .sync(
            &alice.access,
            0,
            changes(vec![m.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(
        conflicts(&r),
        vec![json!({
            "table": "books",
            "id": manual,
            "reason": "isbn_exists",
            "canonical_id": canonical,
            "server_row": stored_manual,
        })]
    );

    // Brand-new random-id book with a taken ISBN → isbn_exists (precedes
    // bad_id), no server_row because the server has no such row.
    let fresh = new_uuid7();
    let mut f = book_json(&fresh, &bob.user_id, 1_000, "Outro");
    f["isbn13"] = json!(ISBN_A);
    let r = h
        .sync(&bob.access, 0, changes(vec![f], vec![], vec![], vec![]))
        .await;
    assert_eq!(
        conflicts(&r),
        vec![
            json!({"table": "books", "id": fresh, "reason": "isbn_exists", "canonical_id": canonical})
        ]
    );

    // Client-side resolution deletes the duplicate; the tombstone (still
    // carrying the ISBN) is accepted so the client converges.
    let mut tomb = m.clone();
    tomb["modified_at"] = json!(3_000);
    tomb["deleted"] = json!(true);
    let r = h
        .sync(
            &alice.access,
            0,
            changes(vec![tomb.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(find(&r, "books", &manual).unwrap(), &tomb);
}

#[tokio::test]
async fn only_creator_deletes_book() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;
    let id = new_uuid7();
    let r = h
        .sync(
            &alice.access,
            0,
            changes(
                vec![book_json(&id, &alice.user_id, 1_000, "Da Alice")],
                vec![],
                vec![],
                vec![],
            ),
        )
        .await;
    let stored = find(&r, "books", &id).unwrap().clone();

    // Bob cannot delete it.
    let mut del = book_json(&id, &bob.user_id, 2_000, "Da Alice");
    del["deleted"] = json!(true);
    let r = h
        .sync(&bob.access, 0, changes(vec![del], vec![], vec![], vec![]))
        .await;
    assert_eq!(
        conflicts(&r),
        vec![json!({"table": "books", "id": id, "reason": "forbidden", "server_row": stored})]
    );

    // Bob may edit the shared catalog entry; created_by stays Alice.
    let r = h
        .sync(
            &bob.access,
            0,
            changes(
                vec![book_json(&id, &bob.user_id, 2_000, "Corrigido")],
                vec![],
                vec![],
                vec![],
            ),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    let row = find(&r, "books", &id).unwrap();
    assert_eq!(row["title"], "Corrigido");
    assert_eq!(row["created_by"], alice.user_id.as_str());

    // Bob cannot create a book in Alice's name.
    let forged = new_uuid7();
    let r = h
        .sync(
            &bob.access,
            0,
            changes(
                vec![book_json(&forged, &alice.user_id, 1_000, "Forjado")],
                vec![],
                vec![],
                vec![],
            ),
        )
        .await;
    assert_eq!(
        conflicts(&r),
        vec![json!({"table": "books", "id": forged, "reason": "forbidden"})]
    );

    // Alice can delete it.
    let mut del = book_json(&id, &alice.user_id, 3_000, "Corrigido");
    del["deleted"] = json!(true);
    let r = h
        .sync(
            &alice.access,
            0,
            changes(vec![del.clone()], vec![], vec![], vec![]),
        )
        .await;
    assert_eq!(conflicts(&r), Vec::<Value>::new());
    assert_eq!(find(&r, "books", &id).unwrap(), &del);
}

#[tokio::test]
async fn two_users_same_isbn_offline_converge() {
    let h = TestApp::new().await;
    let alice = h.register("alice@example.com").await;
    let bob = h.register("bob@example.com").await;
    let book_a = book_id_for_isbn13(ISBN_A).to_string();
    let book_b = book_id_for_isbn13(ISBN_B).to_string();

    // Both create the same two ISBN books offline, plus private rows.
    let alice_changes = changes(
        vec![
            isbn_book(ISBN_A, &alice.user_id, 1_000, "A por Alice"),
            isbn_book(ISBN_B, &alice.user_id, 5_000, "B por Alice"),
        ],
        vec![user_book_json(
            &user_book_id(&alice.user_id, &book_a).to_string(),
            &book_a,
            1_000,
            "reading",
        )],
        vec![session_json(&new_uuid7(), &book_a, 1_000, 30)],
        vec![],
    );
    let bob_changes = changes(
        vec![
            isbn_book(ISBN_A, &bob.user_id, 2_000, "A por Bob"), // newer → wins
            isbn_book(ISBN_B, &bob.user_id, 4_000, "B por Bob"), // older → ignored
        ],
        vec![user_book_json(
            &user_book_id(&bob.user_id, &book_a).to_string(),
            &book_a,
            2_000,
            "finished",
        )],
        vec![session_json(&new_uuid7(), &book_a, 2_000, 10)],
        vec![],
    );

    let ra = h.sync(&alice.access, 0, alice_changes).await;
    assert_eq!(conflicts(&ra), Vec::<Value>::new());
    let rb = h.sync(&bob.access, 0, bob_changes).await;
    assert_eq!(
        conflicts(&rb),
        Vec::<Value>::new(),
        "same ISBN from two users is not a conflict"
    );
    let ra2 = h
        .sync(
            &alice.access,
            ra["cursor"].as_i64().unwrap(),
            empty_changes(),
        )
        .await;
    assert_eq!(find(&ra2, "books", &book_a).unwrap()["title"], "A por Bob");

    // Both converge to the same catalog; created_by is the first creator.
    let (pa, _) = h.pull_all(&alice.access, 0).await;
    let (pb, _) = h.pull_all(&bob.access, 0).await;
    assert_eq!(pa[0]["changes"]["books"], pb[0]["changes"]["books"]);
    let a = find(&pa[0], "books", &book_a).unwrap();
    assert_eq!(a["title"], "A por Bob");
    assert_eq!(a["created_by"], alice.user_id.as_str());
    let b = find(&pa[0], "books", &book_b).unwrap();
    assert_eq!(b["title"], "B por Alice");

    // Private rows stay private: each sees exactly their own user_book/session.
    for (pages, user) in [(&pa, &alice), (&pb, &bob)] {
        let ubs = pages[0]["changes"]["user_books"].as_array().unwrap();
        assert_eq!(ubs.len(), 1);
        assert_eq!(
            ubs[0]["id"],
            user_book_id(&user.user_id, &book_a).to_string()
        );
        assert_eq!(
            pages[0]["changes"]["reading_sessions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
