//! Invoices and credit notes (F012, ADR-0029): their content is frozen when they are issued.

use serde::{Deserialize, Serialize};
use time::Date;

use crate::domain::vat::{VatBreakdown, VatRegime};

const MAX_NAME: usize = 200;
const MAX_ADDRESS: usize = 500;
const MAX_EMAIL: usize = 254;

/// Invoice or credit note: each has its own sequence per year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvoiceKind {
    Invoice,
    CreditNote,
}

impl InvoiceKind {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Invoice => "invoice",
            Self::CreditNote => "credit_note",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "invoice" => Some(Self::Invoice),
            "credit_note" => Some(Self::CreditNote),
            _ => None,
        }
    }

    /// "Facture" or "Avoir".
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Invoice => "Facture",
            Self::CreditNote => "Avoir",
        }
    }

    /// `F-2027-0001` or `A-2027-0001`.
    #[must_use]
    pub fn number(self, year: i32, sequence: u32) -> String {
        let prefix = match self {
            Self::Invoice => 'F',
            Self::CreditNote => 'A',
        };
        format!("{prefix}-{year}-{sequence:04}")
    }
}

/// Who issues the invoices, typed by the owners.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issuer {
    pub name: String,
    /// Several lines.
    pub address: String,
    #[serde(default)]
    pub siret: String,
    #[serde(default)]
    pub email: String,
}

/// A detail of the issuer that cannot be kept; the text is shown to the owners.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IssuerError {
    #[error("nom : {MAX_NAME} caractères au plus")]
    Name,
    #[error("adresse : {MAX_ADDRESS} caractères au plus")]
    Address,
    #[error("SIRET : 14 chiffres")]
    Siret,
    #[error("e-mail : adresse invalide")]
    Email,
}

impl Issuer {
    /// Name and address: what an invoice cannot be issued without.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.name.trim().is_empty() && !self.address.trim().is_empty()
    }

    /// The issuer trimmed, or every mistake.
    ///
    /// # Errors
    ///
    /// Too long fields, a SIRET that is not 14 digits, an email without `@`.
    pub fn checked(self) -> Result<Self, Vec<IssuerError>> {
        let issuer = Self {
            name: self.name.trim().to_owned(),
            address: self.address.trim().replace("\r\n", "\n"),
            siret: self.siret.chars().filter(|c| !c.is_whitespace()).collect(),
            email: self.email.trim().to_owned(),
        };
        let mut errors = Vec::new();
        if issuer.name.chars().count() > MAX_NAME {
            errors.push(IssuerError::Name);
        }
        if issuer.address.chars().count() > MAX_ADDRESS {
            errors.push(IssuerError::Address);
        }
        if !issuer.siret.is_empty()
            && (issuer.siret.len() != 14 || !issuer.siret.bytes().all(|b| b.is_ascii_digit()))
        {
            errors.push(IssuerError::Siret);
        }
        if !issuer.email.is_empty()
            && (issuer.email.chars().count() > MAX_EMAIL || !issuer.email.contains('@'))
        {
            errors.push(IssuerError::Email);
        }
        if errors.is_empty() {
            Ok(issuer)
        } else {
            Err(errors)
        }
    }
}

/// One line of the stay; `excluded` and `vat` only when liable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceLine {
    pub label: String,
    /// All taxes included, in cents; negative for a discount.
    pub included: i64,
    pub excluded: Option<i64>,
    pub vat: Option<i64>,
}

/// Everything an invoice shows, frozen when it is issued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceContent {
    pub issuer: Issuer,
    pub guest_name: String,
    pub guest_address: Vec<String>,
    /// Reference of the booking.
    pub booking: String,
    pub arrival: Date,
    pub departure: Date,
    pub lines: Vec<InvoiceLine>,
    /// Outside VAT, collected for the town.
    pub tourist_tax: i64,
    pub liable: bool,
    pub rate_bp: u16,
    pub vat_number: String,
    /// Written instead of the VAT when not liable.
    pub mention: String,
    pub excluded: i64,
    pub vat: i64,
    /// Lines all taxes included, without the tourist tax.
    pub included: i64,
    /// Lines and tourist tax.
    pub total: i64,
    /// Already received on the stay when issued (the tourist tax is paid apart).
    pub paid: i64,
    /// Credit note: number of the invoice it cancels.
    #[serde(default)]
    pub cancels: Option<String>,
}

/// What an invoice is made from: the booking and its frozen conditions.
#[derive(Debug, Clone)]
pub struct InvoiceSource {
    pub issuer: Issuer,
    pub guest_name: String,
    pub guest_address: Vec<String>,
    pub booking: String,
    pub arrival: Date,
    pub departure: Date,
    pub nights: u64,
    pub nights_total: u64,
    pub discount: u64,
    pub promotion: Option<String>,
    pub cleaning_fee: u64,
    /// Ticked options: name and price.
    pub options: Vec<(String, u64)>,
    pub tourist_tax: u64,
    pub paid: u64,
    pub regime: VatRegime,
}

fn cents(amount: u64) -> i64 {
    i64::try_from(amount).unwrap_or(i64::MAX)
}

fn day(date: Date) -> String {
    format!(
        "{:02}/{:02}/{}",
        date.day(),
        u8::from(date.month()),
        date.year()
    )
}

impl InvoiceContent {
    /// The content of the invoice of a booking.
    #[must_use]
    pub fn build(source: InvoiceSource) -> Self {
        let regime = source.regime;
        let mut stay: Vec<(String, i64)> = vec![(
            format!(
                "Hébergement du {} au {} ({} nuit{})",
                day(source.arrival),
                day(source.departure),
                source.nights,
                if source.nights > 1 { "s" } else { "" }
            ),
            cents(source.nights_total),
        )];
        if source.discount > 0 {
            let name = source.promotion.unwrap_or_default();
            let label = if name.trim().is_empty() {
                "Promotion".to_owned()
            } else {
                format!("Promotion : {}", name.trim())
            };
            stay.push((label, -cents(source.discount)));
        }
        if source.cleaning_fee > 0 {
            stay.push(("Ménage".to_owned(), cents(source.cleaning_fee)));
        }
        stay.extend(
            source
                .options
                .into_iter()
                .map(|(name, price)| (name, cents(price))),
        );
        let lines: Vec<InvoiceLine> = stay
            .into_iter()
            .map(|(label, included)| {
                let split = regime
                    .liable
                    .then(|| VatBreakdown::from_included(included, regime.rate_bp));
                InvoiceLine {
                    label,
                    included,
                    excluded: split.map(|split| split.excluded),
                    vat: split.map(|split| split.vat),
                }
            })
            .collect();
        let included: i64 = lines.iter().map(|line| line.included).sum();
        let vat: i64 = lines.iter().filter_map(|line| line.vat).sum();
        let tourist_tax = cents(source.tourist_tax);
        Self {
            issuer: source.issuer,
            guest_name: source.guest_name,
            guest_address: source.guest_address,
            booking: source.booking,
            arrival: source.arrival,
            departure: source.departure,
            lines,
            tourist_tax,
            liable: regime.liable,
            rate_bp: regime.rate_bp,
            vat_number: if regime.liable {
                regime.vat_number
            } else {
                String::new()
            },
            mention: if regime.liable {
                String::new()
            } else {
                regime.mention
            },
            excluded: included - vat,
            vat,
            included,
            total: included + tourist_tax,
            paid: cents(source.paid),
            cancels: None,
        }
    }

    /// The credit note cancelling this invoice: the same amounts, of the opposite sign.
    #[must_use]
    pub fn credit_note(&self, invoice_number: &str) -> Self {
        let negate = |amount: Option<i64>| amount.map(|amount| -amount);
        Self {
            lines: self
                .lines
                .iter()
                .map(|line| InvoiceLine {
                    label: line.label.clone(),
                    included: -line.included,
                    excluded: negate(line.excluded),
                    vat: negate(line.vat),
                })
                .collect(),
            tourist_tax: -self.tourist_tax,
            excluded: -self.excluded,
            vat: -self.vat,
            included: -self.included,
            total: -self.total,
            paid: 0,
            cancels: Some(invoice_number.to_owned()),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn source(liable: bool) -> InvoiceSource {
        InvoiceSource {
            issuer: Issuer {
                name: "Gîte".into(),
                address: "1 rue".into(),
                ..Issuer::default()
            },
            guest_name: "Alice Martin".into(),
            guest_address: vec!["2 place".into(), "75001 Paris".into(), "France".into()],
            booking: "LPG-2027-0001".into(),
            arrival: date!(2027 - 07 - 03),
            departure: date!(2027 - 07 - 07),
            nights: 4,
            nights_total: 46_000,
            discount: 0,
            promotion: None,
            cleaning_fee: 6_000,
            options: vec![],
            tourist_tax: 1_360,
            paid: 53_360,
            regime: VatRegime {
                starts_on: date!(2000 - 01 - 01),
                liable,
                rate_bp: 1000,
                vat_number: "FR12345678901".into(),
                mention: "TVA non applicable, art. 293 B du CGI".into(),
            },
        }
    }

    #[test]
    fn f012_s01_not_liable_shows_the_mention() {
        let content = InvoiceContent::build(source(false));
        assert_eq!(content.included, 52_000);
        assert_eq!(content.total, 53_360);
        assert_eq!(content.vat, 0);
        assert_eq!(content.mention, "TVA non applicable, art. 293 B du CGI");
        assert_eq!(content.vat_number, "");
        assert!(content.lines.iter().all(|line| line.vat.is_none()));
        assert_eq!(
            content.lines[0].label,
            "Hébergement du 03/07/2027 au 07/07/2027 (4 nuits)"
        );
    }

    #[test]
    fn f012_s02_liable_splits_each_line_not_the_tourist_tax() {
        let mut liable = source(true);
        liable.discount = 2_000;
        liable.promotion = Some("Semaine".into());
        liable.options = vec![("Draps".into(), 2_000)];
        let content = InvoiceContent::build(liable);
        let labels: Vec<&str> = content.lines.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels[1..], ["Promotion : Semaine", "Ménage", "Draps"]);
        assert_eq!(content.lines[1].included, -2_000);
        assert_eq!(content.lines[2].excluded, Some(5_455));
        assert_eq!(content.lines[2].vat, Some(545));
        assert_eq!(content.excluded + content.vat, content.included);
        assert_eq!(content.included, 52_000);
        assert_eq!(content.total, 52_000 + 1_360);
        assert_eq!(content.mention, "");
    }

    #[test]
    fn f012_s04_credit_note_and_numbers() {
        let invoice = InvoiceContent::build(source(true));
        let credit = invoice.credit_note("F-2027-0002");
        assert_eq!(credit.total, -invoice.total);
        assert_eq!(credit.vat, -invoice.vat);
        assert_eq!(credit.lines[0].included, -46_000);
        assert_eq!(credit.cancels.as_deref(), Some("F-2027-0002"));
        assert_eq!(InvoiceKind::Invoice.number(2027, 3), "F-2027-0003");
        assert_eq!(InvoiceKind::CreditNote.number(2027, 1), "A-2027-0001");
    }

    #[test]
    fn f012_s07_issuer_completeness_and_checks() {
        assert!(!Issuer::default().is_complete());
        let issuer = Issuer {
            name: " Jean ".into(),
            address: "1 rue\r\n12345 Bourg".into(),
            siret: "123 456 789 00012".into(),
            email: String::new(),
        }
        .checked()
        .unwrap();
        assert_eq!(issuer.siret, "12345678900012");
        assert_eq!(issuer.address, "1 rue\n12345 Bourg");
        assert!(issuer.is_complete());
        let wrong = Issuer {
            siret: "123".into(),
            email: "x".into(),
            ..Issuer::default()
        };
        assert_eq!(
            wrong.checked(),
            Err(vec![IssuerError::Siret, IssuerError::Email])
        );
    }
}
