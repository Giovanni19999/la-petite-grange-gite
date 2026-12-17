-- F011: tourist tax (ADR-0025). Dated rates and settings out of the house rules, amount kept
-- beside the conditions of a booking, what the owners record about each stay. Amounts in cents.

CREATE TABLE tourist_tax_rates (
    cottage_id      BIGINT UNSIGNED   NOT NULL,
    -- In force from this day until the next rate.
    valid_from      DATE              NOT NULL,
    per_adult_night BIGINT UNSIGNED   NOT NULL,
    -- Additional tax in basis points of the rate.
    additional_bp   SMALLINT UNSIGNED NOT NULL,
    PRIMARY KEY (cottage_id, valid_from),
    CONSTRAINT tourist_tax_rates_cottage_fk FOREIGN KEY (cottage_id) REFERENCES cottages (id) ON DELETE CASCADE,
    CONSTRAINT tourist_tax_rates_additional CHECK (additional_bp <= 10000)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- The single rate of the house rules, in force for every stay so far.
INSERT INTO tourist_tax_rates (cottage_id, valid_from, per_adult_night, additional_bp)
SELECT cottage_id, '2020-01-01', tourist_tax_per_adult_night, tourist_tax_additional_bp
FROM booking_rules WHERE tourist_tax_per_adult_night > 0;

CREATE TABLE tourist_tax_settings (
    cottage_id           BIGINT UNSIGNED   NOT NULL,
    exempt_under         TINYINT UNSIGNED  NOT NULL DEFAULT 18,
    -- Accepted means of payment on arrival (codes).
    methods              JSON              NOT NULL,
    classification_stars TINYINT UNSIGNED  NULL,
    classified_on        DATE              NULL,
    registration_number  VARCHAR(50)       NOT NULL DEFAULT '',
    renewal_alert_days   SMALLINT UNSIGNED NOT NULL DEFAULT 60,
    PRIMARY KEY (cottage_id),
    CONSTRAINT tourist_tax_settings_cottage_fk FOREIGN KEY (cottage_id) REFERENCES cottages (id) ON DELETE CASCADE,
    CONSTRAINT tourist_tax_settings_stars CHECK (classification_stars BETWEEN 1 AND 5)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO tourist_tax_settings (cottage_id, exempt_under, methods)
SELECT cottage_id, tourist_tax_exempt_under, '["especes", "cheque"]' FROM booking_rules;

-- Platforms that collect the tax themselves.
ALTER TABLE channels ADD COLUMN collects_tourist_tax BOOLEAN NOT NULL DEFAULT FALSE;
UPDATE channels SET collects_tourist_tax = TRUE WHERE code = 'airbnb';

-- Amount in force, apart from the copied conditions.
ALTER TABLE bookings ADD COLUMN tourist_tax BIGINT UNSIGNED NOT NULL DEFAULT 0;
UPDATE bookings SET tourist_tax = COALESCE(JSON_EXTRACT(conditions, '$.tourist_tax'), 0);

-- The rates leave the house rules, also in their copies and history.
UPDATE bookings SET conditions = JSON_REMOVE(conditions, '$.rules.tourist_tax')
WHERE JSON_EXISTS(conditions, '$.rules.tourist_tax');
UPDATE house_rule_changes SET after_value = JSON_REMOVE(after_value, '$.tourist_tax')
WHERE JSON_EXISTS(after_value, '$.tourist_tax');
UPDATE house_rule_changes SET before_value = JSON_REMOVE(before_value, '$.tourist_tax')
WHERE before_value IS NOT NULL AND JSON_EXISTS(before_value, '$.tourist_tax');
ALTER TABLE booking_rules DROP CONSTRAINT booking_rules_additional_tax;
ALTER TABLE booking_rules
    DROP COLUMN tourist_tax_per_adult_night,
    DROP COLUMN tourist_tax_additional_bp,
    DROP COLUMN tourist_tax_exempt_under;

-- What the owners record about a stay, direct or read from a platform.
CREATE TABLE tourist_tax_records (
    id               BIGINT UNSIGNED  NOT NULL AUTO_INCREMENT,
    booking_id       BIGINT UNSIGNED  NULL,
    imported_stay_id BIGINT UNSIGNED  NULL,
    adults           TINYINT UNSIGNED NOT NULL,
    exempt_adults    TINYINT UNSIGNED NOT NULL,
    exemption_reason VARCHAR(200)     NOT NULL,
    children         TINYINT UNSIGNED NOT NULL,
    no_stay          BOOLEAN          NOT NULL,
    received_amount  BIGINT UNSIGNED  NULL,
    received_method  VARCHAR(20)      NULL,
    received_on      DATE             NULL,
    author_id        BIGINT UNSIGNED  NULL,
    updated_at       DATETIME(3)      NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT tourist_tax_records_booking_unique UNIQUE (booking_id),
    CONSTRAINT tourist_tax_records_stay_unique UNIQUE (imported_stay_id),
    CONSTRAINT tourist_tax_records_booking_fk FOREIGN KEY (booking_id) REFERENCES bookings (id) ON DELETE CASCADE,
    CONSTRAINT tourist_tax_records_stay_fk FOREIGN KEY (imported_stay_id) REFERENCES imported_stays (id) ON DELETE CASCADE,
    CONSTRAINT tourist_tax_records_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE SET NULL,
    CONSTRAINT tourist_tax_records_exempt CHECK (exempt_adults <= adults)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
