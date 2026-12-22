//! Search engines (F028, ADR-0030): what the owners tell search engines about the cottage,
//! `robots.txt`, the sitemap and the structured data of the home page.

use serde::{Deserialize, Serialize};
use time::Date;

use crate::domain::page::{BlockKind, HeroMode, Lang, MediaId, PageContent};

const MAX_STREET: usize = 200;
const MAX_POSTAL_CODE: usize = 20;
const MAX_NAME: usize = 100;
const MAX_TELEPHONE: usize = 30;
const MAX_PRICE_RANGE: usize = 50;

/// Paths of the pages reached by a personal link (ADR-0013): never crawled.
const PRIVATE_PATHS: [&str; 6] = [
    "/admin",
    "/api/",
    "/reservation/",
    "/en/booking/",
    "/avis/",
    "/en/review/",
];

/// GPS coordinates, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coordinates {
    pub latitude: f64,
    pub longitude: f64,
}

/// What the owners tell search engines ("Référencement").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchSettings {
    /// Optional: the owners may prefer not to show it.
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub postal_code: String,
    #[serde(default)]
    pub locality: String,
    #[serde(default)]
    pub region: String,
    /// ISO 3166-1 alpha-2 code, `FR` by default.
    pub country: String,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub telephone: String,
    /// Free text, e.g. "80 - 130 €".
    #[serde(default)]
    pub price_range: String,
    /// Image of the sharing previews of the pages that have none.
    #[serde(default)]
    pub share_image: Option<MediaId>,
}

/// A broken rule of the settings.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    #[error("rue : {MAX_STREET} caractères au maximum")]
    Street,
    #[error("code postal : {MAX_POSTAL_CODE} caractères au maximum")]
    PostalCode,
    #[error("ville : {MAX_NAME} caractères au maximum")]
    Locality,
    #[error("région : {MAX_NAME} caractères au maximum")]
    Region,
    #[error("pays : un code de deux lettres, par exemple FR")]
    Country,
    #[error("latitude : entre -90 et 90")]
    Latitude,
    #[error("longitude : entre -180 et 180")]
    Longitude,
    #[error(
        "téléphone : des chiffres, espaces, points, tirets ou parenthèses, avec un + au début si besoin ({MAX_TELEPHONE} caractères au maximum)"
    )]
    Telephone,
    #[error("fourchette de prix : {MAX_PRICE_RANGE} caractères au maximum")]
    PriceRange,
}

fn too_long(text: &str, max: usize) -> bool {
    text.chars().count() > max
}

fn valid_telephone(text: &str) -> bool {
    let body = text.strip_prefix('+').unwrap_or(text);
    !too_long(text, MAX_TELEPHONE)
        && body.chars().any(|c| c.is_ascii_digit())
        && body
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '(' | ')'))
}

impl SearchSettings {
    /// Trims the texts, puts the country in capitals and checks every rule.
    ///
    /// # Errors
    ///
    /// Returns every broken rule.
    pub fn validated(mut self) -> Result<Self, Vec<SearchError>> {
        for text in [
            &mut self.street,
            &mut self.postal_code,
            &mut self.locality,
            &mut self.region,
            &mut self.country,
            &mut self.telephone,
            &mut self.price_range,
        ] {
            *text = text.trim().to_owned();
        }
        self.country = self.country.to_ascii_uppercase();
        let mut errors = Vec::new();
        if too_long(&self.street, MAX_STREET) {
            errors.push(SearchError::Street);
        }
        if too_long(&self.postal_code, MAX_POSTAL_CODE) {
            errors.push(SearchError::PostalCode);
        }
        if too_long(&self.locality, MAX_NAME) {
            errors.push(SearchError::Locality);
        }
        if too_long(&self.region, MAX_NAME) {
            errors.push(SearchError::Region);
        }
        if !(self.country.len() == 2 && self.country.chars().all(|c| c.is_ascii_uppercase())) {
            errors.push(SearchError::Country);
        }
        if let Some(point) = self.coordinates {
            if !(-90.0..=90.0).contains(&point.latitude) {
                errors.push(SearchError::Latitude);
            }
            if !(-180.0..=180.0).contains(&point.longitude) {
                errors.push(SearchError::Longitude);
            }
        }
        if !self.telephone.is_empty() && !valid_telephone(&self.telephone) {
            errors.push(SearchError::Telephone);
        }
        if too_long(&self.price_range, MAX_PRICE_RANGE) {
            errors.push(SearchError::PriceRange);
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }

    /// Whether search engines can be told where the cottage is: a town and a country.
    #[must_use]
    pub fn has_address(&self) -> bool {
        !self.locality.trim().is_empty() && !self.country.trim().is_empty()
    }

    fn shown(&self) -> [(&'static str, String); 8] {
        let coordinates = self.coordinates.map_or_else(String::new, |point| {
            format!("{}, {}", point.latitude, point.longitude)
        });
        [
            ("Rue", self.street.clone()),
            ("Code postal", self.postal_code.clone()),
            ("Ville", self.locality.clone()),
            ("Région", self.region.clone()),
            ("Pays", self.country.clone()),
            ("Coordonnées GPS", coordinates),
            ("Téléphone", self.telephone.clone()),
            ("Fourchette de prix", self.price_range.clone()),
        ]
    }

    /// What changed, for the history.
    #[must_use]
    pub fn describe_changes(&self, after: &Self) -> String {
        let shown = |value: &str| {
            if value.is_empty() {
                "(vide)".to_owned()
            } else {
                value.to_owned()
            }
        };
        let mut changes: Vec<String> = self
            .shown()
            .into_iter()
            .zip(after.shown())
            .filter(|((_, before), (_, now))| before != now)
            .map(|((label, before), (_, now))| {
                format!("{label} : {} → {}", shown(&before), shown(&now))
            })
            .collect();
        if self.share_image != after.share_image {
            changes.push("Image de partage changée".to_owned());
        }
        if changes.is_empty() {
            "Référencement enregistré sans changement".to_owned()
        } else {
            changes.join(" ; ")
        }
    }
}

impl Default for SearchSettings {
    /// Nothing typed yet; France.
    fn default() -> Self {
        Self {
            street: String::new(),
            postal_code: String::new(),
            locality: String::new(),
            region: String::new(),
            country: "FR".to_owned(),
            coordinates: None,
            telephone: String::new(),
            price_range: String::new(),
            share_image: None,
        }
    }
}

/// Public path of a page in a language (ADR-0013): French at the root, English under `/en`.
#[must_use]
pub fn page_path(content: &PageContent, is_home: bool, lang: Lang) -> String {
    match (lang, is_home) {
        (Lang::Fr, true) => "/".to_owned(),
        (Lang::En, true) => "/en".to_owned(),
        (Lang::Fr, false) => format!("/{}", content.settings.slug.fr),
        (Lang::En, false) => format!("/en/{}", content.settings.slug.en),
    }
}

/// Absolute address of a path of the site; `site_url` has no final slash.
#[must_use]
pub fn absolute(site_url: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        path.to_owned()
    } else if path.starts_with('/') {
        format!("{site_url}{path}")
    } else {
        format!("{site_url}/{path}")
    }
}

/// Absolute addresses of a page for search engines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageAddresses {
    /// The page in its own language, without query string.
    pub canonical: String,
    pub fr: String,
    pub en: String,
    /// The French page.
    #[serde(rename = "x-default")]
    pub x_default: String,
}

impl PageAddresses {
    #[must_use]
    pub fn of(site_url: &str, content: &PageContent, is_home: bool, lang: Lang) -> Self {
        let fr = absolute(site_url, &page_path(content, is_home, Lang::Fr));
        let en = absolute(site_url, &page_path(content, is_home, Lang::En));
        Self {
            canonical: if lang == Lang::En {
                en.clone()
            } else {
                fr.clone()
            },
            x_default: fr.clone(),
            fr,
            en,
        }
    }
}

/// The first image a visitor sees on a page (visible blocks, in order), for sharing previews.
#[must_use]
pub fn first_image(content: &PageContent) -> Option<MediaId> {
    content
        .blocks
        .iter()
        .filter(|block| block.visible)
        .find_map(|block| match &block.kind {
            BlockKind::Hero {
                image,
                mode,
                images,
                ..
            } => {
                if *mode == HeroMode::Carousel {
                    images.first().copied()
                } else {
                    *image
                }
            }
            BlockKind::TextImage { image, .. } | BlockKind::Image { image, .. } => *image,
            BlockKind::Gallery { images, .. } | BlockKind::Carousel { images, .. } => {
                images.first().copied()
            }
            BlockKind::Text { .. }
            | BlockKind::Columns { .. }
            | BlockKind::Availability { .. }
            | BlockKind::Contact {}
            | BlockKind::Reviews { .. } => None,
        })
}

/// `robots.txt`: everything forbidden while indexing is off; otherwise the public pages
/// allowed, the private ones forbidden, and the sitemap.
#[must_use]
pub fn robots_txt(site_url: &str, indexing: bool) -> String {
    let mut text = String::from("User-agent: *\n");
    if indexing {
        for path in PRIVATE_PATHS {
            text.push_str("Disallow: ");
            text.push_str(path);
            text.push('\n');
        }
        text.push_str("\nSitemap: ");
        text.push_str(&absolute(site_url, "/sitemap.xml"));
        text.push('\n');
    } else {
        text.push_str("Disallow: /\n");
    }
    text
}

/// A published page in the sitemap, in both languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitemapPage {
    pub addresses: PageAddresses,
    pub last_published: Date,
}

fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// `sitemap.xml`: one `<url>` per page and language, with the language alternates.
#[must_use]
pub fn sitemap_xml(pages: &[SitemapPage]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
         xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n",
    );
    for page in pages {
        let addresses = &page.addresses;
        let alternates = [
            ("fr", &addresses.fr),
            ("en", &addresses.en),
            ("x-default", &addresses.x_default),
        ];
        let lastmod = format!(
            "{:04}-{:02}-{:02}",
            page.last_published.year(),
            u8::from(page.last_published.month()),
            page.last_published.day()
        );
        for loc in [&addresses.fr, &addresses.en] {
            xml.push_str("  <url>\n    <loc>");
            xml.push_str(&escape_xml(loc));
            xml.push_str("</loc>\n    <lastmod>");
            xml.push_str(&lastmod);
            xml.push_str("</lastmod>\n");
            for (lang, href) in alternates {
                xml.push_str("    <xhtml:link rel=\"alternate\" hreflang=\"");
                xml.push_str(lang);
                xml.push_str("\" href=\"");
                xml.push_str(&escape_xml(href));
                xml.push_str("\"/>\n");
            }
            xml.push_str("  </url>\n");
        }
    }
    xml.push_str("</urlset>\n");
    xml
}

/// Postal address of the structured data (schema.org `PostalAddress`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostalAddress {
    #[serde(rename = "@type")]
    pub kind: &'static str,
    #[serde(rename = "streetAddress", skip_serializing_if = "Option::is_none")]
    pub street: Option<String>,
    #[serde(rename = "postalCode", skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<String>,
    #[serde(rename = "addressLocality")]
    pub locality: String,
    #[serde(rename = "addressRegion", skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(rename = "addressCountry")]
    pub country: String,
}

/// GPS coordinates of the structured data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GeoCoordinates {
    #[serde(rename = "@type")]
    pub kind: &'static str,
    pub latitude: f64,
    pub longitude: f64,
}

/// Star rating of the structured data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StarRating {
    #[serde(rename = "@type")]
    pub kind: &'static str,
    #[serde(rename = "ratingValue")]
    pub value: u8,
}

/// Structured data of the home page (schema.org `LodgingBusiness`, JSON-LD).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LodgingBusiness {
    #[serde(rename = "@context")]
    pub context: &'static str,
    #[serde(rename = "@type")]
    pub kind: &'static str,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub address: PostalAddress,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geo: Option<GeoCoordinates>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telephone: Option<String>,
    #[serde(rename = "priceRange", skip_serializing_if = "Option::is_none")]
    pub price_range: Option<String>,
    #[serde(rename = "starRating", skip_serializing_if = "Option::is_none")]
    pub star_rating: Option<StarRating>,
}

/// What the home page says about the cottage, besides the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeFacts {
    pub name: String,
    pub description: String,
    pub url: String,
    pub image: Option<String>,
    /// Stars of the classification (F011).
    pub stars: Option<u8>,
}

fn filled(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl LodgingBusiness {
    /// The structured data, or `None` without a town and a country.
    #[must_use]
    pub fn of(settings: &SearchSettings, home: HomeFacts) -> Option<Self> {
        if !settings.has_address() {
            return None;
        }
        Some(Self {
            context: "https://schema.org",
            kind: "LodgingBusiness",
            name: home.name,
            description: home.description,
            url: home.url,
            image: home.image,
            address: PostalAddress {
                kind: "PostalAddress",
                street: filled(&settings.street),
                postal_code: filled(&settings.postal_code),
                locality: settings.locality.clone(),
                region: filled(&settings.region),
                country: settings.country.clone(),
            },
            geo: settings.coordinates.map(|point| GeoCoordinates {
                kind: "GeoCoordinates",
                latitude: point.latitude,
                longitude: point.longitude,
            }),
            telephone: filled(&settings.telephone),
            price_range: filled(&settings.price_range),
            star_rating: home.stars.map(|value| StarRating {
                kind: "Rating",
                value,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use time::macros::date;

    const SITE: &str = "https://gite.example.test";

    fn address() -> SearchSettings {
        SearchSettings {
            locality: "Saint-Exemple".to_owned(),
            postal_code: "00000".to_owned(),
            ..SearchSettings::default()
        }
    }

    fn page(json: &serde_json::Value) -> PageContent {
        PageContent::parse(json).expect("valid page")
    }

    fn cottage_page() -> PageContent {
        page(&json!({
            "settings": {
                "slug": { "fr": "le-gite", "en": "the-cottage" },
                "title": { "fr": "Le gîte", "en": "The cottage" },
                "meta_description": { "fr": "", "en": "" },
                "in_menu": true, "menu_order": 1
            },
            "blocks": [
                { "id": "t", "type": "text", "body": { "fr": "<p>x</p>", "en": "" } },
                { "id": "hidden", "type": "image", "image": 7, "visible": false },
                { "id": "g", "type": "gallery", "images": [4, 5] }
            ]
        }))
    }

    #[test]
    fn f028_s01_robots_forbid_everything_while_indexing_is_off() {
        assert_eq!(robots_txt(SITE, false), "User-agent: *\nDisallow: /\n");
    }

    #[test]
    fn f028_s02_robots_in_production() {
        let robots = robots_txt(SITE, true);
        for path in [
            "/admin",
            "/api/",
            "/reservation/",
            "/en/booking/",
            "/avis/",
            "/en/review/",
        ] {
            assert!(robots.contains(&format!("Disallow: {path}\n")), "{path}");
        }
        assert!(!robots.contains("Disallow: /\n"));
        assert!(robots.ends_with("Sitemap: https://gite.example.test/sitemap.xml\n"));
    }

    #[test]
    fn f028_s03_sitemap_lists_both_languages_with_alternates() {
        let addresses = PageAddresses::of(SITE, &cottage_page(), false, Lang::Fr);
        let xml = sitemap_xml(&[SitemapPage {
            addresses,
            last_published: date!(2026 - 12 - 18),
        }]);
        assert!(xml.contains("<loc>https://gite.example.test/le-gite</loc>"));
        assert!(xml.contains("<loc>https://gite.example.test/en/the-cottage</loc>"));
        assert_eq!(xml.matches("<lastmod>2026-12-18</lastmod>").count(), 2);
        assert_eq!(
            xml.matches(
                "<xhtml:link rel=\"alternate\" hreflang=\"en\" href=\"https://gite.example.test/en/the-cottage\"/>"
            )
            .count(),
            2
        );
        assert!(xml.contains("hreflang=\"x-default\" href=\"https://gite.example.test/le-gite\""));
    }

    #[test]
    fn sitemap_escapes_addresses() {
        let addresses = PageAddresses {
            canonical: "https://a.test/x&y".to_owned(),
            fr: "https://a.test/x&y".to_owned(),
            en: "https://a.test/en/<y>".to_owned(),
            x_default: "https://a.test/x&y".to_owned(),
        };
        let xml = sitemap_xml(&[SitemapPage {
            addresses,
            last_published: date!(2026 - 01 - 02),
        }]);
        assert!(xml.contains("<loc>https://a.test/x&amp;y</loc>"));
        assert!(xml.contains("https://a.test/en/&lt;y&gt;"));
        assert!(xml.contains("<lastmod>2026-01-02</lastmod>"));
    }

    #[test]
    fn f028_s05_canonical_and_alternates_are_absolute() {
        let content = cottage_page();
        let fr = PageAddresses::of(SITE, &content, false, Lang::Fr);
        assert_eq!(fr.canonical, "https://gite.example.test/le-gite");
        assert_eq!(fr.en, "https://gite.example.test/en/the-cottage");
        assert_eq!(fr.x_default, "https://gite.example.test/le-gite");
        let en = PageAddresses::of(SITE, &content, false, Lang::En);
        assert_eq!(en.canonical, "https://gite.example.test/en/the-cottage");
        let home = PageAddresses::of(SITE, &content, true, Lang::En);
        assert_eq!(home.fr, "https://gite.example.test/");
        assert_eq!(home.canonical, "https://gite.example.test/en");
    }

    #[test]
    fn f028_s06_first_visible_image() {
        assert_eq!(first_image(&cottage_page()), Some(MediaId(4)));
    }

    #[test]
    fn f028_s07_structured_data_with_what_was_typed() {
        let data = LodgingBusiness::of(
            &address(),
            HomeFacts {
                name: "La Petite Grange".to_owned(),
                description: "Gîte".to_owned(),
                url: format!("{SITE}/"),
                image: None,
                stars: Some(3),
            },
        )
        .expect("an address");
        let value = serde_json::to_value(&data).expect("serialisable");
        assert_eq!(value["@type"], "LodgingBusiness");
        assert_eq!(value["name"], "La Petite Grange");
        assert_eq!(value["address"]["addressLocality"], "Saint-Exemple");
        assert_eq!(value["address"]["postalCode"], "00000");
        assert_eq!(value["address"]["addressCountry"], "FR");
        assert_eq!(value["starRating"]["ratingValue"], 3);
        assert!(value["address"].get("streetAddress").is_none());
        assert!(value.get("geo").is_none());
        assert!(value.get("telephone").is_none());
        assert!(value.get("image").is_none());
    }

    #[test]
    fn f028_s08_no_structured_data_without_a_town() {
        let home = HomeFacts {
            name: "La Petite Grange".to_owned(),
            description: String::new(),
            url: format!("{SITE}/"),
            image: None,
            stars: None,
        };
        assert!(LodgingBusiness::of(&SearchSettings::default(), home).is_none());
    }

    #[test]
    fn f028_s10_settings_are_trimmed_and_checked() {
        let settings = SearchSettings {
            locality: "  Saint-Exemple ".to_owned(),
            country: "fr".to_owned(),
            telephone: "+33 6 12 34 56 78".to_owned(),
            coordinates: Some(Coordinates {
                latitude: 45.5,
                longitude: 4.25,
            }),
            ..SearchSettings::default()
        }
        .validated()
        .expect("valid settings");
        assert_eq!(settings.locality, "Saint-Exemple");
        assert_eq!(settings.country, "FR");

        let errors = SearchSettings {
            country: "France".to_owned(),
            telephone: "appelez-nous".to_owned(),
            coordinates: Some(Coordinates {
                latitude: 91.0,
                longitude: -181.0,
            }),
            price_range: "x".repeat(51),
            ..SearchSettings::default()
        }
        .validated()
        .expect_err("invalid settings");
        assert_eq!(
            errors,
            vec![
                SearchError::Country,
                SearchError::Latitude,
                SearchError::Longitude,
                SearchError::Telephone,
                SearchError::PriceRange,
            ]
        );
    }

    #[test]
    fn f028_s10_changes_are_described() {
        let before = SearchSettings::default();
        let after = SearchSettings {
            share_image: Some(MediaId(3)),
            ..address()
        };
        assert_eq!(
            before.describe_changes(&after),
            "Code postal : (vide) → 00000 ; Ville : (vide) → Saint-Exemple ; Image de partage changée"
        );
        assert_eq!(
            after.describe_changes(&after),
            "Référencement enregistré sans changement"
        );
    }
}
