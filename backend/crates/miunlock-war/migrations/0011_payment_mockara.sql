-- Invoice pembayaran via Mockara Gateway: tabel payment_invoices
-- (kolom payment link dari shopeepay_invoices tidak lagi dipakai)
-- dan payment_seen (dedup transaksi gateway).

CREATE TABLE payment_invoices_new (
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
    order_id         TEXT,
    created_at_ms    INTEGER NOT NULL,
    updated_at_ms    INTEGER NOT NULL
);

INSERT INTO payment_invoices_new (id, tg_user_id, package_id, credits, amount_idr, status, expires_at_ms, paid_at_ms, transaction_id, created_at_ms, updated_at_ms)
SELECT id, tg_user_id, package_id, credits, amount_idr, status, expires_at_ms, paid_at_ms, transaction_id, created_at_ms, updated_at_ms
FROM shopeepay_invoices;

DROP TABLE shopeepay_invoices;

ALTER TABLE payment_invoices_new RENAME TO payment_invoices;

CREATE UNIQUE INDEX idx_payment_invoices_order_id ON payment_invoices(order_id);

DROP TABLE shopeepay_seen;

CREATE TABLE payment_seen (
    transaction_id TEXT PRIMARY KEY,
    amount_idr     INTEGER NOT NULL,
    matched_invoice INTEGER,
    created_at_ms  INTEGER NOT NULL
);
