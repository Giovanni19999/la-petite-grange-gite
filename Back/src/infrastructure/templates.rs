//! Message templates in `MariaDB` (F007, F016; ADR-0021, ADR-0023): their definitions, texts
//! and versions.

use anyhow::Context;
use sqlx::{FromRow, MySqlPool};
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::application::health::BoxFuture;
use crate::application::templates::{
    Authored, LocatedVersion, StoredTemplate, TemplateRepository, TemplateVersion,
};
use crate::domain::messaging::Channel;
use crate::domain::page::Lang;
use crate::domain::templates::{Moment, Recipient, TemplateDefinition};

fn to_db(value: OffsetDateTime) -> PrimitiveDateTime {
    let utc = value.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time())
}

fn lang_code(lang: Lang) -> &'static str {
    match lang {
        Lang::Fr => "fr",
        Lang::En => "en",
    }
}

fn parse_lang(code: &str) -> anyhow::Result<Lang> {
    match code {
        "fr" => Ok(Lang::Fr),
        "en" => Ok(Lang::En),
        other => anyhow::bail!("unknown language stored: {other}"),
    }
}

/// Templates in `MariaDB`.
#[derive(Debug, Clone)]
pub struct MariaDbTemplates {
    pool: MySqlPool,
}

impl MariaDbTemplates {
    #[must_use]
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct DefinitionRow {
    code: String,
    name: String,
    recipient: String,
    moment: String,
    offset_days: u16,
    send_time: u16,
    active: bool,
    is_system: bool,
}

#[derive(FromRow)]
struct TextRow {
    kind: String,
    channel: String,
    lang: String,
    subject: String,
    body: String,
    default_subject: String,
    default_body: String,
    active: bool,
}

#[derive(FromRow)]
struct VersionRow {
    id: u64,
    kind: String,
    channel: String,
    lang: String,
    subject: String,
    body: String,
    saved_at: PrimitiveDateTime,
    author: Option<String>,
}

impl VersionRow {
    fn version(self) -> anyhow::Result<LocatedVersion> {
        Ok((
            self.kind,
            Channel::parse(&self.channel).context("unknown template channel stored")?,
            parse_lang(&self.lang)?,
            TemplateVersion {
                id: self.id,
                subject: self.subject,
                body: self.body,
                saved_at: self.saved_at.assume_utc(),
                author: self.author,
            },
        ))
    }
}

impl TemplateRepository for MariaDbTemplates {
    fn definitions(&self) -> BoxFuture<'_, anyhow::Result<Vec<TemplateDefinition>>> {
        Box::pin(async move {
            let rows: Vec<DefinitionRow> = sqlx::query_as(
                "SELECT code, name, recipient, moment, offset_days, send_time, active, is_system \
                 FROM template_definitions ORDER BY is_system DESC, position, created_at, code",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the templates")?;
            rows.into_iter()
                .map(|row| {
                    Ok(TemplateDefinition {
                        recipient: Recipient::parse(&row.recipient)
                            .context("unknown template recipient stored")?,
                        moment: Moment::from_parts(&row.moment, row.offset_days, row.send_time)
                            .context("unknown template moment stored")?,
                        code: row.code,
                        name: row.name,
                        active: row.active,
                        system: row.is_system,
                    })
                })
                .collect()
        })
    }

    fn list(&self) -> BoxFuture<'_, anyhow::Result<Vec<StoredTemplate>>> {
        Box::pin(async move {
            let rows: Vec<TextRow> = sqlx::query_as(
                "SELECT t.kind, t.channel, t.lang, t.subject, t.body, t.default_subject, \
                 t.default_body, d.active FROM message_templates t \
                 JOIN template_definitions d ON d.code = t.kind ORDER BY t.kind, t.channel, t.lang",
            )
            .fetch_all(&self.pool)
            .await
            .context("cannot read the message templates")?;
            rows.into_iter()
                .map(|row| {
                    Ok(StoredTemplate {
                        channel: Channel::parse(&row.channel)
                            .context("unknown template channel stored")?,
                        lang: parse_lang(&row.lang)?,
                        code: row.kind,
                        subject: row.subject,
                        body: row.body,
                        default_subject: row.default_subject,
                        default_body: row.default_body,
                        active: row.active,
                    })
                })
                .collect()
        })
    }

    fn save<'a>(
        &'a self,
        code: &'a str,
        channel: Channel,
        lang: Lang,
        subject: &'a str,
        body: &'a str,
        authored: Authored,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        let Authored { author, at } = authored;
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            let current: Option<(String, String)> = sqlx::query_as(
                "SELECT subject, body FROM message_templates \
                 WHERE kind = ? AND channel = ? AND lang = ? FOR UPDATE",
            )
            .bind(code)
            .bind(channel.as_str())
            .bind(lang_code(lang))
            .fetch_optional(&mut *tx)
            .await
            .context("cannot read the message template")?;
            let Some((old_subject, old_body)) = current else {
                return Ok(false);
            };
            if old_subject == subject && old_body == body {
                return Ok(true);
            }
            sqlx::query(
                "INSERT INTO template_versions \
                 (kind, channel, lang, subject, body, saved_at, author_id) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(code)
            .bind(channel.as_str())
            .bind(lang_code(lang))
            .bind(&old_subject)
            .bind(&old_body)
            .bind(to_db(at))
            .bind(author.0)
            .execute(&mut *tx)
            .await
            .context("cannot keep the previous text")?;
            sqlx::query(
                "UPDATE message_templates SET subject = ?, body = ? \
                 WHERE kind = ? AND channel = ? AND lang = ?",
            )
            .bind(subject)
            .bind(body)
            .bind(code)
            .bind(channel.as_str())
            .bind(lang_code(lang))
            .execute(&mut *tx)
            .await
            .context("cannot save the message template")?;
            tx.commit().await.context("cannot commit the template")?;
            Ok(true)
        })
    }

    fn versions<'a>(
        &'a self,
        code: &'a str,
        channel: Channel,
        lang: Lang,
    ) -> BoxFuture<'a, anyhow::Result<Vec<TemplateVersion>>> {
        Box::pin(async move {
            let rows: Vec<VersionRow> = sqlx::query_as(
                "SELECT v.id, v.kind, v.channel, v.lang, v.subject, v.body, v.saved_at, \
                 u.email AS author FROM template_versions v \
                 LEFT JOIN users u ON u.id = v.author_id \
                 WHERE v.kind = ? AND v.channel = ? AND v.lang = ? \
                 ORDER BY v.saved_at DESC, v.id DESC LIMIT 50",
            )
            .bind(code)
            .bind(channel.as_str())
            .bind(lang_code(lang))
            .fetch_all(&self.pool)
            .await
            .context("cannot read the template versions")?;
            rows.into_iter()
                .map(|row| row.version().map(|(_, _, _, version)| version))
                .collect()
        })
    }

    fn version(&self, id: u64) -> BoxFuture<'_, anyhow::Result<Option<LocatedVersion>>> {
        Box::pin(async move {
            let row: Option<VersionRow> = sqlx::query_as(
                "SELECT v.id, v.kind, v.channel, v.lang, v.subject, v.body, v.saved_at, \
                 u.email AS author FROM template_versions v \
                 LEFT JOIN users u ON u.id = v.author_id WHERE v.id = ?",
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .context("cannot read the template version")?;
            row.map(VersionRow::version).transpose()
        })
    }

    fn create<'a>(
        &'a self,
        definition: &'a TemplateDefinition,
        languages: &'a [Lang],
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let (days, minutes) = definition.moment.parts();
            let mut tx = self
                .pool
                .begin()
                .await
                .context("cannot start a transaction")?;
            sqlx::query(
                "INSERT INTO template_definitions \
                 (code, name, recipient, moment, offset_days, send_time, active, is_system) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, FALSE)",
            )
            .bind(&definition.code)
            .bind(&definition.name)
            .bind(definition.recipient.as_str())
            .bind(definition.moment.kind())
            .bind(days)
            .bind(minutes)
            .bind(definition.active)
            .execute(&mut *tx)
            .await
            .context("cannot create the template")?;
            for channel in [Channel::Email, Channel::Sms] {
                for lang in languages {
                    sqlx::query(
                        "INSERT INTO message_templates \
                         (kind, channel, lang, subject, body, default_subject, default_body) \
                         VALUES (?, ?, ?, '', '', '', '')",
                    )
                    .bind(&definition.code)
                    .bind(channel.as_str())
                    .bind(lang_code(*lang))
                    .execute(&mut *tx)
                    .await
                    .context("cannot create the template texts")?;
                }
            }
            tx.commit().await.context("cannot commit the template")?;
            Ok(())
        })
    }

    fn update<'a>(
        &'a self,
        definition: &'a TemplateDefinition,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let (days, minutes) = definition.moment.parts();
            let result = sqlx::query(
                "UPDATE template_definitions SET name = ?, moment = ?, offset_days = ?, \
                 send_time = ?, active = ? WHERE code = ?",
            )
            .bind(&definition.name)
            .bind(definition.moment.kind())
            .bind(days)
            .bind(minutes)
            .bind(definition.active)
            .bind(&definition.code)
            .execute(&self.pool)
            .await
            .context("cannot change the template")?;
            let found: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM template_definitions WHERE code = ?")
                    .bind(&definition.code)
                    .fetch_one(&self.pool)
                    .await
                    .context("cannot read the template")?;
            Ok(result.rows_affected() == 1 || found == 1)
        })
    }

    fn delete<'a>(&'a self, code: &'a str) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let result = sqlx::query(
                "DELETE FROM template_definitions WHERE code = ? AND is_system = FALSE",
            )
            .bind(code)
            .execute(&self.pool)
            .await
            .context("cannot delete the template")?;
            Ok(result.rows_affected() == 1)
        })
    }
}
