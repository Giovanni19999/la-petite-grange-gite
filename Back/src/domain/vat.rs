//! VAT regimes (F012, ADR-0029): dated, all prices typed all taxes included.

use serde::{Deserialize, Serialize};
use time::Date;

/// Highest rate accepted, in basis points (100 %).
const MAX_RATE_BP: u16 = 10_000;
const MAX_NUMBER: usize = 30;
const MAX_MENTION: usize = 300;

/// A VAT regime, in force from `starts_on` until the next one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatRegime {
    pub starts_on: Date,
    pub liable: bool,
    /// Rate in basis points: 1000 = 10 %.
    pub rate_bp: u16,
    /// Intra-community VAT number, when liable.
    pub vat_number: String,
    /// Legal mention written instead of the VAT, when not liable.
    pub mention: String,
}

/// Why a regime is refused; the text is shown to the owners.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VatRegimeError {
    #[error("un nouveau régime commence aujourd'hui au plus tôt")]
    StartsInThePast,
    #[error("un régime commence déjà à cette date")]
    SameStart,
    #[error("taux de TVA : entre 0,01 % et 100 %")]
    Rate,
    #[error(
        "numéro de TVA : obligatoire quand vous êtes assujettis ({MAX_NUMBER} caractères au plus)"
    )]
    Number,
    #[error(
        "mention légale : obligatoire quand vous n'êtes pas assujettis ({MAX_MENTION} caractères au plus)"
    )]
    Mention,
    #[error("ce régime a déjà commencé : il ne peut plus être supprimé")]
    Started,
}

impl VatRegime {
    /// Used only when no regime is known.
    #[must_use]
    pub fn not_liable() -> Self {
        Self {
            starts_on: Date::MIN,
            liable: false,
            rate_bp: 0,
            vat_number: String::new(),
            mention: "TVA non applicable, art. 293 B du CGI".to_owned(),
        }
    }

    /// Checks a regime typed by the owners, `today` in Paris.
    ///
    /// # Errors
    ///
    /// Every rule that is not met.
    pub fn check(&self, today: Date, known: &[Self]) -> Result<(), Vec<VatRegimeError>> {
        let mut errors = Vec::new();
        if self.starts_on < today {
            errors.push(VatRegimeError::StartsInThePast);
        }
        if known
            .iter()
            .any(|regime| regime.starts_on == self.starts_on)
        {
            errors.push(VatRegimeError::SameStart);
        }
        if self.liable {
            if self.rate_bp == 0 || self.rate_bp > MAX_RATE_BP {
                errors.push(VatRegimeError::Rate);
            }
            let number = self.vat_number.trim();
            if number.is_empty() || number.chars().count() > MAX_NUMBER {
                errors.push(VatRegimeError::Number);
            }
        } else {
            let mention = self.mention.trim();
            if mention.is_empty() || mention.chars().count() > MAX_MENTION {
                errors.push(VatRegimeError::Mention);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// The regime in force on `day`: the last one started on that day or before.
#[must_use]
pub fn regime_on(regimes: &[VatRegime], day: Date) -> Option<&VatRegime> {
    regimes
        .iter()
        .filter(|regime| regime.starts_on <= day)
        .max_by_key(|regime| regime.starts_on)
}

/// An amount all taxes included split in excluded VAT and VAT, in cents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatBreakdown {
    pub excluded: i64,
    pub vat: i64,
}

impl VatBreakdown {
    /// VAT rounded to the cent (half away from zero); excluded + VAT = `included`.
    #[must_use]
    pub fn from_included(included: i64, rate_bp: u16) -> Self {
        let rate = i128::from(rate_bp);
        let numerator = i128::from(included) * rate;
        let denominator = 10_000 + rate;
        let vat = (numerator.abs() * 2 + denominator) / (denominator * 2) * numerator.signum();
        let vat = i64::try_from(vat).unwrap_or(0);
        Self {
            excluded: included - vat,
            vat,
        }
    }
}

/// VAT included in amounts all taxes included, split line by line as on the invoice.
#[must_use]
pub fn included_vat(amounts: &[i64], rate_bp: u16) -> i64 {
    amounts
        .iter()
        .map(|amount| VatBreakdown::from_included(*amount, rate_bp).vat)
        .sum()
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn regime(starts_on: Date, liable: bool) -> VatRegime {
        VatRegime {
            starts_on,
            liable,
            rate_bp: 1000,
            vat_number: if liable {
                "FR12345678901".into()
            } else {
                String::new()
            },
            mention: "TVA non applicable, art. 293 B du CGI".into(),
        }
    }

    #[test]
    fn f012_s02_lines_split_at_ten_percent() {
        let nights = VatBreakdown::from_included(46_000, 1000);
        let cleaning = VatBreakdown::from_included(6_000, 1000);
        assert_eq!(
            nights,
            VatBreakdown {
                excluded: 41_818,
                vat: 4_182
            }
        );
        assert_eq!(
            cleaning,
            VatBreakdown {
                excluded: 5_455,
                vat: 545
            }
        );
        assert_eq!(
            nights.excluded + nights.vat + cleaning.excluded + cleaning.vat,
            52_000
        );
        // A discount is split the same way, with the opposite sign.
        assert_eq!(
            VatBreakdown::from_included(-6_000, 1000),
            VatBreakdown {
                excluded: -5_455,
                vat: -545
            }
        );
        assert_eq!(VatBreakdown::from_included(1, 1000).vat, 0);
        assert_eq!(VatBreakdown::from_included(11, 1000).vat, 1);
        assert_eq!(included_vat(&[46_000, 6_000], 1000), 4_727);
    }

    #[test]
    fn f012_s03_the_regime_of_a_day() {
        let regimes = [
            regime(date!(2000 - 01 - 01), false),
            regime(date!(2027 - 03 - 01), true),
        ];
        assert!(!regime_on(&regimes, date!(2027 - 02 - 28)).unwrap().liable);
        assert!(regime_on(&regimes, date!(2027 - 03 - 01)).unwrap().liable);
        assert!(regime_on(&regimes, date!(1999 - 12 - 31)).is_none());
    }

    #[test]
    fn f012_a_new_regime_is_checked() {
        let today = date!(2027 - 01 - 10);
        let known = [regime(date!(2000 - 01 - 01), false)];
        assert_eq!(regime(today, true).check(today, &known), Ok(()));
        let mut wrong = regime(date!(2027 - 01 - 09), true);
        wrong.rate_bp = 0;
        wrong.vat_number = " ".into();
        assert_eq!(
            wrong.check(today, &known),
            Err(vec![
                VatRegimeError::StartsInThePast,
                VatRegimeError::Rate,
                VatRegimeError::Number
            ])
        );
        let mut silent = regime(date!(2000 - 01 - 01), false);
        silent.mention.clear();
        assert_eq!(
            silent.check(date!(2000 - 01 - 01), &known),
            Err(vec![VatRegimeError::SameStart, VatRegimeError::Mention])
        );
    }
}
