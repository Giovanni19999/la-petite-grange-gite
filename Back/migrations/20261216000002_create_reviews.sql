-- F015: reviews of every source, criteria, owner replies, ratings of the platforms, templates.
-- Scores are in hundredths of a point on their own scale (4.6/5 = 460 on 5).

CREATE TABLE review_criteria (
    id       BIGINT UNSIGNED  NOT NULL AUTO_INCREMENT,
    label_fr VARCHAR(80)      NOT NULL,
    label_en VARCHAR(80)      NOT NULL,
    -- Counts in the overall score; otherwise private, for the owners only.
    counts   BOOLEAN          NOT NULL,
    active   BOOLEAN          NOT NULL,
    position TINYINT UNSIGNED NOT NULL,
    PRIMARY KEY (id)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO review_criteria (label_fr, label_en, counts, active, position) VALUES
    ('Propreté', 'Cleanliness', TRUE, TRUE, 1),
    ('Confort', 'Comfort', TRUE, TRUE, 2),
    ('Accueil', 'Welcome', TRUE, TRUE, 3),
    ('Emplacement', 'Location', TRUE, TRUE, 4),
    ('Rapport qualité/prix', 'Value for money', TRUE, TRUE, 5),
    ('Literie', 'Bedding', FALSE, TRUE, 6);

CREATE TABLE review_settings (
    id              TINYINT UNSIGNED NOT NULL,
    -- Tenths of a point out of 10: the owners are warned under this overall score.
    alert_under     TINYINT UNSIGNED NOT NULL DEFAULT 70,
    -- Days a review waits before the owners are reminded, once.
    reminder_days   TINYINT UNSIGNED NOT NULL DEFAULT 3,
    -- Show the text of the Airbnb, Booking and Google reviews on the site.
    platform_texts  BOOLEAN          NOT NULL DEFAULT FALSE,
    transparency_fr TEXT             NOT NULL,
    transparency_en TEXT             NOT NULL,
    rules_fr        TEXT             NOT NULL,
    rules_en        TEXT             NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT review_settings_single CHECK (id = 1),
    CONSTRAINT review_settings_alert CHECK (alert_under <= 100),
    CONSTRAINT review_settings_reminder CHECK (reminder_days BETWEEN 1 AND 60)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO review_settings (id, transparency_fr, transparency_en, rules_fr, rules_en) VALUES (
    1,
    'Les avis affichés sont choisis par les propriétaires, du plus récent au plus ancien. Les avis « Site » viennent de voyageurs ayant réellement séjourné après une réservation directe ; les autres ont été publiés sur Airbnb, Booking ou Google et sont recopiés par les propriétaires, sans autre vérification. Le texte des avis n''est jamais modifié.',
    'The reviews shown are chosen by the owners, most recent first. The "Site" reviews come from guests who really stayed after a direct booking; the others were published on Airbnb, Booking or Google and are copied by the owners, without any further check. The text of a review is never edited.',
    'Chaque avis est lu par les propriétaires avant d''être publié. Un avis peut être refusé s''il contient des injures, des données personnelles ou des propos sans rapport avec le séjour ; son auteur en reçoit la raison par e-mail.',
    'Each review is read by the owners before it is published. A review can be refused if it contains insults, personal data or anything unrelated to the stay; its author receives the reason by email.'
);

CREATE TABLE reviews (
    id              BIGINT UNSIGNED   NOT NULL AUTO_INCREMENT,
    source          VARCHAR(10)       NOT NULL,
    -- Direct stay of a site review: one review per booking.
    booking_id      BIGINT UNSIGNED   NULL,
    first_name      VARCHAR(100)      NOT NULL,
    stayed_on       DATE              NOT NULL,
    written_on      DATE              NOT NULL,
    score           SMALLINT UNSIGNED NOT NULL,
    scale           TINYINT UNSIGNED  NOT NULL,
    -- Labels, scores and "counts" of the criteria when the review was written.
    criteria        JSON              NOT NULL,
    body            TEXT              NOT NULL,
    private_body    TEXT              NOT NULL,
    lang            CHAR(2)           NOT NULL,
    consent         BOOLEAN           NOT NULL DEFAULT FALSE,
    status          VARCHAR(10)       NOT NULL DEFAULT 'waiting',
    refusal_reason  VARCHAR(500)      NULL,
    moderated_at    DATETIME(3)       NULL,
    moderated_by    BIGINT UNSIGNED   NULL,
    shown           BOOLEAN           NOT NULL DEFAULT FALSE,
    reply           TEXT              NULL,
    replied_at      DATETIME(3)       NULL,
    created_at      DATETIME(3)       NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT reviews_booking_unique UNIQUE (booking_id),
    KEY reviews_written (written_on),
    CONSTRAINT reviews_booking_fk FOREIGN KEY (booking_id) REFERENCES bookings (id) ON DELETE SET NULL,
    CONSTRAINT reviews_moderator_fk FOREIGN KEY (moderated_by) REFERENCES users (id) ON DELETE SET NULL,
    CONSTRAINT reviews_source CHECK (source IN ('site', 'airbnb', 'booking', 'google')),
    CONSTRAINT reviews_status CHECK (status IN ('waiting', 'approved', 'refused')),
    CONSTRAINT reviews_lang CHECK (lang IN ('fr', 'en')),
    CONSTRAINT reviews_score CHECK (score > 0 AND score <= scale * 100),
    -- Never public before the moderation, nor without the consent of a guest of the site.
    CONSTRAINT reviews_shown CHECK (shown = FALSE
        OR (status = 'approved' AND (source <> 'site' OR consent = TRUE)))
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Earlier texts of the owners' replies.
CREATE TABLE review_reply_versions (
    id        BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    review_id BIGINT UNSIGNED NOT NULL,
    body      TEXT            NOT NULL,
    saved_at  DATETIME(3)     NOT NULL,
    author_id BIGINT UNSIGNED NULL,
    PRIMARY KEY (id),
    KEY review_reply_versions_review (review_id, saved_at),
    CONSTRAINT review_reply_versions_review_fk FOREIGN KEY (review_id) REFERENCES reviews (id) ON DELETE CASCADE,
    CONSTRAINT review_reply_versions_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE SET NULL
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Overall score and number of reviews shown on the listings, typed by the owners.
CREATE TABLE platform_ratings (
    source       VARCHAR(10)       NOT NULL,
    score        SMALLINT UNSIGNED NOT NULL,
    scale        TINYINT UNSIGNED  NOT NULL,
    review_count INT UNSIGNED      NOT NULL,
    url          VARCHAR(500)      NOT NULL,
    updated_at   DATETIME(3)       NOT NULL,
    PRIMARY KEY (source),
    CONSTRAINT platform_ratings_source CHECK (source IN ('airbnb', 'booking', 'google')),
    CONSTRAINT platform_ratings_score CHECK (score > 0 AND score <= scale * 100)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- The emails of a review are deleted with it.
ALTER TABLE outgoing_messages
    ADD COLUMN review_id BIGINT UNSIGNED NULL,
    ADD KEY outgoing_messages_review (review_id),
    ADD CONSTRAINT outgoing_messages_review_fk FOREIGN KEY (review_id)
        REFERENCES reviews (id) ON DELETE CASCADE;

INSERT INTO template_definitions (code, name, recipient, moment, offset_days, send_time, is_system, position) VALUES
    ('new_review', 'Nouvel avis', 'owners', 'event', 0, 0, TRUE, 11),
    ('review_waiting', 'Avis à modérer', 'owners', 'event', 0, 0, TRUE, 12),
    ('review_refused', 'Avis refusé', 'guest', 'event', 0, 0, TRUE, 13);

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'new_review' AS kind, 'email' AS channel, 'fr' AS lang,
           'Nouvel avis de {{ avis.voyageur }} : {{ avis.note }}' AS subject,
           '<p><strong>{{ avis.voyageur }}</strong> a donné son avis sur son séjour {{ avis.sejour }} : <strong>{{ avis.note }}</strong>.</p><p>{{ avis.alerte }}</p><p>{{ avis.texte }}</p><p>Message privé : {{ avis.message_prive }}</p><p>Il attend votre validation : {{ lien_admin }}</p>' AS body
    UNION ALL SELECT 'new_review', 'sms', 'fr', '', ''
    UNION ALL SELECT 'review_waiting', 'email', 'fr',
           'Un avis attend votre validation',
           '<p>L''avis de <strong>{{ avis.voyageur }}</strong> (séjour {{ avis.sejour }}, {{ avis.note }}) attend toujours votre validation.</p><p>Le valider ou le refuser : {{ lien_admin }}</p>'
    UNION ALL SELECT 'review_waiting', 'sms', 'fr', '', ''
    UNION ALL SELECT 'review_refused', 'email', 'fr',
           'Votre avis n''a pas été publié',
           '<p>Bonjour {{ avis.voyageur }},</p><p>Merci d''avoir pris le temps de donner votre avis sur votre séjour {{ avis.sejour }}. Nous ne pouvons pas le publier pour la raison suivante :</p><p>{{ avis.motif }}</p><p>Vous pouvez nous écrire pour en parler.</p>'
    UNION ALL SELECT 'review_refused', 'email', 'en',
           'Your review has not been published',
           '<p>Hello {{ avis.voyageur }},</p><p>Thank you for taking the time to review your stay {{ avis.sejour }}. We cannot publish it for the following reason:</p><p>{{ avis.motif }}</p><p>You can write to us about it.</p>'
) AS seed;

-- The "Demande d'avis" template now has its link, unless the owners already wrote another text.
UPDATE message_templates
SET body = REPLACE(REPLACE(body, '(lien vers la page d''avis, à compléter)', '{{ lien_avis }}'),
                   '(link to the review page, to be completed)', '{{ lien_avis }}'),
    default_body = REPLACE(REPLACE(default_body, '(lien vers la page d''avis, à compléter)', '{{ lien_avis }}'),
                           '(link to the review page, to be completed)', '{{ lien_avis }}')
WHERE kind = 'review_request';
