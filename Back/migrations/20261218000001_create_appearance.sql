-- Appearance of the site (F020, ADR-0028): code of the published theme, blue at first.
CREATE TABLE appearance (
    id         TINYINT UNSIGNED NOT NULL,
    theme      VARCHAR(20)      NOT NULL DEFAULT 'blue',
    updated_at DATETIME(3)      NULL,
    PRIMARY KEY (id),
    CONSTRAINT appearance_single CHECK (id = 1)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO appearance (id) VALUES (1);
