//! Appearance of the site (F020, ADR-0028): the published theme.

use std::fmt;
use std::sync::Arc;

use time::OffsetDateTime;

use crate::application::auth::Clock;
use crate::application::health::BoxFuture;
use crate::domain::appearance::{ORIGINAL_THEME, is_offered};

/// Port: the published theme in the database.
pub trait AppearanceRepository: Send + Sync {
    /// Code of the stored theme, as it is.
    fn theme(&self) -> BoxFuture<'_, anyhow::Result<String>>;
    fn save_theme(&self, code: &str, now: OffsetDateTime) -> BoxFuture<'_, anyhow::Result<()>>;
}

/// Why a use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum AppearanceError {
    #[error("thème inconnu : {0}")]
    UnknownTheme(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Appearance use cases.
#[derive(Clone)]
pub struct AppearanceService {
    repository: Arc<dyn AppearanceRepository>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for AppearanceService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppearanceService").finish_non_exhaustive()
    }
}

impl AppearanceService {
    #[must_use]
    pub fn new(repository: Arc<dyn AppearanceRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    /// Code of the published theme; the original one if the stored code is not offered.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn theme(&self) -> anyhow::Result<String> {
        let code = self.repository.theme().await?;
        Ok(if is_offered(&code) {
            code
        } else {
            ORIGINAL_THEME.to_owned()
        })
    }

    /// Publishes a theme.
    ///
    /// # Errors
    ///
    /// Theme not offered, infrastructure.
    pub async fn publish(&self, code: &str) -> Result<(), AppearanceError> {
        if !is_offered(code) {
            let shown: String = code.chars().take(40).collect();
            return Err(AppearanceError::UnknownTheme(shown));
        }
        self.repository.save_theme(code, self.clock.now()).await?;
        Ok(())
    }
}
