//! Message templates use cases (F007, F016; ADR-0021, ADR-0023): list, edit, restore, version
//! and preview the templates, the owners' own templates, and turn a template into the content
//! of a message.

use std::fmt;
use std::sync::Arc;

use time::OffsetDateTime;

use crate::application::auth::Clock;
use crate::application::health::BoxFuture;
use crate::domain::auth::UserId;
use crate::domain::messaging::{Channel, Content};
use crate::domain::page::{Lang, sanitize_rich_text};
use crate::domain::templates::{
    MessageValues, Moment, Recipient, TemplateDefinition, TemplateError, check, check_definition,
    email_layout, html_to_text, render, variables_of,
};

/// A text of a template as stored, with its default text and the settings of its template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTemplate {
    /// Code of the template ([`TemplateDefinition::code`]).
    pub code: String,
    pub channel: Channel,
    pub lang: Lang,
    /// Empty for an SMS.
    pub subject: String,
    /// Sanitised HTML for an email, plain text for an SMS; empty: not sent.
    pub body: String,
    /// Empty for the owners' own templates.
    pub default_subject: String,
    pub default_body: String,
    /// The template is switched on.
    pub active: bool,
}

/// An earlier text of a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVersion {
    pub id: u64,
    pub subject: String,
    pub body: String,
    pub saved_at: OffsetDateTime,
    /// Email of the owner who replaced it; `None` if the account was deleted.
    pub author: Option<String>,
}

/// Who saves a text, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authored {
    pub author: UserId,
    pub at: OffsetDateTime,
}

/// A version with the text it belongs to: code, channel and language.
pub type LocatedVersion = (String, Channel, Lang, TemplateVersion);

/// Port: templates, their texts and versions in the database.
pub trait TemplateRepository: Send + Sync {
    fn definitions(&self) -> BoxFuture<'_, anyhow::Result<Vec<TemplateDefinition>>>;
    /// Every text, with the active switch of its template.
    fn list(&self) -> BoxFuture<'_, anyhow::Result<Vec<StoredTemplate>>>;
    /// Replaces a text, keeping the previous one as a version; false if there is no such text.
    fn save<'a>(
        &'a self,
        code: &'a str,
        channel: Channel,
        lang: Lang,
        subject: &'a str,
        body: &'a str,
        authored: Authored,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Earlier texts, latest first.
    fn versions<'a>(
        &'a self,
        code: &'a str,
        channel: Channel,
        lang: Lang,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TemplateVersion>>>;
    /// A version of a text: its code, channel, language and content.
    fn version(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<LocatedVersion>>>;
    /// Creates a template of the owners with empty texts in its languages.
    fn create<'a>(
        &'a self,
        definition: &'a TemplateDefinition,
        languages: &'a [Lang],
    ) -> BoxFuture<'a, anyhow::Result<()>>;
    /// Changes the name, moment and switch of a template; false if there is no such template.
    fn update<'a>(
        &'a self,
        definition: &'a TemplateDefinition,
    ) -> BoxFuture<'a, anyhow::Result<bool>>;
    /// Deletes an owners' template with its texts and versions; false if there is none.
    fn delete<'a>(&'a self, code: &'a str) -> BoxFuture<'a, anyhow::Result<bool>>;
}

/// Why a template use case is refused.
#[derive(Debug, thiserror::Error)]
pub enum TemplatesError {
    #[error("modèle invalide")]
    Invalid(Vec<TemplateError>),
    #[error("modèle introuvable")]
    NotFound,
    #[error("les modèles du site ne peuvent pas être supprimés, seulement désactivés")]
    SystemTemplate,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Where the layout of the emails points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub cottage: String,
    pub site_url: String,
}

/// A rendered message, for the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    /// Full email HTML (with the layout); `None` for an SMS.
    pub html: Option<String>,
    pub text: String,
}

/// A template with its texts, for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateView {
    pub definition: TemplateDefinition,
    pub texts: Vec<StoredTemplate>,
}

/// Settings of a template typed by the owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSettings {
    pub name: String,
    pub recipient: Recipient,
    pub moment: Moment,
    pub active: bool,
}

/// The text of `code` and `channel` to use in `lang`, when its template is switched on:
/// French when the text in `lang` is empty; `None` when the French text is empty too (the
/// message is not sent).
#[must_use]
pub fn pick<'a>(
    templates: &'a [StoredTemplate],
    code: &str,
    channel: Channel,
    lang: Lang,
) -> Option<&'a StoredTemplate> {
    let find = |lang: Lang| {
        templates.iter().find(|template| {
            template.code == code
                && template.active
                && template.channel == channel
                && template.lang == lang
                && !template.body.trim().is_empty()
        })
    };
    find(lang).or_else(|| find(Lang::Fr))
}

/// Content of a message from a template and the values of a booking.
///
/// # Errors
///
/// A value missing for a variable of the template.
pub fn content(
    template: &StoredTemplate,
    values: &MessageValues,
    layout: &Layout,
) -> anyhow::Result<Content> {
    Ok(match template.channel {
        Channel::Email => {
            let body = render(&template.body, values, true)?;
            email_content(&render(&template.subject, values, false)?, &body, layout)
        }
        Channel::Sms => Content::Sms {
            text: render(&template.body, values, false)?.trim().to_owned(),
        },
    })
}

/// An email from a subject and a body already rendered (HTML), in the layout.
#[must_use]
pub fn email_content(subject: &str, body: &str, layout: &Layout) -> Content {
    Content::Email {
        subject: subject.replace('\n', " ").trim().to_owned(),
        text: html_to_text(body),
        html: Some(email_layout(&layout.cottage, body, &layout.site_url)),
        attachments: Vec::new(),
        reply_to: None,
    }
}

/// Sanitised email HTML, empty when it has no text.
#[must_use]
pub fn clean_email_body(body: &str) -> String {
    let body = sanitize_rich_text(body);
    if html_to_text(&body).trim().is_empty() {
        String::new()
    } else {
        body
    }
}

/// Template use cases.
#[derive(Clone)]
pub struct TemplatesService {
    templates: Arc<dyn TemplateRepository>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for TemplatesService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TemplatesService").finish_non_exhaustive()
    }
}

/// Random code of an owners' template.
fn new_code() -> String {
    let mut bytes = [0_u8; 6];
    rand::fill(&mut bytes);
    format!("custom-{}", hex::encode(bytes))
}

impl TemplatesService {
    #[must_use]
    pub fn new(templates: Arc<dyn TemplateRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { templates, clock }
    }

    /// Every text.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn list(&self) -> anyhow::Result<Vec<StoredTemplate>> {
        self.templates.list().await
    }

    /// Every template.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn definitions(&self) -> anyhow::Result<Vec<TemplateDefinition>> {
        self.templates.definitions().await
    }

    /// Every template with its texts, the site's first.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn views(&self) -> anyhow::Result<Vec<TemplateView>> {
        let texts = self.templates.list().await?;
        Ok(self
            .templates
            .definitions()
            .await?
            .into_iter()
            .map(|definition| TemplateView {
                texts: texts
                    .iter()
                    .filter(|text| {
                        text.code == definition.code
                            && definition.recipient.languages().contains(&text.lang)
                    })
                    .cloned()
                    .collect(),
                definition,
            })
            .collect())
    }

    async fn definition(&self, code: &str) -> Result<TemplateDefinition, TemplatesError> {
        self.templates
            .definitions()
            .await?
            .into_iter()
            .find(|definition| definition.code == code)
            .ok_or(TemplatesError::NotFound)
    }

    /// The subject and body cleaned (HTML sanitised for an email), or every problem.
    fn cleaned(
        code: &str,
        recipient: Recipient,
        channel: Channel,
        lang: Lang,
        subject: &str,
        body: &str,
    ) -> Result<(String, String), TemplatesError> {
        if !recipient.languages().contains(&lang) {
            return Err(TemplatesError::NotFound);
        }
        let (subject, body) = match channel {
            Channel::Email => (subject.trim().to_owned(), clean_email_body(body)),
            Channel::Sms => (String::new(), body.trim().to_owned()),
        };
        check(&variables_of(code, recipient), channel, &subject, &body)
            .map_err(TemplatesError::Invalid)?;
        Ok((subject, body))
    }

    /// Replaces the text of a template; the previous one is kept as a version.
    ///
    /// # Errors
    ///
    /// Unknown template, unknown variable or forbidden construct, infrastructure.
    pub async fn save(
        &self,
        code: &str,
        channel: Channel,
        lang: Lang,
        subject: &str,
        body: &str,
        author: UserId,
    ) -> Result<(), TemplatesError> {
        let definition = self.definition(code).await?;
        let (subject, body) =
            Self::cleaned(code, definition.recipient, channel, lang, subject, body)?;
        if self
            .templates
            .save(
                code,
                channel,
                lang,
                &subject,
                &body,
                Authored {
                    author,
                    at: self.clock.now(),
                },
            )
            .await?
        {
            Ok(())
        } else {
            Err(TemplatesError::NotFound)
        }
    }

    /// Puts the default text of a site's template back (the current one becomes a version).
    ///
    /// # Errors
    ///
    /// Unknown template, owners' template, infrastructure.
    pub async fn restore(
        &self,
        code: &str,
        channel: Channel,
        lang: Lang,
        author: UserId,
    ) -> Result<(), TemplatesError> {
        let definition = self.definition(code).await?;
        if !definition.system {
            return Err(TemplatesError::NotFound);
        }
        let text = self
            .templates
            .list()
            .await?
            .into_iter()
            .find(|text| text.code == code && text.channel == channel && text.lang == lang)
            .ok_or(TemplatesError::NotFound)?;
        self.templates
            .save(
                code,
                channel,
                lang,
                &text.default_subject,
                &text.default_body,
                Authored {
                    author,
                    at: self.clock.now(),
                },
            )
            .await?;
        Ok(())
    }

    /// Earlier texts of a template, latest first.
    ///
    /// # Errors
    ///
    /// Infrastructure errors.
    pub async fn versions(
        &self,
        code: &str,
        channel: Channel,
        lang: Lang,
    ) -> anyhow::Result<Vec<TemplateVersion>> {
        self.templates.versions(code, channel, lang).await
    }

    /// Goes back to an earlier text (the current one becomes a version).
    ///
    /// # Errors
    ///
    /// Unknown version, infrastructure.
    pub async fn restore_version(&self, id: u64, author: UserId) -> Result<(), TemplatesError> {
        let (code, channel, lang, version) = self
            .templates
            .version(id)
            .await?
            .ok_or(TemplatesError::NotFound)?;
        self.templates
            .save(
                &code,
                channel,
                lang,
                &version.subject,
                &version.body,
                Authored {
                    author,
                    at: self.clock.now(),
                },
            )
            .await?;
        Ok(())
    }

    /// Creates a template of the owners, with empty texts; returns its code.
    ///
    /// # Errors
    ///
    /// Invalid settings, infrastructure.
    pub async fn create(&self, settings: TemplateSettings) -> Result<String, TemplatesError> {
        check_definition(&settings.name, settings.recipient, settings.moment)
            .map_err(TemplatesError::Invalid)?;
        let definition = TemplateDefinition {
            code: new_code(),
            name: settings.name.trim().to_owned(),
            recipient: settings.recipient,
            moment: settings.moment,
            active: settings.active,
            system: false,
        };
        self.templates
            .create(&definition, settings.recipient.languages())
            .await?;
        Ok(definition.code)
    }

    /// Changes the name, moment and switch of a template. The site's templates keep their name,
    /// recipient and kind of moment (only their days, time and switch change).
    ///
    /// # Errors
    ///
    /// Unknown template, invalid settings, infrastructure.
    pub async fn update(
        &self,
        code: &str,
        settings: TemplateSettings,
    ) -> Result<(), TemplatesError> {
        let current = self.definition(code).await?;
        let definition = if current.system {
            let moment = match (current.moment, settings.moment) {
                (Moment::BeforeArrival { .. }, moment @ Moment::BeforeArrival { .. })
                | (Moment::AfterDeparture { .. }, moment @ Moment::AfterDeparture { .. }) => {
                    check_definition(&current.name, current.recipient, moment)
                        .map_err(TemplatesError::Invalid)?;
                    moment
                }
                (moment, _) => moment,
            };
            TemplateDefinition {
                moment,
                active: settings.active,
                ..current
            }
        } else {
            check_definition(&settings.name, current.recipient, settings.moment)
                .map_err(TemplatesError::Invalid)?;
            TemplateDefinition {
                name: settings.name.trim().to_owned(),
                moment: settings.moment,
                active: settings.active,
                ..current
            }
        };
        if self.templates.update(&definition).await? {
            Ok(())
        } else {
            Err(TemplatesError::NotFound)
        }
    }

    /// Deletes a template of the owners (messages already sent stay in the log).
    ///
    /// # Errors
    ///
    /// Unknown template, site's template, infrastructure.
    pub async fn delete(&self, code: &str) -> Result<(), TemplatesError> {
        if self.definition(code).await?.system {
            return Err(TemplatesError::SystemTemplate);
        }
        if self.templates.delete(code).await? {
            Ok(())
        } else {
            Err(TemplatesError::NotFound)
        }
    }

    /// Renders an edited (not yet saved) text with sample values.
    ///
    /// # Errors
    ///
    /// Same refusals as saving.
    pub async fn preview(
        &self,
        code: &str,
        channel: Channel,
        lang: Lang,
        subject: &str,
        body: &str,
        layout: &Layout,
    ) -> Result<Rendered, TemplatesError> {
        let definition = self.definition(code).await?;
        let (subject, body) =
            Self::cleaned(code, definition.recipient, channel, lang, subject, body)?;
        let template = StoredTemplate {
            code: code.to_owned(),
            channel,
            lang,
            subject,
            body,
            default_subject: String::new(),
            default_body: String::new(),
            active: true,
        };
        Ok(
            match content(&template, &sample_values(lang, &layout.site_url), layout)? {
                Content::Email {
                    subject,
                    text,
                    html,
                    ..
                } => Rendered {
                    subject,
                    html,
                    text,
                },
                Content::Sms { text } => Rendered {
                    subject: String::new(),
                    html: None,
                    text,
                },
            },
        )
    }
}

/// Values of an imaginary booking, for the previews.
#[must_use]
pub fn sample_values(lang: Lang, site_url: &str) -> MessageValues {
    let english = lang == Lang::En;
    let pick = |fr: &str, en: &str| if english { en } else { fr }.to_owned();
    let site = site_url.trim_end_matches('/');
    let dates = pick(
        "du 10 juillet 2027 au 14 juillet 2027",
        "from 10 July 2027 to 14 July 2027",
    );
    let texts = [
        ("voyageur.prenom", "Camille".to_owned()),
        ("voyageur.nom", "Exemple".to_owned()),
        ("voyageur.email", "camille@example.test".to_owned()),
        ("voyageur.telephone", "+33600000000".to_owned()),
        (
            "voyageur.message",
            pick("Nous arriverons avec un bébé.", "We will come with a baby."),
        ),
        ("sejour.reference", "LPG-2027-0001".to_owned()),
        ("sejour.arrivee", pick("10 juillet 2027", "10 July 2027")),
        ("sejour.depart", pick("14 juillet 2027", "14 July 2027")),
        ("sejour.nuits", "4".to_owned()),
        ("sejour.voyageurs", "3".to_owned()),
        ("sejour.heure_arrivee", "18:00".to_owned()),
        ("montants.total", pick("520,00 €", "€520.00")),
        ("montants.acompte", pick("260,00 €", "€260.00")),
        (
            "montants.acompte_echeance",
            pick("à la réservation", "at booking"),
        ),
        ("montants.solde", pick("260,00 €", "€260.00")),
        (
            "montants.solde_echeance",
            pick("le 10 juin 2027", "on 10 June 2027"),
        ),
        ("montants.taxe_sejour", pick("12,00 €", "€12.00")),
        ("montants.reste_a_payer", pick("260,00 €", "€260.00")),
        ("montants.remboursement", pick("260,00 €", "€260.00")),
        ("montants.paye", pick("260,00 €", "€260.00")),
        (
            "montants.virement_echeance",
            pick("4 juillet 2027", "4 July 2027"),
        ),
        (
            "sejour.paiement",
            pick(
                "260,00 € reçus, solde de 260,00 € à régler le 10 juin 2027",
                "€260.00 received, balance of €260.00 due on 10 June 2027",
            ),
        ),
        (
            "regles.annulation",
            pick(
                "(Les conditions d'annulation des règles du gîte.)",
                "(The cancellation policy of the house rules.)",
            ),
        ),
        ("regles.heure_arrivee", "16:00".to_owned()),
        ("regles.heure_depart", "10:00".to_owned()),
        ("lien_suivi", format!("{site}/reservation/exemple")),
        ("lien_admin", format!("{site}/admin/reservations/1")),
        (
            "lien_avis",
            pick(
                &format!("{site}/avis/exemple"),
                &format!("{site}/en/review/exemple"),
            ),
        ),
        ("avis.voyageur", "Camille".to_owned()),
        ("avis.sejour", dates.clone()),
        ("avis.note", pick("6,5/10", "6.5/10")),
        ("avis.texte", pick("Très bon séjour.", "A lovely stay.")),
        ("avis.message_prive", pick("(aucun)", "(none)")),
        (
            "avis.alerte",
            "Attention : note basse, sous 7,0/10.".to_owned(),
        ),
        ("avis.motif", pick("données personnelles", "personal data")),
        ("visiteur.nom", "Camille Exemple".to_owned()),
        ("visiteur.email", "camille@example.test".to_owned()),
        ("visiteur.dates", dates),
        (
            "visiteur.message",
            pick(
                "Bonjour,\nle gîte a-t-il un lit bébé ?",
                "Hello,\nis there a baby bed?",
            ),
        ),
    ];
    MessageValues {
        texts: texts.into_iter().collect(),
        payment_html: pick(
            "<p>(Les instructions de paiement des règles du gîte.)</p>",
            "<p>(The payment instructions of the house rules.)</p>",
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::domain::templates::TemplateKind;

    fn template(lang: Lang, channel: Channel, body: &str) -> StoredTemplate {
        StoredTemplate {
            code: "booking_confirmed".to_owned(),
            channel,
            lang,
            subject: "Réservation {{ sejour.reference }}".to_owned(),
            body: body.to_owned(),
            default_subject: String::new(),
            default_body: String::new(),
            active: true,
        }
    }

    #[test]
    fn f007_s13_english_falls_back_to_french_when_empty() {
        let templates = vec![
            template(Lang::Fr, Channel::Sms, "Bonjour"),
            template(Lang::En, Channel::Sms, " "),
            template(Lang::En, Channel::Email, "<p>Hello</p>"),
        ];
        let sms = pick(&templates, "booking_confirmed", Channel::Sms, Lang::En);
        assert_eq!(sms.unwrap().lang, Lang::Fr);
        let email = pick(&templates, "booking_confirmed", Channel::Email, Lang::En);
        assert_eq!(email.unwrap().lang, Lang::En);
        assert!(pick(&templates, "new_booking", Channel::Sms, Lang::Fr).is_none());
    }

    #[test]
    fn f016_s09_switched_off_templates_are_not_picked() {
        let mut off = template(Lang::Fr, Channel::Sms, "Bonjour");
        off.active = false;
        assert!(pick(&[off], "booking_confirmed", Channel::Sms, Lang::Fr).is_none());
    }

    #[test]
    fn emails_get_the_layout_and_a_text_version() {
        let layout = Layout {
            cottage: "La Petite Grange".to_owned(),
            site_url: "https://example.test".to_owned(),
        };
        let content = content(
            &template(
                Lang::Fr,
                Channel::Email,
                "<p>Bonjour <strong>{{ voyageur.prenom }}</strong></p>",
            ),
            &sample_values(Lang::Fr, &layout.site_url),
            &layout,
        )
        .unwrap();
        let Content::Email {
            subject,
            text,
            html,
            ..
        } = content
        else {
            panic!("an email");
        };
        assert_eq!(subject, "Réservation LPG-2027-0001");
        assert_eq!(text, "Bonjour Camille");
        let html = html.unwrap();
        assert!(html.contains("<strong>Camille</strong>"));
        assert!(html.contains("La Petite Grange"));
    }

    #[test]
    fn saving_sanitises_the_html_and_refuses_other_languages() {
        let (_, body) = TemplatesService::cleaned(
            "new_booking",
            Recipient::Owners,
            Channel::Email,
            Lang::Fr,
            "Objet",
            "<p onclick=\"x()\">Hi</p><script>alert(1)</script>",
        )
        .unwrap();
        assert_eq!(body, "<p>Hi</p>");
        assert!(matches!(
            TemplatesService::cleaned(
                "new_booking",
                Recipient::Owners,
                Channel::Email,
                Lang::En,
                "Objet",
                "<p>Hi</p>"
            ),
            Err(TemplatesError::NotFound)
        ));
    }

    #[test]
    fn previews_have_a_sample_of_every_variable() {
        for lang in Lang::ALL {
            let samples = sample_values(lang, "https://example.test");
            let site = TemplateKind::ALL
                .into_iter()
                .flat_map(|kind| variables_of(kind.as_str(), kind.recipient()));
            for variable in Recipient::Owners.variables().into_iter().chain(site) {
                let rendered = render(&format!("{{{{ {} }}}}", variable.name), &samples, false);
                assert!(
                    rendered.is_ok_and(|text| !text.is_empty()),
                    "{}",
                    variable.name
                );
            }
        }
    }

    #[test]
    fn owners_template_codes_are_random() {
        let code = new_code();
        assert!(code.starts_with("custom-"));
        assert_eq!(code.len(), 19);
        assert_ne!(code, new_code());
    }
}
