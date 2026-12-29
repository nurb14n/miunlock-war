//! Konversi payload QRIS statis menjadi dinamis bernominal (EMVCo).
//!
//! Payload dinamis membawa tag `54` (nominal transaksi) sehingga aplikasi
//! pembayaran pembeli menampilkan nominal yang sudah terisi dan tidak bisa
//! diubah manual. Perubahan dari payload statis:
//! - tag `01` diubah `11` (statis) menjadi `12` (dinamis),
//! - tag `54` disisipkan berisi nominal berformat desimal gaya generator
//!   resmi ShopeePay (`30047.00`), bukan integer polos,
//! - CRC16-CCITT (tag `63`) dihitung ulang.

/// Error konversi payload QRIS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrisError {
    /// Payload kosong/terpotong/bukan TLV yang valid.
    InvalidPayload,
    /// Tag CRC tidak ada atau checksum tidak cocok.
    InvalidCrc,
    /// Nominal tidak valid (harus > 0).
    InvalidAmount,
}

impl std::fmt::Display for QrisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QrisError::InvalidPayload => write!(f, "payload QRIS tidak valid"),
            QrisError::InvalidCrc => write!(f, "CRC payload QRIS tidak cocok"),
            QrisError::InvalidAmount => write!(f, "nominal QRIS harus lebih dari 0"),
        }
    }
}

impl std::error::Error for QrisError {}

/// CRC-16/CCITT-FALSE (init `0xFFFF`, poly `0x1021`), dipakai QRIS/EMVCo.
#[must_use]
pub fn crc16_ccitt_false(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn parse_fields(payload: &str) -> Result<Vec<(&str, &str)>, QrisError> {
    let bytes = payload.as_bytes();
    let mut fields = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if pos + 4 > bytes.len() {
            return Err(QrisError::InvalidPayload);
        }
        let id = &payload[pos..pos + 2];
        let len: usize = payload[pos + 2..pos + 4]
            .parse()
            .map_err(|_| QrisError::InvalidPayload)?;
        let start = pos + 4;
        let end = start + len;
        if end > bytes.len() {
            return Err(QrisError::InvalidPayload);
        }
        fields.push((id, &payload[start..end]));
        pos = end;
    }
    Ok(fields)
}

fn field<'a>(fields: &[(&'a str, &'a str)], id: &str) -> Option<&'a str> {
    fields.iter().find(|(fid, _)| *fid == id).map(|(_, v)| *v)
}

fn push_field(out: &mut String, id: &str, value: &str) {
    out.push_str(id);
    out.push_str(&format!("{:02}", value.len()));
    out.push_str(value);
}

/// Validasi payload statis: struktur TLV utuh dan CRC tag `63` cocok.
pub fn validate_static(payload: &str) -> Result<(), QrisError> {
    let fields = parse_fields(payload.trim())?;
    if field(&fields, "00") != Some("01") {
        return Err(QrisError::InvalidPayload);
    }
    let crc = field(&fields, "63").ok_or(QrisError::InvalidCrc)?;
    if crc.len() != 4 {
        return Err(QrisError::InvalidCrc);
    }
    let trimmed = payload.trim();
    let body_end = trimmed.len() - 4;
    let computed = crc16_ccitt_false(&trimmed.as_bytes()[..body_end]);
    if format!("{computed:04X}") != crc.to_ascii_uppercase() {
        return Err(QrisError::InvalidCrc);
    }
    Ok(())
}

/// Ubah payload QRIS statis menjadi dinamis dengan nominal `amount_idr`.
pub fn to_dynamic(payload: &str, amount_idr: i64) -> Result<String, QrisError> {
    if amount_idr <= 0 {
        return Err(QrisError::InvalidAmount);
    }
    let payload = payload.trim();
    validate_static(payload)?;
    let fields = parse_fields(payload)?;

    let amount = format!("{amount_idr}.00");
    let mut out = String::with_capacity(payload.len() + 16);
    let mut inserted = false;
    for (id, value) in &fields {
        if *id == "63" {
            continue;
        }
        if *id == "54" {
            // Nominal lama (payload semi-dinamis) diganti, bukan diduplikasi.
            continue;
        }
        if !inserted && id.parse::<u32>().unwrap_or(0) > 54 {
            push_field(&mut out, "54", &amount);
            inserted = true;
        }
        if *id == "01" {
            push_field(&mut out, id, "12");
        } else {
            push_field(&mut out, id, value);
        }
    }
    if !inserted {
        push_field(&mut out, "54", &amount);
    }
    out.push_str("6304");
    let crc = crc16_ccitt_false(out.as_bytes());
    out.push_str(&format!("{crc:04X}"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Contoh payload statis dari dokumentasi dynamic-qris (MIT).
    const STATIC: &str = "00020101021126440014ID.CO.QRIS.WWW0115ID10200240000000303UMI5204549953033605802ID5912TOKO DEMO QR6010JAKARTA UT61059999963045380";

    #[test]
    fn crc_matches_standard_check_value() {
        assert_eq!(crc16_ccitt_false(b"123456789"), 0x29B1);
    }

    #[test]
    fn static_sample_validates() {
        assert_eq!(validate_static(STATIC), Ok(()));
    }

    #[test]
    fn to_dynamic_embeds_amount_and_fresh_crc() {
        let dynamic = to_dynamic(STATIC, 75_000).unwrap();
        let fields = parse_fields(&dynamic).unwrap();
        assert_eq!(field(&fields, "01"), Some("12"));
        assert_eq!(field(&fields, "54"), Some("75000.00"));
        assert_eq!(field(&fields, "59"), Some("TOKO DEMO QR"));
        assert_eq!(validate_static(&dynamic), Ok(()));
    }

    #[test]
    fn to_dynamic_replaces_existing_amount() {
        let once = to_dynamic(STATIC, 10_000).unwrap();
        let twice = to_dynamic(&once, 25_000).unwrap();
        let fields = parse_fields(&twice).unwrap();
        assert_eq!(
            fields.iter().filter(|(id, _)| *id == "54").count(),
            1,
            "tidak boleh ada tag 54 ganda"
        );
        assert_eq!(field(&fields, "54"), Some("25000.00"));
        assert_eq!(validate_static(&twice), Ok(()));
    }

    #[test]
    fn rejects_bad_crc_and_amount() {
        let corrupted = format!("{}0000", &STATIC[..STATIC.len() - 4]);
        assert_eq!(validate_static(&corrupted), Err(QrisError::InvalidCrc));
        assert_eq!(to_dynamic(STATIC, 0), Err(QrisError::InvalidAmount));
        assert_eq!(
            to_dynamic("bukan-qris", 1000),
            Err(QrisError::InvalidPayload)
        );
    }
}
