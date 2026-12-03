-- F010: cancellation policy (house rules, copied on the bookings), refund due, refunds recorded,
-- "Annulation" template for the guest.

ALTER TABLE booking_rules
    -- Free cancellation until this many days before the arrival (the limit day included).
    ADD COLUMN free_cancellation_days SMALLINT UNSIGNED NOT NULL DEFAULT 30,
    -- Share of what was paid refunded when the guest cancels until then, and after.
    ADD COLUMN early_refund_percent   TINYINT UNSIGNED  NOT NULL DEFAULT 100,
    ADD COLUMN late_refund_percent    TINYINT UNSIGNED  NOT NULL DEFAULT 0,
    ADD CONSTRAINT booking_rules_refund_percent CHECK (early_refund_percent <= 100
                                                       AND late_refund_percent <= 100);

-- Bookings made before F010 get the seed policy in their copy of the rules.
UPDATE bookings SET conditions = JSON_SET(conditions,
    '$.rules.free_cancellation_days', 30,
    '$.rules.early_refund_percent', 100,
    '$.rules.late_refund_percent', 0);

ALTER TABLE bookings
    -- 'guest' (at the guest's request) or 'owners'.
    ADD COLUMN cancelled_by   VARCHAR(10)     NULL,
    ADD COLUMN refund_due     BIGINT UNSIGNED NULL,
    ADD COLUMN refunded_total BIGINT UNSIGNED NOT NULL DEFAULT 0,
    ADD CONSTRAINT bookings_cancelled_by CHECK (cancelled_by IS NULL OR cancelled_by IN ('guest', 'owners'));

ALTER TABLE booking_payments
    ADD COLUMN kind VARCHAR(10) NOT NULL DEFAULT 'payment',
    ADD CONSTRAINT booking_payments_kind CHECK (kind IN ('payment', 'refund'));

INSERT INTO template_definitions (code, name, recipient, moment, offset_days, send_time, is_system, position)
VALUES ('cancellation', 'Annulation', 'guest', 'event', 0, 0, TRUE, 6);

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'cancellation' AS kind, 'email' AS channel, 'fr' AS lang,
           'Annulation de votre réservation {{ sejour.reference }}' AS subject,
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Votre réservation {{ sejour.reference }} du {{ sejour.arrivee }} au {{ sejour.depart }} est annulée.</p><p>Montant remboursé : <strong>{{ montants.remboursement }}</strong>. Le remboursement vous parviendra par le moyen de paiement que vous avez utilisé.</p><p>Pour toute question, répondez à cet e-mail.</p>' AS body
    UNION ALL SELECT 'cancellation', 'email', 'en',
           'Cancellation of your booking {{ sejour.reference }}',
           '<p>Hello {{ voyageur.prenom }},</p><p>Your booking {{ sejour.reference }} from {{ sejour.arrivee }} to {{ sejour.depart }} is cancelled.</p><p>Amount refunded: <strong>{{ montants.remboursement }}</strong>. The refund will reach you by the means of payment you used.</p><p>For any question, reply to this email.</p>'
    UNION ALL SELECT 'cancellation', 'sms', 'fr', '',
           'Votre réservation {{ sejour.reference }} est annulée. Remboursement : {{ montants.remboursement }}. Détails par e-mail.'
    UNION ALL SELECT 'cancellation', 'sms', 'en', '',
           'Your booking {{ sejour.reference }} is cancelled. Refund: {{ montants.remboursement }}. Details by email.'
) AS seed;

-- The policy in the confirmation email, unless the owners changed its text.
UPDATE message_templates
SET body = CONCAT(body, '<p>{{ regles.annulation }}</p>')
WHERE kind = 'booking_confirmed' AND channel = 'email' AND body = default_body;
UPDATE message_templates
SET default_body = CONCAT(default_body, '<p>{{ regles.annulation }}</p>')
WHERE kind = 'booking_confirmed' AND channel = 'email';
