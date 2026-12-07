//! Open Library: `GET /api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data`.
//! The result is keyed `"ISBN:{isbn}"`; authors/publishers are objects with
//! `name`; the year comes from the free-text `publish_date`.

use serde_json::Value;

use super::{
    get_json, https, parse_year, positive_int, text, BookMeta, BoxFuture, IsbnProvider,
    ProviderError,
};

pub struct OpenLibrary {
    client: reqwest::Client,
    base_url: String,
}

impl OpenLibrary {
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_base_url(client, "https://openlibrary.org")
    }

    pub fn with_base_url(client: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into(),
        }
    }
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| text(&x["name"])).collect())
        .unwrap_or_default()
}

pub fn parse(v: &Value, isbn13: &str) -> Option<BookMeta> {
    let entry = &v[format!("ISBN:{isbn13}")];
    let title = text(&entry["title"])?;
    let notes = match &entry["notes"] {
        Value::Object(o) => o.get("value").and_then(text),
        other => text(other),
    };
    Some(BookMeta {
        title,
        subtitle: text(&entry["subtitle"]),
        authors: names(&entry["authors"]),
        publisher: names(&entry["publishers"]).into_iter().next(),
        published_year: entry["publish_date"].as_str().and_then(parse_year),
        page_count: positive_int(&entry["number_of_pages"]),
        language: None,
        cover_url: text(&entry["cover"]["large"])
            .or_else(|| text(&entry["cover"]["medium"]))
            .map(https),
        description: notes,
    })
}

impl IsbnProvider for OpenLibrary {
    fn name(&self) -> &'static str {
        "openlibrary"
    }

    fn lookup<'a>(
        &'a self,
        isbn13: &'a str,
    ) -> BoxFuture<'a, Result<Option<BookMeta>, ProviderError>> {
        Box::pin(async move {
            let url = format!(
                "{}/api/books?bibkeys=ISBN:{isbn13}&format=json&jscmd=data",
                self.base_url
            );
            Ok(get_json(&self.client, &url, &[])
                .await?
                .and_then(|v| parse(&v, isbn13)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_openlibrary_payload() {
        let v = json!({
            "ISBN:9780306406157": {
                "url": "https://openlibrary.org/books/OL1M/x",
                "title": "Building Blocks",
                "subtitle": "A Primer",
                "authors": [{"url": "/authors/OL1A", "name": "Jane Doe"}, {"name": "John Roe"}],
                "publishers": [{"name": "Plenum"}],
                "publish_date": "Mar 01, 1985",
                "number_of_pages": 274,
                "notes": {"type": "/type/text", "value": "Includes index."},
                "cover": {
                    "small": "https://covers.openlibrary.org/b/id/1-S.jpg",
                    "medium": "https://covers.openlibrary.org/b/id/1-M.jpg",
                    "large": "https://covers.openlibrary.org/b/id/1-L.jpg"
                }
            }
        });
        let m = parse(&v, "9780306406157").unwrap();
        assert_eq!(m.title, "Building Blocks");
        assert_eq!(m.subtitle.as_deref(), Some("A Primer"));
        assert_eq!(m.authors, vec!["Jane Doe", "John Roe"]);
        assert_eq!(m.publisher.as_deref(), Some("Plenum"));
        assert_eq!(m.published_year, Some(1985));
        assert_eq!(m.page_count, Some(274));
        assert_eq!(m.description.as_deref(), Some("Includes index."));
        assert_eq!(
            m.cover_url.as_deref(),
            Some("https://covers.openlibrary.org/b/id/1-L.jpg")
        );

        let mut medium_only = v.clone();
        medium_only["ISBN:9780306406157"]["cover"] = json!({"medium": "http://c/m.jpg"});
        assert_eq!(
            parse(&medium_only, "9780306406157")
                .unwrap()
                .cover_url
                .as_deref(),
            Some("https://c/m.jpg")
        );
    }

    #[test]
    fn empty_object_is_not_found() {
        assert_eq!(parse(&json!({}), "9780306406157"), None);
    }
}
