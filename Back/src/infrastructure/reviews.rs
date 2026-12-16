//! Reviews in `MariaDB` (F015).

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::health::BoxFuture;
use crate::application::reviews::{NewReview, Review, ReviewRepository};
use crate::domain::auth::UserId;
use crate::domain::messaging::OutgoingMessage;
use crate::domain::page::{Lang, Localized};
use crate::domain::review::{
    Criterion, CriterionScore, Decision, PlatformRating, Rating, ReviewContent, ReviewSettings,
    ReviewSource, ReviewStatus,
};
use crate::infrastructure::messaging::{Origin, insert_message};

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

/// Reviews, criteria, settings and ratings of the listings.
#[derive(Debug, Clone)]
pub struct MariaDbReviews {
    pool: MySqlPool,
}

impl MariaDbReviews {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct ReviewRow {
    id: u64,
    source: String,
    booking_id: Option<u64>,
    first_name: String,
    stayed_on: Date,
    written_on: Date,
    score: u16,
    scale: u8,
    criteria: String,
    body: String,
    private_body: String,
    lang: String,
    consent: bool,
    status: String,
    refusal_reason: Option<String>,
    shown: bool,
    reply: Option<String>,
    replied_at: Option<PrimitiveDateTime>,
    created_at: PrimitiveDateTime,
}

fn source(value: &str) -> anyhow::Result<ReviewSource> {
    ReviewSource::parse(value).with_context(|| format!("unknown review source {value}"))
}

impl TryFrom<ReviewRow> for Review {
    type Error = anyhow::Error;

    fn try_from(row: ReviewRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: row.id,
            review: NewReview {
                source: source(&row.source)?,
                booking_id: row.booking_id,
                first_name: row.first_name,
                stayed_on: row.stayed_on,
                written_on: row.written_on,
                content: ReviewContent {
                    rating: Rating {
                        score: row.score,
                        scale: row.scale,
                    },
                    scores: serde_json::from_str::<Vec<CriterionScore>>(&row.criteria)
                        .context("unreadable scores of a review")?,
                    body: row.body,
                    private_body: row.private_body,
                    consent: row.consent,
                    // The column only holds "fr" or "en" (CHECK constraint).
                    lang: if row.lang == "en" { Lang::En } else { Lang::Fr },
                },
            },
            status: ReviewStatus::parse(&row.status)
                .with_context(|| format!("unknown review status {}", row.status))?,
            refusal_reason: row.refusal_reason,
            shown: row.shown,
            reply: row.reply,
            replied_at: row.replied_at.map(PrimitiveDateTime::assume_utc),
            created_at: row.created_at.assume_utc(),
        })
    }
}

#[derive(FromRow)]
struct CriterionRow {
    id: u64,
    label_fr: String,
    label_en: String,
    counts: bool,
    active: bool,
}

#[derive(FromRow)]
struct SettingsRow {
    alert_under: u8,
    reminder_days: u8,
    platform_texts: bool,
    transparency_fr: String,
    transparency_en: String,
    rules_fr: String,
    rules_en: String,
}

#[derive(FromRow)]
struct RatingRow {
    source: String,
    score: u16,
    scale: u8,
    review_count: u32,
    url: String,
}

impl ReviewRepository for MariaDbReviews {
    fn all(&self) -> BoxFuture<'_, anyhow::Result<Vec<Review>>> {
        Box::pin(async move {
            sqlx::query_as::<_, ReviewRow>(
                "SELECT id, source, booking_id, first_name, stayed_on, written_on, score, scale, \
                 criteria, body, private_body, lang, consent, status, refusal_reason, shown, \
                 reply, replied_at, created_at FROM reviews ORDER BY written_on DESC, id DESC",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the reviews")?
            .into_iter()
            .map(Review::try_from)
            .collect()
        })
    }

    fn find(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<Review>>> {
        Box::pin(async move {
            sqlx::query_as::<_, ReviewRow>(
                "SELECT id, source, booking_id, first_name, stayed_on, written_on, score, scale, \
                 criteria, body, private_body, lang, consent, status, refusal_reason, shown, \
                 reply, replied_at, created_at FROM reviews WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .context("cannot read the review")?
            .map(Review::try_from)
            .transpose()
        })
    }

    fn waiting(&self) -> BoxFuture<'_, anyhow::Result<u64>> {
        Box::pin(async move {
            let count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM reviews WHERE status = 'waiting'")
                    .fetch_one(&self.pool)
                    .await
                    .context("cannot count the waiting reviews")?;
            Ok(u64::try_from(count).unwrap_or(0))
        })
    }

    fn written_for(&self, booking: u64) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            let count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM reviews WHERE booking_id = ?")
                    .bind(booking)
                    .fetch_one(&self.pool)
                    .await
                    .context("cannot look for the review of the booking")?;
            Ok(count > 0)
        })
    }

    fn insert<'a>(
        &'a self,
        review: &'a NewReview,
        emails: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let content = &review.content;
            let result = sqlx::query(
                "INSERT INTO reviews (source, booking_id, first_name, stayed_on, written_on, \
                 score, scale, criteria, body, private_body, lang, consent, created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(review.source.as_str())
            .bind(review.booking_id)
            .bind(&review.first_name)
            .bind(review.stayed_on)
            .bind(review.written_on)
            .bind(content.rating.score)
            .bind(content.rating.scale)
            .bind(serde_json::to_string(&content.scores)?)
            .bind(&content.body)
            .bind(&content.private_body)
            .bind(content.lang.to_string())
            .bind(content.consent)
            .bind(to_db(now))
            .execute(&mut *tx)
            .await;
            let id = match result {
                Ok(result) => result.last_insert_id(),
                // Sent twice at the same time: the first one is kept.
                Err(error)
                    if error
                        .as_database_error()
                        .is_some_and(sqlx::error::DatabaseError::is_unique_violation) =>
                {
                    return Ok(false);
                }
                Err(error) => return Err(error).context("cannot save the review"),
            };
            for email in emails {
                insert_message(&mut *tx, email, now, Origin::Review(id)).await?;
            }
            tx.commit().await.context("cannot commit the review")?;
            Ok(true)
        })
    }

    fn moderate<'a>(
        &'a self,
        id: u64,
        decision: &'a Decision,
        emails: &'a [OutgoingMessage],
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let (status, reason) = match decision {
                Decision::Approve => (ReviewStatus::Approved, None),
                Decision::Refuse { reason } => (ReviewStatus::Refused, Some(reason)),
            };
            sqlx::query(
                "UPDATE reviews SET shown = IF(? = 'approved', shown, FALSE), status = ?, \
                 refusal_reason = ?, moderated_at = ?, moderated_by = ? WHERE id = ?",
            )
            .bind(status.as_str())
            .bind(status.as_str())
            .bind(reason)
            .bind(to_db(now))
            .bind(author.0)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot save the decision on the review")?;
            for email in emails {
                insert_message(&mut *tx, email, now, Origin::Review(id)).await?;
            }
            tx.commit()
                .await
                .context("cannot commit the decision on the review")?;
            Ok(())
        })
    }

    fn set_shown(&self, id: u64, shown: bool) -> BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query("UPDATE reviews SET shown = ? WHERE id = ?")
                .bind(shown)
                .bind(id)
                .execute(&self.pool)
                .await
                .context("cannot show or hide the review")?;
            Ok(())
        })
    }

    fn set_reply<'a>(
        &'a self,
        id: u64,
        reply: Option<&'a str>,
        author: UserId,
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "INSERT INTO review_reply_versions (review_id, body, saved_at, author_id) \
                 SELECT id, reply, ?, ? FROM reviews WHERE id = ? AND reply IS NOT NULL",
            )
            .bind(to_db(now))
            .bind(author.0)
            .bind(id)
            .execute(&mut *tx)
            .await
            .context("cannot keep the earlier reply")?;
            sqlx::query("UPDATE reviews SET reply = ?, replied_at = ? WHERE id = ?")
                .bind(reply)
                .bind(reply.map(|_| to_db(now)))
                .bind(id)
                .execute(&mut *tx)
                .await
                .context("cannot save the reply")?;
            tx.commit().await.context("cannot commit the reply")?;
            Ok(())
        })
    }

    fn delete(&self, id: u64) -> BoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM reviews WHERE id = ?")
                .bind(id)
                .execute(&self.pool)
                .await
                .context("cannot delete the review")?;
            Ok(result.rows_affected() == 1)
        })
    }

    fn queue<'a>(
        &'a self,
        id: u64,
        messages: &'a [OutgoingMessage],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let mut added = false;
            for message in messages {
                added |= insert_message(&self.pool, message, now, Origin::Review(id)).await?;
            }
            Ok(added)
        })
    }

    fn criteria(&self) -> BoxFuture<'_, anyhow::Result<Vec<Criterion>>> {
        Box::pin(async move {
            let rows: Vec<CriterionRow> = sqlx::query_as(
                "SELECT id, label_fr, label_en, counts, active FROM review_criteria \
                 ORDER BY position, id",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the review criteria")?;
            Ok(rows
                .into_iter()
                .map(|row| Criterion {
                    id: Some(row.id),
                    label: Localized {
                        fr: row.label_fr,
                        en: row.label_en,
                    },
                    counts: row.counts,
                    active: row.active,
                })
                .collect())
        })
    }

    fn save_criteria<'a>(&'a self, criteria: &'a [Criterion]) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let known: Vec<u64> = sqlx::query_scalar("SELECT id FROM review_criteria FOR UPDATE")
                .fetch_all(&mut *tx)
                .await
                .context("cannot read the review criteria")?;
            for id in &known {
                if !criteria.iter().any(|criterion| criterion.id == Some(*id)) {
                    sqlx::query("DELETE FROM review_criteria WHERE id = ?")
                        .bind(id)
                        .execute(&mut *tx)
                        .await
                        .context("cannot delete a review criterion")?;
                }
            }
            for (criterion, position) in criteria.iter().zip(1_u8..) {
                // An id that does not exist any more is added again as a new criterion.
                let id = criterion.id.filter(|id| known.contains(id));
                let query = if id.is_some() {
                    "UPDATE review_criteria SET label_fr = ?, label_en = ?, counts = ?, \
                     active = ?, position = ? WHERE id = ?"
                } else {
                    "INSERT INTO review_criteria (label_fr, label_en, counts, active, position) \
                     VALUES (?, ?, ?, ?, ?)"
                };
                let mut query = sqlx::query(query)
                    .bind(&criterion.label.fr)
                    .bind(&criterion.label.en)
                    .bind(criterion.counts)
                    .bind(criterion.active)
                    .bind(position);
                if let Some(id) = id {
                    query = query.bind(id);
                }
                query
                    .execute(&mut *tx)
                    .await
                    .context("cannot save a review criterion")?;
            }
            tx.commit()
                .await
                .context("cannot commit the review criteria")?;
            Ok(())
        })
    }

    fn settings(&self) -> BoxFuture<'_, anyhow::Result<ReviewSettings>> {
        Box::pin(async move {
            let row: SettingsRow = sqlx::query_as(
                "SELECT alert_under, reminder_days, platform_texts, transparency_fr, \
                 transparency_en, rules_fr, rules_en FROM review_settings WHERE id = 1",
            )
            .fetch_one(&self.pool)
            .await
            .context("cannot read the review settings")?;
            Ok(ReviewSettings {
                alert_under: row.alert_under,
                reminder_days: row.reminder_days,
                platform_texts: row.platform_texts,
                transparency: Localized {
                    fr: row.transparency_fr,
                    en: row.transparency_en,
                },
                rules: Localized {
                    fr: row.rules_fr,
                    en: row.rules_en,
                },
            })
        })
    }

    fn save_settings<'a>(
        &'a self,
        settings: &'a ReviewSettings,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE review_settings SET alert_under = ?, reminder_days = ?, \
                 platform_texts = ?, transparency_fr = ?, transparency_en = ?, rules_fr = ?, \
                 rules_en = ? WHERE id = 1",
            )
            .bind(settings.alert_under)
            .bind(settings.reminder_days)
            .bind(settings.platform_texts)
            .bind(&settings.transparency.fr)
            .bind(&settings.transparency.en)
            .bind(&settings.rules.fr)
            .bind(&settings.rules.en)
            .execute(&self.pool)
            .await
            .context("cannot save the review settings")?;
            Ok(())
        })
    }

    fn ratings(&self) -> BoxFuture<'_, anyhow::Result<Vec<PlatformRating>>> {
        Box::pin(async move {
            let rows: Vec<RatingRow> = sqlx::query_as(
                "SELECT source, score, scale, review_count, url FROM platform_ratings \
                 ORDER BY source",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the ratings of the listings")?;
            rows.into_iter()
                .map(|row| {
                    Ok(PlatformRating {
                        source: source(&row.source)?,
                        rating: Rating {
                            score: row.score,
                            scale: row.scale,
                        },
                        count: row.review_count,
                        url: row.url,
                    })
                })
                .collect()
        })
    }

    fn save_ratings<'a>(
        &'a self,
        ratings: &'a [PlatformRating],
        now: OffsetDateTime,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query("DELETE FROM platform_ratings")
                .execute(&mut *tx)
                .await
                .context("cannot replace the ratings of the listings")?;
            for rating in ratings {
                sqlx::query(
                    "INSERT INTO platform_ratings \
                     (source, score, scale, review_count, url, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?)",
                )
                .bind(rating.source.as_str())
                .bind(rating.rating.score)
                .bind(rating.rating.scale)
                .bind(rating.count)
                .bind(&rating.url)
                .bind(to_db(now))
                .execute(&mut *tx)
                .await
                .context("cannot save the rating of a listing")?;
            }
            tx.commit()
                .await
                .context("cannot commit the ratings of the listings")?;
            Ok(())
        })
    }
}
