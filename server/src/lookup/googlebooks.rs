//! Google Books: `GET /books/v1/volumes?q=isbn:{isbn}`. Only a volume whose
//! `industryIdentifiers` contain the ISBN is accepted (the search is fuzzy).

use serde_json::Value;

use super::{
    get_json, https, positive_int, text, year_of, BookMeta, BoxFuture, IsbnProvider, ProviderError,
};
use crate::isbn::isbn13_to_isbn10;

pub struct GoogleBooks {
    client: reqwest::Client,
    base_url: String,
}

impl GoogleBooks {
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_base_url(client, "https://www.googleapis.com")
    }

    pub fn with_base_url(client: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into(),
        }
    }
}

fn matches_isbn(info: &Value, isbn13: &str, isbn10: Option<&str>) -> bool {
    info["industryIdentifiers"].as_array().is_some_and(|ids| {
        ids.iter()
            .filter_map(|i| i["identifier"].as_str())
            .any(|id| {
                let id: String = id.chars().filter(|c| *c != '-').collect();
                id == isbn13 || Some(id.to_ascii_uppercase().as_str()) == isbn10
            })
    })
}

pub fn parse(v: &Value, isbn13: &str) -> Option<BookMeta> {
    let isbn10 = isbn13_to_isbn10(isbn13);
    let info = v["items"]
        .as_array()?
        .iter()
        .map(|item| &item["volumeInfo"])
        .find(|info| matches_isbn(info, isbn13, isbn10.as_deref()))?;
    let title = text(&info["title"])?;
    Some(BookMeta {
        title,
        subtitle: text(&info["subtitle"]),
        authors: info["authors"]
            .as_array()
            .map(|a| a.iter().filter_map(text).collect())
            .unwrap_or_default(),
        publisher: text(&info["publisher"]),
        published_year: year_of(&info["publishedDate"]),
        page_count: positive_int(&info["pageCount"]),
        language: text(&info["language"]),
        cover_url: text(&info["imageLinks"]["thumbnail"])
            .or_else(|| text(&info["imageLinks"]["smallThumbnail"]))
            .map(https),
        description: text(&info["description"]),
    })
}

impl IsbnProvider for GoogleBooks {
    fn name(&self) -> &'static str {
        "googlebooks"
    }

    fn lookup<'a>(
        &'a self,
        isbn13: &'a str,
    ) -> BoxFuture<'a, Result<Option<BookMeta>, ProviderError>> {
        Box::pin(async move {
            let url = format!("{}/books/v1/volumes?q=isbn:{isbn13}", self.base_url);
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
    fn parses_matching_volume() {
        let v = json!({
            "kind": "books#volumes",
            "totalItems": 2,
            "items": [
                {"volumeInfo": {
                    "title": "Outro Livro",
                    "industryIdentifiers": [{"type": "ISBN_13", "identifier": "9999999999999"}]
                }},
                {"volumeInfo": {
                    "title": "Dom Casmurro",
                    "subtitle": "Romance",
                    "authors": ["Machado de Assis"],
                    "publisher": "Garnier",
                    "publishedDate": "1899-01-01",
                    "description": "Bentinho e Capitu.",
                    "industryIdentifiers": [
                        {"type": "ISBN_10", "identifier": "0306406152"},
                        {"type": "ISBN_13", "identifier": "9780306406157"}
                    ],
                    "pageCount": 256,
                    "language": "pt-BR",
                    "imageLinks": {
                        "smallThumbnail": "http://books.google.com/s.jpg",
                        "thumbnail": "http://books.google.com/t.jpg"
                    }
                }}
            ]
        });
        let m = parse(&v, "9780306406157").unwrap();
        assert_eq!(m.title, "Dom Casmurro");
        assert_eq!(m.subtitle.as_deref(), Some("Romance"));
        assert_eq!(m.authors, vec!["Machado de Assis"]);
        assert_eq!(m.publisher.as_deref(), Some("Garnier"));
        assert_eq!(m.published_year, Some(1899));
        assert_eq!(m.page_count, Some(256));
        assert_eq!(m.language.as_deref(), Some("pt-BR"));
        assert_eq!(m.description.as_deref(), Some("Bentinho e Capitu."));
        assert_eq!(
            m.cover_url.as_deref(),
            Some("https://books.google.com/t.jpg")
        );
    }

    #[test]
    fn no_items_or_no_match_is_not_found() {
        assert_eq!(
            parse(
                &json!({"kind": "books#volumes", "totalItems": 0}),
                "9780306406157"
            ),
            None
        );
        let other = json!({"items": [{"volumeInfo": {"title": "X", "industryIdentifiers": [
            {"type": "ISBN_13", "identifier": "9781111111111"}]}}]});
        assert_eq!(parse(&other, "9780306406157"), None);
    }
}
