//! Public calendar and quote of a stay (F004): which nights visitors may book, their site
//! price, and the exact amounts of a stay.

use std::fmt;
use std::sync::Arc;

use time::{Date, Duration};

use crate::application::auth::Clock;
use crate::application::calendar::{CalendarError, CalendarService};
use crate::application::house_rules::HouseRulesService;
use crate::application::invoices::VatRegimeRepository;
use crate::application::offers::OffersService;
use crate::application::pricing::{PriceBookError, PricingService};
use crate::application::tourist_tax::TouristTaxService;
use crate::domain::calendar::paris_date;
use crate::domain::house_rules::{HouseRules, earliest_arrival};
use crate::domain::offers::{Promotion, StayOption};
use crate::domain::quote::{
    NightOffer, Quote, QuoteContext, QuoteRefusal, QuotedOption, StayRequest, quote,
};
use crate::domain::vat::{VatRegime, included_vat, regime_on};

/// Seeded code of the site's own channel (F006): visitors only see its prices.
pub const SITE_CHANNEL: &str = "direct";

/// What the public calendar needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicCalendar {
    pub earliest_arrival: Date,
    /// Last night that can be booked (booking horizon of F005).
    pub last_night: Date,
    pub rules: HouseRules,
    /// Guests under this age are children, exempted from the tourist tax (F011).
    pub children_under: u8,
    /// Each night of the asked range; `price` is `None` when it cannot be booked.
    pub nights: Vec<NightOffer>,
}

/// A quote with the promotion and options it names (F026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteResult {
    pub quote: Quote,
    pub promotion: Option<Promotion>,
    /// Options offered for the stay, with their price for this stay.
    pub options: Vec<(QuotedOption, StayOption)>,
    /// VAT regime in force today (F012).
    pub vat: VatRegime,
}

impl QuoteResult {
    /// VAT included in the stay total, line by line; 0 when not liable.
    #[must_use]
    pub fn included_vat(&self) -> u64 {
        if !self.vat.liable {
            return 0;
        }
        let cents = |amount: u64| i64::try_from(amount).unwrap_or(i64::MAX);
        let mut lines = vec![
            cents(self.quote.nights_total),
            -cents(self.quote.discount),
            cents(self.quote.cleaning_fee),
        ];
        lines.extend(
            self.options
                .iter()
                .filter(|(quoted, _)| quoted.selected)
                .map(|(quoted, _)| cents(quoted.price)),
        );
        u64::try_from(included_vat(&lines, self.vat.rate_bp)).unwrap_or(0)
    }
}

/// Why the calendar or a quote cannot be given.
#[derive(Debug, thiserror::Error)]
pub enum QuoteError {
    #[error("devis impossible")]
    Refused(Vec<QuoteRefusal>),
    #[error("période demandée invalide : {0}")]
    BadRange(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<CalendarError> for QuoteError {
    fn from(error: CalendarError) -> Self {
        match error {
            CalendarError::BadRange(message) => Self::BadRange(message),
            other => Self::Internal(anyhow::Error::new(other)),
        }
    }
}

impl From<PriceBookError> for QuoteError {
    fn from(error: PriceBookError) -> Self {
        match error {
            PriceBookError::BadRange(message) => Self::BadRange(message),
            other => Self::Internal(anyhow::Error::new(other)),
        }
    }
}

/// Public calendar and quote use cases.
#[derive(Clone)]
pub struct QuoteService {
    calendar: Arc<CalendarService>,
    pricing: Arc<PricingService>,
    rules: Arc<HouseRulesService>,
    offers: Arc<OffersService>,
    tax: Arc<TouristTaxService>,
    vat: Arc<dyn VatRegimeRepository>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for QuoteService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuoteService").finish_non_exhaustive()
    }
}

impl QuoteService {
    #[must_use]
    pub fn new(
        calendar: Arc<CalendarService>,
        pricing: Arc<PricingService>,
        rules: Arc<HouseRulesService>,
        offers: Arc<OffersService>,
        tax: Arc<TouristTaxService>,
        vat: Arc<dyn VatRegimeRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calendar,
            pricing,
            rules,
            offers,
            tax,
            vat,
            clock,
        }
    }

    /// Nights from `from` to `to` (excluded) with the site price of the free ones; never says
    /// why a night is unavailable.
    ///
    /// # Errors
    ///
    /// Invalid or too long range, infrastructure.
    pub async fn calendar(&self, from: Date, to: Date) -> Result<PublicCalendar, QuoteError> {
        let rules = self.rules.rules().await?;
        let today = paris_date(self.clock.now());
        let earliest = earliest_arrival(today, rules.min_delay_days);
        let nights = self.night_offers(from, to, earliest).await?;
        Ok(PublicCalendar {
            earliest_arrival: earliest,
            last_night: rules.horizon.first_closed_night(today) - Duration::days(1),
            rules,
            children_under: self.tax.settings().await?.exempt_under,
            nights,
        })
    }

    /// Exact quote of a stay, computed here only.
    ///
    /// # Errors
    ///
    /// The reasons the stay cannot be booked, a too long stay, infrastructure.
    pub async fn quote(&self, request: StayRequest) -> Result<QuoteResult, QuoteError> {
        if request.departure <= request.arrival {
            return Err(QuoteError::Refused(vec![QuoteRefusal::DatesOrder]));
        }
        let rules = self.rules.rules().await?;
        let today = paris_date(self.clock.now());
        let earliest = earliest_arrival(today, rules.min_delay_days);
        let nights = self
            .night_offers(request.arrival, request.departure, earliest)
            .await?;
        let cleaning_fee = self.pricing.book().await?.settings.cleaning_fee;
        let promotions: Vec<Promotion> = self
            .offers
            .promotions()
            .await?
            .into_iter()
            .map(|stored| stored.promotion)
            .collect();
        let options: Vec<(u64, StayOption)> = self
            .offers
            .options()
            .await?
            .into_iter()
            .map(|stored| (stored.id, stored.option))
            .collect();
        let tax_rates = self.tax.rates().await?;
        let quote = quote(
            &request,
            QuoteContext {
                today,
                rules: &rules,
                nights: &nights,
                cleaning_fee,
                promotions: &promotions,
                options: &options,
                tax_rates: &tax_rates,
            },
        )
        .map_err(QuoteError::Refused)?;
        let vat = regime_on(&self.vat.regimes().await?, today)
            .cloned()
            .unwrap_or_else(VatRegime::not_liable);
        Ok(QuoteResult {
            vat,
            promotion: quote
                .promotion
                .and_then(|index| promotions.get(index).cloned()),
            options: quote
                .options
                .iter()
                .filter_map(|quoted| {
                    options
                        .iter()
                        .find(|(id, _)| *id == quoted.id)
                        .map(|(_, option)| (*quoted, option.clone()))
                })
                .collect(),
            quote,
        })
    }

    /// Each night with its site price, `None` when taken, closed, too soon, beyond the
    /// horizon or without price.
    async fn night_offers(
        &self,
        from: Date,
        to: Date,
        earliest: Date,
    ) -> Result<Vec<NightOffer>, QuoteError> {
        let unavailable = self.calendar.availability(from, to).await?;
        let nights = self.pricing.nights(from, to).await?;
        Ok(nights
            .into_iter()
            .map(|night| {
                let bookable = night.date >= earliest && !unavailable.contains(&night.date);
                NightOffer {
                    date: night.date,
                    price: night
                        .prices
                        .get(SITE_CHANNEL)
                        .copied()
                        .flatten()
                        .filter(|_| bookable)
                        .map(|price| price.listed),
                    min_nights: night.min_nights,
                }
            })
            .collect())
    }
}
