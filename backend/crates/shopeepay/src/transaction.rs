//! Client HTTP API ShopeePay Partner (envelope-based, token di body).

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::types::{ShopeePayTransaction, parse_id_amount};

use std::time::Duration;

const PAY_BASE_URL: &str = "https://shopeepay.shopee.co.id";
const TRANSACTIONS_PATH: &str = "/merchant/v1/partner-web/get-transaction-list";
const PAYMENT_LINK_CREATE_PATH: &str = "/acquiring/v1/partner_web/payment-link/create";
const INVALID_TOKEN_CODES: [&str; 2] = ["200020", "2010000"];
const PAGE_SIZE: u32 = 10;

/// Filter rentang waktu untuk polling transaksi.
#[derive(Debug, Clone)]
pub struct TransactionFilter {
    pub start_time: i64,
    pub end_time: i64,
}

/// Client read-only untuk feed transaksi ShopeePay Partner.
///
/// Token `B:...` disimpan di body (`data.metadata.token`), header `X-Token`
/// kosong — pola web client partner. Satu instance per merchant; jangan
/// dipakai bersama lintas thread (cookie jar tidak dipakai).
#[derive(Debug, Clone)]
pub struct ShopeePayClient {
    http: reqwest::Client,
    token: String,
    store_id: String,
    merchant_id: String,
}

impl ShopeePayClient {
    pub fn new(token: String) -> Self {
        let token = token.trim().to_string();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            token,
            store_id: String::new(),
            merchant_id: String::new(),
        }
    }

    /// Batasi hasil ke satu store/merchant (kosong = tidak difilter).
    #[must_use]
    pub fn with_scope(
        mut self,
        store_id: impl Into<String>,
        merchant_id: impl Into<String>,
    ) -> Self {
        self.store_id = store_id.into().trim().to_string();
        self.merchant_id = merchant_id.into().trim().to_string();
        self
    }

    pub fn from_env() -> Self {
        let token = std::env::var("SHOPEEPAY_TOKEN").unwrap_or_default();
        let store_id = std::env::var("SHOPEEPAY_STORE_ID").unwrap_or_default();
        let merchant_id = std::env::var("SHOPEEPAY_MERCHANT_ID").unwrap_or_default();
        Self::new(token).with_scope(store_id, merchant_id)
    }

    #[must_use]
    pub fn is_configured(&self) -> bool {
        // Template lama selalu diawali `B:`, tapi sebagian token merchant
        // baru tidak. Server yang menentukan valid/tidaknya token, bukan
        // prefiksnya — cukup terima token apa pun yang terisi.
        !self.token.trim().is_empty()
    }

    /// Ambil daftar transaksi masuk (service `[1, 3]`) dalam rentang waktu.
    ///
    /// `max_pages` membatasi kursor `next_position`; bila terpotong,
    /// kursor terakhir dikembalikan agar pemanggil bisa melanjutkan.
    pub async fn transactions(
        &self,
        filter: &TransactionFilter,
        max_pages: u32,
    ) -> Result<(Vec<ShopeePayTransaction>, Option<String>)> {
        if !self.is_configured() {
            return Err(Error::SessionDead("SHOPEEPAY_TOKEN belum diisi".into()));
        }

        let mut out: Vec<ShopeePayTransaction> = Vec::new();
        let mut cursor: Option<String> = None;
        let pages = max_pages.max(1);

        for _ in 0..pages {
            let body = self
                .post_payment(
                    TRANSACTIONS_PATH,
                    json!({
                        "pageSize": PAGE_SIZE,
                        "filter": {
                            "startTime": filter.start_time,
                            "endTime": filter.end_time,
                            "serviceList": [1, 3],
                        },
                        "sorter": {"field": "createTime", "order": "descend"},
                        "next_position": cursor.clone().unwrap_or_default(),
                    }),
                )
                .await?;

            let data = body.get("data").cloned().unwrap_or(Value::Null);
            let list = data
                .get("list")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            if let Some(arr) = list.as_array() {
                for raw in arr {
                    if let Some(tx) = normalize(raw) {
                        if !self.store_id.is_empty() && tx.store_id != self.store_id {
                            continue;
                        }
                        if !self.merchant_id.is_empty() && tx.merchant_id != self.merchant_id {
                            continue;
                        }
                        out.push(tx);
                    }
                }
            }

            let next = data
                .get("next_position")
                .and_then(Value::as_str)
                .map(str::to_string);
            if next.is_some() {
                if next == cursor {
                    return Err(Error::CursorStuck);
                }
                cursor = next;
            } else {
                break;
            }
        }

        Ok((out, cursor))
    }

    /// Buat Payment Link resmi (sekali pakai, nominal terkunci) lewat
    /// partner-web acquiring. Berbeda dari feed transaksi, endpoint ini
    /// memakai token di header `X-TOB-TOKEN` (bukan envelope body) dan
    /// nominal dikirim ×100000. Kembalikan URL checkout-nya.
    pub async fn create_payment_link(
        &self,
        link_name: &str,
        amount_idr: i64,
        description: &str,
        validity_secs: u32,
        require_email: bool,
    ) -> Result<(String, i64)> {
        if !self.is_configured() {
            return Err(Error::SessionDead("SHOPEEPAY_TOKEN belum diisi".into()));
        }
        let body = payment_link_body(
            link_name,
            amount_idr,
            description,
            validity_secs,
            require_email,
            &self.merchant_id,
            &self.store_id,
        )
        .ok_or_else(|| Error::ApiError {
            code: "invalid_amount".to_string(),
            reason: "nominal atau id merchant/store tidak valid".to_string(),
        })?;

        let response = self
            .http
            .post(format!("{PAY_BASE_URL}{PAYMENT_LINK_CREATE_PATH}"))
            .header("Content-Type", "application/json;charset=UTF-8")
            .header("X-TOB-TOKEN", &self.token)
            .header("X-Store-Id", &self.store_id)
            .body(body)
            .send()
            .await
            .map_err(Error::Http)?;

        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&text).map_err(|_| Error::InvalidJson)?;

        if status == 401 {
            return Err(Error::SessionDead("401".to_string()));
        }
        let fallback_expires_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64 + i64::from(validity_secs) * 1000)
            .unwrap_or(0);
        extract_payment_link(&parsed, status, fallback_expires_ms)
    }

    /// Siapkan deeplink aplikasi untuk payment link: panggil
    /// `landing-page/get` lalu `make-payment` (API publik gateway
    /// `api.gw.shopeepay.co.id`, tanpa header keamanan browser — terverifikasi
    /// diterima server) dan kembalikan `cws_url` (universal link yang membuka
    /// aplikasi ShopeePay/Shopee langsung ke halaman pemilihan pembayaran).
    pub async fn prepare_payment_link_app_open(
        &self,
        link_code: &str,
        customer_name: &str,
        customer_email: &str,
    ) -> Result<String> {
        let device_id = device_id_for(link_code);
        let meta = acquiring_meta(&device_id);

        let landing = self
            .post_acquiring(
                "/acquiring/v1/payment-link/landing-page/get",
                &json!({"data": {"link_sn": link_code}, "meta": meta}),
            )
            .await?;
        let channel_data = wallet_channel_data(&landing).ok_or_else(|| Error::ApiError {
            code: "no_wallet_channel".to_string(),
            reason: "channel_data ShopeePay tidak ditemukan di landing-page".to_string(),
        })?;

        let made = self
            .post_acquiring(
                "/acquiring/v1/payment-link/make-payment",
                &json!({
                    "data": {
                        "link_sn": link_code,
                        "channel_data": channel_data,
                        "channel_item_data": "",
                        "customer_info": {
                            "customer_name": customer_name,
                            "customer_email": customer_email,
                        },
                    },
                    "meta": meta,
                }),
            )
            .await?;
        extract_cws_url(&made)
    }

    async fn post_acquiring(&self, path: &str, body: &Value) -> Result<Value> {
        let raw = serde_json::to_string(body).map_err(|_| Error::InvalidJson)?;
        let response = self
            .http
            .post(format!("https://api.gw.shopeepay.co.id{path}"))
            .header("Content-Type", "application/json")
            .header("Origin", "https://shopeepay.co.id")
            .header("Referer", "https://shopeepay.co.id/")
            .header("X-SOURCE", "web")
            .header("X-Client-Id", "web")
            .header(
                "User-Agent",
                "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36",
            )
            .body(raw)
            .send()
            .await
            .map_err(Error::Http)?;
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        let parsed: Value = serde_json::from_str(&text).map_err(|_| Error::InvalidJson)?;
        let code = parsed.get("code").and_then(Value::as_i64);
        if (200..300).contains(&status) && code == Some(0) {
            return Ok(parsed);
        }
        Err(Error::ApiError {
            code: code.map_or_else(|| status.to_string(), |c| c.to_string()),
            reason: parsed
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }

    async fn post_payment(&self, path: &str, payload: Value) -> Result<Value> {
        let body = json!({
            "data": {
                "metadata": {
                    "token": &self.token,
                    "language": "id",
                    "timezone": "Asia/Jakarta",
                },
            },
        });
        let payload_obj: serde_json::Map<String, Value> =
            payload.as_object().cloned().unwrap_or_default();
        let mut data_obj: serde_json::Map<String, Value> = body
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in payload_obj {
            data_obj.insert(k, v);
        }
        let mut merged = body.clone();
        merged["data"] = Value::Object(data_obj);

        let response = self
            .http
            .post(format!("{PAY_BASE_URL}{path}"))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("X-Token", "")
            .header(
                "X-Timestamp-Ms",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis().to_string())
                    .unwrap_or_default(),
            )
            .json(&merged)
            .send()
            .await?;

        let status = response.status().as_u16();
        let text = response.text().await.map_err(|_| Error::InvalidJson)?;
        let parsed: Value = serde_json::from_str(&text).map_err(|_| Error::InvalidJson)?;

        let code = parsed
            .get("code")
            .cloned()
            .unwrap_or(Value::Null)
            .to_string();
        let reason = parsed
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if (200..300).contains(&status) && code == "0" {
            return Ok(parsed);
        }

        if status == 401 || INVALID_TOKEN_CODES.contains(&code.as_str()) {
            return Err(Error::SessionDead(code));
        }
        Err(Error::ApiError { code, reason })
    }
}

fn id_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// Body JSON pembuatan Payment Link persis seperti web client partner
/// (urutan field tidak penting; nominal ×100000, tipe link 1 = sekali pakai).
fn payment_link_body(
    link_name: &str,
    amount_idr: i64,
    description: &str,
    validity_secs: u32,
    require_email: bool,
    merchant_id: &str,
    store_id: &str,
) -> Option<String> {
    if amount_idr <= 0 {
        return None;
    }
    let amount = amount_idr.checked_mul(100_000)?;
    let merchant_id: i64 = merchant_id.trim().parse().ok()?;
    let store_id: i64 = store_id.trim().parse().ok()?;
    serde_json::to_string(&json!({
        "data": {
            "link_name": link_name,
            "amount": amount,
            "description": description,
            "link_type": 1,
            "validity_period": validity_secs,
            "link_max_num_of_payments": 1,
            // API menolak false pada customer_name (99802) dan menolak
            // objek yang dihilangkan; telepon/alamat boleh false.
            "required_customer_data": {
                "customer_name": true,
                "phone_number": false,
                "email_address": require_email,
                "shipping_address": false,
            },
            "items": [],
            "merchant_id": merchant_id,
            "store_id": store_id,
        }
    }))
    .ok()
}

fn extract_payment_link(
    parsed: &Value,
    http_status: u16,
    fallback_expires_ms: i64,
) -> Result<(String, i64)> {
    let code = parsed.get("code").cloned().unwrap_or(Value::Null);
    let code_text = match &code {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => String::new(),
    };
    if INVALID_TOKEN_CODES.contains(&code_text.as_str()) {
        return Err(Error::SessionDead(code_text));
    }
    let link = parsed
        .get("data")
        .and_then(|data| data.get("payment_link"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if (200..300).contains(&http_status) && code_text == "0" && !link.is_empty() {
        let expires_ms = parsed
            .get("data")
            .and_then(|data| data.get("link_expire_time"))
            .and_then(Value::as_i64)
            .map(|secs| secs * 1000)
            .filter(|ms| *ms > 0)
            .unwrap_or(fallback_expires_ms);
        return Ok((link, expires_ms));
    }
    Err(Error::ApiError {
        code: if code_text.is_empty() {
            http_status.to_string()
        } else {
            code_text
        },
        reason: parsed
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

/// Device id stabil per link (32 hex) untuk meta panggilan acquiring.
fn device_id_for(link_code: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut h1 = DefaultHasher::new();
    link_code.hash(&mut h1);
    now_ms.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    now_ms.hash(&mut h2);
    link_code.hash(&mut h2);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

fn acquiring_meta(device_id: &str) -> Value {
    json!({
        "os": 2,
        "device_id": device_id,
        "language": "id",
        "source": "web",
        "arch": 3,
        "client_type": 2,
        "device_brand": "",
        "device_os": 2,
        "sz_blackbox": "",
        "domain": "shopeepay",
        "app_version": "",
        "rn_version": "",
    })
}

/// `channel_data` milik channel ShopeePay (8013100) dari respons landing.
fn wallet_channel_data(landing: &Value) -> Option<String> {
    let channels = landing.get("data")?.get("cws_channels")?.as_array()?;
    channels.iter().find_map(|channel| {
        if channel.get("channel_id").and_then(Value::as_i64) == Some(8013100) {
            channel
                .get("channel_data")
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
        } else {
            None
        }
    })
}

fn extract_cws_url(made: &Value) -> Result<String> {
    let url = made
        .get("data")
        .and_then(|data| data.get("cws_url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if url.is_empty() {
        return Err(Error::ApiError {
            code: "no_cws_url".to_string(),
            reason: "cws_url kosong di respons make-payment".to_string(),
        });
    }
    Ok(url)
}

fn normalize(raw: &Value) -> Option<ShopeePayTransaction> {
    let tx_id = id_string(raw.get("transactionId"));
    if tx_id.is_empty() {
        return None;
    }
    let amount = match raw.get("amount") {
        Some(Value::String(text)) => parse_id_amount(text)?,
        Some(Value::Number(number)) => number.as_i64()?,
        _ => return None,
    };
    let create_time = raw.get("createTime")?.as_i64()?;
    let status = raw.get("status").and_then(Value::as_i64).unwrap_or(-1);
    let store_id = id_string(raw.get("storeId"));
    let merchant_id = id_string(raw.get("merchantId"));
    let service = raw
        .get("service")
        .and_then(Value::as_i64)
        .or_else(|| raw.get("transactionType").and_then(Value::as_i64))
        .unwrap_or(0);

    Some(ShopeePayTransaction {
        transaction_id: tx_id,
        amount_idr: amount,
        create_time,
        status,
        completed: status == 3,
        store_id,
        merchant_id,
        payment_type: format!("shopee:{service}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_transaction(id: &str, amount: &str, status: i64) -> Value {
        json!({
            "transactionId": id,
            "amount": amount,
            "createTime": 1797868800,
            "status": status,
            "service": 1,
            "storeId": "123",
            "merchantId": "456",
        })
    }

    #[test]
    fn normalize_extracts_fields() {
        let tx = normalize(&raw_transaction("tx-1", "409.662", 3)).unwrap();
        assert_eq!(tx.transaction_id, "tx-1");
        assert_eq!(tx.amount_idr, 409662);
        assert!(tx.completed);
        assert_eq!(tx.store_id, "123");
        assert_eq!(tx.payment_type, "shopee:1");
    }

    #[test]
    fn normalize_accepts_numeric_ids() {
        let tx = normalize(&json!({
            "transactionId": 264693445089687719_i64,
            "amount": "30.043",
            "createTime": 1797868800,
            "status": 3,
            "storeId": 24088792,
            "merchantId": 25072825,
        }))
        .unwrap();
        assert_eq!(tx.transaction_id, "264693445089687719");
        assert_eq!(tx.amount_idr, 30043);
        assert_eq!(tx.store_id, "24088792");
        assert_eq!(tx.merchant_id, "25072825");
    }

    #[test]
    fn payment_link_body_matches_captured_shape() {
        let body = payment_link_body(
            "Miunlock War #3",
            147,
            "Pembelian 1 credit (invoice #3)",
            1800,
            true,
            "25072825",
            "24088792",
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&body).unwrap();
        let data = &parsed["data"];
        assert_eq!(data["amount"], 14_700_000);
        assert_eq!(data["link_type"], 1);
        assert_eq!(data["validity_period"], 1800);
        assert_eq!(data["link_max_num_of_payments"], 1);
        assert_eq!(data["required_customer_data"]["customer_name"], true);
        assert_eq!(data["required_customer_data"]["email_address"], true);
        assert_eq!(data["required_customer_data"]["shipping_address"], false);
        assert_eq!(data["merchant_id"], 25_072_825);
        assert_eq!(data["store_id"], 24_088_792);
        assert!(payment_link_body("x", 1, "d", 60, false, "bukan-angka", "24088792").is_none());
        assert!(payment_link_body("x", 0, "d", 60, false, "25072825", "24088792").is_none());
    }

    #[test]
    fn extract_payment_link_reads_captured_response() {
        let parsed: Value = serde_json::from_str(
            "{\"code\":0,\"data\":{\"payment_link\":\"https://shopeepay.co.id/checkout/SPcontoh\",\"link_name\":\"tes\",\"link_expire_time\":1798530558,\"amount\":14700000},\"msg\":\"\"}",
        )
        .unwrap();
        assert_eq!(
            extract_payment_link(&parsed, 200, 0).unwrap(),
            (
                "https://shopeepay.co.id/checkout/SPcontoh".to_string(),
                1_798_530_558_000
            )
        );
        let dead: Value =
            serde_json::from_str("{\"code\":200020,\"msg\":\"invalid token\"}").unwrap();
        assert!(matches!(
            extract_payment_link(&dead, 200, 0),
            Err(Error::SessionDead(_))
        ));
    }

    #[test]
    fn wallet_channel_data_and_cws_url_extraction() {
        let landing: Value = serde_json::from_str(
            "{\"code\":0,\"data\":{\"cws_channels\":[{\"channel_id\":8002601,\"channel_data\":\"lain\"},{\"channel_id\":8013100,\"channel_data\":\"blob-wallet\"}]}}",
        )
        .unwrap();
        assert_eq!(
            wallet_channel_data(&landing).as_deref(),
            Some("blob-wallet")
        );

        let made: Value = serde_json::from_str(
            "{\"code\":0,\"data\":{\"cws_url\":\"https://app.shopeepay.co.id/u/pay_checkout?type=start\"}}",
        )
        .unwrap();
        assert_eq!(
            extract_cws_url(&made).unwrap(),
            "https://app.shopeepay.co.id/u/pay_checkout?type=start"
        );
        assert_eq!(device_id_for("SPENp2HoKhcRY").len(), 32);
    }

    #[test]
    fn normalize_skips_incomplete_rows() {
        assert!(normalize(&json!({"transactionId": "x"})).is_none());
        assert!(normalize(&json!({"transactionId": "x", "amount": "1.00"})).is_none());
    }
}
