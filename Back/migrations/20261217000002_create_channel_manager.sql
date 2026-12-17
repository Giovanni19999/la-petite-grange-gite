-- F013: channel manager (ADR-0026). Life cycle of the platforms, their link to the service,
-- what was last sent for each night, imported amounts, history. Amounts in cents, UTC times.

ALTER TABLE channels
    -- 'active', 'retiring' (no new stay, the booked ones are honoured), 'inactive'.
    ADD COLUMN status       VARCHAR(10)      NOT NULL DEFAULT 'active',
    -- Fed by the channel manager instead of iCal.
    ADD COLUMN linked       BOOLEAN          NOT NULL DEFAULT FALSE,
    -- Price of the service (1 to 16) that carries the prices of the platform.
    ADD COLUMN price_number TINYINT UNSIGNED NOT NULL DEFAULT 1,
    ADD CONSTRAINT channels_status CHECK (status IN ('active', 'retiring', 'inactive')),
    ADD CONSTRAINT channels_direct CHECK (code <> 'direct' OR (status = 'active' AND linked = FALSE)),
    ADD CONSTRAINT channels_price_number CHECK (price_number BETWEEN 1 AND 16);
UPDATE channels SET price_number = 2 WHERE code = 'booking';

ALTER TABLE imported_stays
    -- 'ical' (dates only) or 'manager' (read from the channel manager).
    ADD COLUMN source     VARCHAR(10)      NOT NULL DEFAULT 'ical',
    ADD COLUMN adults     TINYINT UNSIGNED NULL,
    ADD COLUMN children   TINYINT UNSIGNED NULL,
    ADD COLUMN amount     BIGINT UNSIGNED  NULL,
    ADD COLUMN commission BIGINT UNSIGNED  NULL,
    ADD COLUMN booked_on  DATE             NULL,
    ADD CONSTRAINT imported_stays_source CHECK (source IN ('ical', 'manager'));

-- Stays cancelled on a platform: their nights are free, their figures are kept.
CREATE TABLE cancelled_stays (
    id           BIGINT UNSIGNED  NOT NULL AUTO_INCREMENT,
    cottage_id   BIGINT UNSIGNED  NOT NULL,
    channel_id   BIGINT UNSIGNED  NOT NULL,
    uid          VARCHAR(255)     NOT NULL,
    start_date   DATE             NOT NULL,
    end_date     DATE             NOT NULL,
    adults       TINYINT UNSIGNED NULL,
    children     TINYINT UNSIGNED NULL,
    amount       BIGINT UNSIGNED  NULL,
    commission   BIGINT UNSIGNED  NULL,
    booked_on    DATE             NULL,
    cancelled_at DATETIME(3)      NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT cancelled_stays_uid_unique UNIQUE (channel_id, uid),
    CONSTRAINT cancelled_stays_cottage_fk FOREIGN KEY (cottage_id) REFERENCES cottages (id) ON DELETE CASCADE,
    CONSTRAINT cancelled_stays_channel_fk FOREIGN KEY (channel_id) REFERENCES channels (id) ON DELETE CASCADE
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Settings of the owners and state of the exchanges (one row).
CREATE TABLE channel_manager (
    id                  TINYINT UNSIGNED  NOT NULL,
    import_minutes      SMALLINT UNSIGNED NOT NULL DEFAULT 5,
    alert_after_minutes SMALLINT UNSIGNED NOT NULL DEFAULT 30,
    -- Service and mode the sent nights belong to.
    mode                VARCHAR(20)       NOT NULL DEFAULT 'none',
    last_attempt_at     DATETIME(3)       NULL,
    last_import_at      DATETIME(3)       NULL,
    last_sent_at        DATETIME(3)       NULL,
    error               VARCHAR(300)      NULL,
    failing_since       DATETIME(3)       NULL,
    alert_sent_at       DATETIME(3)       NULL,
    -- The linked platforms are read with iCal for now.
    fallback            BOOLEAN           NOT NULL DEFAULT TRUE,
    -- Bookings of the service that are not of a platform.
    other_bookings      INT UNSIGNED      NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    CONSTRAINT channel_manager_single CHECK (id = 1),
    CONSTRAINT channel_manager_import CHECK (import_minutes BETWEEN 2 AND 1440),
    CONSTRAINT channel_manager_alert CHECK (alert_after_minutes BETWEEN 5 AND 10080)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO channel_manager (id) VALUES (1);

-- Last state of each night accepted by the service.
CREATE TABLE channel_manager_nights (
    night DATE NOT NULL,
    state JSON NOT NULL,
    PRIMARY KEY (night)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

CREATE TABLE channel_events (
    id          BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    channel_id  BIGINT UNSIGNED NULL,
    description VARCHAR(500)    NOT NULL,
    author_id   BIGINT UNSIGNED NULL,
    at          DATETIME(3)     NOT NULL,
    PRIMARY KEY (id),
    KEY channel_events_at (at),
    CONSTRAINT channel_events_channel_fk FOREIGN KEY (channel_id) REFERENCES channels (id) ON DELETE CASCADE,
    CONSTRAINT channel_events_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE SET NULL
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
