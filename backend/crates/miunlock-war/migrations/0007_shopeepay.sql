-- Tabel invoice ShopeePay statis: nominal unik per user, polling transaksi.

CREATE TABLE shopeepay_invoices (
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
    updated_at_ms    INTEGER NOT NULL,
    UNIQUE (tg_user_id, package_id, status)
);

CREATE INDEX idx_shopeepay_invoices_user ON shopeepay_invoices(tg_user_id, status);

-- Dedup transaksi ShopeePay yang sudah di-proses.
CREATE TABLE shopeepay_seen (
    transaction_id TEXT PRIMARY KEY,
    amount_idr     INTEGER NOT NULL,
    create_time    INTEGER NOT NULL,
    matched_invoice INTEGER,
    created_at_ms  INTEGER NOT NULL
);
