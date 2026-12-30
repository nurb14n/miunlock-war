//! Tipe data transaksi Mockara Gateway (charge + polling).

use serde::{Deserialize, Serialize};

/// Request `POST /v1/qrs/charges`.
///
/// `order_id` milik project (unik), `amount` nominal rupiah (integer),
/// `expiry_seconds` masa berlaku charge (detik).
#[derive(Debug, Clone, Serialize)]
pub struct CreateChargeRequest {
    pub order_id: String,
    pub amount: i64,
    pub expiry_seconds: i64,
}

/// Info QR pada transaksi: QR string EMVCo dinamis (Midtrans Core API
/// QRIS) atau URL gambar.
#[derive(Debug, Clone, Deserialize)]
pub struct QrisInfo {
    #[serde(default)]
    pub qr_string: Option<String>,
    #[serde(default)]
    pub qr_url: Option<String>,
}

impl QrisInfo {
    /// QR string EMVCo, bila tersedia.
    #[must_use]
    pub fn qr_string(&self) -> Option<&str> {
        self.qr_string.as_deref()
    }
}

/// Transaksi (charge atau hasil polling status).
#[derive(Debug, Clone, Deserialize)]
pub struct Transaction {
    pub transaction_id: String,
    pub order_id: String,
    pub gateway_order_id: String,
    pub environment: String,
    pub status: String,
    pub payment_type: String,
    pub amount: i64,
    pub currency: String,
    pub qris: QrisInfo,
    #[serde(default)]
    pub expires_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Transaction {
    /// QR string EMVCo dari transaksi, bila ada.
    #[must_use]
    pub fn qr_string(&self) -> Option<&str> {
        self.qris.qr_string()
    }
}
