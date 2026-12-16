//! Reviews (F015): scores shown out of 10, criteria frozen on the review, moderation before any
//! public display, and the values of the emails.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};
use time::Date;

use crate::domain::page::{Lang, Localized};
use crate::domain::templates::MessageValues;

/// Longest comment, private word or reply.
pub const MAX_TEXT: usize = 4_000;
/// Longest refusal reason.
pub const MAX_REASON: usize = 500;
/// Longest first name.
const MAX_NAME: usize = 100;
/// Longest label of a criterion.
const MAX_LABEL: usize = 80;
/// Most criteria of the form.
pub const MAX_CRITERIA: usize = 15;
/// Scores of a criterion.
pub const CRITERION_SCORES: RangeInclusive<u8> = 1..=10;
/// Scale of the site: scores out of 10.
const SITE_SCALE: u8 = 10;
/// Scales of the platforms.
const SCALES: [u8; 2] = [5, 10];
/// Highest score out of 10, in tenths.
const MAX_TENTHS: u8 = 100;
/// Days a review may wait before the reminder.
const REMINDER_DAYS: RangeInclusive<u8> = 1..=60;
/// Longest link to a listing.
const MAX_URL: usize = 500;

/// Where a review was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSource {
    /// Guest of a direct booking, by the form of the site.
    Site,
    Airbnb,
    Booking,
    Google,
}

impl ReviewSource {
    pub const ALL: [Self; 4] = [Self::Site, Self::Airbnb, Self::Booking, Self::Google];

    /// Stored and API name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Site => "site",
            Self::Airbnb => "airbnb",
            Self::Booking => "booking",
            Self::Google => "google",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|source| source.as_str() == value)
    }
}

/// Where a review stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStatus {
    Waiting,
    Approved,
    Refused,
}

impl ReviewStatus {
    /// Stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Approved => "approved",
            Self::Refused => "refused",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Waiting, Self::Approved, Self::Refused]
            .into_iter()
            .find(|status| status.as_str() == value)
    }
}

/// A score on its own scale, in hundredths of a point: 4.6/5 is 460 on 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rating {
    pub score: u16,
    pub scale: u8,
}

impl Rating {
    #[must_use]
    pub fn valid(self) -> bool {
        SCALES.contains(&self.scale) && (1..=u16::from(self.scale) * 100).contains(&self.score)
    }

    /// The score out of 10, in tenths of a point, rounded: 4.6/5 is 92 (9.2/10).
    #[must_use]
    pub fn out_of_ten(self) -> u16 {
        let scale = u16::from(self.scale.max(1));
        (self.score * 2 + scale) / (2 * scale)
    }

    /// Average of scores out of 10 in tenths, rounded to 1 decimal; `None` without a score.
    fn average(tenths: impl Iterator<Item = u16>) -> Option<Self> {
        let (mut total, mut count) = (0_u32, 0_u32);
        for value in tenths {
            total += u32::from(value);
            count += 1;
        }
        let rounded = (total * 2 + count).checked_div(2 * count)?;
        Some(Self {
            score: u16::try_from(rounded * 10).ok()?,
            scale: SITE_SCALE,
        })
    }
}

/// "8,5/10" or "8.5/10".
#[must_use]
pub fn out_of_ten_text(tenths: u16, lang: Lang) -> String {
    let separator = if lang == Lang::Fr { ',' } else { '.' };
    format!("{}{separator}{}/10", tenths / 10, tenths % 10)
}

/// A criterion of the form, editable by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criterion {
    /// `None` for a criterion not saved yet.
    pub id: Option<u64>,
    pub label: Localized,
    /// Counts in the overall score; otherwise private.
    pub counts: bool,
    pub active: bool,
}

/// A score given to a criterion, frozen when the review is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionScore {
    pub label: Localized,
    pub score: u8,
    pub counts: bool,
}

/// Overall score of a site review: the average of the criteria that count.
#[must_use]
pub fn overall(scores: &[CriterionScore]) -> Option<Rating> {
    Rating::average(
        scores
            .iter()
            .filter(|score| score.counts)
            .map(|score| u16::from(score.score) * 10),
    )
}

/// Average of the site reviews, on every approved one; `None` without any.
#[must_use]
pub fn site_average(ratings: impl Iterator<Item = Rating>) -> Option<Rating> {
    Rating::average(ratings.map(Rating::out_of_ten))
}

/// What is wrong, told to the guest in their language or to the owners in French.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewError {
    Scores,
    NoScore,
    Text,
    PrivateText,
    NotEnded,
    Cancelled,
    AlreadyWritten,
    // Owners only.
    Source,
    FirstName,
    Rating,
    Dates,
    Reason,
    Reply,
    NotApproved,
    NoConsent,
    Label,
    CriteriaCount,
    NoCountingCriterion,
    Alert,
    ReminderDays,
    Transparency,
    Count,
    Url,
}

impl ReviewError {
    #[must_use]
    pub fn text(self, lang: Lang) -> String {
        let (fr, en) = match self {
            Self::Scores => ("notes : de 1 à 10", "scores: from 1 to 10"),
            Self::NoScore => (
                "donnez une note à un critère au moins (hors critères privés)",
                "score at least one criterion (private ones apart)",
            ),
            Self::Text => (
                "commentaire : 4000 caractères au maximum",
                "comment: 4000 characters at most",
            ),
            Self::PrivateText => (
                "message aux propriétaires : 4000 caractères au maximum",
                "word to the owners: 4000 characters at most",
            ),
            Self::NotEnded => (
                "Vous pourrez donner votre avis à partir du jour de votre départ.",
                "You can write your review from the day you leave.",
            ),
            Self::Cancelled => (
                "Cette réservation est annulée.",
                "This booking is cancelled.",
            ),
            Self::AlreadyWritten => (
                "Vous avez déjà donné votre avis sur ce séjour.",
                "You have already reviewed this stay.",
            ),
            Self::Source => ("choisissez Airbnb, Booking ou Google", ""),
            Self::FirstName => ("prénom : de 1 à 100 caractères", ""),
            Self::Rating => ("note : plus de 0, sur 5 ou sur 10", ""),
            Self::Dates => ("dates : le séjour puis l'avis, pas dans le futur", ""),
            Self::Reason => ("raison du refus : de 1 à 500 caractères", ""),
            Self::Reply => ("réponse : 4000 caractères au maximum", ""),
            Self::NotApproved => ("validez d'abord cet avis", ""),
            Self::NoConsent => ("ce voyageur n'a pas accepté la publication de son avis", ""),
            Self::Label => (
                "critères : libellés de 1 à 80 caractères, en français et en anglais",
                "",
            ),
            Self::CriteriaCount => ("critères : 15 au maximum", ""),
            Self::NoCountingCriterion => (
                "gardez au moins un critère actif qui compte dans la note globale",
                "",
            ),
            Self::Alert => ("alerte de note basse : de 0 à 10", ""),
            Self::ReminderDays => ("rappel : de 1 à 60 jours", ""),
            Self::Transparency => (
                "mention de transparence et règles de modération : de 1 à 4000 caractères, en français et en anglais",
                "",
            ),
            Self::Count => ("nombre d'avis : 1 au minimum", ""),
            Self::Url => ("lien de l'annonce : une adresse https:// ou rien", ""),
        };
        if lang == Lang::En && !en.is_empty() {
            en.to_owned()
        } else {
            fr.to_owned()
        }
    }
}

/// Ok when there is no error.
fn no_error(errors: Vec<ReviewError>) -> Result<(), Vec<ReviewError>> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// A text without control characters (line breaks kept) nor spaces around.
#[must_use]
pub fn cleaned(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn length_in(text: &str, range: RangeInclusive<usize>) -> bool {
    range.contains(&text.chars().count())
}

/// What a guest sends with the form of the site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteReviewInput {
    /// Criterion id → score.
    pub scores: BTreeMap<u64, u8>,
    pub body: String,
    pub private_body: String,
    pub consent: bool,
    pub lang: Lang,
}

/// The checked content of a review, frozen: it is never edited afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewContent {
    pub rating: Rating,
    pub scores: Vec<CriterionScore>,
    pub body: String,
    pub private_body: String,
    pub consent: bool,
    pub lang: Lang,
}

impl SiteReviewInput {
    /// The review with the labels of the criteria of today, or every mistake. A score for a
    /// criterion that is no longer asked is ignored.
    ///
    /// # Errors
    ///
    /// Each rule broken.
    pub fn validated(self, criteria: &[Criterion]) -> Result<ReviewContent, Vec<ReviewError>> {
        let mut errors = Vec::new();
        if self
            .scores
            .values()
            .any(|score| !CRITERION_SCORES.contains(score))
        {
            errors.push(ReviewError::Scores);
        }
        let scores: Vec<CriterionScore> = criteria
            .iter()
            .filter(|criterion| criterion.active)
            .filter_map(|criterion| {
                let score = *self.scores.get(&criterion.id?)?;
                Some(CriterionScore {
                    label: criterion.label.clone(),
                    score,
                    counts: criterion.counts,
                })
            })
            .collect();
        let rating = overall(&scores);
        if rating.is_none() {
            errors.push(ReviewError::NoScore);
        }
        let body = cleaned(&self.body);
        if !length_in(&body, 0..=MAX_TEXT) {
            errors.push(ReviewError::Text);
        }
        let private_body = cleaned(&self.private_body);
        if !length_in(&private_body, 0..=MAX_TEXT) {
            errors.push(ReviewError::PrivateText);
        }
        match rating {
            Some(rating) if errors.is_empty() => Ok(ReviewContent {
                rating,
                scores,
                body,
                private_body,
                consent: self.consent,
                lang: self.lang,
            }),
            _ => Err(errors),
        }
    }
}

/// A review of a platform, typed by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformReview {
    pub source: ReviewSource,
    pub first_name: String,
    pub stayed_on: Date,
    pub written_on: Date,
    pub rating: Rating,
    pub body: String,
    pub lang: Lang,
}

impl PlatformReview {
    /// The review cleaned, or every mistake.
    ///
    /// # Errors
    ///
    /// Each rule broken.
    pub fn validated(self, today: Date) -> Result<Self, Vec<ReviewError>> {
        let first_name = cleaned(&self.first_name).replace('\n', " ");
        let body = cleaned(&self.body);
        let mut errors = Vec::new();
        if self.source == ReviewSource::Site {
            errors.push(ReviewError::Source);
        }
        if !length_in(&first_name, 1..=MAX_NAME) {
            errors.push(ReviewError::FirstName);
        }
        if !self.rating.valid() {
            errors.push(ReviewError::Rating);
        }
        if self.stayed_on > self.written_on || self.written_on > today {
            errors.push(ReviewError::Dates);
        }
        if !length_in(&body, 0..=MAX_TEXT) {
            errors.push(ReviewError::Text);
        }
        no_error(errors)?;
        Ok(Self {
            first_name,
            body,
            ..self
        })
    }
}

/// The decision of the owners on a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Refuse { reason: String },
}

impl Decision {
    /// The decision with its reason cleaned.
    ///
    /// # Errors
    ///
    /// Reason missing or too long.
    pub fn validated(self) -> Result<Self, ReviewError> {
        match self {
            Self::Approve => Ok(Self::Approve),
            Self::Refuse { reason } => {
                let reason = cleaned(&reason);
                if length_in(&reason, 1..=MAX_REASON) {
                    Ok(Self::Refuse { reason })
                } else {
                    Err(ReviewError::Reason)
                }
            }
        }
    }
}

/// Whether a review may be shown on the site (F015-S04, F015-S07).
///
/// # Errors
///
/// Not approved, or a guest of the site who did not agree.
pub fn may_show(
    source: ReviewSource,
    status: ReviewStatus,
    consent: bool,
) -> Result<(), ReviewError> {
    if status != ReviewStatus::Approved {
        return Err(ReviewError::NotApproved);
    }
    if source == ReviewSource::Site && !consent {
        return Err(ReviewError::NoConsent);
    }
    Ok(())
}

/// Criteria cleaned, or every mistake.
///
/// # Errors
///
/// Each rule broken.
pub fn checked_criteria(criteria: Vec<Criterion>) -> Result<Vec<Criterion>, Vec<ReviewError>> {
    let mut errors = Vec::new();
    let criteria: Vec<Criterion> = criteria
        .into_iter()
        .map(|criterion| Criterion {
            label: Localized {
                fr: cleaned(&criterion.label.fr),
                en: cleaned(&criterion.label.en),
            },
            ..criterion
        })
        .collect();
    if criteria.len() > MAX_CRITERIA {
        errors.push(ReviewError::CriteriaCount);
    }
    if criteria.iter().any(|criterion| {
        !length_in(&criterion.label.fr, 1..=MAX_LABEL)
            || !length_in(&criterion.label.en, 1..=MAX_LABEL)
    }) {
        errors.push(ReviewError::Label);
    }
    if !criteria
        .iter()
        .any(|criterion| criterion.active && criterion.counts)
    {
        errors.push(ReviewError::NoCountingCriterion);
    }
    no_error(errors)?;
    Ok(criteria)
}

/// Settings of the "Avis" screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSettings {
    /// Owners warned under this overall score, in tenths out of 10.
    pub alert_under: u8,
    /// Days before the reminder of a waiting review.
    pub reminder_days: u8,
    /// Show the text of the reviews of the platforms.
    pub platform_texts: bool,
    pub transparency: Localized,
    /// Moderation rules.
    pub rules: Localized,
}

impl ReviewSettings {
    /// The settings cleaned, or every mistake.
    ///
    /// # Errors
    ///
    /// Each rule broken.
    pub fn validated(self) -> Result<Self, Vec<ReviewError>> {
        let clean = |text: &Localized| Localized {
            fr: cleaned(&text.fr),
            en: cleaned(&text.en),
        };
        let (transparency, rules) = (clean(&self.transparency), clean(&self.rules));
        let mut errors = Vec::new();
        if self.alert_under > MAX_TENTHS {
            errors.push(ReviewError::Alert);
        }
        if !REMINDER_DAYS.contains(&self.reminder_days) {
            errors.push(ReviewError::ReminderDays);
        }
        if [&transparency.fr, &transparency.en, &rules.fr, &rules.en]
            .into_iter()
            .any(|text| !length_in(text, 1..=MAX_TEXT))
        {
            errors.push(ReviewError::Transparency);
        }
        no_error(errors)?;
        Ok(Self {
            transparency,
            rules,
            ..self
        })
    }
}

/// Overall score of a listing, typed by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformRating {
    pub source: ReviewSource,
    pub rating: Rating,
    pub count: u32,
    /// Link to the listing, empty for none.
    pub url: String,
}

/// Ratings cleaned (one per platform), or every mistake.
///
/// # Errors
///
/// Each rule broken.
pub fn checked_ratings(
    ratings: Vec<PlatformRating>,
) -> Result<Vec<PlatformRating>, Vec<ReviewError>> {
    let ratings: Vec<PlatformRating> = ratings
        .into_iter()
        .map(|rating| PlatformRating {
            url: rating.url.trim().to_owned(),
            ..rating
        })
        .collect();
    let mut errors = Vec::new();
    let sources: BTreeSet<ReviewSource> = ratings.iter().map(|rating| rating.source).collect();
    if sources.contains(&ReviewSource::Site) || sources.len() != ratings.len() {
        errors.push(ReviewError::Source);
    }
    if ratings.iter().any(|rating| !rating.rating.valid()) {
        errors.push(ReviewError::Rating);
    }
    if ratings.iter().any(|rating| rating.count == 0) {
        errors.push(ReviewError::Count);
    }
    if ratings.iter().any(|rating| {
        !rating.url.is_empty()
            && (!rating.url.starts_with("https://")
                || rating.url.len() > MAX_URL
                || rating
                    .url
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control()))
    }) {
        errors.push(ReviewError::Url);
    }
    no_error(errors)?;
    Ok(ratings)
}

/// What the emails about a review say, besides its content.
#[derive(Debug, Clone, Copy)]
pub struct ReviewMail<'a> {
    pub first_name: &'a str,
    /// The stay, already formatted ("du … au …").
    pub stay: &'a str,
    pub rating: Rating,
    pub body: &'a str,
    pub private_body: &'a str,
    pub reason: &'a str,
    /// Threshold of the low score warning, in tenths.
    pub alert_under: u8,
    pub admin_link: &'a str,
}

impl ReviewMail<'_> {
    /// Values of the variables of the review templates, formatted in `lang`.
    #[must_use]
    pub fn values(&self, lang: Lang) -> MessageValues {
        let tenths = self.rating.out_of_ten();
        let or_none = |text: &str| {
            if text.is_empty() {
                if lang == Lang::Fr {
                    "(aucun)"
                } else {
                    "(none)"
                }
                .to_owned()
            } else {
                text.to_owned()
            }
        };
        let alert = if tenths < u16::from(self.alert_under) {
            format!(
                "Attention : note basse, sous {}.",
                out_of_ten_text(u16::from(self.alert_under), lang)
            )
        } else {
            String::new()
        };
        MessageValues {
            texts: BTreeMap::from([
                ("avis.voyageur", self.first_name.to_owned()),
                ("avis.sejour", self.stay.to_owned()),
                ("avis.note", out_of_ten_text(tenths, lang)),
                ("avis.texte", or_none(self.body)),
                ("avis.message_prive", or_none(self.private_body)),
                ("avis.alerte", alert),
                ("avis.motif", self.reason.to_owned()),
                ("lien_admin", self.admin_link.to_owned()),
            ]),
            payment_html: String::new(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::date;

    use super::*;

    fn label(text: &str) -> Localized {
        Localized {
            fr: text.to_owned(),
            en: text.to_owned(),
        }
    }

    fn criterion(id: u64, counts: bool, active: bool) -> Criterion {
        Criterion {
            id: Some(id),
            label: label(&format!("c{id}")),
            counts,
            active,
        }
    }

    fn input(scores: &[(u64, u8)]) -> SiteReviewInput {
        SiteReviewInput {
            scores: scores.iter().copied().collect(),
            body: " Très bien\r\n\u{0}".to_owned(),
            private_body: String::new(),
            consent: true,
            lang: Lang::Fr,
        }
    }

    #[test]
    fn f015_s01_overall_is_the_average_of_the_criteria_that_count() {
        let criteria = [
            criterion(1, true, true),
            criterion(2, true, true),
            criterion(3, false, true),
            criterion(4, true, false),
        ];
        // The criterion 4 is not asked any more: its score is ignored.
        let content = input(&[(1, 9), (2, 8), (3, 6), (4, 1)])
            .validated(&criteria)
            .unwrap();
        assert_eq!(
            content.rating,
            Rating {
                score: 850,
                scale: 10
            }
        );
        assert_eq!(content.scores.len(), 3);
        assert_eq!(content.body, "Très bien");
        // Only a private score, or a score out of range.
        assert_eq!(
            input(&[(3, 6)]).validated(&criteria).unwrap_err(),
            vec![ReviewError::NoScore]
        );
        assert_eq!(
            input(&[(1, 11)]).validated(&criteria).unwrap_err(),
            vec![ReviewError::Scores]
        );
    }

    #[test]
    fn f015_s03_every_score_is_shown_out_of_ten() {
        let tenths = |score, scale| Rating { score, scale }.out_of_ten();
        assert_eq!(tenths(460, 5), 92);
        assert_eq!(tenths(482, 5), 96);
        assert_eq!(tenths(500, 5), 100);
        assert_eq!(tenths(850, 10), 85);
        assert_eq!(tenths(867, 10), 87);
        assert_eq!(out_of_ten_text(92, Lang::Fr), "9,2/10");
        assert_eq!(out_of_ten_text(100, Lang::En), "10.0/10");
    }

    #[test]
    fn f015_s04_s07_shown_only_once_approved_and_with_consent() {
        use ReviewSource::{Airbnb, Site};
        use ReviewStatus::{Approved, Refused, Waiting};
        assert_eq!(may_show(Site, Waiting, true), Err(ReviewError::NotApproved));
        assert_eq!(
            may_show(Airbnb, Refused, false),
            Err(ReviewError::NotApproved)
        );
        assert_eq!(may_show(Site, Approved, false), Err(ReviewError::NoConsent));
        assert_eq!(may_show(Site, Approved, true), Ok(()));
        assert_eq!(may_show(Airbnb, Approved, false), Ok(()));
    }

    #[test]
    fn f015_s11_site_average() {
        let rating = |score| Rating { score, scale: 10 };
        assert_eq!(
            site_average([rating(800), rating(900)].into_iter()),
            Some(rating(850))
        );
        assert_eq!(
            site_average([rating(800), rating(800), rating(900)].into_iter()),
            Some(rating(830))
        );
        assert_eq!(site_average(std::iter::empty()), None);
    }

    #[test]
    fn platform_reviews_are_checked() {
        let review = PlatformReview {
            source: ReviewSource::Airbnb,
            first_name: " Tom ".to_owned(),
            stayed_on: date!(2026 - 05 - 01),
            written_on: date!(2026 - 05 - 10),
            rating: Rating {
                score: 460,
                scale: 5,
            },
            body: String::new(),
            lang: Lang::En,
        };
        let today = date!(2026 - 05 - 10);
        assert_eq!(review.clone().validated(today).unwrap().first_name, "Tom");
        let errors = PlatformReview {
            source: ReviewSource::Site,
            first_name: " ".to_owned(),
            written_on: date!(2026 - 05 - 11),
            rating: Rating {
                score: 501,
                scale: 5,
            },
            ..review
        }
        .validated(today)
        .unwrap_err();
        assert_eq!(
            errors,
            vec![
                ReviewError::Source,
                ReviewError::FirstName,
                ReviewError::Rating,
                ReviewError::Dates
            ]
        );
    }

    #[test]
    fn criteria_and_ratings_are_checked() {
        assert!(checked_criteria(vec![criterion(1, true, true)]).is_ok());
        assert_eq!(
            checked_criteria(vec![criterion(1, true, false), criterion(2, false, true)])
                .unwrap_err(),
            vec![ReviewError::NoCountingCriterion]
        );
        let rating = PlatformRating {
            source: ReviewSource::Airbnb,
            rating: Rating {
                score: 480,
                scale: 5,
            },
            count: 25,
            url: "https://example.test/rooms/1".to_owned(),
        };
        assert!(checked_ratings(vec![rating.clone()]).is_ok());
        assert_eq!(
            checked_ratings(vec![
                rating.clone(),
                PlatformRating {
                    url: "javascript:alert(1)".to_owned(),
                    count: 0,
                    ..rating
                }
            ])
            .unwrap_err(),
            vec![ReviewError::Source, ReviewError::Count, ReviewError::Url]
        );
    }

    #[test]
    fn owners_are_warned_of_a_low_score() {
        let mail = |score| ReviewMail {
            first_name: "Léa",
            stay: "du 1 au 2",
            rating: Rating { score, scale: 10 },
            body: "",
            private_body: "",
            reason: "",
            alert_under: 70,
            admin_link: "",
        };
        assert_eq!(
            mail(690).values(Lang::Fr).texts["avis.alerte"],
            "Attention : note basse, sous 7,0/10."
        );
        assert_eq!(mail(700).values(Lang::Fr).texts["avis.alerte"], "");
        assert_eq!(mail(700).values(Lang::Fr).texts["avis.texte"], "(aucun)");
    }
}
