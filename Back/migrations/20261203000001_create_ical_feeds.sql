-- F014: iCal import and export with the platforms (ADR-0022). Timestamps UTC, dates are
-- calendar dates of the cottage (a stay's end is excluded).

-- Reading intervals of the "Calendriers iCal" screen (one row).
CREATE TABLE ical_settings (
    id                  TINYINT UNSIGNED  NOT NULL,
    poll_minutes        SMALLINT UNSIGNED NOT NULL DEFAULT 15,
    alert_after_minutes SMALLINT UNSIGNED NOT NULL DEFAULT 120,
    PRIMARY KEY (id),
    CONSTRAINT ical_settings_single CHECK (id = 1),
    CONSTRAINT ical_settings_poll CHECK (poll_minutes BETWEEN 5 AND 1440),
    CONSTRAINT ical_settings_alert CHECK (alert_after_minutes BETWEEN 15 AND 10080)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO ical_settings (id) VALUES (1);

-- One feed per platform (channel of F006 other than "direct"), created by the API when the
-- screen is first read. The import URL is given by the platform; the export token is random.
CREATE TABLE ical_feeds (
    channel_id            BIGINT UNSIGNED NOT NULL,
    import_url            VARCHAR(1000)   NULL,
    export_token          VARCHAR(64)     NOT NULL,
    last_attempt_at       DATETIME(3)     NULL,
    last_success_at       DATETIME(3)     NULL,
    last_error            VARCHAR(20)     NULL,
    stays_read            INT UNSIGNED    NOT NULL DEFAULT 0,
    failing_since         DATETIME(3)     NULL,
    failure_alert_sent_at DATETIME(3)     NULL,
    PRIMARY KEY (channel_id),
    CONSTRAINT ical_feeds_token_unique UNIQUE (export_token),
    CONSTRAINT ical_feeds_channel_fk FOREIGN KEY (channel_id) REFERENCES channels (id) ON DELETE CASCADE
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Stays read from a platform's feed: dates only, matched by the event UID.
CREATE TABLE imported_stays (
    id                     BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    cottage_id             BIGINT UNSIGNED NOT NULL,
    channel_id             BIGINT UNSIGNED NOT NULL,
    uid                    VARCHAR(255)    NOT NULL,
    start_date             DATE            NOT NULL,
    end_date               DATE            NOT NULL,
    first_seen_at          DATETIME(3)     NOT NULL,
    conflict_alert_sent_at DATETIME(3)     NULL,
    PRIMARY KEY (id),
    CONSTRAINT imported_stays_uid_unique UNIQUE (channel_id, uid),
    KEY imported_stays_dates (cottage_id, start_date, end_date),
    CONSTRAINT imported_stays_cottage_fk FOREIGN KEY (cottage_id) REFERENCES cottages (id) ON DELETE CASCADE,
    CONSTRAINT imported_stays_channel_fk FOREIGN KEY (channel_id) REFERENCES channels (id) ON DELETE CASCADE,
    CONSTRAINT imported_stays_order CHECK (end_date > start_date)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
