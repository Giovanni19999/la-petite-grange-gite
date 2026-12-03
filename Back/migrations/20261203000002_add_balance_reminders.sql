-- F008: balance reminders to the guest, late balance alert to the owners, more time granted.

ALTER TABLE booking_rules
    -- First reminder this many days before the balance due date (0: no reminder).
    ADD COLUMN balance_reminder_days     SMALLINT UNSIGNED NOT NULL DEFAULT 7,
    -- Then a reminder every this many days until the due date.
    ADD COLUMN balance_reminder_interval SMALLINT UNSIGNED NOT NULL DEFAULT 3,
    ADD CONSTRAINT booking_rules_reminder_interval CHECK (balance_reminder_interval > 0);

ALTER TABLE bookings
    -- Day of the last balance reminder (Europe/Paris).
    ADD COLUMN balance_reminded_on        DATE        NULL,
    ADD COLUMN balance_late_alert_sent_at DATETIME(3) NULL;

INSERT INTO message_templates (kind, channel, lang, subject, body, default_subject, default_body)
SELECT kind, channel, lang, subject, body, subject, body FROM (
    SELECT 'balance_reminder' AS kind, 'email' AS channel, 'fr' AS lang,
           'Rappel : solde de votre réservation {{ sejour.reference }}' AS subject,
           '<p>Bonjour {{ voyageur.prenom }},</p><p>Votre séjour du <strong>{{ sejour.arrivee }}</strong> au <strong>{{ sejour.depart }}</strong> approche. Il reste <strong>{{ montants.reste_a_payer }}</strong> à régler {{ montants.solde_echeance }}.</p><h3>Comment payer</h3>{{ regles.paiement }}<p>Si vous avez déjà payé, merci de ne pas tenir compte de ce message.</p><p>Suivez votre réservation : {{ lien_suivi }}</p>' AS body
    UNION ALL SELECT 'balance_reminder', 'email', 'en',
           'Reminder: balance of your booking {{ sejour.reference }}',
           '<p>Hello {{ voyageur.prenom }},</p><p>Your stay from <strong>{{ sejour.arrivee }}</strong> to <strong>{{ sejour.depart }}</strong> is coming. <strong>{{ montants.reste_a_payer }}</strong> is left to pay {{ montants.solde_echeance }}.</p><h3>How to pay</h3>{{ regles.paiement }}<p>If you have already paid, please ignore this message.</p><p>Follow your booking: {{ lien_suivi }}</p>'
    UNION ALL SELECT 'balance_reminder', 'sms', 'fr', '',
           'Réservation {{ sejour.reference }} : il reste {{ montants.reste_a_payer }} à régler {{ montants.solde_echeance }}. Détails par e-mail.'
    UNION ALL SELECT 'balance_reminder', 'sms', 'en', '',
           'Booking {{ sejour.reference }}: {{ montants.reste_a_payer }} left to pay {{ montants.solde_echeance }}. Details by email.'
    UNION ALL SELECT 'balance_late', 'email', 'fr',
           'Solde non reçu pour la réservation {{ sejour.reference }}',
           '<p>Le solde de la réservation {{ sejour.reference }} ({{ voyageur.prenom }} {{ voyageur.nom }}, du {{ sejour.arrivee }} au {{ sejour.depart }}) n''est pas marqué reçu : il reste {{ montants.reste_a_payer }}.</p><p>Contactez le voyageur ({{ voyageur.email }}, {{ voyageur.telephone }}), accordez-lui un délai ou annulez la réservation : {{ lien_admin }}</p>'
    UNION ALL SELECT 'balance_late', 'sms', 'fr', '',
           'Solde non reçu : réservation {{ sejour.reference }} de {{ voyageur.prenom }} {{ voyageur.nom }}, reste {{ montants.reste_a_payer }}.'
) AS seed;
