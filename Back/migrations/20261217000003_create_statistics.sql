-- F018: statistics (ADR-0027). Stays before the site, retention of the guests' data, guests
-- anonymised with their figures kept. Amounts in cents.

-- Typed by the owners in a file: these stays never close a night.
CREATE TABLE history_stays (
    id         BIGINT UNSIGNED   NOT NULL AUTO_INCREMENT,
    cottage_id BIGINT UNSIGNED   NOT NULL,
    channel_id BIGINT UNSIGNED   NOT NULL,
    -- What recognises the line when the file is imported again: its reference, else its dates.
    line_key   VARCHAR(120)      NOT NULL,
    reference  VARCHAR(100)      NULL,
    start_date DATE              NOT NULL,
    end_date   DATE              NOT NULL,
    guests     SMALLINT UNSIGNED NULL,
    amount     BIGINT UNSIGNED   NULL,
    commission BIGINT UNSIGNED   NULL,
    booked_on  DATE              NULL,
    cancelled  BOOLEAN           NOT NULL DEFAULT FALSE,
    PRIMARY KEY (id),
    CONSTRAINT history_stays_unique UNIQUE (cottage_id, channel_id, line_key),
    KEY history_stays_dates (cottage_id, start_date, end_date),
    CONSTRAINT history_stays_cottage_fk FOREIGN KEY (cottage_id) REFERENCES cottages (id) ON DELETE CASCADE,
    CONSTRAINT history_stays_channel_fk FOREIGN KEY (channel_id) REFERENCES channels (id) ON DELETE CASCADE,
    CONSTRAINT history_stays_order CHECK (end_date > start_date)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

CREATE TABLE guest_data_settings (
    id              TINYINT UNSIGNED NOT NULL,
    -- Years after the last stay of a guest.
    retention_years TINYINT UNSIGNED NOT NULL DEFAULT 5,
    PRIMARY KEY (id),
    CONSTRAINT guest_data_settings_single CHECK (id = 1),
    CONSTRAINT guest_data_settings_years CHECK (retention_years BETWEEN 1 AND 10)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO guest_data_settings (id) VALUES (1);

ALTER TABLE bookings
    ADD COLUMN anonymised_at   DATETIME(3) NULL,
    -- Written when the guest is anonymised: it cannot be found any more afterwards.
    ADD COLUMN returning_guest BOOLEAN     NULL,
    ADD KEY bookings_email (email);
