//! Search engines use cases (F028, ADR-0030): the "Référencement" settings and their
//! history, `robots.txt`, the sitemap and what each public page tells search engines.

use std::fmt;
use std::sync::Arc;

use time::OffsetDateTime;

use crate::application::auth::Clock;
use crate::application::health::BoxFuture;
use crate::application::media::{MediaService, PublicImage};
use crate::application::pages::{PageService, PublicPage};
use crate::application::tourist_tax::TouristTaxService;
use crate::domain::auth::UserId;
use crate::domain::page::{Lang, MediaId};
use crate::domain::seo::{
    HomeFacts, LodgingBusiness, PageAddresses, SearchError, SearchSettings, SitemapPage, absolute,
    first_image, robots_txt, sitemap_xml,
};

/// Widest version of an image used in the sharing previews: large enough for every network,
/// light enough for every crawler.
const SHARE_MAX_WIDTH: u32 = 1440;

/// One line of the history of the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchChange {
    pub description: String,
    pub before: Option<SearchSettings>,
    pub after: SearchSettings,
    pub author: Option<UserId>,
    /// Email of the author, for the owners (none if the account was deleted).
    pub author_email: Option<String>,
    pub at: OffsetDateTime,
}

/// Port: the settings and their history.
pub trait SearchSettingsRepository: Send + Sync {
    fn load(&self) -> BoxFuture<'_, anyhow::Result<SearchSettings>>;
    /// Stores the settings and their history line in one transaction.
    fn save<'a>(&'a self, change: &'a SearchChange) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Latest lines first.
    fn history(&self, limit: u32) -> BoxFuture<'_, anyhow::Result<Vec<SearchChange>>>;
}

/// Why the settings cannot be changed.
#[derive(Debug, thiserror::Error)]
pub enum SeoError {
    #[error("référencement : valeurs invalides")]
    Invalid(Vec<SearchError>),
    #[error("image introuvable dans la médiathèque : n° {0}")]
    UnknownImage(u64),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// An image of a sharing preview, at an absolute address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareImage {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub alt: String,
}

/// What a public page tells search engines and sharing previews.
#[derive(Debug, Clone, PartialEq)]
pub struct PageMeta {
    pub addresses: PageAddresses,
    /// `false` while indexing is off: the page says `noindex`.
    pub indexable: bool,
    pub share_image: Option<ShareImage>,
    /// Home page only, when the owners typed a town.
    pub structured_data: Option<LodgingBusiness>,
}

/// The other services the search engine use cases read.
#[derive(Debug, Clone)]
pub struct SeoSources {
    pub pages: Arc<PageService>,
    pub media: Arc<MediaService>,
    pub tourist_tax: Arc<TouristTaxService>,
}

/// Search engines use cases.
#[derive(Clone)]
pub struct SeoService {
    settings: Arc<dyn SearchSettingsRepository>,
    sources: SeoSources,
    clock: Arc<dyn Clock>,
    /// Public address of the site, without final slash (`SITE_URL`).
    site_url: String,
    /// `SEARCH_INDEXING`: search engines are let in (production only).
    indexing: bool,
}

impl fmt::Debug for SeoService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeoService")
            .field("site_url", &self.site_url)
            .field("indexing", &self.indexing)
            .finish_non_exhaustive()
    }
}

/// The version of `image` used in the previews: the widest up to [`SHARE_MAX_WIDTH`], or the
/// narrowest when all are wider.
fn share_image(site_url: &str, image: &PublicImage, lang: Lang) -> Option<ShareImage> {
    let (width, url) = image
        .sources
        .iter()
        .filter(|(width, _)| *width <= SHARE_MAX_WIDTH)
        .max_by_key(|(width, _)| *width)
        .or_else(|| image.sources.first())?;
    let height = if image.width == 0 {
        0
    } else {
        u32::try_from(u64::from(image.height) * u64::from(*width) / u64::from(image.width))
            .unwrap_or(image.height)
    };
    Some(ShareImage {
        url: absolute(site_url, url),
        width: *width,
        height,
        alt: image.alt.get(lang).to_owned(),
    })
}

impl SeoService {
    #[must_use]
    pub fn new(
        settings: Arc<dyn SearchSettingsRepository>,
        sources: SeoSources,
        clock: Arc<dyn Clock>,
        site_url: &str,
        indexing: bool,
    ) -> Self {
        Self {
            settings,
            sources,
            clock,
            site_url: site_url.trim_end_matches('/').to_owned(),
            indexing,
        }
    }

    /// Whether search engines are let in.
    #[must_use]
    pub fn indexing(&self) -> bool {
        self.indexing
    }

    /// The owners' settings.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn settings(&self) -> anyhow::Result<SearchSettings> {
        self.settings.load().await
    }

    /// Replaces the settings and records what changed.
    ///
    /// # Errors
    ///
    /// Invalid settings, unknown image, infrastructure.
    pub async fn update(&self, settings: SearchSettings, author: UserId) -> Result<(), SeoError> {
        let settings = settings.validated().map_err(SeoError::Invalid)?;
        if let Some(id) = settings.share_image {
            let found = self.sources.media.public_images(&[id]).await?;
            if !found.contains_key(&id) {
                return Err(SeoError::UnknownImage(id.0));
            }
        }
        let before = self.settings.load().await?;
        self.settings
            .save(&SearchChange {
                description: before.describe_changes(&settings),
                before: Some(before),
                after: settings,
                author: Some(author),
                author_email: None,
                at: self.clock.now(),
            })
            .await?;
        Ok(())
    }

    /// Latest changes first.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn history(&self, limit: u32) -> anyhow::Result<Vec<SearchChange>> {
        self.settings.history(limit).await
    }

    /// `robots.txt`.
    #[must_use]
    pub fn robots(&self) -> String {
        robots_txt(&self.site_url, self.indexing)
    }

    /// `sitemap.xml` of the published pages.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn sitemap(&self) -> anyhow::Result<String> {
        let pages: Vec<SitemapPage> = self
            .sources
            .pages
            .published()
            .await?
            .into_iter()
            .map(|page| SitemapPage {
                addresses: PageAddresses::of(
                    &self.site_url,
                    &page.content,
                    page.page.is_home,
                    Lang::Fr,
                ),
                last_published: page
                    .page
                    .published_at
                    .unwrap_or_else(|| self.clock.now())
                    .date(),
            })
            .collect();
        Ok(sitemap_xml(&pages))
    }

    /// What a published page tells search engines in `lang`.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn page_meta(&self, page: &PublicPage, lang: Lang) -> anyhow::Result<PageMeta> {
        let addresses = PageAddresses::of(&self.site_url, &page.content, page.page.is_home, lang);
        let settings = self.settings.load().await?;
        let candidates: Vec<MediaId> = first_image(&page.content)
            .into_iter()
            .chain(settings.share_image)
            .collect();
        let images = self.sources.media.public_images(&candidates).await?;
        let share_image = candidates
            .iter()
            .find_map(|id| images.get(id))
            .and_then(|image| share_image(&self.site_url, image, lang));
        let structured_data = if page.page.is_home {
            let stars = self
                .sources
                .tourist_tax
                .settings()
                .await?
                .classification_stars;
            LodgingBusiness::of(
                &settings,
                HomeFacts {
                    name: page.content.settings.title.get(lang).to_owned(),
                    description: page.content.settings.meta_description.get(lang).to_owned(),
                    url: addresses.canonical.clone(),
                    image: share_image.as_ref().map(|image| image.url.clone()),
                    stars,
                },
            )
        } else {
            None
        };
        Ok(PageMeta {
            addresses,
            indexable: self.indexing,
            share_image,
            structured_data,
        })
    }

    /// Absolute address of an image of the media library, for the admin preview.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn share_preview(
        &self,
        id: MediaId,
        lang: Lang,
    ) -> anyhow::Result<Option<ShareImage>> {
        let images = self.sources.media.public_images(&[id]).await?;
        Ok(images
            .get(&id)
            .and_then(|image| share_image(&self.site_url, image, lang)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::page::Localized;

    fn image(sources: &[u32]) -> PublicImage {
        PublicImage {
            id: MediaId(1),
            width: 3000,
            height: 2000,
            sources: sources
                .iter()
                .map(|width| (*width, format!("/uploads/a-{width}.webp")))
                .collect(),
            alt: Localized {
                fr: "Le salon".to_owned(),
                en: String::new(),
            },
            caption: Localized::default(),
            focal_x: 50,
            focal_y: 50,
        }
    }

    #[test]
    fn f028_s06_share_image_is_the_widest_light_version() {
        let shared = share_image(
            "https://gite.test",
            &image(&[480, 960, 1440, 1920]),
            Lang::En,
        )
        .expect("an image");
        assert_eq!(shared.url, "https://gite.test/uploads/a-1440.webp");
        assert_eq!((shared.width, shared.height), (1440, 960));
        assert_eq!(shared.alt, "Le salon");
    }

    #[test]
    fn share_image_falls_back_to_the_narrowest() {
        let shared =
            share_image("https://gite.test", &image(&[1920, 2400]), Lang::Fr).expect("an image");
        assert_eq!(shared.width, 1920);
        assert!(share_image("https://gite.test", &image(&[]), Lang::Fr).is_none());
    }
}
