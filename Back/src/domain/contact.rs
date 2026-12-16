//! Contact form (F017): the checks of a visitor's message and the values of its emails.

use std::collections::BTreeMap;

use time::Date;

use crate::domain::booking::date_text;
use crate::domain::messaging::valid_email;
use crate::domain::page::Lang;
use crate::domain::templates::MessageValues;

/// Longest name.
pub const MAX_NAME: usize = 80;
/// Longest message.
pub const MAX_MESSAGE: usize = 4_000;
/// Months the messages can be kept.
pub const RETENTION_MONTHS: std::ops::RangeInclusive<u8> = 1..=36;

/// What a visitor typed, then (once [`ContactMessage::validated`]) a message to save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactMessage {
    pub name: String,
    pub email: String,
    /// Wished dates: both or none.
    pub arrival: Option<Date>,
    pub departure: Option<Date>,
    pub body: String,
    /// Language of the page.
    pub lang: Lang,
}

/// A mistake in a message, shown to the visitor in the language of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactError {
    Name,
    NameLink,
    Email,
    Dates,
    Message,
    TooManyMessages,
}

impl ContactError {
    #[must_use]
    pub fn text(self, lang: Lang) -> String {
        match (self, lang) {
            (Self::Name, Lang::Fr) => format!("nom : de 1 à {MAX_NAME} caractères"),
            (Self::Name, Lang::En) => format!("name: 1 to {MAX_NAME} characters"),
            (Self::NameLink, Lang::Fr) => "nom : sans adresse de site".to_owned(),
            (Self::NameLink, Lang::En) => "name: without a web address".to_owned(),
            (Self::Email, Lang::Fr) => "adresse e-mail invalide".to_owned(),
            (Self::Email, Lang::En) => "invalid email address".to_owned(),
            (Self::Dates, Lang::Fr) => {
                "dates : indiquez l'arrivée et un départ après l'arrivée, ou aucune des deux"
                    .to_owned()
            }
            (Self::Dates, Lang::En) => {
                "dates: give the arrival and a departure after it, or neither".to_owned()
            }
            (Self::Message, Lang::Fr) => format!("message : de 1 à {MAX_MESSAGE} caractères"),
            (Self::Message, Lang::En) => format!("message: 1 to {MAX_MESSAGE} characters"),
            (Self::TooManyMessages, Lang::Fr) => {
                "Vous avez déjà envoyé plusieurs messages : réessayez plus tard.".to_owned()
            }
            (Self::TooManyMessages, Lang::En) => {
                "You have already sent several messages: please try again later.".to_owned()
            }
        }
    }
}

/// A text a mail client could turn into a link: the acknowledgement repeats the name, and must
/// not carry a spammer's address to someone else.
fn has_link(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("://")
        || lower.contains("www.")
        || text.split_whitespace().any(|word| {
            let word = word.split(['/', '?', ':']).next().unwrap_or_default();
            word.rsplit_once('.').is_some_and(|(site, domain)| {
                site.chars().count() >= 2
                    && domain.len() >= 2
                    && domain.bytes().all(|b| b.is_ascii_lowercase())
            })
        })
}

impl ContactMessage {
    /// The message cleaned (control characters, spaces around), or every mistake.
    ///
    /// # Errors
    ///
    /// Each rule broken.
    pub fn validated(self) -> Result<Self, Vec<ContactError>> {
        // A line break in the name becomes a space: a header can never be added (F017-S02).
        let name = self
            .name
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let email = self.email.trim().to_owned();
        let body = self
            .body
            .replace("\r\n", "\n")
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect::<String>()
            .trim()
            .to_owned();
        let mut errors = Vec::new();
        if !(1..=MAX_NAME).contains(&name.chars().count()) {
            errors.push(ContactError::Name);
        }
        if has_link(&name) {
            errors.push(ContactError::NameLink);
        }
        if !valid_email(&email) {
            errors.push(ContactError::Email);
        }
        let dates_ok = match (self.arrival, self.departure) {
            (None, None) => true,
            (Some(arrival), Some(departure)) => departure > arrival,
            _ => false,
        };
        if !dates_ok {
            errors.push(ContactError::Dates);
        }
        if !(1..=MAX_MESSAGE).contains(&body.chars().count()) {
            errors.push(ContactError::Message);
        }
        if errors.is_empty() {
            Ok(Self {
                name,
                email,
                body,
                ..self
            })
        } else {
            Err(errors)
        }
    }

    /// Values of the variables of the contact templates, formatted in `lang`.
    #[must_use]
    pub fn values(&self, lang: Lang, admin_link: &str) -> MessageValues {
        let dates = match (self.arrival, self.departure, lang) {
            (Some(arrival), Some(departure), Lang::Fr) => format!(
                "du {} au {}",
                date_text(arrival, lang),
                date_text(departure, lang)
            ),
            (Some(arrival), Some(departure), Lang::En) => format!(
                "from {} to {}",
                date_text(arrival, lang),
                date_text(departure, lang)
            ),
            (_, _, Lang::Fr) => "non précisées".to_owned(),
            (_, _, Lang::En) => "not given".to_owned(),
        };
        MessageValues {
            texts: BTreeMap::from([
                ("visiteur.nom", self.name.clone()),
                ("visiteur.email", self.email.clone()),
                ("visiteur.dates", dates),
                ("visiteur.message", self.body.clone()),
                ("lien_admin", admin_link.to_owned()),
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

    fn message() -> ContactMessage {
        ContactMessage {
            name: "Léa Martin".to_owned(),
            email: "lea@example.test".to_owned(),
            arrival: Some(date!(2027 - 05 - 03)),
            departure: Some(date!(2027 - 05 - 06)),
            body: "Bonjour,\r\nle gîte a-t-il un lit bébé ?".to_owned(),
            lang: Lang::Fr,
        }
    }

    #[test]
    fn f017_s02_line_breaks_leave_the_name() {
        let cleaned = ContactMessage {
            name: " Léa\r\nBcc: victim\u{0} ".to_owned(),
            ..message()
        }
        .validated()
        .unwrap();
        assert_eq!(cleaned.name, "Léa Bcc: victim");
        assert_eq!(cleaned.body, "Bonjour,\nle gîte a-t-il un lit bébé ?");
    }

    #[test]
    fn f017_s07_every_mistake_is_reported_in_the_language_of_the_page() {
        let errors = ContactMessage {
            name: "Gagnez https://spam.example".to_owned(),
            email: "lea".to_owned(),
            arrival: None,
            body: " \n ".to_owned(),
            ..message()
        }
        .validated()
        .unwrap_err();
        assert_eq!(
            errors,
            vec![
                ContactError::NameLink,
                ContactError::Email,
                ContactError::Dates,
                ContactError::Message
            ]
        );
        assert_eq!(errors[1].text(Lang::En), "invalid email address");
        assert_eq!(errors[1].text(Lang::Fr), "adresse e-mail invalide");
    }

    #[test]
    fn f017_s07_only_names_with_a_link_are_refused() {
        for name in [
            "www.spam.example",
            "Gagnez sur spam.com",
            "spam.com/gagner",
            "http://x",
        ] {
            assert!(has_link(name), "{name}");
        }
        for name in ["J.Dupont", "M. Martin", "Léa Martin Jr.", "J.-P. Durand"] {
            assert!(!has_link(name), "{name}");
        }
    }

    #[test]
    fn values_follow_the_language() {
        let values = message().values(Lang::En, "https://example.test/admin");
        assert_eq!(
            values.texts["visiteur.dates"],
            "from 3 May 2027 to 6 May 2027"
        );
        let none = ContactMessage {
            arrival: None,
            departure: None,
            ..message()
        };
        assert_eq!(
            none.values(Lang::Fr, "").texts["visiteur.dates"],
            "non précisées"
        );
    }
}
