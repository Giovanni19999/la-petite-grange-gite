-- F017: messages of the contact form, their emails, the two templates, the "Contact" page.

CREATE TABLE contact_messages (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    name       VARCHAR(80)     NOT NULL,
    email      VARCHAR(254)    NOT NULL,
    -- Wished dates: both or none.
    arrival    DATE            NULL,
    departure  DATE            NULL,
    body       TEXT            NOT NULL,
    lang       CHAR(2)         NOT NULL,
    created_at DATETIME(3)     NOT NULL,
    is_read    BOOLEAN         NOT NULL DEFAULT FALSE,
    PRIMARY KEY (id),
    KEY contact_messages_created (created_at),
    CONSTRAINT contact_messages_lang CHECK (lang IN ('fr', 'en')),
    CONSTRAINT contact_messages_dates CHECK (
        (arrival IS NULL AND departure IS NULL)
        OR (arrival IS NOT NULL AND departure IS NOT NULL AND departure > arrival))
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

CREATE TABLE contact_settings (
    id               TINYINT UNSIGNED NOT NULL,
    -- Messages are deleted after this many months (GDPR).
    retention_months TINYINT UNSIGNED NOT NULL DEFAULT 12,
    PRIMARY KEY (id),
    CONSTRAINT contact_settings_single CHECK (id = 1),
    CONSTRAINT contact_settings_retention CHECK (retention_months BETWEEN 1 AND 36)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO contact_settings (id) VALUES (1);

-- Messages per IP address, for the rate limit; old lines are deleted as they go.
CREATE TABLE contact_attempts (
    id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    ip VARCHAR(45)     NOT NULL,
    at DATETIME(3)     NOT NULL,
    PRIMARY KEY (id),
    KEY contact_attempts_ip (ip, at)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

ALTER TABLE outgoing_messages
    -- Reply address of this email, instead of the one of the settings.
    ADD COLUMN reply_to           VARCHAR(254)    NULL,
    -- The emails of a contact message are deleted with it (retention).
    ADD COLUMN contact_message_id BIGINT UNSIGNED NULL,
    ADD KEY outgoing_messages_contact (contact_message_id),
    ADD CONSTRAINT outgoing_messages_contact_fk FOREIGN KEY (contact_message_id)
        REFERENCES contact_messages (id) ON DELETE CASCADE;

INSERT INTO template_definitions (code, name, recipient, moment, offset_days, send_time, is_system, position) VALUES
    ('contact_received', 'Accusé de réception (contact)', 'guest', 'event', 0, 0, TRUE, 9),
    ('contact_message', 'Nouveau message de contact', 'owners', 'event', 0, 0, TRUE, 10);

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'contact_received' AS kind, 'email' AS channel, 'fr' AS lang,
           'Nous avons bien reçu votre message' AS subject,
           '<p>Bonjour {{ visiteur.nom }},</p><p>Merci pour votre message, nous vous répondrons dès que possible.</p><p>Dates souhaitées : {{ visiteur.dates }}.</p><p>À bientôt !</p>' AS body
    UNION ALL SELECT 'contact_received', 'email', 'en',
           'We have received your message',
           '<p>Hello {{ visiteur.nom }},</p><p>Thank you for your message, we will answer as soon as possible.</p><p>Wished dates: {{ visiteur.dates }}.</p><p>See you soon!</p>'
    UNION ALL SELECT 'contact_message', 'email', 'fr',
           'Message de {{ visiteur.nom }}',
           '<p><strong>{{ visiteur.nom }}</strong> ({{ visiteur.email }}) vous a écrit depuis le site.</p><p>Dates souhaitées : {{ visiteur.dates }}.</p><p>{{ visiteur.message }}</p><p>Répondez directement à cet e-mail : votre réponse ira au visiteur.</p><p>Tous les messages reçus : {{ lien_admin }}</p>'
    UNION ALL SELECT 'contact_message', 'sms', 'fr', '', ''
) AS seed;

-- The "Contact" page, published in the menu, unless a page already uses its address.
CREATE TEMPORARY TABLE contact_page (
    content LONGTEXT NOT NULL
) DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO contact_page (content)
SELECT '{"settings":{"slug":{"fr":"contact","en":"contact"},"title":{"fr":"Contact","en":"Contact"},"meta_description":{"fr":"Une question sur le gîte ? Écrivez aux propriétaires.","en":"A question about the cottage? Write to the owners."},"in_menu":true,"menu_order":4},"blocks":[{"id":"intro","type":"text","body":{"fr":"<p>Une question sur le gîte, vos dates ou la région ? Écrivez-nous, nous vous répondons par e-mail.</p>","en":"<p>A question about the cottage, your dates or the area? Write to us, we answer by email.</p>"},"width":"narrow","align":"left","spacing":"small"},{"id":"contact","type":"contact","spacing":"small"}]}'
FROM DUAL
WHERE NOT EXISTS (
    SELECT 1 FROM pages
    WHERE published_slug_fr = 'contact' OR published_slug_en = 'contact'
       OR JSON_UNQUOTE(JSON_EXTRACT(draft, '$.settings.slug.fr')) = 'contact'
       OR JSON_UNQUOTE(JSON_EXTRACT(draft, '$.settings.slug.en')) = 'contact'
);

INSERT INTO pages (is_home, draft, draft_version, published, published_at, published_slug_fr, published_slug_en)
SELECT FALSE, content, 1, content, CURRENT_TIMESTAMP(3), 'contact', 'contact' FROM contact_page;

INSERT INTO page_versions (page_id, number, content, published_at, author_id)
SELECT p.id, 1, p.published, p.published_at, NULL
FROM pages p
WHERE p.published_slug_fr = 'contact' AND EXISTS (SELECT 1 FROM contact_page);

DROP TEMPORARY TABLE contact_page;
