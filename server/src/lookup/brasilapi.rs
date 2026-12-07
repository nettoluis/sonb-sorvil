//! BrasilAPI: `GET /api/isbn/v1/{isbn}` →
//! `{title, subtitle, authors[], publisher, synopsis, year, page_count, cover_url, ...}`.

use serde_json::Value;

use super::{
    get_json, https, positive_int, text, year_of, BookMeta, BoxFuture, IsbnProvider, ProviderError,
};

pub struct BrasilApi {
    client: reqwest::Client,
    base_url: String,
}

impl BrasilApi {
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_base_url(client, "https://brasilapi.com.br")
    }

    pub fn with_base_url(client: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into(),
        }
    }
}

pub fn parse(v: &Value) -> Option<BookMeta> {
    let title = text(&v["title"])?;
    Some(BookMeta {
        title,
        subtitle: text(&v["subtitle"]),
        authors: v["authors"]
            .as_array()
            .map(|a| a.iter().filter_map(text).collect())
            .unwrap_or_default(),
        publisher: text(&v["publisher"]),
        published_year: year_of(&v["year"]),
        page_count: positive_int(&v["page_count"]),
        language: None,
        cover_url: text(&v["cover_url"]).map(https),
        description: text(&v["synopsis"]),
    })
}

impl IsbnProvider for BrasilApi {
    fn name(&self) -> &'static str {
        "brasilapi"
    }

    fn lookup<'a>(
        &'a self,
        isbn13: &'a str,
    ) -> BoxFuture<'a, Result<Option<BookMeta>, ProviderError>> {
        Box::pin(async move {
            let url = format!("{}/api/isbn/v1/{isbn13}", self.base_url);
            // BrasilAPI answers 400 "ISBN inválido" for ISBNs it cannot
            // resolve; we only send checksum-valid ISBN-13s, so it means
            // "not found".
            let not_found = [reqwest::StatusCode::BAD_REQUEST];
            Ok(get_json(&self.client, &url, &not_found)
                .await?
                .as_ref()
                .and_then(parse))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_brasilapi_payload() {
        let v = json!({
            "isbn": "9788545702870",
            "title": "Akira",
            "subtitle": null,
            "authors": ["KATSUHIRO OTOMO", " ", "DRIK SADA"],
            "publisher": "Japorama Editora e Comunicação",
            "synopsis": "Um clássico.",
            "dimensions": {"width": 17.5, "height": 25.7, "unit": "CENTIMETER"},
            "year": 2017,
            "format": "PHYSICAL",
            "page_count": 364,
            "subjects": ["Cartoons; comics"],
            "location": "SÃO PAULO, SP",
            "retail_price": null,
            "cover_url": "http://covers.example/akira.jpg",
            "provider": "cbl"
        });
        let m = parse(&v).unwrap();
        assert_eq!(m.title, "Akira");
        assert_eq!(m.subtitle, None);
        assert_eq!(m.authors, vec!["KATSUHIRO OTOMO", "DRIK SADA"]);
        assert_eq!(
            m.publisher.as_deref(),
            Some("Japorama Editora e Comunicação")
        );
        assert_eq!(m.description.as_deref(), Some("Um clássico."));
        assert_eq!(m.published_year, Some(2017));
        assert_eq!(m.page_count, Some(364));
        assert_eq!(
            m.cover_url.as_deref(),
            Some("https://covers.example/akira.jpg")
        );
    }

    #[test]
    fn missing_title_is_not_found() {
        assert_eq!(
            parse(&json!({"message": "ISBN não encontrado", "type": "ISBN_NOT_FOUND"})),
            None
        );
    }
}
