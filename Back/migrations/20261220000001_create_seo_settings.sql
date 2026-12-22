-- Search engines (F028, ADR-0030): what the owners tell search engines about the cottage
-- ("Référencement"), one row, and its history with the author of each change.

CREATE TABLE seo_settings (
    id             TINYINT UNSIGNED NOT NULL,
    street         VARCHAR(200)     NOT NULL DEFAULT '',
    postal_code    VARCHAR(20)      NOT NULL DEFAULT '',
    locality       VARCHAR(100)     NOT NULL DEFAULT '',
    region         VARCHAR(100)     NOT NULL DEFAULT '',
    -- ISO 3166-1 alpha-2 code.
    country        CHAR(2)          NOT NULL DEFAULT 'FR',
    -- Millionths of a degree (no float in the database).
    latitude_e6    INT              NULL,
    longitude_e6   INT              NULL,
    telephone      VARCHAR(30)      NOT NULL DEFAULT '',
    price_range    VARCHAR(50)      NOT NULL DEFAULT '',
    -- Image of the sharing previews when a page has none (F003); forgotten with the image.
    share_image_id BIGINT UNSIGNED  NULL,
    updated_at     DATETIME(3)      NULL,
    PRIMARY KEY (id),
    CONSTRAINT seo_settings_single CHECK (id = 1),
    CONSTRAINT seo_settings_geo CHECK ((latitude_e6 IS NULL) = (longitude_e6 IS NULL)
                                       AND (latitude_e6 IS NULL OR latitude_e6 BETWEEN -90000000 AND 90000000)
                                       AND (longitude_e6 IS NULL OR longitude_e6 BETWEEN -180000000 AND 180000000)),
    CONSTRAINT seo_settings_image_fk FOREIGN KEY (share_image_id) REFERENCES media (id) ON DELETE SET NULL
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO seo_settings (id) VALUES (1);

-- Every change of these settings, with its author (kept when the account is deleted).
CREATE TABLE seo_setting_changes (
    id           BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
    description  VARCHAR(500)    NOT NULL,
    before_value JSON            NULL,
    after_value  JSON            NOT NULL,
    author_id    BIGINT UNSIGNED NULL,
    at           DATETIME(3)     NOT NULL,
    PRIMARY KEY (id),
    KEY seo_setting_changes_at (at),
    CONSTRAINT seo_setting_changes_author_fk FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE SET NULL
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
