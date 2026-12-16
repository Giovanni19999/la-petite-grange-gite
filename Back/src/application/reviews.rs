//! Review use cases (F015): the form of a direct stay, the moderation and replies of the
//! owners, what the site shows. The emails go through the sending queue (ADR-0019).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::bookings::{Booking, BookingRepository};
use crate::application::calendar::CottageRepository;
use crate::application::health::BoxFuture;
use crate::application::messaging::MessagingService;
use crate::application::templates::{Layout, TemplatesService, content, pick};
use crate::domain::auth::UserId;
use crate::domain::booking::{BookingStatus, date_text};
use crate::domain::calendar::paris_date;
use crate::domain::messaging::{Channel, OutgoingMessage};
use crate::domain::page::{Lang, Localized};
use crate::domain::review::{
    Criterion, Decision, MAX_TEXT, PlatformRating, PlatformReview, Rating, ReviewContent,
    ReviewError, ReviewMail, ReviewSettings, ReviewSource, ReviewStatus, SiteReviewInput,
    checked_criteria, checked_ratings, cleaned, may_show, site_average,
};
use crate::domain::templates::{MessageValues, TemplateKind};

/// A review to save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    pub source: ReviewSource,
    /// Direct stay of a site review.
    pub booking_id: Option<u64>,
    pub first_name: String,
    pub stayed_on: Date,
    pub written_on: Date,
    pub content: ReviewContent,
}

/// A review as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub id: u64,
    pub review: NewReview,
    pub status: ReviewStatus,
    pub refusal_reason: Option<String>,
    pub shown: bool,
    pub reply: Option<String>,
    pub replied_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// Port: reviews, criteria, settings and ratings in the database.
pub trait ReviewRepository: Send + Sync {
    /// Every review, the most recently written first.
    fn all(&self) -> BoxFuture<'_, anyhow::Result<Vec<Review>>>;
    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Review>>>;
    fn waiting(&self) -> BoxFuture<'_, anyhow::Result<u64>>;
    /// A review was already written for this booking.
    fn written_for(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<bool>>;
    /// Saves a review and queues its emails, in one transaction; false if the booking already
    /// has one.
    fn insert<'a>(
        &'a self,
        review: &'a NewReview,
        emails: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Saves a decision and queues its emails, in one transaction; a refused review leaves
    /// the site.
    fn moderate<'a>(
        &'a self,
        id: u64,
        decision: &'a Decision,
        emails: &'a [OutgoingMessage],
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn set_shown(&self, id: u64, shown: bool) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Replaces the owners' reply (`None` removes it) and keeps the earlier text.
    fn set_reply<'a>(
        &'a self,
        id: u64,
        reply: Option<&'a str>,
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Deletes a review with its emails; false if there is no such review.
    fn delete(&self, id: u64) -> BoxFuture<'_, anyhow::Result<bool>>;
    /// Queues messages about a review, once per key; true if one was new.
    fn queue<'a>(
        &'a self,
        id: u64,
        messages: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    fn criteria(&self) -> BoxFuture<'_, anyhow::Result<Vec<Criterion>>>;
    /// Replaces the list: known ids are updated, the missing ones deleted.
    fn save_criteria<'a>(&'a self, criteria: &'a [Criterion]) -> BoxFuture<'a, anyhow::Result<()>>;
    fn settings(&self) -> BoxFuture<'_, anyhow::Result<ReviewSettings>>;
    fn save_settings<'a>(
        &'a self,
        settings: &'a ReviewSettings,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    fn ratings(&self) -> BoxFuture<'_, anyhow::Result<Vec<PlatformRating>>>;
    fn save_ratings<'a>(
        &'a self,
        ratings: &'a [PlatformRating],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum ReviewServiceError {
    #[error("contenu invalide")]
    Invalid(Vec<ReviewError>),
    /// The state of the stay or of the review does not allow it.
    #[error("action impossible")]
    Refused(ReviewError),
    #[error("avis introuvable")]
    NotFound,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Adapters the service uses.
#[derive(Clone)]
pub struct ReviewPorts {
    pub reviews: Arc<dyn ReviewRepository>,
    pub bookings: Arc<dyn BookingRepository>,
    pub cottages: Arc<dyn CottageRepository>,
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for ReviewPorts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewPorts").finish_non_exhaustive()
    }
}

/// The form of a stay: what to ask, or why it cannot be filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewForm {
    pub first_name: String,
    pub arrival: Date,
    pub departure: Date,
    pub closed: Option<ReviewError>,
    /// Active criteria.
    pub criteria: Vec<Criterion>,
    pub transparency: Localized,
    pub rules: Localized,
}

/// Average of a source, with the number of reviews behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAverage {
    pub source: ReviewSource,
    pub rating: Rating,
    pub count: u32,
    pub url: String,
}

/// What the "Avis" block shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicReviews {
    pub reviews: Vec<Review>,
    pub averages: Vec<SourceAverage>,
    pub platform_texts: bool,
    pub transparency: Localized,
    pub rules: Localized,
}

/// Everything of the "Avis" screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewDesk {
    pub reviews: Vec<Review>,
    pub criteria: Vec<Criterion>,
    pub settings: ReviewSettings,
    pub ratings: Vec<PlatformRating>,
}

/// Templates, notification addresses and layout of the emails.
struct Mailer {
    templates: Vec<crate::application::templates::StoredTemplate>,
    owner_emails: Vec<String>,
    owner_phones: Vec<String>,
    layout: Layout,
}

impl Mailer {
    fn to(
        &self,
        kind: TemplateKind,
        channel: Channel,
        recipients: &[String],
        lang: Lang,
        values: &MessageValues,
        key: &str,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        let Some(template) = pick(&self.templates, kind.as_str(), channel, lang) else {
            return Ok(Vec::new());
        };
        let content = content(template, values, &self.layout)?;
        Ok(recipients
            .iter()
            .enumerate()
            .map(|(index, recipient)| OutgoingMessage {
                key: format!("{key}:{}:{}:{index}", kind.as_str(), channel.as_str()),
                recipient: recipient.clone(),
                content: content.clone(),
            })
            .collect())
    }

    fn to_owners(
        &self,
        kind: TemplateKind,
        values: &MessageValues,
        key: &str,
    ) -> anyhow::Result<Vec<OutgoingMessage>> {
        let mut messages = self.to(
            kind,
            Channel::Email,
            &self.owner_emails,
            Lang::Fr,
            values,
            key,
        )?;
        messages.extend(self.to(
            kind,
            Channel::Sms,
            &self.owner_phones,
            Lang::Fr,
            values,
            key,
        )?);
        Ok(messages)
    }
}

/// "du 3 mai 2027 au 6 mai 2027".
fn stay_text(booking: &Booking, lang: Lang) -> String {
    let (arrival, departure) = (
        date_text(booking.arrival, lang),
        date_text(booking.departure, lang),
    );
    match lang {
        Lang::Fr => format!("du {arrival} au {departure}"),
        Lang::En => format!("from {arrival} to {departure}"),
    }
}

/// Review use cases.
#[derive(Clone)]
pub struct ReviewService {
    ports: ReviewPorts,
    messaging: Arc<MessagingService>,
    templates: Arc<TemplatesService>,
    /// Public address of the site, for the links of the emails.
    site_url: String,
}

impl fmt::Debug for ReviewService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewService").finish_non_exhaustive()
    }
}

impl ReviewService {
    #[must_use]
    pub fn new(
        ports: ReviewPorts,
        messaging: Arc<MessagingService>,
        templates: Arc<TemplatesService>,
        site_url: String,
    ) -> Self {
        Self {
            ports,
            messaging,
            templates,
            site_url,
        }
    }

    async fn mailer(&self) -> anyhow::Result<Mailer> {
        let settings = self.messaging.settings().await?;
        Ok(Mailer {
            templates: self.templates.list().await?,
            owner_emails: settings.owner_emails,
            owner_phones: settings.owner_phones,
            layout: Layout {
                cottage: self.ports.cottages.default_cottage().await?.name,
                site_url: self.site_url.clone(),
            },
        })
    }

    fn admin_link(&self) -> String {
        format!("{}/admin/avis", self.site_url)
    }

    fn today(&self) -> Date {
        paris_date(self.ports.clock.now())
    }

    /// The booking of a link, and why it does not accept a review (F015-S08).
    async fn stay(
        &self,
        token: &str,
    ) -> Result<(Booking, Option<ReviewError>), ReviewServiceError> {
        let booking = self
            .ports
            .bookings
            .by_token(token)
            .await?
            .ok_or(ReviewServiceError::NotFound)?;
        let closed = if booking.status == BookingStatus::Cancelled {
            Some(ReviewError::Cancelled)
        } else if self.today() < booking.departure {
            Some(ReviewError::NotEnded)
        } else if self.ports.reviews.written_for(booking.id).await? {
            Some(ReviewError::AlreadyWritten)
        } else {
            None
        };
        Ok((booking, closed))
    }

    /// The form of a stay, from the link of the guest.
    ///
    /// # Errors
    ///
    /// Unknown link, infrastructure.
    pub async fn form(&self, token: &str) -> Result<ReviewForm, ReviewServiceError> {
        let (booking, closed) = self.stay(token).await?;
        let mut criteria = self.ports.reviews.criteria().await?;
        criteria.retain(|criterion| criterion.active);
        let settings = self.ports.reviews.settings().await?;
        Ok(ReviewForm {
            first_name: booking.guest.first_name,
            arrival: booking.arrival,
            departure: booking.departure,
            closed,
            criteria,
            transparency: settings.transparency,
            rules: settings.rules,
        })
    }

    /// Saves the review of a stay and tells the owners.
    ///
    /// # Errors
    ///
    /// Unknown link, stay not ended, cancelled or already reviewed, invalid review,
    /// infrastructure.
    pub async fn write(
        &self,
        token: &str,
        input: SiteReviewInput,
    ) -> Result<(), ReviewServiceError> {
        let (booking, closed) = self.stay(token).await?;
        if let Some(reason) = closed {
            return Err(ReviewServiceError::Refused(reason));
        }
        let criteria = self.ports.reviews.criteria().await?;
        let content = input
            .validated(&criteria)
            .map_err(ReviewServiceError::Invalid)?;
        let settings = self.ports.reviews.settings().await?;
        let values = ReviewMail {
            first_name: &booking.guest.first_name,
            stay: &stay_text(&booking, Lang::Fr),
            rating: content.rating,
            body: &content.body,
            private_body: &content.private_body,
            reason: "",
            alert_under: settings.alert_under,
            admin_link: &self.admin_link(),
        }
        .values(Lang::Fr);
        let now = self.ports.clock.now();
        // The stamp keeps the key new if the owners delete the review and the guest writes again.
        let key = format!("review:{}:{}", booking.id, now.unix_timestamp_nanos());
        let emails = self
            .mailer()
            .await?
            .to_owners(TemplateKind::NewReview, &values, &key)?;
        let review = NewReview {
            source: ReviewSource::Site,
            booking_id: Some(booking.id),
            first_name: booking.guest.first_name,
            stayed_on: booking.departure,
            written_on: paris_date(now),
            content,
        };
        if !self.ports.reviews.insert(&review, &emails, now).await? {
            return Err(ReviewServiceError::Refused(ReviewError::AlreadyWritten));
        }
        tracing::info!(booking = booking.id, "review received");
        Ok(())
    }

    /// Reviews shown on the site, most recent first, with the averages and mentions.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn published(
        &self,
        sources: &BTreeSet<ReviewSource>,
        limit: usize,
    ) -> anyhow::Result<PublicReviews> {
        let mut reviews = self.ports.reviews.all().await?;
        reviews.retain(|review| sources.contains(&review.review.source));
        let site: Vec<Rating> = reviews
            .iter()
            .filter(|review| {
                review.review.source == ReviewSource::Site
                    && review.status == ReviewStatus::Approved
            })
            .map(|review| review.review.content.rating)
            .collect();
        let mut averages = Vec::new();
        if let Some(rating) = site_average(site.iter().copied()) {
            averages.push(SourceAverage {
                source: ReviewSource::Site,
                rating,
                count: u32::try_from(site.len()).unwrap_or(u32::MAX),
                url: String::new(),
            });
        }
        averages.extend(
            self.ports
                .reviews
                .ratings()
                .await?
                .into_iter()
                .filter(|rating| sources.contains(&rating.source))
                .map(|rating| SourceAverage {
                    source: rating.source,
                    rating: rating.rating,
                    count: rating.count,
                    url: rating.url,
                }),
        );
        reviews.retain(|review| {
            review.shown
                && may_show(
                    review.review.source,
                    review.status,
                    review.review.content.consent,
                )
                .is_ok()
        });
        reviews.truncate(limit);
        let settings = self.ports.reviews.settings().await?;
        Ok(PublicReviews {
            reviews,
            averages,
            platform_texts: settings.platform_texts,
            transparency: settings.transparency,
            rules: settings.rules,
        })
    }

    // ----- Admin -----

    /// Everything of the "Avis" screen.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn desk(&self) -> anyhow::Result<ReviewDesk> {
        Ok(ReviewDesk {
            reviews: self.ports.reviews.all().await?,
            criteria: self.ports.reviews.criteria().await?,
            settings: self.ports.reviews.settings().await?,
            ratings: self.ports.reviews.ratings().await?,
        })
    }

    /// Number of reviews waiting for the moderation, for the admin home.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn waiting(&self) -> anyhow::Result<u64> {
        self.ports.reviews.waiting().await
    }

    async fn find(&self, id: u64) -> Result<Review, ReviewServiceError> {
        self.ports
            .reviews
            .find(id)
            .await?
            .ok_or(ReviewServiceError::NotFound)
    }

    /// Adds a review of a platform, typed by the owners.
    ///
    /// # Errors
    ///
    /// Invalid review, infrastructure.
    pub async fn add(&self, review: PlatformReview) -> Result<(), ReviewServiceError> {
        let review = review
            .validated(self.today())
            .map_err(ReviewServiceError::Invalid)?;
        let review = NewReview {
            source: review.source,
            booking_id: None,
            first_name: review.first_name,
            stayed_on: review.stayed_on,
            written_on: review.written_on,
            content: ReviewContent {
                rating: review.rating,
                scores: Vec::new(),
                body: review.body,
                private_body: String::new(),
                consent: false,
                lang: review.lang,
            },
        };
        self.ports
            .reviews
            .insert(&review, &[], self.ports.clock.now())
            .await?;
        Ok(())
    }

    /// Approves or refuses a review; the author of a refused site review gets the reason.
    ///
    /// # Errors
    ///
    /// Unknown review, reason missing, infrastructure.
    pub async fn moderate(
        &self,
        id: u64,
        decision: Decision,
        author: UserId,
    ) -> Result<(), ReviewServiceError> {
        let decision = decision
            .validated()
            .map_err(|error| ReviewServiceError::Invalid(vec![error]))?;
        let review = self.find(id).await?;
        let now = self.ports.clock.now();
        let booking = match review.review.booking_id {
            Some(booking) => self.ports.bookings.find(booking).await?,
            None => None,
        };
        let emails = match (&decision, booking) {
            (Decision::Refuse { reason }, Some(booking)) => {
                let lang = review.review.content.lang;
                let values = ReviewMail {
                    first_name: &review.review.first_name,
                    stay: &stay_text(&booking, lang),
                    rating: review.review.content.rating,
                    body: &review.review.content.body,
                    private_body: &review.review.content.private_body,
                    reason,
                    alert_under: 0,
                    admin_link: "",
                }
                .values(lang);
                self.mailer().await?.to(
                    TemplateKind::ReviewRefused,
                    Channel::Email,
                    &[booking.guest.email],
                    lang,
                    &values,
                    &format!("review:{id}:{}", now.unix_timestamp_nanos()),
                )?
            }
            _ => Vec::new(),
        };
        self.ports
            .reviews
            .moderate(id, &decision, &emails, author, now)
            .await?;
        Ok(())
    }

    /// Shows a review on the site, or takes it off.
    ///
    /// # Errors
    ///
    /// Unknown review, not approved, no consent, infrastructure.
    pub async fn show(&self, id: u64, shown: bool) -> Result<(), ReviewServiceError> {
        let review = self.find(id).await?;
        if shown {
            may_show(
                review.review.source,
                review.status,
                review.review.content.consent,
            )
            .map_err(ReviewServiceError::Refused)?;
        }
        self.ports.reviews.set_shown(id, shown).await?;
        Ok(())
    }

    /// Writes, changes or removes (empty text) the owners' reply to an approved review.
    ///
    /// # Errors
    ///
    /// Unknown review, not approved, too long, infrastructure.
    pub async fn reply(
        &self,
        id: u64,
        text: &str,
        author: UserId,
    ) -> Result<(), ReviewServiceError> {
        let review = self.find(id).await?;
        if review.status != ReviewStatus::Approved {
            return Err(ReviewServiceError::Refused(ReviewError::NotApproved));
        }
        let text = cleaned(text);
        if text.chars().count() > MAX_TEXT {
            return Err(ReviewServiceError::Invalid(vec![ReviewError::Reply]));
        }
        let reply = (!text.is_empty()).then_some(text.as_str());
        self.ports
            .reviews
            .set_reply(id, reply, author, self.ports.clock.now())
            .await?;
        Ok(())
    }

    /// Deletes a review and its emails.
    ///
    /// # Errors
    ///
    /// Unknown review, infrastructure.
    pub async fn delete(&self, id: u64) -> Result<(), ReviewServiceError> {
        if self.ports.reviews.delete(id).await? {
            Ok(())
        } else {
            Err(ReviewServiceError::NotFound)
        }
    }

    /// Replaces the criteria of the form; the reviews already written do not change.
    ///
    /// # Errors
    ///
    /// Invalid criteria, infrastructure.
    pub async fn save_criteria(&self, criteria: Vec<Criterion>) -> Result<(), ReviewServiceError> {
        let criteria = checked_criteria(criteria).map_err(ReviewServiceError::Invalid)?;
        self.ports.reviews.save_criteria(&criteria).await?;
        Ok(())
    }

    /// Saves the alert, the reminder, the mentions and whether the platform texts are shown.
    ///
    /// # Errors
    ///
    /// Invalid settings, infrastructure.
    pub async fn save_settings(&self, settings: ReviewSettings) -> Result<(), ReviewServiceError> {
        let settings = settings.validated().map_err(ReviewServiceError::Invalid)?;
        self.ports.reviews.save_settings(&settings).await?;
        Ok(())
    }

    /// Replaces the overall scores of the listings.
    ///
    /// # Errors
    ///
    /// Invalid ratings, infrastructure.
    pub async fn save_ratings(
        &self,
        ratings: Vec<PlatformRating>,
    ) -> Result<(), ReviewServiceError> {
        let ratings = checked_ratings(ratings).map_err(ReviewServiceError::Invalid)?;
        self.ports
            .reviews
            .save_ratings(&ratings, self.ports.clock.now())
            .await?;
        Ok(())
    }

    /// Background task: reminds the owners, once each, of the site reviews waiting for too
    /// long; returns how many.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn remind_waiting(&self) -> anyhow::Result<usize> {
        if self.ports.reviews.waiting().await? == 0 {
            return Ok(0);
        }
        let settings = self.ports.reviews.settings().await?;
        let now = self.ports.clock.now();
        let limit = now - Duration::days(i64::from(settings.reminder_days));
        let mailer = self.mailer().await?;
        let mut reminded = 0;
        for review in self.ports.reviews.all().await? {
            if review.status != ReviewStatus::Waiting || review.created_at > limit {
                continue;
            }
            let stayed_on = date_text(review.review.stayed_on, Lang::Fr);
            let values = ReviewMail {
                first_name: &review.review.first_name,
                stay: &format!("terminé le {stayed_on}"),
                rating: review.review.content.rating,
                body: &review.review.content.body,
                private_body: &review.review.content.private_body,
                reason: "",
                alert_under: settings.alert_under,
                admin_link: &self.admin_link(),
            }
            .values(Lang::Fr);
            // The key without a stamp: one reminder per review.
            let messages = mailer.to_owners(
                TemplateKind::ReviewWaiting,
                &values,
                &format!("review:{}", review.id),
            )?;
            if self.ports.reviews.queue(review.id, &messages, now).await? {
                reminded += 1;
            }
        }
        Ok(reminded)
    }
}
