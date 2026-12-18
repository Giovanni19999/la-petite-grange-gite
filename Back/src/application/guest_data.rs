//! Retention of the guests' data (F018, ADR-0027): a guest is anonymised as a whole some years
//! after their last stay; the figures of their stays remain.

use std::fmt;
use std::sync::Arc;

use time::{Date, Duration, OffsetDateTime};

use crate::application::auth::Clock;
use crate::application::health::BoxFuture;
use crate::domain::calendar::paris_date;

/// Years after the last stay of a guest.
pub const RETENTION_YEARS: std::ops::RangeInclusive<u8> = 1..=10;

/// Port: guests' data in the database.
pub trait GuestDataRepository: Send + Sync {
    fn retention_years(&self) -> BoxFuture<'_, anyhow::Result<u8>>;
    fn save_retention_years(&self, years: u8) -> BoxFuture<'_, anyhow::Result<()>>;
    /// Anonymises the guests whose last stay ended before `day`; returns how many.
    fn anonymise_before(
        &self,
        day: Date,
        now: OffsetDateTime,
    ) -> BoxFuture<'_, anyhow::Result<u64>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum GuestDataError {
    #[error(
        "durée de conservation : de {min} à {max} ans",
        min = RETENTION_YEARS.start(),
        max = RETENTION_YEARS.end()
    )]
    Years,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Guests' data use cases.
#[derive(Clone)]
pub struct GuestDataService {
    repository: Arc<dyn GuestDataRepository>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for GuestDataService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuestDataService").finish_non_exhaustive()
    }
}

impl GuestDataService {
    #[must_use]
    pub fn new(repository: Arc<dyn GuestDataRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    /// Years the data are kept.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn retention_years(&self) -> anyhow::Result<u8> {
        self.repository.retention_years().await
    }

    /// Changes the years the data are kept.
    ///
    /// # Errors
    ///
    /// Out of bounds, infrastructure.
    pub async fn set_retention_years(&self, years: u8) -> Result<(), GuestDataError> {
        if !RETENTION_YEARS.contains(&years) {
            return Err(GuestDataError::Years);
        }
        self.repository.save_retention_years(years).await?;
        Ok(())
    }

    /// Background task: anonymises the guests whose retention has passed; returns how many.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn forget_old(&self) -> anyhow::Result<u64> {
        let now = self.clock.now();
        let today = paris_date(now);
        let years = i32::from(self.repository.retention_years().await?);
        let day = today
            .replace_year(today.year() - years)
            // 29 February: the day before keeps the data a day more.
            .or_else(|_| (today - Duration::days(1)).replace_year(today.year() - years))?;
        self.repository.anonymise_before(day, now).await
    }
}
