-- F027 (online payment, ADR-0024) and F009 (last minute): payment rules, bookings waiting for
-- a card payment or a transfer, payment pages opened at the provider, message templates.

ALTER TABLE booking_rules
    -- With online payment, paying offline may still be chosen (never last minute).
    ADD COLUMN offline_deposit      BOOLEAN           NOT NULL DEFAULT TRUE,
    -- The dates are held this long while the guest pays; the provider accepts 30 at least.
    ADD COLUMN payment_hold_minutes SMALLINT UNSIGNED NOT NULL DEFAULT 30,
    ADD COLUMN last_minute_transfer BOOLEAN           NOT NULL DEFAULT TRUE,
    ADD COLUMN transfer_days        SMALLINT UNSIGNED NOT NULL DEFAULT 3,
    ADD CONSTRAINT booking_rules_payment_hold CHECK (payment_hold_minutes BETWEEN 30 AND 1440),
    ADD CONSTRAINT booking_rules_transfer_days CHECK (transfer_days BETWEEN 1 AND 30);

ALTER TABLE bookings
    DROP CONSTRAINT bookings_status,
    ADD CONSTRAINT bookings_status CHECK (status IN ('en_paiement', 'paiement_abandonne', 'attente_virement',
                                                     'confirmee', 'acompte_recu', 'soldee', 'annulee')),
    -- Until when the dates are held for a card payment.
    ADD COLUMN hold_until             DATETIME(3) NULL,
    -- Deadline of a last-minute transfer, then when the guest and the owners were told.
    ADD COLUMN transfer_due           DATE        NULL,
    ADD COLUMN transfer_reminded_at   DATETIME(3) NULL,
    ADD COLUMN transfer_alert_sent_at DATETIME(3) NULL;

-- Payment pages opened at the provider. 'open': may still be paid; 'paid': recorded on the
-- booking; 'closed': never paid; 'to_refund': paid too late, 'returned': then refunded.
CREATE TABLE online_payments (
    id          BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    booking_id  BIGINT UNSIGNED NOT NULL,
    session_id  VARCHAR(255)    NOT NULL,
    url         TEXT            NOT NULL,
    amount      BIGINT UNSIGNED NOT NULL,
    status      VARCHAR(10)     NOT NULL,
    -- Reference of the payment at the provider, once paid; needed to refund it.
    payment_ref VARCHAR(255)    NULL,
    refunded    BIGINT UNSIGNED NOT NULL DEFAULT 0,
    expires_at  DATETIME(3)     NOT NULL,
    created_at  DATETIME(3)     NOT NULL,
    settled_at  DATETIME(3)     NULL,
    PRIMARY KEY (id),
    CONSTRAINT online_payments_session_unique UNIQUE (session_id),
    KEY online_payments_booking (booking_id),
    KEY online_payments_status (status),
    CONSTRAINT online_payments_booking_fk FOREIGN KEY (booking_id) REFERENCES bookings (id) ON DELETE CASCADE,
    CONSTRAINT online_payments_status CHECK (status IN ('open', 'paid', 'closed', 'to_refund', 'returned')),
    CONSTRAINT online_payments_amounts CHECK (amount > 0 AND refunded <= amount)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO template_definitions (code, name, recipient, moment, offset_days, send_time, is_system, position) VALUES
    ('booking_paid', 'Réservation payée', 'guest', 'event', 0, 0, TRUE, 14),
    ('transfer_waiting', 'Dernière minute : virement attendu', 'guest', 'event', 0, 0, TRUE, 15),
    ('transfer_reminder', 'Dernière minute : rappel du virement', 'guest', 'event', 0, 0, TRUE, 16),
    ('transfer_late', 'Dernière minute : virement non reçu', 'owners', 'event', 0, 0, TRUE, 17),
    ('payment_thanks', 'Paiement par carte reçu', 'guest', 'event', 0, 0, TRUE, 18),
    ('online_payment', 'Paiement en ligne reçu', 'owners', 'event', 0, 0, TRUE, 19);

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'booking_paid' AS kind, 'email' AS channel, 'fr' AS lang,
           'Votre réservation {{ sejour.reference }} est confirmée' AS subject,
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Nous avons bien reçu votre paiement, merci ! Votre séjour du <strong>{{ sejour.arrivee }}</strong> au <strong>{{ sejour.depart }}</strong> ({{ sejour.nuits }} nuits, {{ sejour.voyageurs }} voyageurs) est confirmé.</p><p>Prix du séjour : {{ montants.total }}. Paiement : {{ sejour.paiement }}. Taxe de séjour à régler sur place : {{ montants.taxe_sejour }}.</p><p>Arrivée à partir de {{ regles.heure_arrivee }} (vous avez prévu {{ sejour.heure_arrivee }}), départ avant {{ regles.heure_depart }}.</p><p>{{ regles.annulation }}</p><p>Suivez votre réservation et réglez la suite : {{ lien_suivi }}</p><p>À bientôt !</p>' AS body
    UNION ALL SELECT 'booking_paid', 'email', 'en',
           'Your booking {{ sejour.reference }} is confirmed',
           '<p>Hello {{ voyageur.prenom }},</p><p>We have received your payment, thank you! Your stay from <strong>{{ sejour.arrivee }}</strong> to <strong>{{ sejour.depart }}</strong> ({{ sejour.nuits }} nights, {{ sejour.voyageurs }} guests) is confirmed.</p><p>Price of the stay: {{ montants.total }}. Payment: {{ sejour.paiement }}. Tourist tax to pay on arrival: {{ montants.taxe_sejour }}.</p><p>Arrival from {{ regles.heure_arrivee }} (you planned {{ sejour.heure_arrivee }}), departure before {{ regles.heure_depart }}.</p><p>{{ regles.annulation }}</p><p>Follow your booking and any further payment: {{ lien_suivi }}</p><p>See you soon!</p>'
    UNION ALL SELECT 'booking_paid', 'sms', 'fr', '',
           'Paiement reçu, réservation {{ sejour.reference }} confirmée du {{ sejour.arrivee }} au {{ sejour.depart }}. Détails envoyés par e-mail.'
    UNION ALL SELECT 'booking_paid', 'sms', 'en', '',
           'Payment received, booking {{ sejour.reference }} confirmed from {{ sejour.arrivee }} to {{ sejour.depart }}. Details sent by email.'

    UNION ALL SELECT 'transfer_waiting', 'email', 'fr',
           'Votre réservation {{ sejour.reference }} : virement attendu au plus tard le {{ montants.virement_echeance }}',
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Merci pour votre réservation ! Les dates du <strong>{{ sejour.arrivee }}</strong> au <strong>{{ sejour.depart }}</strong> ({{ sejour.nuits }} nuits, {{ sejour.voyageurs }} voyageurs) sont gardées pour vous.</p><p>Votre arrivée est proche : le prix du séjour, <strong>{{ montants.reste_a_payer }}</strong>, doit nous parvenir par virement au plus tard le <strong>{{ montants.virement_echeance }}</strong>. Indiquez la référence <strong>{{ sejour.reference }}</strong>.</p><h3>Comment payer</h3>{{ regles.paiement }}<p>Taxe de séjour à régler sur place : {{ montants.taxe_sejour }}.</p><p>{{ regles.annulation }}</p><p>Suivez votre réservation : {{ lien_suivi }}</p>'
    UNION ALL SELECT 'transfer_waiting', 'email', 'en',
           'Your booking {{ sejour.reference }}: bank transfer expected by {{ montants.virement_echeance }}',
           '<p>Hello {{ voyageur.prenom }},</p><p>Thank you for your booking! The dates from <strong>{{ sejour.arrivee }}</strong> to <strong>{{ sejour.depart }}</strong> ({{ sejour.nuits }} nights, {{ sejour.voyageurs }} guests) are kept for you.</p><p>Your arrival is close: the price of the stay, <strong>{{ montants.reste_a_payer }}</strong>, must reach us by bank transfer by <strong>{{ montants.virement_echeance }}</strong>. Please quote the reference <strong>{{ sejour.reference }}</strong>.</p><h3>How to pay</h3>{{ regles.paiement }}<p>Tourist tax to pay on arrival: {{ montants.taxe_sejour }}.</p><p>{{ regles.annulation }}</p><p>Follow your booking: {{ lien_suivi }}</p>'
    UNION ALL SELECT 'transfer_waiting', 'sms', 'fr', '',
           'Réservation {{ sejour.reference }} : virement de {{ montants.reste_a_payer }} attendu au plus tard le {{ montants.virement_echeance }}. Détails envoyés par e-mail.'
    UNION ALL SELECT 'transfer_waiting', 'sms', 'en', '',
           'Booking {{ sejour.reference }}: bank transfer of {{ montants.reste_a_payer }} expected by {{ montants.virement_echeance }}. Details sent by email.'

    UNION ALL SELECT 'transfer_reminder', 'email', 'fr',
           'Rappel : virement de votre réservation {{ sejour.reference }}',
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Nous n''avons pas encore noté votre virement de <strong>{{ montants.reste_a_payer }}</strong> pour le séjour du {{ sejour.arrivee }} au {{ sejour.depart }}. Il est attendu au plus tard le <strong>{{ montants.virement_echeance }}</strong>, avec la référence {{ sejour.reference }}.</p><p>S''il est déjà parti, ne tenez pas compte de ce message.</p>{{ regles.paiement }}<p>Votre réservation : {{ lien_suivi }}</p>'
    UNION ALL SELECT 'transfer_reminder', 'email', 'en',
           'Reminder: bank transfer for your booking {{ sejour.reference }}',
           '<p>Hello {{ voyageur.prenom }},</p><p>We have not recorded your bank transfer of <strong>{{ montants.reste_a_payer }}</strong> yet for the stay from {{ sejour.arrivee }} to {{ sejour.depart }}. It is expected by <strong>{{ montants.virement_echeance }}</strong>, with the reference {{ sejour.reference }}.</p><p>If it is already on its way, please ignore this message.</p>{{ regles.paiement }}<p>Your booking: {{ lien_suivi }}</p>'
    UNION ALL SELECT 'transfer_reminder', 'sms', 'fr', '',
           'Rappel : virement de {{ montants.reste_a_payer }} attendu au plus tard le {{ montants.virement_echeance }} pour la réservation {{ sejour.reference }}.'
    UNION ALL SELECT 'transfer_reminder', 'sms', 'en', '',
           'Reminder: bank transfer of {{ montants.reste_a_payer }} expected by {{ montants.virement_echeance }} for booking {{ sejour.reference }}.'

    UNION ALL SELECT 'transfer_late', 'email', 'fr',
           'Virement non reçu : réservation {{ sejour.reference }}, arrivée le {{ sejour.arrivee }}',
           '<p>Le virement de <strong>{{ montants.reste_a_payer }}</strong> de la réservation {{ sejour.reference }} ({{ voyageur.prenom }} {{ voyageur.nom }}, du {{ sejour.arrivee }} au {{ sejour.depart }}) était attendu pour le {{ montants.virement_echeance }} et n''est pas marqué reçu.</p><p><strong>La réservation est gardée.</strong> Notez le paiement, accordez un délai ou annulez-la : {{ lien_admin }}</p><p>Le voyageur : {{ voyageur.email }}, {{ voyageur.telephone }}.</p>'
    UNION ALL SELECT 'transfer_late', 'sms', 'fr', '',
           'Virement non reçu : réservation {{ sejour.reference }} de {{ voyageur.prenom }} {{ voyageur.nom }}, arrivée le {{ sejour.arrivee }}. Elle est gardée : à vous de décider dans l''administration.'

    UNION ALL SELECT 'payment_thanks', 'email', 'fr',
           'Paiement reçu pour votre réservation {{ sejour.reference }}',
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Nous avons bien reçu votre paiement par carte, merci !</p><p>Séjour du {{ sejour.arrivee }} au {{ sejour.depart }} : {{ sejour.paiement }}.</p><p>Votre réservation : {{ lien_suivi }}</p>'
    UNION ALL SELECT 'payment_thanks', 'email', 'en',
           'Payment received for your booking {{ sejour.reference }}',
           '<p>Hello {{ voyageur.prenom }},</p><p>We have received your card payment, thank you!</p><p>Stay from {{ sejour.arrivee }} to {{ sejour.depart }}: {{ sejour.paiement }}.</p><p>Your booking: {{ lien_suivi }}</p>'
    UNION ALL SELECT 'payment_thanks', 'sms', 'fr', '', ''
    UNION ALL SELECT 'payment_thanks', 'sms', 'en', '', ''

    UNION ALL SELECT 'online_payment', 'email', 'fr',
           'Paiement en ligne reçu : réservation {{ sejour.reference }}',
           '<p>{{ voyageur.prenom }} {{ voyageur.nom }} vient de payer par carte pour la réservation {{ sejour.reference }} (du {{ sejour.arrivee }} au {{ sejour.depart }}) : {{ sejour.paiement }}.</p><p>Voir la réservation : {{ lien_admin }}</p>'
    UNION ALL SELECT 'online_payment', 'sms', 'fr', '', ''
) AS seed;

-- "Nouvelle réservation" now says how the booking is paid, unless the owners changed its text.
UPDATE message_templates
SET body = REPLACE(body, 'acompte attendu : {{ montants.acompte }}.', '{{ sejour.paiement }}.')
WHERE kind = 'new_booking' AND channel = 'email' AND body = default_body;
UPDATE message_templates
SET default_body = REPLACE(default_body, 'acompte attendu : {{ montants.acompte }}.', '{{ sejour.paiement }}.')
WHERE kind = 'new_booking' AND channel = 'email';
