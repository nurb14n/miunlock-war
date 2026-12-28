//! Tipe data transaksi ShopeePay Partner.

/// Satu baris transaksi dari `get-transaction-list`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShopeePayTransaction {
    pub transaction_id: String,
    /// Nominal dalam rupiah utuh (format Indonesia `"409.662"` = 409662).
    pub amount_idr: i64,
    /// Epoch detik.
    pub create_time: i64,
    /// `3` = sukses (satu-satunya status completed yang terverifikasi).
    pub status: i64,
    pub completed: bool,
    pub store_id: String,
    pub merchant_id: String,
    pub payment_type: String,
}

/// Parse nominal format Indonesia: titik = ribuan, `"409.662"` → 409662.
/// Koma desimal tidak diharapkan; bila ada, angka dibuang (bukan uang valid).
#[must_use]
pub fn parse_id_amount(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_id_amount_groups_thousands() {
        assert_eq!(parse_id_amount("409.662"), Some(409662));
        assert_eq!(parse_id_amount("10000"), Some(10000));
        assert_eq!(parse_id_amount(""), None);
        assert_eq!(parse_id_amount("abc"), None);
    }
}
