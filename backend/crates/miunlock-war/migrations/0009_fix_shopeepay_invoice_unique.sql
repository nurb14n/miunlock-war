-- Perbaiki constraint keliru di shopeepay_invoices: UNIQUE(user, paket, status)
-- hanya mengizinkan satu baris per status selamanya, sehingga pembelian
-- berulang (paid/expired kedua) gagal. Rebuild tabel tanpa constraint itu;
-- perlindungan satu invoice pending tetap dilakukan di kode.

CREATE TABLE shopeepay_invoices_new (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    tg_user_id       INTEGER NOT NULL REFERENCES tg_users(id) ON DELETE CASCADE,
    package_id       INTEGER NOT NULL REFERENCES credit_packages(id),
    credits          INTEGER NOT NULL,
    amount_idr       INTEGER NOT NULL CHECK (amount_idr > 0),
    status           TEXT NOT NULL DEFAULT 'pending'
                     CHECK (status IN ('pending', 'paid', 'expired')),
    expires_at_ms    INTEGER NOT NULL,
    paid_at_ms       INTEGER,
    transaction_id   TEXT,
    created_at_ms    INTEGER NOT NULL,
    updated_at_ms    INTEGER NOT NULL
);

INSERT INTO shopeepay_invoices_new SELECT * FROM shopeepay_invoices;

DROP TABLE shopeepay_invoices;

ALTER TABLE shopeepay_invoices_new RENAME TO shopeepay_invoices;

CREATE INDEX idx_shopeepay_invoices_user ON shopeepay_invoices(tg_user_id, status);
