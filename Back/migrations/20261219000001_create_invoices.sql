-- VAT and invoices (F012, ADR-0029).

-- Dated VAT regimes: the one in force on a day is the last started on that day or before.
CREATE TABLE vat_regimes (
    id          BIGINT UNSIGNED   NOT NULL AUTO_INCREMENT,
    starts_on   DATE              NOT NULL,
    liable      BOOLEAN           NOT NULL,
    -- Basis points: 1000 = 10 %.
    rate_bp     SMALLINT UNSIGNED NOT NULL,
    vat_number  VARCHAR(30)       NOT NULL DEFAULT '',
    mention     VARCHAR(300)      NOT NULL DEFAULT '',
    created_at  DATETIME(3)       NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT vat_regimes_start_unique UNIQUE (starts_on),
    CONSTRAINT vat_regimes_rate CHECK (rate_bp <= 10000)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Not liable from the start (to be confirmed by the accountant).
INSERT INTO vat_regimes (starts_on, liable, rate_bp, vat_number, mention, created_at)
VALUES ('2000-01-01', FALSE, 1000, '', 'TVA non applicable, art. 293 B du CGI', NOW(3));

-- Issuer of the invoices and the optional turnover threshold (single row).
CREATE TABLE invoice_settings (
    id              TINYINT UNSIGNED  NOT NULL,
    issuer_name     VARCHAR(200)      NOT NULL DEFAULT '',
    issuer_address  VARCHAR(500)      NOT NULL DEFAULT '',
    issuer_siret    VARCHAR(14)       NOT NULL DEFAULT '',
    issuer_email    VARCHAR(254)      NOT NULL DEFAULT '',
    -- Cents; NULL when no threshold is followed.
    threshold       BIGINT UNSIGNED   NULL,
    -- Share of the threshold that raises the alert, in basis points.
    alert_bp        SMALLINT UNSIGNED NOT NULL DEFAULT 9000,
    updated_at      DATETIME(3)       NULL,
    PRIMARY KEY (id),
    CONSTRAINT invoice_settings_single CHECK (id = 1),
    CONSTRAINT invoice_settings_alert CHECK (alert_bp BETWEEN 1 AND 10000)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

INSERT INTO invoice_settings (id) VALUES (1);

-- Last number given per kind and year, read with a lock when a document is issued.
CREATE TABLE invoice_counters (
    kind  VARCHAR(12)       NOT NULL,
    year  SMALLINT UNSIGNED NOT NULL,
    last  INT UNSIGNED      NOT NULL,
    PRIMARY KEY (kind, year)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;

-- Invoices and credit notes: written once, never changed nor deleted, not anonymised.
CREATE TABLE invoices (
    id          BIGINT UNSIGNED   NOT NULL AUTO_INCREMENT,
    kind        VARCHAR(12)       NOT NULL,
    number      VARCHAR(20)       NOT NULL,
    booking_id  BIGINT UNSIGNED   NOT NULL,
    issued_on   DATE              NOT NULL,
    -- Everything the document shows (domain::invoice::InvoiceContent).
    content     JSON              NOT NULL,
    total       BIGINT            NOT NULL,
    pdf         MEDIUMBLOB        NOT NULL,
    -- Credit note: the invoice it cancels.
    cancels_id  BIGINT UNSIGNED   NULL,
    created_at  DATETIME(3)       NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT invoices_number_unique UNIQUE (number),
    CONSTRAINT invoices_cancels_unique UNIQUE (cancels_id),
    KEY invoices_booking (booking_id),
    KEY invoices_issued (issued_on),
    CONSTRAINT invoices_booking_fk FOREIGN KEY (booking_id) REFERENCES bookings (id),
    CONSTRAINT invoices_cancels_fk FOREIGN KEY (cancels_id) REFERENCES invoices (id),
    CONSTRAINT invoices_kind CHECK (kind IN ('invoice', 'credit_note')),
    CONSTRAINT invoices_credit_note CHECK ((kind = 'credit_note') = (cancels_id IS NOT NULL))
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4 COLLATE = utf8mb4_unicode_ci;
