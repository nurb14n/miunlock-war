-- Simpan payment link + deeplink aplikasinya per invoice agar tidak
-- dibuat baru tiap invoice dibuka, selama masa berlakunya masih berjalan.

ALTER TABLE shopeepay_invoices ADD COLUMN payment_link TEXT;
ALTER TABLE shopeepay_invoices ADD COLUMN payment_link_deeplink TEXT;
ALTER TABLE shopeepay_invoices ADD COLUMN payment_link_expires_at_ms INTEGER;
