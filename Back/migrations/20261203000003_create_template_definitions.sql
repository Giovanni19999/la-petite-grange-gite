-- F016: when templates are sent (on an event, before the arrival, after the departure, by hand),
-- owners' own templates and versions of the texts (ADR-0021, ADR-0023). Times are minutes after
-- midnight, Europe/Paris.

CREATE TABLE template_definitions (
    code        VARCHAR(40)       NOT NULL,
    name        VARCHAR(80)       NOT NULL,
    recipient   VARCHAR(10)       NOT NULL,
    moment      VARCHAR(20)       NOT NULL,
    offset_days SMALLINT UNSIGNED NOT NULL DEFAULT 0,
    send_time   SMALLINT UNSIGNED NOT NULL DEFAULT 0,
    active      BOOLEAN           NOT NULL DEFAULT TRUE,
    is_system   BOOLEAN           NOT NULL DEFAULT FALSE,
    position    SMALLINT UNSIGNED NOT NULL DEFAULT 100,
    created_at  DATETIME(3)       NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
    PRIMARY KEY (code),
    CONSTRAINT template_definitions_recipient CHECK (recipient IN ('guest', 'owners')),
    CONSTRAINT template_definitions_moment CHECK (moment IN ('event', 'before_arrival',
                                                             'after_departure', 'manual')),
    CONSTRAINT template_definitions_time CHECK (send_time < 1440 AND offset_days <= 60)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO template_definitions (code, name, recipient, moment, offset_days, send_time, is_system, position) VALUES
    ('booking_confirmed', 'Réservation confirmée', 'guest', 'event', 0, 0, TRUE, 1),
    ('new_booking', 'Nouvelle réservation', 'owners', 'event', 0, 0, TRUE, 2),
    ('deposit_late', 'Acompte non reçu', 'owners', 'event', 0, 0, TRUE, 3),
    ('balance_reminder', 'Rappel de solde', 'guest', 'event', 0, 0, TRUE, 4),
    ('balance_late', 'Solde non reçu', 'owners', 'event', 0, 0, TRUE, 5),
    ('practical_info', 'Infos pratiques', 'guest', 'before_arrival', 2, 600, TRUE, 6),
    ('review_request', 'Demande d''avis', 'guest', 'after_departure', 1, 600, TRUE, 7),
    ('good_stay', 'Bon séjour', 'guest', 'manual', 0, 0, TRUE, 8);

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'practical_info' AS kind, 'email' AS channel, 'fr' AS lang,
           'Votre arrivée le {{ sejour.arrivee }} : infos pratiques' AS subject,
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Nous vous attendons le <strong>{{ sejour.arrivee }}</strong> à partir de {{ regles.heure_arrivee }} (vous avez prévu {{ sejour.heure_arrivee }}).</p><h3>Accès</h3><p>(Adresse, itinéraire, stationnement : à compléter.)</p><h3>Clés</h3><p>(Boîte à clés, code : à compléter.)</p><p>Le départ se fait avant {{ regles.heure_depart }} le {{ sejour.depart }}. Taxe de séjour à régler sur place : {{ montants.taxe_sejour }}.</p><p>À très bientôt !</p>' AS body
    UNION ALL SELECT 'practical_info', 'email', 'en',
           'Your arrival on {{ sejour.arrivee }}: practical information',
           '<p>Hello {{ voyageur.prenom }},</p><p>We are expecting you on <strong>{{ sejour.arrivee }}</strong> from {{ regles.heure_arrivee }} (you planned {{ sejour.heure_arrivee }}).</p><h3>Getting there</h3><p>(Address, directions, parking: to be completed.)</p><h3>Keys</h3><p>(Key box, code: to be completed.)</p><p>Departure is before {{ regles.heure_depart }} on {{ sejour.depart }}. Tourist tax to pay on arrival: {{ montants.taxe_sejour }}.</p><p>See you very soon!</p>'
    UNION ALL SELECT 'practical_info', 'sms', 'fr', '',
           'Bonjour {{ voyageur.prenom }}, nous vous attendons le {{ sejour.arrivee }} à partir de {{ regles.heure_arrivee }}. Infos pratiques envoyées par e-mail.'
    UNION ALL SELECT 'practical_info', 'sms', 'en', '',
           'Hello {{ voyageur.prenom }}, we are expecting you on {{ sejour.arrivee }} from {{ regles.heure_arrivee }}. Practical information sent by email.'
    UNION ALL SELECT 'review_request', 'email', 'fr',
           'Merci pour votre séjour !',
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Merci d''avoir séjourné chez nous. Nous espérons que tout s''est bien passé !</p><p>Si vous avez un instant, votre avis nous aiderait beaucoup : (lien vers la page d''avis, à compléter).</p><p>À bientôt peut-être !</p>'
    UNION ALL SELECT 'review_request', 'email', 'en',
           'Thank you for your stay!',
           '<p>Hello {{ voyageur.prenom }},</p><p>Thank you for staying with us. We hope you enjoyed it!</p><p>If you have a moment, your review would help us a lot: (link to the review page, to be completed).</p><p>Hope to see you again!</p>'
    UNION ALL SELECT 'review_request', 'sms', 'fr', '', ''
    UNION ALL SELECT 'review_request', 'sms', 'en', '', ''
    UNION ALL SELECT 'good_stay', 'email', 'fr',
           'Bon séjour !',
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Nous espérons que vous êtes bien installés. N''hésitez pas à nous contacter si vous avez besoin de quoi que ce soit.</p><p>Bon séjour !</p>'
    UNION ALL SELECT 'good_stay', 'email', 'en',
           'Enjoy your stay!',
           '<p>Hello {{ voyageur.prenom }},</p><p>We hope you have settled in well. Do not hesitate to contact us if you need anything.</p><p>Enjoy your stay!</p>'
    UNION ALL SELECT 'good_stay', 'sms', 'fr', '',
           'Bonjour {{ voyageur.prenom }}, bienvenue ! N''hésitez pas à nous contacter si besoin. Bon séjour !'
    UNION ALL SELECT 'good_stay', 'sms', 'en', '',
           'Hello {{ voyageur.prenom }}, welcome! Do not hesitate to contact us if needed. Enjoy your stay!'
) AS seed;

ALTER TABLE message_templates
    ADD CONSTRAINT message_templates_definition_fk FOREIGN KEY (kind)
        REFERENCES template_definitions (code) ON DELETE CASCADE;

-- Earlier texts of the templates, kept at every save (going back saves the current text too).
CREATE TABLE template_versions (
    id        BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    kind      VARCHAR(40)     NOT NULL,
    channel   VARCHAR(10)     NOT NULL,
    lang      CHAR(2)         NOT NULL,
    subject   VARCHAR(200)    NOT NULL,
    body      MEDIUMTEXT      NOT NULL,
    saved_at  DATETIME(3)     NOT NULL,
    author_id BIGINT UNSIGNED NULL,
    PRIMARY KEY (id),
    KEY template_versions_text (kind, channel, lang, saved_at),
    CONSTRAINT template_versions_definition_fk FOREIGN KEY (kind)
        REFERENCES template_definitions (code) ON DELETE CASCADE,
    CONSTRAINT template_versions_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE SET NULL
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
